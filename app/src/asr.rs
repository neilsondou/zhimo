//! Small local speech recognizer. Whisper runs in one dedicated thread so the
//! microphone callback never blocks on inference.

use std::sync::mpsc::{self, Sender};
use std::thread;

use whisper_rs::{FullParams, SamplingStrategy, WhisperContext, WhisperContextParameters};

pub(crate) struct Request {
    pub samples: Vec<f32>,
    pub hint: String,
    pub reply: Sender<Outcome>,
}

#[derive(Debug)]
pub(crate) struct Outcome {
    pub text: String,
    pub no_speech: f32,
}

fn model_path() -> Result<std::path::PathBuf, String> {
    ["whisper-small/ggml-small.bin", "ggml-small.bin", "ggml-tiny.bin", "whisper-tiny.bin"]
        .iter()
        .find_map(|name| crate::find_model(name))
        .ok_or_else(|| "未找到 Whisper 模型".into())
}

static SENDER: std::sync::OnceLock<Result<Sender<Request>, String>> = std::sync::OnceLock::new();

fn empty(reply: Sender<Outcome>) {
    let _ = reply.send(Outcome { text: String::new(), no_speech: 1.0 });
}

fn worker(receiver: mpsc::Receiver<Request>) {
    let path = match model_path() {
        Ok(path) => path,
        Err(error) => {
            eprintln!("[asr] {error}");
            return;
        }
    };
    eprintln!("[asr] whisper gpu={}", cfg!(feature = "cuda"));
    let context = match WhisperContext::new_with_params(&path, WhisperContextParameters::default()) {
        Ok(value) => value,
        Err(error) => {
            eprintln!("[asr] load error: {error}");
            return;
        }
    };
    let mut state = match context.create_state() {
        Ok(value) => value,
        Err(error) => {
            eprintln!("[asr] state error: {error}");
            return;
        }
    };
    while let Ok(request) = receiver.recv() {
        if request.samples.len() < 4_800 {
            empty(request.reply);
            continue;
        }
        let mut samples = request.samples;
        let rms = (samples.iter().map(|sample| sample * sample).sum::<f32>() / samples.len() as f32).sqrt();
        if rms < 0.0055 {
            empty(request.reply);
            continue;
        }
        // Whisper is trained on roughly unit-level speech; lift quiet input.
        let peak = samples.iter().fold(0.0f32, |acc, s| acc.max(s.abs()));
        if peak > 0.0 && peak < 0.7 {
            let gain = (0.7 / peak).min(4.0);
            for sample in samples.iter_mut() {
                *sample = (*sample * gain).clamp(-1.0, 1.0);
            }
        }
        let mut params = FullParams::new(SamplingStrategy::BeamSearch {
            beam_size: 5,
            patience: -1.0,
        });
        params.set_language(Some("zh"));
        params.set_translate(false);
        params.set_no_context(true);
        params.set_suppress_blank(true);
        params.set_suppress_nst(true);
        params.set_no_speech_thold(0.6);
        params.set_temperature(0.0);
        params.set_temperature_inc(0.0);
        params.set_entropy_thold(2.6);
        params.set_logprob_thold(-1.2);
        // Bias the decoder toward the expected vocabulary. For wake-word listening
        // the hint is the wake word itself, which is what makes "知默" recognisable
        // instead of being decoded as an unrelated homophone.
        let prompt = if request.hint.trim().is_empty() {
            "以下是普通话简体中文口语对话。".to_string()
        } else {
            format!("{}。以下是普通话简体中文口语对话。", request.hint.trim())
        };
        params.set_initial_prompt(&prompt);
        params.set_n_threads(4);
        params.set_print_special(false);
        params.set_print_progress(false);
        params.set_print_realtime(false);
        params.set_print_timestamps(false);
        let mut no_speech = 0.0f32;
        let text = if state.full(params, &samples).is_ok() {
            let mut text = String::new();
            let mut speech = 0.0f32;
            for segment in state.as_iter() {
                // Whisper invents phrases on silence/noise. Its own no-speech
                // probability is the most reliable guard against that.
                speech = speech.max(segment.no_speech_probability());
                if let Ok(value) = segment.to_str() {
                    text.push_str(value);
                }
            }
            no_speech = speech;
            text.split_whitespace().collect::<Vec<_>>().join(" ")
        } else {
            String::new()
        };
        let text = zhconv::zhconv(&text, zhconv::Variant::ZhCN);
        let text = text
            .chars()
            .filter(|ch| !matches!(ch, '♪' | '♫' | '#'))
            .collect::<String>();
        let text = text.trim().to_string();
        if no_speech > 0.55 {
            empty(request.reply);
            continue;
        }
        if is_boilerplate(&text) {
            empty(request.reply);
            continue;
        }
        let _ = request.reply.send(Outcome { text, no_speech });
    }
}

/// Phrases Whisper hallucinates on background noise, music and our own prompts.
/// These are not something a user says into this app.
pub(crate) fn is_boilerplate(text: &str) -> bool {
    if text.chars().count() < 2 {
        return true;
    }
    const MARKERS: &[&str] = &[
        "点赞",
        "订阅",
        "转发",
        "观看",
        "打赏",
        "字幕",
        "谢谢大家",
        "谢谢观看",
        "感谢收看",
        "感谢观看",
        "请关注",
        "关注我",
        "下期再见",
        "请不吝",
        "优优独播",
        "中文字幕",
        "由amara",
        "amara.org",
        "subtitle",
        "subscribe",
        "thanks for watching",
        "快手",
        "抖音",
        "哔哩",
    ];
    let lower = text.to_lowercase();
    if MARKERS.iter().any(|marker| lower.contains(marker)) {
        return true;
    }
    // Endless repetition of one short phrase is a decode loop, not speech.
    let chars: Vec<char> = text.chars().collect();
    for len in 2..=6usize {
        if chars.len() < len * 3 {
            break;
        }
        let tail = &chars[chars.len() - len..];
        let mut repeats = 1;
        let mut end = chars.len() - len;
        while end >= len && &chars[end - len..end] == tail {
            repeats += 1;
            end -= len;
            if repeats >= 3 {
                return true;
            }
        }
    }
    false
}

/// Guards the *assistant's own* sentences before they reach TTS: if the model
/// drifts into livestream/subtitle filler, that sentence is not spoken.
pub(crate) fn looks_like_caption(segment: &str) -> bool {
    is_boilerplate(segment)
}

#[cfg(test)]
mod tests {
    use super::is_boilerplate;

    #[test]
    fn rejects_video_boilerplate() {
        assert!(is_boilerplate("谢谢观看,请点赞,订阅,转发,转发,转发,转发。"));
        assert!(is_boilerplate("订阅转发"));
        assert!(is_boilerplate("好的好的好的"));
    }

    #[test]
    fn keeps_real_speech() {
        assert!(!is_boilerplate("今天下午三点开会"));
        assert!(!is_boilerplate("帮我把这段话翻译成英文"));
    }
}

fn sender() -> Result<Sender<Request>, String> {
    SENDER
        .get_or_init(|| {
            let (tx, rx) = mpsc::channel();
            thread::spawn(move || worker(rx));
            Ok(tx)
        })
        .as_ref()
        .map(Clone::clone)
        .map_err(Clone::clone)
}

pub(crate) fn transcribe(samples: Vec<f32>, hint: &str) -> Result<Outcome, String> {
    let (reply_tx, reply_rx) = mpsc::channel();
    sender()?
        .send(Request { samples, hint: hint.to_string(), reply: reply_tx })
        .map_err(|e| e.to_string())?;
    reply_rx.recv().map_err(|e| e.to_string())
}
