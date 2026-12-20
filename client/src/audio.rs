use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::SampleFormat;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc as std_mpsc, Arc, Mutex};
use std::thread;
use std::time::Duration;
use tokio::sync::mpsc as tokio_mpsc;
use tracing::{debug, warn};

/// Spawns a dedicated OS thread capturing audio from the default input device and
/// emitting `[u32 sample_rate LE][u16 channels LE][i16 PCM samples LE...]` packets.
pub fn spawn_audio_capture_thread(
    audio_tx: tokio_mpsc::Sender<Vec<u8>>,
    stop_flag: Arc<AtomicBool>,
) -> thread::JoinHandle<()> {
    thread::spawn(move || {
        let host = cpal::default_host();
        let Some(device) = host.default_input_device() else {
            debug!("No default audio input device available");
            return;
        };
        let Ok(supported) = device.default_input_config() else {
            debug!("Failed to query default audio input config");
            return;
        };

        let sample_rate = supported.sample_rate().0;
        let channels = supported.channels();
        let config = supported.config();

        let err_fn = |err| warn!(%err, "Audio input stream error");

        let stream_res = match supported.sample_format() {
            SampleFormat::I16 => {
                let tx = audio_tx.clone();
                device.build_input_stream(
                    &config,
                    move |data: &[i16], _| {
                        send_i16_packet(&tx, sample_rate, channels, data);
                    },
                    err_fn,
                    None,
                )
            }
            SampleFormat::F32 => {
                let tx = audio_tx.clone();
                device.build_input_stream(
                    &config,
                    move |data: &[f32], _| {
                        let samples: Vec<i16> = data
                            .iter()
                            .map(|&s| (s.clamp(-1.0, 1.0) * i16::MAX as f32) as i16)
                            .collect();
                        send_i16_packet(&tx, sample_rate, channels, &samples);
                    },
                    err_fn,
                    None,
                )
            }
            _ => return,
        };

        let Ok(stream) = stream_res else {
            return;
        };
        if stream.play().is_err() {
            return;
        }

        while !stop_flag.load(Ordering::Relaxed) {
            thread::sleep(Duration::from_millis(100));
        }
    })
}

fn send_i16_packet(
    tx: &tokio_mpsc::Sender<Vec<u8>>,
    sample_rate: u32,
    channels: u16,
    samples: &[i16],
) {
    if samples.is_empty() {
        return;
    }
    let mut pkt = Vec::with_capacity(6 + samples.len() * 2);
    pkt.extend_from_slice(&sample_rate.to_le_bytes());
    pkt.extend_from_slice(&channels.to_le_bytes());
    for &s in samples {
        pkt.extend_from_slice(&s.to_le_bytes());
    }
    let _ = tx.try_send(pkt);
}

/// Enumerates available audio output device names on the local system.
pub fn list_audio_output_devices() -> Vec<String> {
    let host = cpal::default_host();
    let Ok(devices) = host.output_devices() else {
        return Vec::new();
    };
    devices.filter_map(|d| d.name().ok()).collect()
}

/// Spawns a dedicated OS thread playing incoming `[u32 rate][u16 ch][i16 PCM...]` packets.
pub fn spawn_audio_playback_thread(
    muted: Arc<AtomicBool>,
    stop_flag: Arc<AtomicBool>,
    preferred_device: Option<String>,
) -> std_mpsc::Sender<Vec<u8>> {
    let (tx, rx) = std_mpsc::channel::<Vec<u8>>();

    thread::spawn(move || {
        let host = cpal::default_host();
        let selected = preferred_device
            .as_deref()
            .filter(|name| !name.is_empty() && *name != "الافتراضي للنظام")
            .and_then(|target| {
                host.output_devices()
                    .ok()?
                    .find(|d| d.name().ok().as_deref() == Some(target))
            });
        let Some(device) = selected.or_else(|| host.default_output_device()) else {
            return;
        };
        let Ok(supported) = device.default_output_config() else {
            return;
        };

        let ring = Arc::new(Mutex::new(VecDeque::<i16>::with_capacity(16384)));
        let ring_rx = Arc::clone(&ring);
        let stop_rx = Arc::clone(&stop_flag);
        let muted_rx = Arc::clone(&muted);

        thread::spawn(move || {
            while !stop_rx.load(Ordering::Relaxed) {
                let Ok(pkt) = rx.recv_timeout(Duration::from_millis(100)) else {
                    continue;
                };
                if muted_rx.load(Ordering::Relaxed) || pkt.len() < 8 {
                    continue;
                }
                if let Ok(mut guard) = ring_rx.lock() {
                    for chunk in pkt[6..].chunks_exact(2) {
                        if guard.len() > 32768 {
                            guard.pop_front();
                        }
                        guard.push_back(i16::from_le_bytes([chunk[0], chunk[1]]));
                    }
                }
            }
        });

        let config = supported.config();
        let err_fn = |err| warn!(%err, "Audio output stream error");
        let ring_play = Arc::clone(&ring);
        let muted_play = Arc::clone(&muted);

        let stream_res = match supported.sample_format() {
            SampleFormat::I16 => device.build_output_stream(
                &config,
                move |data: &mut [i16], _| {
                    let is_muted = muted_play.load(Ordering::Relaxed);
                    let Ok(mut guard) = ring_play.lock() else {
                        for sample in data.iter_mut() {
                            *sample = 0;
                        }
                        return;
                    };
                    for sample in data.iter_mut() {
                        *sample = if is_muted {
                            0
                        } else {
                            guard.pop_front().unwrap_or(0)
                        };
                    }
                },
                err_fn,
                None,
            ),
            SampleFormat::F32 => device.build_output_stream(
                &config,
                move |data: &mut [f32], _| {
                    let is_muted = muted_play.load(Ordering::Relaxed);
                    let Ok(mut guard) = ring_play.lock() else {
                        for sample in data.iter_mut() {
                            *sample = 0.0;
                        }
                        return;
                    };
                    for sample in data.iter_mut() {
                        *sample = if is_muted {
                            0.0
                        } else {
                            guard.pop_front().unwrap_or(0) as f32 / i16::MAX as f32
                        };
                    }
                },
                err_fn,
                None,
            ),
            _ => return,
        };

        let Ok(stream) = stream_res else {
            return;
        };
        if stream.play().is_err() {
            return;
        }

        while !stop_flag.load(Ordering::Relaxed) {
            thread::sleep(Duration::from_millis(100));
        }
    });

    tx
}
