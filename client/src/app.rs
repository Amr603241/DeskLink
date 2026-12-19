use crate::arabic::{ar, tr};
use crate::bridge::{
    default_browse_dir, read_dir_entries, start_backend, BackendEvent, ServerStatus, SessionRole,
    UiCommand,
};
use crate::license::{current_yyyymmdd, verify_license_key, LicenseTier};
use crate::port_forward::NetworkStatus;
use crate::settings_ui::{render_settings_tab, SettingsSection, SettingsViewContext};
use crate::storage::{ClientStorage, InteractiveAccessPolicy, SavedSession};
use crate::webrtc_peer::{IceConfig, TransportKind};
use arboard::Clipboard;
use common::{
    DeviceId, FileEntry, InputEvent, Modifiers, MouseButton, P2pControlMessage, PermissionProfile,
    SessionPermissions, StreamQuality,
};
use eframe::egui;
use std::collections::HashMap;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::mpsc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tokio::sync::mpsc as tokio_mpsc;

const ANYDESK_RED: egui::Color32 = egui::Color32::from_rgb(239, 68, 59);
const STATUS_GREEN: egui::Color32 = egui::Color32::from_rgb(46, 204, 113);
const STATUS_YELLOW: egui::Color32 = egui::Color32::from_rgb(241, 196, 15);
const STATUS_RED: egui::Color32 = egui::Color32::from_rgb(231, 76, 60);

const CARD_PALETTE: [egui::Color32; 4] = [
    egui::Color32::from_rgb(244, 102, 26), // Orange
    egui::Color32::from_rgb(214, 44, 130), // Magenta-Pink
    egui::Color32::from_rgb(108, 182, 206), // Sky-Blue
    egui::Color32::from_rgb(12, 72, 148),  // Deep-Blue
];

#[derive(Debug, Clone, PartialEq, Eq)]
enum ActiveTab {
    Home,
    Settings,
    Session(DeviceId),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum HomeFilter {
    All,
    Favorites,
    Recent,
    Discovered,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ViewLayout {
    Grid,
    List,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ScaleMode {
    Fit,
    Original,
}

struct PendingRequest {
    from: DeviceId,
    caller_name: String,
    profile: PermissionProfile,
    permissions: SessionPermissions,
}

struct PendingFileConfirm {
    peer_id: DeviceId,
    transfer_id: u64,
    file_name: String,
    total_size: u64,
}

#[derive(Debug, Clone)]
struct ChatEntry {
    sender: String,
    text: String,
    is_self: bool,
}

#[derive(Debug, Clone)]
struct TransferProgress {
    file_name: String,
    transferred: u64,
    total: u64,
    is_upload: bool,
}

#[derive(Debug, Clone)]
struct WhiteboardStroke {
    points: Vec<(f32, f32)>,
    color: [u8; 3],
}

struct SessionTabState {
    role: SessionRole,
    permissions: SessionPermissions,
    transport_kind: TransportKind,
    viewer_input_enabled: bool,
    scale_mode: ScaleMode,
    stream_quality: StreamQuality,
    is_recording: bool,
    audio_muted: bool,
    privacy_mode: bool,
    whiteboard_active: bool,
    whiteboard_strokes: Vec<WhiteboardStroke>,
    active_stroke: Option<Vec<(f32, f32)>>,
    remote_texture: Option<egui::TextureHandle>,
    last_frame_rgba: Option<(u32, u32, Vec<u8>)>,
    last_pointer_norm: Option<(f64, f64)>,
    frame_counter: u32,
    fps_tick: Instant,
    current_fps: u32,

    show_chat_panel: bool,
    chat_input: String,
    chat_history: Vec<ChatEntry>,
    unread_chat_count: usize,

    show_file_transfer_modal: bool,
    remote_dir: String,
    remote_entries: Vec<FileEntry>,
    selected_remote_file: Option<String>,
    file_transfer_status: Option<String>,
    transfer_progress: Option<TransferProgress>,

    show_clipboard_modal: bool,
    clipboard_draft: String,
}

impl SessionTabState {
    fn new(role: SessionRole, permissions: SessionPermissions) -> Self {
        let allow_input = permissions.allow_input;
        Self {
            role,
            permissions,
            transport_kind: TransportKind::Connecting,
            viewer_input_enabled: allow_input,
            scale_mode: ScaleMode::Fit,
            stream_quality: StreamQuality::Balanced,
            is_recording: false,
            audio_muted: false,
            privacy_mode: false,
            whiteboard_active: false,
            whiteboard_strokes: Vec::new(),
            active_stroke: None,
            remote_texture: None,
            last_frame_rgba: None,
            last_pointer_norm: None,
            frame_counter: 0,
            fps_tick: Instant::now(),
            current_fps: 0,
            show_chat_panel: false,
            chat_input: String::new(),
            chat_history: Vec::new(),
            unread_chat_count: 0,
            show_file_transfer_modal: false,
            remote_dir: String::new(),
            remote_entries: Vec::new(),
            selected_remote_file: None,
            file_transfer_status: None,
            transfer_progress: None,
            show_clipboard_modal: false,
            clipboard_draft: String::new(),
        }
    }
}

pub struct DeskLinkApp {
    cmd_tx: tokio_mpsc::UnboundedSender<UiCommand>,
    evt_rx: mpsc::Receiver<BackendEvent>,
    storage: ClientStorage,

    active_tab: ActiveTab,
    home_filter: HomeFilter,
    view_layout: ViewLayout,
    compact_mode: bool,
    server_status: ServerStatus,
    network_status: NetworkStatus,

    device_alias_input: String,
    remote_id_input: String,
    status_banner: Option<String>,

    // Modals & Settings
    settings_section: SettingsSection,
    show_password_modal: bool,
    new_unattended_password: String,
    show_install_modal: bool,
    install_desktop_shortcut: bool,
    install_start_menu_shortcut: bool,
    install_autostart: bool,
    install_firewall: bool,
    show_permissions_modal: bool,

    // On-demand remote password prompt
    connect_pw_target: Option<DeviceId>,
    connect_pw_input: String,

    // Rename saved session modal
    rename_target: Option<DeviceId>,
    rename_input: String,
    rename_notes_input: String,

    // Access Control List & Settings UI state
    acl_input: String,
    wol_name_input: String,
    cached_printers: Vec<String>,
    cached_audio_devices: Vec<String>,
    license_feedback: Option<(bool, String)>,
    wol_feedback: Option<(bool, String)>,

    // LAN discovered peers
    discovered_peers: Vec<(DeviceId, String, SocketAddr)>,

    pending_request: Option<PendingRequest>,
    pending_file_confirm: Option<PendingFileConfirm>,

    sessions: HashMap<DeviceId, SessionTabState>,
    session_order: Vec<DeviceId>,

    local_dir: PathBuf,
    local_entries: Vec<FileEntry>,
    selected_local_file: Option<String>,

    clipboard: Option<Clipboard>,
    last_clipboard_check: Instant,
    last_clipboard_text: String,
    last_remote_clipboard_text: String,
}

impl DeskLinkApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        configure_fonts(&cc.egui_ctx);
        let storage = ClientStorage::load();
        apply_anydesk_theme(&cc.egui_ctx, storage.dark_mode);

        let device_alias_input = storage.device_alias.clone().unwrap_or_default();
        let initial_autostart = storage.auto_start;
        let initial_name = storage.effective_device_name();
        let initial_ice = IceConfig {
            stun_server: storage.stun_server.clone(),
            turn_server: storage.turn_server.clone(),
            turn_username: storage.turn_username.clone(),
            turn_password: storage.turn_password.clone(),
            direct_p2p_enabled: storage.direct_p2p_enabled,
        };

        let acl_input = storage
            .access_whitelist
            .iter()
            .map(|id| id.as_str().to_string())
            .collect::<Vec<_>>()
            .join(", ");

        let (cmd_tx, evt_rx) = start_backend(
            cc.egui_ctx.clone(),
            initial_name,
            storage.permanent_id.clone(),
            initial_ice,
        );
        let _ = cmd_tx.send(UiCommand::SetUnattendedPassword(
            storage.unattended_password_hash.clone(),
        ));
        let _ = cmd_tx.send(UiCommand::SetAccessControl {
            enabled: storage.whitelist_enabled,
            whitelist: storage.access_whitelist.clone(),
        });
        let _ = cmd_tx.send(UiCommand::SetRuntimePrefs {
            file_save_dir: storage.file_save_dir.clone().into(),
            recording_dir: storage.recording_dir.clone().into(),
            hide_wallpaper: storage.hide_wallpaper,
            confirm_file_receive: storage.confirm_file_receive,
            lan_discovery: storage.lan_discovery_enabled,
            remote_printer_enabled: storage.remote_printer_enabled,
            selected_printer: storage.selected_printer.clone(),
            audio_output_device: storage.audio_output_device.clone(),
        });
        let _ = cmd_tx.send(UiCommand::ConnectServer(storage.server_url.clone()));

        let local_dir = default_browse_dir();
        let local_entries = read_dir_entries(&local_dir).unwrap_or_default();

        Self {
            cmd_tx,
            evt_rx,
            storage,
            active_tab: ActiveTab::Home,
            home_filter: HomeFilter::All,
            view_layout: ViewLayout::Grid,
            compact_mode: false,
            server_status: ServerStatus::Connecting,
            network_status: NetworkStatus::default(),
            device_alias_input,
            remote_id_input: String::new(),
            status_banner: None,
            settings_section: SettingsSection::UserInterface,
            show_password_modal: false,
            new_unattended_password: String::new(),
            show_install_modal: false,
            install_desktop_shortcut: true,
            install_start_menu_shortcut: true,
            install_autostart: initial_autostart,
            install_firewall: true,
            show_permissions_modal: false,
            connect_pw_target: None,
            connect_pw_input: String::new(),
            rename_target: None,
            rename_input: String::new(),
            rename_notes_input: String::new(),
            acl_input,
            wol_name_input: String::new(),
            cached_printers: Vec::new(),
            cached_audio_devices: Vec::new(),
            license_feedback: None,
            wol_feedback: None,
            discovered_peers: Vec::new(),
            pending_request: None,
            pending_file_confirm: None,
            sessions: HashMap::new(),
            session_order: Vec::new(),
            local_dir,
            local_entries,
            selected_local_file: None,
            clipboard: Clipboard::new().ok(),
            last_clipboard_check: Instant::now(),
            last_clipboard_text: String::new(),
            last_remote_clipboard_text: String::new(),
        }
    }

    fn set_compact_mode(&mut self, ctx: &egui::Context, compact: bool) {
        self.compact_mode = compact;
        let size = if compact {
            egui::vec2(380.0, 110.0)
        } else {
            egui::vec2(980.0, 640.0)
        };
        ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(size));
    }

    fn refresh_local_dir(&mut self) {
        self.local_entries = read_dir_entries(&self.local_dir).unwrap_or_default();
        self.selected_local_file = None;
    }

    fn poll_auto_clipboard(&mut self) {
        if !self.storage.auto_clipboard_sync {
            return;
        }
        let ActiveTab::Session(ref peer_id) = self.active_tab else {
            return;
        };
        let Some(sess) = self.sessions.get(peer_id) else {
            return;
        };
        if !sess.permissions.allow_clipboard {
            return;
        }
        if self.last_clipboard_check.elapsed() < Duration::from_millis(800) {
            return;
        }
        self.last_clipboard_check = Instant::now();

        let Some(cb) = self.clipboard.as_mut() else {
            return;
        };
        if let Ok(text) = cb.get_text() {
            if !text.is_empty()
                && text != self.last_clipboard_text
                && text != self.last_remote_clipboard_text
            {
                self.last_clipboard_text = text.clone();
                let _ = self.cmd_tx.send(UiCommand::SendClipboard {
                    to: peer_id.clone(),
                    text,
                });
            }
        }
    }

    fn drain_backend_events(&mut self, ctx: &egui::Context) {
        while let Ok(ev) = self.evt_rx.try_recv() {
            match ev {
                BackendEvent::ConnectionState(state) => {
                    if let ServerStatus::Connected(ref id) = state {
                        if self.storage.permanent_id.is_none() {
                            self.storage.permanent_id = Some(id.clone());
                            self.storage.save();
                        }
                    }
                    self.server_status = state;
                }
                BackendEvent::TransportState { peer_id, kind } => {
                    if let Some(sess) = self.sessions.get_mut(&peer_id) {
                        sess.transport_kind = kind;
                    }
                }
                BackendEvent::DiscoveredPeer { id, name, addr } => {
                    if let Some(existing) =
                        self.discovered_peers.iter_mut().find(|(eid, _, _)| eid == &id)
                    {
                        existing.1 = name;
                        existing.2 = addr;
                    } else {
                        self.discovered_peers.push((id, name, addr));
                    }
                }
                BackendEvent::IncomingRequest { from, caller_name } => {
                    if self.storage.interactive_access == InteractiveAccessPolicy::NeverShow {
                        let _ = self.cmd_tx.send(UiCommand::RespondRequest {
                            caller: from,
                            accept: false,
                            permissions: SessionPermissions::default(),
                        });
                    } else {
                        self.pending_request = Some(PendingRequest {
                            from,
                            caller_name,
                            profile: self.storage.default_profile,
                            permissions: self.storage.default_permissions.clone(),
                        });
                    }
                }
                BackendEvent::SessionStarted {
                    role,
                    peer_id,
                    permissions,
                } => {
                    self.pending_request = None;
                    self.status_banner = None;

                    let label = match role {
                        SessionRole::Host => "جهاز متصل",
                        SessionRole::Viewer => "جهاز بعيد",
                    };
                    self.storage
                        .record_session(peer_id.clone(), label.to_string());

                    if !self.session_order.contains(&peer_id) {
                        self.session_order.push(peer_id.clone());
                    }
                    let mut tab_state = SessionTabState::new(role, permissions);
                    tab_state.stream_quality = self.storage.default_quality;
                    tab_state.scale_mode = if self.storage.default_fit_mode {
                        ScaleMode::Fit
                    } else {
                        ScaleMode::Original
                    };
                    tab_state.audio_muted = self.storage.audio_muted_by_default;
                    tab_state.privacy_mode = self.storage.default_privacy_mode;

                    if role == SessionRole::Viewer {
                        let _ = self.cmd_tx.send(UiCommand::SendControl {
                            peer_id: peer_id.clone(),
                            msg: P2pControlMessage::SetQuality(self.storage.default_quality),
                        });
                        if self.storage.auto_record_sessions {
                            tab_state.is_recording = true;
                            let _ = self.cmd_tx.send(UiCommand::ToggleRecording {
                                peer_id: peer_id.clone(),
                                enable: true,
                            });
                        }
                    }

                    self.sessions.insert(peer_id.clone(), tab_state);
                    self.active_tab = ActiveTab::Session(peer_id);
                }
                BackendEvent::SessionEnded { peer_id, reason } => {
                    self.sessions.remove(&peer_id);
                    self.session_order.retain(|id| id != &peer_id);
                    if self.active_tab == ActiveTab::Session(peer_id) {
                        self.active_tab = self
                            .session_order
                            .last()
                            .cloned()
                            .map(ActiveTab::Session)
                            .unwrap_or(ActiveTab::Home);
                    }
                    if self.sessions.is_empty() && self.compact_mode {
                        self.set_compact_mode(ctx, false);
                    }
                    if let Some(r) = reason {
                        self.status_banner = Some(r);
                    }
                }
                BackendEvent::RemoteFrame {
                    peer_id,
                    width,
                    height,
                    rgba,
                } => {
                    if let Some(sess) = self.sessions.get_mut(&peer_id) {
                        let size = [width as usize, height as usize];
                        let color_img = egui::ColorImage::from_rgba_unmultiplied(size, &rgba);
                        let tex_name = format!("remote_screen_{}", peer_id.as_str());
                        match sess.remote_texture.as_mut() {
                            Some(tex) => tex.set(color_img, egui::TextureOptions::LINEAR),
                            None => {
                                sess.remote_texture = Some(ctx.load_texture(
                                    tex_name,
                                    color_img,
                                    egui::TextureOptions::LINEAR,
                                ));
                            }
                        }
                        sess.last_frame_rgba = Some((width, height, rgba));
                        sess.frame_counter += 1;
                        if sess.fps_tick.elapsed() >= Duration::from_secs(1) {
                            sess.current_fps = sess.frame_counter;
                            sess.frame_counter = 0;
                            sess.fps_tick = Instant::now();
                        }
                    }
                }
                BackendEvent::ChatReceived {
                    peer_id,
                    sender_name,
                    text,
                } => {
                    if let Some(sess) = self.sessions.get_mut(&peer_id) {
                        sess.chat_history.push(ChatEntry {
                            sender: sender_name,
                            text,
                            is_self: false,
                        });
                        if !sess.show_chat_panel {
                            sess.unread_chat_count += 1;
                        }
                    }
                }
                BackendEvent::ClipboardReceived { text } => {
                    self.last_remote_clipboard_text = text.clone();
                    self.last_clipboard_text = text.clone();
                    if let Some(cb) = self.clipboard.as_mut() {
                        let _ = cb.set_text(text.clone());
                    } else {
                        ctx.copy_text(text.clone());
                    }
                    if let ActiveTab::Session(ref peer_id) = self.active_tab {
                        if let Some(sess) = self.sessions.get_mut(peer_id) {
                            sess.clipboard_draft = text;
                        }
                    }
                    self.status_banner = Some("تم استلام نص الحافظة ونسخه".into());
                }
                BackendEvent::WhiteboardStrokeReceived {
                    peer_id,
                    points,
                    color,
                } => {
                    if let Some(sess) = self.sessions.get_mut(&peer_id) {
                        sess.whiteboard_strokes
                            .push(WhiteboardStroke { points, color });
                    }
                }
                BackendEvent::WhiteboardCleared { peer_id } => {
                    if let Some(sess) = self.sessions.get_mut(&peer_id) {
                        sess.whiteboard_strokes.clear();
                    }
                }
                BackendEvent::PrivacyModeChanged { peer_id, enabled } => {
                    if let Some(sess) = self.sessions.get_mut(&peer_id) {
                        sess.privacy_mode = enabled;
                    }
                }
                BackendEvent::RecordingSaved { path, .. } => {
                    self.status_banner = Some(format!("تم حفظ تسجيل الجلسة: {}", path.display()));
                }
                BackendEvent::IncomingFileConfirm {
                    peer_id,
                    transfer_id,
                    file_name,
                    total_size,
                } => {
                    self.pending_file_confirm = Some(PendingFileConfirm {
                        peer_id,
                        transfer_id,
                        file_name,
                        total_size,
                    });
                }
                BackendEvent::RemoteDirListed {
                    peer_id,
                    path,
                    entries,
                    error,
                } => {
                    if let Some(sess) = self.sessions.get_mut(&peer_id) {
                        sess.remote_dir = path;
                        sess.remote_entries = entries;
                        sess.selected_remote_file = None;
                        sess.file_transfer_status = error;
                    }
                }
                BackendEvent::FileProgress {
                    peer_id,
                    file_name,
                    transferred,
                    total,
                    is_upload,
                } => {
                    if let Some(sess) = self.sessions.get_mut(&peer_id) {
                        sess.transfer_progress = Some(TransferProgress {
                            file_name,
                            transferred,
                            total,
                            is_upload,
                        });
                    }
                }
                BackendEvent::FileTransferDone {
                    peer_id,
                    file_name,
                    saved_path,
                } => {
                    if let Some(sess) = self.sessions.get_mut(&peer_id) {
                        sess.transfer_progress = None;
                        sess.file_transfer_status = Some(match saved_path {
                            Some(p) => format!("تم تحميل الملف إلى: {}", p.display()),
                            None => format!("تم إرسال الملف بنجاح: {file_name}"),
                        });
                    }
                }
                BackendEvent::FileTransferFailed { peer_id, message } => {
                    if let Some(sess) = self.sessions.get_mut(&peer_id) {
                        sess.transfer_progress = None;
                        sess.file_transfer_status = Some(message);
                    }
                }
                BackendEvent::UpdateCheckResult(msg) => {
                    self.status_banner = Some(msg);
                }
                BackendEvent::NetworkInfo(info) => {
                    self.network_status = info;
                }
                BackendEvent::ErrorMessage(msg) => {
                    self.status_banner = Some(msg);
                }
            }
        }
    }

    fn connect_to_id(&mut self, target: DeviceId, plain_password: Option<&str>) {
        let password_hash = plain_password
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ClientStorage::hash_password);

        self.status_banner = Some(format!(
            "{} {}",
            ar("جاري الاتصال بالجهاز:"),
            target.formatted()
        ));
        let _ = self.cmd_tx.send(UiCommand::RequestSession {
            target,
            password_hash,
        });
    }

    fn trigger_connect_from_bar(&mut self, with_password_prompt: bool) {
        match self.remote_id_input.parse::<DeviceId>() {
            Ok(target) => {
                if with_password_prompt {
                    self.connect_pw_target = Some(target);
                    self.connect_pw_input.clear();
                } else {
                    self.connect_to_id(target, None);
                }
            }
            Err(_) => {
                self.status_banner = Some("يرجى إدخال معرف صحيح من 9 أرقام".into());
            }
        }
    }

    fn save_local_screenshot(&mut self, peer_id: &DeviceId) {
        let Some(sess) = self.sessions.get(peer_id) else {
            return;
        };
        let Some((w, h, rgba)) = &sess.last_frame_rgba else {
            self.status_banner = Some("لا توجد صورة شاشة متاحة للحفظ حالياً".into());
            return;
        };
        let dir = default_browse_dir().join("DeskLink_Screenshots");
        if let Err(err) = std::fs::create_dir_all(&dir) {
            self.status_banner = Some(format!("تعذر إنشاء مجلد اللقطات: {err}"));
            return;
        }
        let ts = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let path = dir.join(format!("screenshot_{ts}.jpg"));
        match image::save_buffer(&path, rgba, *w, *h, image::ExtendedColorType::Rgba8) {
            Ok(()) => {
                self.status_banner = Some(format!("تم حفظ اللقطة: {}", path.display()));
            }
            Err(err) => {
                self.status_banner = Some(format!("فشل حفظ اللقطة: {err}"));
            }
        }
    }

    fn render_anydesk_chrome(&mut self, ctx: &egui::Context) {
        let header_bg = if self.storage.dark_mode {
            egui::Color32::from_rgb(32, 34, 40)
        } else {
            egui::Color32::from_rgb(64, 64, 70)
        };

        let bar_bg = if self.storage.dark_mode {
            egui::Color32::from_rgb(44, 47, 54)
        } else {
            egui::Color32::from_rgb(216, 216, 220)
        };

        // 1. Top Dark Tab Strip
        egui::TopBottomPanel::top("anydesk_tab_strip")
            .frame(
                egui::Frame::none()
                    .fill(header_bg)
                    .inner_margin(egui::Margin::symmetric(10.0, 6.0)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new("◆").color(ANYDESK_RED).size(18.0));
                    ui.strong(
                        egui::RichText::new("DeskLink")
                            .color(egui::Color32::WHITE)
                            .size(16.0),
                    );
                    if let Ok(info) =
                        verify_license_key(&self.storage.license_key, current_yyyymmdd())
                    {
                        let badge = match info.tier {
                            LicenseTier::Pro => "PRO",
                            LicenseTier::Enterprise => "ENT",
                            LicenseTier::Free => "",
                        };
                        if !badge.is_empty() {
                            egui::Frame::none()
                                .fill(ANYDESK_RED)
                                .rounding(egui::Rounding::same(4.0))
                                .inner_margin(egui::Margin::symmetric(5.0, 1.0))
                                .show(ui, |ui| {
                                    ui.label(
                                        egui::RichText::new(badge)
                                            .color(egui::Color32::WHITE)
                                            .strong()
                                            .size(10.0),
                                    );
                                });
                        }
                    }
                    ui.add_space(12.0);

                    // Home / New Session Tab
                    let home_active = self.active_tab == ActiveTab::Home;
                    let home_fill = if home_active {
                        bar_bg
                    } else {
                        egui::Color32::TRANSPARENT
                    };
                    let home_fg = if home_active && !self.storage.dark_mode {
                        egui::Color32::from_rgb(35, 35, 40)
                    } else {
                        egui::Color32::from_rgb(230, 230, 235)
                    };
                    let home_btn = egui::Button::new(
                        egui::RichText::new(tr(&self.storage.language, "🖥 جلسة جديدة", "🖥 New Session")).color(home_fg),
                    )
                    .fill(home_fill)
                    .rounding(egui::Rounding {
                        nw: 6.0,
                        ne: 6.0,
                        sw: 0.0,
                        se: 0.0,
                    });
                    if ui.add(home_btn).clicked() {
                        self.active_tab = ActiveTab::Home;
                    }

                    // Active Session Tabs
                    let mut to_close: Option<DeviceId> = None;
                    let order_snapshot = self.session_order.clone();
                    for peer_id in order_snapshot {
                        let active = self.active_tab == ActiveTab::Session(peer_id.clone());
                        let tab_fill = if active {
                            bar_bg
                        } else {
                            egui::Color32::TRANSPARENT
                        };
                        let tab_fg = if active && !self.storage.dark_mode {
                            egui::Color32::from_rgb(35, 35, 40)
                        } else {
                            egui::Color32::from_rgb(230, 230, 235)
                        };

                        egui::Frame::none()
                            .fill(tab_fill)
                            .rounding(egui::Rounding {
                                nw: 6.0,
                                ne: 6.0,
                                sw: 0.0,
                                se: 0.0,
                            })
                            .inner_margin(egui::Margin::symmetric(8.0, 3.0))
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    if ui
                                        .add(
                                            egui::Button::new(
                                                egui::RichText::new(format!(
                                                    "🖥 {}",
                                                    peer_id.formatted()
                                                ))
                                                .color(tab_fg),
                                            )
                                            .frame(false),
                                        )
                                        .clicked()
                                    {
                                        self.active_tab = ActiveTab::Session(peer_id.clone());
                                    }
                                    if ui
                                        .add(
                                            egui::Button::new(
                                                egui::RichText::new("×").color(tab_fg),
                                            )
                                            .frame(false),
                                        )
                                        .clicked()
                                    {
                                        to_close = Some(peer_id);
                                    }
                                });
                            });
                    }

                    if let Some(pid) = to_close {
                        let _ = self.cmd_tx.send(UiCommand::SendControl {
                            peer_id: pid.clone(),
                            msg: P2pControlMessage::Input(InputEvent::ReleaseAllKeys),
                        });
                        let _ = self.cmd_tx.send(UiCommand::DisconnectSession(pid));
                    }

                    if ui
                        .add(
                            egui::Button::new(
                                egui::RichText::new("+")
                                    .color(egui::Color32::WHITE)
                                    .size(16.0),
                            )
                            .frame(false),
                        )
                        .clicked()
                    {
                        self.active_tab = ActiveTab::Home;
                    }

                    if self.active_tab == ActiveTab::Settings {
                        let s_fill = bar_bg;
                        let s_fg = if !self.storage.dark_mode {
                            egui::Color32::from_rgb(35, 35, 40)
                        } else {
                            egui::Color32::from_rgb(230, 230, 235)
                        };
                        let s_btn = egui::Button::new(
                            egui::RichText::new(ar("⚙ الإعدادات")).color(s_fg),
                        )
                        .fill(s_fill)
                        .rounding(egui::Rounding {
                            nw: 6.0,
                            ne: 6.0,
                            sw: 0.0,
                            se: 0.0,
                        });
                        if ui.add(s_btn).clicked() {
                            self.active_tab = ActiveTab::Settings;
                        }
                    }

                    // Right-aligned controls
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .add(
                                egui::Button::new(
                                    egui::RichText::new("⚙")
                                        .color(egui::Color32::WHITE)
                                        .size(15.0),
                                )
                                .frame(false),
                            )
                            .on_hover_text(ar("الإعدادات"))
                            .clicked()
                        {
                            self.active_tab = if self.active_tab == ActiveTab::Settings {
                                ActiveTab::Home
                            } else {
                                ActiveTab::Settings
                            };
                        }

                        let theme_icon = if self.storage.dark_mode { "☀" } else { "🌙" };
                        if ui
                            .add(
                                egui::Button::new(
                                    egui::RichText::new(theme_icon)
                                        .color(egui::Color32::WHITE)
                                        .size(15.0),
                                )
                                .frame(false),
                            )
                            .on_hover_text(ar("تبديل الوضع الليلي والنهاري"))
                            .clicked()
                        {
                            self.storage.dark_mode = !self.storage.dark_mode;
                            self.storage.save();
                            apply_anydesk_theme(ctx, self.storage.dark_mode);
                        }

                        if !self.sessions.is_empty()
                            && ui
                                .add(
                                    egui::Button::new(
                                        egui::RichText::new("🗕")
                                            .color(egui::Color32::WHITE)
                                            .size(14.0),
                                    )
                                    .frame(false),
                                )
                                .on_hover_text(ar("الوضع المصغر"))
                                .clicked()
                        {
                            self.set_compact_mode(ctx, true);
                        }
                    });
                });
            });

        // 2. Full-Width Unified Address / Connect Bar
        egui::TopBottomPanel::top("anydesk_connect_bar")
            .frame(
                egui::Frame::none()
                    .fill(bar_bg)
                    .inner_margin(egui::Margin::symmetric(12.0, 7.0)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    let (dot_color, tip) = match &self.server_status {
                        ServerStatus::Connected(_) => (STATUS_GREEN, "متصل وجاهز"),
                        ServerStatus::Connecting => (STATUS_YELLOW, "جاري الاتصال بالخادم..."),
                        ServerStatus::Disconnected => (STATUS_RED, "غير متصل بالخادم"),
                    };
                    ui.colored_label(dot_color, "●").on_hover_text(ar(tip));

                    let input_bg = if self.storage.dark_mode {
                        egui::Color32::from_rgb(24, 26, 31)
                    } else {
                        egui::Color32::WHITE
                    };

                    let can_connect = matches!(self.server_status, ServerStatus::Connected(_));
                    let avail_w = (ui.available_width() - 68.0).max(160.0);

                    egui::Frame::none()
                        .fill(input_bg)
                        .rounding(egui::Rounding::same(6.0))
                        .inner_margin(egui::Margin::symmetric(8.0, 4.0))
                        .show(ui, |ui| {
                            ui.set_width(avail_w);
                            let resp = ui.add(
                                egui::TextEdit::singleline(&mut self.remote_id_input)
                                    .frame(false)
                                    .desired_width(avail_w)
                                    .hint_text(ar("أدخل معرف الجهاز البعيد أو اضغط للاتصال...")),
                            );
                            if resp.lost_focus()
                                && ui.input(|i| i.key_pressed(egui::Key::Enter))
                                && can_connect
                            {
                                self.trigger_connect_from_bar(false);
                            }
                        });

                    let arrow_btn = egui::Button::new(
                        egui::RichText::new("→")
                            .size(16.0)
                            .strong()
                            .color(egui::Color32::WHITE),
                    )
                    .fill(ANYDESK_RED)
                    .rounding(egui::Rounding::same(6.0));
                    if ui
                        .add_enabled(can_connect, arrow_btn)
                        .on_hover_text(ar("اتصال"))
                        .clicked()
                    {
                        self.trigger_connect_from_bar(false);
                    }

                    if ui
                        .add_enabled(can_connect, egui::Button::new("🔑"))
                        .on_hover_text(ar("اتصال بكلمة مرور الوصول غير المراقب"))
                        .clicked()
                    {
                        self.trigger_connect_from_bar(true);
                    }
                });
            });
    }

    fn render_compact_bar(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        ui.vertical_centered(|ui| {
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new("◆").color(ANYDESK_RED).size(16.0));
                ui.strong(egui::RichText::new("DeskLink").size(15.0));
                ui.colored_label(
                    STATUS_GREEN,
                    format!("● {} {}", ar("جلسات نشطة:"), self.sessions.len()),
                );
            });
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if ui.button(ar("توسيع النافذة")).clicked() {
                    self.set_compact_mode(ctx, false);
                }
                let disc_btn = egui::Button::new(
                    egui::RichText::new(ar("قطع الكل")).color(egui::Color32::WHITE),
                )
                .fill(ANYDESK_RED);
                if ui.add(disc_btn).clicked() {
                    let peers = self.session_order.clone();
                    for pid in peers {
                        let _ = self.cmd_tx.send(UiCommand::DisconnectSession(pid));
                    }
                    self.set_compact_mode(ctx, false);
                }
            });
        });
    }

    fn render_home_tab(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let is_dark = ui.visuals().dark_mode;
        let card_bg = if is_dark {
            egui::Color32::from_rgb(38, 38, 42)
        } else {
            egui::Color32::WHITE
        };
        let card_border = if is_dark {
            egui::Color32::from_rgb(65, 65, 72)
        } else {
            egui::Color32::from_rgb(225, 226, 230)
        };
        let orange = egui::Color32::from_rgb(243, 108, 33);
        let blue = egui::Color32::from_rgb(21, 101, 216);
        let can_connect = matches!(self.server_status, ServerStatus::Connected(_));

        egui::ScrollArea::vertical().show(ui, |ui| {
            ui.add_space(12.0);

            // Top AnyDesk-style 5-tile action row (top-aligned, uniform 156px height)
            egui::ScrollArea::horizontal()
                .id_salt("home_top_tiles")
                .show(ui, |ui| {
                    ui.horizontal_top(|ui| {
                        let card_h = 156.0_f32;

                        // 1. This Desk Card (red left accent)
                        egui::Frame::none()
                            .fill(card_bg)
                            .stroke(egui::Stroke::new(1.0_f32, card_border))
                            .rounding(egui::Rounding::same(3.0))
                            .show(ui, |ui| {
                                ui.set_min_size(egui::vec2(256.0, card_h));
                                ui.set_max_size(egui::vec2(256.0, card_h));
                                ui.horizontal(|ui| {
                                    let (strip, _) = ui.allocate_exact_size(
                                        egui::vec2(4.0, card_h),
                                        egui::Sense::hover(),
                                    );
                                    ui.painter().rect_filled(strip, 0.0, ANYDESK_RED);
                                    ui.add_space(10.0);
                                    ui.vertical(|ui| {
                                        ui.set_max_width(230.0);
                                        ui.add_space(10.0);
                                        ui.label(
                                            egui::RichText::new(tr(
                                                &self.storage.language,
                                                "هذا الجهاز",
                                                "This Desk",
                                            ))
                                            .size(18.0)
                                            .color(ANYDESK_RED),
                                        );
                                        ui.add_space(2.0);
                                        ui.small(tr(
                                            &self.storage.language,
                                            "يمكن الوصول إلى هذا الجهاز عبر هذا العنوان.",
                                            "Your Desk can be accessed with this address.",
                                        ));
                                        ui.add_space(8.0);
                                        egui::Frame::none()
                                            .fill(if is_dark {
                                                egui::Color32::from_rgb(48, 48, 54)
                                            } else {
                                                egui::Color32::from_rgb(248, 248, 250)
                                            })
                                            .stroke(egui::Stroke::new(1.0_f32, card_border))
                                            .inner_margin(egui::Margin::symmetric(8.0, 5.0))
                                            .show(ui, |ui| {
                                                ui.set_width(210.0);
                                                ui.horizontal(|ui| {
                                                    ui.label("ID:");
                                                    if let ServerStatus::Connected(id) =
                                                        &self.server_status
                                                    {
                                                        if ui
                                                            .add(
                                                                egui::Button::new(
                                                                    egui::RichText::new(
                                                                        id.formatted(),
                                                                    )
                                                                    .size(17.0)
                                                                    .strong(),
                                                                )
                                                                .frame(false),
                                                            )
                                                            .on_hover_text(ar("نسخ المعرف"))
                                                            .clicked()
                                                        {
                                                            ctx.copy_text(id.as_str().to_string());
                                                            self.status_banner = Some(
                                                                "تم نسخ رقم المعرف إلى الحافظة"
                                                                    .into(),
                                                            );
                                                        }
                                                    } else {
                                                        ui.strong("--- --- ---");
                                                    }
                                                });
                                            });
                                        ui.add_space(6.0);
                                        if ui
                                            .add(
                                                egui::Button::new(
                                                    egui::RichText::new(tr(
                                                        &self.storage.language,
                                                        "نسخ الدعوة...",
                                                        "Copy invitation...",
                                                    ))
                                                    .color(blue)
                                                    .underline()
                                                    .size(12.0),
                                                )
                                                .frame(false),
                                            )
                                            .clicked()
                                        {
                                            if let ServerStatus::Connected(id) = &self.server_status
                                            {
                                                ctx.copy_text(id.as_str().to_string());
                                                self.status_banner =
                                                    Some("تم نسخ رقم المعرف إلى الحافظة".into());
                                            }
                                        }
                                    });
                                });
                            });

                        ui.add_space(10.0);

                        // 2. Remote Desk Card (orange left accent + green Connect button)
                        egui::Frame::none()
                            .fill(card_bg)
                            .stroke(egui::Stroke::new(1.0_f32, card_border))
                            .rounding(egui::Rounding::same(3.0))
                            .show(ui, |ui| {
                                ui.set_min_size(egui::vec2(275.0, card_h));
                                ui.set_max_size(egui::vec2(275.0, card_h));
                                ui.horizontal(|ui| {
                                    let (strip, _) = ui.allocate_exact_size(
                                        egui::vec2(4.0, card_h),
                                        egui::Sense::hover(),
                                    );
                                    ui.painter().rect_filled(strip, 0.0, orange);
                                    ui.add_space(10.0);
                                    ui.vertical(|ui| {
                                        ui.set_max_width(248.0);
                                        ui.add_space(10.0);
                                        ui.label(
                                            egui::RichText::new(tr(
                                                &self.storage.language,
                                                "جهاز بعيد",
                                                "Remote Desk",
                                            ))
                                            .size(18.0)
                                            .color(orange),
                                        );
                                        ui.add_space(2.0);
                                        ui.small(tr(
                                            &self.storage.language,
                                            "أدخل عنوان الجهاز البعيد للاتصال به.",
                                            "Enter the address of the remote desk.",
                                        ));
                                        ui.add_space(8.0);
                                        let resp = ui.add(
                                            egui::TextEdit::singleline(&mut self.remote_id_input)
                                                .desired_width(240.0)
                                                .hint_text("123 456 789"),
                                        );
                                        if resp.lost_focus()
                                            && ui.input(|i| i.key_pressed(egui::Key::Enter))
                                            && can_connect
                                        {
                                            self.trigger_connect_from_bar(false);
                                        }
                                        ui.add_space(10.0);
                                        ui.with_layout(
                                            egui::Layout::right_to_left(egui::Align::Center),
                                            |ui| {
                                                let conn_btn = egui::Button::new(
                                                    egui::RichText::new(tr(
                                                        &self.storage.language,
                                                        "اتصال",
                                                        "Connect",
                                                    ))
                                                    .color(egui::Color32::WHITE)
                                                    .strong(),
                                                )
                                                .fill(STATUS_GREEN)
                                                .min_size(egui::vec2(96.0, 28.0));
                                                if ui.add_enabled(can_connect, conn_btn).clicked() {
                                                    self.trigger_connect_from_bar(false);
                                                }
                                            },
                                        );
                                    });
                                });
                            });

                        ui.add_space(10.0);

                        // 3. Install / Manage Installation Tile (Orange)
                        let installed = is_installed_in_local_appdata();
                        egui::Frame::none()
                            .fill(orange)
                            .rounding(egui::Rounding::same(3.0))
                            .inner_margin(egui::Margin::same(14.0))
                            .show(ui, |ui| {
                                ui.set_min_size(egui::vec2(165.0, card_h - 28.0));
                                ui.set_max_size(egui::vec2(165.0, card_h - 28.0));
                                ui.vertical(|ui| {
                                    ui.strong(
                                        egui::RichText::new(tr(
                                            &self.storage.language,
                                            "تثبيت البرنامج",
                                            "Install DeskLink",
                                        ))
                                        .color(egui::Color32::WHITE)
                                        .size(15.0),
                                    );
                                    ui.add_space(6.0);
                                    ui.label(
                                        egui::RichText::new(if installed {
                                            ar("مثبت على هذا الكمبيوتر")
                                        } else {
                                            ar("نسخ وتثبيت البرنامج\nمع اختصار سطح المكتب")
                                        })
                                        .color(egui::Color32::from_rgb(255, 236, 224))
                                        .size(11.5),
                                    );
                                    ui.add_space(10.0);
                                    let btn_lbl = if installed {
                                        tr(&self.storage.language, "إدارة التثبيت...", "Manage install...")
                                    } else {
                                        tr(&self.storage.language, "تثبيت الآن...", "Install now...")
                                    };
                                    if ui
                                        .add(
                                            egui::Button::new(
                                                egui::RichText::new(btn_lbl)
                                                    .color(egui::Color32::WHITE)
                                                    .underline()
                                                    .size(12.0),
                                            )
                                            .frame(false),
                                        )
                                        .clicked()
                                    {
                                        self.show_install_modal = true;
                                    }
                                });
                            });

                        ui.add_space(10.0);

                        // 4. Security, Unattended Password & Permissions Tile (Red)
                        egui::Frame::none()
                            .fill(ANYDESK_RED)
                            .rounding(egui::Rounding::same(3.0))
                            .inner_margin(egui::Margin::same(14.0))
                            .show(ui, |ui| {
                                ui.set_min_size(egui::vec2(195.0, card_h - 28.0));
                                ui.set_max_size(egui::vec2(195.0, card_h - 28.0));
                                ui.vertical(|ui| {
                                    ui.strong(
                                        egui::RichText::new(tr(
                                            &self.storage.language,
                                            "الأمان والصلاحيات",
                                            "Security & Permissions",
                                        ))
                                        .color(egui::Color32::WHITE)
                                        .size(15.0),
                                    );
                                    ui.add_space(6.0);
                                    ui.label(
                                        egui::RichText::new(ar(
                                            "كلمة مرور الوصول الدائم\nوصلاحيات التحكم في الجهاز.",
                                        ))
                                        .color(egui::Color32::from_rgb(255, 225, 222))
                                        .size(11.5),
                                    );
                                    ui.add_space(8.0);
                                    if ui
                                        .add(
                                            egui::Button::new(
                                                egui::RichText::new(tr(
                                                    &self.storage.language,
                                                    "إعداد كلمة المرور...",
                                                    "Set password...",
                                                ))
                                                .color(egui::Color32::WHITE)
                                                .underline()
                                                .size(12.0),
                                            )
                                            .frame(false),
                                        )
                                        .clicked()
                                    {
                                        self.new_unattended_password.clear();
                                        self.show_password_modal = true;
                                    }
                                    if ui
                                        .add(
                                            egui::Button::new(
                                                egui::RichText::new(tr(
                                                    &self.storage.language,
                                                    "تعديل الصلاحيات...",
                                                    "Edit permissions...",
                                                ))
                                                .color(egui::Color32::WHITE)
                                                .underline()
                                                .size(12.0),
                                            )
                                            .frame(false),
                                        )
                                        .clicked()
                                    {
                                        self.show_permissions_modal = true;
                                    }
                                });
                            });

                        ui.add_space(10.0);

                        // 5. License / Pro Features Tile (Blue)
                        egui::Frame::none()
                            .fill(blue)
                            .rounding(egui::Rounding::same(3.0))
                            .inner_margin(egui::Margin::same(14.0))
                            .show(ui, |ui| {
                                ui.set_min_size(egui::vec2(175.0, card_h - 28.0));
                                ui.set_max_size(egui::vec2(175.0, card_h - 28.0));
                                ui.vertical(|ui| {
                                    ui.strong(
                                        egui::RichText::new(tr(
                                            &self.storage.language,
                                            "النسخة الاحترافية",
                                            "DeskLink Pro",
                                        ))
                                        .color(egui::Color32::WHITE)
                                        .size(15.0),
                                    );
                                    ui.add_space(6.0);
                                    ui.label(
                                        egui::RichText::new(ar(
                                            "ترخيص رقمي وجلسات متعددة\nوتسجيل كامل للجلسات.",
                                        ))
                                        .color(egui::Color32::from_rgb(215, 232, 255))
                                        .size(11.5),
                                    );
                                    ui.add_space(10.0);
                                    if ui
                                        .add(
                                            egui::Button::new(
                                                egui::RichText::new(tr(
                                                    &self.storage.language,
                                                    "تفعيل الترخيص...",
                                                    "Activate license...",
                                                ))
                                                .color(egui::Color32::WHITE)
                                                .underline()
                                                .size(12.0),
                                            )
                                            .frame(false),
                                        )
                                        .clicked()
                                    {
                                        self.settings_section = SettingsSection::LicenseKey;
                                        self.active_tab = ActiveTab::Settings;
                                    }
                                });
                            });
                    });
                });

            if let Some(banner) = &self.status_banner {
                ui.add_space(8.0);
                egui::Frame::none()
                    .fill(egui::Color32::from_rgb(255, 240, 238))
                    .stroke(egui::Stroke::new(1.0_f32, ANYDESK_RED))
                    .rounding(egui::Rounding::same(4.0))
                    .inner_margin(egui::Margin::symmetric(12.0, 6.0))
                    .show(ui, |ui| {
                        ui.colored_label(ANYDESK_RED, ar(banner));
                    });
            }

            ui.add_space(16.0);

            // 2. Navigation Filter Bar + Grid/List Toggle
            ui.horizontal(|ui| {
                for (filter, ar_lbl, en_lbl) in [
                    (HomeFilter::All, "الكل", "All"),
                    (HomeFilter::Favorites, "المفضلة", "Favorites"),
                    (HomeFilter::Recent, "الجلسات الأخيرة", "Recent Sessions"),
                    (HomeFilter::Discovered, "الأجهزة المكتشفة", "Discovered"),
                ] {
                    let selected = self.home_filter == filter;
                    let lbl = tr(&self.storage.language, ar_lbl, en_lbl);
                    let text = if selected {
                        egui::RichText::new(lbl)
                            .color(ANYDESK_RED)
                            .strong()
                            .size(14.0)
                    } else {
                        egui::RichText::new(lbl).size(14.0)
                    };
                    if ui.add(egui::Button::new(text).frame(false)).clicked() {
                        self.home_filter = filter;
                    }
                    ui.add_space(12.0);
                }

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .selectable_label(self.view_layout == ViewLayout::List, "☰")
                        .on_hover_text(ar("عرض قائمة"))
                        .clicked()
                    {
                        self.view_layout = ViewLayout::List;
                    }
                    if ui
                        .selectable_label(self.view_layout == ViewLayout::Grid, "⊞")
                        .on_hover_text(ar("عرض بطاقات"))
                        .clicked()
                    {
                        self.view_layout = ViewLayout::Grid;
                    }
                });
            });

            ui.separator();
            ui.add_space(10.0);

            // 3. Filtered Sessions (or Discovered LAN peers)
            let can_connect = matches!(self.server_status, ServerStatus::Connected(_));
            let is_connected = matches!(self.server_status, ServerStatus::Connected(_));

            if self.home_filter == HomeFilter::Discovered {
                if self.discovered_peers.is_empty() {
                    ui.add_space(24.0);
                    ui.vertical_centered(|ui| {
                        ui.label(
                            egui::RichText::new(ar("لم يتم اكتشاف أجهزة أخرى على الشبكة المحلية بعد..."))
                                .color(egui::Color32::GRAY)
                                .size(14.0),
                        );
                    });
                } else {
                    let discovered_list = self.discovered_peers.clone();
                    let cols = ((ui.available_width() / 230.0).floor() as usize).clamp(2, 4);
                    egui::Grid::new("discovered_cards_grid")
                        .num_columns(cols)
                        .spacing([14.0, 14.0])
                        .show(ui, |ui| {
                            for (idx, (pid, pname, addr)) in discovered_list.iter().enumerate() {
                                let fake_sess = SavedSession {
                                    id: pid.clone(),
                                    name: format!("{pname} ({})", addr.ip()),
                                    notes: String::new(),
                                    favorite: false,
                                    last_connected_unix: 0,
                                };
                                self.render_colored_card(
                                    ui,
                                    &fake_sess,
                                    CARD_PALETTE[idx % CARD_PALETTE.len()],
                                    true,
                                    can_connect,
                                );
                                if (idx + 1) % cols == 0 {
                                    ui.end_row();
                                }
                            }
                        });
                }
                return;
            }

            let filtered: Vec<SavedSession> = self
                .storage
                .sessions
                .iter()
                .filter(|s| match self.home_filter {
                    HomeFilter::All | HomeFilter::Recent => true,
                    HomeFilter::Favorites => s.favorite,
                    HomeFilter::Discovered => false,
                })
                .cloned()
                .collect();

            if filtered.is_empty() {
                ui.add_space(24.0);
                ui.vertical_centered(|ui| {
                    let empty_msg = match self.home_filter {
                        HomeFilter::Favorites => "لا توجد أجهزة مفضلة بعد. اضغط على النجمة لإضافة جهاز.",
                        HomeFilter::Discovered => "",
                        HomeFilter::All | HomeFilter::Recent => {
                            "لا توجد جلسات محفوظة بعد. أدخل معرف الجهاز في الشريط العلوي للاتصال."
                        }
                    };
                    ui.label(
                        egui::RichText::new(ar(empty_msg))
                            .color(egui::Color32::GRAY)
                            .size(14.0),
                    );
                });
                return;
            }

            let effective_layout = if self.storage.show_thumbnails {
                self.view_layout
            } else {
                ViewLayout::List
            };

            match effective_layout {
                ViewLayout::Grid => {
                    let cols = ((ui.available_width() / 230.0).floor() as usize).clamp(2, 4);
                    egui::Grid::new("anydesk_cards_grid")
                        .num_columns(cols)
                        .spacing([14.0, 14.0])
                        .show(ui, |ui| {
                            for (idx, sess) in filtered.iter().enumerate() {
                                self.render_colored_card(
                                    ui,
                                    sess,
                                    CARD_PALETTE[idx % CARD_PALETTE.len()],
                                    is_connected,
                                    can_connect,
                                );
                                if (idx + 1) % cols == 0 {
                                    ui.end_row();
                                }
                            }
                        });
                }
                ViewLayout::List => {
                    for sess in &filtered {
                        ui.horizontal(|ui| {
                            let star = if sess.favorite { "★" } else { "☆" };
                            if ui.small_button(star).clicked() {
                                self.storage.toggle_favorite(&sess.id);
                            }
                            ui.label("🖥");
                            ui.strong(&sess.name);
                            ui.label(
                                egui::RichText::new(sess.id.formatted()).color(ANYDESK_RED),
                            );
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if ui.small_button("✕").clicked() {
                                        self.storage.remove_session(&sess.id);
                                    }
                                    if ui
                                        .add_enabled(can_connect, egui::Button::new(ar("اتصال")))
                                        .clicked()
                                    {
                                        self.remote_id_input = sess.id.as_str().to_string();
                                        self.connect_to_id(sess.id.clone(), None);
                                    }
                                },
                            );
                        });
                        ui.separator();
                    }
                }
            }
        });
    }

    fn render_colored_card(
        &mut self,
        ui: &mut egui::Ui,
        sess: &SavedSession,
        bg_color: egui::Color32,
        is_connected: bool,
        can_connect: bool,
    ) {
        let footer_bg = egui::Color32::from_rgba_unmultiplied(0, 0, 0, 48);

        let card_w = 220.0_f32;
        let card_h = 140.0_f32;

        egui::Frame::none()
            .fill(bg_color)
            .rounding(egui::Rounding::same(6.0))
            .show(ui, |ui| {
                ui.allocate_ui_with_layout(
                    egui::vec2(card_w, card_h),
                    egui::Layout::top_down(egui::Align::Min),
                    |ui| {
                        ui.set_min_size(egui::vec2(card_w, card_h));
                        ui.set_max_size(egui::vec2(card_w, card_h));

                        // Top row: status dot (left) + favorite star (right)
                        egui::Frame::none()
                            .inner_margin(egui::Margin::symmetric(10.0, 8.0))
                            .show(ui, |ui| {
                                ui.set_width(card_w - 20.0);
                                ui.horizontal(|ui| {
                                    let dot = if is_connected {
                                        STATUS_GREEN
                                    } else {
                                        STATUS_RED
                                    };
                                    ui.colored_label(dot, "●");

                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            let star = if sess.favorite { "★" } else { "☆" };
                                            if ui
                                                .add(
                                                    egui::Button::new(
                                                        egui::RichText::new(star)
                                                            .color(egui::Color32::WHITE)
                                                            .size(16.0),
                                                    )
                                                    .frame(false),
                                                )
                                                .clicked()
                                            {
                                                self.storage.toggle_favorite(&sess.id);
                                            }
                                        },
                                    );
                                });
                            });

                        // Clickable middle area (click or double-click) to quick-connect
                        let mid_resp = ui
                            .allocate_response(egui::vec2(card_w, 46.0), egui::Sense::click())
                            .on_hover_cursor(egui::CursorIcon::PointingHand);
                        if (mid_resp.double_clicked() || mid_resp.clicked()) && can_connect {
                            self.remote_id_input = sess.id.as_str().to_string();
                            self.connect_to_id(sess.id.clone(), None);
                        }
                        if !sess.notes.is_empty() {
                            mid_resp.on_hover_text(ar(&sess.notes));
                        }

                        // Bottom footer strip: full card width
                        egui::Frame::none()
                            .fill(footer_bg)
                            .rounding(egui::Rounding {
                                nw: 0.0,
                                ne: 0.0,
                                sw: 6.0,
                                se: 6.0,
                            })
                            .inner_margin(egui::Margin::symmetric(10.0, 7.0))
                            .show(ui, |ui| {
                                ui.set_width(card_w - 20.0);
                                ui.horizontal(|ui| {
                                    ui.vertical(|ui| {
                                        ui.set_max_width(card_w - 60.0);
                                        ui.add(
                                            egui::Label::new(
                                                egui::RichText::new(ar(&sess.name))
                                                    .color(egui::Color32::WHITE)
                                                    .strong()
                                                    .size(13.0),
                                            )
                                            .truncate(),
                                        );
                                        ui.label(
                                            egui::RichText::new(sess.id.formatted())
                                                .color(egui::Color32::from_white_alpha(220))
                                                .size(12.0),
                                        );
                                    });

                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            ui.menu_button(
                                                egui::RichText::new("...")
                                                    .color(egui::Color32::WHITE)
                                                    .strong()
                                                    .size(14.0),
                                                |ui| {
                                            if ui
                                                .add_enabled(
                                                    can_connect,
                                                    egui::Button::new(ar("اتصال")),
                                                )
                                                .clicked()
                                            {
                                                self.remote_id_input =
                                                    sess.id.as_str().to_string();
                                                self.connect_to_id(sess.id.clone(), None);
                                                ui.close_menu();
                                            }
                                            if ui
                                                .add_enabled(
                                                    can_connect,
                                                    egui::Button::new(ar("اتصال بكلمة مرور")),
                                                )
                                                .clicked()
                                            {
                                                self.connect_pw_target = Some(sess.id.clone());
                                                self.connect_pw_input.clear();
                                                ui.close_menu();
                                            }
                                            if ui.button(ar("تعديل الاسم والملاحظات")).clicked() {
                                                self.rename_target = Some(sess.id.clone());
                                                self.rename_input = sess.name.clone();
                                                self.rename_notes_input = sess.notes.clone();
                                                ui.close_menu();
                                            }
                                            if ui.button(ar("حذف")).clicked() {
                                                self.storage.remove_session(&sess.id);
                                                ui.close_menu();
                                            }
                                        },
                                    );
                                },
                            );
                        });
                    });
                });
            });
    }

    fn render_session_tab(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, peer_id: DeviceId) {
        let Some(sess_snapshot) = self.sessions.get(&peer_id).map(|s| {
            (
                s.role,
                s.permissions.clone(),
                s.transport_kind,
                s.viewer_input_enabled,
                s.scale_mode,
                s.stream_quality,
                s.is_recording,
                s.audio_muted,
                s.privacy_mode,
                s.whiteboard_active,
                s.unread_chat_count,
                s.show_chat_panel,
                s.show_file_transfer_modal,
                s.remote_entries.is_empty(),
                s.remote_dir.clone(),
            )
        }) else {
            self.active_tab = ActiveTab::Home;
            return;
        };

        let (
            role,
            permissions,
            transport_kind,
            input_enabled,
            scale_mode,
            stream_quality,
            is_recording,
            audio_muted,
            privacy_mode,
            whiteboard_active,
            unread_chat_count,
            show_chat_panel,
            show_file_transfer_modal,
            remote_empty,
            remote_dir,
        ) = sess_snapshot;

        let mut take_screenshot = false;

        let fps_val = self
            .sessions
            .get(&peer_id)
            .map(|s| s.current_fps)
            .unwrap_or(0);

        ui.horizontal_wrapped(|ui| {
            let role_text = match role {
                SessionRole::Host => ar("مضيف"),
                SessionRole::Viewer => ar("متحكم"),
            };
            ui.strong(format!("{role_text} — {}", peer_id.formatted()));
            let (t_color, t_label) = match transport_kind {
                TransportKind::P2pDirect => (STATUS_GREEN, "P2P"),
                TransportKind::Relay => (STATUS_YELLOW, "TURN"),
                TransportKind::Connecting => (STATUS_YELLOW, "WebRTC..."),
                TransportKind::Failed => (STATUS_RED, "Failed"),
            };
            ui.colored_label(t_color, format!("[{t_label}]"));
            if role == SessionRole::Viewer && fps_val > 0 {
                ui.small(format!("{fps_val} FPS"));
            }
            ui.separator();

            if role == SessionRole::Viewer {
                let fit_label = match scale_mode {
                    ScaleMode::Fit => ar("🔍 ملاءمة الشاشة"),
                    ScaleMode::Original => ar("🔍 الحجم الأصلي"),
                };
                if ui.button(fit_label).clicked() {
                    if let Some(s) = self.sessions.get_mut(&peer_id) {
                        s.scale_mode = match s.scale_mode {
                            ScaleMode::Fit => ScaleMode::Original,
                            ScaleMode::Original => ScaleMode::Fit,
                        };
                    }
                }

                let q_label = match stream_quality {
                    StreamQuality::Fast => ar("⚡ سريع"),
                    StreamQuality::Balanced => ar("⚖ متوازن"),
                    StreamQuality::HighQuality => ar("💎 دقة عالية"),
                };
                if ui.button(q_label).clicked() {
                    let next_q = match stream_quality {
                        StreamQuality::Fast => StreamQuality::Balanced,
                        StreamQuality::Balanced => StreamQuality::HighQuality,
                        StreamQuality::HighQuality => StreamQuality::Fast,
                    };
                    if let Some(s) = self.sessions.get_mut(&peer_id) {
                        s.stream_quality = next_q;
                    }
                    let _ = self.cmd_tx.send(UiCommand::SendControl {
                        peer_id: peer_id.clone(),
                        msg: P2pControlMessage::SetQuality(next_q),
                    });
                }

                if permissions.allow_input {
                    let input_label = if input_enabled {
                        ar("🖱 التحكم: مفعّل")
                    } else {
                        ar("🖱 التحكم: معطّل")
                    };
                    if ui.button(input_label).clicked() {
                        if let Some(s) = self.sessions.get_mut(&peer_id) {
                            s.viewer_input_enabled = !s.viewer_input_enabled;
                            if !s.viewer_input_enabled {
                                let _ = self.cmd_tx.send(UiCommand::SendControl {
                                    peer_id: peer_id.clone(),
                                    msg: P2pControlMessage::Input(InputEvent::ReleaseAllKeys),
                                });
                            }
                        }
                    }

                    if permissions.allow_system_control {
                        if ui.button("⌨ Ctrl+Alt+Del").clicked() {
                            let _ = self.cmd_tx.send(UiCommand::SendControl {
                                peer_id: peer_id.clone(),
                                msg: P2pControlMessage::CtrlAltDel,
                            });
                        }
                        if ui.button(ar("🔒 قفل الجلسة")).clicked() {
                            let _ = self.cmd_tx.send(UiCommand::SendControl {
                                peer_id: peer_id.clone(),
                                msg: P2pControlMessage::LockSession,
                            });
                        }
                        let priv_label = if privacy_mode {
                            ar("🕶 إلغاء حجب الشاشة")
                        } else {
                            ar("🕶 حجب الشاشة")
                        };
                        if ui.button(priv_label).clicked() {
                            let next = !privacy_mode;
                            if let Some(s) = self.sessions.get_mut(&peer_id) {
                                s.privacy_mode = next;
                            }
                            let _ = self.cmd_tx.send(UiCommand::SendControl {
                                peer_id: peer_id.clone(),
                                msg: P2pControlMessage::SetPrivacyMode(next),
                            });
                        }
                    }
                } else {
                    ui.label(ar("👁 مشاهدة فقط"));
                }

                if ui.button(ar("🖥 تبديل الشاشة")).clicked() {
                    let _ = self.cmd_tx.send(UiCommand::SendControl {
                        peer_id: peer_id.clone(),
                        msg: P2pControlMessage::SwitchMonitor,
                    });
                }

                if ui.button(ar("📸 لقطة شاشة")).clicked() {
                    take_screenshot = true;
                }

                let rec_label = if is_recording {
                    ar("⏹ إيقاف التسجيل")
                } else {
                    ar("⏺ تسجيل")
                };
                if ui.button(rec_label).clicked() {
                    let next_rec = !is_recording;
                    if let Some(s) = self.sessions.get_mut(&peer_id) {
                        s.is_recording = next_rec;
                    }
                    let _ = self.cmd_tx.send(UiCommand::ToggleRecording {
                        peer_id: peer_id.clone(),
                        enable: next_rec,
                    });
                }

                let wb_label = if whiteboard_active {
                    ar("✏ إيقاف اللوح")
                } else {
                    ar("✏ اللوح الأبيض")
                };
                if ui.button(wb_label).clicked() {
                    if let Some(s) = self.sessions.get_mut(&peer_id) {
                        s.whiteboard_active = !s.whiteboard_active;
                    }
                }
                if whiteboard_active && ui.button(ar("🗑 مسح اللوح")).clicked() {
                    if let Some(s) = self.sessions.get_mut(&peer_id) {
                        s.whiteboard_strokes.clear();
                    }
                    let _ = self.cmd_tx.send(UiCommand::SendControl {
                        peer_id: peer_id.clone(),
                        msg: P2pControlMessage::WhiteboardClear,
                    });
                }

                if permissions.allow_audio {
                    let audio_label = if audio_muted {
                        ar("🔇 الصوت: مكتوم")
                    } else {
                        ar("🔊 الصوت: مفعّل")
                    };
                    if ui.button(audio_label).clicked() {
                        let next_m = !audio_muted;
                        if let Some(s) = self.sessions.get_mut(&peer_id) {
                            s.audio_muted = next_m;
                        }
                        let _ = self.cmd_tx.send(UiCommand::SendControl {
                            peer_id: peer_id.clone(),
                            msg: P2pControlMessage::SetAudioMuted(next_m),
                        });
                    }
                }

                if permissions.allow_file_transfer && ui.button(ar("📁 مدير الملفات")).clicked()
                {
                    if let Some(s) = self.sessions.get_mut(&peer_id) {
                        s.show_file_transfer_modal = !show_file_transfer_modal;
                    }
                    if !show_file_transfer_modal && remote_empty {
                        let _ = self.cmd_tx.send(UiCommand::SendControl {
                            peer_id: peer_id.clone(),
                            msg: P2pControlMessage::ListDirRequest { path: remote_dir },
                        });
                    }
                }
            }

            let chat_label = if unread_chat_count > 0 {
                format!("{} ({})", ar("💬 الدردشة"), unread_chat_count)
            } else {
                ar("💬 الدردشة")
            };
            if ui.button(chat_label).clicked() {
                if let Some(s) = self.sessions.get_mut(&peer_id) {
                    s.show_chat_panel = !s.show_chat_panel;
                    if s.show_chat_panel {
                        s.unread_chat_count = 0;
                    }
                }
            }

            if permissions.allow_clipboard && ui.button(ar("📋 الحافظة")).clicked() {
                if let Some(s) = self.sessions.get_mut(&peer_id) {
                    s.show_clipboard_modal = !s.show_clipboard_modal;
                }
            }

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let disc_btn = egui::Button::new(
                    egui::RichText::new(ar("قطع الاتصال")).color(egui::Color32::WHITE),
                )
                .fill(ANYDESK_RED);
                if ui.add(disc_btn).clicked() {
                    let _ = self.cmd_tx.send(UiCommand::SendControl {
                        peer_id: peer_id.clone(),
                        msg: P2pControlMessage::Input(InputEvent::ReleaseAllKeys),
                    });
                    let _ = self.cmd_tx.send(UiCommand::DisconnectSession(peer_id.clone()));
                }
            });
        });

        if take_screenshot {
            self.save_local_screenshot(&peer_id);
        }

        ui.separator();

        if show_chat_panel {
            egui::SidePanel::right(format!("chat_panel_{}", peer_id.as_str()))
                .resizable(true)
                .default_width(270.0)
                .show_inside(ui, |ui| {
                    ui.heading(ar("💬 الدردشة النصية"));
                    ui.separator();

                    if let Some(sess) = self.sessions.get_mut(&peer_id) {
                        egui::ScrollArea::vertical()
                            .stick_to_bottom(true)
                            .max_height(ui.available_height() - 48.0)
                            .show(ui, |ui| {
                                for entry in &sess.chat_history {
                                    if entry.is_self {
                                        ui.colored_label(
                                            ANYDESK_RED,
                                            ar(&format!("أنت: {}", entry.text)),
                                        );
                                    } else {
                                        ui.label(ar(&format!("{}: {}", entry.sender, entry.text)));
                                    }
                                }
                            });

                        ui.separator();
                        ui.horizontal(|ui| {
                            let resp = ui.text_edit_singleline(&mut sess.chat_input);
                            let enter_pressed =
                                resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                            if (ui.button(ar("إرسال")).clicked() || enter_pressed)
                                && !sess.chat_input.trim().is_empty()
                            {
                                let text = sess.chat_input.trim().to_string();
                                sess.chat_input.clear();
                                sess.chat_history.push(ChatEntry {
                                    sender: "أنت".into(),
                                    text: text.clone(),
                                    is_self: true,
                                });
                                let _ = self.cmd_tx.send(UiCommand::SendChat {
                                    to: peer_id.clone(),
                                    text,
                                });
                            }
                        });
                    }
                });
        }

        if role == SessionRole::Host {
            if privacy_mode {
                let esc_pressed = ctx.input(|i| i.key_pressed(egui::Key::Escape));
                egui::Frame::none()
                    .fill(egui::Color32::BLACK)
                    .show(ui, |ui| {
                        ui.centered_and_justified(|ui| {
                            ui.vertical_centered(|ui| {
                                ui.colored_label(
                                    egui::Color32::WHITE,
                                    ar("وضع الخصوصية مفعّل — الشاشة محجوبة مؤقتاً"),
                                );
                                ui.add_space(10.0);
                                if ui.button(ar("إلغاء حجب الشاشة")).clicked() || esc_pressed {
                                    if let Some(s) = self.sessions.get_mut(&peer_id) {
                                        s.privacy_mode = false;
                                    }
                                }
                            });
                        });
                    });
            } else {
                ui.centered_and_justified(|ui| {
                    ui.label(ar("جلسة مشاركة الشاشة نشطة حالياً. يمكنك استخدام الدردشة أو قطع الاتصال في أي وقت."));
                });
            }
            return;
        }

        let Some(tex) = self
            .sessions
            .get(&peer_id)
            .and_then(|s| s.remote_texture.clone())
        else {
            ui.centered_and_justified(|ui| {
                ui.label(ar("بانتظار وصول أول إطار من الشاشة البعيدة..."));
            });
            return;
        };

        let tex_size = tex.size_vec2();
        let allow_input = permissions.allow_input && input_enabled;

        match scale_mode {
            ScaleMode::Fit => {
                let avail = ui.available_size();
                let scale = (avail.x / tex_size.x).min(avail.y / tex_size.y).max(0.01);
                self.render_viewer_canvas(ui, ctx, &peer_id, &tex, tex_size * scale, allow_input);
            }
            ScaleMode::Original => {
                egui::ScrollArea::both().show(ui, |ui| {
                    self.render_viewer_canvas(ui, ctx, &peer_id, &tex, tex_size, allow_input);
                });
            }
        }
    }

    fn render_viewer_canvas(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        peer_id: &DeviceId,
        tex: &egui::TextureHandle,
        draw_size: egui::Vec2,
        allow_input: bool,
    ) {
        let (rect, response) = ui.allocate_exact_size(draw_size, egui::Sense::click_and_drag());
        ui.painter().image(
            tex.id(),
            rect,
            egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
            egui::Color32::WHITE,
        );

        let whiteboard_active = self
            .sessions
            .get(peer_id)
            .map(|s| s.whiteboard_active)
            .unwrap_or(false);

        if let Some(sess) = self.sessions.get_mut(peer_id) {
            // Paint existing whiteboard strokes
            for stroke in &sess.whiteboard_strokes {
                let pts: Vec<egui::Pos2> = stroke
                    .points
                    .iter()
                    .map(|(nx, ny)| {
                        egui::pos2(
                            rect.min.x + nx * rect.width(),
                            rect.min.y + ny * rect.height(),
                        )
                    })
                    .collect();
                if pts.len() >= 2 {
                    let col = egui::Color32::from_rgb(
                        stroke.color[0],
                        stroke.color[1],
                        stroke.color[2],
                    );
                    ui.painter().add(egui::Shape::line(
                        pts,
                        egui::Stroke::new(3.0_f32, col),
                    ));
                }
            }

            if whiteboard_active {
                if response.dragged() {
                    if let Some(pos) = response.interact_pointer_pos() {
                        let nx = ((pos.x - rect.min.x) / rect.width()).clamp(0.0, 1.0);
                        let ny = ((pos.y - rect.min.y) / rect.height()).clamp(0.0, 1.0);
                        sess.active_stroke
                            .get_or_insert_with(Vec::new)
                            .push((nx, ny));
                    }
                }
                if let Some(active) = &sess.active_stroke {
                    let pts: Vec<egui::Pos2> = active
                        .iter()
                        .map(|(nx, ny)| {
                            egui::pos2(
                                rect.min.x + nx * rect.width(),
                                rect.min.y + ny * rect.height(),
                            )
                        })
                        .collect();
                    if pts.len() >= 2 {
                        ui.painter().add(egui::Shape::line(
                            pts,
                            egui::Stroke::new(3.0_f32, ANYDESK_RED),
                        ));
                    }
                }
                if response.drag_stopped() {
                    if let Some(points) = sess.active_stroke.take() {
                        if points.len() >= 2 {
                            let color = [239, 68, 59];
                            sess.whiteboard_strokes.push(WhiteboardStroke {
                                points: points.clone(),
                                color,
                            });
                            let _ = self.cmd_tx.send(UiCommand::SendControl {
                                peer_id: peer_id.clone(),
                                msg: P2pControlMessage::WhiteboardStroke { points, color },
                            });
                        }
                    }
                }
            }
            if self.storage.show_remote_cursor {
                if let Some((nx, ny)) = sess.last_pointer_norm {
                    let cpos = egui::pos2(
                        rect.min.x + (nx as f32) * rect.width(),
                        rect.min.y + (ny as f32) * rect.height(),
                    );
                    ui.painter()
                        .circle_filled(cpos, 4.5, egui::Color32::WHITE);
                    ui.painter().circle_stroke(
                        cpos,
                        4.5,
                        egui::Stroke::new(1.5_f32, ANYDESK_RED),
                    );
                }
            }
        }

        if allow_input && !whiteboard_active {
            self.forward_viewer_input(ctx, peer_id, rect, &response);
        }
    }

    fn render_modals(&mut self, ctx: &egui::Context) {
        // 1. Unattended password & Alias modal
        if self.show_password_modal {
            let mut open = true;
            egui::Window::new(ar("الأمان والاسم المستعار"))
                .open(&mut open)
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                .show(ctx, |ui| {
                    ui.label(ar("الاسم المستعار لهذا الجهاز:"));
                    ui.horizontal(|ui| {
                        ui.text_edit_singleline(&mut self.device_alias_input);
                        if ui.button(ar("حفظ الاسم")).clicked() {
                            let trimmed = self.device_alias_input.trim().to_string();
                            self.storage.device_alias = if trimmed.is_empty() {
                                None
                            } else {
                                Some(trimmed)
                            };
                            self.storage.save();
                            let _ = self.cmd_tx.send(UiCommand::SetDeviceName(
                                self.storage.effective_device_name(),
                            ));
                            let _ = self
                                .cmd_tx
                                .send(UiCommand::ConnectServer(self.storage.server_url.clone()));
                        }
                    });

                    ui.separator();
                    ui.label(ar("كلمة مرور الوصول غير المراقب:"));
                    ui.add(
                        egui::TextEdit::singleline(&mut self.new_unattended_password)
                            .password(true)
                            .hint_text(ar("أدخل كلمة المرور الجديدة")),
                    );
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        if ui.button(ar("حفظ كلمة المرور")).clicked() {
                            let pw = self.new_unattended_password.trim();
                            if !pw.is_empty() {
                                let hash = ClientStorage::hash_password(pw);
                                self.storage.unattended_password_hash = Some(hash.clone());
                                self.storage.save();
                                let _ = self
                                    .cmd_tx
                                    .send(UiCommand::SetUnattendedPassword(Some(hash)));
                                self.status_banner =
                                    Some("تم حفظ كلمة مرور الوصول غير المراقب".into());
                                self.show_password_modal = false;
                            }
                        }
                        if ui.button(ar("تعطيل كلمة المرور")).clicked() {
                            self.storage.unattended_password_hash = None;
                            self.storage.save();
                            let _ = self.cmd_tx.send(UiCommand::SetUnattendedPassword(None));
                            self.status_banner = Some("تم تعطيل الوصول غير المراقب".into());
                            self.show_password_modal = false;
                        }
                    });
                });
            if !open {
                self.show_password_modal = false;
            }
        }

        // 1b. Installer Wizard Modal
        if self.show_install_modal {
            let mut open = true;
            let installed = is_installed_in_local_appdata();
            egui::Window::new(ar("معالج تثبيت البرنامج"))
                .open(&mut open)
                .collapsible(false)
                .resizable(false)
                .default_width(400.0)
                .show(ctx, |ui| {
                    ui.label(ar("مسار التثبيت:"));
                    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
                        ui.monospace(
                            PathBuf::from(local)
                                .join("DeskLink")
                                .join("DeskLink.exe")
                                .to_string_lossy()
                                .to_string(),
                        );
                    }
                    ui.add_space(6.0);
                    ui.checkbox(
                        &mut self.install_desktop_shortcut,
                        ar("إنشاء اختصار على سطح المكتب"),
                    );
                    ui.checkbox(
                        &mut self.install_start_menu_shortcut,
                        ar("إنشاء اختصار في قائمة ابدأ"),
                    );
                    ui.checkbox(
                        &mut self.install_autostart,
                        ar("تشغيل تلقائي مع بدء تشغيل النظام"),
                    );
                    ui.checkbox(
                        &mut self.install_firewall,
                        ar("فتح منافذ جدار الحماية تلقائياً"),
                    );
                    ui.add_space(10.0);
                    ui.horizontal(|ui| {
                        let btn_text = if installed {
                            "تحديث التثبيت"
                        } else {
                            "تثبيت الآن"
                        };
                        let install_btn = egui::Button::new(
                            egui::RichText::new(ar(btn_text)).color(egui::Color32::WHITE),
                        )
                        .fill(STATUS_GREEN);
                        if ui.add(install_btn).clicked() {
                            match install_with_options(
                                self.install_desktop_shortcut,
                                self.install_start_menu_shortcut,
                                self.install_autostart,
                                self.install_firewall,
                            ) {
                                Ok(dest) => {
                                    self.storage.auto_start = self.install_autostart;
                                    let _ = self.storage.apply_windows_autostart();
                                    self.storage.save();
                                    self.status_banner = Some(format!(
                                        "تم التثبيت بنجاح في: {}",
                                        dest.display()
                                    ));
                                    self.show_install_modal = false;
                                }
                                Err(err) => {
                                    self.status_banner = Some(err);
                                }
                            }
                        }

                        if installed {
                            let rm_btn = egui::Button::new(
                                egui::RichText::new(ar("إلغاء التثبيت"))
                                    .color(egui::Color32::WHITE),
                            )
                            .fill(ANYDESK_RED);
                            if ui.add(rm_btn).clicked() {
                                match uninstall_from_local_appdata() {
                                    Ok(()) => {
                                        self.storage.auto_start = false;
                                        let _ = self.storage.apply_windows_autostart();
                                        self.storage.save();
                                        self.status_banner =
                                            Some("تمت إزالة التثبيت والاختصارات بنجاح".into());
                                        self.show_install_modal = false;
                                    }
                                    Err(err) => self.status_banner = Some(err),
                                }
                            }
                        }
                    });
                });
            if !open {
                self.show_install_modal = false;
            }
        }

        // 1c. Permissions Quick Editor Modal
        if self.show_permissions_modal {
            let mut open = true;
            egui::Window::new(ar("صلاحيات الجلسات الواردة"))
                .open(&mut open)
                .collapsible(false)
                .resizable(false)
                .default_width(380.0)
                .show(ctx, |ui| {
                    ui.label(ar("ملف الصلاحيات السريع:"));
                    ui.horizontal(|ui| {
                        for (prof, lbl) in [
                            (PermissionProfile::FullAccess, "وصول كامل"),
                            (PermissionProfile::Default, "الافتراضي"),
                            (PermissionProfile::ScreenSharing, "مشاهدة فقط"),
                        ] {
                            let sel = self.storage.default_profile == prof;
                            if ui.selectable_label(sel, ar(lbl)).clicked() {
                                self.storage.default_profile = prof;
                                self.storage.default_permissions =
                                    SessionPermissions::from_profile(prof);
                                self.storage.save();
                            }
                        }
                    });
                    ui.separator();
                    let p = &mut self.storage.default_permissions;
                    let mut changed = false;
                    changed |= ui
                        .checkbox(&mut p.allow_input, ar("التحكم بالماوس ولوحة المفاتيح"))
                        .changed();
                    changed |= ui
                        .checkbox(&mut p.allow_clipboard, ar("الوصول إلى الحافظة"))
                        .changed();
                    changed |= ui
                        .checkbox(&mut p.allow_file_transfer, ar("استخدام مدير الملفات ونقلها"))
                        .changed();
                    changed |= ui
                        .checkbox(&mut p.allow_audio, ar("سماع صوت هذا الجهاز"))
                        .changed();
                    changed |= ui
                        .checkbox(&mut p.allow_system_control, ar("قفل الشاشة وأوامر النظام"))
                        .changed();
                    if changed {
                        self.storage.save();
                    }
                    ui.add_space(8.0);
                    if ui.button(ar("حفظ وإغلاق")).clicked() {
                        self.storage.save();
                        self.status_banner = Some("تم حفظ الصلاحيات القياسية بنجاح".into());
                        self.show_permissions_modal = false;
                    }
                });
            if !open {
                self.show_permissions_modal = false;
            }
        }

        // 3. On-demand remote password prompt
        if let Some(target) = self.connect_pw_target.clone() {
            let mut open = true;
            egui::Window::new(ar("إدخال كلمة مرور الجهاز البعيد"))
                .open(&mut open)
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                .show(ctx, |ui| {
                    ui.label(format!("{} {}", ar("الجهاز:"), target.formatted()));
                    ui.add(
                        egui::TextEdit::singleline(&mut self.connect_pw_input)
                            .password(true)
                            .hint_text(ar("كلمة مرور الوصول غير المراقب")),
                    );
                    ui.add_space(8.0);
                    if ui.button(ar("اتصال الآن")).clicked() {
                        let pw = self.connect_pw_input.clone();
                        self.connect_pw_target = None;
                        self.connect_to_id(target, Some(&pw));
                    }
                });
            if !open {
                self.connect_pw_target = None;
            }
        }

        // 4. Rename & Notes saved session modal
        if let Some(target) = self.rename_target.clone() {
            let mut open = true;
            egui::Window::new(ar("تعديل اسم الجهاز والملاحظات"))
                .open(&mut open)
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                .show(ctx, |ui| {
                    ui.label(ar("الاسم:"));
                    ui.text_edit_singleline(&mut self.rename_input);
                    ui.add_space(4.0);
                    ui.label(ar("ملاحظات:"));
                    ui.text_edit_multiline(&mut self.rename_notes_input);
                    ui.add_space(6.0);
                    if ui.button(ar("حفظ")).clicked() {
                        let new_name = self.rename_input.clone();
                        let new_notes = self.rename_notes_input.clone();
                        self.storage
                            .update_session_details(&target, new_name, new_notes);
                        self.rename_target = None;
                    }
                });
            if !open {
                self.rename_target = None;
            }
        }

        // 5. Incoming ConnectRequest dialog with Permission Profiles
        if let Some(mut req) = self.pending_request.take() {
            let mut keep_open = true;
            let mut decision: Option<bool> = None;

            egui::Window::new(ar("طلب اتصال وارد"))
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                .show(ctx, |ui| {
                    ui.label(ar(&format!("الجهاز الطالب: {}", req.caller_name)));
                    ui.label(
                        egui::RichText::new(req.from.formatted())
                            .size(20.0)
                            .color(ANYDESK_RED)
                            .strong(),
                    );
                    ui.add_space(6.0);

                    ui.horizontal(|ui| {
                        ui.label(ar("ملف الصلاحيات:"));
                        for (prof, lbl) in [
                            (PermissionProfile::Default, "افتراضي"),
                            (PermissionProfile::ScreenSharing, "مشاهدة فقط"),
                            (PermissionProfile::FullAccess, "وصول كامل"),
                        ] {
                            if ui
                                .selectable_label(req.profile == prof, ar(lbl))
                                .clicked()
                            {
                                req.profile = prof;
                                req.permissions = SessionPermissions::from_profile(prof);
                            }
                        }
                    });
                    ui.separator();

                    ui.checkbox(
                        &mut req.permissions.allow_input,
                        ar("السماح بالتحكم بالماوس والكيبورد"),
                    );
                    ui.checkbox(
                        &mut req.permissions.allow_clipboard,
                        ar("السماح بمزامنة الحافظة"),
                    );
                    ui.checkbox(
                        &mut req.permissions.allow_file_transfer,
                        ar("السماح بنقل الملفات"),
                    );
                    ui.checkbox(&mut req.permissions.allow_audio, ar("السماح بنقل الصوت"));
                    ui.checkbox(
                        &mut req.permissions.allow_system_control,
                        ar("السماح بقفل الشاشة وإعادة التشغيل وحجبها"),
                    );
                    ui.add_space(10.0);
                    ui.horizontal(|ui| {
                        let accept_btn = egui::Button::new(
                            egui::RichText::new(ar("قبول")).color(egui::Color32::WHITE),
                        )
                        .fill(STATUS_GREEN);
                        if ui.add(accept_btn).clicked() {
                            decision = Some(true);
                            keep_open = false;
                        }
                        if ui.button(ar("رفض")).clicked() {
                            decision = Some(false);
                            keep_open = false;
                        }
                    });
                });

            if let Some(accept) = decision {
                let _ = self.cmd_tx.send(UiCommand::RespondRequest {
                    caller: req.from,
                    accept,
                    permissions: req.permissions,
                });
            } else if keep_open {
                self.pending_request = Some(req);
            }
        }

        // 5b. Incoming File Transfer Confirmation dialog (when confirm_file_receive is enabled)
        if let Some(fc) = self.pending_file_confirm.take() {
            let mut keep_open = true;
            let mut decision: Option<bool> = None;
            egui::Window::new(ar("تأكيد استلام ملف"))
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                .show(ctx, |ui| {
                    ui.label(format!(
                        "{} {} ({} B)",
                        ar("ملف وارد:"),
                        fc.file_name,
                        fc.total_size
                    ));
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        if ui.button(ar("قبول وحفظ")).clicked() {
                            decision = Some(true);
                            keep_open = false;
                        }
                        if ui.button(ar("رفض")).clicked() {
                            decision = Some(false);
                            keep_open = false;
                        }
                    });
                });
            if let Some(accept) = decision {
                let _ = self.cmd_tx.send(UiCommand::RespondFileConfirm {
                    peer_id: fc.peer_id,
                    transfer_id: fc.transfer_id,
                    accept,
                });
            } else if keep_open {
                self.pending_file_confirm = Some(fc);
            }
        }

        // 6. Session-specific modals (Clipboard & File Transfer)
        let ActiveTab::Session(active_peer) = self.active_tab.clone() else {
            return;
        };

        let mut refresh_local = false;
        if let Some(sess) = self.sessions.get_mut(&active_peer) {
            if sess.show_clipboard_modal {
                let mut open = true;
                egui::Window::new(ar("📋 مزامنة الحافظة"))
                    .open(&mut open)
                    .collapsible(false)
                    .show(ctx, |ui| {
                        ui.label(ar("أرسل نصاً إلى حافظة الجهاز الآخر:"));
                        ui.text_edit_multiline(&mut sess.clipboard_draft);
                        if ui.button(ar("إرسال للحافظة البعيدة")).clicked() {
                            let _ = self.cmd_tx.send(UiCommand::SendClipboard {
                                to: active_peer.clone(),
                                text: sess.clipboard_draft.clone(),
                            });
                            sess.show_clipboard_modal = false;
                        }
                    });
                if !open {
                    sess.show_clipboard_modal = false;
                }
            }

            if sess.show_file_transfer_modal {
                let mut open = true;
                egui::Window::new(ar("📁 مدير الملفات"))
                    .open(&mut open)
                    .default_size([720.0, 440.0])
                    .resizable(true)
                    .show(ctx, |ui| {
                        if let Some(prog) = &sess.transfer_progress {
                            let frac = if prog.total == 0 {
                                1.0
                            } else {
                                (prog.transferred as f32 / prog.total as f32).clamp(0.0, 1.0)
                            };
                            let dir_label = if prog.is_upload {
                                ar("جاري الإرسال:")
                            } else {
                                ar("جاري التحميل:")
                            };
                            ui.horizontal(|ui| {
                                ui.label(format!("{dir_label} {}", prog.file_name));
                                ui.add(egui::ProgressBar::new(frac).show_percentage());
                            });
                            ui.separator();
                        }

                        if let Some(msg) = &sess.file_transfer_status {
                            ui.colored_label(ANYDESK_RED, ar(msg));
                            ui.separator();
                        }

                        ui.columns(2, |cols| {
                            cols[0].group(|ui| {
                                ui.horizontal(|ui| {
                                    ui.strong(ar("جهازي"));
                                    if ui.small_button(ar("⬆ للأعلى")).clicked() {
                                        if let Some(parent) = self.local_dir.parent() {
                                            self.local_dir = parent.to_path_buf();
                                            refresh_local = true;
                                        }
                                    }
                                    if ui.small_button("🔄").clicked() {
                                        refresh_local = true;
                                    }
                                });
                                ui.small(self.local_dir.to_string_lossy().as_ref());
                                ui.separator();

                                let mut nav_dir: Option<PathBuf> = None;
                                egui::ScrollArea::vertical()
                                    .id_salt("local_files_scroll")
                                    .max_height(260.0)
                                    .show(ui, |ui| {
                                        for entry in &self.local_entries {
                                            let icon = if entry.is_dir { "📁" } else { "📄" };
                                            let is_sel = self.selected_local_file.as_deref()
                                                == Some(&entry.name);
                                            let label = if entry.is_dir {
                                                format!("{icon} {}", entry.name)
                                            } else {
                                                format!("{icon} {} ({} B)", entry.name, entry.size)
                                            };
                                            if ui.selectable_label(is_sel, label).clicked() {
                                                if entry.is_dir {
                                                    nav_dir = Some(self.local_dir.join(&entry.name));
                                                } else {
                                                    self.selected_local_file =
                                                        Some(entry.name.clone());
                                                }
                                            }
                                        }
                                    });
                                if let Some(next) = nav_dir {
                                    self.local_dir = next;
                                    refresh_local = true;
                                }

                                ui.separator();
                                let can_send = self.selected_local_file.is_some();
                                ui.horizontal(|ui| {
                                    if ui
                                        .add_enabled(
                                            can_send,
                                            egui::Button::new(ar("📤 إرسال إلى الجهاز البعيد")),
                                        )
                                        .clicked()
                                    {
                                        if let Some(name) = &self.selected_local_file {
                                            let local_path = self.local_dir.join(name);
                                            let _ = self.cmd_tx.send(UiCommand::UploadFile {
                                                peer_id: active_peer.clone(),
                                                local_path,
                                            });
                                        }
                                    }
                                    if self.storage.remote_printer_enabled
                                        && ui
                                            .add_enabled(
                                                can_send,
                                                egui::Button::new(ar("📄 طباعة عن بُعد")),
                                            )
                                            .clicked()
                                    {
                                        if let Some(name) = &self.selected_local_file {
                                            let local_path = self.local_dir.join(name);
                                            if let Ok(data) = std::fs::read(&local_path) {
                                                let _ = self.cmd_tx.send(UiCommand::SendControl {
                                                    peer_id: active_peer.clone(),
                                                    msg: P2pControlMessage::PrintFileRequest {
                                                        file_name: name.clone(),
                                                        data,
                                                    },
                                                });
                                            }
                                        }
                                    }
                                });
                            });

                            cols[1].group(|ui| {
                                ui.horizontal(|ui| {
                                    ui.strong(ar("الجهاز البعيد"));
                                    if ui.small_button(ar("⬆ للأعلى")).clicked() {
                                        let cur = PathBuf::from(&sess.remote_dir);
                                        if let Some(parent) = cur.parent() {
                                            let next = parent.to_string_lossy().to_string();
                                            let _ = self.cmd_tx.send(UiCommand::SendControl {
                                                peer_id: active_peer.clone(),
                                                msg: P2pControlMessage::ListDirRequest { path: next },
                                            });
                                        }
                                    }
                                    if ui.small_button("🔄").clicked() {
                                        let _ = self.cmd_tx.send(UiCommand::SendControl {
                                            peer_id: active_peer.clone(),
                                            msg: P2pControlMessage::ListDirRequest {
                                                path: sess.remote_dir.clone(),
                                            },
                                        });
                                    }
                                });
                                ui.small(&sess.remote_dir);
                                ui.separator();

                                let mut nav_remote: Option<String> = None;
                                egui::ScrollArea::vertical()
                                    .id_salt("remote_files_scroll")
                                    .max_height(260.0)
                                    .show(ui, |ui| {
                                        for entry in &sess.remote_entries {
                                            let icon = if entry.is_dir { "📁" } else { "📄" };
                                            let is_sel = sess.selected_remote_file.as_deref()
                                                == Some(&entry.name);
                                            let label = if entry.is_dir {
                                                format!("{icon} {}", entry.name)
                                            } else {
                                                format!("{icon} {} ({} B)", entry.name, entry.size)
                                            };
                                            if ui.selectable_label(is_sel, label).clicked() {
                                                if entry.is_dir {
                                                    let joined = PathBuf::from(&sess.remote_dir)
                                                        .join(&entry.name);
                                                    nav_remote =
                                                        Some(joined.to_string_lossy().to_string());
                                                } else {
                                                    sess.selected_remote_file =
                                                        Some(entry.name.clone());
                                                }
                                            }
                                        }
                                    });
                                if let Some(next) = nav_remote {
                                    let _ = self.cmd_tx.send(UiCommand::SendControl {
                                        peer_id: active_peer.clone(),
                                        msg: P2pControlMessage::ListDirRequest { path: next },
                                    });
                                }

                                ui.separator();
                                let can_dl = sess.selected_remote_file.is_some();
                                if ui
                                    .add_enabled(can_dl, egui::Button::new(ar("📥 تحميل إلى جهازي")))
                                    .clicked()
                                {
                                    if let Some(name) = &sess.selected_remote_file {
                                        let full = PathBuf::from(&sess.remote_dir).join(name);
                                        let _ = self.cmd_tx.send(UiCommand::SendControl {
                                            peer_id: active_peer.clone(),
                                            msg: P2pControlMessage::DownloadFileRequest {
                                                path: full.to_string_lossy().to_string(),
                                            },
                                        });
                                    }
                                }
                            });
                        });
                    });
                if !open {
                    if let Some(s) = self.sessions.get_mut(&active_peer) {
                        s.show_file_transfer_modal = false;
                    }
                }
            }
        }
        if refresh_local {
            self.refresh_local_dir();
        }
    }

    fn forward_viewer_input(
        &mut self,
        ctx: &egui::Context,
        peer_id: &DeviceId,
        rect: egui::Rect,
        response: &egui::Response,
    ) {
        let to_norm = |pos: egui::Pos2| -> (f64, f64) {
            let nx = ((pos.x - rect.min.x) / rect.width()).clamp(0.0, 1.0) as f64;
            let ny = ((pos.y - rect.min.y) / rect.height()).clamp(0.0, 1.0) as f64;
            (nx, ny)
        };

        if let Some(pos) = response.hover_pos() {
            let norm = to_norm(pos);
            if let Some(sess) = self.sessions.get_mut(peer_id) {
                if sess.last_pointer_norm != Some(norm) {
                    sess.last_pointer_norm = Some(norm);
                    let _ = self.cmd_tx.send(UiCommand::SendControl {
                        peer_id: peer_id.clone(),
                        msg: P2pControlMessage::Input(InputEvent::MouseMove {
                            x: norm.0,
                            y: norm.1,
                        }),
                    });
                }
            }
        }

        ctx.input(|input| {
            let modifiers = Modifiers {
                ctrl: input.modifiers.ctrl,
                alt: input.modifiers.alt,
                shift: input.modifiers.shift,
                meta: input.modifiers.mac_cmd || input.modifiers.command,
            };

            for ev in &input.events {
                match ev {
                    egui::Event::PointerButton {
                        pos,
                        button,
                        pressed,
                        ..
                    } if rect.contains(*pos) => {
                        let (x, y) = to_norm(*pos);
                        let btn = match button {
                            egui::PointerButton::Primary => MouseButton::Left,
                            egui::PointerButton::Secondary => MouseButton::Right,
                            egui::PointerButton::Middle => MouseButton::Middle,
                            _ => continue,
                        };
                        let msg = if *pressed {
                            InputEvent::MouseDown { x, y, button: btn }
                        } else {
                            InputEvent::MouseUp { x, y, button: btn }
                        };
                        let _ = self.cmd_tx.send(UiCommand::SendControl {
                            peer_id: peer_id.clone(),
                            msg: P2pControlMessage::Input(msg),
                        });
                    }
                    egui::Event::MouseWheel { delta, .. } if response.hovered() => {
                        let _ = self.cmd_tx.send(UiCommand::SendControl {
                            peer_id: peer_id.clone(),
                            msg: P2pControlMessage::Input(InputEvent::MouseWheel {
                                delta_x: delta.x as f64,
                                delta_y: delta.y as f64,
                            }),
                        });
                    }
                    egui::Event::Key {
                        key,
                        pressed,
                        repeat,
                        ..
                    } if !repeat => {
                        if let Some(name) = egui_key_name(*key) {
                            let msg = if *pressed {
                                InputEvent::KeyDown {
                                    key: name,
                                    modifiers,
                                }
                            } else {
                                InputEvent::KeyUp {
                                    key: name,
                                    modifiers,
                                }
                            };
                            let _ = self.cmd_tx.send(UiCommand::SendControl {
                                peer_id: peer_id.clone(),
                                msg: P2pControlMessage::Input(msg),
                            });
                        }
                    }
                    _ => {}
                }
            }
        });
    }
}

impl eframe::App for DeskLinkApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.drain_backend_events(ctx);
        self.poll_auto_clipboard();

        if self.compact_mode {
            egui::CentralPanel::default().show(ctx, |ui| {
                self.render_compact_bar(ui, ctx);
            });
            self.render_modals(ctx);
            return;
        }

        self.render_anydesk_chrome(ctx);

        let body_bg = if self.storage.dark_mode {
            egui::Color32::from_rgb(24, 26, 31)
        } else {
            egui::Color32::from_rgb(252, 252, 253)
        };

        egui::CentralPanel::default()
            .frame(
                egui::Frame::none()
                    .fill(body_bg)
                    .inner_margin(egui::Margin::symmetric(20.0, 10.0)),
            )
            .show(ctx, |ui| match self.active_tab.clone() {
                ActiveTab::Home => self.render_home_tab(ui, ctx),
                ActiveTab::Settings => render_settings_tab(
                    ui,
                    ctx,
                    SettingsViewContext {
                        storage: &mut self.storage,
                        selected: &mut self.settings_section,
                        device_alias_input: &mut self.device_alias_input,
                        new_unattended_pw: &mut self.new_unattended_password,
                        acl_input: &mut self.acl_input,
                        wol_name_input: &mut self.wol_name_input,
                        cached_printers: &mut self.cached_printers,
                        cached_audio_devices: &mut self.cached_audio_devices,
                        license_feedback: &mut self.license_feedback,
                        wol_feedback: &mut self.wol_feedback,
                        server_status: &self.server_status,
                        network_status: &self.network_status,
                        status_banner: &mut self.status_banner,
                        cmd_tx: &self.cmd_tx,
                        apply_theme: &apply_anydesk_theme,
                    },
                ),
                ActiveTab::Session(peer_id) => self.render_session_tab(ui, ctx, peer_id),
            });

        self.render_modals(ctx);
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        let _ = self.cmd_tx.send(UiCommand::DisconnectAll);
    }
}

fn is_installed_in_local_appdata() -> bool {
    let Some(local) = std::env::var_os("LOCALAPPDATA") else {
        return true;
    };
    PathBuf::from(local)
        .join("DeskLink")
        .join("DeskLink.exe")
        .is_file()
}

fn install_with_options(
    desktop_shortcut: bool,
    start_menu_shortcut: bool,
    _autostart: bool,
    open_firewall: bool,
) -> Result<PathBuf, String> {
    let local = std::env::var_os("LOCALAPPDATA")
        .ok_or_else(|| "تعذر العثور على LOCALAPPDATA".to_string())?;
    let dir = PathBuf::from(local).join("DeskLink");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let dest = dir.join("DeskLink.exe");
    let src = std::env::current_exe().map_err(|e| e.to_string())?;

    if !src.eq(&dest) {
        std::fs::copy(&src, &dest).map_err(|e| e.to_string())?;
    }

    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let dest_s = dest.to_string_lossy().replace('\'', "''");

        if desktop_shortcut {
            let ps = format!(
                "$ws = New-Object -ComObject WScript.Shell; \
                 $sc = $ws.CreateShortcut([Environment]::GetFolderPath('Desktop') + '\\DeskLink.lnk'); \
                 $sc.TargetPath = '{dest_s}'; \
                 $sc.IconLocation = '{dest_s},0'; \
                 $sc.Save()"
            );
            let _ = std::process::Command::new("powershell")
                .args(["-NoProfile", "-Command", &ps])
                .creation_flags(CREATE_NO_WINDOW)
                .status();
        }

        if start_menu_shortcut {
            let ps = format!(
                "$ws = New-Object -ComObject WScript.Shell; \
                 $sc = $ws.CreateShortcut([Environment]::GetFolderPath('Programs') + '\\DeskLink.lnk'); \
                 $sc.TargetPath = '{dest_s}'; \
                 $sc.IconLocation = '{dest_s},0'; \
                 $sc.Save()"
            );
            let _ = std::process::Command::new("powershell")
                .args(["-NoProfile", "-Command", &ps])
                .creation_flags(CREATE_NO_WINDOW)
                .status();
        }

        if open_firewall {
            for (name, proto, port) in [
                ("DeskLink Signaling TCP", "TCP", "9000"),
                ("DeskLink LAN Discovery UDP", "UDP", "45888"),
            ] {
                let _ = std::process::Command::new("netsh")
                    .args([
                        "advfirewall",
                        "firewall",
                        "add",
                        "rule",
                        &format!("name={name}"),
                        "dir=in",
                        "action=allow",
                        &format!("protocol={proto}"),
                        &format!("localport={port}"),
                    ])
                    .creation_flags(CREATE_NO_WINDOW)
                    .output();
            }
        }
    }
    Ok(dest)
}

fn uninstall_from_local_appdata() -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let ps = "$d = [Environment]::GetFolderPath('Desktop') + '\\DeskLink.lnk'; \
                  $p = [Environment]::GetFolderPath('Programs') + '\\DeskLink.lnk'; \
                  if (Test-Path $d) { Remove-Item -Force $d }; \
                  if (Test-Path $p) { Remove-Item -Force $p }";
        let _ = std::process::Command::new("powershell")
            .args(["-NoProfile", "-Command", ps])
            .creation_flags(CREATE_NO_WINDOW)
            .status();
    }
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        let exe = PathBuf::from(local).join("DeskLink").join("DeskLink.exe");
        if exe.is_file() {
            let cur = std::env::current_exe().ok();
            if cur.as_ref() != Some(&exe) {
                std::fs::remove_file(&exe).map_err(|e| e.to_string())?;
            }
        }
    }
    Ok(())
}

fn configure_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    for (name, path) in [
        ("segoe_ui", "C:\\Windows\\Fonts\\segoeui.ttf"),
        ("tahoma", "C:\\Windows\\Fonts\\tahoma.ttf"),
    ] {
        if let Ok(bytes) = std::fs::read(path) {
            fonts
                .font_data
                .insert(name.to_owned(), egui::FontData::from_owned(bytes));
            if let Some(family) = fonts.families.get_mut(&egui::FontFamily::Proportional) {
                family.insert(0, name.to_owned());
            }
        }
    }
    ctx.set_fonts(fonts);
}

fn apply_anydesk_theme(ctx: &egui::Context, dark_mode: bool) {
    let mut visuals = if dark_mode {
        egui::Visuals::dark()
    } else {
        egui::Visuals::light()
    };
    visuals.widgets.noninteractive.rounding = egui::Rounding::same(6.0);
    visuals.widgets.inactive.rounding = egui::Rounding::same(6.0);
    visuals.widgets.hovered.rounding = egui::Rounding::same(6.0);
    visuals.widgets.active.rounding = egui::Rounding::same(6.0);
    visuals.selection.bg_fill = ANYDESK_RED;
    ctx.set_visuals(visuals);
}

fn egui_key_name(key: egui::Key) -> Option<String> {
    let s = match key {
        egui::Key::Enter => "Enter",
        egui::Key::Backspace => "Backspace",
        egui::Key::Tab => "Tab",
        egui::Key::Escape => "Escape",
        egui::Key::Space => "Space",
        egui::Key::ArrowUp => "ArrowUp",
        egui::Key::ArrowDown => "ArrowDown",
        egui::Key::ArrowLeft => "ArrowLeft",
        egui::Key::ArrowRight => "ArrowRight",
        egui::Key::Delete => "Delete",
        egui::Key::Home => "Home",
        egui::Key::End => "End",
        egui::Key::PageUp => "PageUp",
        egui::Key::PageDown => "PageDown",
        other => return Some(other.name().to_lowercase()),
    };
    Some(s.to_string())
}
