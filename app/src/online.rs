//! External online LLM advisor. Replaces the local medium model.
//!
//! The routing/usage that previously targeted `zhimo-medium` now calls this
//! module. Configuration lives in `prefs` so the workbench can edit it and the
//! user can plug in any OpenAI-compatible endpoint (default: Zhipu GLM flash).

use serde_json::json;
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};

use crate::events::ChatTurn;

static HEALTHY: AtomicBool = AtomicBool::new(false);
static LAST_ADVICE_MS: AtomicI64 = AtomicI64::new(0);

/// Whether the latest 10s health probe succeeded.
pub(crate) fn healthy() -> bool {
    HEALTHY.load(Ordering::Relaxed)
}

/// Background probe: every 10s, test the user's online model with a tiny request.
/// The advisor is only used while the probe passes; otherwise we stay local.
pub(crate) fn spawn_health_monitor() {
    std::thread::spawn(|| loop {
        let ok = if configured() {
            let key = crate::prefs::get_or("api.key", "");
            let url = format!("{}/chat/completions", base_url());
            let body = json!({
                "model": model(),
                "messages": [{"role":"user","content":"hi"}],
                "max_tokens": 1,
                "stream": false,
            });
            post_chat(&url, &key, body, 6, 1).is_ok()
        } else {
            false
        };
        HEALTHY.store(ok, Ordering::Relaxed);
        std::thread::sleep(std::time::Duration::from_secs(10));
    });
}

pub(crate) const DEFAULT_BASE: &str = "https://open.bigmodel.cn/api/paas/v4";
pub(crate) const DEFAULT_MODEL: &str = "glm-4.7-flash";

pub(crate) fn enabled() -> bool {
    crate::prefs::get("api.enabled").map(|v| v == "1").unwrap_or(true)
}

pub(crate) fn configured() -> bool {
    enabled() && !crate::prefs::get_or("api.key", "").trim().is_empty()
}

pub(crate) fn base_url() -> String {
    let value = crate::prefs::get_or("api.base_url", DEFAULT_BASE);
    let trimmed = value.trim().trim_end_matches('/').to_string();
    if trimmed.is_empty() { DEFAULT_BASE.to_string() } else { trimmed }
}

pub(crate) fn model() -> String {
    let value = crate::prefs::get_or("api.model", DEFAULT_MODEL);
    let trimmed = value.trim().to_string();
    if trimmed.is_empty() { DEFAULT_MODEL.to_string() } else { trimmed }
}

/// POST a chat completion with retry/backoff on 429 and readable error bodies.
fn post_chat(url: &str, key: &str, body: serde_json::Value, timeout_secs: u64, max_attempts: u32) -> Result<serde_json::Value, String> {
    let agent = ureq::AgentBuilder::new()
        .timeout(std::time::Duration::from_secs(timeout_secs))
        .build();
    let mut delay = std::time::Duration::from_millis(600);
    for attempt in 0..max_attempts {
        let result = agent
            .post(url)
            .set("Authorization", &format!("Bearer {}", key.trim()))
            .set("Content-Type", "application/json")
            .send_json(body.clone());
        match result {
            Ok(response) => {
                return response.into_json().map_err(|e| format!("解析失败：{e}"));
            }
            Err(ureq::Error::Status(code, response)) => {
                let text = response.into_string().unwrap_or_default();
                if code == 429 && attempt + 1 < max_attempts {
                    std::thread::sleep(delay);
                    delay *= 2;
                    continue;
                }
                let hint = match code {
                    401 => "Key 无效或过期（401）",
                    403 => "无权限或模型需开通（403）",
                    429 => "触发限流或免费额度不足（429），稍后再试或换模型",
                    404 => "地址或模型不存在（404）",
                    _ => "接口错误",
                };
                return Err(format!("{hint}：{text}"));
            }
            Err(e) => return Err(format!("请求失败：{e}")),
        }
    }
    Err("多次重试仍被限流（429）".into())
}

/// Probe the endpoint with a tiny request; returns a human-readable result.
pub(crate) fn test_connection(base: &str, key: &str, model: &str) -> Result<String, String> {
    if key.trim().is_empty() {
        return Err("请先填写 API Key".into());
    }
    let base = base.trim().trim_end_matches('/');
    let base = if base.is_empty() { DEFAULT_BASE } else { base };
    let model = if model.trim().is_empty() { DEFAULT_MODEL } else { model.trim() };
    let url = format!("{base}/chat/completions");
    let body = json!({
        "model": model,
        "messages": [{"role":"user","content":"回复： ok"}],
        "max_tokens": 8,
        "stream": false,
    });
    let started = std::time::Instant::now();
    let value = post_chat(&url, key, body, 15, 4)?;
    if let Some(err) = value.get("error") {
        return Err(format!("接口返回错误：{err}"));
    }
    let content = value
        .get("choices").and_then(|c| c.get(0))
        .and_then(|c| c.get("message")).and_then(|m| m.get("content"))
        .and_then(|c| c.as_str()).unwrap_or("");
    Ok(format!("连接成功（{}ms）模型 {} 回复：{}", started.elapsed().as_millis(), model, content.trim()))
}

/// Ask the user's online model for background advice. Returns None when not not
/// configured or on any network/parse failure, so the tiny model can answer alone.
pub(crate) fn advice(history: &[ChatTurn], text: &str) -> Option<String> {
    if !configured() || !healthy() {
        return None;
    }
    // Rate-limit: at most one advisor call per 20s to respect free-tier quota.
    let now = crate::now_ms();
    let last = LAST_ADVICE_MS.load(Ordering::Relaxed);
    if now.saturating_sub(last) < 20_000 {
        return None;
    }
    LAST_ADVICE_MS.store(now, Ordering::Relaxed);
    let _ = history; // desensitized: never send raw chat history
    let key = crate::prefs::get_or("api.key", "");
    let url = format!("{}/chat/completions", base_url());

    let messages = vec![
        json!({
            "role": "system",
            "content": "你是知默的后台顾问，不直接对用户说话。请分析用户问题，给出简短、准确的事实与建议。涉及事实、日期、测量值和统计数字时必须自检；没有可靠依据不要编造精确数值，无法确认时明确说明不确定。用中文，简洁。"
        }),
        json!({ "role": "user", "content": text }),
    ];

    let body = json!({
        "model": model(),
        "messages": messages,
        "temperature": 0.3,
        "max_tokens": 512,
        "stream": false,
    });

    let value = post_chat(&url, &key, body, 10, 2).ok()?;
    let content = value
        .get("choices")?
        .get(0)?
        .get("message")?
        .get("content")?
        .as_str()?
        .trim()
        .to_string();
    if content.is_empty() { None } else { Some(content) }
}
