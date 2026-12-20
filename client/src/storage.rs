use common::{DeviceId, PermissionProfile, SessionPermissions, StreamQuality};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs;
use std::net::UdpSocket;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};
use tracing::warn;

const MAX_RECENT_SESSIONS: usize = 16;

/// A previously connected remote device saved locally for quick reconnect.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SavedSession {
    pub id: DeviceId,
    pub name: String,
    #[serde(default)]
    pub notes: String,
    pub favorite: bool,
    pub last_connected_unix: u64,
}

/// Policy controlling when incoming interactive session dialogs are shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InteractiveAccessPolicy {
    AlwaysShow,
    OnlyWhenWindowOpen,
    NeverShow,
}

impl Default for InteractiveAccessPolicy {
    fn default() -> Self {
        Self::AlwaysShow
    }
}

/// A saved Wake-On-LAN target device.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WolDevice {
    pub name: String,
    pub mac: String,
}

/// Persistent client configuration and recent/favorite sessions stored in `sessions.json`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ClientStorage {
    pub server_url: String,
    pub dark_mode: bool,
    #[serde(default)]
    pub permanent_id: Option<DeviceId>,
    #[serde(default = "default_lang")]
    pub language: String,
    #[serde(default = "default_true")]
    pub show_thumbnails: bool,
    #[serde(default)]
    pub device_alias: Option<String>,
    pub unattended_password_hash: Option<String>,
    #[serde(default)]
    pub interactive_access: InteractiveAccessPolicy,
    #[serde(default = "default_true")]
    pub unattended_enabled: bool,
    #[serde(default = "default_true")]
    pub allow_save_login_tokens: bool,
    #[serde(default = "default_true")]
    pub override_standard_permissions: bool,
    #[serde(default = "default_profile")]
    pub default_profile: PermissionProfile,
    #[serde(default = "default_full_permissions")]
    pub default_permissions: SessionPermissions,
    #[serde(default)]
    pub whitelist_enabled: bool,
    #[serde(default)]
    pub access_whitelist: Vec<DeviceId>,
    #[serde(default)]
    pub hide_wallpaper: bool,
    #[serde(default)]
    pub default_privacy_mode: bool,
    #[serde(default = "default_quality")]
    pub default_quality: StreamQuality,
    #[serde(default = "default_true")]
    pub default_fit_mode: bool,
    #[serde(default = "default_true")]
    pub show_remote_cursor: bool,
    #[serde(default)]
    pub audio_muted_by_default: bool,
    #[serde(default = "default_audio_out")]
    pub audio_output_device: String,
    #[serde(default = "default_stun_server")]
    pub stun_server: String,
    #[serde(default)]
    pub turn_server: String,
    #[serde(default)]
    pub turn_username: String,
    #[serde(default)]
    pub turn_password: String,
    #[serde(default = "default_true")]
    pub direct_p2p_enabled: bool,
    #[serde(default = "default_true")]
    pub lan_discovery_enabled: bool,
    #[serde(default = "default_true")]
    pub prefer_tailscale: bool,
    #[serde(default = "default_true")]
    pub auto_refresh_endpoints: bool,
    #[serde(default)]
    pub auto_lock_on_disconnect: bool,
    #[serde(default = "default_file_save_dir")]
    pub file_save_dir: String,
    #[serde(default)]
    pub confirm_file_receive: bool,
    #[serde(default = "default_recording_dir")]
    pub recording_dir: String,
    #[serde(default)]
    pub auto_record_sessions: bool,
    #[serde(default = "default_true")]
    pub remote_printer_enabled: bool,
    #[serde(default)]
    pub selected_printer: String,
    #[serde(default = "default_true")]
    pub wol_enabled: bool,
    #[serde(default)]
    pub wol_mac: String,
    #[serde(default)]
    pub wol_devices: Vec<WolDevice>,
    #[serde(default)]
    pub license_key: String,
    #[serde(default = "default_true")]
    pub auto_clipboard_sync: bool,
    #[serde(default)]
    pub auto_start: bool,
    #[serde(default)]
    pub local_api_enabled: bool,
    #[serde(default = "default_api_port")]
    pub local_api_port: u16,
    #[serde(default)]
    pub local_api_token: String,
    pub sessions: Vec<SavedSession>,
}

fn default_api_port() -> u16 {
    9099
}

fn default_true() -> bool {
    true
}

fn default_lang() -> String {
    "ar".to_string()
}

fn default_profile() -> PermissionProfile {
    PermissionProfile::FullAccess
}

fn default_full_permissions() -> SessionPermissions {
    SessionPermissions::from_profile(PermissionProfile::FullAccess)
}

fn default_quality() -> StreamQuality {
    StreamQuality::Balanced
}

fn default_audio_out() -> String {
    "الافتراضي للنظام".to_string()
}

fn default_file_save_dir() -> String {
    std::env::var_os("USERPROFILE")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
        .join("DeskLink_Received")
        .to_string_lossy()
        .to_string()
}

fn default_recording_dir() -> String {
    std::env::var_os("USERPROFILE")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
        .join("DeskLink_Recordings")
        .to_string_lossy()
        .to_string()
}

fn default_stun_server() -> String {
    "stun:stun.l.google.com:19302".to_string()
}

fn default_server_url() -> String {
    option_env!("DESKLINK_DEFAULT_SERVER")
        .unwrap_or("ws://127.0.0.1:9000")
        .to_string()
}

impl Default for ClientStorage {
    fn default() -> Self {
        Self {
            server_url: default_server_url(),
            dark_mode: false,
            permanent_id: None,
            language: default_lang(),
            show_thumbnails: true,
            device_alias: None,
            unattended_password_hash: None,
            interactive_access: InteractiveAccessPolicy::AlwaysShow,
            unattended_enabled: true,
            allow_save_login_tokens: true,
            override_standard_permissions: true,
            default_profile: PermissionProfile::FullAccess,
            default_permissions: SessionPermissions::from_profile(PermissionProfile::FullAccess),
            whitelist_enabled: false,
            access_whitelist: Vec::new(),
            hide_wallpaper: false,
            default_privacy_mode: false,
            default_quality: StreamQuality::Balanced,
            default_fit_mode: true,
            show_remote_cursor: true,
            audio_muted_by_default: false,
            audio_output_device: default_audio_out(),
            stun_server: default_stun_server(),
            turn_server: String::new(),
            turn_username: String::new(),
            turn_password: String::new(),
            direct_p2p_enabled: true,
            lan_discovery_enabled: true,
            prefer_tailscale: true,
            auto_refresh_endpoints: true,
            auto_lock_on_disconnect: false,
            file_save_dir: default_file_save_dir(),
            confirm_file_receive: false,
            recording_dir: default_recording_dir(),
            auto_record_sessions: false,
            remote_printer_enabled: true,
            selected_printer: String::new(),
            wol_enabled: true,
            wol_mac: String::new(),
            wol_devices: Vec::new(),
            license_key: String::new(),
            auto_clipboard_sync: true,
            auto_start: false,
            local_api_enabled: false,
            local_api_port: 9099,
            local_api_token: String::new(),
            sessions: Vec::new(),
        }
    }
}

impl ClientStorage {
    /// Returns the path to `sessions.json` in the application's directory.
    pub fn file_path() -> PathBuf {
        std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(|dir| dir.join("sessions.json")))
            .unwrap_or_else(|| PathBuf::from("sessions.json"))
    }

    /// Loads `sessions.json` or returns defaults if missing/corrupt.
    pub fn load() -> Self {
        let path = Self::file_path();
        let Ok(raw) = fs::read_to_string(&path) else {
            return Self::default();
        };
        serde_json::from_str(&raw).unwrap_or_else(|err| {
            warn!(%err, ?path, "Failed to parse sessions.json, using defaults");
            Self::default()
        })
    }

    /// Persists the current configuration and session history to `sessions.json`.
    pub fn save(&self) {
        let path = Self::file_path();
        match serde_json::to_string_pretty(self) {
            Ok(json) => {
                if let Err(err) = fs::write(&path, json) {
                    warn!(%err, ?path, "Failed to write sessions.json");
                }
            }
            Err(err) => warn!(%err, "Failed to serialize ClientStorage"),
        }
    }

    /// Returns the user-configured alias or falls back to the OS hostname.
    pub fn effective_device_name(&self) -> String {
        self.device_alias
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToOwned::to_owned)
            .unwrap_or_else(|| {
                std::env::var("COMPUTERNAME").unwrap_or_else(|_| "DeskLink-Win".to_string())
            })
    }

    /// Derives the deterministic wire digest for unattended-access authentication.
    pub fn hash_password(plain: &str) -> String {
        let mut hasher = Sha256::new();
        hasher.update(b"desklink-unattended-v1:");
        hasher.update(plain.as_bytes());
        hex::encode(hasher.finalize())
    }

    /// Derives a salted PBKDF2-HMAC-SHA256 (100,000 iterations) storage hash
    /// from a plaintext unattended-access password for persisting in `sessions.json`.
    pub fn hash_password_salted(plain: &str) -> String {
        use ring::pbkdf2;
        use ring::rand::{SecureRandom, SystemRandom};
        let wire = Self::hash_password(plain);
        let mut salt = [0u8; 16];
        let rng = SystemRandom::new();
        let _ = rng.fill(&mut salt);
        let mut dk = [0u8; 32];
        let iters = std::num::NonZeroU32::new(100_000).expect("non-zero");
        pbkdf2::derive(pbkdf2::PBKDF2_HMAC_SHA256, iters, &salt, wire.as_bytes(), &mut dk);
        format!("$pbkdf2$100000${}${}", hex::encode(salt), hex::encode(dk))
    }

    /// Verifies an incoming wire digest against a stored salted PBKDF2 hash
    /// (or legacy 64-char SHA-256 hex) in constant time.
    pub fn verify_password_hash(incoming_wire: &str, stored: &str) -> bool {
        use ring::pbkdf2;
        if let Some(rest) = stored.strip_prefix("$pbkdf2$") {
            let mut parts = rest.split('$');
            let Some(iters_s) = parts.next() else { return false; };
            let Some(salt_hex) = parts.next() else { return false; };
            let Some(dk_hex) = parts.next() else { return false; };
            let Ok(iters_n) = iters_s.parse::<u32>() else { return false; };
            let Some(iters) = std::num::NonZeroU32::new(iters_n) else { return false; };
            let Ok(salt) = hex::decode(salt_hex) else { return false; };
            let Ok(dk) = hex::decode(dk_hex) else { return false; };
            return pbkdf2::verify(
                pbkdf2::PBKDF2_HMAC_SHA256,
                iters,
                &salt,
                incoming_wire.as_bytes(),
                &dk,
            )
            .is_ok();
        }
        let a = incoming_wire.as_bytes();
        let b = stored.as_bytes();
        if a.len() != b.len() {
            return false;
        }
        let mut diff = 0u8;
        for (&x, &y) in a.iter().zip(b.iter()) {
            diff |= x ^ y;
        }
        diff == 0
    }

    /// Inserts or updates a session in the recent list and persists to disk.
    pub fn record_session(&mut self, id: DeviceId, name: String) {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);

        if let Some(existing) = self.sessions.iter_mut().find(|s| s.id == id) {
            if !name.is_empty() {
                existing.name = name;
            }
            existing.last_connected_unix = now;
        } else {
            self.sessions.push(SavedSession {
                id,
                name: if name.is_empty() {
                    "جهاز بعيد".to_string()
                } else {
                    name
                },
                notes: String::new(),
                favorite: false,
                last_connected_unix: now,
            });
        }

        self.sort_and_trim();
        self.save();
    }

    /// Toggles the favorite star for a saved device ID and persists to disk.
    pub fn toggle_favorite(&mut self, id: &DeviceId) {
        if let Some(s) = self.sessions.iter_mut().find(|s| &s.id == id) {
            s.favorite = !s.favorite;
        }
        self.sort_and_trim();
        self.save();
    }

    /// Removes a session from history and persists to disk.
    pub fn remove_session(&mut self, id: &DeviceId) {
        self.sessions.retain(|s| &s.id != id);
        self.save();
    }

    /// Updates a saved session's name and notes and persists to disk.
    pub fn update_session_details(&mut self, id: &DeviceId, new_name: String, notes: String) {
        let trimmed = new_name.trim();
        if let Some(s) = self.sessions.iter_mut().find(|s| &s.id == id) {
            if !trimmed.is_empty() {
                s.name = trimmed.to_string();
            }
            s.notes = notes;
        }
        self.save();
    }

    /// Enables or disables automatic launch at Windows startup via HKCU Run key.
    pub fn apply_windows_autostart(&self) -> Result<(), String> {
        #[cfg(target_os = "windows")]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            let run_key = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";

            if self.auto_start {
                let exe = std::env::current_exe()
                    .map_err(|e| e.to_string())?
                    .to_string_lossy()
                    .to_string();
                let quoted = format!("\"{exe}\"");
                let status = std::process::Command::new("reg")
                    .args(["add", run_key, "/v", "DeskLink", "/t", "REG_SZ", "/d", &quoted, "/f"])
                    .creation_flags(CREATE_NO_WINDOW)
                    .status()
                    .map_err(|e| e.to_string())?;
                if !status.success() {
                    return Err("فشل إضافة DeskLink إلى بدء التشغيل التلقائي".into());
                }
            } else {
                let _ = std::process::Command::new("reg")
                    .args(["delete", run_key, "/v", "DeskLink", "/f"])
                    .creation_flags(CREATE_NO_WINDOW)
                    .status();
            }
        }
        Ok(())
    }

    fn sort_and_trim(&mut self) {
        self.sessions.sort_by(|a, b| {
            b.favorite
                .cmp(&a.favorite)
                .then_with(|| b.last_connected_unix.cmp(&a.last_connected_unix))
        });
        if self.sessions.len() > MAX_RECENT_SESSIONS {
            self.sessions.truncate(MAX_RECENT_SESSIONS);
        }
    }
}

/// Builds a 102-byte Wake-On-LAN magic packet (`6x 0xFF` + `16x MAC`) from `AA:BB:CC:DD:EE:FF`.
pub fn build_wol_magic_packet(mac_str: &str) -> Result<[u8; 102], String> {
    let hex_only: String = mac_str.chars().filter(|c| c.is_ascii_hexdigit()).collect();
    if hex_only.len() != 12 {
        return Err("عنوان MAC يجب أن يحتوي على 12 خانة سداسية عشرية".into());
    }
    let mut mac = [0u8; 6];
    for i in 0..6 {
        mac[i] = u8::from_str_radix(&hex_only[i * 2..i * 2 + 2], 16)
            .map_err(|_| "صيغة عنوان MAC غير صالحة".to_string())?;
    }
    let mut packet = [0xFFu8; 102];
    for i in 0..16 {
        let start = 6 + i * 6;
        packet[start..start + 6].copy_from_slice(&mac);
    }
    Ok(packet)
}

/// Sends a Wake-On-LAN UDP magic packet to `255.255.255.255:9` and `:7`.
pub fn send_wol_magic_packet(mac_str: &str) -> Result<(), String> {
    let packet = build_wol_magic_packet(mac_str)?;
    let sock = UdpSocket::bind("0.0.0.0:0").map_err(|e| e.to_string())?;
    sock.set_broadcast(true).map_err(|e| e.to_string())?;
    sock.send_to(&packet, "255.255.255.255:9")
        .map_err(|e| e.to_string())?;
    let _ = sock.send_to(&packet, "255.255.255.255:7");
    Ok(())
}

/// Queries installed local Windows printers using PowerShell `Get-Printer`.
pub fn list_windows_printers() -> Vec<String> {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        if let Ok(out) = std::process::Command::new("powershell")
            .args(["-NoProfile", "-Command", "(Get-Printer).Name"])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
        {
            if out.status.success() {
                let text = String::from_utf8_lossy(&out.stdout);
                return text
                    .lines()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(ToOwned::to_owned)
                    .collect();
            }
        }
    }
    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wol_magic_packet_valid() {
        let pkt = build_wol_magic_packet("AA:BB:CC:DD:EE:FF").unwrap();
        assert_eq!(&pkt[0..6], &[0xFF; 6]);
        assert_eq!(&pkt[6..12], &[0xAA, 0xBB, 0xCC, 0xDD, 0xEE, 0xFF]);
        assert_eq!(&pkt[96..102], &[0xAA, 0xBB, 0xCC, 0xDD, 0xEE, 0xFF]);
        assert!(build_wol_magic_packet("invalid").is_err());
    }

    #[test]
    fn salted_pbkdf2_password_verifies_and_rejects_wrong() {
        let stored = ClientStorage::hash_password_salted("S3cr3t!");
        assert!(stored.starts_with("$pbkdf2$100000$"));
        let wire_ok = ClientStorage::hash_password("S3cr3t!");
        let wire_bad = ClientStorage::hash_password("wrong");
        assert!(ClientStorage::verify_password_hash(&wire_ok, &stored));
        assert!(!ClientStorage::verify_password_hash(&wire_bad, &stored));
    }
}
