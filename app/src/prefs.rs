//! Small persistent key/value preferences stored next to the database.

use std::sync::{Mutex, OnceLock};

use rusqlite::params;

static CACHE: OnceLock<Mutex<std::collections::HashMap<String, String>>> = OnceLock::new();

fn cache() -> &'static Mutex<std::collections::HashMap<String, String>> {
    CACHE.get_or_init(|| Mutex::new(std::collections::HashMap::new()))
}

pub(crate) fn init_schema(conn: &rusqlite::Connection) -> Result<(), String> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS prefs (
             key TEXT PRIMARY KEY,
             value TEXT NOT NULL
         );",
    )
    .map_err(|e| e.to_string())?;
    let mut stmt = conn.prepare("SELECT key, value FROM prefs").map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map([], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)))
        .map_err(|e| e.to_string())?;
    let mut map = cache().lock().unwrap_or_else(|p| p.into_inner());
    for row in rows.flatten() {
        map.insert(row.0, row.1);
    }
    Ok(())
}

pub(crate) fn get(key: &str) -> Option<String> {
    cache()
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .get(key)
        .cloned()
}

pub(crate) fn get_or(key: &str, fallback: &str) -> String {
    get(key).unwrap_or_else(|| fallback.to_string())
}

pub(crate) fn set(key: &str, value: &str) -> Result<(), String> {
    let guard = crate::db()?;
    let conn = guard.as_ref().ok_or("数据库尚未初始化")?;
    conn.execute(
        "INSERT INTO prefs(key, value) VALUES(?1, ?2)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        params![key, value],
    )
    .map_err(|e| e.to_string())?;
    cache()
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .insert(key.to_string(), value.to_string());
    Ok(())
}

pub(crate) fn all() -> serde_json::Value {
    let map = cache().lock().unwrap_or_else(|p| p.into_inner());
    let mut object = serde_json::Map::new();
    for (key, value) in map.iter() {
        object.insert(key.clone(), serde_json::Value::String(value.clone()));
    }
    serde_json::Value::Object(object)
}

pub(crate) fn wake_enabled() -> bool {
    get("wake.enabled").map(|value| value == "1").unwrap_or(false)
}

pub(crate) fn wake_word() -> String {
    let value = get_or("wake.word", "知默");
    let trimmed = value.trim();
    if trimmed.is_empty() {
        "知默".to_string()
    } else {
        trimmed.to_string()
    }
}
