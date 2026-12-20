mod file_transfer;
mod host_media;
mod signaling;
mod viewer_media;

pub use file_transfer::{default_browse_dir, read_dir_entries, received_files_dir};
use signaling::{run_signaling_session, SessionExit};

use crate::audio::spawn_audio_capture_thread;
use crate::capture::{encode_quality_flag, spawn_capture_thread};
use crate::discovery::{scan_lan_tcp_peers, spawn_lan_discovery};
use crate::input_inject::{spawn_input_thread, InputCommand};
use crate::recorder::SessionRecorder;
use crate::wallpaper::WallpaperGuard;
use crate::webrtc_peer::{
    attach_ice_and_state_callbacks, create_peer_connection, detect_transport_kind,
    fragment_video_frame, make_ice_init, IceConfig, TransportKind,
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
use std::time::{Duration, Instant};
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

pub(super) static NEXT_TRANSFER_ID: AtomicU64 = AtomicU64::new(1);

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
        default_permissions: SessionPermissions,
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
        auto_lock_on_disconnect: bool,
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
    #[allow(dead_code)]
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
    #[allow(dead_code)]
    SaveScreenshot {
        peer_id: DeviceId,
    },
    DisconnectSession(DeviceId),
    DisconnectAll,
    DownloadUpdate {
        asset_url: String,
        expected_size: u64,
    },
    ApplyUpdateAndRestart(PathBuf),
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
        #[allow(dead_code)]
        ok: bool,
        message: String,
        endpoints: crate::net_auto::NetworkEndpoints,
    },
    SessionRouteSelected {
        peer_id: DeviceId,
        route: crate::net_auto::RouteKind,
    },
    AutoUpdateAvailable(crate::updater::UpdateInfo),
    UpdateDownloadProgress {
        downloaded: u64,
        total: u64,
    },
    UpdateReadyToInstall(PathBuf),
    UpdateDownloadFailed(String),
    PingRtt {
        peer_id: DeviceId,
        rtt_ms: u32,
    },
    TerminalOutputReceived {
        peer_id: DeviceId,
        stdout: String,
        stderr: String,
        exit_code: Option<i32>,
    },
    ErrorMessage(String),
}

pub(super) struct ActiveSession {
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
pub(super) struct BackendConfig {
    device_name: String,
    preferred_id: Option<DeviceId>,
    unattended_hash: Option<String>,
    acl_enabled: bool,
    acl_whitelist: Vec<DeviceId>,
    default_permissions: SessionPermissions,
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
    auto_lock_on_disconnect: bool,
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
            {
                let evt_upd = evt_tx.clone();
                let ctx_upd = egui_ctx.clone();
                tokio::spawn(async move {
                    if let Ok(Some(info)) = tokio::task::spawn_blocking(|| {
                        crate::updater::check_github_latest_release(env!("CARGO_PKG_VERSION"))
                    })
                    .await
                    {
                        let _ = evt_upd.send(BackendEvent::AutoUpdateAvailable(info));
                        ctx_upd.request_repaint();
                    }
                });
            }

            let local_endpoints = Arc::new(RwLock::new(crate::net_auto::NetworkEndpoints::default()));
            let prefer_tailscale_flag = Arc::new(AtomicBool::new(true));
            let auto_refresh_flag = Arc::new(AtomicBool::new(true));
            let auto_lock_flag = Arc::new(AtomicBool::new(false));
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
                default_permissions: SessionPermissions::default(),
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
                auto_lock_on_disconnect: false,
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
                    UiCommand::SetAccessControl {
                        enabled,
                        whitelist,
                        default_permissions,
                    } => {
                        cfg.acl_enabled = enabled;
                        cfg.acl_whitelist = whitelist;
                        cfg.default_permissions = default_permissions;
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
                        &auto_lock_flag,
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

pub(super) async fn send_dc_control(dc: &Arc<RTCDataChannel>, msg: &P2pControlMessage) {
    if let Ok(json) = serde_json::to_string(msg) {
        let _ = dc.send_text(json).await;
    }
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
