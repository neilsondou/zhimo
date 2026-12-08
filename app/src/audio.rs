//! Lock-free audio output.
//!
//! The previous version drained a `Mutex<VecDeque<f32>>` from the realtime
//! callback. Any producer holding that lock (synthesis chunks, chime playback,
//! stop/clear) stalled the callback and produced choppy, overlapping speech.
//! This module uses a single-producer / single-consumer ring buffer with atomic
//! cursors, so the callback never blocks. Resampling keeps a fractional phase
//! across chunks and carries the last input sample, which removes the clicks and
//! "glued together" gaps that appeared when each chunk restarted its own
//! interpolation table.

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, OnceLock};
use std::thread;
use std::time::Duration;

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};

const RING_SAMPLES: usize = 48_000 * 12;
const TARGET_RATE: u32 = 48_000;

#[derive(Clone)]
pub(crate) struct Player {
    shared: Arc<Shared>,
    sender: Sender<Command>,
}

struct Shared {
    /// Interleaved-free mono ring; single producer (command thread), single consumer (callback).
    ring: Box<[AtomicU32]>,
    write: AtomicUsize,
    read: AtomicUsize,
    speaking: AtomicBool,
    stopping: AtomicBool,
    shutdown: AtomicBool,
}

enum Command {
    Play(Vec<f32>),
    Append(Vec<f32>),
    Clear,
    Stop,
    Shutdown,
}

static PLAYER: OnceLock<Result<Player, String>> = OnceLock::new();

pub(crate) fn player() -> Result<Player, String> {
    PLAYER.get_or_init(Player::spawn).clone()
}

impl Player {
    fn spawn() -> Result<Self, String> {
        let (ready_tx, ready_rx) = mpsc::channel::<Result<Player, String>>();
        thread::spawn(move || {
            let ring: Box<[AtomicU32]> = (0..RING_SAMPLES).map(|_| AtomicU32::new(0)).collect();
            let shared = Arc::new(Shared {
                ring,
                write: AtomicUsize::new(0),
                read: AtomicUsize::new(0),
                speaking: AtomicBool::new(false),
                stopping: AtomicBool::new(false),
                shutdown: AtomicBool::new(false),
            });
            let (command_tx, command_rx) = mpsc::channel();
            let handle = Player { shared: shared.clone(), sender: command_tx };

            match start_output(shared.clone()) {
                Ok((stream, device_rate)) => {
                    let _ = stream.play();
                    let _ = ready_tx.send(Ok(handle));

                    let mut resampler = StreamResampler::new(TARGET_RATE, device_rate);
                    while !shared.shutdown.load(Ordering::Relaxed) {
                        match command_rx.recv_timeout(Duration::from_millis(50)) {
                            Ok(Command::Play(samples)) => {
                                drop_all(&shared);
                                let converted = resampler.push(&samples);
                                write_all(&shared, &converted);
                            }
                            Ok(Command::Append(samples)) => {
                                let converted = resampler.push(&samples);
                                write_all(&shared, &converted);
                            }
                            Ok(Command::Clear) | Ok(Command::Stop) => {
                                drop_all(&shared);
                                resampler.reset();
                            }
                            Ok(Command::Shutdown) | Err(mpsc::RecvTimeoutError::Disconnected) => break,
                            Err(mpsc::RecvTimeoutError::Timeout) => {}
                        }
                    }
                    drop(stream);
                }
                Err(error) => {
                    let _ = ready_tx.send(Err(error));
                }
            }
        });
        ready_rx
            .recv_timeout(Duration::from_secs(8))
            .map_err(|_| "音频输出初始化超时".to_string())?
    }

    pub(crate) fn play(&self, samples: Vec<f32>) {
        let _ = self.sender.send(Command::Play(samples));
    }

    pub(crate) fn append(&self, samples: Vec<f32>) {
        let _ = self.sender.send(Command::Append(samples));
    }

    pub(crate) fn clear(&self) {
        let _ = self.sender.send(Command::Clear);
    }

    pub(crate) fn stop(&self) {
        let _ = self.sender.send(Command::Stop);
    }

    pub(crate) fn is_speaking(&self) -> bool {
        self.shared.speaking.load(Ordering::Relaxed)
    }

    pub(crate) fn pending_ms(&self) -> u64 {
        let write = self.shared.write.load(Ordering::Acquire);
        let read = self.shared.read.load(Ordering::Acquire);
        (write.wrapping_sub(read) % RING_SAMPLES) as u64 / 48
    }
}

fn write_all(shared: &Shared, samples: &[f32]) {
    if samples.is_empty() {
        return;
    }
    let mut write = shared.write.load(Ordering::Relaxed);
    let read = shared.read.load(Ordering::Relaxed);
    let free = RING_SAMPLES.saturating_sub((write.wrapping_sub(read)) % RING_SAMPLES);
    // If the queue is full, advance the reader: newer speech wins over backlog.
    if samples.len() > free {
        let drop_count = samples.len() - free;
        shared.read.store(read.wrapping_add(drop_count) % RING_SAMPLES, Ordering::Release);
    }
    for sample in samples {
        shared.ring[write].store(sample.to_bits(), Ordering::Relaxed);
        write = (write + 1) % RING_SAMPLES;
    }
    shared.write.store(write, Ordering::Release);
    shared.speaking.store(true, Ordering::Relaxed);
    shared.stopping.store(false, Ordering::Relaxed);
}

fn drop_all(shared: &Shared) {
    let write = shared.write.load(Ordering::Acquire);
    shared.read.store(write, Ordering::Release);
    shared.speaking.store(false, Ordering::Relaxed);
    shared.stopping.store(false, Ordering::Relaxed);
}

/// Fractional-position resampler that survives chunk boundaries.
struct StreamResampler {
    from: u32,
    to: u32,
    phase: f64,
    last: f32,
}

impl StreamResampler {
    fn new(from: u32, to: u32) -> Self {
        Self { from, to, phase: 0.0, last: 0.0 }
    }

    fn reset(&mut self) {
        self.phase = 0.0;
        self.last = 0.0;
    }

    /// Resamples the next chunk, adapting to device rate and applying a playback
    /// speed factor (>1 = faster, less languid). Phase carries across chunks.
    fn push(&mut self, input: &[f32]) -> Vec<f32> {
        if input.is_empty() {
            return Vec::new();
        }
        let speed = crate::prefs::get_or("tts.speed", "1.15")
            .parse::<f64>().unwrap_or(1.15).clamp(0.8, 1.6);
        let ratio = (self.from as f64 / self.to as f64) / speed;
        let mut out = Vec::with_capacity(((input.len() as f64) / ratio).ceil() as usize + 2);
        let mut position = self.phase;
        loop {
            let index = position.floor() as usize;
            if index + 1 >= input.len() {
                break;
            }
            let fraction = (position - index as f64) as f32;
            let left = if index == 0 { self.last } else { input[index] };
            out.push(left + (input[index + 1] - left) * fraction);
            position += ratio;
        }
        self.phase = position - input.len().saturating_sub(1) as f64;
        if self.phase < 0.0 {
            self.phase = 0.0;
        }
        self.last = input[input.len() - 1];
        out
    }
}

fn start_output(shared: Arc<Shared>) -> Result<(cpal::Stream, u32), String> {
    let host = cpal::default_host();
    let device = host
        .default_output_device()
        .ok_or_else(|| "未找到扬声器".to_string())?;
    let supported = device.default_output_config().map_err(|e| e.to_string())?;
    let rate = supported.sample_rate() as u32;
    let channels = supported.channels() as usize;
    let format = supported.sample_format();
    let config = supported.config();
    let on_error = |error| eprintln!("[audio] output error: {error}");

    let mut gain = 1.0f32;
    let mut ref_phase = 0.0f64;
    let mut ref_sum = 0.0f32;
    let mut ref_count = 0usize;

    let callback = move |data: &mut [f32], _: &cpal::OutputCallbackInfo| {
        let stopping = shared.stopping.load(Ordering::Relaxed);
        if stopping {
            gain = (gain - 1.0 / 480.0).max(0.0);
        } else {
            gain = 1.0;
        }
        let mut read = shared.read.load(Ordering::Acquire);
        let write = shared.write.load(Ordering::Acquire);
        let frames = data.len() / channels.max(1);
        for frame in 0..frames {
            let sample = if read != write {
                let value = f32::from_bits(shared.ring[read].load(Ordering::Relaxed));
                read = (read + 1) % RING_SAMPLES;
                value * gain
            } else {
                0.0
            };
            for channel in 0..channels {
                data[frame * channels + channel] = sample;
            }
            if gain > 0.0 && sample != 0.0 {
                ref_sum += sample.abs();
                ref_count += 1;
                ref_phase += 16_000.0;
                if ref_phase >= rate as f64 {
                    ref_phase -= rate as f64;
                    if ref_count > 0 {
                        // Atomic ring write only: this realtime callback must stay lock-free.
                        crate::echo::push(ref_sum / ref_count as f32);
                        ref_sum = 0.0;
                        ref_count = 0;
                    }
                }
            }
        }
        shared.read.store(read, Ordering::Release);
        let empty = read == write;
        if empty {
            shared.speaking.store(false, Ordering::Relaxed);
            shared.stopping.store(false, Ordering::Relaxed);
        }
    };

    let stream = match format {
        cpal::SampleFormat::F32 => device.build_output_stream(config, callback, on_error, None),
        other => return Err(format!("不支持的扬声器采样格式：{other:?}")),
    }
    .map_err(|e| e.to_string())?;
    Ok((stream, rate))
}
