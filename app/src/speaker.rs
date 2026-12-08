//! Lightweight local voiceprint profiles. Deliberately dependency-free:
//! log-spaced spectral energy plus dynamics, stored as normalized vectors.

use std::sync::atomic::{AtomicBool, Ordering};

use rusqlite::params;

const BANDS: usize = 24;
const MATCH_THRESHOLD: f32 = 0.82;

static ENROLLING: AtomicBool = AtomicBool::new(false);

pub(crate) fn init_schema(conn: &rusqlite::Connection) -> Result<(), String> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS voice_profiles (
             id INTEGER PRIMARY KEY AUTOINCREMENT,
             name TEXT NOT NULL UNIQUE,
             embedding BLOB NOT NULL,
             created_at INTEGER NOT NULL
         );",
    )
    .map_err(|e| e.to_string())?;
    // Migrate the old single-profile table when present.
    let _ = conn.execute(
        "INSERT OR IGNORE INTO voice_profiles(name, embedding, created_at)
         SELECT name, embedding, created_at FROM voice_profile WHERE id = 1",
        [],
    );
    let _ = conn.execute("DROP TABLE IF EXISTS voice_profile", []);
    Ok(())
}

fn embedding(samples: &[f32]) -> Vec<f32> {
    let rate = 16_000.0f32;
    let frame_size = 400usize;
    let hop = 160usize;
    let mut bands = vec![0.0f32; BANDS];
    let mut frames = 0usize;
    let mut zcr_sum = 0.0f32;
    let mut energy_min = f32::MAX;
    let mut energy_max = 0.0f32;
    for frame in samples.chunks(frame_size) {
        if frame.len() < frame_size {
            break;
        }
        let energy = frame.iter().map(|v| v * v).sum::<f32>() / frame.len() as f32;
        energy_min = energy_min.min(energy);
        energy_max = energy_max.max(energy);
        let zero_crossings = frame.windows(2).filter(|w| (w[0] >= 0.0) != (w[1] >= 0.0)).count();
        zcr_sum += zero_crossings as f32 / frame.len() as f32;
        for band in 0..BANDS {
            let low = 100.0 * (7000.0f32 / 100.0).powf(band as f32 / BANDS as f32);
            let high = 100.0 * (7000.0f32 / 100.0).powf((band + 1) as f32 / BANDS as f32);
            let center = (low + high) * 0.5;
            let omega = 2.0 * std::f32::consts::PI * center / rate;
            let coeff = 2.0 * omega.cos();
            let mut s0 = 0.0f32;
            let mut s1 = 0.0f32;
            let mut s2 = 0.0f32;
            for (index, sample) in frame.iter().enumerate() {
                let window = 0.5 - 0.5 * (2.0 * std::f32::consts::PI * index as f32 / frame.len() as f32).cos();
                s0 = sample * window + coeff * s1 - s2;
                s2 = s1;
                s1 = s0;
            }
            let power = (s1 * s1 + s2 * s2 - coeff * s1 * s2).max(0.0);
            bands[band] += (1.0 + power).ln();
        }
        frames += 1;
        let _ = hop;
    }
    if frames == 0 {
        return vec![0.0; BANDS + 2];
    }
    for value in &mut bands {
        *value /= frames as f32;
    }
    bands.push(zcr_sum / frames as f32);
    bands.push((energy_max - energy_min).max(0.0).ln_1p());
    normalize(&mut bands);
    bands
}

fn normalize(values: &mut [f32]) {
    let mean = values.iter().sum::<f32>() / values.len().max(1) as f32;
    let norm = values
        .iter()
        .map(|v| (v - mean) * (v - mean))
        .sum::<f32>()
        .sqrt()
        .max(1e-6);
    for value in values {
        *value = (*value - mean) / norm;
    }
}

fn cosine(a: &[f32], b: &[f32]) -> f32 {
    if a.len() != b.len() || a.is_empty() {
        return 0.0;
    }
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

fn enabled() -> bool {
    crate::prefs::get("speaker.enabled").map(|value| value == "1").unwrap_or(false)
}

fn profiles() -> Vec<(i64, String, Vec<f32>)> {
    let Ok(guard) = crate::db() else { return Vec::new() };
    let Some(conn) = guard.as_ref() else { return Vec::new() };
    let Ok(mut stmt) = conn.prepare("SELECT id, name, embedding FROM voice_profiles ORDER BY created_at DESC") else {
        return Vec::new();
    };
    let Ok(rows) = stmt.query_map([], |r| {
        let id: i64 = r.get(0)?;
        let name: String = r.get(1)?;
        let bytes: Vec<u8> = r.get(2)?;
        Ok((id, name, bytes))
    }) else {
        return Vec::new();
    };
    rows.flatten()
        .map(|(id, name, bytes)| {
            let values = bytes
                .chunks_exact(4)
                .map(|chunk| f32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]))
                .collect();
            (id, name, values)
        })
        .collect()
}

pub(crate) fn status() -> serde_json::Value {
    let items = profiles();
    serde_json::json!({
        "enabled": enabled(),
        "enrolled": !items.is_empty(),
        "count": items.len(),
        "name": items.first().map(|(_, name, _)| name.clone()).unwrap_or_default(),
        "names": items.iter().map(|(_, name, _)| name.clone()).collect::<Vec<_>>(),
    })
}

pub(crate) fn list() -> Vec<serde_json::Value> {
    let Ok(guard) = crate::db() else { return Vec::new() };
    let Some(conn) = guard.as_ref() else { return Vec::new() };
    let Ok(mut stmt) = conn.prepare("SELECT id, name, created_at FROM voice_profiles ORDER BY created_at DESC") else {
        return Vec::new();
    };
    let Ok(rows) = stmt.query_map([], |r| {
        Ok(serde_json::json!({
            "id": r.get::<_, i64>(0)?,
            "name": r.get::<_, String>(1)?,
            "created_at": r.get::<_, i64>(2)?,
        }))
    }) else {
        return Vec::new();
    };
    rows.flatten().collect()
}

pub(crate) fn set_enabled(value: bool) -> Result<(), String> {
    crate::prefs::set("speaker.enabled", if value { "1" } else { "0" })
}

pub(crate) fn enroll(name: &str, samples: &[f32]) -> Result<(), String> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > 24 {
        return Err("名字需要 1 到 24 个字".into());
    }
    if samples.len() < 16_000 * 2 {
        return Err("至少需要 2 秒语音".into());
    }
    let vector = embedding(samples);
    let bytes = vector.iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<u8>>();
    {
        let guard = crate::db()?;
        let conn = guard.as_ref().ok_or("数据库尚未初始化")?;
        conn.execute(
            "INSERT INTO voice_profiles(name, embedding, created_at) VALUES(?1, ?2, ?3)
             ON CONFLICT(name) DO UPDATE SET embedding = excluded.embedding, created_at = excluded.created_at",
            params![name, bytes, crate::now_ms()],
        )
        .map_err(|e| e.to_string())?;
    }
    set_enabled(true)
}

pub(crate) fn remove(id: i64) -> Result<(), String> {
    let guard = crate::db()?;
    let conn = guard.as_ref().ok_or("数据库尚未初始化")?;
    let changed = conn
        .execute("DELETE FROM voice_profiles WHERE id = ?1", params![id])
        .map_err(|e| e.to_string())?;
    if changed == 0 {
        return Err("没有找到这个声纹".into());
    }
    Ok(())
}

/// Captures about three seconds from the default microphone and enrols it.
pub(crate) fn enroll_from_mic(name: &str) -> Result<serde_json::Value, String> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > 24 {
        return Err("名字需要 1 到 24 个字".into());
    }
    if crate::voice::active_session().is_some() {
        return Err("正在语音对话，请先结束对话再录入声纹".into());
    }
    if ENROLLING.swap(true, Ordering::SeqCst) {
        return Err("正在录入声纹，请稍候".into());
    }
    let result = (|| {
        let resume_wake = crate::mic::mode() == crate::mic::MODE_WAKE;
        if resume_wake {
            crate::mic::stop();
            std::thread::sleep(std::time::Duration::from_millis(150));
        }
        let captured = crate::mic::capture_once(3);
        if resume_wake {
            crate::voice::apply_wake_settings();
        }
        let samples = captured?;
        enroll(name, &samples)?;
        Ok(status())
    })();
    ENROLLING.store(false, Ordering::SeqCst);
    result
}

pub(crate) fn forget() -> Result<(), String> {
    {
        let guard = crate::db()?;
        let conn = guard.as_ref().ok_or("数据库尚未初始化")?;
        conn.execute("DELETE FROM voice_profiles", []).map_err(|e| e.to_string())?;
    }
    set_enabled(false)
}

pub(crate) struct MatchResult {
    pub allowed: bool,
    pub name: Option<String>,
    pub score: f32,
}

/// Identify the closest enrolled speaker; when disabled or empty, allow all.
pub(crate) fn match_speaker(samples: &[f32]) -> MatchResult {
    let items = profiles();
    if !enabled() || items.is_empty() {
        return MatchResult { allowed: true, name: None, score: 0.0 };
    }
    let query = embedding(samples);
    let mut best_name = None;
    let mut best_score = 0.0f32;
    for (_, name, vector) in &items {
        let score = cosine(&query, vector);
        if score > best_score {
            best_score = score;
            best_name = Some(name.clone());
        }
    }
    let allowed = best_score >= MATCH_THRESHOLD;
    MatchResult {
        allowed,
        name: if allowed { best_name } else { None },
        score: best_score,
    }
}

pub(crate) fn accept(samples: &[f32]) -> bool {
    match_speaker(samples).allowed
}
