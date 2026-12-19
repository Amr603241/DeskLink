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
            StreamQuality::Fast => (18, 35),
            StreamQuality::Balanced => (12, 55),
            StreamQuality::HighQuality => (15, 80),
        }
    }
}

/// Control-plane messages exchanged directly peer-to-peer (never through the signaling server).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum P2pControlMessage {
    Input(InputEvent),
    CtrlAltDel,
    SwitchMonitor,
    LockSession,
    SetQuality(StreamQuality),
    SetPrivacyMode(bool),
    SetAudioMuted(bool),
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
    }
}
