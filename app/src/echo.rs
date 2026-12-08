//! Playback-reference echo suppressor for local speaker/microphone use.
//! The player feeds a 16 kHz copy of what it is about to play; the microphone
//! path subtracts a short adaptive estimate before voice activity detection.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};

const TAPS: usize = 320;
const MAX_REFERENCE: usize = 16_000 * 4;

/// Lock-free reference ring. The audio output callback is the only producer and
/// the microphone thread is the only consumer, so plain atomic stores are enough
/// and the realtime callback never takes a mutex (R2).
struct ReferenceRing {
    samples: [AtomicU32; MAX_REFERENCE],
    write: AtomicUsize,
}

static REFERENCE: ReferenceRing = ReferenceRing {
    samples: [const { AtomicU32::new(0) }; MAX_REFERENCE],
    write: AtomicUsize::new(0),
};

static PLAYBACK_LEVEL: AtomicU32 = AtomicU32::new(0);

pub(crate) fn push(sample: f32) {
    let write = REFERENCE.write.load(Ordering::Relaxed);
    REFERENCE.samples[write % MAX_REFERENCE].store(sample.to_bits(), Ordering::Relaxed);
    REFERENCE.write.store(write.wrapping_add(1), Ordering::Release);

    // Smoothed playback loudness, used to reject self-echo in the VAD.
    let prev = f32::from_bits(PLAYBACK_LEVEL.load(Ordering::Relaxed));
    let next = prev * 0.7 + sample.abs() * 0.3;
    PLAYBACK_LEVEL.store(next.to_bits(), Ordering::Relaxed);
}

/// Recent playback loudness (0 when silent). Lets the mic ignore its own speaker.
pub(crate) fn playback_level() -> f32 {
    f32::from_bits(PLAYBACK_LEVEL.load(Ordering::Relaxed))
}

pub(crate) fn clear() {
    // Resetting the cursor discards everything published so far; readers that
    // still hold an older cursor clamp it back to the new write position.
    REFERENCE.write.store(0, Ordering::Release);
    PLAYBACK_LEVEL.store(0.0f32.to_bits(), Ordering::Relaxed);
}

pub(crate) struct Suppressor {
    history: VecDeque<f32>,
    weights: Vec<f32>,
    last: f32,
    read: usize,
}

impl Default for Suppressor {
    fn default() -> Self {
        Self {
            history: VecDeque::with_capacity(TAPS),
            weights: vec![0.0; TAPS],
            last: 0.0,
            // Start at the current write cursor so a freshly created filter does
            // not replay stale reference audio.
            read: REFERENCE.write.load(Ordering::Acquire),
        }
    }
}

impl Suppressor {
    pub(crate) fn process(&mut self, mic: &[f32]) -> Vec<f32> {
        let write = REFERENCE.write.load(Ordering::Acquire);
        let mut read = self.read;
        // A `clear()` on the mic thread can move the cursor backwards; also drop
        // reference audio that production already overwrote.
        if read > write {
            read = write;
        }
        let oldest = write.saturating_sub(MAX_REFERENCE);
        if read < oldest {
            read = oldest;
        }
        let mut out = Vec::with_capacity(mic.len());
        for input in mic {
            // A 70 ms local-playback delay keeps the reference ahead of the mic.
            let delayed = if read < write {
                let value = f32::from_bits(REFERENCE.samples[read % MAX_REFERENCE].load(Ordering::Relaxed));
                read += 1;
                value
            } else {
                0.0
            };
            self.history.push_front(delayed);
            if self.history.len() > TAPS {
                self.history.pop_back();
            }
            let mut estimate = 0.0f32;
            let mut energy = 0.0f32;
            for (weight, sample) in self.weights.iter().zip(self.history.iter()) {
                estimate += weight * sample;
                energy += sample * sample;
            }
            // Remove DC slowly; NLMS with conservative step prevents musical noise.
            let centered = *input - self.last * 0.995;
            self.last = *input;
            let error = centered - estimate;
            if energy > 1e-5 {
                let step = 0.12 / (energy + 1e-4);
                for (weight, sample) in self.weights.iter_mut().zip(self.history.iter()) {
                    *weight += step * error * sample;
                }
            } else {
                for weight in &mut self.weights {
                    *weight *= 0.998;
                }
            }
            out.push(error.clamp(-1.0, 1.0));
        }
        self.read = read;
        out
    }
}

pub(crate) fn normalize_peak(samples: &mut [f32]) {
    let peak = samples.iter().fold(0.0f32, |value, sample| value.max(sample.abs()));
    if peak > 0.0 && peak < 0.2 {
        let gain = (0.35 / peak).min(3.0);
        for sample in samples {
            *sample = (*sample * gain).clamp(-1.0, 1.0);
        }
    }
}