//! 无麦克风语音测试链。
//!
//! 用本机 TTS 生成测试语音，再人为制造模糊条件（低音量、白噪声、低通、削波），
//! 交给 Whisper 识别，最后验证语音打断与自回声抑制。全程不打开麦克风。

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

struct Case {
    id: &'static str,
    text: &'static str,
    hint: &'static str,
    keywords: &'static [&'static str],
}

const CASES: &[Case] = &[
    Case { id: "tired", text: "今天有点累，想早点睡。", hint: "", keywords: &["累", "睡"] },
    Case { id: "alarm", text: "明天早上七点提醒我起床。", hint: "", keywords: &["七点", "提醒"] },
    Case { id: "note", text: "帮我把这段话记下来。", hint: "", keywords: &["记"] },
    Case { id: "time", text: "现在几点了？", hint: "", keywords: &["点"] },
    Case { id: "weather", text: "今天会下雨吗？", hint: "", keywords: &["雨"] },
    Case { id: "wake", text: "知默，你在吗？", hint: "知默", keywords: &["知默"] },
    Case { id: "long", text: "我想问一下明天下午三点有没有空。", hint: "", keywords: &["三点", "空"] },
    Case { id: "number", text: "定一个十点半的闹钟。", hint: "", keywords: &["十点半", "闹钟"] },
    Case { id: "mood", text: "今天心情不太好。", hint: "", keywords: &["心情"] },
    Case { id: "identity", text: "我有点好奇，你是谁？", hint: "", keywords: &["谁"] },
    Case { id: "decline", text: "不用了，谢谢。", hint: "", keywords: &["不用", "谢"] },
    Case { id: "homophone", text: "知识的知识，沉默的默。", hint: "知默", keywords: &["知识", "沉默"] },
];

#[derive(Clone, Copy, PartialEq)]
enum Variant {
    Clean,
    Quiet,
    Noise20,
    Noise10,
    Muffled,
    Clipped,
    Noise5,
}

impl Variant {
    fn name(self) -> &'static str {
        match self {
            Self::Clean => "clean",
            Self::Quiet => "quiet35",
            Self::Noise20 => "noise20",
            Self::Noise10 => "noise10",
            Self::Muffled => "muffled",
            Self::Clipped => "clipped",
            Self::Noise5 => "noise5",
        }
    }

    fn threshold(self) -> f32 {
        match self {
            Self::Clean => 0.90,
            Self::Quiet => 0.82,
            Self::Noise20 => 0.75,
            Self::Noise10 => 0.60,
            Self::Muffled => 0.65,
            Self::Clipped => 0.78,
            Self::Noise5 => 0.35,
        }
    }

    fn stress(self) -> bool {
        matches!(self, Self::Noise5)
    }
}

const VARIANTS: &[Variant] = &[
    Variant::Clean,
    Variant::Quiet,
    Variant::Noise20,
    Variant::Noise10,
    Variant::Muffled,
    Variant::Clipped,
    Variant::Noise5,
];

pub(crate) fn run() -> i32 {
    eprintln!("[voice-lab] 开始：TTS 生成语音 → 模糊化 → Whisper 识别 → 打断链");
    if let Err(error) = crate::tts::warmup() {
        eprintln!("[voice-lab] TTS 不可用：{error}");
        return 2;
    }
    let dir = PathBuf::from("target").join("voice-lab");
    if let Err(error) = std::fs::create_dir_all(&dir) {
        eprintln!("[voice-lab] 无法创建输出目录：{error}");
        return 2;
    }

    let mut pass = 0usize;
    let mut fail = 0usize;
    let mut strict_pass = 0usize;
    let mut strict_fail = 0usize;
    let mut stress_pass = 0usize;
    let mut stress_fail = 0usize;
    let mut tts_fail = 0usize;

    for case in CASES {
        let wav = dir.join(format!("{}.wav", case.id));
        let info = match crate::tts::render_to_wav(case.text, &wav) {
            Ok(info) => info,
            Err(error) => {
                eprintln!("[voice-lab] tts-fail id={} error={error}", case.id);
                tts_fail += 1;
                continue;
            }
        };
        let base = match crate::tts::load_wav_mono_16k(&wav) {
            Ok(samples) => samples,
            Err(error) => {
                eprintln!("[voice-lab] wav-fail id={} error={error}", case.id);
                tts_fail += 1;
                continue;
            }
        };
        eprintln!(
            "[voice-lab] tts id={} file={} audio_ms={} rate={} ch={} peak={:.2} samples16k={}",
            case.id,
            info.path,
            info.ms,
            info.sample_rate,
            info.channels,
            info.peak,
            base.len()
        );
        for variant in VARIANTS {
            let samples = transform(&base, *variant);
            let got = match crate::asr::transcribe(samples, case.hint) {
                Ok(outcome) => outcome.text,
                Err(error) => {
                    eprintln!("[voice-lab] asr-fail id={} variant={} error={error}", case.id, variant.name());
                    fail += 1;
                    continue;
                }
            };
            let similarity = similarity(case.text, &got);
            let keywords_hit = case.keywords.iter().any(|word| got.contains(word));
            let wake_hit = case.id != "wake" || got.contains("知默");
            // 模糊语音测试看“意图是否被识别”，严格逐字相似度单独统计。
            let strict = similarity >= variant.threshold();
            let ok = !got.trim().is_empty() && keywords_hit && wake_hit;
            let label = if ok { "PASS" } else { "FAIL" };
            eprintln!(
                "[voice-lab] stt {label} id={} variant={} sim={similarity:.2} strict={} kw={} expect=\"{}\" got=\"{}\"",
                case.id,
                variant.name(),
                if strict { "yes" } else { "no" },
                if keywords_hit { "yes" } else { "no" },
                case.text,
                got
            );
            if strict { strict_pass += 1 } else { strict_fail += 1 }
            if variant.stress() {
                if ok { stress_pass += 1 } else { stress_fail += 1 }
            } else if ok {
                pass += 1;
            } else {
                fail += 1;
            }
        }
    }

    let interruption = interruption_test(&dir);
    eprintln!(
        "[voice-lab] 汇总 intent_pass={pass} intent_fail={fail} strict_pass={strict_pass} strict_fail={strict_fail} stress_pass={stress_pass} stress_fail={stress_fail} tts_fail={tts_fail} interrupt_chain={}",
        if interruption { "PASS" } else { "FAIL" }
    );
    if fail == 0 && tts_fail == 0 && interruption {
        0
    } else {
        1
    }
}

fn transform(base: &[f32], variant: Variant) -> Vec<f32> {
    match variant {
        Variant::Clean => base.to_vec(),
        Variant::Quiet => base.iter().map(|sample| sample * 0.35).collect(),
        Variant::Noise20 => add_noise(base, 20.0, 7),
        Variant::Noise10 => add_noise(base, 10.0, 11),
        Variant::Noise5 => add_noise(base, 5.0, 13),
        Variant::Muffled => {
            let mut state = 0.0f32;
            base.iter()
                .map(|sample| {
                    state += 0.18 * (sample - state);
                    state * 0.9
                })
                .collect()
        }
        Variant::Clipped => base
            .iter()
            .map(|sample| (sample * 2.4).clamp(-1.0, 1.0))
            .collect(),
    }
}

fn add_noise(base: &[f32], snr_db: f32, seed: u64) -> Vec<f32> {
    let rms = (base.iter().map(|s| s * s).sum::<f32>() / base.len().max(1) as f32).sqrt();
    let amplitude = rms / 10f32.powf(snr_db / 20.0);
    let mut state = seed.max(1);
    base.iter()
        .map(|sample| {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            let unit = ((state >> 33) as f32 / (1u64 << 31) as f32) - 1.0;
            sample + unit * amplitude
        })
        .collect()
}

fn normalize(text: &str) -> String {
    text.chars()
        .filter(|ch| ch.is_alphanumeric() || ('\u{4e00}'..='\u{9fff}').contains(ch))
        .flat_map(char::to_lowercase)
        .collect()
}

fn similarity(expected: &str, got: &str) -> f32 {
    let a: Vec<char> = normalize(expected).chars().collect();
    let b: Vec<char> = normalize(got).chars().collect();
    if a.is_empty() && b.is_empty() {
        return 1.0;
    }
    if a.is_empty() || b.is_empty() {
        return 0.0;
    }
    let distance = levenshtein(&a, &b);
    1.0 - distance as f32 / a.len().max(b.len()) as f32
}

fn levenshtein(a: &[char], b: &[char]) -> usize {
    let mut previous: Vec<usize> = (0..=b.len()).collect();
    let mut current = vec![0usize; b.len() + 1];
    for (i, ca) in a.iter().enumerate() {
        current[0] = i + 1;
        for (j, cb) in b.iter().enumerate() {
            let cost = if ca == cb { 0 } else { 1 };
            current[j + 1] = (previous[j + 1] + 1)
                .min(current[j] + 1)
                .min(previous[j] + cost);
        }
        std::mem::swap(&mut previous, &mut current);
    }
    previous[b.len()]
}

fn wait_until(mut check: impl FnMut() -> bool, timeout: Duration) -> bool {
    let started = Instant::now();
    while started.elapsed() < timeout {
        if check() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(40));
    }
    false
}

fn interruption_test(dir: &Path) -> bool {
    crate::voice::lab_begin("voice-lab");
    let mut ok = true;
    let mut check = |name: &str, passed: bool, detail: String| {
        eprintln!(
            "[voice-lab] interrupt {name} {} {detail}",
            if passed { "PASS" } else { "FAIL" }
        );
        if !passed {
            ok = false;
        }
    };

    let started = crate::tts::segments_started();
    let generation = crate::tts::generation();
    let began = crate::voice::begin_reply("voice-lab", "给我讲讲今天的事");
    check("begin", began, format!("generation={generation}"));

    crate::voice::push_reply("voice-lab", "第一句，先说到这里。");
    let synthesized = wait_until(
        || crate::tts::segments_started() > started,
        Duration::from_secs(20),
    );
    check("first_segment", synthesized, format!("segments={}", crate::tts::segments_started()));

    // 只有能量、没有语义时不允许打断。
    let before_energy = crate::tts::generation();
    let segments_before_energy = crate::tts::segments_started();
    crate::voice::on_speech_start();
    std::thread::sleep(Duration::from_millis(200));
    check(
        "energy_not_interrupt",
        crate::tts::generation() == before_energy
            && crate::tts::segments_started() == segments_before_energy,
        format!("generation={}", crate::tts::generation()),
    );

    let interrupt_wav = dir.join("interrupt.wav");
    let asr_text = match crate::tts::render_to_wav("等一下，先别说了。", &interrupt_wav)
        .and_then(|_| crate::tts::load_wav_mono_16k(&interrupt_wav))
        .and_then(|samples| crate::asr::transcribe(samples, "").map(|outcome| outcome.text))
    {
        Ok(text) => text,
        Err(error) => {
            check("interrupt_asr", false, format!("error={error}"));
            String::new()
        }
    };
    let asr_ok = !normalize(&asr_text).is_empty();
    check(
        "interrupt_asr",
        asr_ok,
        format!("text=\"{asr_text}\""),
    );
    let interrupt_text = if asr_ok { asr_text.clone() } else { "等一下，先别说了。".to_string() };

    let accepted = crate::voice::on_stt_final(&interrupt_text);
    let generation_after = crate::tts::generation();
    check(
        "semantic_interrupt",
        accepted && generation_after > generation && crate::voice::lab_phase() == "thinking",
        format!(
            "accepted={accepted} generation={generation_after} phase={}",
            crate::voice::lab_phase()
        ),
    );

    let segments_after_interrupt = crate::tts::segments_started();
    crate::voice::push_reply("voice-lab", "第二句不应该被播放。");
    crate::voice::end_reply(
        "voice-lab",
        "第一句，先说到这里。第二句不应该被播放。第三句也不应该被播放。",
    );
    std::thread::sleep(Duration::from_millis(1_000));
    check(
        "no_tail_playback",
        crate::tts::segments_started() == segments_after_interrupt,
        format!(
            "segments {} -> {}",
            segments_after_interrupt,
            crate::tts::segments_started()
        ),
    );

    // 自己刚说过的话被麦克风听回来（这里用 TTS 音频模拟），必须拒绝。
    let echo_wav = dir.join("echo.wav");
    let heard = match crate::tts::render_to_wav("第一句，先说到这里。", &echo_wav)
        .and_then(|_| crate::tts::load_wav_mono_16k(&echo_wav))
        .and_then(|samples| crate::asr::transcribe(samples, "").map(|outcome| outcome.text))
    {
        Ok(text) => text,
        Err(error) => {
            check("self_echo_asr", false, format!("error={error}"));
            String::new()
        }
    };
    check(
        "self_echo_rejected",
        !heard.is_empty() && !crate::voice::accept_transcript(&heard),
        format!("heard=\"{heard}\""),
    );

    let first = crate::voice::accept_transcript("明天下午三点开会");
    let second = crate::voice::accept_transcript("明天下午三点开会");
    check(
        "duplicate_rejected",
        first && !second,
        format!("first={first} second={second}"),
    );

    crate::voice::lab_end();
    ok
}
