use common::StreamQuality;
use image::codecs::jpeg::JpegEncoder;
use image::ExtendedColorType;
use scrap::{Capturer, Display};
use std::io::ErrorKind;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicUsize, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};
use tokio::sync::mpsc;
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
/// and emits JPEG-encoded frames with adaptive FPS & quality until `stop_flag` is set.
pub fn spawn_capture_thread(
    frame_tx: mpsc::Sender<CapturedFrame>,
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

            let (target_fps, jpeg_quality) =
                decode_quality_flag(quality_flag.load(Ordering::Relaxed)).params();
            let frame_interval = Duration::from_secs_f64(1.0 / target_fps.max(1) as f64);
            let tick_start = Instant::now();

            match capturer.frame() {
                Ok(frame) => {
                    let stride = frame.len() / height as usize;
                    rgb_buf.clear();
                    for y in 0..height as usize {
                        let row_start = y * stride;
                        let row = &frame[row_start..row_start + (width as usize * 4)];
                        for px in row.chunks_exact(4) {
                            rgb_buf.push(px[2]); // R
                            rgb_buf.push(px[1]); // G
                            rgb_buf.push(px[0]); // B
                        }
                    }

                    jpeg_buf.clear();
                    let mut encoder = JpegEncoder::new_with_quality(&mut jpeg_buf, jpeg_quality);
                    if let Err(err) =
                        encoder.encode(&rgb_buf, width, height, ExtendedColorType::Rgb8)
                    {
                        warn!(%err, "JPEG encoding failed");
                        continue;
                    }

                    let captured = CapturedFrame {
                        jpeg_bytes: jpeg_buf.clone(),
                    };

                    match frame_tx.try_send(captured) {
                        Ok(()) => {}
                        Err(mpsc::error::TrySendError::Full(_)) => {
                            debug!("Dropping captured frame due to backpressure");
                        }
                        Err(mpsc::error::TrySendError::Closed(_)) => break,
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
