//! Local alarm scheduler. Alarms live in `prefs["alarms"]` as a JSON array of
//! `{"id","label","at_ms","fired"}` so no extra table is needed; a 5s tick loop
//! fires due alarms as proactive events and speaks them when TTS is ready.

use std::sync::atomic::{AtomicU64, Ordering};

use superqueue::SuperQueue;

use crate::events::ProactiveEvent;
use crate::{now_ms, prefs};

const KEY: &str = "alarms";

static SEQ: AtomicU64 = AtomicU64::new(0);

fn load() -> Vec<serde_json::Value> {
    let Some(raw) = prefs::get(KEY) else { return Vec::new() };
    let Ok(value) = serde_json::from_str::<serde_json::Value>(&raw) else { return Vec::new() };
    value.as_array().cloned().unwrap_or_default()
}

fn store(items: &[serde_json::Value]) -> Result<(), String> {
    prefs::set(KEY, &serde_json::Value::Array(items.to_vec()).to_string())
}

fn public_view(item: &serde_json::Value) -> serde_json::Value {
    serde_json::json!({
        "id": item.get("id").and_then(|v| v.as_str()).unwrap_or(""),
        "label": item.get("label").and_then(|v| v.as_str()).unwrap_or(""),
        "at_ms": item.get("at_ms").and_then(|v| v.as_i64()).unwrap_or(0),
    })
}

fn fired(item: &serde_json::Value) -> bool {
    item.get("fired").and_then(|v| v.as_bool()).unwrap_or(false)
}

/// Append a new alarm and persist the whole array in one write.
pub(crate) fn add(label: &str, at_ms: i64) -> Result<serde_json::Value, String> {
    let label = label.trim();
    if label.is_empty() {
        return Err("提醒内容不能为空".into());
    }
    let mut items = load();
    let suffix = SEQ.fetch_add(1, Ordering::Relaxed);
    let id = format!("{:x}-{:x}", now_ms().max(0), suffix);
    let item = serde_json::json!({
        "id": id,
        "label": label,
        "at_ms": at_ms,
        "fired": false,
    });
    items.push(item.clone());
    store(&items)?;
    Ok(public_view(&item))
}

/// Unfired alarms only (fired ones stay in storage for auditing).
pub(crate) fn list() -> Vec<serde_json::Value> {
    load().iter().filter(|item| !fired(item)).map(public_view).collect()
}

pub(crate) fn update(id: &str, label: &str, at_ms: i64) -> Result<serde_json::Value, String> {
    let label = label.trim();
    if label.is_empty() {
        return Err("提醒内容不能为空".into());
    }
    let mut items = load();
    let Some(item) = items
        .iter_mut()
        .find(|item| item.get("id").and_then(|v| v.as_str()) == Some(id))
    else {
        return Err("没有找到这个闹钟".into());
    };
    item["label"] = serde_json::Value::String(label.to_string());
    item["at_ms"] = serde_json::Value::Number(at_ms.into());
    item["fired"] = serde_json::Value::Bool(false);
    let view = public_view(item);
    store(&items)?;
    Ok(view)
}

pub(crate) fn remove(id: &str) -> Result<(), String> {
    let items = load();
    let before = items.len();
    let kept: Vec<serde_json::Value> = items
        .into_iter()
        .filter(|item| item.get("id").and_then(|v| v.as_str()) != Some(id))
        .collect();
    if kept.len() == before {
        return Err("没有找到这个闹钟".into());
    }
    store(&kept)
}

/// Fire due alarms every 5 seconds.
pub(crate) fn spawn(bus: SuperQueue) {
    std::thread::spawn(move || loop {
        std::thread::sleep(std::time::Duration::from_secs(5));
        let items = load();
        if items.is_empty() {
            continue;
        }
        let now = now_ms();
        let mut due = Vec::new();
        let mut changed = false;
        let mut updated = Vec::with_capacity(items.len());
        for mut item in items {
            let at_ms = item.get("at_ms").and_then(|v| v.as_i64()).unwrap_or(i64::MAX);
            if !fired(&item) && at_ms <= now {
                item["fired"] = serde_json::Value::Bool(true);
                due.push(item.get("label").and_then(|v| v.as_str()).unwrap_or("").to_string());
                changed = true;
            }
            updated.push(item);
        }
        if !changed {
            continue;
        }
        // Mark first so a failed send does not repeat forever.
        let _ = store(&updated);
        for label in due {
            if label.is_empty() {
                continue;
            }
            let text = format!("闹钟：{label}");
            let _ = bus.create_actor().send(ProactiveEvent { text: text.clone() });
            if !crate::tts::is_speaking() {
                let _ = crate::tts::speak(&text);
            }
        }
    });
}