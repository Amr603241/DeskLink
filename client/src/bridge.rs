use crate::audio::{spawn_audio_capture_thread, spawn_audio_playback_thread};
use crate::capture::{encode_quality_flag, spawn_capture_thread};
use crate::discovery::{scan_lan_tcp_peers, spawn_lan_discovery};
use crate::input_inject::{spawn_input_thread, InputCommand};
use crate::recorder::SessionRecorder;
use crate::wallpaper::WallpaperGuard;
use crate::webrtc_peer::{
    attach_ice_and_state_callbacks, create_peer_connection, create_viewer_channels,
    detect_transport_kind, fragment_video_frame, make_ice_init, FrameReassembler, IceConfig,
    TransportKind,
};
use bytes::Bytes;
use common::{
    DeviceId, FileEntry, P2pControlMessage, SessionPermissions, SignalMessage, StreamQuality,
    FILE_CHUNK_SIZE,
};
use eframe::egui;
use futures_util::{SinkExt, StreamExt};
use std::collections::HashMap;
use std::fs;
use std::io::Write;
use std::net::SocketAddr;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicU8, AtomicUsize, Ordering};
use std::sync::{mpsc as std_mpsc, Arc};
use std::thread;
use std::time::Duration;
use tokio::net::TcpListener;
use tokio::sync::{mpsc as tokio_mpsc, Mutex as TokioMutex, RwLock};
use tokio_tungstenite::{connect_async, tungstenite::Message};
use tracing::{info, warn};
use webrtc::data_channel::data_channel_message::DataChannelMessage;
use webrtc::data_channel::RTCDataChannel;
use webrtc::ice_transport::ice_candidate::RTCIceCandidateInit;
use webrtc::peer_connection::peer_connection_state::RTCPeerConnectionState;
use webrtc::peer_connection::sdp::session_description::RTCSessionDescription;
use webrtc::peer_connection::RTCPeerConnection;

static NEXT_TRANSFER_ID: AtomicU64 = AtomicU64::new(1);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ServerStatus {
    Disconnected,
    Connecting,
    Connected(DeviceId),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionRole {
    Host,
    Viewer,
}

#[derive(Debug)]
pub enum UiCommand {
    ConnectServer(String),
    SetDeviceName(String),
    SetUnattendedPassword(Option<String>),
    SetAccessControl {
        enabled: bool,
        whitelist: Vec<DeviceId>,
    },
    SetIceConfig(IceConfig),
    SetRuntimePrefs {
        file_save_dir: PathBuf,
        recording_dir: PathBuf,
        hide_wallpaper: bool,
        confirm_file_receive: bool,
        lan_discovery: bool,
        remote_printer_enabled: bool,
        selected_printer: String,
        audio_output_device: String,
    },
    CheckForUpdates,
    RefreshPortForwarding,
    RefreshPrinters,
    RefreshAudioDevices,
    ImportLicenseFile,
    RefreshNetworkEndpoints,
    ConnectTailscaleOneClick,
    SetNetworkPrefs {
        prefer_tailscale: bool,
        auto_refresh_endpoints: bool,
    },
    SmartConnect {
        target: DeviceId,
        password_hash: Option<String>,
        remote_lan_ip: Option<String>,
        remote_tailscale_ip: Option<String>,
    },
    RespondFileConfirm {
        peer_id: DeviceId,
        transfer_id: u64,
        accept: bool,
    },
    RequestSession {
        target: DeviceId,
        password_hash: Option<String>,
    },
    RespondRequest {
        caller: DeviceId,
        accept: bool,
        permissions: SessionPermissions,
    },
    SendChat {
        to: DeviceId,
        text: String,
    },
    SendClipboard {
        to: DeviceId,
        text: String,
    },
    SendControl {
        peer_id: DeviceId,
        msg: P2pControlMessage,
    },
    UploadFile {
        peer_id: DeviceId,
        local_path: PathBuf,
    },
    ToggleRecording {
        peer_id: DeviceId,
        enable: bool,
    },
    SaveScreenshot {
        peer_id: DeviceId,
    },
    DisconnectSession(DeviceId),
    DisconnectAll,
}

#[derive(Debug)]
pub enum BackendEvent {
    ConnectionState(ServerStatus),
    TransportState {
        peer_id: DeviceId,
        kind: TransportKind,
    },
    DiscoveredPeer {
        id: DeviceId,
        name: String,
        addr: SocketAddr,
    },
    IncomingRequest {
        from: DeviceId,
        caller_name: String,
    },
    SessionStarted {
        role: SessionRole,
        peer_id: DeviceId,
        permissions: SessionPermissions,
    },
    SessionEnded {
        peer_id: DeviceId,
        reason: Option<String>,
    },
    RemoteFrame {
        peer_id: DeviceId,
        width: u32,
        height: u32,
        rgba: Vec<u8>,
    },
    ChatReceived {
        peer_id: DeviceId,
        sender_name: String,
        text: String,
    },
    ClipboardReceived {
        text: String,
    },
    WhiteboardStrokeReceived {
        peer_id: DeviceId,
        points: Vec<(f32, f32)>,
        color: [u8; 3],
    },
    WhiteboardCleared {
        peer_id: DeviceId,
    },
    PrivacyModeChanged {
        peer_id: DeviceId,
        enabled: bool,
    },
    RecordingSaved {
        #[allow(dead_code)]
        peer_id: DeviceId,
        path: PathBuf,
    },
    ScreenshotSaved(PathBuf),
    IncomingFileConfirm {
        peer_id: DeviceId,
        transfer_id: u64,
        file_name: String,
        total_size: u64,
    },
    UpdateCheckResult(String),
    NetworkInfo(crate::port_forward::NetworkStatus),
    PrintersListed(Vec<String>),
    AudioDevicesListed(Vec<String>),
    LicenseFileLoaded(Result<String, String>),
    RemoteDirListed {
        peer_id: DeviceId,
        path: String,
        entries: Vec<FileEntry>,
        error: Option<String>,
    },
    FileProgress {
        peer_id: DeviceId,
        file_name: String,
        transferred: u64,
        total: u64,
        is_upload: bool,
    },
    FileTransferDone {
        peer_id: DeviceId,
        file_name: String,
        saved_path: Option<PathBuf>,
    },
    FileTransferFailed {
        peer_id: DeviceId,
        message: String,
    },
    SystemStatsReceived {
        peer_id: DeviceId,
        stats: common::SystemStats,
    },
    ProcessKilled {
        peer_id: DeviceId,
        pid: u32,
        ok: bool,
        message: String,
    },
    NetworkEndpointsUpdated(crate::net_auto::NetworkEndpoints),
    TailscaleConnectResult {
        ok: bool,
        message: String,
        endpoints: crate::net_auto::NetworkEndpoints,
    },
    SessionRouteSelected {
        peer_id: DeviceId,
        route: crate::net_auto::RouteKind,
    },
    ErrorMessage(String),
}

struct ActiveSession {
    stop_flag: Arc<AtomicBool>,
    pc: Arc<RTCPeerConnection>,
    remote_desc_set: bool,
    pending_ice: Vec<RTCIceCandidateInit>,
    control_tx: Option<tokio_mpsc::Sender<P2pControlMessage>>,
    input_tx: Option<tokio_mpsc::Sender<P2pControlMessage>>,
    input_open: Arc<AtomicBool>,
    recorder: Arc<TokioMutex<Option<SessionRecorder>>>,
    recording_active: Arc<AtomicBool>,
    screenshot_pending: Arc<AtomicBool>,
    audio_muted: Arc<AtomicBool>,
    _wallpaper_guard: Option<WallpaperGuard>,
    pending_file_confirms: Arc<TokioMutex<HashMap<u64, (String, Vec<Vec<u8>>, Option<bool>)>>>,
}

#[derive(Clone)]
struct BackendConfig {
    device_name: String,
    preferred_id: Option<DeviceId>,
    unattended_hash: Option<String>,
    acl_enabled: bool,
    acl_whitelist: Vec<DeviceId>,
    ice_config: IceConfig,
    file_save_dir: PathBuf,
    recording_dir: PathBuf,
    hide_wallpaper: bool,
    confirm_file_receive: bool,
    remote_printer_enabled: bool,
    selected_printer: String,
    audio_output_device: String,
    prefer_tailscale: bool,
    auto_refresh_endpoints: bool,
}

/// Starts the background Tokio runtime thread and returns `(cmd_tx, event_rx)`.
pub fn start_backend(
    egui_ctx: egui::Context,
    initial_device_name: String,
    initial_preferred_id: Option<DeviceId>,
    initial_ice: IceConfig,
) -> (
    tokio_mpsc::UnboundedSender<UiCommand>,
    std_mpsc::Receiver<BackendEvent>,
) {
    let (cmd_tx, mut cmd_rx) = tokio_mpsc::unbounded_channel::<UiCommand>();
    let (evt_tx, evt_rx) = std_mpsc::channel::<BackendEvent>();

    thread::spawn(move || {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .expect("failed to build Tokio runtime");

        rt.block_on(async move {
            let lan_id = Arc::new(RwLock::new(None));
            let lan_name = Arc::new(RwLock::new(initial_device_name.clone()));
            let lan_enabled = Arc::new(AtomicBool::new(true));
            let lan_peers: Arc<RwLock<HashMap<DeviceId, SocketAddr>>> =
                Arc::new(RwLock::new(HashMap::new()));

            let evt_lan = evt_tx.clone();
            let ctx_lan = egui_ctx.clone();
            let lan_peers_cb = Arc::clone(&lan_peers);
            spawn_lan_discovery(
                Arc::clone(&lan_id),
                Arc::clone(&lan_name),
                Arc::clone(&lan_enabled),
                move |id, name, addr| {
                    if let Ok(mut map) = lan_peers_cb.try_write() {
                        map.insert(id.clone(), addr);
                    }
                    let _ = evt_lan.send(BackendEvent::DiscoveredPeer { id, name, addr });
                    ctx_lan.request_repaint();
                },
            );

            let mut pending_lan_connect: Option<(DeviceId, Option<String>)> = None;

            // Always start embedded local signaling server (0.0.0.0:9000) & auto-open ports
            let embedded_listening = match TcpListener::bind("0.0.0.0:9000").await {
                Ok(listener) => {
                    info!("Starting embedded DeskLink signaling server on 0.0.0.0:9000");
                    let state = Arc::new(server::state::AppState::new());
                    tokio::spawn(server::run_server(listener, state));
                    true
                }
                Err(_) => false,
            };
            {
                let evt_net = evt_tx.clone();
                let ctx_net = egui_ctx.clone();
                tokio::spawn(async move {
                    let st = crate::port_forward::run_auto_port_opening(9000, embedded_listening).await;
                    let _ = evt_net.send(BackendEvent::NetworkInfo(st));
                    ctx_net.request_repaint();
                });
            }

            let local_endpoints = Arc::new(RwLock::new(crate::net_auto::NetworkEndpoints::default()));
            let prefer_tailscale_flag = Arc::new(AtomicBool::new(true));
            let auto_refresh_flag = Arc::new(AtomicBool::new(true));
            let signaling_ok_flag = Arc::new(AtomicBool::new(false));
            {
                let ep_store = local_endpoints.clone();
                let evt_ep = evt_tx.clone();
                let ctx_ep = egui_ctx.clone();
                let auto_flag = auto_refresh_flag.clone();
                let sig_flag = signaling_ok_flag.clone();
                tokio::spawn(async move {
                    let mut first = true;
                    loop {
                        if first || auto_flag.load(Ordering::Relaxed) {
                            first = false;
                            let sig_ok = sig_flag.load(Ordering::Relaxed);
                            if let Ok(ep) = tokio::task::spawn_blocking(move || {
                                crate::net_auto::detect_network_endpoints(sig_ok)
                            })
                            .await
                            {
                                *ep_store.write().await = ep.clone();
                                let _ = evt_ep.send(BackendEvent::NetworkEndpointsUpdated(ep));
                                ctx_ep.request_repaint();
                            }
                        }
                        tokio::time::sleep(Duration::from_secs(20)).await;
                    }
                });
            }

            let mut server_url = "ws://127.0.0.1:9000".to_string();
            let mut cfg = BackendConfig {
                device_name: initial_device_name,
                preferred_id: initial_preferred_id,
                unattended_hash: None,
                acl_enabled: false,
                acl_whitelist: Vec::new(),
                ice_config: initial_ice,
                file_save_dir: received_files_dir(),
                recording_dir: default_browse_dir().join("DeskLink_Recordings"),
                hide_wallpaper: false,
                confirm_file_receive: false,
                remote_printer_enabled: true,
                selected_printer: String::new(),
                audio_output_device: String::new(),
                prefer_tailscale: true,
                auto_refresh_endpoints: true,
            };

            while let Some(cmd) = cmd_rx.recv().await {
                match cmd {
                    UiCommand::ConnectServer(url) => {
                        server_url = url;
                    }
                    UiCommand::SetDeviceName(name) => {
                        cfg.device_name = name.clone();
                        *lan_name.write().await = name;
                        continue;
                    }
                    UiCommand::SetUnattendedPassword(hash) => {
                        cfg.unattended_hash = hash;
                        continue;
                    }
                    UiCommand::SetAccessControl { enabled, whitelist } => {
                        cfg.acl_enabled = enabled;
                        cfg.acl_whitelist = whitelist;
                        continue;
                    }
                    UiCommand::SetIceConfig(ice) => {
                        cfg.ice_config = ice;
                        continue;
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
                        continue;
                    }
                    UiCommand::CheckForUpdates => {
                        let evt = evt_tx.clone();
                        let ctx = egui_ctx.clone();
                        tokio::spawn(async move {
                            let msg = perform_http_update_check().await;
                            let _ = evt.send(BackendEvent::UpdateCheckResult(msg));
                            ctx.request_repaint();
                        });
                        continue;
                    }
                    UiCommand::RefreshPortForwarding => {
                        let evt = evt_tx.clone();
                        let ctx = egui_ctx.clone();
                        tokio::spawn(async move {
                            let st = crate::port_forward::run_auto_port_opening(9000, true).await;
                            let _ = evt.send(BackendEvent::NetworkInfo(st));
                            ctx.request_repaint();
                        });
                        continue;
                    }
                    UiCommand::RefreshPrinters => {
                        let evt = evt_tx.clone();
                        let ctx = egui_ctx.clone();
                        tokio::task::spawn_blocking(move || {
                            let list = crate::storage::list_windows_printers();
                            let _ = evt.send(BackendEvent::PrintersListed(list));
                            ctx.request_repaint();
                        });
                        continue;
                    }
                    UiCommand::RefreshAudioDevices => {
                        let evt = evt_tx.clone();
                        let ctx = egui_ctx.clone();
                        tokio::task::spawn_blocking(move || {
                            let list = crate::audio::list_audio_output_devices();
                            let _ = evt.send(BackendEvent::AudioDevicesListed(list));
                            ctx.request_repaint();
                        });
                        continue;
                    }
                    _ => {}
                }

                loop {
                    match run_signaling_session(
                        &server_url,
                        &mut cfg,
                        &lan_id,
                        &lan_name,
                        &lan_enabled,
                        &lan_peers,
                        &local_endpoints,
                        &prefer_tailscale_flag,
                        &auto_refresh_flag,
                        &signaling_ok_flag,
                        &mut pending_lan_connect,
                        &mut cmd_rx,
                        &evt_tx,
                        &egui_ctx,
                    )
                    .await
                    {
                        SessionExit::ReconnectTo(next_url) => {
                            server_url = next_url;
                        }
                        SessionExit::Dropped => {
                            // Auto-reconnect after 3 seconds unless a new ConnectServer arrives
                            tokio::time::sleep(Duration::from_secs(3)).await;
                        }
                        SessionExit::Shutdown => break,
                    }
                }
            }
        });
    });

    (cmd_tx, evt_rx)
}

enum SessionExit {
    ReconnectTo(String),
    Dropped,
    Shutdown,
}

async fn run_signaling_session(
    server_url: &str,
    cfg: &mut BackendConfig,
    lan_id: &Arc<RwLock<Option<DeviceId>>>,
    lan_name: &Arc<RwLock<String>>,
    lan_enabled: &Arc<AtomicBool>,
    lan_peers: &Arc<RwLock<HashMap<DeviceId, SocketAddr>>>,
    local_endpoints: &Arc<RwLock<crate::net_auto::NetworkEndpoints>>,
    prefer_tailscale_flag: &Arc<AtomicBool>,
    auto_refresh_flag: &Arc<AtomicBool>,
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
                    UiCommand::SetAccessControl { enabled, whitelist } => {
                        cfg.acl_enabled = enabled;
                        cfg.acl_whitelist = whitelist;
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
                            let msg = perform_http_update_check().await;
                            let _ = evt.send(BackendEvent::UpdateCheckResult(msg));
                            ctx.request_repaint();
                        });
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
                    } => {
                        cfg.prefer_tailscale = prefer_tailscale;
                        cfg.auto_refresh_endpoints = auto_refresh_endpoints;
                        prefer_tailscale_flag.store(prefer_tailscale, Ordering::Relaxed);
                        auto_refresh_flag.store(auto_refresh_endpoints, Ordering::Relaxed);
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
                            if let P2pControlMessage::SetAudioMuted(muted) = msg {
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
                                if cfg.unattended_hash.as_deref() == Some(incoming_hash.as_str()) {
                                    if let Some(id) = my_id.clone() {
                                        let permissions = SessionPermissions::from_profile(
                                            common::PermissionProfile::FullAccess,
                                        );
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
                            if let Some(sess) = sessions.remove(&from) {
                                sess.stop_flag.store(true, Ordering::Relaxed);
                                let _ = sess.pc.close().await;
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

async fn start_viewer_webrtc(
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
async fn start_host_webrtc(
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
    let uploads = Arc::new(TokioMutex::new(HashMap::<u64, fs::File>::new()));
    let frame_seq = Arc::new(AtomicU32::new(1));

    let stop_dc = Arc::clone(&stop_flag);
    let mon_dc = Arc::clone(&monitor_index);
    let qual_dc = Arc::clone(&quality_flag);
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
                        let (frame_tx, mut frame_rx) = tokio::sync::watch::channel(None);
                        spawn_capture_thread(frame_tx, Arc::clone(&stop), mon, qual);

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
        P2pControlMessage::SetQuality(q) => {
            quality_flag.store(encode_quality_flag(q), Ordering::Relaxed);
        }
        P2pControlMessage::SetPrivacyMode(enabled) => {
            if permissions.allow_system_control {
                let _ = evt_tx.send(BackendEvent::PrivacyModeChanged {
                    peer_id: peer_id.clone(),
                    enabled,
                });
                egui_ctx.request_repaint();
            }
        }
        P2pControlMessage::SetAudioMuted(_) => {}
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
        P2pControlMessage::ListDirResponse { .. }
        | P2pControlMessage::SystemStatsResponse { .. }
        | P2pControlMessage::KillProcessResponse { .. } => {}
    }
}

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
        _ => {}
    }
}

#[cfg(target_os = "windows")]
fn pick_and_read_license_file() -> Result<String, String> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x08000000;
    let ps = "Add-Type -AssemblyName System.Windows.Forms; $d = New-Object System.Windows.Forms.OpenFileDialog; $d.Filter = 'DeskLink License (*.lic;*.txt;*.key)|*.lic;*.txt;*.key|All files (*.*)|*.*'; if ($d.ShowDialog() -eq 'OK') { Write-Output $d.FileName }";
    let out = std::process::Command::new("powershell")
        .args(["-NoProfile", "-Command", ps])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|e| format!("تعذر فتح نافذة اختيار الملف: {e}"))?;
    let path = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if path.is_empty() {
        return Err("تم إلغاء استيراد ملف الترخيص".into());
    }
    let content = std::fs::read_to_string(&path)
        .map_err(|e| format!("تعذر قراءة ملف الترخيص: {e}"))?;
    let trimmed = content.trim().to_string();
    if trimmed.is_empty() {
        return Err("ملف الترخيص فارغ".into());
    }
    Ok(trimmed)
}

#[cfg(not(target_os = "windows"))]
fn pick_and_read_license_file() -> Result<String, String> {
    Err("استيراد ملف الترخيص متاح عبر النافذة على Windows فقط".into())
}

async fn send_dc_control(dc: &Arc<RTCDataChannel>, msg: &P2pControlMessage) {
    if let Ok(json) = serde_json::to_string(msg) {
        let _ = dc.send_text(json).await;
    }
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
        if let Some(from) = my_id {
            let msg = SignalMessage::Disconnect {
                from: from.clone(),
                to: peer_id.clone(),
                reason,
            };
            let _ = send_ws(ws_tx, &msg).await;
        }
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

async fn stream_file_upload(
    peer_id: DeviceId,
    local_path: PathBuf,
    ctrl_tx: tokio_mpsc::Sender<P2pControlMessage>,
    evt_tx: std_mpsc::Sender<BackendEvent>,
    egui_ctx: egui::Context,
) {
    let file_name = local_path
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| "file.bin".into());

    let Ok(bytes) = tokio::fs::read(&local_path).await else {
        let _ = evt_tx.send(BackendEvent::FileTransferFailed {
            peer_id,
            message: format!("تعذر قراءة الملف: {}", local_path.display()),
        });
        egui_ctx.request_repaint();
        return;
    };

    let transfer_id = NEXT_TRANSFER_ID.fetch_add(1, Ordering::Relaxed);
    let total_size = bytes.len() as u64;
    let mut offset: u64 = 0;

    for chunk in bytes.chunks(FILE_CHUNK_SIZE) {
        let msg = P2pControlMessage::FileChunk {
            transfer_id,
            file_name: file_name.clone(),
            offset,
            total_size,
            data: chunk.to_vec(),
        };
        if ctrl_tx.send(msg).await.is_err() {
            let _ = evt_tx.send(BackendEvent::FileTransferFailed {
                peer_id,
                message: "انقطع الاتصال أثناء رفع الملف".into(),
            });
            egui_ctx.request_repaint();
            return;
        }
        offset += chunk.len() as u64;
        let _ = evt_tx.send(BackendEvent::FileProgress {
            peer_id: peer_id.clone(),
            file_name: file_name.clone(),
            transferred: offset,
            total: total_size,
            is_upload: true,
        });
        egui_ctx.request_repaint();
    }

    let _ = ctrl_tx
        .send(P2pControlMessage::FileTransferComplete {
            transfer_id,
            file_name: file_name.clone(),
        })
        .await;
    let _ = evt_tx.send(BackendEvent::FileTransferDone {
        peer_id,
        file_name,
        saved_path: None,
    });
    egui_ctx.request_repaint();
}

async fn stream_host_file_download(path_str: &str, dc_out: Arc<RTCDataChannel>) {
    let path = PathBuf::from(path_str);
    let transfer_id = NEXT_TRANSFER_ID.fetch_add(1, Ordering::Relaxed);

    if !is_safe_host_path(&path) {
        let err = P2pControlMessage::FileTransferError {
            transfer_id,
            message: "تم رفض الوصول إلى هذا المسار لحماية ملفات النظام".into(),
        };
        send_dc_control(&dc_out, &err).await;
        return;
    }

    let Ok(bytes) = tokio::fs::read(&path).await else {
        let err = P2pControlMessage::FileTransferError {
            transfer_id,
            message: format!("تعذر قراءة الملف: {path_str}"),
        };
        send_dc_control(&dc_out, &err).await;
        return;
    };

    let file_name = path
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| "download.bin".into());
    let total_size = bytes.len() as u64;
    let mut offset: u64 = 0;

    for chunk in bytes.chunks(FILE_CHUNK_SIZE) {
        let msg = P2pControlMessage::FileChunk {
            transfer_id,
            file_name: file_name.clone(),
            offset,
            total_size,
            data: chunk.to_vec(),
        };
        send_dc_control(&dc_out, &msg).await;
        offset += chunk.len() as u64;
    }

    let done = P2pControlMessage::FileTransferComplete {
        transfer_id,
        file_name,
    };
    send_dc_control(&dc_out, &done).await;
}

fn list_host_directory(raw_path: &str) -> P2pControlMessage {
    let path = if raw_path.trim().is_empty() {
        default_browse_dir()
    } else {
        PathBuf::from(raw_path)
    };

    if !is_safe_host_path(&path) {
        return P2pControlMessage::ListDirResponse {
            path: path.to_string_lossy().to_string(),
            entries: Vec::new(),
            error: Some("المسار محظور لحماية ملفات النظام".into()),
        };
    }

    match read_dir_entries(&path) {
        Ok(entries) => P2pControlMessage::ListDirResponse {
            path: path.to_string_lossy().to_string(),
            entries,
            error: None,
        },
        Err(err) => P2pControlMessage::ListDirResponse {
            path: path.to_string_lossy().to_string(),
            entries: Vec::new(),
            error: Some(err.to_string()),
        },
    }
}

pub fn read_dir_entries(path: &Path) -> std::io::Result<Vec<FileEntry>> {
    let mut entries = Vec::new();
    for item in fs::read_dir(path)? {
        let Ok(entry) = item else { continue };
        let Ok(meta) = entry.metadata() else { continue };
        entries.push(FileEntry {
            name: entry.file_name().to_string_lossy().to_string(),
            is_dir: meta.is_dir(),
            size: if meta.is_dir() { 0 } else { meta.len() },
        });
    }
    entries.sort_by(|a, b| {
        b.is_dir
            .cmp(&a.is_dir)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    Ok(entries)
}

pub fn default_browse_dir() -> PathBuf {
    std::env::var_os("USERPROFILE")
        .map(PathBuf::from)
        .filter(|p| p.exists())
        .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")))
}

pub fn received_files_dir() -> PathBuf {
    default_browse_dir().join("DeskLink_Received")
}

fn sanitize_file_name(name: &str) -> String {
    Path::new(name)
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "received_file.bin".to_string())
}

fn get_or_create_upload_file<'a>(
    map: &'a mut HashMap<u64, fs::File>,
    transfer_id: u64,
    file_name: &str,
    save_dir: &Path,
) -> Option<&'a mut fs::File> {
    if !map.contains_key(&transfer_id) {
        fs::create_dir_all(save_dir).ok()?;
        let dest = save_dir.join(sanitize_file_name(file_name));
        let file = fs::File::create(dest).ok()?;
        map.insert(transfer_id, file);
    }
    map.get_mut(&transfer_id)
}

async fn ensure_embedded_server(server_url: &str) {
    let trimmed = server_url
        .trim_start_matches("ws://")
        .trim_start_matches("wss://")
        .split('/')
        .next()
        .unwrap_or("127.0.0.1:9000");

    let mut parts = trimmed.split(':');
    let host = parts.next().unwrap_or("127.0.0.1");
    let port: u16 = parts.next().and_then(|p| p.parse().ok()).unwrap_or(9000);

    if host != "127.0.0.1" && !host.eq_ignore_ascii_case("localhost") {
        return;
    }

    let bind_addr = format!("0.0.0.0:{port}");
    if let Ok(listener) = TcpListener::bind(&bind_addr).await {
        info!(%bind_addr, "Starting embedded DeskLink signaling server");
        let state = Arc::new(server::state::AppState::new());
        tokio::spawn(server::run_server(listener, state));
    }
}

async fn perform_http_update_check() -> String {
    let Some(raw_url) = option_env!("DESKLINK_UPDATE_URL") else {
        return "لم يتم ضبط رابط خادم التحديثات (DESKLINK_UPDATE_URL) في هذه النسخة.".into();
    };
    let trimmed = raw_url
        .trim()
        .trim_start_matches("http://")
        .trim_start_matches("https://");
    let (host_port, path) = match trimmed.split_once('/') {
        Some((hp, p)) => (hp, format!("/{p}")),
        None => (trimmed, "/".to_string()),
    };
    let addr = if host_port.contains(':') {
        host_port.to_string()
    } else {
        format!("{host_port}:80")
    };

    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let Ok(Ok(mut stream)) =
        tokio::time::timeout(Duration::from_secs(5), tokio::net::TcpStream::connect(&addr)).await
    else {
        return format!("تعذر الاتصال بخادم التحديثات ({addr}) — تحقق من الإنترنت.");
    };

    let req = format!("GET {path} HTTP/1.1\r\nHost: {host_port}\r\nConnection: close\r\n\r\n");
    if stream.write_all(req.as_bytes()).await.is_err() {
        return "فشل إرسال طلب التحقق من التحديثات.".into();
    }

    let mut buf = Vec::new();
    let _ = tokio::time::timeout(Duration::from_secs(5), stream.read_to_end(&mut buf)).await;
    let resp = String::from_utf8_lossy(&buf);
    let first_line = resp.lines().next().unwrap_or("لا يوجد رد");
    format!(
        "الإصدار الحالي: {} — استجابة خادم التحديثات: {}",
        env!("CARGO_PKG_VERSION"),
        first_line
    )
}

fn is_safe_host_path(path: &Path) -> bool {
    if path
        .components()
        .any(|c| matches!(c, Component::ParentDir))
    {
        return false;
    }
    let lower = path.to_string_lossy().to_lowercase();
    let blocked_prefixes = [
        "c:\\windows",
        "c:\\program files",
        "c:\\program files (x86)",
        "c:\\programdata",
        "c:\\$recycle.bin",
    ];
    !blocked_prefixes.iter().any(|p| lower.starts_with(p))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::webrtc_peer::{create_peer_connection, create_viewer_channels, IceConfig};

    #[tokio::test]
    async fn webrtc_input_datachannel_delivers_event() {
        let ice = IceConfig {
            stun_server: String::new(),
            turn_server: String::new(),
            turn_username: String::new(),
            turn_password: String::new(),
            direct_p2p_enabled: true,
        };
        let viewer_pc = create_peer_connection(&ice).await.unwrap();
        let host_pc = create_peer_connection(&ice).await.unwrap();

        let (rx_tx, mut rx_rx) = tokio_mpsc::channel::<P2pControlMessage>(8);
        host_pc.on_data_channel(Box::new(move |dc: Arc<RTCDataChannel>| {
            let label = dc.label().to_string();
            let tx = rx_tx.clone();
            Box::pin(async move {
                if label == "input" || label == "control" {
                    let tx_msg = tx.clone();
                    dc.on_message(Box::new(move |msg: DataChannelMessage| {
                        let tx = tx_msg.clone();
                        Box::pin(async move {
                            if let Ok(ctrl) = serde_json::from_slice::<P2pControlMessage>(&msg.data) {
                                let _ = tx.send(ctrl).await;
                            }
                        })
                    }));
                }
            })
        }));

        let (_v, _c, _a, input_dc) = create_viewer_channels(&viewer_pc).await.unwrap();
        let (open_tx, open_rx) = tokio::sync::oneshot::channel::<()>();
        let open_tx = Arc::new(TokioMutex::new(Some(open_tx)));
        input_dc.on_open(Box::new(move || {
            let open_tx = Arc::clone(&open_tx);
            Box::pin(async move {
                if let Some(tx) = open_tx.lock().await.take() {
                    let _ = tx.send(());
                }
            })
        }));

        let v_pc_ice = Arc::clone(&host_pc);
        viewer_pc.on_ice_candidate(Box::new(move |c| {
            let h = Arc::clone(&v_pc_ice);
            Box::pin(async move {
                if let Some(c) = c {
                    if let Ok(init) = c.to_json() {
                        let _ = h.add_ice_candidate(init).await;
                    }
                }
            })
        }));
        let h_pc_ice = Arc::clone(&viewer_pc);
        host_pc.on_ice_candidate(Box::new(move |c| {
            let v = Arc::clone(&h_pc_ice);
            Box::pin(async move {
                if let Some(c) = c {
                    if let Ok(init) = c.to_json() {
                        let _ = v.add_ice_candidate(init).await;
                    }
                }
            })
        }));

        let offer = viewer_pc.create_offer(None).await.unwrap();
        viewer_pc.set_local_description(offer.clone()).await.unwrap();
        host_pc.set_remote_description(offer).await.unwrap();
        let answer = host_pc.create_answer(None).await.unwrap();
        host_pc.set_local_description(answer.clone()).await.unwrap();
        viewer_pc.set_remote_description(answer).await.unwrap();

        tokio::time::timeout(Duration::from_secs(5), open_rx)
            .await
            .expect("input_dc open timeout")
            .unwrap();

        let sent_msg = P2pControlMessage::Input(common::InputEvent::MouseDown {
            x: 0.42,
            y: 0.73,
            button: common::MouseButton::Left,
        });
        input_dc
            .send_text(serde_json::to_string(&sent_msg).unwrap())
            .await
            .unwrap();

        let received = tokio::time::timeout(Duration::from_secs(5), rx_rx.recv())
            .await
            .expect("host did not receive input_dc message")
            .expect("rx channel closed");

        assert!(matches!(
            received,
            P2pControlMessage::Input(common::InputEvent::MouseDown { button: common::MouseButton::Left, .. })
        ));

        let _ = viewer_pc.close().await;
        let _ = host_pc.close().await;
    }
}
