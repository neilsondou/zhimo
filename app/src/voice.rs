use std::collections::HashSet;
use std::sync::atomic::{AtomicI64, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};
use std::thread;
use std::time::Duration;

use tauri::{AppHandle, Emitter};

use crate::events::{SoundEvent, VoiceStateEvent};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Phase {
    Off,
    Loading,
    Greeting,
    Listening,
    Thinking,
    Speaking,
}

impl Phase {
    fn as_str(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Loading => "loading",
            Self::Greeting => "greeting",
            Self::Listening => "listening",
            Self::Thinking => "thinking",
            Self::Speaking => "speaking",
        }
    }
}

struct Runtime {
    active: bool,
    phase: Phase,
    session_id: String,
    loading: bool,
    greeted: HashSet<String>,
    interrupted: bool,
    reply_stream: Option<ReplyStream>,
}

struct ReplyStream {
    generation: u64,
    buffer: String,
}

static RUNTIME: Mutex<Option<Runtime>> = Mutex::new(None);
static APP: OnceLock<AppHandle> = OnceLock::new();
static LAST_REPLY: Mutex<String> = Mutex::new(String::new());
static LAST_ACCEPTED: Mutex<Option<Accepted>> = Mutex::new(None);
static WAKE_LOCKOUT: AtomicI64 = AtomicI64::new(0);
static RESUME_GEN: AtomicU64 = AtomicU64::new(1);
static THINKING_INDEX: AtomicUsize = AtomicUsize::new(0);
static LAST_THINKING_MS: AtomicI64 = AtomicI64::new(0);

fn runtime() -> std::sync::MutexGuard<'static, Option<Runtime>> {
    RUNTIME.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

pub(crate) fn app() -> Option<AppHandle> {
    APP.get().cloned()
}

pub(crate) fn set_app(app: AppHandle) {
    let _ = APP.set(app);
}

pub(crate) fn warmup_assets(_app: &AppHandle) -> Result<(), String> {
    crate::tts::warmup()
}

pub(crate) fn emit_state(message: impl Into<String>) {
    let Some(app) = app() else { return };
    let (active, loading, phase, session_id) = {
        let guard = runtime();
        match guard.as_ref() {
            Some(value) => (value.active, value.loading, value.phase, value.session_id.clone()),
            None => (false, false, Phase::Off, String::new()),
        }
    };
    let speaking = phase == Phase::Speaking || phase == Phase::Greeting;
    let listening = active && phase == Phase::Listening;
    let _ = app.emit(
        "voice-state",
        VoiceStateEvent {
            active,
            loading,
            listening,
            speaking,
            phase: phase.as_str().to_string(),
            session_id,
            message: message.into(),
        },
    );
    crate::life_core::voice_phase(phase.as_str());
    if let Some(app) = self::app() {
        let _ = app.emit("orb-state", crate::life_core::orb_event());
    }
}

fn sound(name: &str) {
    if crate::tts::lab_muted() {
        return;
    }
    let Some(app) = app() else { return };
    let _ = app.emit("sound", SoundEvent { name: name.into() });
    let _ = crate::tts::play_sound(name);
}

/// 无麦克风语音自测：建立会话状态，不启动麦克风和 Tauri 窗口。
pub(crate) fn lab_begin(session_id: &str) {
    crate::tts::set_lab_mute(true);
    *LAST_REPLY.lock().unwrap_or_else(|p| p.into_inner()) = String::new();
    *LAST_ACCEPTED.lock().unwrap_or_else(|p| p.into_inner()) = None;
    let mut guard = runtime();
    let state = guard.get_or_insert(Runtime {
        active: false,
        phase: Phase::Off,
        session_id: String::new(),
        loading: false,
        greeted: HashSet::new(),
        interrupted: false,
        reply_stream: None,
    });
    state.active = true;
    state.loading = false;
    state.phase = Phase::Listening;
    state.session_id = session_id.to_string();
    state.interrupted = false;
    state.reply_stream = None;
}

pub(crate) fn lab_phase() -> &'static str {
    let guard = runtime();
    guard.as_ref().map(|state| state.phase.as_str()).unwrap_or("off")
}

pub(crate) fn lab_end() {
    crate::tts::stop();
    crate::tts::set_lab_mute(false);
    let mut guard = runtime();
    if let Some(state) = guard.as_mut() {
        state.active = false;
        state.phase = Phase::Off;
        state.reply_stream = None;
    }
}

pub(crate) fn apply_wake_settings() {
    let enabled = crate::prefs::wake_enabled();
    if enabled {
        if crate::mic::mode() == crate::mic::MODE_WAKE {
            return;
        }
        if crate::mic::mode() == crate::mic::MODE_VOICE {
            return;
        }
        if let Some(app) = app() {
            let _ = crate::mic::start(app, crate::mic::MODE_WAKE);
        }
    } else if crate::mic::mode() == crate::mic::MODE_WAKE {
        crate::mic::stop();
    }
}

/// Called from the wake-word listening pass with a recognised sentence.
pub(crate) fn on_wake_heard(app_handle: &AppHandle, text: &str) {
    let now = crate::now_ms();
    if now.saturating_sub(WAKE_LOCKOUT.load(Ordering::Relaxed)) < 8_000 {
        return;
    }
    if active_session().is_some() {
        return;
    }
    let word = crate::prefs::wake_word();
    let heard: String = text
        .chars()
        .filter(|ch| ch.is_alphanumeric() || ('\u{4e00}'..='\u{9fff}').contains(ch))
        .collect();
    if heard.is_empty() {
        return;
    }
    let matched = wakes(&heard, &word) || wakes(&heard, "知默");
    if !matched {
        return;
    }
    WAKE_LOCKOUT.store(now, Ordering::Relaxed);
    let session = crate::db()
        .ok()
        .and_then(|guard| {
            let conn = guard.as_ref()?;
            conn.query_row("SELECT id FROM sessions WHERE id = 'home'", [], |r| r.get::<_, String>(0)).ok()
        })
        .unwrap_or_else(|| "home".to_string());
    let _ = app_handle.emit("wake-word", serde_json::json!({ "sessionId": session }));
    let handle = app_handle.clone();
    thread::spawn(move || {
        let _ = voice_start(handle, session, true);
    });
}

/// Wake-word matcher.
///
/// Whisper rarely returns the wake word verbatim: it may add punctuation, insert
/// "你好"/"嘿", or phonetically confuse similar characters (知默/知莫/资墨/智默).
/// Rules, from strict to loose:
/// 1. direct containment;
/// 2. any 2-character window of the wake word appears (covers partial capture);
/// 3. fuzzy edit distance <= 1 on a same-length window (covers homophones);
/// 4. single shared character only when the wake word is 2 characters and the
///    whole utterance is short enough that it cannot be a normal sentence.
fn wakes(heard: &str, word: &str) -> bool {
    let word: Vec<char> = word.chars().collect();
    if word.is_empty() {
        return false;
    }
    if heard.contains(&word.iter().collect::<String>()) {
        return true;
    }
    let heard_chars: Vec<char> = heard.chars().collect();
    // Long utterances are normal speech; the wake word is said on its own.
    if heard_chars.len() > 10 {
        return false;
    }
    // Explicit short aliases users actually say.
    for alias in ["小默", "默"] {
        if alias.chars().count() >= 2 && heard.contains(alias) {
            return true;
        }
    }
    if word.len() < 2 {
        return false;
    }
    // Every character must be in that character's homophone group. This accepts
    // 芝墨/知莫/智默 but rejects 知道 (道 is not a "默" homophone).
    for start in 0..=heard_chars.len().saturating_sub(word.len()) {
        let candidate = &heard_chars[start..start + word.len()];
        let all_homophones = candidate
            .iter()
            .zip(word.iter())
            .all(|(heard_ch, word_ch)| homophone(*heard_ch, *word_ch));
        if all_homophones {
            return true;
        }
    }
    false
}

/// Whether two characters sound alike enough to survive speech-recognition drift.
fn homophone(heard: char, expected: char) -> bool {
    if heard == expected {
        return true;
    }
    const GROUPS: &[&str] = &[
        "知芝智支织只之脂枝肢",
        "默默墨莫末漠沫茉",
        "明名鸣铭命",
        "小小晓筱",
        "念念廿",
        "西西希溪熙惜",
        "嘟嘟督",
        "阿啊嗄",
        "里李理力立丽",
        "诺挪糯",
        "米迷谜蜜密",
    ];
    GROUPS.iter().any(|group| {
        group.contains(heard) && group.contains(expected)
    })
}

pub(crate) fn active_session() -> Option<String> {
    let guard = runtime();
    guard
        .as_ref()
        .filter(|value| value.active)
        .map(|value| value.session_id.clone())
}

pub(crate) fn is_active_for(session_id: &str) -> bool {
    active_session().as_deref() == Some(session_id)
}

pub(crate) fn voice_start(
    app_handle: AppHandle,
    session_id: String,
    greet: bool,
) -> Result<(), String> {
    let _ = set_app(app_handle.clone());
    {
        let mut guard = runtime();
        let state = guard.get_or_insert_with(|| Runtime {
            active: false,
            phase: Phase::Off,
            session_id: String::new(),
            loading: false,
            greeted: HashSet::new(),
            interrupted: false,
            reply_stream: None,
        });
        if state.active && state.session_id == session_id && !state.loading {
            return Ok(());
        }
        crate::mic::stop();
        crate::tts::stop();
        if let Ok(player) = crate::audio::player() {
            player.stop();
        }
        state.active = true;
        state.loading = true;
        state.phase = Phase::Loading;
        state.session_id = session_id.clone();
        state.interrupted = false;
        state.reply_stream = None;
        *LAST_REPLY.lock().unwrap_or_else(|p| p.into_inner()) = String::new();
    }
    emit_state("正在准备和你交流");
    let watch_app = app_handle.clone();
    let watch_session = session_id.clone();
    thread::spawn(move || {
        if let Err(error) = crate::tts::warmup() {
            let mut guard = runtime();
            if let Some(state) = guard.as_mut() {
                state.active = false;
                state.loading = false;
                state.phase = Phase::Off;
            }
            drop(guard);
            emit_state(error);
            return;
        }
        if !is_active_for(&session_id) {
            return;
        }
        // Silent start: no greeting, no chime, no waiting audio. Open the mic and
        // wait quietly for the user to speak.
        if let Err(error) = crate::mic::start(app_handle.clone(), crate::mic::MODE_VOICE) {
            let mut guard = runtime();
            if let Some(state) = guard.as_mut() {
                state.active = false;
                state.loading = false;
                state.phase = Phase::Off;
            }
            drop(guard);
            emit_state(error);
            return;
        }
        {
            let mut guard = runtime();
            if let Some(state) = guard.as_mut() {
                if state.active && state.session_id == session_id {
                    state.loading = false;
                    state.phase = Phase::Listening;
                }
            }
        }
        emit_state("正在聆听");
    });
    // Watchdog: if the mic stream drops while a voice session is live, re-open it
    // so the user is never left with a dead microphone.
    thread::spawn(move || loop {
        thread::sleep(Duration::from_millis(700));
        let live = {
            let guard = runtime();
            guard
                .as_ref()
                .map(|s| s.active && s.session_id == watch_session && s.phase != Phase::Loading)
                .unwrap_or(false)
        };
        if !live {
            return;
        }
        if !crate::mic::is_running() {
            let _ = crate::mic::start(watch_app.clone(), crate::mic::MODE_VOICE);
        }
    });
    Ok(())
}

fn greeting_text() -> String {
    let time = crate::local_tools::context("现在几点今天几号").unwrap_or_default();
    let clock = time
        .split("现在是")
        .nth(1)
        .unwrap_or("")
        .trim()
        .trim_end_matches('。')
        .to_string();
    if clock.is_empty() {
        "你好，我在，准备和你交流。".into()
    } else {
        format!("现在是{clock}，我在，准备和你交流。")
    }
}

pub(crate) fn voice_stop(message: impl Into<String>) {
    crate::mic::stop();
    crate::tts::stop();
    if let Ok(player) = crate::audio::player() {
        player.stop();
    }
    RESUME_GEN.fetch_add(1, Ordering::Relaxed);
    let mut guard = runtime();
    if let Some(state) = guard.as_mut() {
        state.active = false;
        state.loading = false;
        state.phase = Phase::Off;
        state.reply_stream = None;
    }
    drop(guard);
    emit_state(message);
    // Wake-word listening resumes after leaving a conversation, if enabled.
    apply_wake_settings();
}

pub(crate) fn switch_session(session_id: &str) {
    if let Some(current) = active_session() {
        if current != session_id {
            voice_stop("切换会话，语音已停止");
        }
    }
}

pub(crate) fn on_speech_start() {
    // Energy alone is NOT an interrupt: ambient noise must not stop playback.
    // We only interrupt once ASR returns a meaningful sentence (on_stt_final).
    // Here we merely note that the mic opened; playback continues untouched.
}

pub(crate) fn accept_transcript(text: &str) -> bool {
    if active_session().is_none() || is_self_echo(text) {
        return false;
    }
    // A sentence recognised twice within a few seconds is almost always the same
    // utterance segmented twice, or our own playback re-captured by the mic.
    let normalized = normalize(text);
    if normalized.chars().count() < 2 {
        return false;
    }
    let now = crate::now_ms();
    let mut guard = LAST_ACCEPTED.lock().unwrap_or_else(|p| p.into_inner());
    if let Some(previous) = guard.as_ref() {
        if now.saturating_sub(previous.at) < 6_000
            && char_overlap(&normalized, &previous.text) >= 60
        {
            return false;
        }
    }
    *guard = Some(Accepted { text: normalized, at: now });
    true
}

struct Accepted {
    text: String,
    at: i64,
}

fn char_overlap(current: &str, previous: &str) -> usize {
    let chars: Vec<char> = current.chars().collect();
    if chars.is_empty() || previous.is_empty() {
        return 0;
    }
    let hits = chars.iter().filter(|ch| previous.contains(**ch)).count();
    hits * 100 / chars.len()
}

pub(crate) fn on_stt_final(text: &str) -> bool {
    if !accept_transcript(text) {
        return false;
    }
    // A recognised, meaningful sentence is the only thing that counts as an
    // interrupt. Ambient noise never reaches here (ASR yields nothing useful).
    let _ = crate::tts::interrupt();
    sound("chime");
    RESUME_GEN.fetch_add(1, Ordering::Relaxed);
    let active = {
        let mut guard = runtime();
        match guard.as_mut() {
            Some(state) if state.active => {
                state.phase = Phase::Thinking;
                if let Some(reply) = state.reply_stream.as_mut() {
                    reply.buffer.clear();
                }
                state.interrupted = true;
                true
            }
            _ => false,
        }
    };
    if active {
        emit_state("正在理解");
    }
    active
}

pub(crate) fn advisor_waiting() {
    if active_session().is_none() {
        return;
    }
    let mut guard = runtime();
    if let Some(state) = guard.as_mut() {
        state.phase = Phase::Thinking;
    }
    drop(guard);
    let now = crate::now_ms();
    if now.saturating_sub(LAST_THINKING_MS.load(Ordering::Relaxed)) >= 3_000 {
        LAST_THINKING_MS.store(now, Ordering::Relaxed);
        sound("chime");
    }
    emit_state("正在思考");
}

pub(crate) fn begin_reply(session_id: &str, user_text: &str) -> bool {
    let can_stream = streaming_allowed(user_text);
    let generation = if can_stream {
        crate::tts::start_stream().ok()
    } else {
        None
    };
    let active = {
        let mut guard = runtime();
        match guard.as_mut() {
            Some(state) if state.active && state.session_id == session_id => {
                state.phase = Phase::Thinking;
                state.interrupted = false;
                state.reply_stream = generation.map(|generation| ReplyStream {
                    generation,
                    buffer: String::new(),
                });
                true
            }
            _ => false,
        }
    };
    if active {
        emit_state("正在组织回答");
    }
    active && generation.is_some()
}

pub(crate) fn push_reply(session_id: &str, delta: &str) {
    let segments = {
        let mut guard = runtime();
        match guard.as_mut() {
            Some(state) if state.active && state.session_id == session_id => {
                let Some(stream) = state.reply_stream.as_mut() else { return };
                stream.buffer.push_str(delta);
                take_sentences(&mut stream.buffer, false)
                    .into_iter()
                    // Never let livestream/subtitle filler reach the speaker.
                    .filter(|segment| !crate::asr::is_boilerplate(segment))
                    .collect::<Vec<String>>()
            }
            _ => return,
        }
    };
    let generation = {
        let guard = runtime();
        guard
            .as_ref()
            .and_then(|state| state.reply_stream.as_ref().map(|stream| stream.generation))
    };
    if let Some(generation) = generation {
        for segment in segments {
            if crate::tts::push_stream(generation, &segment).is_err() {
                break;
            }
        }
    }
}

pub(crate) fn end_reply(session_id: &str, full_text: &str) {
    *LAST_REPLY.lock().unwrap_or_else(|p| p.into_inner()) = full_text.to_string();
    let (generation, segments, streamed, interrupted) = {
        let mut guard = runtime();
        match guard.as_mut() {
            Some(state) if state.active && state.session_id == session_id => {
                if let Some(mut stream) = state.reply_stream.take() {
                    let segments = take_sentences(&mut stream.buffer, true);
                    (Some(stream.generation), segments, true, state.interrupted)
                } else {
                    (None, Vec::new(), false, state.interrupted)
                }
            }
            _ => return,
        }
    };
    if let Some(generation) = generation {
        // After an interruption the remaining text must never be spoken: the
        // user already took the turn. Only release the stream.
        if !interrupted {
            for segment in segments {
                let _ = crate::tts::push_stream(generation, &segment);
            }
        }
        crate::tts::finish_stream(generation);
        if !interrupted {
            let mut guard = runtime();
            if let Some(state) = guard.as_mut() {
                state.phase = Phase::Speaking;
            }
            drop(guard);
            emit_state("正在回答");
        }
    } else if !streamed && !interrupted {
        if crate::tts::speak(full_text).is_ok() {
            let mut guard = runtime();
            if let Some(state) = guard.as_mut() {
                state.phase = Phase::Speaking;
            }
            drop(guard);
            emit_state("正在回答");
        }
    }
}

fn streaming_allowed(user_text: &str) -> bool {
    ![
        "天气", "下雨", "晴天", "室外", "外面", "光线", "阳光", "亮度", "你好",
        "早安", "午安", "晚安", "早上好", "中午好", "下午好", "午后好", "晚上好",
    ]
    .iter()
    .any(|word| user_text.contains(word))
}

fn take_sentences(buffer: &mut String, force: bool) -> Vec<String> {
    let mut out = Vec::new();
    loop {
        let chars: Vec<char> = buffer.chars().collect();
        if chars.is_empty() {
            break;
        }
        let punctuation = ['。', '！', '？', '!', '?', '；', ';', '\n'];
        let mut cut = None;
        for (index, ch) in chars.iter().enumerate() {
            if punctuation.contains(ch) {
                cut = Some(index + 1);
                break;
            }
            if index >= 24 {
                if let Some(comma) = chars[..=index].iter().rposition(|c| *c == '，' || *c == ',') {
                    cut = Some(comma + 1);
                } else {
                    cut = Some(index + 1);
                }
                break;
            }
        }
        let cut = match cut {
            Some(value) => value,
            None if force && !buffer.trim().is_empty() => chars.len(),
            None => break,
        };
        let segment: String = chars[..cut].iter().collect();
        let rest: String = chars[cut..].iter().collect();
        *buffer = rest;
        let trimmed = segment.trim().to_string();
        if !trimmed.is_empty() {
            out.push(trimmed);
        }
    }
    out
}

fn is_self_echo(text: &str) -> bool {
    let heard = normalize(text);
    if heard.chars().count() < 4 {
        return false;
    }
    let last = normalize(&LAST_REPLY.lock().unwrap_or_else(|p| p.into_inner()).clone());
    if last.is_empty() {
        return false;
    }
    if last.contains(&heard) || heard.contains(&last) {
        return true;
    }
    let mut hits = 0usize;
    let chars: Vec<char> = heard.chars().collect();
    for window in chars.windows(3) {
        let needle: String = window.iter().collect();
        if last.contains(&needle) {
            hits += 1;
        }
    }
    hits * 100 / chars.len().max(1) >= 55
}

fn normalize(text: &str) -> String {
    text.chars()
        .filter(|ch| ch.is_alphanumeric() || ('\u{4e00}'..='\u{9fff}').contains(ch))
        .flat_map(char::to_lowercase)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::{take_sentences, wakes};

    #[test]
    fn splits_sentences_without_losing_text() {
        let mut buffer = "第一句。第二句，还没结束".to_string();
        assert_eq!(take_sentences(&mut buffer, false), vec!["第一句。"]);
        assert_eq!(take_sentences(&mut buffer, true), vec!["第二句，还没结束"]);
    }

    #[test]
    fn wake_word_tolerates_recognizer_drift() {
        assert!(wakes("知默", "知默"));
        assert!(wakes("你好，知默。", "知默"));
        assert!(wakes("知墨", "知默"));
        assert!(wakes("智默同学", "知默"));
        assert!(wakes("小默", "知默"));
        assert!(wakes("芝墨", "知默"));
        assert!(wakes("知莫在吗", "知默"));
    }

    #[test]
    fn wake_word_ignores_normal_speech() {
        assert!(!wakes("今天下午三点开会", "知默"));
        assert!(!wakes("帮我把这段话翻译成英文", "知默"));
        assert!(!wakes("我不知道怎么弄", "知默"));
        assert!(!wakes("这件事我也不清楚", "知默"));
    }
}
