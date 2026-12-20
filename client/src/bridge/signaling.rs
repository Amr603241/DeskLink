use super::file_transfer::{sanitize_file_name, stream_file_upload};
use super::host_media::start_host_webrtc;
use super::viewer_media::start_viewer_webrtc;
use super::*;

pub(super) enum SessionExit {
    ReconnectTo(String),
    Dropped,
    Shutdown,
}

pub(super) async fn run_signaling_session(
    server_url: &str,
    cfg: &mut BackendConfig,
    lan_id: &Arc<RwLock<Option<DeviceId>>>,
    lan_name: &Arc<RwLock<String>>,
    lan_enabled: &Arc<AtomicBool>,
    lan_peers: &Arc<RwLock<HashMap<DeviceId, SocketAddr>>>,
    local_endpoints: &Arc<RwLock<crate::net_auto::NetworkEndpoints>>,
    prefer_tailscale_flag: &Arc<AtomicBool>,
    auto_refresh_flag: &Arc<AtomicBool>,
    auto_lock_flag: &Arc<AtomicBool>,
    signaling_ok_flag: &Arc<AtomicBool>,
    pending_lan_connect: &mut Option<(DeviceId, Option<String>)>,
    cmd_rx: &mut tokio_mpsc::UnboundedReceiver<UiCommand>,
    evt_tx: &std_mpsc::Sender<BackendEvent>,
    egui_ctx: &egui::Context,
) -> SessionExit {
    let emit = |ev: BackendEvent| {
        let _ = evt_tx.send(ev);
        egui_ctx.request_repaint();
    };
    signaling_ok_flag.store(false, Ordering::Relaxed);
    emit(BackendEvent::ConnectionState(ServerStatus::Connecting));

    ensure_embedded_server(server_url).await;

    let ws_stream = match connect_async(server_url).await {
        Ok((ws, _)) => ws,
        Err(err) => {
            emit(BackendEvent::ConnectionState(ServerStatus::Disconnected));
            emit(BackendEvent::ErrorMessage(format!(
                "فشل الاتصال بالخادم ({server_url}): {err}"
            )));
            return SessionExit::Dropped;
        }
    };

    let (mut ws_tx, mut ws_rx) = ws_stream.split();
    let (ws_out_tx, mut ws_out_rx) = tokio_mpsc::unbounded_channel::<SignalMessage>();

    let initial_ep = local_endpoints.read().await.clone();
    let register_msg = SignalMessage::Register {
        preferred_id: cfg.preferred_id.clone(),
        device_name: cfg.device_name.clone(),
        lan_ip: initial_ep.lan_ip,
        tailscale_ip: initial_ep.tailscale_ip,
        tailscale_dns: initial_ep.tailscale_dns,
    };
    if send_ws(&mut ws_tx, &register_msg).await.is_err() {
        emit(BackendEvent::ConnectionState(ServerStatus::Disconnected));
        return SessionExit::Dropped;
    }
    signaling_ok_flag.store(true, Ordering::Relaxed);

    let mut my_id: Option<DeviceId> = None;
    let mut sessions: HashMap<DeviceId, ActiveSession> = HashMap::new();
    let mut active_host_permissions: HashMap<DeviceId, SessionPermissions> = HashMap::new();
    let mut failed_auth_attempts: HashMap<DeviceId, (u32, Instant)> = HashMap::new();
    let mut last_connect_attempt: Option<(DeviceId, Option<String>)> = None;
    let mut pending_smart_connect: Option<(
        DeviceId,
        Option<String>,
        Option<String>,
        Option<String>,
    )> = None;
    let mut exit_reason = SessionExit::Dropped;

    loop {
        tokio::select! {
            out_opt = ws_out_rx.recv() => {
                if let Some(msg) = out_opt {
                    if send_ws(&mut ws_tx, &msg).await.is_err() {
                        break;
                    }
                }
            }

            cmd_opt = cmd_rx.recv() => {
                let Some(cmd) = cmd_opt else {
                    exit_reason = SessionExit::Shutdown;
                    break;
                };
                match cmd {
                    UiCommand::ConnectServer(new_url) => {
                        end_all_sessions(&mut sessions, &mut ws_tx, my_id.as_ref(), Some("reconnecting".into())).await;
                        emit(BackendEvent::ConnectionState(ServerStatus::Disconnected));
                        exit_reason = SessionExit::ReconnectTo(new_url);
                        break;
                    }
                    UiCommand::SetDeviceName(name) => {
                        cfg.device_name = name.clone();
                        *lan_name.write().await = name;
                    }
                    UiCommand::SetUnattendedPassword(hash) => {
                        cfg.unattended_hash = hash;
                    }
                    UiCommand::SetAccessControl {
                        enabled,
                        whitelist,
                        default_permissions,
                    } => {
                        cfg.acl_enabled = enabled;
                        cfg.acl_whitelist = whitelist;
                        cfg.default_permissions = default_permissions;
                    }
                    UiCommand::SetIceConfig(ice) => {
                        cfg.ice_config = ice;
                    }
                    UiCommand::SetRuntimePrefs {
                        file_save_dir,
                        recording_dir,
                        hide_wallpaper,
                        confirm_file_receive,
                        lan_discovery,
                        remote_printer_enabled,
                        selected_printer,
                        audio_output_device,
                    } => {
                        cfg.file_save_dir = file_save_dir;
                        cfg.recording_dir = recording_dir;
                        cfg.hide_wallpaper = hide_wallpaper;
                        cfg.confirm_file_receive = confirm_file_receive;
                        cfg.remote_printer_enabled = remote_printer_enabled;
                        cfg.selected_printer = selected_printer;
                        cfg.audio_output_device = audio_output_device;
                        lan_enabled.store(lan_discovery, Ordering::Relaxed);
                    }
                    UiCommand::CheckForUpdates => {
                        let evt = evt_tx.clone();
                        let ctx = egui_ctx.clone();
                        tokio::spawn(async move {
                            let gh = tokio::task::spawn_blocking(|| {
                                crate::updater::check_github_latest_release(env!("CARGO_PKG_VERSION"))
                            })
                            .await
                            .ok()
                            .flatten();
                            if let Some(info) = gh {
                                let msg = format!("يتوفر إصدار جديد: {}", info.latest_version);
                                let _ = evt.send(BackendEvent::AutoUpdateAvailable(info));
                                let _ = evt.send(BackendEvent::UpdateCheckResult(msg));
                            } else {
                                let _ = evt.send(BackendEvent::UpdateCheckResult(format!(
                                    "أنت تستخدم أحدث إصدار ({})",
                                    env!("CARGO_PKG_VERSION")
                                )));
                            }
                            ctx.request_repaint();
                        });
                    }
                    UiCommand::DownloadUpdate {
                        asset_url,
                        expected_size,
                    } => {
                        let evt = evt_tx.clone();
                        let ctx = egui_ctx.clone();
                        tokio::task::spawn_blocking(move || {
                            let mut last_sent = Instant::now() - Duration::from_secs(1);
                            let res = crate::updater::download_update_binary(
                                &asset_url,
                                expected_size,
                                |downloaded, total| {
                                    if last_sent.elapsed() >= Duration::from_millis(150) {
                                        last_sent = Instant::now();
                                        let _ = evt.send(BackendEvent::UpdateDownloadProgress {
                                            downloaded,
                                            total,
                                        });
                                        ctx.request_repaint();
                                    }
                                },
                            );
                            match res {
                                Ok(path) => {
                                    let _ = evt.send(BackendEvent::UpdateReadyToInstall(path));
                                }
                                Err(err) => {
                                    let _ = evt.send(BackendEvent::UpdateDownloadFailed(err));
                                }
                            }
                            ctx.request_repaint();
                        });
                    }
                    UiCommand::ApplyUpdateAndRestart(new_exe) => {
                        if let Err(err) = crate::updater::apply_self_update_and_restart(&new_exe) {
                            let _ = evt_tx.send(BackendEvent::UpdateDownloadFailed(err));
                            egui_ctx.request_repaint();
                        }
                    }
                    UiCommand::RefreshPortForwarding => {
                        let evt = evt_tx.clone();
                        let ctx = egui_ctx.clone();
                        tokio::spawn(async move {
                            let st = crate::port_forward::run_auto_port_opening(9000, true).await;
                            let _ = evt.send(BackendEvent::NetworkInfo(st));
                            ctx.request_repaint();
                        });
                    }
                    UiCommand::RefreshPrinters => {
                        let evt = evt_tx.clone();
                        let ctx = egui_ctx.clone();
                        tokio::task::spawn_blocking(move || {
                            let list = crate::storage::list_windows_printers();
                            let _ = evt.send(BackendEvent::PrintersListed(list));
                            ctx.request_repaint();
                        });
                    }
                    UiCommand::RefreshAudioDevices => {
                        let evt = evt_tx.clone();
                        let ctx = egui_ctx.clone();
                        tokio::task::spawn_blocking(move || {
                            let list = crate::audio::list_audio_output_devices();
                            let _ = evt.send(BackendEvent::AudioDevicesListed(list));
                            ctx.request_repaint();
                        });
                    }
                    UiCommand::ImportLicenseFile => {
                        let evt = evt_tx.clone();
                        let ctx = egui_ctx.clone();
                        tokio::task::spawn_blocking(move || {
                            let res = pick_and_read_license_file();
                            let _ = evt.send(BackendEvent::LicenseFileLoaded(res));
                            ctx.request_repaint();
                        });
                    }
                    UiCommand::SetNetworkPrefs {
                        prefer_tailscale,
                        auto_refresh_endpoints,
                        auto_lock_on_disconnect,
                    } => {
                        cfg.prefer_tailscale = prefer_tailscale;
                        cfg.auto_refresh_endpoints = auto_refresh_endpoints;
                        cfg.auto_lock_on_disconnect = auto_lock_on_disconnect;
                        prefer_tailscale_flag.store(prefer_tailscale, Ordering::Relaxed);
                        auto_refresh_flag.store(auto_refresh_endpoints, Ordering::Relaxed);
                        auto_lock_flag.store(auto_lock_on_disconnect, Ordering::Relaxed);
                    }
                    UiCommand::RefreshNetworkEndpoints => {
                        let evt = evt_tx.clone();
                        let ctx = egui_ctx.clone();
                        let ep_store = local_endpoints.clone();
                        let ws_tx_out = ws_out_tx.clone();
                        let sig_ok = signaling_ok_flag.load(Ordering::Relaxed);
                        tokio::spawn(async move {
                            if let Ok(ep) = tokio::task::spawn_blocking(move || {
                                crate::net_auto::detect_network_endpoints(sig_ok)
                            })
                            .await
                            {
                                *ep_store.write().await = ep.clone();
                                let _ = ws_tx_out.send(SignalMessage::UpdateEndpoints {
                                    lan_ip: ep.lan_ip.clone(),
                                    tailscale_ip: ep.tailscale_ip.clone(),
                                    tailscale_dns: ep.tailscale_dns.clone(),
                                });
                                let _ = evt.send(BackendEvent::NetworkEndpointsUpdated(ep));
                                ctx.request_repaint();
                            }
                        });
                    }
                    UiCommand::ConnectTailscaleOneClick => {
                        let evt = evt_tx.clone();
                        let ctx = egui_ctx.clone();
                        let ep_store = local_endpoints.clone();
                        let ws_tx_out = ws_out_tx.clone();
                        let sig_ok = signaling_ok_flag.load(Ordering::Relaxed);
                        tokio::spawn(async move {
                            if let Ok(outcome) = tokio::task::spawn_blocking(move || {
                                crate::net_auto::connect_tailscale_one_click(sig_ok)
                            })
                            .await
                            {
                                *ep_store.write().await = outcome.endpoints.clone();
                                let _ = ws_tx_out.send(SignalMessage::UpdateEndpoints {
                                    lan_ip: outcome.endpoints.lan_ip.clone(),
                                    tailscale_ip: outcome.endpoints.tailscale_ip.clone(),
                                    tailscale_dns: outcome.endpoints.tailscale_dns.clone(),
                                });
                                let _ = evt.send(BackendEvent::TailscaleConnectResult {
                                    ok: outcome.ok,
                                    message: outcome.message,
                                    endpoints: outcome.endpoints,
                                });
                                ctx.request_repaint();
                            }
                        });
                    }
                    UiCommand::SmartConnect {
                        target,
                        password_hash,
                        remote_lan_ip,
                        remote_tailscale_ip,
                    } => {
                        last_connect_attempt = Some((target.clone(), password_hash.clone()));
                        pending_smart_connect = Some((
                            target.clone(),
                            password_hash,
                            remote_lan_ip,
                            remote_tailscale_ip,
                        ));
                        let _ = send_ws(&mut ws_tx, &SignalMessage::QueryPeer { target }).await;
                    }
                    UiCommand::RespondFileConfirm {
                        peer_id,
                        transfer_id,
                        accept,
                    } => {
                        if let Some(sess) = sessions.get(&peer_id) {
                            let mut guard = sess.pending_file_confirms.lock().await;
                            if accept {
                                if let Some((file_name, chunks, decision)) =
                                    guard.get_mut(&transfer_id)
                                {
                                    *decision = Some(true);
                                    let _ = fs::create_dir_all(&cfg.file_save_dir);
                                    let dest = cfg.file_save_dir.join(sanitize_file_name(file_name));
                                    if let Ok(mut f) = fs::File::create(dest) {
                                        for c in chunks.drain(..) {
                                            let _ = f.write_all(&c);
                                        }
                                    }
                                }
                            } else {
                                guard.insert(transfer_id, (String::new(), Vec::new(), Some(false)));
                            }
                        }
                    }
                    UiCommand::RequestSession { target, password_hash } => {
                        last_connect_attempt = Some((target.clone(), password_hash.clone()));
                        let is_local_server = server_url.contains("127.0.0.1")
                            || server_url.to_ascii_lowercase().contains("localhost");
                        if is_local_server {
                            let peer_addr = lan_peers.read().await.get(&target).copied();
                            if let Some(addr) = peer_addr {
                                if !addr.ip().is_loopback() {
                                    *pending_lan_connect = Some((target, password_hash));
                                    end_all_sessions(&mut sessions, &mut ws_tx, my_id.as_ref(), Some("lan_direct".into())).await;
                                    exit_reason = SessionExit::ReconnectTo(format!("ws://{}:9000", addr.ip()));
                                    break;
                                }
                            }
                        }
                        if let Some(id) = my_id.as_ref() {
                            let msg = SignalMessage::ConnectRequest {
                                from: id.clone(),
                                to: target,
                                caller_name: cfg.device_name.clone(),
                                password_hash,
                            };
                            let _ = send_ws(&mut ws_tx, &msg).await;
                        }
                    }
                    UiCommand::RespondRequest { caller, accept, permissions } => {
                        let Some(id) = my_id.clone() else { continue; };
                        if !accept {
                            let reject = SignalMessage::ConnectReject {
                                from: id,
                                to: caller,
                                reason: Some("رفض المستخدم طلب الاتصال".into()),
                            };
                            let _ = send_ws(&mut ws_tx, &reject).await;
                            continue;
                        }

                        active_host_permissions.insert(caller.clone(), permissions.clone());
                        let accept_msg = SignalMessage::ConnectAccept {
                            from: id,
                            to: caller,
                            session_id: "sess-webrtc".into(),
                            permissions,
                        };
                        let _ = send_ws(&mut ws_tx, &accept_msg).await;
                    }
                    UiCommand::SendChat { to, text } => {
                        if let Some(id) = my_id.as_ref() {
                            let msg = SignalMessage::ChatMessage {
                                from: id.clone(),
                                to,
                                sender_name: cfg.device_name.clone(),
                                text,
                            };
                            let _ = send_ws(&mut ws_tx, &msg).await;
                        }
                    }
                    UiCommand::SendClipboard { to, text } => {
                        if let Some(id) = my_id.as_ref() {
                            let msg = SignalMessage::ClipboardText {
                                from: id.clone(),
                                to,
                                text,
                            };
                            let _ = send_ws(&mut ws_tx, &msg).await;
                        }
                    }
                    UiCommand::SendControl { peer_id, msg } => {
                        if let Some(sess) = sessions.get(&peer_id) {
                            if let P2pControlMessage::SetAudioMuted { muted } = msg {
                                sess.audio_muted.store(muted, Ordering::Relaxed);
                            }
                            let target_tx = if matches!(msg, P2pControlMessage::Input(_)) {
                                if !matches!(msg, P2pControlMessage::Input(common::InputEvent::MouseMove { .. })) {
                                    tracing::info!(?msg, input_open = sess.input_open.load(Ordering::Relaxed), "Viewer queuing input");
                                }
                                if sess.input_open.load(Ordering::Relaxed) {
                                    sess.input_tx.as_ref().or(sess.control_tx.as_ref())
                                } else {
                                    if sess.input_tx.is_some() {
                                        warn!("input DataChannel not open; falling back to control DataChannel");
                                    }
                                    sess.control_tx.as_ref()
                                }
                            } else {
                                sess.control_tx.as_ref()
                            };
                            if let Some(tx) = target_tx {
                                if let Err(err) = tx.try_send(msg) {
                                    warn!(%err, "Viewer control/input channel try_send failed (dropped)");
                                }
                            } else {
                                warn!("Viewer control/input sender is None; dropping message");
                            }
                        }
                    }
                    UiCommand::UploadFile { peer_id, local_path } => {
                        if let Some(sess) = sessions.get(&peer_id) {
                            if let Some(tx) = sess.control_tx.as_ref().cloned() {
                                let evt_tx_clone = evt_tx.clone();
                                let ctx_clone = egui_ctx.clone();
                                tokio::spawn(async move {
                                    stream_file_upload(peer_id, local_path, tx, evt_tx_clone, ctx_clone).await;
                                });
                            }
                        }
                    }
                    UiCommand::ToggleRecording { peer_id, enable } => {
                        if let Some(sess) = sessions.get(&peer_id) {
                            let mut guard = sess.recorder.lock().await;
                            if enable {
                                if guard.is_none() {
                                    match SessionRecorder::start(peer_id.as_str(), &cfg.recording_dir) {
                                        Ok(rec) => {
                                            *guard = Some(rec);
                                            sess.recording_active.store(true, Ordering::Release);
                                        }
                                        Err(err) => {
                                            emit(BackendEvent::ErrorMessage(format!(
                                                "تعذر بدء التسجيل: {err}"
                                            )));
                                        }
                                    }
                                }
                            } else if let Some(rec) = guard.take() {
                                sess.recording_active.store(false, Ordering::Release);
                                let path = rec.finish();
                                emit(BackendEvent::RecordingSaved { peer_id, path });
                            }
                        }
                    }
                    UiCommand::SaveScreenshot { peer_id } => {
                        if let Some(sess) = sessions.get(&peer_id) {
                            sess.screenshot_pending.store(true, Ordering::Release);
                        }
                    }
                    UiCommand::DisconnectSession(peer_id) => {
                        active_host_permissions.remove(&peer_id);
                        end_one_session(&mut sessions, &peer_id, &mut ws_tx, my_id.as_ref(), Some("user_disconnected".into())).await;
                        emit(BackendEvent::SessionEnded { peer_id, reason: None });
                    }
                    UiCommand::DisconnectAll => {
                        active_host_permissions.clear();
                        end_all_sessions(&mut sessions, &mut ws_tx, my_id.as_ref(), Some("user_exited".into())).await;
                        exit_reason = SessionExit::Shutdown;
                        break;
                    }
                }
            }

            frame_opt = ws_rx.next() => {
                let Some(frame_res) = frame_opt else {
                    break;
                };
                let frame = match frame_res {
                    Ok(f) => f,
                    Err(err) => {
                        warn!(%err, "Signaling WebSocket read error");
                        break;
                    }
                };

                if let Message::Text(text) = frame {
                    let msg: SignalMessage = match serde_json::from_str(&text) {
                        Ok(m) => m,
                        Err(_) => continue,
                    };

                    match msg {
                        SignalMessage::Registered { id } => {
                            info!(%id, "Registered with signaling server");
                            my_id = Some(id.clone());
                            *lan_id.write().await = Some(id.clone());
                            emit(BackendEvent::ConnectionState(ServerStatus::Connected(id.clone())));
                            if lan_enabled.load(Ordering::Relaxed) {
                                let lp = Arc::clone(lan_peers);
                                let evt_scan = evt_tx.clone();
                                let ctx_scan = egui_ctx.clone();
                                let my_scan_id = id.clone();
                                tokio::spawn(async move {
                                    let found = scan_lan_tcp_peers(9000, Some(my_scan_id)).await;
                                    for (pid, pname, addr) in found {
                                        lp.write().await.insert(pid.clone(), addr);
                                        let _ = evt_scan.send(BackendEvent::DiscoveredPeer {
                                            id: pid,
                                            name: pname,
                                            addr,
                                        });
                                        ctx_scan.request_repaint();
                                    }
                                });
                            }
                            if let Some((target, password_hash)) = pending_lan_connect.take() {
                                let msg = SignalMessage::ConnectRequest {
                                    from: id,
                                    to: target,
                                    caller_name: cfg.device_name.clone(),
                                    password_hash,
                                };
                                let _ = send_ws(&mut ws_tx, &msg).await;
                            }
                        }
                        SignalMessage::ConnectRequest {
                            from,
                            caller_name,
                            password_hash,
                            ..
                        } => {
                            if cfg.acl_enabled && !cfg.acl_whitelist.contains(&from) {
                                if let Some(id) = my_id.clone() {
                                    let reject = SignalMessage::ConnectReject {
                                        from: id,
                                        to: from,
                                        reason: Some("تم رفض الاتصال: المعرف غير مدرج في قائمة السماح".into()),
                                    };
                                    let _ = send_ws(&mut ws_tx, &reject).await;
                                }
                                continue;
                            }

                            if let Some(incoming_hash) = password_hash {
                                if let Some((fails, last_at)) = failed_auth_attempts.get(&from) {
                                    if *fails >= 5 && last_at.elapsed() < Duration::from_secs(60) {
                                        if let Some(id) = my_id.clone() {
                                            let reject = SignalMessage::ConnectReject {
                                                from: id,
                                                to: from,
                                                reason: Some("تم حظر محاولات الدخول مؤقتاً لكثرة المحاولات الفاشلة (60 ثانية)".into()),
                                            };
                                            let _ = send_ws(&mut ws_tx, &reject).await;
                                        }
                                        continue;
                                    }
                                }
                                let matched = cfg.unattended_hash.as_deref().is_some_and(|stored| {
                                    crate::storage::ClientStorage::verify_password_hash(
                                        &incoming_hash,
                                        stored,
                                    )
                                });
                                if matched {
                                    failed_auth_attempts.remove(&from);
                                    if let Some(id) = my_id.clone() {
                                        let permissions = cfg.default_permissions.clone();
                                        active_host_permissions.insert(from.clone(), permissions.clone());
                                        let accept_msg = SignalMessage::ConnectAccept {
                                            from: id,
                                            to: from,
                                            session_id: "sess-unattended".into(),
                                            permissions,
                                        };
                                        let _ = send_ws(&mut ws_tx, &accept_msg).await;
                                    }
                                } else if let Some(id) = my_id.clone() {
                                    let entry = failed_auth_attempts
                                        .entry(from.clone())
                                        .or_insert((0, Instant::now()));
                                    if entry.1.elapsed() >= Duration::from_secs(60) {
                                        entry.0 = 0;
                                    }
                                    entry.0 = entry.0.saturating_add(1);
                                    entry.1 = Instant::now();
                                    let reject = SignalMessage::ConnectReject {
                                        from: id,
                                        to: from,
                                        reason: Some("كلمة مرور الوصول غير المراقب غير صحيحة".into()),
                                    };
                                    let _ = send_ws(&mut ws_tx, &reject).await;
                                }
                            } else {
                                emit(BackendEvent::IncomingRequest { from, caller_name });
                            }
                        }
                        SignalMessage::ConnectAccept { from, permissions, .. } => {
                            let Some(id) = my_id.clone() else { continue; };
                            match start_viewer_webrtc(
                                id.clone(),
                                from.clone(),
                                permissions.clone(),
                                cfg,
                                ws_out_tx.clone(),
                                evt_tx.clone(),
                                egui_ctx.clone(),
                            )
                            .await
                            {
                                Ok((sess, offer_sdp)) => {
                                    let offer = SignalMessage::WebRtcOffer {
                                        from: id,
                                        to: from.clone(),
                                        sdp: offer_sdp,
                                    };
                                    let _ = send_ws(&mut ws_tx, &offer).await;
                                    sessions.insert(from.clone(), sess);
                                    emit(BackendEvent::SessionStarted {
                                        role: SessionRole::Viewer,
                                        peer_id: from,
                                        permissions,
                                    });
                                }
                                Err(err) => {
                                    emit(BackendEvent::ErrorMessage(format!(
                                        "فشل إنشاء اتصال WebRTC: {err}"
                                    )));
                                }
                            }
                        }
                        SignalMessage::ConnectReject { reason, .. } => {
                            emit(BackendEvent::ErrorMessage(
                                reason.unwrap_or_else(|| "تم رفض طلب الاتصال".into())
                            ));
                        }
                        SignalMessage::WebRtcOffer { from, sdp, .. } => {
                            let Some(id) = my_id.clone() else { continue; };
                            let permissions = match active_host_permissions.get(&from).cloned() {
                                Some(p) => {
                                    info!(%from, allow_input = p.allow_input, "Host WebRtcOffer resolved active_host_permissions");
                                    p
                                }
                                None => {
                                    warn!(%from, "WebRtcOffer arrived without ConnectAccept entry in active_host_permissions; falling back to default permissions");
                                    SessionPermissions::default()
                                }
                            };

                            match start_host_webrtc(
                                id.clone(),
                                from.clone(),
                                sdp,
                                permissions.clone(),
                                cfg,
                                ws_out_tx.clone(),
                                evt_tx.clone(),
                                egui_ctx.clone(),
                            )
                            .await
                            {
                                Ok((sess, answer_sdp)) => {
                                    let answer = SignalMessage::WebRtcAnswer {
                                        from: id,
                                        to: from.clone(),
                                        sdp: answer_sdp,
                                    };
                                    let _ = send_ws(&mut ws_tx, &answer).await;
                                    sessions.insert(from.clone(), sess);
                                    emit(BackendEvent::SessionStarted {
                                        role: SessionRole::Host,
                                        peer_id: from,
                                        permissions,
                                    });
                                }
                                Err(err) => {
                                    emit(BackendEvent::ErrorMessage(format!(
                                        "فشل قبول اتصال WebRTC: {err}"
                                    )));
                                }
                            }
                        }
                        SignalMessage::WebRtcAnswer { from, sdp, .. } => {
                            if let Some(sess) = sessions.get_mut(&from) {
                                if let Ok(desc) = RTCSessionDescription::answer(sdp) {
                                    if let Err(err) = sess.pc.set_remote_description(desc).await {
                                        warn!(%err, "set_remote_description(answer) failed");
                                    } else {
                                        sess.remote_desc_set = true;
                                        for cand in sess.pending_ice.drain(..) {
                                            let _ = sess.pc.add_ice_candidate(cand).await;
                                        }
                                    }
                                }
                            }
                        }
                        SignalMessage::IceCandidate {
                            from,
                            candidate,
                            sdp_mid,
                            sdp_m_line_index,
                            ..
                        } => {
                            let init = make_ice_init(candidate, sdp_mid, sdp_m_line_index);
                            if let Some(sess) = sessions.get_mut(&from) {
                                if sess.remote_desc_set {
                                    let _ = sess.pc.add_ice_candidate(init).await;
                                } else {
                                    sess.pending_ice.push(init);
                                }
                            }
                        }
                        SignalMessage::ChatMessage {
                            from,
                            sender_name,
                            text,
                            ..
                        } => {
                            emit(BackendEvent::ChatReceived {
                                peer_id: from,
                                sender_name,
                                text,
                            });
                        }
                        SignalMessage::ClipboardText { text, .. } => {
                            emit(BackendEvent::ClipboardReceived { text });
                        }
                        SignalMessage::Disconnect { from, reason, .. } => {
                            let was_host = active_host_permissions.remove(&from).is_some();
                            if let Some(sess) = sessions.remove(&from) {
                                sess.stop_flag.store(true, Ordering::Relaxed);
                                let _ = sess.pc.close().await;
                            }
                            if was_host && auto_lock_flag.load(Ordering::Relaxed) {
                                #[cfg(target_os = "windows")]
                                {
                                    let _ = std::process::Command::new("rundll32.exe")
                                        .args(["user32.dll,LockWorkStation"])
                                        .spawn();
                                }
                            }
                            emit(BackendEvent::SessionEnded {
                                peer_id: from,
                                reason,
                            });
                        }
                        SignalMessage::Error { code, message } => {
                            if code == common::ErrorCode::IdInUse {
                                // A second instance on the same PC is using the saved ID;
                                // fall back to a fresh server-assigned ID.
                                let retry = SignalMessage::Register {
                                    preferred_id: None,
                                    device_name: cfg.device_name.clone(),
                                    lan_ip: None,
                                    tailscale_ip: None,
                                    tailscale_dns: None,
                                };
                                let _ = send_ws(&mut ws_tx, &retry).await;
                            } else if code == common::ErrorCode::TargetNotFound {
                                if let Some((target, pw)) = last_connect_attempt.take() {
                                    let mut peer_addr = lan_peers.read().await.get(&target).copied();
                                    if peer_addr.is_none() && lan_enabled.load(Ordering::Relaxed) {
                                        let found = scan_lan_tcp_peers(9000, my_id.clone()).await;
                                        for (pid, pname, addr) in found {
                                            lan_peers.write().await.insert(pid.clone(), addr);
                                            emit(BackendEvent::DiscoveredPeer {
                                                id: pid,
                                                name: pname,
                                                addr,
                                            });
                                        }
                                        peer_addr = lan_peers.read().await.get(&target).copied();
                                    }
                                    if let Some(addr) = peer_addr {
                                        if !addr.ip().is_loopback() {
                                            *pending_lan_connect = Some((target, pw));
                                            exit_reason = SessionExit::ReconnectTo(format!(
                                                "ws://{}:9000",
                                                addr.ip()
                                            ));
                                            break;
                                        }
                                    }
                                    emit(BackendEvent::ErrorMessage(
                                        "الجهاز غير متصل على هذا الخادم.\nإذا كان على نفس الشبكة تأكد من تشغيل النسخة الجديدة على الجهازين، أو استخدم رابط الشبكة المحلية/VPS في الإعدادات.".into()
                                    ));
                                } else {
                                    emit(BackendEvent::ErrorMessage(message));
                                }
                            } else {
                                emit(BackendEvent::ErrorMessage(message));
                            }
                        }
                        SignalMessage::PeerEndpoints {
                            id,
                            found,
                            lan_ip,
                            tailscale_ip,
                            tailscale_dns,
                        } => {
                            if let Some((target, pw, hint_lan, hint_ts)) =
                                pending_smart_connect.take()
                            {
                                if target == id {
                                    let local_ep = local_endpoints.read().await.clone();
                                    let remote_ep = crate::net_auto::RemoteEndpoints {
                                        lan_ip: lan_ip.or(hint_lan),
                                        tailscale_ip: tailscale_ip.or(hint_ts),
                                        tailscale_dns,
                                    };
                                    let route = crate::net_auto::select_best_route(
                                        &local_ep,
                                        &remote_ep,
                                        cfg.prefer_tailscale,
                                        cfg.ice_config.direct_p2p_enabled,
                                        !cfg.ice_config.turn_server.trim().is_empty(),
                                    );
                                    emit(BackendEvent::SessionRouteSelected {
                                        peer_id: target.clone(),
                                        route,
                                    });

                                    if !found {
                                        if route == crate::net_auto::RouteKind::Tailscale {
                                            if let Some(ts_ip) = remote_ep.tailscale_ip {
                                                *pending_lan_connect = Some((target, pw));
                                                end_all_sessions(
                                                    &mut sessions,
                                                    &mut ws_tx,
                                                    my_id.as_ref(),
                                                    Some("tailscale_direct".into()),
                                                )
                                                .await;
                                                exit_reason = SessionExit::ReconnectTo(format!(
                                                    "ws://{ts_ip}:9000"
                                                ));
                                                break;
                                            }
                                        } else if route == crate::net_auto::RouteKind::Lan {
                                            if let Some(lip) = remote_ep.lan_ip {
                                                *pending_lan_connect = Some((target, pw));
                                                end_all_sessions(
                                                    &mut sessions,
                                                    &mut ws_tx,
                                                    my_id.as_ref(),
                                                    Some("lan_direct".into()),
                                                )
                                                .await;
                                                exit_reason = SessionExit::ReconnectTo(format!(
                                                    "ws://{lip}:9000"
                                                ));
                                                break;
                                            }
                                        }
                                    }

                                    if let Some(my) = my_id.as_ref() {
                                        let msg = SignalMessage::ConnectRequest {
                                            from: my.clone(),
                                            to: target,
                                            caller_name: cfg.device_name.clone(),
                                            password_hash: pw,
                                        };
                                        let _ = send_ws(&mut ws_tx, &msg).await;
                                    }
                                }
                            }
                        }
                        SignalMessage::Register { .. }
                        | SignalMessage::UpdateEndpoints { .. }
                        | SignalMessage::DiscoverPeers
                        | SignalMessage::PeersInfo { .. }
                        | SignalMessage::QueryPeer { .. }
                        | SignalMessage::Ping
                        | SignalMessage::Pong => {}
                    }
                }
            }
        }
    }

    *lan_id.write().await = None;
    let ended_peers: Vec<DeviceId> = sessions.keys().cloned().collect();
    for (_, sess) in sessions.drain() {
        sess.stop_flag.store(true, Ordering::Relaxed);
        let _ = sess.pc.close().await;
    }
    for peer_id in ended_peers {
        emit(BackendEvent::SessionEnded {
            peer_id,
            reason: Some("انقطع الاتصال بالخادم".into()),
        });
    }
    emit(BackendEvent::ConnectionState(ServerStatus::Disconnected));
    exit_reason
}


async fn end_one_session<S>(
    sessions: &mut HashMap<DeviceId, ActiveSession>,
    peer_id: &DeviceId,
    ws_tx: &mut S,
    my_id: Option<&DeviceId>,
    reason: Option<String>,
) where
    S: SinkExt<Message> + Unpin,
{
    if let Some(sess) = sessions.remove(peer_id) {
        if let Some(tx) = sess.control_tx.as_ref() {
            let _ = tx.try_send(P2pControlMessage::Input(common::InputEvent::ReleaseAllKeys));
        }
        sess.stop_flag.store(true, Ordering::Relaxed);
        if let Some(rec) = sess.recorder.lock().await.take() {
            let _ = rec.finish();
        }
        let _ = sess.pc.close().await;
    }
    if let Some(from) = my_id {
        let msg = SignalMessage::Disconnect {
            from: from.clone(),
            to: peer_id.clone(),
            reason,
        };
        let _ = send_ws(ws_tx, &msg).await;
    }
}

async fn end_all_sessions<S>(
    sessions: &mut HashMap<DeviceId, ActiveSession>,
    ws_tx: &mut S,
    my_id: Option<&DeviceId>,
    reason: Option<String>,
) where
    S: SinkExt<Message> + Unpin,
{
    let peers: Vec<DeviceId> = sessions.keys().cloned().collect();
    for peer_id in peers {
        end_one_session(sessions, &peer_id, ws_tx, my_id, reason.clone()).await;
    }
}

async fn send_ws<S>(ws_tx: &mut S, msg: &SignalMessage) -> Result<(), ()>
where
    S: SinkExt<Message> + Unpin,
{
    let text = serde_json::to_string(msg).map_err(|_| ())?;
    ws_tx.send(Message::Text(text)).await.map_err(|_| ())
}

