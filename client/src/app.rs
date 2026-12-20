use crate::address_book::AddressBook;
use crate::arabic::{ar, tr};
use crate::audit_log::{SessionAuditEntry, SessionAuditLog};
use crate::i18n::{l, t};
use crate::ui::theme::{
    apply_anydesk_theme, configure_fonts, push_clipboard_history, ANYDESK_RED, STATUS_GREEN,
    STATUS_RED, STATUS_YELLOW,
};
use crate::bridge::{
    default_browse_dir, read_dir_entries, start_backend, BackendEvent, ServerStatus, SessionRole,
    UiCommand,
};
use crate::license::{active_max_sessions, current_yyyymmdd, verify_license_key, LicenseTier};
use crate::net_auto::{open_url_in_browser, parse_connect_target, NetworkEndpoints, RouteKind};
use crate::port_forward::NetworkStatus;
use crate::settings_ui::{render_settings_tab, SettingsSection, SettingsViewContext};
use crate::storage::{ClientStorage, InteractiveAccessPolicy};
use crate::updater::UpdateInfo;
use crate::webrtc_peer::{IceConfig, TransportKind};
use arboard::Clipboard;
use common::{
    DeviceId, FileEntry, InputEvent, P2pControlMessage, PermissionProfile, SessionPermissions,
    StreamQuality, SystemStats,
};
use eframe::egui;
use std::collections::HashMap;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, AtomicU8, Ordering};
use std::sync::mpsc;

static UI_HEARTBEAT_MS: AtomicU64 = AtomicU64::new(0);
static UI_STAGE: AtomicU8 = AtomicU8::new(0);
static UI_START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();

pub(crate) fn mark_ui_stage(stage: u8) {
    let start = UI_START.get_or_init(Instant::now);
    UI_STAGE.store(stage, Ordering::Release);
    UI_HEARTBEAT_MS.store(start.elapsed().as_millis() as u64, Ordering::Release);
}
use std::time::{Duration, Instant};
use tokio::sync::mpsc as tokio_mpsc;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ActiveTab {
    Home,
    Settings,
    Session(DeviceId),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum HomeFilter {
    All,
    Favorites,
    Recent,
    Discovered,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ViewLayout {
    Grid,
    List,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum KeyboardLayoutMode {
    Auto,
    Translate,
    Map1to1,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ScaleMode {
    Fit,
    Stretch,
    Original,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum MonitorViewMode {
    Single,
    SideBySide,
    PictureInPicture,
}

pub(crate) struct PendingRequest {
    pub(crate) from: DeviceId,
    pub(crate) caller_name: String,
    pub(crate) profile: PermissionProfile,
    pub(crate) permissions: SessionPermissions,
}

pub(crate) struct PendingFileConfirm {
    pub(crate) peer_id: DeviceId,
    pub(crate) transfer_id: u64,
    pub(crate) file_name: String,
    pub(crate) total_size: u64,
}

#[derive(Debug, Clone)]
pub(crate) struct ChatEntry {
    pub(crate) sender: String,
    pub(crate) text: String,
    pub(crate) is_self: bool,
}

#[derive(Debug, Clone)]
pub(crate) struct TransferProgress {
    pub(crate) file_name: String,
    pub(crate) transferred: u64,
    pub(crate) total: u64,
    pub(crate) is_upload: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ToolbarMenu {
    Display,
    Control,
    Tools,
    Permissions,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum WhiteboardTool {
    Freehand,
    Arrow,
    Rect,
    Laser,
}

#[derive(Debug, Clone)]
pub(crate) struct WhiteboardStroke {
    pub(crate) points: Vec<(f32, f32)>,
    pub(crate) color: [u8; 3],
}

pub(crate) struct SessionTabState {
    #[allow(dead_code)]
    pub(crate) session_id: String,
    pub(crate) role: SessionRole,
    pub(crate) permissions: SessionPermissions,
    pub(crate) transport_kind: TransportKind,
    pub(crate) route_kind: Option<RouteKind>,
    pub(crate) viewer_input_enabled: bool,
    pub(crate) keyboard_layout: KeyboardLayoutMode,
    pub(crate) active_monitor: usize,
    pub(crate) monitor_view_mode: MonitorViewMode,
    pub(crate) scale_mode: ScaleMode,
    pub(crate) stream_quality: StreamQuality,
    pub(crate) is_recording: bool,
    pub(crate) audio_muted: bool,
    pub(crate) privacy_mode: bool,
    pub(crate) whiteboard_active: bool,
    pub(crate) whiteboard_tool: WhiteboardTool,
    pub(crate) whiteboard_color: [u8; 3],
    pub(crate) whiteboard_strokes: Vec<WhiteboardStroke>,
    pub(crate) active_stroke: Option<Vec<(f32, f32)>>,
    pub(crate) laser_pos: Option<(f32, f32, Instant)>,
    pub(crate) remote_texture: Option<egui::TextureHandle>,
    pub(crate) frame_seq: u64,
    pub(crate) last_uploaded_frame_seq: u64,
    pub(crate) last_tex_upload_at: Instant,
    pub(crate) last_pointer_norm: Option<(f64, f64)>,
    pub(crate) last_mouse_move_at: Instant,
    pub(crate) frame_counter: u32,
    pub(crate) fps_tick: Instant,
    pub(crate) started_at: Instant,
    pub(crate) current_fps: u32,
    pub(crate) tx_input_count: u64,

    pub(crate) show_chat_panel: bool,
    pub(crate) chat_input: String,
    pub(crate) chat_history: Vec<ChatEntry>,
    pub(crate) unread_chat_count: usize,

    pub(crate) show_file_transfer_modal: bool,
    pub(crate) remote_dir: String,
    pub(crate) remote_entries: Vec<FileEntry>,
    pub(crate) selected_remote_file: Option<String>,
    pub(crate) file_transfer_status: Option<String>,
    pub(crate) transfer_progress: Option<TransferProgress>,

    pub(crate) show_clipboard_modal: bool,
    pub(crate) clipboard_draft: String,
    pub(crate) clipboard_history: Vec<String>,
    pub(crate) clipboard_search: String,

    pub(crate) show_system_monitor: bool,
    pub(crate) remote_system_stats: Option<SystemStats>,
    pub(crate) process_search_query: String,
    pub(crate) show_terminal_modal: bool,
    pub(crate) terminal_input: String,
    pub(crate) terminal_history: Vec<String>,
    pub(crate) video_paused: bool,
    pub(crate) show_hud_details: bool,
    pub(crate) ping_ms: Option<u32>,
    pub(crate) show_live_sys_bar: bool,
    pub(crate) last_stats_poll_at: Instant,
    pub(crate) started_at_unix: u64,
    pub(crate) bytes_transferred: u64,
}

impl SessionTabState {
    fn new(session_id: String, role: SessionRole, permissions: SessionPermissions) -> Self {
        let allow_input = permissions.allow_input;
        Self {
            session_id,
            role,
            permissions,
            transport_kind: TransportKind::Connecting,
            route_kind: None,
            viewer_input_enabled: allow_input,
            keyboard_layout: KeyboardLayoutMode::Auto,
            active_monitor: 1,
            monitor_view_mode: MonitorViewMode::Single,
            scale_mode: ScaleMode::Fit,
            stream_quality: StreamQuality::Balanced,
            is_recording: false,
            audio_muted: false,
            privacy_mode: false,
            whiteboard_active: false,
            whiteboard_tool: WhiteboardTool::Freehand,
            whiteboard_color: [239, 68, 59],
            whiteboard_strokes: Vec::new(),
            active_stroke: None,
            laser_pos: None,
            remote_texture: None,
            frame_seq: 0,
            last_uploaded_frame_seq: 0,
            last_tex_upload_at: Instant::now() - Duration::from_secs(1),
            last_pointer_norm: None,
            last_mouse_move_at: Instant::now(),
            frame_counter: 0,
            fps_tick: Instant::now(),
            started_at: Instant::now(),
            current_fps: 0,
            tx_input_count: 0,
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
            clipboard_history: Vec::new(),
            clipboard_search: String::new(),
            show_system_monitor: false,
            remote_system_stats: None,
            process_search_query: String::new(),
            show_terminal_modal: false,
            terminal_input: String::new(),
            terminal_history: Vec::new(),
            video_paused: false,
            show_hud_details: false,
            ping_ms: None,
            show_live_sys_bar: true,
            last_stats_poll_at: Instant::now() - Duration::from_secs(5),
            started_at_unix: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0),
            bytes_transferred: 0,
        }
    }
}

pub struct DeskLinkApp {
    pub(crate) cmd_tx: tokio_mpsc::UnboundedSender<UiCommand>,
    pub(crate) evt_rx: mpsc::Receiver<BackendEvent>,
    pub(crate) storage: ClientStorage,

    pub(crate) active_tab: ActiveTab,
    pub(crate) home_filter: HomeFilter,
    pub(crate) view_layout: ViewLayout,
    pub(crate) compact_mode: bool,
    pub(crate) fullscreen_session: bool,
    pub(crate) server_status: ServerStatus,
    pub(crate) network_status: NetworkStatus,
    pub(crate) network_endpoints: NetworkEndpoints,
    pub(crate) tailscale_connecting: bool,

    pub(crate) device_alias_input: String,
    pub(crate) remote_id_input: String,
    pub(crate) home_search_query: String,
    pub(crate) status_banner: Option<String>,
    pub(crate) status_banner_at: Option<Instant>,
    pub(crate) last_seen_banner: Option<String>,

    // Modals & Settings
    pub(crate) settings_section: SettingsSection,
    pub(crate) show_password_modal: bool,
    pub(crate) new_unattended_password: String,
    pub(crate) show_install_modal: bool,
    pub(crate) install_desktop_shortcut: bool,
    pub(crate) install_start_menu_shortcut: bool,
    pub(crate) install_autostart: bool,
    pub(crate) install_firewall: bool,
    pub(crate) show_permissions_modal: bool,

    // On-demand remote password prompt
    pub(crate) connect_pw_target: Option<DeviceId>,
    pub(crate) connect_pw_input: String,

    // Rename saved session modal
    pub(crate) rename_target: Option<DeviceId>,
    pub(crate) rename_input: String,
    pub(crate) rename_notes_input: String,

    // Access Control List & Settings UI state
    pub(crate) acl_input: String,
    pub(crate) wol_name_input: String,
    pub(crate) cached_printers: Vec<String>,
    pub(crate) cached_audio_devices: Vec<String>,
    pub(crate) license_feedback: Option<(bool, String)>,
    pub(crate) wol_feedback: Option<(bool, String)>,

    // LAN discovered peers
    pub(crate) discovered_peers: Vec<(DeviceId, String, SocketAddr)>,

    pub(crate) pending_request: Option<PendingRequest>,
    pub(crate) pending_file_confirm: Option<PendingFileConfirm>,
    pub(crate) connecting_target: Option<DeviceId>,

    pub(crate) sessions: HashMap<DeviceId, SessionTabState>,
    pub(crate) session_order: Vec<DeviceId>,
    pub(crate) next_session_seq: u64,
    pub(crate) active_toolbar_menu: Option<ToolbarMenu>,

    pub(crate) local_dir: PathBuf,
    pub(crate) local_entries: Vec<FileEntry>,
    pub(crate) selected_local_file: Option<String>,

    pub(crate) clipboard_rx: mpsc::Receiver<String>,
    pub(crate) local_dir_tx: mpsc::Sender<(PathBuf, Vec<FileEntry>)>,
    pub(crate) local_dir_rx: mpsc::Receiver<(PathBuf, Vec<FileEntry>)>,
    pub(crate) egui_ctx: egui::Context,
    pub(crate) install_rx: Option<mpsc::Receiver<Result<String, String>>>,
    pub(crate) last_clipboard_text: String,
    pub(crate) last_remote_clipboard_text: String,

    pub(crate) address_book: AddressBook,
    pub(crate) ab_group_filter: Option<String>,
    pub(crate) ab_search_query: String,
    pub(crate) show_ab_modal: bool,
    pub(crate) ab_edit_id: String,
    pub(crate) ab_edit_alias: String,
    pub(crate) ab_edit_group: String,
    pub(crate) ab_edit_notes: String,
    pub(crate) ab_edit_fav: bool,
    pub(crate) available_update: Option<UpdateInfo>,
    pub(crate) update_download_state: UpdateDownloadState,
    pub(crate) audit_log: SessionAuditLog,
    pub(crate) auto_connect_target: Option<DeviceId>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum UpdateDownloadState {
    Idle,
    Downloading { downloaded: u64, total: u64 },
    Ready(std::path::PathBuf),
    Failed(String),
}

impl DeskLinkApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        configure_fonts(&cc.egui_ctx);
        let storage = ClientStorage::load();
        let address_book = AddressBook::load();
        let audit_log = SessionAuditLog::load();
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

        let initial_license_banner = {
            let trimmed = storage.license_key.trim();
            if trimmed.is_empty() {
                None
            } else if let Err(err) = verify_license_key(trimmed, current_yyyymmdd()) {
                Some(format!("تنبيه الترخيص: {err} — تم الرجوع للنسخة المجانية"))
            } else {
                None
            }
        };

        let acl_input = storage
            .access_whitelist
            .iter()
            .map(|id| id.as_str().to_string())
            .collect::<Vec<_>>()
            .join(", ");

        mark_ui_stage(0);
        std::thread::spawn(|| {
            let mut reported = false;
            loop {
                std::thread::sleep(Duration::from_millis(500));
                let start = UI_START.get_or_init(Instant::now);
                let now_ms = start.elapsed().as_millis() as u64;
                let last = UI_HEARTBEAT_MS.load(Ordering::Acquire);
                let stage = UI_STAGE.load(Ordering::Acquire);
                if stage != 8 && stage != 0 && now_ms.saturating_sub(last) > 2000 {
                    if !reported {
                        reported = true;
                        tracing::error!(stage, stalled_ms = now_ms.saturating_sub(last), "UI THREAD HUNG");
                    }
                } else {
                    reported = false;
                }
            }
        });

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
            default_permissions: storage.default_permissions.clone(),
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
        let _ = cmd_tx.send(UiCommand::SetNetworkPrefs {
            prefer_tailscale: storage.prefer_tailscale,
            auto_refresh_endpoints: storage.auto_refresh_endpoints,
            auto_lock_on_disconnect: storage.auto_lock_on_disconnect,
        });
        let _ = cmd_tx.send(UiCommand::ConnectServer(storage.server_url.clone()));

        let local_dir = default_browse_dir();
        let (local_dir_tx, local_dir_rx) = mpsc::channel::<(PathBuf, Vec<FileEntry>)>();
        {
            let dir_init = local_dir.clone();
            let tx_init = local_dir_tx.clone();
            let ctx_init = cc.egui_ctx.clone();
            std::thread::spawn(move || {
                let entries = read_dir_entries(&dir_init).unwrap_or_default();
                let _ = tx_init.send((dir_init, entries));
                ctx_init.request_repaint();
            });
        }
        let local_entries = Vec::new();

        let (clip_tx, clipboard_rx) = mpsc::channel::<String>();
        let clip_ctx = cc.egui_ctx.clone();
        std::thread::spawn(move || {
            let mut cb = Clipboard::new().ok();
            let mut last = String::new();
            loop {
                std::thread::sleep(Duration::from_millis(800));
                if let Some(c) = cb.as_mut() {
                    if let Ok(text) = c.get_text() {
                        if !text.is_empty() && text != last {
                            last = text.clone();
                            if clip_tx.send(text).is_err() {
                                break;
                            }
                            clip_ctx.request_repaint();
                        }
                    }
                }
            }
        });

        Self {
            cmd_tx,
            evt_rx,
            storage,
            active_tab: ActiveTab::Home,
            home_filter: HomeFilter::All,
            view_layout: ViewLayout::Grid,
            compact_mode: false,
            fullscreen_session: false,
            active_toolbar_menu: None,
            server_status: ServerStatus::Connecting,
            network_status: NetworkStatus::default(),
            network_endpoints: NetworkEndpoints::default(),
            tailscale_connecting: false,
            device_alias_input,
            remote_id_input: String::new(),
            home_search_query: String::new(),
            status_banner: initial_license_banner,
            status_banner_at: None,
            last_seen_banner: None,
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
            connecting_target: None,
            sessions: HashMap::new(),
            session_order: Vec::new(),
            next_session_seq: 1,
            local_dir,
            local_entries,
            selected_local_file: None,
            clipboard_rx,
            local_dir_tx,
            local_dir_rx,
            egui_ctx: cc.egui_ctx.clone(),
            install_rx: None,
            last_clipboard_text: String::new(),
            last_remote_clipboard_text: String::new(),
            address_book,
            ab_group_filter: None,
            ab_search_query: String::new(),
            show_ab_modal: false,
            ab_edit_id: String::new(),
            ab_edit_alias: String::new(),
            ab_edit_group: "عام".to_string(),
            ab_edit_notes: String::new(),
            ab_edit_fav: true,
            available_update: None,
            update_download_state: UpdateDownloadState::Idle,
            audit_log,
            auto_connect_target: None,
        }
    }

    pub(crate) fn set_compact_mode(&mut self, ctx: &egui::Context, compact: bool) {
        self.compact_mode = compact;
        let size = if compact {
            egui::vec2(380.0, 110.0)
        } else {
            egui::vec2(980.0, 640.0)
        };
        ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(size));
    }

    pub(crate) fn refresh_local_dir(&mut self) {
        self.selected_local_file = None;
        let dir = self.local_dir.clone();
        let tx = self.local_dir_tx.clone();
        let ctx = self.egui_ctx.clone();
        std::thread::spawn(move || {
            let entries = read_dir_entries(&dir).unwrap_or_default();
            let _ = tx.send((dir, entries));
            ctx.request_repaint();
        });
    }

    fn poll_auto_clipboard(&mut self) {
        let mut latest_clip: Option<String> = None;
        while let Ok(text) = self.clipboard_rx.try_recv() {
            latest_clip = Some(text);
        }
        let Some(text) = latest_clip else {
            return;
        };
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

    fn drain_backend_events(&mut self, ctx: &egui::Context) {
        while let Ok((dir, entries)) = self.local_dir_rx.try_recv() {
            if dir == self.local_dir {
                self.local_entries = entries;
            }
        }
        if let Some(rx) = &self.install_rx {
            if let Ok(res) = rx.try_recv() {
                self.install_rx = None;
                match res {
                    Ok(msg) => {
                        self.status_banner = Some(msg);
                        self.show_install_modal = false;
                    }
                    Err(err) => {
                        self.status_banner = Some(err);
                    }
                }
            }
        }

        let mut latest_frames: HashMap<DeviceId, (u32, u32, Vec<u8>)> = HashMap::new();
        while let Ok(ev) = self.evt_rx.try_recv() {
            match ev {
                BackendEvent::ConnectionState(state) => {
                    if let ServerStatus::Connected(ref id) = state {
                        if self.storage.permanent_id.is_none() {
                            self.storage.permanent_id = Some(id.clone());
                            self.storage.save();
                        }
                        if let Some(target) = self.auto_connect_target.take() {
                            self.remote_id_input = target.formatted();
                            self.connect_to_id(target, None);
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
                    self.connecting_target = None;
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
                    let seq = self.next_session_seq;
                    self.next_session_seq = self.next_session_seq.saturating_add(1);
                    let sid = format!("sess-{}-{seq}", peer_id.as_str());
                    let mut tab_state = SessionTabState::new(sid, role, permissions);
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
                            msg: P2pControlMessage::SetQuality {
                                quality: self.storage.default_quality,
                            },
                        });
                    }

                    self.sessions.insert(peer_id.clone(), tab_state);
                    self.active_tab = ActiveTab::Session(peer_id);
                }
                BackendEvent::SessionEnded { peer_id, reason } => {
                    if self
                        .pending_request
                        .as_ref()
                        .is_some_and(|r| r.from == peer_id)
                    {
                        self.pending_request = None;
                    }
                    if self.connecting_target.as_ref() == Some(&peer_id) {
                        self.connecting_target = None;
                    }
                    if let Some(sess) = self.sessions.remove(&peer_id) {
                        let ended_at = std::time::SystemTime::now()
                            .duration_since(std::time::UNIX_EPOCH)
                            .map(|d| d.as_secs())
                            .unwrap_or(sess.started_at_unix);
                        let route_str = sess
                            .route_kind
                            .map(|r| r.badge().trim_matches(['[', ']']).to_string())
                            .unwrap_or_else(|| match sess.transport_kind {
                                TransportKind::P2pDirect => "P2P".into(),
                                TransportKind::Relay => "Relay".into(),
                                _ => "Direct".into(),
                            });
                        self.audit_log.record(SessionAuditEntry {
                            peer_id: peer_id.as_str().to_string(),
                            role: match sess.role {
                                SessionRole::Host => "Host".into(),
                                SessionRole::Viewer => "Viewer".into(),
                            },
                            route: route_str,
                            started_at_unix: sess.started_at_unix,
                            ended_at_unix: ended_at,
                            duration_secs: sess.started_at.elapsed().as_secs(),
                            bytes_transferred: sess.bytes_transferred,
                        });
                        self.audit_log.save();
                    }
                    self.session_order.retain(|id| id != &peer_id);
                    self.active_toolbar_menu = None;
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
                    latest_frames.insert(peer_id, (width, height, rgba));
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
                    ctx.copy_text(text.clone());
                    if let ActiveTab::Session(ref peer_id) = self.active_tab {
                        if let Some(sess) = self.sessions.get_mut(peer_id) {
                            sess.clipboard_draft = text.clone();
                            push_clipboard_history(&mut sess.clipboard_history, text);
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
                BackendEvent::ScreenshotSaved(path) => {
                    self.status_banner = Some(format!("تم حفظ اللقطة: {}", path.display()));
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
                        sess.bytes_transferred = sess.bytes_transferred.max(transferred);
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
                BackendEvent::NetworkEndpointsUpdated(ep) => {
                    self.network_endpoints = ep;
                }
                BackendEvent::TailscaleConnectResult {
                    ok: _,
                    message,
                    endpoints,
                } => {
                    self.tailscale_connecting = false;
                    self.network_endpoints = endpoints;
                    self.status_banner = Some(message);
                }
                BackendEvent::SessionRouteSelected { peer_id, route } => {
                    if let Some(sess) = self.sessions.get_mut(&peer_id) {
                        sess.route_kind = Some(route);
                    }
                }
                BackendEvent::AutoUpdateAvailable(info) => {
                    self.available_update = Some(info);
                }
                BackendEvent::UpdateDownloadProgress { downloaded, total } => {
                    self.update_download_state =
                        UpdateDownloadState::Downloading { downloaded, total };
                }
                BackendEvent::UpdateReadyToInstall(path) => {
                    self.update_download_state = UpdateDownloadState::Ready(path);
                }
                BackendEvent::UpdateDownloadFailed(err) => {
                    self.update_download_state = UpdateDownloadState::Failed(err);
                }
                BackendEvent::PingRtt { peer_id, rtt_ms } => {
                    if let Some(sess) = self.sessions.get_mut(&peer_id) {
                        sess.ping_ms = Some(rtt_ms);
                    }
                }
                BackendEvent::TerminalOutputReceived {
                    peer_id,
                    stdout,
                    stderr,
                    exit_code,
                } => {
                    if let Some(sess) = self.sessions.get_mut(&peer_id) {
                        if !stdout.trim().is_empty() {
                            sess.terminal_history.push(stdout.trim_end().to_string());
                        }
                        if !stderr.trim().is_empty() {
                            sess.terminal_history.push(format!("[ERR] {}", stderr.trim_end()));
                        }
                        if let Some(code) = exit_code {
                            sess.terminal_history.push(format!("[exit {code}]"));
                        }
                    }
                }
                BackendEvent::SystemStatsReceived { peer_id, stats } => {
                    if let Some(sess) = self.sessions.get_mut(&peer_id) {
                        sess.remote_system_stats = Some(stats);
                    }
                }
                BackendEvent::ProcessKilled {
                    peer_id,
                    pid,
                    ok,
                    message,
                } => {
                    self.status_banner = Some(if ok {
                        format!("تم إنهاء العملية ({pid}): {message}")
                    } else {
                        format!("تعذر إنهاء العملية ({pid}): {message}")
                    });
                    if ok {
                        let _ = self.cmd_tx.send(UiCommand::SendControl {
                            peer_id,
                            msg: P2pControlMessage::GetSystemStatsRequest,
                        });
                    }
                }
                BackendEvent::PrintersListed(list) => {
                    self.cached_printers = list;
                }
                BackendEvent::AudioDevicesListed(list) => {
                    self.cached_audio_devices = list;
                }
                BackendEvent::LicenseFileLoaded(res) => match res {
                    Ok(key) => {
                        let today = current_yyyymmdd();
                        match verify_license_key(&key, today) {
                            Ok(info) => {
                                self.storage.license_key = key.clone();
                                self.storage.save();
                                let msg = format!(
                                    "تم استيراد وتفعيل {} لـ {} ({})",
                                    info.tier.display_name(),
                                    info.holder,
                                    info.formatted_expiry()
                                );
                                self.license_feedback = Some((true, msg.clone()));
                                self.status_banner = Some(msg);
                            }
                            Err(err) => {
                                self.license_feedback = Some((false, err.clone()));
                                self.status_banner = Some(err);
                            }
                        }
                    }
                    Err(err) => {
                        self.license_feedback = Some((false, err));
                    }
                },
                BackendEvent::ErrorMessage(msg) => {
                    self.connecting_target = None;
                    self.status_banner = Some(msg);
                }
            }
        }

        let mut repainted_active_video = false;
        for (peer_id, (width, height, rgba)) in latest_frames {
            let is_active_tab = self.active_tab == ActiveTab::Session(peer_id.clone());
            if let Some(sess) = self.sessions.get_mut(&peer_id) {
                sess.frame_seq = sess.frame_seq.saturating_add(1);
                sess.frame_counter += 1;
                if sess.fps_tick.elapsed() >= Duration::from_secs(1) {
                    sess.current_fps = sess.frame_counter;
                    sess.frame_counter = 0;
                    sess.fps_tick = Instant::now();
                }
                let due_for_upload =
                    sess.last_tex_upload_at.elapsed() >= Duration::from_millis(16);
                if is_active_tab
                    && sess.frame_seq != sess.last_uploaded_frame_seq
                    && (sess.remote_texture.is_none() || due_for_upload)
                {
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
                    sess.last_uploaded_frame_seq = sess.frame_seq;
                    sess.last_tex_upload_at = Instant::now();
                    repainted_active_video = true;
                }
            }
        }
        if repainted_active_video {
            ctx.request_repaint();
        }
    }

    pub(crate) fn connect_to_id(&mut self, target: DeviceId, plain_password: Option<&str>) {
        self.connect_to_id_with_hints(target, plain_password, None, None);
    }

    fn connect_to_id_with_hints(
        &mut self,
        target: DeviceId,
        plain_password: Option<&str>,
        remote_lan_ip: Option<String>,
        remote_tailscale_ip: Option<String>,
    ) {
        if let Err(max_s) = can_open_new_session(
            self.sessions.len(),
            self.sessions.contains_key(&target),
            &self.storage.license_key,
            current_yyyymmdd(),
        ) {
            self.status_banner = Some(format!(
                "بلغت الحد الأقصى للجلسات المتزامنة ({max_s}) في باقتك الحالية — قم بترقية الترخيص في الإعدادات."
            ));
            return;
        }

        let password_hash = plain_password
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ClientStorage::hash_password);

        self.connecting_target = Some(target.clone());
        self.status_banner = None;
        let _ = self.cmd_tx.send(UiCommand::SmartConnect {
            target,
            password_hash,
            remote_lan_ip,
            remote_tailscale_ip,
        });
    }

    fn trigger_connect_from_bar(&mut self, with_password_prompt: bool) {
        match parse_connect_target(&self.remote_id_input) {
            Some((target, hints)) => {
                if with_password_prompt {
                    self.connect_pw_target = Some(target);
                    self.connect_pw_input.clear();
                } else {
                    self.connect_to_id_with_hints(
                        target,
                        None,
                        hints.lan_ip,
                        hints.tailscale_ip,
                    );
                }
            }
            None => {
                self.status_banner = Some("يرجى إدخال معرف صحيح من 9 أرقام أو رابط دعوة DeskLink".into());
            }
        }
    }

    #[allow(dead_code)]
    fn save_local_screenshot(&mut self, peer_id: &DeviceId) {
        if !self.sessions.contains_key(peer_id) {
            return;
        }
        let _ = self.cmd_tx.send(UiCommand::SaveScreenshot {
            peer_id: peer_id.clone(),
        });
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

        // Allow F11 to toggle fullscreen during an active session
        if matches!(self.active_tab, ActiveTab::Session(_))
            && ctx.input(|i| i.key_pressed(egui::Key::F11))
        {
            self.fullscreen_session = !self.fullscreen_session;
            ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(self.fullscreen_session));
        }

        let in_fullscreen_session =
            self.fullscreen_session && matches!(self.active_tab, ActiveTab::Session(_));

        if !in_fullscreen_session {
            if let Some(upd) = self.available_update.clone() {
                let upd_bg = if self.storage.dark_mode {
                    egui::Color32::from_rgb(30, 52, 42)
                } else {
                    egui::Color32::from_rgb(232, 248, 238)
                };
                egui::TopBottomPanel::top("auto_update_banner")
                    .frame(
                        egui::Frame::none()
                            .fill(upd_bg)
                            .inner_margin(egui::Margin::symmetric(12.0, 5.0)),
                    )
                    .show(ctx, |ui| {
                        ui.horizontal(|ui| {
                            ui.colored_label(
                                STATUS_GREEN,
                                ar(&format!("يتوفر إصدار جديد من DeskLink ({})", upd.latest_version)),
                            );
                            match &self.update_download_state {
                                UpdateDownloadState::Idle => {
                                    if let Some(asset_url) = upd.asset_url.clone() {
                                        if ui
                                            .add(
                                                egui::Button::new(
                                                    egui::RichText::new(ar("تحديث وتثبيت الآن"))
                                                        .color(egui::Color32::WHITE),
                                                )
                                                .fill(ANYDESK_RED),
                                            )
                                            .clicked()
                                        {
                                            self.update_download_state =
                                                UpdateDownloadState::Downloading {
                                                    downloaded: 0,
                                                    total: upd.asset_size,
                                                };
                                            let _ = self.cmd_tx.send(UiCommand::DownloadUpdate {
                                                asset_url,
                                                expected_size: upd.asset_size,
                                            });
                                        }
                                    }
                                    if ui.small_button(ar("صفحة الإصدار")).clicked() {
                                        open_url_in_browser(&upd.download_url);
                                    }
                                }
                                UpdateDownloadState::Downloading { downloaded, total } => {
                                    let frac = if *total > 0 {
                                        (*downloaded as f32 / *total as f32).clamp(0.0, 1.0)
                                    } else {
                                        0.25
                                    };
                                    let mb_done = *downloaded as f64 / (1024.0 * 1024.0);
                                    let label = if *total > 0 {
                                        let mb_tot = *total as f64 / (1024.0 * 1024.0);
                                        format!("{mb_done:.1} / {mb_tot:.1} MB")
                                    } else {
                                        format!("{mb_done:.1} MB")
                                    };
                                    ui.add(
                                        egui::ProgressBar::new(frac)
                                            .desired_width(170.0)
                                            .text(label),
                                    );
                                }
                                UpdateDownloadState::Ready(path) => {
                                    if ui
                                        .add(
                                            egui::Button::new(
                                                egui::RichText::new(ar("إعادة التشغيل للتثبيت الآن"))
                                                    .color(egui::Color32::WHITE),
                                            )
                                            .fill(STATUS_GREEN),
                                        )
                                        .clicked()
                                    {
                                        let _ = self.cmd_tx.send(
                                            UiCommand::ApplyUpdateAndRestart(path.clone()),
                                        );
                                    }
                                }
                                UpdateDownloadState::Failed(err) => {
                                    ui.colored_label(ANYDESK_RED, ar(err));
                                    if let Some(asset_url) = upd.asset_url.clone() {
                                        if ui.small_button(ar("إعادة المحاولة")).clicked() {
                                            self.update_download_state =
                                                UpdateDownloadState::Downloading {
                                                    downloaded: 0,
                                                    total: upd.asset_size,
                                                };
                                            let _ = self.cmd_tx.send(UiCommand::DownloadUpdate {
                                                asset_url,
                                                expected_size: upd.asset_size,
                                            });
                                        }
                                    }
                                }
                            }
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if ui.small_button("×").clicked() {
                                    self.available_update = None;
                                }
                            });
                        });
                    });
            }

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
                        egui::RichText::new(tr(&self.storage.language, "جلسة جديدة", "New Session")).color(home_fg),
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
                                    egui::RichText::new(tr(&self.storage.language, "الإعدادات", "Settings"))
                                        .color(egui::Color32::WHITE)
                                        .size(12.5),
                                )
                                .frame(false),
                            )
                            .clicked()
                        {
                            self.active_tab = if self.active_tab == ActiveTab::Settings {
                                ActiveTab::Home
                            } else {
                                ActiveTab::Settings
                            };
                        }

                        ui.add_space(6.0);
                        let theme_lbl = if self.storage.dark_mode {
                            tr(&self.storage.language, "فاتح", "Light")
                        } else {
                            tr(&self.storage.language, "داكن", "Dark")
                        };
                        if ui
                            .add(
                                egui::Button::new(
                                    egui::RichText::new(theme_lbl)
                                        .color(egui::Color32::from_rgb(210, 212, 220))
                                        .size(12.5),
                                )
                                .frame(false),
                            )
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
                    let (dot_color, tip_key) = match &self.server_status {
                        ServerStatus::Connected(_) => (STATUS_GREEN, "srv_ready"),
                        ServerStatus::Connecting => (STATUS_YELLOW, "srv_connecting"),
                        ServerStatus::Disconnected => (STATUS_RED, "srv_disconnected"),
                    };
                    let lang = self.storage.language.clone();
                    ui.colored_label(dot_color, "●").on_hover_text(l(&lang, tip_key));

                    let input_bg = if self.storage.dark_mode {
                        egui::Color32::from_rgb(24, 26, 31)
                    } else {
                        egui::Color32::WHITE
                    };
                    let input_border = if self.storage.dark_mode {
                        egui::Color32::from_rgb(56, 60, 70)
                    } else {
                        egui::Color32::from_rgb(212, 216, 224)
                    };

                    let can_connect = matches!(self.server_status, ServerStatus::Connected(_));
                    let avail_w = (ui.available_width() - 285.0).max(150.0);

                    egui::Frame::none()
                        .fill(input_bg)
                        .stroke(egui::Stroke::new(1.0_f32, input_border))
                        .rounding(egui::Rounding::same(6.0))
                        .inner_margin(egui::Margin::symmetric(10.0, 5.0))
                        .show(ui, |ui| {
                            ui.set_width(avail_w);
                            let resp = ui.add(
                                egui::TextEdit::singleline(&mut self.remote_id_input)
                                    .frame(false)
                                    .desired_width(avail_w)
                                    .hint_text(l(&lang, "connect_hint")),
                            );
                            if resp.lost_focus()
                                && ui.input(|i| i.key_pressed(egui::Key::Enter))
                                && can_connect
                            {
                                self.trigger_connect_from_bar(false);
                            }
                        });

                    let arrow_btn = egui::Button::new(
                        egui::RichText::new(format!("→ {}", l(&lang, "connect")))
                            .size(13.0)
                            .strong()
                            .color(egui::Color32::WHITE),
                    )
                    .fill(ANYDESK_RED)
                    .rounding(egui::Rounding::same(6.0))
                    .min_size(egui::vec2(82.0, 28.0));
                    if ui
                        .add_enabled(can_connect, arrow_btn)
                        .on_hover_text(l(&lang, "connect"))
                        .clicked()
                    {
                        self.trigger_connect_from_bar(false);
                    }

                    let smart_btn = egui::Button::new(
                        egui::RichText::new(format!("⚡ {}", l(&lang, "smart_connect")))
                            .size(12.5)
                            .strong()
                            .color(egui::Color32::WHITE),
                    )
                    .fill(egui::Color32::from_rgb(34, 139, 84))
                    .rounding(egui::Rounding::same(6.0))
                    .min_size(egui::vec2(104.0, 28.0));
                    if ui
                        .add_enabled(can_connect, smart_btn)
                        .on_hover_text(t(&lang, "يفحص ويختار أسرع مسار تلقائياً (LAN / Tailscale / P2P / Relay)", "Automatically selects fastest route (LAN / Tailscale / P2P / Relay)"))
                        .clicked()
                    {
                        self.trigger_connect_from_bar(false);
                    }

                    if ui
                        .add_enabled(
                            can_connect,
                            egui::Button::new("🔑")
                                .rounding(egui::Rounding::same(6.0))
                                .min_size(egui::vec2(32.0, 28.0)),
                        )
                        .on_hover_text(l(&lang, "connect_pw_tip"))
                        .clicked()
                    {
                        self.trigger_connect_from_bar(true);
                    }
                });
            });
        }
    }

    fn render_compact_bar(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        ui.vertical_centered(|ui| {
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new("◆").color(ANYDESK_RED).size(16.0));
                ui.strong(egui::RichText::new("DeskLink").size(15.0));
                ui.colored_label(
                    STATUS_GREEN,
                    ar(&format!("● جلسات نشطة: {}", self.sessions.len())),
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
}

impl eframe::App for DeskLinkApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let frame_start = Instant::now();
        let warn_slow = |section: &str, t: Instant| {
            let ms = t.elapsed().as_millis();
            if ms > 20 {
                tracing::warn!(section, ms, "UI update section exceeded 20ms");
            }
        };

        let t = Instant::now();
        mark_ui_stage(1);
        self.drain_backend_events(ctx);
        warn_slow("drain_backend_events", t);

        let t = Instant::now();
        mark_ui_stage(2);
        self.poll_auto_clipboard();
        warn_slow("poll_auto_clipboard", t);

        if self.compact_mode {
            mark_ui_stage(3);
            egui::CentralPanel::default().show(ctx, |ui| {
                self.render_compact_bar(ui, ctx);
            });
            self.render_modals(ctx);
            self.render_toast(ctx);
            mark_ui_stage(8);
            warn_slow("compact_frame", frame_start);
            return;
        }

        let t = Instant::now();
        mark_ui_stage(3);
        self.render_anydesk_chrome(ctx);
        warn_slow("render_anydesk_chrome", t);

        let body_bg = if self.storage.dark_mode {
            egui::Color32::from_rgb(24, 26, 31)
        } else {
            egui::Color32::from_rgb(252, 252, 253)
        };

        let t = Instant::now();
        mark_ui_stage(4);
        let tab_name = match &self.active_tab {
            ActiveTab::Home => "central_home",
            ActiveTab::Settings => "central_settings",
            ActiveTab::Session(_) => "central_session",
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
        warn_slow(tab_name, t);

        let t = Instant::now();
        mark_ui_stage(5);
        self.render_modals(ctx);
        warn_slow("render_modals", t);

        let t = Instant::now();
        mark_ui_stage(6);
        self.render_toolbar_menu_overlay(ctx);
        warn_slow("render_toolbar_menu", t);

        let t = Instant::now();
        mark_ui_stage(7);
        self.render_toast(ctx);
        warn_slow("render_toast", t);

        mark_ui_stage(8);

        let elapsed = frame_start.elapsed();
        if elapsed > Duration::from_millis(100) {
            tracing::warn!(ms = elapsed.as_millis(), "UI frame took >100ms");
        }
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        let _ = self.cmd_tx.send(UiCommand::DisconnectAll);
    }
}

pub(crate) fn is_installed_in_local_appdata() -> bool {
    let Some(local) = std::env::var_os("LOCALAPPDATA") else {
        return true;
    };
    PathBuf::from(local)
        .join("DeskLink")
        .join("DeskLink.exe")
        .is_file()
}

pub(crate) fn install_with_options(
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
                ("DeskLink LAN Discovery UDP", "UDP", "9001"),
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

        // Register in Windows Settings -> Apps & Features (Add/Remove Programs)
        let uninst_cmd = format!("\"{dest_s}\" --uninstall");
        let reg_ps = format!(
            "$k = 'HKCU:\\Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\DeskLink'; \
             New-Item -Path $k -Force | Out-Null; \
             Set-ItemProperty -Path $k -Name 'DisplayName' -Value 'DeskLink'; \
             Set-ItemProperty -Path $k -Name 'DisplayVersion' -Value '{}'; \
             Set-ItemProperty -Path $k -Name 'Publisher' -Value 'DeskLink'; \
             Set-ItemProperty -Path $k -Name 'DisplayIcon' -Value '{dest_s},0'; \
             Set-ItemProperty -Path $k -Name 'UninstallString' -Value '{uninst_cmd}'; \
             Set-ItemProperty -Path $k -Name 'NoModify' -Type DWord -Value 1; \
             Set-ItemProperty -Path $k -Name 'NoRepair' -Type DWord -Value 1",
            env!("CARGO_PKG_VERSION")
        );
        let _ = std::process::Command::new("powershell")
            .args(["-NoProfile", "-Command", &reg_ps])
            .creation_flags(CREATE_NO_WINDOW)
            .status();
    }
    Ok(dest)
}

pub fn uninstall_from_local_appdata() -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let ps = "$d = [Environment]::GetFolderPath('Desktop') + '\\DeskLink.lnk'; \
                  $p = [Environment]::GetFolderPath('Programs') + '\\DeskLink.lnk'; \
                  if (Test-Path $d) { Remove-Item -Force $d }; \
                  if (Test-Path $p) { Remove-Item -Force $p }; \
                  Remove-Item -Path 'HKCU:\\Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\DeskLink' -Force -ErrorAction SilentlyContinue; \
                  Remove-ItemProperty -Path 'HKCU:\\Software\\Microsoft\\Windows\\CurrentVersion\\Run' -Name 'DeskLink' -ErrorAction SilentlyContinue";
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

fn can_open_new_session(
    active_count: usize,
    already_open: bool,
    license_key: &str,
    today_yyyymmdd: u32,
) -> Result<(), usize> {
    if already_open {
        return Ok(());
    }
    let max_s = active_max_sessions(license_key, today_yyyymmdd);
    if active_count >= max_s {
        Err(max_s)
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn multi_session_respects_license_max_sessions_and_isolates_state() {
        // Free license allows 1 concurrent session
        assert!(can_open_new_session(0, false, "", 20261220).is_ok());
        assert_eq!(can_open_new_session(1, false, "", 20261220), Err(1));
        // Re-focusing an already open peer is allowed
        assert!(can_open_new_session(1, true, "", 20261220).is_ok());

        // Independent SessionTabState per session
        let mut s1 = SessionTabState::new(
            "sess-1".into(),
            SessionRole::Viewer,
            SessionPermissions::default(),
        );
        let s2 = SessionTabState::new(
            "sess-2".into(),
            SessionRole::Viewer,
            SessionPermissions::default(),
        );
        s1.unread_chat_count = 3;
        s1.tx_input_count = 42;
        assert_eq!(s2.unread_chat_count, 0);
        assert_eq!(s2.tx_input_count, 0);
        assert_ne!(s1.session_id, s2.session_id);
    }
}
