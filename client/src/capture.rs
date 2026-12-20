use common::StreamQuality;
use image::codecs::jpeg::JpegEncoder;
use image::ExtendedColorType;
use scrap::{Capturer, Display};
use std::io::ErrorKind;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicUsize, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};
use tracing::{debug, error, info, warn};

/// A single JPEG-compressed screen frame ready to send to the viewer.
#[derive(Debug, Clone)]
pub struct CapturedFrame {
    pub jpeg_bytes: Vec<u8>,
}

pub fn encode_quality_flag(q: StreamQuality) -> u8 {
    match q {
        StreamQuality::Fast => 0,
        StreamQuality::Balanced => 1,
        StreamQuality::HighQuality => 2,
    }
}

pub fn decode_quality_flag(v: u8) -> StreamQuality {
    match v {
        0 => StreamQuality::Fast,
        2 => StreamQuality::HighQuality,
        _ => StreamQuality::Balanced,
    }
}

/// Resend a static frame periodically so newly connected viewers receive an initial image.
const STATIC_FRAME_RESEND_INTERVAL: Duration = Duration::from_millis(1500);

/// A changed rectangular region `(x, y, w, h)` in pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct DirtyRect {
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
}

/// Computes changed `grid x grid` tile rectangles between two RGB24 buffers.
pub(crate) fn compute_dirty_rects(
    prev_rgb: &[u8],
    cur_rgb: &[u8],
    width: usize,
    height: usize,
    grid: usize,
) -> Vec<DirtyRect> {
    let grid = grid.max(1);
    if prev_rgb.len() != cur_rgb.len() || width == 0 || height == 0 {
        return vec![DirtyRect {
            x: 0,
            y: 0,
            w: width as u32,
            h: height as u32,
        }];
    }
    let tile_w = (width / grid).max(1);
    let tile_h = (height / grid).max(1);
    let mut dirty = Vec::new();
    for ty in 0..grid {
        let y0 = ty * tile_h;
        if y0 >= height {
            break;
        }
        let y1 = if ty + 1 == grid { height } else { (y0 + tile_h).min(height) };
        for tx in 0..grid {
            let x0 = tx * tile_w;
            if x0 >= width {
                break;
            }
            let x1 = if tx + 1 == grid { width } else { (x0 + tile_w).min(width) };
            let mut changed = false;
            for y in y0..y1 {
                let start = (y * width + x0) * 3;
                let end = (y * width + x1) * 3;
                if prev_rgb.get(start..end) != cur_rgb.get(start..end) {
                    changed = true;
                    break;
                }
            }
            if changed {
                dirty.push(DirtyRect {
                    x: x0 as u32,
                    y: y0 as u32,
                    w: (x1 - x0) as u32,
                    h: (y1 - y0) as u32,
                });
            }
        }
    }
    dirty
}

/// Fast 64-bit fingerprint over the active BGRA pixel region (ignoring stride padding).
pub(crate) fn fast_bgra_frame_hash(
    frame: &[u8],
    width: usize,
    height: usize,
    stride: usize,
) -> u64 {
    const K: u64 = 0x517c_c1b7_2722_0a95;
    let row_bytes = width.saturating_mul(4);
    let mut hash: u64 = (width as u64) << 32 | (height as u64);

    for sy in 0..height {
        let row_start = sy.saturating_mul(stride);
        let Some(row) = frame.get(row_start..row_start + row_bytes) else {
            break;
        };
        let mut chunks = row.chunks_exact(8);
        for chunk in &mut chunks {
            let word = u64::from_le_bytes([
                chunk[0], chunk[1], chunk[2], chunk[3], chunk[4], chunk[5], chunk[6], chunk[7],
            ]);
            hash = (hash.rotate_left(5) ^ word).wrapping_mul(K);
        }
        for &b in chunks.remainder() {
            hash = (hash.rotate_left(5) ^ (b as u64)).wrapping_mul(K);
        }
    }
    hash
}

/// Tracks the last encoded frame fingerprint to skip redundant JPEG encoding on static screens.
pub(crate) struct FrameDiffTracker {
    last_state: Option<(u64, u32, u32, u8)>,
    last_sent_at: Option<Instant>,
}

impl FrameDiffTracker {
    pub(crate) fn new() -> Self {
        Self {
            last_state: None,
            last_sent_at: None,
        }
    }

    pub(crate) fn should_encode(
        &mut self,
        hash: u64,
        out_w: u32,
        out_h: u32,
        jpeg_quality: u8,
        now: Instant,
        force_interval: Duration,
    ) -> bool {
        let state = (hash, out_w, out_h, jpeg_quality);
        let changed = self.last_state != Some(state);
        let expired = self
            .last_sent_at
            .is_none_or(|t| now.saturating_duration_since(t) >= force_interval);
        if changed || expired {
            self.last_state = Some(state);
            self.last_sent_at = Some(now);
            true
        } else {
            false
        }
    }
}

/// Spawns a dedicated OS thread for `scrap::Capturer` (which is `!Send` on some platforms)
/// and emits JPEG-encoded frames via a latest-frame-only `watch` channel until `stop_flag` is set.
pub fn spawn_capture_thread(
    frame_tx: tokio::sync::watch::Sender<Option<CapturedFrame>>,
    stop_flag: Arc<AtomicBool>,
    paused_flag: Arc<AtomicBool>,
    monitor_index: Arc<AtomicUsize>,
    quality_flag: Arc<AtomicU8>,
) -> thread::JoinHandle<()> {
    thread::spawn(move || {
        let mut active_idx = monitor_index.load(Ordering::Relaxed);
        let Some((mut capturer, mut width, mut height)) = create_capturer(active_idx) else {
            return;
        };

        let mut rgb_buf = Vec::with_capacity((width * height * 3) as usize);
        let mut prev_rgb_buf = Vec::with_capacity((width * height * 3) as usize);
        let mut jpeg_buf = Vec::with_capacity(128 * 1024);
        let mut diff_tracker = FrameDiffTracker::new();

        while !stop_flag.load(Ordering::Relaxed) {
            if paused_flag.load(Ordering::Relaxed) {
                thread::sleep(Duration::from_millis(50));
                continue;
            }
            let requested_idx = monitor_index.load(Ordering::Relaxed);
            if requested_idx != active_idx {
                if let Some((new_cap, nw, nh)) = create_capturer(requested_idx) {
                    capturer = new_cap;
                    width = nw;
                    height = nh;
                    active_idx = requested_idx;
                    info!(monitor = active_idx, width, height, "Switched capture monitor");
                } else {
                    monitor_index.store(active_idx, Ordering::Relaxed);
                }
            }

            let quality_mode = decode_quality_flag(quality_flag.load(Ordering::Relaxed));
            let (target_fps, jpeg_quality) = quality_mode.params();
            let max_w: u32 = match quality_mode {
                StreamQuality::Fast => 1024,
                StreamQuality::Balanced => 1280,
                StreamQuality::HighQuality => u32::MAX,
            };
            let frame_interval = Duration::from_secs_f64(1.0 / target_fps.max(1) as f64);
            let tick_start = Instant::now();

            match capturer.frame() {
                Ok(frame) => {
                    let stride = frame.len() / height as usize;
                    let (out_w, out_h) = if width > max_w {
                        let scale_h = ((height as u64 * max_w as u64) / width as u64).max(1) as u32;
                        (max_w, scale_h)
                    } else {
                        (width, height)
                    };

                    let frame_hash =
                        fast_bgra_frame_hash(&frame, width as usize, height as usize, stride);
                    if !diff_tracker.should_encode(
                        frame_hash,
                        out_w,
                        out_h,
                        jpeg_quality,
                        tick_start,
                        STATIC_FRAME_RESEND_INTERVAL,
                    ) {
                        let elapsed = tick_start.elapsed();
                        if elapsed < frame_interval {
                            thread::sleep(frame_interval - elapsed);
                        }
                        continue;
                    }

                    rgb_buf.resize((out_w * out_h * 3) as usize, 0);
                    for oy in 0..out_h as usize {
                        let sy = (oy * height as usize) / out_h as usize;
                        let row_start = sy * stride;
                        let row = &frame[row_start..row_start + (width as usize * 4)];
                        let dst_row = &mut rgb_buf[oy * out_w as usize * 3..(oy + 1) * out_w as usize * 3];
                        for ox in 0..out_w as usize {
                            let sx = (ox * width as usize) / out_w as usize;
                            let si = sx * 4;
                            let di = ox * 3;
                            dst_row[di] = row[si + 2];     // R
                            dst_row[di + 1] = row[si + 1]; // G
                            dst_row[di + 2] = row[si];     // B
                        }
                    }

                    let dirty = compute_dirty_rects(
                        &prev_rgb_buf,
                        &rgb_buf,
                        out_w as usize,
                        out_h as usize,
                        8,
                    );
                    let total_tiles = 64usize;
                    let adaptive_q = if dirty.len() <= 8 && quality_mode != StreamQuality::HighQuality {
                        jpeg_quality.saturating_sub(6).max(30)
                    } else {
                        jpeg_quality
                    };
                    prev_rgb_buf.resize(rgb_buf.len(), 0);
                    prev_rgb_buf.copy_from_slice(&rgb_buf);
                    let _ = total_tiles;

                    jpeg_buf.clear();
                    let mut encoder = JpegEncoder::new_with_quality(&mut jpeg_buf, adaptive_q);
                    if let Err(err) =
                        encoder.encode(&rgb_buf, out_w, out_h, ExtendedColorType::Rgb8)
                    {
                        warn!(%err, "JPEG encoding failed");
                        continue;
                    }

                    let captured = CapturedFrame {
                        jpeg_bytes: jpeg_buf.clone(),
                    };

                    if frame_tx.send(Some(captured)).is_err() {
                        break;
                    }
                }
                Err(err) if err.kind() == ErrorKind::WouldBlock => {
                    thread::sleep(Duration::from_millis(8));
                    continue;
                }
                Err(err) => {
                    warn!(%err, "Screen capture error");
                    thread::sleep(Duration::from_millis(50));
                    continue;
                }
            }

            let elapsed = tick_start.elapsed();
            if elapsed < frame_interval {
                thread::sleep(frame_interval - elapsed);
            }
        }

        debug!("Screen capture thread stopped");
    })
}

fn create_capturer(requested_idx: usize) -> Option<(Capturer, u32, u32)> {
    let displays = match Display::all() {
        Ok(d) if !d.is_empty() => d,
        Ok(_) => match Display::primary() {
            Ok(p) => vec![p],
            Err(err) => {
                error!(%err, "No displays available for capture");
                return None;
            }
        },
        Err(err) => {
            error!(%err, "Failed to enumerate displays");
            return None;
        }
    };

    let idx = requested_idx % displays.len();
    let display = displays.into_iter().nth(idx)?;
    match Capturer::new(display) {
        Ok(c) => {
            let w = c.width() as u32;
            let h = c.height() as u32;
            Some((c, w, h))
        }
        Err(err) => {
            error!(%err, idx, "Failed to initialize screen capturer");
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn static_frames_are_skipped_until_force_interval_and_diff_frames_accepted() {
        let mut frame_a = vec![0x12u8; 16 * 16 * 4];
        let mut frame_b = frame_a.clone();
        frame_b[40] ^= 0x01; // single-byte pixel change

        let hash_a1 = fast_bgra_frame_hash(&frame_a, 16, 16, 16 * 4);
        let hash_a2 = fast_bgra_frame_hash(&frame_a, 16, 16, 16 * 4);
        let hash_b = fast_bgra_frame_hash(&frame_b, 16, 16, 16 * 4);

        assert_eq!(hash_a1, hash_a2);
        assert_ne!(hash_a1, hash_b);

        let mut tracker = FrameDiffTracker::new();
        let t0 = Instant::now();
        let interval = Duration::from_millis(1500);

        // First frame is always encoded.
        assert!(tracker.should_encode(hash_a1, 16, 16, 75, t0, interval));
        // Identical frame shortly after is skipped.
        assert!(!tracker.should_encode(
            hash_a2,
            16,
            16,
            75,
            t0 + Duration::from_millis(200),
            interval
        ));
        // Different frame is accepted immediately.
        assert!(tracker.should_encode(
            hash_b,
            16,
            16,
            75,
            t0 + Duration::from_millis(250),
            interval
        ));
        // Identical frame after force_interval is resent as keyframe.
        assert!(tracker.should_encode(
            hash_b,
            16,
            16,
            75,
            t0 + Duration::from_millis(1800),
            interval
        ));
        // Quality change triggers immediate encode even with identical pixels.
        assert!(tracker.should_encode(
            hash_b,
            16,
            16,
            90,
            t0 + Duration::from_millis(1850),
            interval
        ));
        // Avoid unused mut warning in case frame_a is mutated later.
        frame_a[0] = 0x12;
    }

    #[test]
    fn dirty_rects_detect_only_changed_tiles() {
        let prev = vec![0u8; 16 * 16 * 3];
        let mut cur = prev.clone();
        assert!(compute_dirty_rects(&prev, &cur, 16, 16, 4).is_empty());

        // Mutate a pixel in top-left tile (x=1, y=1)
        cur[(16 + 1) * 3] = 255;
        let rects = compute_dirty_rects(&prev, &cur, 16, 16, 4);
        assert_eq!(rects.len(), 1);
        assert_eq!(rects[0], DirtyRect { x: 0, y: 0, w: 4, h: 4 });
    }
}
