use std::fs::{self, File};
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

/// Lightweight Motion-JPEG (`.mjpeg`) session recorder with per-frame timestamps
/// and optional automatic MP4 remuxing when `ffmpeg` is available on `PATH`.
pub struct SessionRecorder {
    path: PathBuf,
    #[allow(dead_code)]
    ts_path: PathBuf,
    writer: BufWriter<File>,
    ts_writer: BufWriter<File>,
    started_at: Instant,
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
        let ts_path = dir.join(format!("session_{peer_id_str}_{ts}.timestamps.txt"));
        let file = File::create(&path)?;
        let ts_file = File::create(&ts_path)?;
        let mut ts_writer = BufWriter::new(ts_file);
        let _ = writeln!(ts_writer, "# frame_index,elapsed_ms");
        Ok(Self {
            path,
            ts_path,
            writer: BufWriter::new(file),
            ts_writer,
            started_at: Instant::now(),
            frame_count: 0,
        })
    }

    pub fn write_jpeg_frame(&mut self, jpeg_bytes: &[u8]) {
        if self.writer.write_all(jpeg_bytes).is_ok() {
            let elapsed_ms = self.started_at.elapsed().as_millis();
            let _ = writeln!(self.ts_writer, "{},{}", self.frame_count, elapsed_ms);
            self.frame_count += 1;
        }
    }

    pub fn finish(mut self) -> PathBuf {
        let _ = self.writer.flush();
        let _ = self.ts_writer.flush();
        if self.frame_count > 0 {
            if let Some(mp4_path) = try_remux_to_mp4(&self.path) {
                return mp4_path;
            }
        }
        self.path
    }
}

fn try_remux_to_mp4(mjpeg_path: &Path) -> Option<PathBuf> {
    let mp4_path = mjpeg_path.with_extension("mp4");
    let mut cmd = std::process::Command::new("ffmpeg");
    cmd.args(["-y", "-i"])
        .arg(mjpeg_path)
        .args(["-c:v", "libx264", "-pix_fmt", "yuv420p"])
        .arg(&mp4_path);
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    if cmd.output().is_ok_and(|o| o.status.success() && mp4_path.is_file()) {
        Some(mp4_path)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recorder_writes_frames_and_timestamps_with_clean_fallback() {
        let tmp = std::env::temp_dir().join(format!(
            "desklink_rec_test_{}",
            std::process::id()
        ));
        let mut rec = SessionRecorder::start("401523314", &tmp).unwrap();
        let ts_file = rec.ts_path.clone();
        rec.write_jpeg_frame(&[0xFF, 0xD8, 0xFF, 0xD9]);
        rec.write_jpeg_frame(&[0xFF, 0xD8, 0xFF, 0xD9]);
        let out_path = rec.finish();
        assert!(out_path.is_file());
        let ts_content = fs::read_to_string(&ts_file).unwrap();
        assert!(ts_content.contains("# frame_index,elapsed_ms"));
        assert!(ts_content.contains("0,"));
        assert!(ts_content.contains("1,"));
        let _ = fs::remove_dir_all(&tmp);
    }
}
