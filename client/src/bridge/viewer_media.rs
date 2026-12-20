use super::file_transfer::{apply_remote_clipboard_image, sanitize_file_name, trigger_local_print};
use super::*;
use crate::audio::spawn_audio_playback_thread;
use crate::webrtc_peer::{create_viewer_channels, FrameReassembler};

pub(super) async fn start_viewer_webrtc(
    my_id: DeviceId,
    host_id: DeviceId,
    permissions: SessionPermissions,
    cfg: &BackendConfig,
    ws_out_tx: tokio_mpsc::UnboundedSender<SignalMessage>,
    evt_tx: std_mpsc::Sender<BackendEvent>,
    egui_ctx: egui::Context,
) -> Result<(ActiveSession, String), webrtc::Error> {
    let pc = create_peer_connection(&cfg.ice_config).await?;
    let (video_dc, control_dc, audio_dc, input_dc) = create_viewer_channels(&pc).await?;
    let stop_flag = Arc::new(AtomicBool::new(false));
    let (ctrl_tx, mut ctrl_rx) = tokio_mpsc::channel::<P2pControlMessage>(256);
    let (in_tx, mut in_rx) = tokio_mpsc::channel::<P2pControlMessage>(256);
    let recorder = Arc::new(TokioMutex::new(None::<SessionRecorder>));
    let recording_active = Arc::new(AtomicBool::new(false));
    let screenshot_pending = Arc::new(AtomicBool::new(false));
    let audio_muted = Arc::new(AtomicBool::new(!permissions.allow_audio));
    let pending_file_confirms = Arc::new(TokioMutex::new(HashMap::new()));

    let pc_state = Arc::clone(&pc);
    let evt_state = evt_tx.clone();
    let ctx_state = egui_ctx.clone();
    let stop_state = Arc::clone(&stop_flag);
    let has_turn = !cfg.ice_config.turn_server.trim().is_empty();
    let peer_state = host_id.clone();

    attach_ice_and_state_callbacks(&pc, my_id, host_id.clone(), ws_out_tx, move |state| {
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
                RTCPeerConnectionState::Failed => {
                    stop.store(true, Ordering::Relaxed);
                    let _ = evt.send(BackendEvent::TransportState {
                        peer_id,
                        kind: TransportKind::Failed,
                    });
                    let hint = if has_turn {
                        "فشل اتصال WebRTC عبر STUN/TURN."
                    } else {
                        "فشل اتصال WebRTC المباشر — جرّب إضافة خادم TURN في الإعدادات."
                    };
                    let _ = evt.send(BackendEvent::ErrorMessage(hint.into()));
                    ctx.request_repaint();
                }
                RTCPeerConnectionState::Disconnected | RTCPeerConnectionState::Closed => {
                    stop.store(true, Ordering::Relaxed);
                }
                _ => {}
            }
        });
    });

    let evt_video = evt_tx.clone();
    let ctx_video = egui_ctx.clone();
    let peer_video = host_id.clone();
    let reassembler = Arc::new(TokioMutex::new(FrameReassembler::default()));
    let rec_video = Arc::clone(&recorder);
    let rec_active = Arc::clone(&recording_active);
    let shot_pending = Arc::clone(&screenshot_pending);
    let decoding_busy = Arc::new(AtomicBool::new(false));

    video_dc.on_close(Box::new(|| {
        Box::pin(async { warn!("Viewer video DataChannel closed"); })
    }));
    control_dc.on_close(Box::new(|| {
        Box::pin(async { warn!("Viewer control DataChannel closed"); })
    }));
    input_dc.on_close(Box::new(|| {
        Box::pin(async { warn!("Viewer input DataChannel closed"); })
    }));
    audio_dc.on_close(Box::new(|| {
        Box::pin(async { warn!("Viewer audio DataChannel closed"); })
    }));

    video_dc.on_message(Box::new(move |msg: DataChannelMessage| {
        let reasm = Arc::clone(&reassembler);
        let evt = evt_video.clone();
        let ctx = ctx_video.clone();
        let peer_id = peer_video.clone();
        let rec = Arc::clone(&rec_video);
        let rec_on = Arc::clone(&rec_active);
        let shot = Arc::clone(&shot_pending);
        let busy = Arc::clone(&decoding_busy);
        Box::pin(async move {
            let jpeg_opt = {
                let mut guard = reasm.lock().await;
                guard.push(&msg.data)
            };
            if let Some(jpeg) = jpeg_opt {
                if rec_on.load(Ordering::Relaxed) {
                    if let Some(r) = rec.lock().await.as_mut() {
                        r.write_jpeg_frame(&jpeg);
                    }
                }
                if shot.swap(false, Ordering::AcqRel) {
                    let shot_bytes = jpeg.clone();
                    let evt_shot = evt.clone();
                    let ctx_shot = ctx.clone();
                    tokio::task::spawn_blocking(move || {
                        let dir = default_browse_dir().join("DeskLink_Screenshots");
                        match std::fs::create_dir_all(&dir) {
                            Ok(()) => {
                                let ts = std::time::SystemTime::now()
                                    .duration_since(std::time::UNIX_EPOCH)
                                    .map(|d| d.as_secs())
                                    .unwrap_or(0);
                                let path = dir.join(format!("screenshot_{ts}.jpg"));
                                match std::fs::write(&path, &shot_bytes) {
                                    Ok(()) => {
                                        let _ = evt_shot.send(BackendEvent::ScreenshotSaved(path));
                                    }
                                    Err(err) => {
                                        let _ = evt_shot.send(BackendEvent::ErrorMessage(format!(
                                            "فشل حفظ اللقطة: {err}"
                                        )));
                                    }
                                }
                            }
                            Err(err) => {
                                let _ = evt_shot.send(BackendEvent::ErrorMessage(format!(
                                    "تعذر إنشاء مجلد اللقطات: {err}"
                                )));
                            }
                        }
                        ctx_shot.request_repaint();
                    });
                }
                if busy.swap(true, Ordering::AcqRel) {
                    return;
                }
                let busy_done = Arc::clone(&busy);
                tokio::task::spawn_blocking(move || {
                    if let Ok(img) =
                        image::load_from_memory_with_format(&jpeg, image::ImageFormat::Jpeg)
                    {
                        let rgba = img.to_rgba8();
                        let width = rgba.width();
                        let height = rgba.height();
                        let _ = evt.send(BackendEvent::RemoteFrame {
                            peer_id,
                            width,
                            height,
                            rgba: rgba.into_raw(),
                        });
                        ctx.request_repaint();
                    }
                    busy_done.store(false, Ordering::Release);
                });
            }
        })
    }));

    let dc_in_send = Arc::clone(&input_dc);
    let stop_in_send = Arc::clone(&stop_flag);
    let input_open = Arc::new(AtomicBool::new(false));
    let input_open_cb = Arc::clone(&input_open);
    input_dc.on_open(Box::new(move || {
        Box::pin(async move {
            input_open_cb.store(true, Ordering::Release);
            info!("Viewer input DataChannel opened");
            while !stop_in_send.load(Ordering::Relaxed) {
                let Some(ctrl) = in_rx.recv().await else {
                    break;
                };
                if let Ok(json) = serde_json::to_string(&ctrl) {
                    if let Err(err) = dc_in_send.send_text(json).await {
                        warn!(%err, "Viewer input DataChannel send_text failed");
                        break;
                    }
                }
            }
        })
    }));

    let dc_ctrl_send = Arc::clone(&control_dc);
    let stop_ctrl_send = Arc::clone(&stop_flag);
    control_dc.on_open(Box::new(move || {
        Box::pin(async move {
            info!("Viewer control DataChannel opened");
            while !stop_ctrl_send.load(Ordering::Relaxed) {
                let Some(ctrl) = ctrl_rx.recv().await else {
                    break;
                };
                if let Ok(json) = serde_json::to_string(&ctrl) {
                    if let Err(err) = dc_ctrl_send.send_text(json).await {
                        warn!(%err, "Viewer control DataChannel send_text failed");
                        break;
                    }
                }
            }
        })
    }));

    let downloads = Arc::new(TokioMutex::new(HashMap::<
        u64,
        (fs::File, PathBuf, u64, u64),
    >::new()));
    let evt_ctrl = evt_tx.clone();
    let ctx_ctrl = egui_ctx.clone();
    let peer_ctrl = host_id.clone();
    let save_dir_dl = cfg.file_save_dir.clone();
    control_dc.on_message(Box::new(move |msg: DataChannelMessage| {
        let downloads = Arc::clone(&downloads);
        let evt = evt_ctrl.clone();
        let ctx = ctx_ctrl.clone();
        let peer_id = peer_ctrl.clone();
        let save_dir = save_dir_dl.clone();
        Box::pin(async move {
            let Ok(ctrl) = serde_json::from_slice::<P2pControlMessage>(&msg.data) else {
                return;
            };
            handle_viewer_control_message(&peer_id, ctrl, &downloads, &save_dir, &evt, &ctx)
                .await;
        })
    }));

    let audio_play_tx = spawn_audio_playback_thread(
        Arc::clone(&audio_muted),
        Arc::clone(&stop_flag),
        Some(cfg.audio_output_device.clone()),
    );
    audio_dc.on_message(Box::new(move |msg: DataChannelMessage| {
        let tx = audio_play_tx.clone();
        Box::pin(async move {
            let _ = tx.send(msg.data.to_vec());
        })
    }));

    let offer = pc.create_offer(None).await?;
    let offer_sdp = offer.sdp.clone();
    pc.set_local_description(offer).await?;

    let sess = ActiveSession {
        stop_flag,
        pc,
        remote_desc_set: false,
        pending_ice: Vec::new(),
        control_tx: Some(ctrl_tx),
        input_tx: Some(in_tx),
        input_open,
        recorder,
        recording_active,
        screenshot_pending,
        audio_muted,
        _wallpaper_guard: None,
        pending_file_confirms,
    };

    Ok((sess, offer_sdp))
}

#[allow(clippy::too_many_arguments)]

async fn handle_viewer_control_message(
    peer_id: &DeviceId,
    ctrl: P2pControlMessage,
    downloads: &Arc<TokioMutex<HashMap<u64, (fs::File, PathBuf, u64, u64)>>>,
    save_dir: &Path,
    evt_tx: &std_mpsc::Sender<BackendEvent>,
    egui_ctx: &egui::Context,
) {
    match ctrl {
        P2pControlMessage::ListDirResponse {
            path,
            entries,
            error,
        } => {
            let _ = evt_tx.send(BackendEvent::RemoteDirListed {
                peer_id: peer_id.clone(),
                path,
                entries,
                error,
            });
            egui_ctx.request_repaint();
        }
        P2pControlMessage::FileChunk {
            transfer_id,
            file_name,
            total_size,
            data,
            ..
        } => {
            let mut guard = downloads.lock().await;
            if !guard.contains_key(&transfer_id) {
                let _ = fs::create_dir_all(save_dir);
                let safe_name = sanitize_file_name(&file_name);
                let dest_path = save_dir.join(safe_name);
                match fs::File::create(&dest_path) {
                    Ok(file) => {
                        guard.insert(transfer_id, (file, dest_path, 0, total_size));
                    }
                    Err(err) => {
                        tracing::error!(%err, path = %dest_path.display(), "Failed to create download file");
                        let _ = evt_tx.send(BackendEvent::FileTransferFailed {
                            peer_id: peer_id.clone(),
                            message: format!("تعذر إنشاء ملف التحميل: {err}"),
                        });
                        egui_ctx.request_repaint();
                        return;
                    }
                }
            }
            let Some(entry) = guard.get_mut(&transfer_id) else {
                return;
            };
            if entry.0.write_all(&data).is_ok() {
                entry.2 += data.len() as u64;
                let _ = evt_tx.send(BackendEvent::FileProgress {
                    peer_id: peer_id.clone(),
                    file_name,
                    transferred: entry.2,
                    total: entry.3,
                    is_upload: false,
                });
                egui_ctx.request_repaint();
            }
        }
        P2pControlMessage::FileTransferComplete {
            transfer_id,
            file_name,
        } => {
            let saved_path = downloads
                .lock()
                .await
                .remove(&transfer_id)
                .map(|(_, p, _, _)| p);
            let _ = evt_tx.send(BackendEvent::FileTransferDone {
                peer_id: peer_id.clone(),
                file_name,
                saved_path,
            });
            egui_ctx.request_repaint();
        }
        P2pControlMessage::FileTransferError {
            transfer_id,
            message,
        } => {
            downloads.lock().await.remove(&transfer_id);
            let _ = evt_tx.send(BackendEvent::FileTransferFailed {
                peer_id: peer_id.clone(),
                message,
            });
            egui_ctx.request_repaint();
        }
        P2pControlMessage::Pong { ts_ms } => {
            let now_ms = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_millis() as u64)
                .unwrap_or(ts_ms);
            let rtt_ms = now_ms.saturating_sub(ts_ms).min(9999) as u32;
            let _ = evt_tx.send(BackendEvent::PingRtt {
                peer_id: peer_id.clone(),
                rtt_ms,
            });
            egui_ctx.request_repaint();
        }
        P2pControlMessage::SystemStatsResponse { stats } => {
            let _ = evt_tx.send(BackendEvent::SystemStatsReceived {
                peer_id: peer_id.clone(),
                stats,
            });
            egui_ctx.request_repaint();
        }
        P2pControlMessage::KillProcessResponse { pid, ok, message } => {
            let _ = evt_tx.send(BackendEvent::ProcessKilled {
                peer_id: peer_id.clone(),
                pid,
                ok,
                message,
            });
            egui_ctx.request_repaint();
        }
        P2pControlMessage::TerminalOutput {
            stdout,
            stderr,
            exit_code,
        } => {
            let _ = evt_tx.send(BackendEvent::TerminalOutputReceived {
                peer_id: peer_id.clone(),
                stdout,
                stderr,
                exit_code,
            });
            egui_ctx.request_repaint();
        }
        P2pControlMessage::ClipboardImage { png_bytes, .. } => {
            tokio::task::spawn_blocking(move || apply_remote_clipboard_image(png_bytes));
        }
        P2pControlMessage::PrintFileRequest { file_name, data } => {
            tokio::task::spawn_blocking(move || trigger_local_print(&file_name, &data));
        }
        _ => {}
    }
}
