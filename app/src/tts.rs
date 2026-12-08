use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::{Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

use futures_util::StreamExt;
use moss_tts_nano::MossTtsNano;

enum Command {
    Speak(u64, String),
    Segment(u64, String),
    End(u64),
    Stop,
    SetVoice(String),
    SetReference(String),
    SetSource(String),
    /// 离线渲染：只合成并写 WAV，不经过扬声器；用于无麦克风的语音自测。
    Render(String, std::path::PathBuf, Sender<Result<RenderInfo, String>>),
}

#[derive(Clone, Debug)]
pub(crate) struct RenderInfo {
    pub path: String,
    pub ms: u64,
    pub sample_rate: u32,
    pub channels: u16,
    pub peak: f32,
}

static ENGINE: OnceLock<Result<Sender<Command>, String>> = OnceLock::new();
static CURRENT_GEN: AtomicU64 = AtomicU64::new(1);
static SYNTH_ACTIVE: AtomicBool = AtomicBool::new(false);
static READY: AtomicBool = AtomicBool::new(false);
static LAST_SEGMENT: Mutex<String> = Mutex::new(String::new());
static LAST_FIRST_PACKET_MS: AtomicU64 = AtomicU64::new(0);
/// 语音自测：只合成、不推送到扬声器；并统计真正开始合成的片段数。
static LAB_MUTE: AtomicBool = AtomicBool::new(false);
static SEGMENTS_STARTED: AtomicU64 = AtomicU64::new(0);

pub(crate) fn set_lab_mute(on: bool) {
    LAB_MUTE.store(on, Ordering::Relaxed);
}

pub(crate) fn lab_muted() -> bool {
    LAB_MUTE.load(Ordering::Relaxed)
}

pub(crate) fn segments_started() -> u64 {
    SEGMENTS_STARTED.load(Ordering::Relaxed)
}

pub(crate) fn generation() -> u64 {
    CURRENT_GEN.load(Ordering::Relaxed)
}

fn engine() -> Result<Sender<Command>, String> {
    ENGINE
        .get_or_init(start_worker)
        .as_ref()
        .map(Clone::clone)
        .map_err(Clone::clone)
}

fn start_worker() -> Result<Sender<Command>, String> {
    if let Some(path) = crate::find_model("onnxruntime.dll") {
        if std::env::var_os("ORT_DYLIB_PATH").is_none() {
            std::env::set_var("ORT_DYLIB_PATH", &path);
        }
        if let Some(dir) = path.parent() {
            let current = std::env::var_os("PATH").unwrap_or_default();
            let mut paths = vec![dir.to_path_buf()];
            paths.extend(std::env::split_paths(&current));
            if let Ok(joined) = std::env::join_paths(paths) {
                std::env::set_var("PATH", joined);
            }
        }
    }
    let (command_tx, command_rx) = mpsc::channel::<Command>();
    let (ready_tx, ready_rx) = mpsc::channel::<Result<(), String>>();
    thread::spawn(move || {
        let runtime = match tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
        {
            Ok(value) => value,
            Err(error) => {
                let _ = ready_tx.send(Err(format!("TTS 运行时初始化失败：{error}")));
                return;
            }
        };
        runtime.block_on(async move {
            let Some(model_dir) = find_dir("MOSS-TTS-Nano-100M-ONNX", "tts_browser_onnx_meta.json") else {
                let _ = ready_tx.send(Err("未找到 models/MOSS-TTS-Nano-100M-ONNX".into()));
                return;
            };
            let Some(codec_dir) = find_dir("MOSS-Audio-Tokenizer-Nano-ONNX", "codec_browser_onnx_meta.json") else {
                let _ = ready_tx.send(Err("未找到 models/MOSS-Audio-Tokenizer-Nano-ONNX".into()));
                return;
            };
            let mode = crate::prefs::get_or("tts.mode", "fixed");
            let temperature = crate::prefs::get_or("tts.temperature", "0.8")
                .parse::<f32>().unwrap_or(0.8).clamp(0.3, 1.5);
            let top_p = crate::prefs::get_or("tts.top_p", "0.95")
                .parse::<f32>().unwrap_or(0.95).clamp(0.5, 1.0);
            let mut builder = MossTtsNano::builder()
                .model_dir(&model_dir)
                .codec_dir(&codec_dir)
                .sample_mode(&mode)
                .audio_temperature(temperature)
                .audio_top_p(top_p);
            // Voice comes only from the user's reference sample (restored behavior).
            let Some(reference) = crate::find_voice_reference() else {
                let _ = ready_tx.send(Err(
                    "未找到音色样本，请把 mp3 或 wav 放到项目根目录或 models/".into(),
                ));
                return;
            };
            eprintln!("[tts] reference={}", reference.display());
            builder = builder.prompt_audio_path(&reference);
            let mut tts = match builder.build().await {
                Ok(value) => value,
                Err(error) => {
                    let _ = ready_tx.send(Err(format!("TTS 模型加载失败：{error}")));
                    return;
                }
            };
            let _ = tts.synth("你好。").await;
            eprintln!("[tts] provider={}", if cfg!(feature = "cuda") { "cuda" } else { "cpu" });
            READY.store(true, Ordering::Relaxed);
            let _ = ready_tx.send(Ok(()));
            while let Ok(command) = command_rx.recv() {
                match command {
                    Command::Speak(generation, text) | Command::Segment(generation, text) => {
                        if generation != CURRENT_GEN.load(Ordering::Relaxed) {
                            continue;
                        }
                        *LAST_SEGMENT.lock().unwrap_or_else(|p| p.into_inner()) = text.clone();
                        SEGMENTS_STARTED.fetch_add(1, Ordering::Relaxed);
                        SYNTH_ACTIVE.store(true, Ordering::Relaxed);
                        let started = Instant::now();
                        let mut first_packet = true;
                        // Keep a playback buffer ahead of the speaker. Without this
                        // the queue drains to zero between segments and the user
                        // hears a gap; chunk generation is bursty, so we pre-buffer
                        // the first ~260 ms before letting audio start.
                        let player = if LAB_MUTE.load(Ordering::Relaxed) {
                            None
                        } else {
                            crate::audio::player().ok()
                        };
                        let mut stream = tts.synth_stream(&text);
                        while let Some(chunk) = stream.next().await {
                            if generation != CURRENT_GEN.load(Ordering::Relaxed) {
                                break;
                            }
                            match chunk {
                                Ok(interleaved) => {
                                    if first_packet {
                                        first_packet = false;
                                        LAST_FIRST_PACKET_MS.store(
                                            started.elapsed().as_millis() as u64,
                                            Ordering::Relaxed,
                                        );
                                    }
                                    let mut mono = Vec::with_capacity(interleaved.len() / 2);
                                    for frame in interleaved.chunks_exact(2) {
                                        mono.push((frame[0] + frame[1]) * 0.5);
                                    }
                                    if mono.is_empty() {
                                        continue;
                                    }
                                    if let Some(player) = &player {
                                        if !LAB_MUTE.load(Ordering::Relaxed) {
                                            // Keep a bounded reserve: never let the queue
                                            // run dry (gap), never oversupply (memory).
                                            while player.pending_ms() > 1_500
                                                && generation == CURRENT_GEN.load(Ordering::Relaxed)
                                            {
                                                tokio::time::sleep(std::time::Duration::from_millis(20)).await;
                                            }
                                            player.append(mono);
                                        }
                                    }
                                }
                                Err(error) => {
                                    eprintln!("[tts] synth error: {error}");
                                    break;
                                }
                            }
                        }
                        SYNTH_ACTIVE.store(false, Ordering::Relaxed);
                    }
                    Command::End(generation) => {
                        if generation == CURRENT_GEN.load(Ordering::Relaxed) {
                            SYNTH_ACTIVE.store(false, Ordering::Relaxed);
                        }
                    }
                    Command::Stop => {
                        SYNTH_ACTIVE.store(false, Ordering::Relaxed);
                    }
                    Command::SetVoice(name) => {
                        if let Err(error) = tts.set_voice(&name).await {
                            eprintln!("[tts] voice switch failed: {error}");
                        }
                    }
                    Command::SetReference(path) => {
                        match tts.set_prompt_audio(&path).await {
                            Ok(()) => {
                                eprintln!("[tts] reference switched to {path}");
                                let _ = tts.synth("你好。").await;
                            }
                            Err(error) => eprintln!("[tts] reference switch failed: {error}"),
                        }
                    }
                    Command::SetSource(source) => {
                        let result = if let Some(preset) = source.strip_prefix("preset:") {
                            tts.set_voice(preset).await
                        } else if let Some(reference) = crate::find_voice_reference() {
                            tts.set_prompt_audio(&reference).await
                        } else {
                            Err(moss_tts_nano::TtsError::Config("未找到音色样本".into()))
                        };
                        match result {
                            Ok(()) => { let _ = tts.synth("你好。").await; }
                            Err(error) => eprintln!("[tts] source switch failed: {error}"),
                        }
                    }
                    Command::Render(text, path, reply) => {
                        let mut stream = tts.synth_stream(&text);
                        let mut interleaved: Vec<f32> = Vec::new();
                        let mut error: Option<String> = None;
                        while let Some(chunk) = stream.next().await {
                            match chunk {
                                Ok(samples) => interleaved.extend_from_slice(&samples),
                                Err(failure) => {
                                    error = Some(failure.to_string());
                                    break;
                                }
                            }
                        }
                        let result = if let Some(error) = error {
                            Err(format!("TTS 合成失败：{error}"))
                        } else if interleaved.is_empty() {
                            Err("TTS 没有返回音频".into())
                        } else {
                            let peak = interleaved.iter().fold(0.0f32, |acc, s| acc.max(s.abs()));
                            write_wav_stereo_16(&path, &interleaved, 48_000, 2).map(|()| RenderInfo {
                                path: path.display().to_string(),
                                ms: (interleaved.len() as u64 / 2 * 1000) / 48_000,
                                sample_rate: 48_000,
                                channels: 2,
                                peak,
                            })
                        };
                        let _ = reply.send(result);
                    }
                }
            }
        });
    });
    ready_rx
        .recv_timeout(Duration::from_secs(120))
        .map_err(|_| "TTS 初始化超时".to_string())??;
    Ok(command_tx)
}

fn find_dir(name: &str, marker: &str) -> Option<std::path::PathBuf> {
    let marker = format!("{name}/{marker}");
    crate::find_model(&marker).and_then(|path| path.parent().map(|p| p.to_path_buf()))
}

pub(crate) fn warmup() -> Result<(), String> {
    engine().map(|_| ())
}

pub(crate) fn is_ready() -> bool {
    READY.load(Ordering::Relaxed)
}

pub(crate) fn first_packet_ms() -> u64 {
    LAST_FIRST_PACKET_MS.load(Ordering::Relaxed)
}

pub(crate) fn start_stream() -> Result<u64, String> {
    engine()?;
    if !lab_muted() {
        if let Ok(player) = crate::audio::player() {
            player.clear();
        }
    }
    let generation = CURRENT_GEN.fetch_add(1, Ordering::Relaxed) + 1;
    Ok(generation)
}

pub(crate) fn push_stream(generation: u64, text: &str) -> Result<(), String> {
    let sender = engine()?;
    sender
        .send(Command::Segment(generation, text.to_string()))
        .map_err(|e| e.to_string())
}

pub(crate) fn finish_stream(generation: u64) {
    if let Ok(sender) = engine() {
        let _ = sender.send(Command::End(generation));
    }
}

pub(crate) fn speak(text: &str) -> Result<u64, String> {
    let sender = engine()?;
    if !lab_muted() {
        if let Ok(player) = crate::audio::player() {
            player.clear();
        }
    }
    let generation = CURRENT_GEN.fetch_add(1, Ordering::Relaxed) + 1;
    sender
        .send(Command::Speak(generation, text.to_string()))
        .map_err(|e| e.to_string())?;
    Ok(generation)
}

pub(crate) fn set_voice(name: &str) -> Result<(), String> {
    let sender = engine()?;
    sender
        .send(Command::SetVoice(name.to_string()))
        .map_err(|e| e.to_string())
}

pub(crate) fn set_reference(path: &str) -> Result<(), String> {
    let sender = engine()?;
    sender
        .send(Command::SetReference(path.to_string()))
        .map_err(|e| e.to_string())
}

pub(crate) fn set_source(source: &str) -> Result<(), String> {
    let sender = engine()?;
    sender
        .send(Command::SetSource(source.to_string()))
        .map_err(|e| e.to_string())
}

pub(crate) fn reference_path() -> String {
    crate::find_voice_reference()
        .map(|path| path.display().to_string())
        .unwrap_or_default()
}

pub(crate) fn interrupt() -> Option<String> {
    CURRENT_GEN.fetch_add(1, Ordering::Relaxed);
    SYNTH_ACTIVE.store(false, Ordering::Relaxed);
    if let Ok(player) = crate::audio::player() {
        player.stop();
    }
    let last = LAST_SEGMENT.lock().unwrap_or_else(|p| p.into_inner()).clone();
    if last.trim().is_empty() {
        None
    } else {
        Some(last)
    }
}

pub(crate) fn stop() {
    let _ = interrupt();
    if let Ok(sender) = engine() {
        let _ = sender.send(Command::Stop);
    }
}

pub(crate) fn is_speaking() -> bool {
    SYNTH_ACTIVE.load(Ordering::Relaxed)
        || crate::audio::player().map(|p| p.is_speaking()).unwrap_or(false)
}

pub(crate) fn wait_until_idle(timeout: Duration) -> bool {
    let started = Instant::now();
    while started.elapsed() < timeout {
        if !is_speaking() {
            return true;
        }
        thread::sleep(Duration::from_millis(40));
    }
    false
}

/// 无扬声器的离线合成：把文本渲染成 48k 双声道 WAV，供语音自测使用。
pub(crate) fn render_to_wav(text: &str, path: &std::path::Path) -> Result<RenderInfo, String> {
    let sender = engine()?;
    let (reply_tx, reply_rx) = mpsc::channel();
    sender
        .send(Command::Render(text.to_string(), path.to_path_buf(), reply_tx))
        .map_err(|e| e.to_string())?;
    reply_rx
        .recv_timeout(Duration::from_secs(120))
        .map_err(|_| "TTS 渲染超时".to_string())?
}

fn write_wav_stereo_16(
    path: &std::path::Path,
    interleaved: &[f32],
    rate: u32,
    channels: u16,
) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let data_len = interleaved.len() * 2;
    let mut bytes = Vec::with_capacity(44 + data_len);
    bytes.extend_from_slice(b"RIFF");
    bytes.extend_from_slice(&((36 + data_len) as u32).to_le_bytes());
    bytes.extend_from_slice(b"WAVEfmt ");
    bytes.extend_from_slice(&16u32.to_le_bytes());
    bytes.extend_from_slice(&1u16.to_le_bytes());
    bytes.extend_from_slice(&channels.to_le_bytes());
    bytes.extend_from_slice(&rate.to_le_bytes());
    bytes.extend_from_slice(&(rate * channels as u32 * 2).to_le_bytes());
    bytes.extend_from_slice(&(channels * 2).to_le_bytes());
    bytes.extend_from_slice(&16u16.to_le_bytes());
    bytes.extend_from_slice(b"data");
    bytes.extend_from_slice(&(data_len as u32).to_le_bytes());
    for sample in interleaved {
        let value = (sample.clamp(-1.0, 1.0) * 32767.0) as i16;
        bytes.extend_from_slice(&value.to_le_bytes());
    }
    std::fs::write(path, bytes).map_err(|e| e.to_string())
}

pub(crate) fn play_sound(name: &str) -> Result<(), String> {
    let path = crate::find_model(&format!("sounds/{name}.wav"))
        .or_else(|| crate::find_model(&format!("{name}.wav")))
        .ok_or_else(|| format!("提示音缺失：{name}"))?;
    let samples = load_wav_mono_16k(&path)?;
    let mut at_48k = Vec::with_capacity(samples.len() * 3);
    for index in 0..(samples.len() * 3) {
        let source = index as f64 / 3.0;
        let left = source.floor() as usize;
        let fraction = (source - left as f64) as f32;
        at_48k.push(
            samples.get(left).copied().unwrap_or(0.0) * (1.0 - fraction)
                + samples.get(left + 1).copied().unwrap_or(0.0) * fraction,
        );
    }
    crate::audio::player()?.play(at_48k);
    Ok(())
}

pub(crate) fn load_wav_mono_16k(path: &std::path::Path) -> Result<Vec<f32>, String> {
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    if bytes.len() < 44 || &bytes[..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return Err("提示音不是 WAV 文件".into());
    }
    let mut at = 12usize;
    let mut channels = 1u16;
    let mut rate = 16_000u32;
    let mut bits = 16u16;
    let mut data: Option<&[u8]> = None;
    while at + 8 <= bytes.len() {
        let id = &bytes[at..at + 4];
        let size = u32::from_le_bytes([bytes[at + 4], bytes[at + 5], bytes[at + 6], bytes[at + 7]]) as usize;
        let body = bytes.get(at + 8..at + 8 + size).unwrap_or(&[]);
        if id == b"fmt " && body.len() >= 16 {
            channels = u16::from_le_bytes([body[2], body[3]]).max(1);
            rate = u32::from_le_bytes([body[4], body[5], body[6], body[7]]).max(1);
            bits = u16::from_le_bytes([body[14], body[15]]);
        } else if id == b"data" {
            data = Some(body);
        }
        at += 8 + size + (size & 1);
    }
    let data = data.ok_or("WAV 缺少音频数据")?;
    let mut mono = Vec::new();
    if bits == 16 {
        for frame in data.chunks_exact((channels as usize) * 2) {
            let sum: f32 = frame
                .chunks_exact(2)
                .map(|s| i16::from_le_bytes([s[0], s[1]]) as f32 / 32768.0)
                .sum();
            mono.push(sum / channels as f32);
        }
    } else if bits == 8 {
        for frame in data.chunks_exact(channels as usize) {
            let sum: f32 = frame.iter().map(|v| (*v as f32 - 128.0) / 128.0).sum();
            mono.push(sum / channels as f32);
        }
    } else {
        return Err(format!("不支持的 WAV 位深：{bits}"));
    }
    if rate == 16_000 {
        Ok(mono)
    } else {
        let ratio = rate as f64 / 16_000.0;
        let output_len = ((mono.len() as f64 / ratio).ceil() as usize).max(1);
        let mut output = Vec::with_capacity(output_len);
        for index in 0..output_len {
            let source = index as f64 * ratio;
            let left = source.floor() as usize;
            let fraction = (source - left as f64) as f32;
            output.push(
                mono.get(left).copied().unwrap_or(0.0) * (1.0 - fraction)
                    + mono.get(left + 1).copied().unwrap_or(0.0) * fraction,
            );
        }
        Ok(output)
    }
}
