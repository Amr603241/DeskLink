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

/// Spawns a dedicated OS thread for `scrap::Capturer` (which is `!Send` on some platforms)
/// and emits JPEG-encoded frames via a latest-frame-only `watch` channel until `stop_flag` is set.
pub fn spawn_capture_thread(
    frame_tx: tokio::sync::watch::Sender<Option<CapturedFrame>>,
    stop_flag: Arc<AtomicBool>,
    monitor_index: Arc<AtomicUsize>,
    quality_flag: Arc<AtomicU8>,
) -> thread::JoinHandle<()> {
    thread::spawn(move || {
        let mut active_idx = monitor_index.load(Ordering::Relaxed);
        let Some((mut capturer, mut width, mut height)) = create_capturer(active_idx) else {
            return;
        };

        let mut rgb_buf = Vec::with_capacity((width * height * 3) as usize);
        let mut jpeg_buf = Vec::with_capacity(128 * 1024);

        while !stop_flag.load(Ordering::Relaxed) {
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

                    jpeg_buf.clear();
                    let mut encoder = JpegEncoder::new_with_quality(&mut jpeg_buf, jpeg_quality);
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
