use std::fs::{self, File};
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// Lightweight Motion-JPEG (`.mjpeg`) session recorder playable directly in VLC / FFmpeg.
pub struct SessionRecorder {
    path: PathBuf,
    writer: BufWriter<File>,
    frame_count: u64,
}

impl SessionRecorder {
    pub fn start(peer_id_str: &str, dir: &Path) -> std::io::Result<Self> {
        fs::create_dir_all(dir)?;
        let ts = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let path = dir.join(format!("session_{peer_id_str}_{ts}.mjpeg"));
        let file = File::create(&path)?;
        Ok(Self {
            path,
            writer: BufWriter::new(file),
            frame_count: 0,
        })
    }

    pub fn write_jpeg_frame(&mut self, jpeg_bytes: &[u8]) {
        if self.writer.write_all(jpeg_bytes).is_ok() {
            self.frame_count += 1;
        }
    }

    pub fn finish(mut self) -> PathBuf {
        let _ = self.writer.flush();
        self.path
    }
}
