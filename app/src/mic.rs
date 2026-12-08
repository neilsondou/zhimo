//! Continuous microphone capture, local endpointing and interruption.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use tauri::{AppHandle, Emitter};

use crate::events::{SttEvent, VoiceLevelEvent};

static ACTIVE: AtomicBool = AtomicBool::new(false);
static GENERATION: AtomicU64 = AtomicU64::new(1);
/// 0 = off, 1 = voice conversation, 2 = wake-word listening.
static MODE: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

pub(crate) const MODE_VOICE: u8 = 1;
pub(crate) const MODE_WAKE: u8 = 2;

struct Detector {
    sample_rate: u32,
    frame_size: usize,
    frame: Vec<f32>,
    pre_roll: VecDeque<f32>,
    utterance: Vec<f32>,
    noise: f32,
    speech_frames: u32,
    silence_frames: u32,
    active: bool,
}

impl Detector {
    fn new() -> Self {
        Self {
            sample_rate: 16_000,
            frame_size: 320,
            frame: Vec::with_capacity(320),
            pre_roll: VecDeque::new(),
            utterance: Vec::new(),
            noise: 0.005,
            speech_frames: 0,
            silence_frames: 0,
            active: false,
        }
    }

    fn reset(&mut self) {
        self.frame.clear();
        self.utterance.clear();
        self.speech_frames = 0;
        self.silence_frames = 0;
        self.active = false;
    }

    fn push(&mut self, samples: &[f32], speaking: bool) -> Option<Vec<f32>> {
        let mut completed = None;
        for sample in samples {
            self.frame.push(*sample);
            if self.frame.len() < self.frame_size {
                continue;
            }
            let frame = std::mem::take(&mut self.frame);
            let rms = (frame.iter().map(|x| x * x).sum::<f32>() / frame.len() as f32).sqrt();
            let peak = frame.iter().fold(0.0f32, |acc, x| acc.max(x.abs()));
            // While we are playing audio the mic mostly hears our own speaker.
            // Only treat it as user speech (barge-in) when clearly louder than the
            // playback reference; otherwise ignore it so the assistant does not
            // interrupt itself.
            let playback = crate::echo::playback_level();
            let base = (self.noise * 2.0).max(0.0035);
            let threshold = if speaking { base.max(playback * 1.4) } else { base };
            let voiced = rms > threshold || (peak > threshold * 2.2 && rms > threshold * 0.5);
            if !self.active {
                self.noise = self.noise * 0.97 + rms * 0.03;
                self.pre_roll.extend(frame.iter().copied());
                while self.pre_roll.len() > self.sample_rate as usize * 4 / 10 {
                    self.pre_roll.pop_front();
                }
                if voiced {
                    self.speech_frames += 1;
                    if self.speech_frames >= if speaking { 4 } else { 2 } {
                        self.active = true;
                        self.utterance.extend(self.pre_roll.iter().copied());
                        self.pre_roll.clear();
                        self.silence_frames = 0;
                        crate::voice::on_speech_start();
                    }
                } else {
                    self.speech_frames = 0;
                }
                continue;
            }
            self.utterance.extend_from_slice(&frame);
            if voiced {
                self.silence_frames = 0;
            } else {
                self.silence_frames += 1;
                if self.silence_frames >= 20 {
                    completed = Some(std::mem::take(&mut self.utterance));
                    self.reset();
                }
            }
        }
        completed
    }
}

fn resample(input: &[f32], from: u32, to: u32) -> Vec<f32> {
    if from == to || input.is_empty() {
        return input.to_vec();
    }
    let ratio = from as f64 / to as f64;
    let len = ((input.len() as f64 / ratio).ceil() as usize).max(1);
    let mut output = Vec::with_capacity(len);
    for i in 0..len {
        let p = i as f64 * ratio;
        let j = p.floor() as usize;
        let f = (p - j as f64) as f32;
        let a = input.get(j).copied().unwrap_or(0.0);
        let b = input.get(j + 1).copied().unwrap_or(a);
        output.push(a + (b - a) * f);
    }
    output
}

fn downmix(data: &[f32], channels: usize) -> Vec<f32> {
    if channels <= 1 {
        return data.to_vec();
    }
    data.chunks_exact(channels)
        .map(|frame| frame.iter().sum::<f32>() / channels as f32)
        .collect()
}

/// Opens the default microphone and reports its format without starting capture.
pub(crate) fn probe() -> Result<String, String> {
    let host = cpal::default_host();
    let device = host.default_input_device().ok_or("未找到麦克风")?;
    let supported = device.default_input_config().map_err(|e| e.to_string())?;
    Ok(format!(
        "{}Hz {}ch {:?}",
        supported.sample_rate(),
        supported.channels(),
        supported.sample_format()
    ))
}

pub(crate) fn start(app: AppHandle, mode: u8) -> Result<(), String> {
    // A previous stream (e.g. wake-word listening) may still be tearing down and
    // would fire its error callback after we start, tearing the new session down.
    if ACTIVE.load(Ordering::Relaxed) {
        stop();
        for _ in 0..40 {
            if !ACTIVE.load(Ordering::Relaxed) {
                break;
            }
            thread::sleep(Duration::from_millis(25));
        }
    }
    MODE.store(mode, Ordering::Relaxed);
    ACTIVE.store(true, Ordering::Relaxed);
    let generation = GENERATION.fetch_add(1, Ordering::Relaxed) + 1;
    let host = cpal::default_host();
    let device = host.default_input_device().ok_or("未找到麦克风")?;
    let supported = device.default_input_config().map_err(|e| e.to_string())?;
    let sample_rate = supported.sample_rate() as u32;
    let channels = supported.channels() as usize;
    let format = supported.sample_format();
    let config = supported.config();
    let (raw_tx, raw_rx) = mpsc::sync_channel::<Vec<f32>>(48);
    // Only the stream that is still current may report a fatal error; a stale
    // stream must never tear down the conversation.
    let on_error = move |error| {
        eprintln!("[mic] {error} (gen={generation}, current={})", GENERATION.load(Ordering::Relaxed));
        if GENERATION.load(Ordering::Relaxed) == generation {
            // Drop the stream but keep the session alive; the watchdog re-opens it.
            ACTIVE.store(false, Ordering::Relaxed);
        }
    };

    let stream = match format {
        cpal::SampleFormat::F32 => {
            let tx = raw_tx.clone();
            device.build_input_stream(
                config.clone(),
                move |data: &[f32], _| {
                    let mono = downmix(data, channels);
                    let _ = tx.try_send(mono);
                },
                on_error,
                None,
            )
        }
        cpal::SampleFormat::I16 => {
            let tx = raw_tx.clone();
            device.build_input_stream(
                config.clone(),
                move |data: &[i16], _| {
                    let floats = data.iter().map(|v| *v as f32 / 32768.0).collect::<Vec<_>>();
                    let mono = downmix(&floats, channels);
                    let _ = tx.try_send(mono);
                },
                on_error,
                None,
            )
        }
        cpal::SampleFormat::U16 => {
            let tx = raw_tx.clone();
            device.build_input_stream(
                config.clone(),
                move |data: &[u16], _| {
                    let floats = data.iter().map(|v| (*v as f32 - 32768.0) / 32768.0).collect::<Vec<_>>();
                    let mono = downmix(&floats, channels);
                    let _ = tx.try_send(mono);
                },
                on_error,
                None,
            )
        }
        other => return Err(format!("不支持的麦克风格式：{other:?}")),
    }
    .map_err(|e| e.to_string())?;
    stream.play().map_err(|e| e.to_string())?;

    thread::spawn(move || {
        let _stream = stream;
        let mut detector = Detector::new();
        let mut echo = crate::echo::Suppressor::default();
        let mut echo_active = false;
        let mut last_level = std::time::Instant::now() - Duration::from_millis(200);
        let mut last_speech = std::time::Instant::now() - Duration::from_secs(1);
        crate::echo::clear();
        while ACTIVE.load(Ordering::Relaxed) && GENERATION.load(Ordering::Relaxed) == generation {
            let Ok(raw) = raw_rx.recv_timeout(Duration::from_millis(150)) else {
                continue;
            };
            let at_16k = resample(&raw, sample_rate, 16_000);
            // Only cancel echo while our own audio is actually playing. Keeping the
            // adaptive filter running on a stale reference would eat the first
            // words the user says right after a reply finishes.
            let clean = if crate::tts::is_speaking() {
                echo.process(&at_16k)
            } else {
                if echo_active {
                    crate::echo::clear();
                    echo = crate::echo::Suppressor::default();
                    echo_active = false;
                }
                at_16k
            };
            if crate::tts::is_speaking() {
                echo_active = true;
            }
            if last_level.elapsed() >= Duration::from_millis(80) {
                last_level = std::time::Instant::now();
                let rms = (clean.iter().map(|x| x * x).sum::<f32>() / clean.len().max(1) as f32).sqrt();
                let level = (rms * 7.5).clamp(0.0, 1.0);
                let _ = app.emit("voice-level", VoiceLevelEvent { level });
            }
            // Never listen to our own playback: while TTS is speaking (and for a
            // short cooldown after) ignore the mic entirely, so the assistant
            // cannot hear itself and hallucinate a conversation with itself.
            if crate::tts::is_speaking() {
                last_speech = std::time::Instant::now();
                detector.reset();
                continue;
            }
            if last_speech.elapsed() < Duration::from_millis(500) {
                detector.reset();
                continue;
            }
            if let Some(mut utterance) = detector.push(&clean, false) {
                collapse_silence(&mut utterance);
                let mode = MODE.load(Ordering::Relaxed);
                if mode == MODE_WAKE {
                    // Wake-word pass: recognise, then either start the conversation
                    // or discard the audio. No session exists yet.
                    let task_generation = generation;
                    let wake_app = app.clone();
                    let wake_hint = crate::prefs::wake_word();
                    thread::spawn(move || {
                        if GENERATION.load(Ordering::Relaxed) != task_generation {
                            return;
                        }
                        let Ok(transcribed) = crate::asr::transcribe(utterance, &wake_hint) else {
                        return;
                    };
                    if GENERATION.load(Ordering::Relaxed) != task_generation {
                        return;
                    }
                    crate::voice::on_wake_heard(&wake_app, &transcribed.text);
                    });
                    continue;
                }
                let session = crate::voice::active_session();
                let Some(session) = session else { break };
                let task_app = app.clone();
                let task_generation = generation;
                thread::spawn(move || {
                    let matched = crate::speaker::match_speaker(&utterance);
                    if !matched.allowed {
                        return;
                    }
                    let Ok(transcribed) = crate::asr::transcribe(utterance, "") else {
                        return;
                    };
                    if GENERATION.load(Ordering::Relaxed) != task_generation
                        || !ACTIVE.load(Ordering::Relaxed)
                    {
                        return;
                    }
                    let text = transcribed.text.trim().to_string();
                    if text.is_empty() || !crate::voice::accept_transcript(&text) {
                        return;
                    }
                    if let Some(name) = matched.name.clone() {
                        let _ = task_app.emit(
                            "speaker-match",
                            serde_json::json!({ "name": name, "score": matched.score }),
                        );
                    }
                    crate::voice::on_stt_final(&text);
                    let _ = task_app.emit(
                        "stt-result",
                        SttEvent { text, is_final: true, session_id: session },
                    );
                });
            }
        }
        ACTIVE.store(false, Ordering::Relaxed);
        MODE.store(0, Ordering::Relaxed);
    });
    Ok(())
}

pub(crate) fn mode() -> u8 {
    if ACTIVE.load(Ordering::Relaxed) {
        MODE.load(Ordering::Relaxed)
    } else {
        0
    }
}

pub(crate) fn is_running() -> bool {
    ACTIVE.load(Ordering::Relaxed)
}

fn collapse_silence(samples: &mut Vec<f32>) {
    let longest = samples.len().min(16_000 * 30);
    samples.truncate(longest);
    let peak = samples.iter().fold(0.0f32, |v, s| v.max(s.abs()));
    if peak > 0.0 && peak < 0.25 {
        let gain = (0.32 / peak).min(3.0);
        for sample in samples.iter_mut() {
            *sample = (*sample * gain).clamp(-1.0, 1.0);
        }
    }
}

pub(crate) fn capture_once(seconds: u64) -> Result<Vec<f32>, String> {
    let host = cpal::default_host();
    let device = host.default_input_device().ok_or("未找到麦克风")?;
    let supported = device.default_input_config().map_err(|e| e.to_string())?;
    let sample_rate = supported.sample_rate() as u32;
    let channels = supported.channels() as usize;
    let format = supported.sample_format();
    let config = supported.config();
    let (tx, rx) = mpsc::sync_channel::<Vec<f32>>(64);
    let on_error = |error| eprintln!("[mic] enroll: {error}");
    let stream = match format {
        cpal::SampleFormat::F32 => {
            let tx = tx.clone();
            device.build_input_stream(config.clone(), move |data: &[f32], _| {
                let _ = tx.try_send(downmix(data, channels));
            }, on_error, None)
        }
        cpal::SampleFormat::I16 => {
            let tx = tx.clone();
            device.build_input_stream(config.clone(), move |data: &[i16], _| {
                let floats = data.iter().map(|v| *v as f32 / 32768.0).collect::<Vec<_>>();
                let _ = tx.try_send(downmix(&floats, channels));
            }, on_error, None)
        }
        cpal::SampleFormat::U16 => {
            let tx = tx.clone();
            device.build_input_stream(config.clone(), move |data: &[u16], _| {
                let floats = data.iter().map(|v| (*v as f32 - 32768.0) / 32768.0).collect::<Vec<_>>();
                let _ = tx.try_send(downmix(&floats, channels));
            }, on_error, None)
        }
        other => return Err(format!("不支持的麦克风格式：{other:?}")),
    }
    .map_err(|e| e.to_string())?;
    stream.play().map_err(|e| e.to_string())?;
    let deadline = std::time::Instant::now() + Duration::from_secs(seconds);
    let mut output = Vec::new();
    while std::time::Instant::now() < deadline {
        if let Ok(chunk) = rx.recv_timeout(Duration::from_millis(150)) {
            output.extend(resample(&chunk, sample_rate, 16_000));
        }
    }
    drop(stream);
    Ok(output)
}

pub(crate) fn stop() {
    ACTIVE.store(false, Ordering::Relaxed);
    GENERATION.fetch_add(1, Ordering::Relaxed);
    MODE.store(0, Ordering::Relaxed);
    crate::echo::clear();
}


