//! Local autonomous agent runtime (tiny-driven), mirroring modern agent
//! architectures (OpenClaw / AutoGPT / LangGraph): a gateway loop of
//! perceive -> reason -> act -> observe -> reflect, a tool/skill registry,
//! long-term memory, and a heartbeat. Auto-starts on launch.
//!
//! Safety: tools are read-only except local memory notes / todo reads; no
//! destructive file/app control; network tools only when online + enabled.

use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};

use superqueue::SuperQueue;

use crate::events::ProactiveEvent;
use crate::{life_core, now_ms};

static ENABLED: AtomicBool = AtomicBool::new(true);
static LAST_MESSAGE: AtomicI64 = AtomicI64::new(0);

pub(crate) fn set_enabled(on: bool) {
    ENABLED.store(on, Ordering::Relaxed);
}

pub(crate) fn enabled() -> bool {
    ENABLED.load(Ordering::Relaxed)
}

/// One perception snapshot fed to the reasoner.
struct Perception {
    online: bool,
    focused_elsewhere: bool,
    idle_s: f64,
    todos: Vec<String>,
    stage: String,
    clock: String,
    foreground_title: String,
}

fn perceive() -> Perception {
    let state = life_core::snapshot();
    let now = now_ms();
    Perception {
        online: crate::net::online(),
        focused_elsewhere: crate::foreground::user_focused_elsewhere(),
        idle_s: (now.saturating_sub(state.last_interaction_at)) as f64 / 1000.0,
        todos: crate::memory::todo_open("local-user"),
        stage: crate::memory::stage("local-user"),
        clock: crate::local_tools::context("现在几点")
            .unwrap_or_default(),
        foreground_title: crate::foreground::foreground_title(),
    }
}

#[derive(Debug, PartialEq)]
struct Decision {
    action: String,
    tool: String,
    args: String,
    text: String,
}

fn parse_decision(raw: &str) -> Option<Decision> {
    let start = raw.find('{')?;
    let end = raw.rfind('}')?;
    let v: serde_json::Value = serde_json::from_str(&raw[start..=end]).ok()?;
    let action = v.get("action").and_then(|x| x.as_str()).unwrap_or("wait");
    let action = match action {
        "message" | "tool" | "memory" | "wait" | "continue" | "none" => action,
        _ => "wait",
    };
    Some(Decision {
        action: action.to_string(),
        tool: v.get("tool").and_then(|x| x.as_str()).unwrap_or("").to_string(),
        args: v.get("args").and_then(|x| x.as_str()).unwrap_or("").to_string(),
        text: v.get("text").and_then(|x| x.as_str()).unwrap_or("").to_string(),
    })
}

/// 关系阶段调制主动发言：返回 (冷却毫秒, 触发概率)。越亲近越主动，冷/修复阶段更克制。
fn proactive_policy(stage: &str) -> (i64, f64) {
    match stage {
        "rapport" => (60_000, 0.9),
        "familiar" => (90_000, 0.7),
        "repairing" => (120_000, 0.35),
        "cold" => (600_000, 0.1),
        _ => (180_000, 0.4), // initial / 未知
    }
}

/// 无 rand 依赖的确定性概率判定：以时间种子映射到 [0,1) 后与概率比较。
fn proactive_roll(seed: i64, prob: f64) -> bool {
    if prob >= 1.0 {
        return true;
    }
    if prob <= 0.0 {
        return false;
    }
    let x = (seed as u64).wrapping_mul(6_364_136_223_846_793_005) >> 33;
    (x % 1000) as f64 / 1000.0 < prob
}

/// Deterministic fallback policy when the tiny model emits no valid JSON.
fn fallback(p: &Perception) -> Decision {
    if p.focused_elsewhere {
        return Decision { action: "wait".into(), tool: "".into(), args: "".into(), text: "".into() };
    }
    if p.idle_s > 120.0 && !p.todos.is_empty() {
        return Decision {
            action: "message".into(),
            tool: "".into(),
            args: "".into(),
            text: format!("提醒：你还有「{}」没做。", p.todos[0]),
        };
    }
    Decision { action: "wait".into(), tool: "".into(), args: "".into(), text: "".into() }
}

fn reason(p: &Perception) -> Decision {
    let Some(path) = crate::find_model("zhimo-tiny.gguf") else {
        return fallback(p);
    };
    let system = format!(
        "{}\n你是本地自主 agent。根据情境只输出一个 JSON，格式：\
         {{\"action\":\"message|tool|memory|wait|continue|none\",\"tool\":\"time|system|battery|todos|memory_search|weather|note\",\"args\":\"...\",\"text\":\"...\"}}。\
         action 含义：message=主动说一句；tool=调用工具；memory=写入记忆；wait=保持沉默；continue=继续观察后再决策；none=什么都不做。\
         用户聚焦别的软件时保持沉默（wait/none）。不要频繁说话。",
        crate::SYSTEM_PROMPT
    );
    let prompt = format!(
        "情境：联网={}；用户聚焦他处={}；前台窗口=「{}」；空闲{:.0}秒；待办{}条；关系={}；时间={}。请决策。",
        p.online, p.focused_elsewhere, p.foreground_title, p.idle_s, p.todos.len(), p.stage, p.clock
    );
    match crate::generate_with_system(&path, &[], &prompt, 60, true, &system) {
        Ok(raw) => parse_decision(&raw).unwrap_or_else(|| fallback(p)),
        Err(_) => fallback(p),
    }
}

/// Tool / skill registry. Returns an observation string.
fn run_tool(tool: &str, args: &str, online: bool) -> Option<String> {
    match tool {
        "time" => crate::local_tools::context("现在几点"),
        "system" => crate::local_tools::context("电脑配置和内存"),
        "battery" => crate::local_tools::context("现在电量多少"),
        "todos" => {
            let t = crate::memory::todo_open("local-user");
            Some(if t.is_empty() { "没有未完成待办".into() } else { t.join("；") })
        }
        "memory_search" => {
            let hits = crate::memory::search_notes("local-user", args);
            Some(if hits.is_empty() { "无相关记忆".into() } else { hits.join("；") })
        }
        "note" => {
            if args.trim().is_empty() { return None; }
            crate::memory::note("local-user", args).ok().map(|_| "已记录".to_string())
        }
        "weather" => {
            if !online { return Some("离线，跳过天气".into()); }
            crate::tools_ext::weather_context(&format!("{}天气", args))
        }
        "calc" => crate::skills::calc(args),
        _ => {
            // Fall back to the skill registry and MCP tools.
            if let Some(s) = crate::skills::detect(args) {
                if let Some(r) = crate::skills::run(s.id, args, online) {
                    return Some(r);
                }
            }
            if let Some((server, tool)) = crate::mcp::detect(args) {
                return crate::mcp::call_tool(&server, &tool, serde_json::json!({ "query": args }));
            }
            None
        }
    }
}

pub(crate) fn spawn(bus: SuperQueue) {
    std::thread::spawn(move || loop {
        std::thread::sleep(std::time::Duration::from_secs(20));
        if !enabled() || crate::actor::is_busy() || crate::tts::is_speaking() {
            continue;
        }
        if crate::voice::active_session().is_some() {
            continue;
        }
        let p = perceive();
        // Bounded multi-step loop: act, observe, then re-decide (max 3 steps).
        for _step in 0..3 {
            let d = reason(&p);
            match d.action.as_str() {
                "message" => {
                    let (cooldown, prob) = proactive_policy(&p.stage);
                    let now = now_ms();
                    if !d.text.trim().is_empty()
                        && !p.focused_elsewhere
                        && now.saturating_sub(LAST_MESSAGE.load(Ordering::Relaxed)) >= cooldown
                        && proactive_roll(now, prob)
                    {
                        LAST_MESSAGE.store(now, Ordering::Relaxed);
                        let _ = bus.create_actor().send(ProactiveEvent { text: d.text.clone() });
                        crate::memory::journal("message", &d.text);
                    }
                    break;
                }
                "tool" => {
                    if let Some(obs) = run_tool(&d.tool, &d.args, p.online) {
                        crate::memory::journal(&format!("tool:{}", d.tool), &obs);
                        let _ = bus.create_actor().send(crate::events::AgentCallEvent {
                            tool: d.tool.clone(),
                            args: d.args.clone(),
                            result: obs,
                        });
                        continue;
                    }
                    break;
                }
                "memory" => {
                    if !d.text.trim().is_empty() {
                        let _ = crate::memory::note("local-user", &d.text);
                        crate::memory::journal("memory", &d.text);
                    }
                    break;
                }
                "continue" => {
                    // 继续观察/再决策，受外层 3 步上限约束。
                    continue;
                }
                "none" => {
                    crate::memory::journal("none", "");
                    break;
                }
                _ => {
                    crate::memory::journal("wait", "");
                    break;
                }
            }
        }
    });
}

/// Headless verification of one perceive->reason->act cycle.
pub(crate) fn smoke_tick() {
    let p = perceive();
    eprintln!("[agent-smoke] online={} idle={:.0}s todos={}", p.online, p.idle_s, p.todos.len());
    let d = reason(&p);
    eprintln!("[agent-smoke] decision action={} tool={} text={}", d.action, d.tool, d.text);
    if d.action == "tool" {
        if let Some(obs) = run_tool(&d.tool, &d.args, p.online) {
            eprintln!("[agent-smoke] observation={obs}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{parse_decision, fallback, Perception};

    #[test]
    fn parses_agent_json() {
        let d = parse_decision("前缀 {\"action\":\"tool\",\"tool\":\"todos\",\"args\":\"\",\"text\":\"\"} 后缀").unwrap();
        assert_eq!(d.action, "tool");
        assert_eq!(d.tool, "todos");
        assert!(parse_decision("没有json").is_none());
    }

    #[test]
    fn fallback_respects_focus_and_reminds_todos() {
        let mut p = Perception { online: true, focused_elsewhere: true, idle_s: 300.0, todos: vec!["买牛奶".into()], stage: "familiar".into(), clock: "".into(), foreground_title: "".into() };
        assert_eq!(fallback(&p).action, "wait");
        p.focused_elsewhere = false;
        assert_eq!(fallback(&p).action, "message");
        p.todos.clear();
        assert_eq!(fallback(&p).action, "wait");
    }
}
