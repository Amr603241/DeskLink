use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionAuditEntry {
    pub peer_id: String,
    pub role: String,
    pub route: String,
    pub started_at_unix: u64,
    pub ended_at_unix: u64,
    pub duration_secs: u64,
    pub bytes_transferred: u64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SessionAuditLog {
    pub entries: Vec<SessionAuditEntry>,
}

impl SessionAuditLog {
    pub fn default_path() -> PathBuf {
        let base = std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share")))
            .unwrap_or_else(|| PathBuf::from("."));
        base.join("DeskLink").join("session_audit.json")
    }

    pub fn default_csv_export_path() -> PathBuf {
        let base = std::env::var_os("USERPROFILE")
            .or_else(|| std::env::var_os("HOME"))
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("."));
        base.join("Desktop").join("desklink_session_audit.csv")
    }

    pub fn load() -> Self {
        Self::load_from(&Self::default_path())
    }

    pub fn load_from(path: &Path) -> Self {
        let Ok(raw) = fs::read_to_string(path) else {
            return Self::default();
        };
        serde_json::from_str(&raw).unwrap_or_default()
    }

    pub fn save(&self) {
        self.save_to(&Self::default_path());
    }

    pub fn save_to(&self, path: &Path) {
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        if let Ok(json) = serde_json::to_string_pretty(self) {
            let _ = fs::write(path, json);
        }
    }

    pub fn record(&mut self, entry: SessionAuditEntry) {
        self.entries.insert(0, entry);
        if self.entries.len() > 500 {
            self.entries.truncate(500);
        }
    }

    pub fn to_csv_string(&self) -> String {
        let mut out = String::from(
            "peer_id,role,route,started_at_unix,ended_at_unix,duration_secs,bytes_transferred\n",
        );
        for e in &self.entries {
            out.push_str(&format!(
                "{},{},{},{},{},{},{}\n",
                csv_escape(&e.peer_id),
                csv_escape(&e.role),
                csv_escape(&e.route),
                e.started_at_unix,
                e.ended_at_unix,
                e.duration_secs,
                e.bytes_transferred
            ));
        }
        out
    }

    pub fn export_csv(&self, path: &Path) -> Result<(), String> {
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        fs::write(path, self.to_csv_string()).map_err(|e| format!("تعذر تصدير CSV: {e}"))
    }
}

fn csv_escape(s: &str) -> String {
    if s.contains(',') || s.contains('"') || s.contains('\n') {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn audit_log_save_load_and_csv_export() {
        let dir = std::env::temp_dir().join("desklink_audit_test");
        let _ = fs::create_dir_all(&dir);
        let json_path = dir.join("session_audit.json");
        let csv_path = dir.join("session_audit.csv");
        let _ = fs::remove_file(&json_path);
        let _ = fs::remove_file(&csv_path);

        let mut log = SessionAuditLog::default();
        log.record(SessionAuditEntry {
            peer_id: "123456789".into(),
            role: "Viewer".into(),
            route: "Tailscale".into(),
            started_at_unix: 1700000000,
            ended_at_unix: 1700000120,
            duration_secs: 120,
            bytes_transferred: 65536,
        });
        log.save_to(&json_path);

        let loaded = SessionAuditLog::load_from(&json_path);
        assert_eq!(loaded.entries.len(), 1);
        assert_eq!(loaded.entries[0].duration_secs, 120);

        loaded.export_csv(&csv_path).unwrap();
        let csv = fs::read_to_string(&csv_path).unwrap();
        assert!(csv.contains("123456789,Viewer,Tailscale,1700000000,1700000120,120,65536"));

        let _ = fs::remove_file(&json_path);
        let _ = fs::remove_file(&csv_path);
    }
}
