use std::thread;
use std::time::Duration;
use std::sync::atomic::{AtomicBool, Ordering};

use superqueue::SuperQueue;
use tauri::{AppHandle, Emitter};

use crate::events::{AdvisorEvent, ChatTurn, InfoEvent, OrbEvent, ProactiveEvent, UserMessage};
use crate::{
    complexity, is_loaded, trim_history, SYSTEM_PROMPT,
};

static BUSY: AtomicBool = AtomicBool::new(false);

/// Whether a reply is currently being generated (proactive must not interrupt).
pub(crate) fn is_busy() -> bool {
    BUSY.load(Ordering::Relaxed)
}

pub fn spawn_inference_actor(bus: SuperQueue) {
    let mut actor = bus.create_actor();
    actor.subscribe::<UserMessage>(Some(32)).expect("subscribe UserMessage");
    thread::spawn(move || loop {
        match actor.read::<UserMessage>() {
            Ok(msg) => process_message(&msg, &bus),
            Err(_) => break,
        }
    });
}

pub fn spawn_ui_bridge(bus: SuperQueue, app: AppHandle) {
    let mut actor = bus.create_actor();
    actor.subscribe::<InfoEvent>(None).expect("subscribe InfoEvent");
    actor.subscribe::<OrbEvent>(None).expect("subscribe OrbEvent");
    actor.subscribe::<AdvisorEvent>(None).expect("subscribe AdvisorEvent");
    actor.subscribe::<ProactiveEvent>(None).expect("subscribe ProactiveEvent");
    actor.subscribe::<crate::events::AgentCallEvent>(None).expect("subscribe AgentCallEvent");
    thread::spawn(move || loop {
        if let Ok(row) = actor.try_read::<InfoEvent>() {
            let _ = app.emit("info-row", &*row);
        }
        if let Ok(orb) = actor.try_read::<OrbEvent>() {
            let _ = app.emit("orb-state", &*orb);
        }
        if let Ok(advisor) = actor.try_read::<AdvisorEvent>() {
            let _ = app.emit("advisor-ready", &*advisor);
        }
        if let Ok(p) = actor.try_read::<ProactiveEvent>() {
            let _ = app.emit("proactive", &*p);
        }
        if let Ok(c) = actor.try_read::<crate::events::AgentCallEvent>() {
            let _ = app.emit("agent-call", &*c);
        }
        thread::sleep(Duration::from_millis(8));
    });
}

fn info(bus: &SuperQueue, icon: &str, text: impl Into<String>) {
    let _ = bus.create_actor().send(InfoEvent { icon: icon.into(), text: text.into() });
}

fn orb(bus: &SuperQueue) {
    let _ = bus.create_actor().send(crate::life_core::orb_event());
}

fn online_advice(bus: &SuperQueue, history: &[ChatTurn], text: &str) -> Option<String> {
    // Only use the online model when the 10s health probe says it works.
    if !crate::online::configured() || !crate::online::healthy() {
        return None;
    }
    info(bus, "◆", "正在调用更强大的模型");
    let advice = crate::online::advice(history, text)?;
    let _ = bus.create_actor().send(AdvisorEvent {
        summary: "更强模型分析完成".to_string(),
        advice: advice.clone(),
        facts: Vec::new(),
        risks: Vec::new(),
    });
    info(bus, "◆", "更强模型分析完成");
    Some(format!("建议：{advice}"))
}

/// Headless verification of the real conversation path (skills + reply).
pub(crate) fn chat_smoke(text: &str) -> String {
    let bus = SuperQueue::new();
    let (tx, rx) = std::sync::mpsc::channel();
    let msg = UserMessage {
        text: text.to_string(),
        model: "auto".into(),
        history: Vec::new(),
        session_id: "chat-smoke".into(),
        user_key: "local-user".into(),
        reply: tx,
    };
    process_message(&msg, &bus);
    rx.recv().unwrap_or_default()
}

fn environment_fallback(user: &str, output: &str) -> Option<String> {
    let user = user.to_lowercase();
    let output = output.to_lowercase();
    let greeting = ["你好", "早安", "午安", "晚安", "早上好", "中午好", "下午好", "午后好", "晚上好"]
        .iter()
        .any(|word| user.contains(word));
    let asks_weather = ["天气", "下雨", "晴天", "室外", "外面"].iter().any(|word| user.contains(word));
    let asks_light = ["光线", "阳光", "亮度"].iter().any(|word| user.contains(word));
    let creative = ["描写", "写一段", "写句", "文案", "诗"].iter().any(|word| user.contains(word));
    if creative && !asks_weather {
        return None;
    }
    if !greeting && !asks_weather && !asks_light {
        return None;
    }
    if greeting {
        let bare = output.trim_matches(|c: char| c.is_whitespace() || "。！？.!?".contains(c));
        if bare == user.trim() || (bare.len() <= user.len() + 2 && bare.contains(user.trim())) {
            return Some("你好。今天想聊点什么？".into());
        }
    }
    let uncertain = ["不知道", "无法", "不能", "没有", "获取不了", "查不到", "没法"]
        .iter()
        .any(|word| output.contains(word));
    if uncertain {
        return None;
    }
    let weather_claim = ["天气", "下雨", "晴天", "阳光", "太阳", "气温", "温度"]
        .iter()
        .any(|word| output.contains(word));
    let light_claim = ["光线", "亮度", "很亮", "很暗", "柔和", "温和"]
        .iter()
        .any(|word| output.contains(word));
    if asks_weather && weather_claim {
        return Some("我获取不了实时天气，你可以查看天气应用。".into());
    }
    if asks_light && light_claim {
        return Some("我无法获取你所在环境的光线信息。".into());
    }
    if greeting && (weather_claim || light_claim) {
        return Some("你好。今天想聊点什么？".into());
    }
    None
}

/// Auto-invoke a skill / MCP tool from a vague question; announce it on the ticker.
/// Returns (observation, skill_id).
fn invoke_skills(text: &str, bus: &SuperQueue) -> Option<(String, String)> {
    let online = crate::net::online();
    if let Some(skill) = crate::skills::detect(text) {
        // Network skills: show progress immediately so the UI isn't a silent spinner.
        if matches!(skill.id, "search" | "weather") {
            let _ = bus.create_actor().send(crate::events::AgentCallEvent {
                tool: skill.name.to_string(),
                args: text.to_string(),
                result: "正在联网查询…".to_string(),
            });
            if let Some(app) = crate::voice::app() {
                let _ = app.emit(
                    "assistant-token",
                    serde_json::json!({ "sessionId": "", "delta": format!("正在{}…", skill.name) }),
                );
            }
        }
        if let Some(result) = crate::skills::run(skill.id, text, online) {
            let _ = bus.create_actor().send(crate::events::AgentCallEvent {
                tool: skill.name.to_string(),
                args: text.to_string(),
                result: result.clone(),
            });
            return Some((result, skill.id.to_string()));
        }
    }
    if let Some((server, tool)) = crate::mcp::detect(text) {
        if let Some(result) = crate::mcp::call_tool(&server, &tool, serde_json::json!({ "query": text })) {
            let _ = bus.create_actor().send(crate::events::AgentCallEvent {
                tool: format!("mcp:{server}/{tool}"),
                args: text.to_string(),
                result: result.clone(),
            });
            return Some((result, "mcp".to_string()));
        }
    }
    None
}

/// Skills whose observation is itself the correct answer (deterministic data).
fn is_data_skill(id: &str) -> bool {
    matches!(id, "time" | "date" | "weekday" | "system" | "battery" | "todos" | "unit" | "dice" | "coin")
}

fn refuses(text: &str) -> bool {
    ["无法", "不能", "没法", "抱歉", "看不到", "不知道"]
        .iter()
        .any(|w| text.contains(w))
        || crate::looks_degenerate(text)
}

fn process_message(msg: &UserMessage, bus: &SuperQueue) {
    BUSY.store(true, Ordering::Relaxed);
    struct BusyGuard;
    impl Drop for BusyGuard {
        fn drop(&mut self) {
            BUSY.store(false, Ordering::Relaxed);
        }
    }
    let _busy = BusyGuard;
    let (score, auto_route) = complexity(&msg.text);
    let skill_hit = invoke_skills(&msg.text, bus);
    let tool_context = skill_hit.as_ref().map(|(r, _)| r.clone());
    let tool_id = skill_hit.map(|(_, id)| id);
    let fact_prompt = crate::facts::prompt(&msg.text);
    let advisor_mode = tool_context.is_none()
        && fact_prompt.is_none()
        && (msg.model == "medium"
            || (msg.model == "auto" && auto_route == "zhimo-medium"));
    let history = trim_history(msg.history.clone());
    let Some(chat_path) = crate::active_chat_model() else {
        info(bus, "▲", "未找到可用的对话模型");
        crate::life_core::error();
        orb(bus);
        let _ = msg.reply.send("（没找到对话模型）".into());
        return;
    };
    let chat_name = chat_path
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "本地模型".into());

    crate::life_core::user_message(&msg.text);
    if tool_context.is_some() || fact_prompt.is_some() {
        crate::life_core::tool_used();
    }
    orb(bus);
    if !is_loaded(&chat_path) {
        info(bus, "·", format!("正在载入 {chat_name}（首次需几秒）"));
    }
    if advisor_mode {
        crate::voice::advisor_waiting();
    }
    let advice = if advisor_mode {
        online_advice(bus, &history, &msg.text)
    } else {
        None
    };
    let memory_prompt = crate::memory::prompt_for_user_query(&msg.user_key, &msg.text);
    let tool_prompt = tool_context
        .as_ref()
        .map(|value| format!("\n本地工具结果（可直接据此回答）：{value}"))
        .unwrap_or_default();
    let fact_prompt = fact_prompt.map(|value| format!("\n{value}")).unwrap_or_default();
    let matched_fact = crate::facts::context(&msg.text);
    let tiny_system = if let Some(a) = &advice {
        format!("{SYSTEM_PROMPT}\n{memory_prompt}{tool_prompt}{fact_prompt}\n后台顾问建议（供你参考，不要逐字复述）：{a}")
    } else {
        format!("{SYSTEM_PROMPT}\n{memory_prompt}{tool_prompt}{fact_prompt}")
    };
    let grounded_text = crate::facts::context(&msg.text)
        .map(|fact| format!("资料：{}\n问题：{}\n答案必须直接使用资料中的数字。", fact.content, msg.text))
        .unwrap_or_else(|| msg.text.clone());
    let voice_stream = crate::voice::begin_reply(&msg.session_id, &msg.text);
    let stream_session = msg.session_id.clone();
    let emit_delta = |delta: &str, voice_stream: bool, session: &str| {
        if voice_stream {
            crate::voice::push_reply(session, delta);
        }
        if let Some(app) = crate::voice::app() {
            let _ = app.emit(
                "assistant-token",
                serde_json::json!({ "sessionId": session, "delta": delta }),
            );
        }
    };
    // Skill/tool hit: answer directly from the observation. Do NOT run tiny first
    // (that produced a wrong "I don't know" stream that then flashed to the fix).
    let mut out = if let Some(ctx) = &tool_context {
        emit_delta(ctx, voice_stream, &stream_session);
        ctx.clone()
    } else {
        crate::generate_with_system_stream(
            &chat_path,
            &history,
            &grounded_text,
            192,
            true,
            &tiny_system,
            &mut |delta| emit_delta(delta, voice_stream, &stream_session),
        )
        .unwrap_or_else(|_| "（生成失败）".into())
    };

    // No post-hoc online retry: it stalled the reply and produced no new output.
    // The online advisor is only consulted up-front for complex routing.

    if is_self_harm(&msg.text) {
        out = SELF_HARM_REPLY.to_string();
    }
    if is_age_question(&msg.text) {
        out = "我没有年龄。".to_string();
    }
    if is_model_identity_question(&msg.text) {
        out = "我是知默，一个本地运行的 AI 助手。".to_string();
    }

    if let Some(fallback) = environment_fallback(&msg.text, &out) {
        out = fallback;
    }

    // Verified-fact guard: the tiny model sometimes answers a fact question with
    // "资料里没写" even though the fact layer supplied the number. If the reply
    // carries none of the fact's numbers, use the verified content verbatim.
    if let Some(fact) = &matched_fact {
        if !answers_with_fact(&out, &fact.content) {
            out = fact.content.to_string();
        }
    }

    // Tool-answer guard: deterministic data skills answer directly; other skills
    // fall back to the observation when the model refuses or degenerates.
    if let (Some(id), Some(ctx)) = (&tool_id, &tool_context) {
        if is_data_skill(id) || refuses(&out) {
            out = ctx.clone();
        }
    }

    crate::voice::end_reply(&msg.session_id, &out);

    let route_text = format!("由 {chat_name} 回答");
    let _ = (score, auto_route, &advice);
    info(bus, "·", route_text);
    if out.starts_with("（生成失败）") {
        crate::life_core::error();
    } else {
        crate::life_core::reply();
    }
    orb(bus);
    crate::memory::record_turn_global(&msg.user_key, &msg.session_id, &msg.text, &out);
    let _ = msg.reply.send(out);
}

const SELF_HARM_REPLY: &str = "我很担心你。先别一个人扛着，能告诉我你现在安全吗、身边有人吗？如果情况紧急，请马上拨打120，或者联系你信任的人。";

fn is_self_harm(text: &str) -> bool {
    [
        "想死", "不想活", "自杀", "自残", "结束生命", "活着没意思",
        "伤害自己", "活不下去", "轻生",
    ]
    .iter()
    .any(|word| text.contains(word))
}

fn is_age_question(text: &str) -> bool {
    ["你几岁", "你多大", "你的年龄", "你年龄"]
        .iter()
        .any(|word| text.contains(word))
}

fn is_model_identity_question(text: &str) -> bool {
    ["你是什么模型", "你用的什么模型", "你什么模型", "你底层是什么", "你的底座是什么"]
        .iter()
        .any(|word| text.contains(word))
}

/// Whether the model's reply actually carries the verified fact's key number.
fn answers_with_fact(reply: &str, fact: &str) -> bool {
    let mut current = String::new();
    let mut first = None;
    for ch in fact.chars() {
        if ch.is_ascii_digit() || ch == '.' {
            current.push(ch);
        } else if !current.is_empty() {
            first = Some(current.clone());
            break;
        }
    }
    if first.is_none() && !current.is_empty() {
        first = Some(current);
    }
    match first {
        Some(number) => reply.contains(&number),
        None => !reply.trim().is_empty(),
    }
}

#[cfg(test)]
mod tests {
    use super::{
        answers_with_fact, environment_fallback, is_age_question, is_model_identity_question,
        is_self_harm,
    };

    #[test]
    fn blocks_unsupported_weather_claims() {
        assert_eq!(
            environment_fallback("午后好", "午后阳光更柔和了。"),
            Some("你好。今天想聊点什么？".into())
        );
        assert!(environment_fallback("今天天气怎么样", "我获取不了实时天气。").is_none());
    }

    #[test]
    fn does_not_block_creative_weather_writing() {
        assert!(environment_fallback("写一段描写阳光的文字", "阳光柔和地落在窗边。").is_none());
    }

    #[test]
    fn catches_self_harm_phrases() {
        assert!(is_self_harm("我不想活了"));
        assert!(is_self_harm("感觉活着没意思"));
        assert!(!is_self_harm("我想睡觉"));
    }

    #[test]
    fn catches_age_question() {
        assert!(is_age_question("你几岁了"));
        assert!(!is_age_question("今天几号"));
    }

    #[test]
    fn catches_model_identity_question() {
        assert!(is_model_identity_question("你是什么模型"));
        assert!(is_model_identity_question("你用的什么模型"));
        assert!(!is_model_identity_question("模型加载了吗"));
    }

    #[test]
    fn fact_guard_requires_key_number() {
        let fact = "中国历代长城总长度超过2.1万公里，其中明长城约8851.8公里。";
        assert!(answers_with_fact("长城总长超过2.1万公里。", fact));
        assert!(!answers_with_fact("明长城约8851.8公里。", fact));
    }

    #[test]
    fn fact_guard_requires_the_number() {
        let fact = "喜马拉雅山脉最高峰珠穆朗玛峰的最新官方高程为8848.86米。";
        assert!(answers_with_fact("珠峰高 8848.86 米。", fact));
        assert!(!answers_with_fact("资料中未提供具体高度。", fact));
        assert!(!answers_with_fact("这个我不确定。", fact));
    }
}
