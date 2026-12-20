use crate::InputEvent;
use serde::{Deserialize, Serialize};

/// Chunk size for P2P file transfers (16 KiB, fits safely within WebRTC SCTP DataChannel limits).
pub const FILE_CHUNK_SIZE: usize = 16 * 1024;

/// A single directory entry returned by `ListDirResponse`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileEntry {
    pub name: String,
    pub is_dir: bool,
    pub size: u64,
}

/// Video stream quality presets for adaptive bandwidth/latency control.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StreamQuality {
    Fast,
    Balanced,
    HighQuality,
}

impl StreamQuality {
    /// Returns `(target_fps, jpeg_quality)`.
    pub fn params(self) -> (u32, u8) {
        match self {
            StreamQuality::Fast => (24, 42),
            StreamQuality::Balanced => (20, 58),
            StreamQuality::HighQuality => (20, 88),
        }
    }
}

/// Summary of a running process on the remote machine.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SystemProcessInfo {
    pub pid: u32,
    pub name: String,
    pub memory_mb: u64,
}

/// Snapshot of remote machine hardware, resource usage, and running processes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SystemStats {
    pub hostname: String,
    pub os_name: String,
    pub cpu_name: String,
    pub cpu_cores: usize,
    pub cpu_usage_percent: f32,
    pub ram_used_mb: u64,
    pub ram_total_mb: u64,
    #[serde(default)]
    pub disk_c_free_gb: Option<f32>,
    pub processes: Vec<SystemProcessInfo>,
}

/// Control-plane messages exchanged directly peer-to-peer (never through the signaling server).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum P2pControlMessage {
    Input(InputEvent),
    CtrlAltDel,
    SwitchMonitor,
    LockSession,
    SetQuality {
        quality: StreamQuality,
    },
    SetPrivacyMode {
        enabled: bool,
    },
    SetAudioMuted {
        muted: bool,
    },
    WhiteboardStroke {
        points: Vec<(f32, f32)>,
        color: [u8; 3],
    },
    WhiteboardClear,

    ListDirRequest {
        path: String,
    },
    ListDirResponse {
        path: String,
        entries: Vec<FileEntry>,
        error: Option<String>,
    },

    DownloadFileRequest {
        path: String,
    },
    FileChunk {
        transfer_id: u64,
        file_name: String,
        offset: u64,
        total_size: u64,
        data: Vec<u8>,
    },
    FileTransferComplete {
        transfer_id: u64,
        file_name: String,
    },
    FileTransferError {
        transfer_id: u64,
        message: String,
    },

    PrintFileRequest {
        file_name: String,
        data: Vec<u8>,
    },

    GetSystemStatsRequest,
    SystemStatsResponse {
        stats: SystemStats,
    },
    KillProcessRequest {
        pid: u32,
    },
    KillProcessResponse {
        pid: u32,
        ok: bool,
        message: String,
    },
    Ping {
        ts_ms: u64,
    },
    Pong {
        ts_ms: u64,
    },
    SetVideoPaused {
        paused: bool,
    },
    TerminalExecRequest {
        command: String,
    },
    TerminalOutput {
        stdout: String,
        stderr: String,
        exit_code: Option<i32>,
    },
    ClipboardImage {
        width: u32,
        height: u32,
        png_bytes: Vec<u8>,
    },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn p2p_file_chunk_roundtrip() {
        let msg = P2pControlMessage::FileChunk {
            transfer_id: 42,
            file_name: "notes.txt".into(),
            offset: 0,
            total_size: 5,
            data: b"hello".to_vec(),
        };
        let json = serde_json::to_vec(&msg).unwrap();
        let decoded: P2pControlMessage = serde_json::from_slice(&json).unwrap();
        assert_eq!(msg, decoded);

        let ping = P2pControlMessage::Ping { ts_ms: 123456789 };
        let p_json = serde_json::to_vec(&ping).unwrap();
        assert_eq!(serde_json::from_slice::<P2pControlMessage>(&p_json).unwrap(), ping);

        let term = P2pControlMessage::TerminalExecRequest {
            command: "whoami".into(),
        };
        let t_json = serde_json::to_vec(&term).unwrap();
        assert_eq!(serde_json::from_slice::<P2pControlMessage>(&t_json).unwrap(), term);

        let paused = P2pControlMessage::SetVideoPaused { paused: true };
        let v_json = serde_json::to_vec(&paused).unwrap();
        assert_eq!(serde_json::from_slice::<P2pControlMessage>(&v_json).unwrap(), paused);

        let qual = P2pControlMessage::SetQuality {
            quality: StreamQuality::HighQuality,
        };
        let q_json = serde_json::to_vec(&qual).unwrap();
        assert_eq!(serde_json::from_slice::<P2pControlMessage>(&q_json).unwrap(), qual);

        let priv_m = P2pControlMessage::SetPrivacyMode { enabled: true };
        let pm_json = serde_json::to_vec(&priv_m).unwrap();
        assert_eq!(serde_json::from_slice::<P2pControlMessage>(&pm_json).unwrap(), priv_m);

        let mute_m = P2pControlMessage::SetAudioMuted { muted: true };
        let mm_json = serde_json::to_vec(&mute_m).unwrap();
        assert_eq!(serde_json::from_slice::<P2pControlMessage>(&mm_json).unwrap(), mute_m);

        let img = P2pControlMessage::ClipboardImage {
            width: 2,
            height: 2,
            png_bytes: vec![137, 80, 78, 71],
        };
        let i_json = serde_json::to_vec(&img).unwrap();
        assert_eq!(serde_json::from_slice::<P2pControlMessage>(&i_json).unwrap(), img);
    }

    #[test]
    fn p2p_list_dir_roundtrip() {
        let msg = P2pControlMessage::ListDirResponse {
            path: "C:\\Users\\demo".into(),
            entries: vec![FileEntry {
                name: "docs".into(),
                is_dir: true,
                size: 0,
            }],
            error: None,
        };
        let json = serde_json::to_vec(&msg).unwrap();
        let decoded: P2pControlMessage = serde_json::from_slice(&json).unwrap();
        assert_eq!(msg, decoded);

        let ping = P2pControlMessage::Ping { ts_ms: 123456789 };
        let p_json = serde_json::to_vec(&ping).unwrap();
        assert_eq!(serde_json::from_slice::<P2pControlMessage>(&p_json).unwrap(), ping);

        let term = P2pControlMessage::TerminalExecRequest {
            command: "whoami".into(),
        };
        let t_json = serde_json::to_vec(&term).unwrap();
        assert_eq!(serde_json::from_slice::<P2pControlMessage>(&t_json).unwrap(), term);

        let paused = P2pControlMessage::SetVideoPaused { paused: true };
        let v_json = serde_json::to_vec(&paused).unwrap();
        assert_eq!(serde_json::from_slice::<P2pControlMessage>(&v_json).unwrap(), paused);

        let qual = P2pControlMessage::SetQuality {
            quality: StreamQuality::HighQuality,
        };
        let q_json = serde_json::to_vec(&qual).unwrap();
        assert_eq!(serde_json::from_slice::<P2pControlMessage>(&q_json).unwrap(), qual);

        let priv_m = P2pControlMessage::SetPrivacyMode { enabled: true };
        let pm_json = serde_json::to_vec(&priv_m).unwrap();
        assert_eq!(serde_json::from_slice::<P2pControlMessage>(&pm_json).unwrap(), priv_m);

        let mute_m = P2pControlMessage::SetAudioMuted { muted: true };
        let mm_json = serde_json::to_vec(&mute_m).unwrap();
        assert_eq!(serde_json::from_slice::<P2pControlMessage>(&mm_json).unwrap(), mute_m);

        let img = P2pControlMessage::ClipboardImage {
            width: 2,
            height: 2,
            png_bytes: vec![137, 80, 78, 71],
        };
        let i_json = serde_json::to_vec(&img).unwrap();
        assert_eq!(serde_json::from_slice::<P2pControlMessage>(&i_json).unwrap(), img);
    }

    #[test]
    fn p2p_system_stats_roundtrip() {
        let msg = P2pControlMessage::SystemStatsResponse {
            stats: SystemStats {
                hostname: "HOST-PC".into(),
                os_name: "Windows".into(),
                cpu_name: "Intel Core".into(),
                cpu_cores: 8,
                cpu_usage_percent: 34.5,
                ram_used_mb: 8192,
                ram_total_mb: 16384,
                disk_c_free_gb: Some(120.5),
                processes: vec![SystemProcessInfo {
                    pid: 1234,
                    name: "notepad.exe".into(),
                    memory_mb: 24,
                }],
            },
        };
        let json = serde_json::to_vec(&msg).unwrap();
        let decoded: P2pControlMessage = serde_json::from_slice(&json).unwrap();
        assert_eq!(msg, decoded);

        let ping = P2pControlMessage::Ping { ts_ms: 123456789 };
        let p_json = serde_json::to_vec(&ping).unwrap();
        assert_eq!(serde_json::from_slice::<P2pControlMessage>(&p_json).unwrap(), ping);

        let term = P2pControlMessage::TerminalExecRequest {
            command: "whoami".into(),
        };
        let t_json = serde_json::to_vec(&term).unwrap();
        assert_eq!(serde_json::from_slice::<P2pControlMessage>(&t_json).unwrap(), term);

        let paused = P2pControlMessage::SetVideoPaused { paused: true };
        let v_json = serde_json::to_vec(&paused).unwrap();
        assert_eq!(serde_json::from_slice::<P2pControlMessage>(&v_json).unwrap(), paused);

        let qual = P2pControlMessage::SetQuality {
            quality: StreamQuality::HighQuality,
        };
        let q_json = serde_json::to_vec(&qual).unwrap();
        assert_eq!(serde_json::from_slice::<P2pControlMessage>(&q_json).unwrap(), qual);

        let priv_m = P2pControlMessage::SetPrivacyMode { enabled: true };
        let pm_json = serde_json::to_vec(&priv_m).unwrap();
        assert_eq!(serde_json::from_slice::<P2pControlMessage>(&pm_json).unwrap(), priv_m);

        let mute_m = P2pControlMessage::SetAudioMuted { muted: true };
        let mm_json = serde_json::to_vec(&mute_m).unwrap();
        assert_eq!(serde_json::from_slice::<P2pControlMessage>(&mm_json).unwrap(), mute_m);

        let img = P2pControlMessage::ClipboardImage {
            width: 2,
            height: 2,
            png_bytes: vec![137, 80, 78, 71],
        };
        let i_json = serde_json::to_vec(&img).unwrap();
        assert_eq!(serde_json::from_slice::<P2pControlMessage>(&i_json).unwrap(), img);
    }
}
