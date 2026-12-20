use super::file_transfer::{
    apply_remote_clipboard_image, get_or_create_upload_file, list_host_directory,
    sanitize_file_name, stream_host_file_download,
};
use super::*;

#[cfg(target_os = "windows")]
const ES_CONTINUOUS: u32 = 0x8000_0000;
#[cfg(target_os = "windows")]
const ES_SYSTEM_REQUIRED: u32 = 0x0000_0001;
#[cfg(target_os = "windows")]
const ES_DISPLAY_REQUIRED: u32 = 0x0000_0002;

#[cfg(target_os = "windows")]
#[link(name = "kernel32")]
extern "system" {
    fn SetThreadExecutionState(es_flags: u32) -> u32;
}

struct SleepInhibitGuard;

impl SleepInhibitGuard {
    fn acquire() -> Self {
        #[cfg(target_os = "windows")]
        unsafe {
            // SAFETY: Calling Win32 kernel32!SetThreadExecutionState with standard execution-state
            // flags for the current host session thread; restored to ES_CONTINUOUS on Drop.
            let _ = SetThreadExecutionState(ES_CONTINUOUS | ES_SYSTEM_REQUIRED | ES_DISPLAY_REQUIRED);
        }
        Self
    }
}

impl Drop for SleepInhibitGuard {
    fn drop(&mut self) {
        #[cfg(target_os = "windows")]
        unsafe {
            // SAFETY: Restores normal OS sleep/display power policy when the remote session ends.
            let _ = SetThreadExecutionState(ES_CONTINUOUS);
        }
    }
}

pub(super) async fn start_host_webrtc(
    my_id: DeviceId,
    viewer_id: DeviceId,
    offer_sdp: String,
    permissions: SessionPermissions,
    cfg: &BackendConfig,
    ws_out_tx: tokio_mpsc::UnboundedSender<SignalMessage>,
    evt_tx: std_mpsc::Sender<BackendEvent>,
    egui_ctx: egui::Context,
) -> Result<(ActiveSession, String), webrtc::Error> {
    let pc = create_peer_connection(&cfg.ice_config).await?;
    let stop_flag = Arc::new(AtomicBool::new(false));
    let recorder = Arc::new(TokioMutex::new(None::<SessionRecorder>));
    let audio_muted = Arc::new(AtomicBool::new(false));
    let pending_file_confirms = Arc::new(TokioMutex::new(HashMap::new()));
    let wallpaper_guard = if cfg.hide_wallpaper {
        Some(WallpaperGuard::hide())
    } else {
        None
    };

    let pc_state = Arc::clone(&pc);
    let evt_state = evt_tx.clone();
    let ctx_state = egui_ctx.clone();
    let stop_state = Arc::clone(&stop_flag);
    let peer_state = viewer_id.clone();
    attach_ice_and_state_callbacks(&pc, my_id, viewer_id.clone(), ws_out_tx, move |state| {
        let pc_inner = Arc::clone(&pc_state);
        let evt = evt_state.clone();
        let ctx = ctx_state.clone();
        let stop = Arc::clone(&stop_state);
        let peer_id = peer_state.clone();
        tokio::spawn(async move {
            match state {
                RTCPeerConnectionState::Connected => {
                    let kind = detect_transport_kind(&pc_inner).await;
                    let _ = evt.send(BackendEvent::TransportState { peer_id, kind });
                    ctx.request_repaint();
                }
                RTCPeerConnectionState::Failed
                | RTCPeerConnectionState::Disconnected
                | RTCPeerConnectionState::Closed => {
                    stop.store(true, Ordering::Relaxed);
                    if state == RTCPeerConnectionState::Failed {
                        let _ = evt.send(BackendEvent::TransportState {
                            peer_id,
                            kind: TransportKind::Failed,
                        });
                    }
                    ctx.request_repaint();
                }
                _ => {}
            }
        });
    });

    let allow_input = Arc::new(AtomicBool::new(permissions.allow_input));
    let (enigo_tx, enigo_rx) = std_mpsc::sync_channel::<InputCommand>(512);
    spawn_input_thread(enigo_rx, Arc::clone(&allow_input));

    let monitor_index = Arc::new(AtomicUsize::new(0));
    let quality_flag = Arc::new(AtomicU8::new(encode_quality_flag(StreamQuality::Balanced)));
    let video_paused = Arc::new(AtomicBool::new(false));
    let privacy_guard = Arc::new(TokioMutex::new(
        None::<crate::privacy_screen::PrivacyScreenGuard>,
    ));
    let uploads = Arc::new(TokioMutex::new(HashMap::<u64, fs::File>::new()));
    let frame_seq = Arc::new(AtomicU32::new(1));

    let stop_dc = Arc::clone(&stop_flag);
    let mon_dc = Arc::clone(&monitor_index);
    let qual_dc = Arc::clone(&quality_flag);
    let paused_dc = Arc::clone(&video_paused);
    let priv_dc = Arc::clone(&privacy_guard);
    let enigo_dc = enigo_tx.clone();
    let uploads_dc = Arc::clone(&uploads);
    let perms_dc = permissions.clone();
    let seq_dc = Arc::clone(&frame_seq);
    let evt_dc = evt_tx.clone();
    let ctx_dc = egui_ctx.clone();
    let peer_dc = viewer_id.clone();
    let cfg_dc = cfg.clone();
    let confirms_dc = Arc::clone(&pending_file_confirms);

    pc.on_data_channel(Box::new(move |dc: Arc<RTCDataChannel>| {
        let label = dc.label().to_string();
        let stop = Arc::clone(&stop_dc);
        let mon = Arc::clone(&mon_dc);
        let qual = Arc::clone(&qual_dc);
        let paused = Arc::clone(&paused_dc);
        let priv_g = Arc::clone(&priv_dc);
        let enigo = enigo_dc.clone();
        let uploads = Arc::clone(&uploads_dc);
        let perms = perms_dc.clone();
        let seq = Arc::clone(&seq_dc);
        let evt = evt_dc.clone();
        let ctx = ctx_dc.clone();
        let peer_id = peer_dc.clone();
        let cfg_inner = cfg_dc.clone();
        let confirms = Arc::clone(&confirms_dc);

        Box::pin(async move {
            if label == "video" {
                let dc_open = Arc::clone(&dc);
                dc.on_open(Box::new(move || {
                    Box::pin(async move {
                        info!("Host video DataChannel opened");
                        let _sleep_guard = SleepInhibitGuard::acquire();
                        let (frame_tx, mut frame_rx) = tokio::sync::watch::channel(None);
                        spawn_capture_thread(frame_tx, Arc::clone(&stop), paused, mon, qual);

                        while !stop.load(Ordering::Relaxed) {
                            if frame_rx.changed().await.is_err() {
                                break;
                            }
                            let frame_opt = frame_rx.borrow_and_update().clone();
                            let Some(frame) = frame_opt else {
                                continue;
                            };
                            // Drop frame if WebRTC SCTP send buffer already has >256 KiB queued
                            // to prevent multi-second latency buildup on slower links.
                            if dc_open.buffered_amount().await > 256 * 1024 {
                                continue;
                            }
                            let fid = seq.fetch_add(1, Ordering::Relaxed);
                            for chunk in fragment_video_frame(fid, &frame.jpeg_bytes) {
                                if let Err(err) = dc_open.send(&chunk).await {
                                    warn!(%err, "Host video DataChannel send failed");
                                    return;
                                }
                            }
                        }
                    })
                }));
            } else if label == "audio" && perms.allow_audio {
                let dc_open = Arc::clone(&dc);
                dc.on_open(Box::new(move || {
                    Box::pin(async move {
                        let (audio_tx, mut audio_rx) = tokio_mpsc::channel(16);
                        spawn_audio_capture_thread(audio_tx, Arc::clone(&stop));

                        while !stop.load(Ordering::Relaxed) {
                            let Some(pkt) = audio_rx.recv().await else {
                                break;
                            };
                            if dc_open.send(&Bytes::from(pkt)).await.is_err() {
                                return;
                            }
                        }
                    })
                }));
            } else if label == "control" || label == "input" {
                info!(%label, "Host DataChannel attached");
                let dc_reply = Arc::clone(&dc);
                dc.on_message(Box::new(move |msg: DataChannelMessage| {
                    let dc_out = Arc::clone(&dc_reply);
                    let enigo = enigo.clone();
                    let mon = Arc::clone(&mon);
                    let qual = Arc::clone(&qual);
                    let paused_msg = Arc::clone(&paused);
                    let priv_msg = Arc::clone(&priv_g);
                    let uploads = Arc::clone(&uploads);
                    let perms = perms.clone();
                    let evt = evt.clone();
                    let ctx = ctx.clone();
                    let peer_id = peer_id.clone();
                    let cfg_msg = cfg_inner.clone();
                    let confirms_msg = Arc::clone(&confirms);
                    Box::pin(async move {
                        let ctrl = match serde_json::from_slice::<P2pControlMessage>(&msg.data) {
                            Ok(c) => c,
                            Err(err) => {
                                warn!(%err, len = msg.data.len(), "Host failed to deserialize P2pControlMessage");
                                return;
                            }
                        };
                        handle_host_control_message(
                            &peer_id,
                            ctrl,
                            &dc_out,
                            &enigo,
                            &mon,
                            &qual,
                            &paused_msg,
                            &priv_msg,
                            &uploads,
                            &confirms_msg,
                            &cfg_msg,
                            &perms,
                            &evt,
                            &ctx,
                        )
                        .await;
                    })
                }));
            }
        })
    }));

    let offer_desc = RTCSessionDescription::offer(offer_sdp)?;
    pc.set_remote_description(offer_desc).await?;
    let answer = pc.create_answer(None).await?;
    let answer_sdp = answer.sdp.clone();
    pc.set_local_description(answer).await?;

    let sess = ActiveSession {
        stop_flag,
        pc,
        remote_desc_set: true,
        pending_ice: Vec::new(),
        control_tx: None,
        input_tx: None,
        input_open: Arc::new(AtomicBool::new(false)),
        recorder,
        recording_active: Arc::new(AtomicBool::new(false)),
        screenshot_pending: Arc::new(AtomicBool::new(false)),
        audio_muted,
        _wallpaper_guard: wallpaper_guard,
        pending_file_confirms,
    };

    Ok((sess, answer_sdp))
}

#[allow(clippy::too_many_arguments)]
async fn handle_host_control_message(
    peer_id: &DeviceId,
    ctrl: P2pControlMessage,
    dc_out: &Arc<RTCDataChannel>,
    enigo_tx: &std_mpsc::SyncSender<InputCommand>,
    monitor_index: &Arc<AtomicUsize>,
    quality_flag: &Arc<AtomicU8>,
    video_paused: &Arc<AtomicBool>,
    privacy_guard: &Arc<TokioMutex<Option<crate::privacy_screen::PrivacyScreenGuard>>>,
    uploads: &Arc<TokioMutex<HashMap<u64, fs::File>>>,
    confirms: &Arc<TokioMutex<HashMap<u64, (String, Vec<Vec<u8>>, Option<bool>)>>>,
    cfg: &BackendConfig,
    permissions: &SessionPermissions,
    evt_tx: &std_mpsc::Sender<BackendEvent>,
    egui_ctx: &egui::Context,
) {
    match ctrl {
        P2pControlMessage::Input(ev) => {
            crate::input_inject::HOST_RX_COUNT.fetch_add(1, Ordering::Relaxed);
            if !matches!(ev, common::InputEvent::MouseMove { .. }) {
                tracing::info!(?ev, allow_input = permissions.allow_input, "Host received InputEvent");
            }
            if !permissions.allow_input {
                warn!("Host dropped InputEvent because permissions.allow_input is false");
            } else if let Err(err) = enigo_tx.try_send(InputCommand::Event(ev)) {
                warn!(%err, "Host failed to queue InputCommand to input thread");
            }
        }
        P2pControlMessage::CtrlAltDel => {
            if permissions.allow_system_control {
                let _ = enigo_tx.try_send(InputCommand::CtrlAltDel);
            }
        }
        P2pControlMessage::LockSession => {
            if permissions.allow_system_control {
                let _ = enigo_tx.try_send(InputCommand::LockSession);
            }
        }
        P2pControlMessage::SwitchMonitor => {
            monitor_index.fetch_add(1, Ordering::Relaxed);
        }
        P2pControlMessage::SetQuality { quality: q } => {
            quality_flag.store(encode_quality_flag(q), Ordering::Relaxed);
        }
        P2pControlMessage::SetPrivacyMode { enabled } => {
            if permissions.allow_system_control {
                {
                    let mut guard = privacy_guard.lock().await;
                    if enabled {
                        if guard.is_none() {
                            *guard = Some(crate::privacy_screen::PrivacyScreenGuard::activate());
                        }
                    } else {
                        *guard = None;
                    }
                }
                let _ = evt_tx.send(BackendEvent::PrivacyModeChanged {
                    peer_id: peer_id.clone(),
                    enabled,
                });
                egui_ctx.request_repaint();
            }
        }
        P2pControlMessage::SetVideoPaused { paused } => {
            video_paused.store(paused, Ordering::Relaxed);
        }
        P2pControlMessage::TerminalExecRequest { command } => {
            if !permissions.allow_terminal && !permissions.allow_system_control {
                let resp = P2pControlMessage::TerminalOutput {
                    stdout: String::new(),
                    stderr: "صلاحية الطرفية غير مفعلة على المضيف".into(),
                    exit_code: Some(-1),
                };
                send_dc_control(dc_out, &resp).await;
                return;
            }
            let dc_term = Arc::clone(dc_out);
            tokio::spawn(async move {
                let resp = execute_terminal_command(&command).await;
                send_dc_control(&dc_term, &resp).await;
            });
        }
        P2pControlMessage::SetAudioMuted { .. } => {}
        P2pControlMessage::WhiteboardStroke { points, color } => {
            let _ = evt_tx.send(BackendEvent::WhiteboardStrokeReceived {
                peer_id: peer_id.clone(),
                points,
                color,
            });
            egui_ctx.request_repaint();
        }
        P2pControlMessage::WhiteboardClear => {
            let _ = evt_tx.send(BackendEvent::WhiteboardCleared {
                peer_id: peer_id.clone(),
            });
            egui_ctx.request_repaint();
        }
        P2pControlMessage::ListDirRequest { path } => {
            let resp = if !permissions.allow_file_transfer {
                P2pControlMessage::ListDirResponse {
                    path,
                    entries: Vec::new(),
                    error: Some("صلاحية نقل الملفات غير مفعلة على المضيف".into()),
                }
            } else {
                list_host_directory(&path)
            };
            send_dc_control(dc_out, &resp).await;
        }
        P2pControlMessage::DownloadFileRequest { path } => {
            if !permissions.allow_file_transfer {
                let err_msg = P2pControlMessage::FileTransferError {
                    transfer_id: 0,
                    message: "صلاحية نقل الملفات غير مفعلة".into(),
                };
                send_dc_control(dc_out, &err_msg).await;
            } else {
                let dc_dl = Arc::clone(dc_out);
                tokio::spawn(async move {
                    stream_host_file_download(&path, dc_dl).await;
                });
            }
        }
        P2pControlMessage::FileChunk {
            transfer_id,
            file_name,
            total_size,
            data,
            ..
        } => {
            if !permissions.allow_file_transfer {
                return;
            }
            if cfg.confirm_file_receive {
                let mut cguard = confirms.lock().await;
                let is_new = !cguard.contains_key(&transfer_id);
                let entry = cguard
                    .entry(transfer_id)
                    .or_insert_with(|| (file_name.clone(), Vec::new(), None));
                match entry.2 {
                    Some(true) => {
                        let mut uguard = uploads.lock().await;
                        if let Some(file) = get_or_create_upload_file(
                            &mut uguard,
                            transfer_id,
                            &file_name,
                            &cfg.file_save_dir,
                        ) {
                            let _ = file.write_all(&data);
                        }
                    }
                    Some(false) => {}
                    None => {
                        entry.1.push(data);
                        if is_new {
                            let _ = evt_tx.send(BackendEvent::IncomingFileConfirm {
                                peer_id: peer_id.clone(),
                                transfer_id,
                                file_name,
                                total_size,
                            });
                            egui_ctx.request_repaint();
                        }
                    }
                }
            } else {
                let mut guard = uploads.lock().await;
                if let Some(file) = get_or_create_upload_file(
                    &mut guard,
                    transfer_id,
                    &file_name,
                    &cfg.file_save_dir,
                ) {
                    let _ = file.write_all(&data);
                }
            }
        }
        P2pControlMessage::FileTransferComplete { transfer_id, .. }
        | P2pControlMessage::FileTransferError { transfer_id, .. } => {
            uploads.lock().await.remove(&transfer_id);
        }
        P2pControlMessage::PrintFileRequest { file_name, data } => {
            if cfg.remote_printer_enabled {
                let temp_path = std::env::temp_dir().join(sanitize_file_name(&file_name));
                if fs::write(&temp_path, &data).is_ok() {
                    #[cfg(target_os = "windows")]
                    {
                        use std::os::windows::process::CommandExt;
                        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
                        let p = temp_path.to_string_lossy().replace('\'', "''");
                        let ps_cmd = if cfg.selected_printer.trim().is_empty() {
                            format!("Start-Process -FilePath '{p}' -Verb Print")
                        } else {
                            let prn = cfg.selected_printer.replace('\'', "''");
                            format!(
                                "Start-Process -FilePath '{p}' -Verb PrintTo -ArgumentList '\"{prn}\"'"
                            )
                        };
                        let _ = std::process::Command::new("powershell")
                            .args(["-NoProfile", "-Command", &ps_cmd])
                            .creation_flags(CREATE_NO_WINDOW)
                            .spawn();
                    }
                }
            }
        }
        P2pControlMessage::Ping { ts_ms } => {
            let dc_reply = Arc::clone(dc_out);
            tokio::spawn(async move {
                send_dc_control(&dc_reply, &P2pControlMessage::Pong { ts_ms }).await;
            });
        }
        P2pControlMessage::GetSystemStatsRequest => {
            let dc_reply = Arc::clone(dc_out);
            tokio::spawn(async move {
                if let Ok(stats) = tokio::task::spawn_blocking(crate::sys_info::collect_system_stats).await {
                    send_dc_control(&dc_reply, &P2pControlMessage::SystemStatsResponse { stats }).await;
                }
            });
        }
        P2pControlMessage::KillProcessRequest { pid } => {
            let dc_reply = Arc::clone(dc_out);
            let allowed = permissions.allow_system_control;
            tokio::spawn(async move {
                let (ok, message) = if !allowed {
                    (false, "تم رفض إنهاء التطبيق: صلاحية التحكم بالنظام غير مفعّلة".into())
                } else {
                    tokio::task::spawn_blocking(move || crate::sys_info::kill_process(pid))
                        .await
                        .unwrap_or_else(|e| (false, format!("خطأ داخلي: {e}")))
                };
                send_dc_control(
                    &dc_reply,
                    &P2pControlMessage::KillProcessResponse { pid, ok, message },
                )
                .await;
            });
        }
        P2pControlMessage::ClipboardImage { png_bytes, .. } => {
            if permissions.allow_clipboard {
                tokio::task::spawn_blocking(move || apply_remote_clipboard_image(png_bytes));
            }
        }
        P2pControlMessage::ListDirResponse { .. }
        | P2pControlMessage::SystemStatsResponse { .. }
        | P2pControlMessage::KillProcessResponse { .. }
        | P2pControlMessage::TerminalOutput { .. }
        | P2pControlMessage::Pong { .. } => {}
    }
}

async fn execute_terminal_command(command: &str) -> P2pControlMessage {
    #[cfg(target_os = "windows")]
    let mut cmd = {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let mut c = tokio::process::Command::new("powershell");
        c.args(["-NoProfile", "-Command", command]);
        c.creation_flags(CREATE_NO_WINDOW);
        c
    };
    #[cfg(not(target_os = "windows"))]
    let mut cmd = {
        let mut c = tokio::process::Command::new("sh");
        c.args(["-c", command]);
        c
    };

    match tokio::time::timeout(Duration::from_secs(15), cmd.output()).await {
        Ok(Ok(out)) => P2pControlMessage::TerminalOutput {
            stdout: String::from_utf8_lossy(&out.stdout).to_string(),
            stderr: String::from_utf8_lossy(&out.stderr).to_string(),
            exit_code: out.status.code(),
        },
        Ok(Err(err)) => P2pControlMessage::TerminalOutput {
            stdout: String::new(),
            stderr: format!("تعذر تنفيذ الأمر: {err}"),
            exit_code: Some(-1),
        },
        Err(_) => P2pControlMessage::TerminalOutput {
            stdout: String::new(),
            stderr: "انتهت مهلة تنفيذ الأمر (15 ثانية)".into(),
            exit_code: Some(-1),
        },
    }
}

