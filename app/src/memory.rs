use rusqlite::{params, Connection, OptionalExtension, Transaction};
use serde::Serialize;

use crate::{db, new_session_id, now_ms};

const DEFAULT_USER: &str = "local-user";
const DAY_MS: f64 = 86_400_000.0;

/// Register the sqlite-vec loadable extension once per process (P1 verification /
/// P7 storage groundwork). Safe to call before opening any connection.
pub(crate) fn enable_vec() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| unsafe {
        rusqlite::ffi::sqlite3_auto_extension(Some(std::mem::transmute(
            sqlite_vec::sqlite3_vec_init as *const (),
        )));
    });
}

#[derive(Clone, Debug, Serialize)]
pub struct MemoryItem {
    pub id: String,
    pub layer: String,
    pub content: String,
    pub salience: f64,
    pub confidence: Option<f64>,
    pub source_ids: Vec<String>,
    pub created_at: i64,
    pub updated_at: i64,
    pub last_accessed_at: i64,
}

#[derive(Clone, Debug, Serialize)]
pub struct RelationshipState {
    pub stage: String,
    pub score: f64,
    pub repair_open: bool,
    pub updated_at: i64,
}

pub(crate) fn init_schema(conn: &Connection) -> Result<(), String> {
    conn.execute_batch(
        "PRAGMA foreign_keys = ON;
         CREATE TABLE IF NOT EXISTS memory_users (
             user_key TEXT PRIMARY KEY,
             created_at INTEGER NOT NULL
         );
         CREATE TABLE IF NOT EXISTS working_memory (
             user_key TEXT PRIMARY KEY,
             content TEXT NOT NULL,
             salience REAL NOT NULL,
             created_at INTEGER NOT NULL,
             updated_at INTEGER NOT NULL,
             last_accessed_at INTEGER NOT NULL,
             FOREIGN KEY(user_key) REFERENCES memory_users(user_key) ON DELETE CASCADE
         );
         CREATE TABLE IF NOT EXISTS episodes (
             id TEXT PRIMARY KEY,
             user_key TEXT NOT NULL,
             session_id TEXT,
             content TEXT NOT NULL,
             salience REAL NOT NULL,
             created_at INTEGER NOT NULL,
             updated_at INTEGER NOT NULL,
             last_accessed_at INTEGER NOT NULL,
             FOREIGN KEY(user_key) REFERENCES memory_users(user_key) ON DELETE CASCADE
         );
         CREATE INDEX IF NOT EXISTS idx_episodes_user_time
             ON episodes(user_key, created_at DESC);
         CREATE TABLE IF NOT EXISTS semantic_memories (
             id TEXT PRIMARY KEY,
             user_key TEXT NOT NULL,
             content TEXT NOT NULL,
             confidence REAL NOT NULL,
             source_episode_ids TEXT NOT NULL,
             salience REAL NOT NULL,
             created_at INTEGER NOT NULL,
             updated_at INTEGER NOT NULL,
             last_accessed_at INTEGER NOT NULL,
             FOREIGN KEY(user_key) REFERENCES memory_users(user_key) ON DELETE CASCADE
         );
         CREATE INDEX IF NOT EXISTS idx_semantic_user_time
             ON semantic_memories(user_key, created_at DESC);
         CREATE TABLE IF NOT EXISTS relationship_events (
             id TEXT PRIMARY KEY,
             user_key TEXT NOT NULL,
             kind TEXT NOT NULL,
             weight REAL NOT NULL,
             note TEXT,
             episode_id TEXT,
             created_at INTEGER NOT NULL,
             FOREIGN KEY(user_key) REFERENCES memory_users(user_key) ON DELETE CASCADE,
             FOREIGN KEY(episode_id) REFERENCES episodes(id) ON DELETE CASCADE
         );
         CREATE INDEX IF NOT EXISTS idx_relationship_events_user_time
             ON relationship_events(user_key, created_at DESC);
         CREATE TABLE IF NOT EXISTS relationship_state (
             user_key TEXT PRIMARY KEY,
             stage TEXT NOT NULL,
             score REAL NOT NULL,
             repair_open INTEGER NOT NULL DEFAULT 0,
             updated_at INTEGER NOT NULL,
             FOREIGN KEY(user_key) REFERENCES memory_users(user_key) ON DELETE CASCADE
         );
         CREATE TABLE IF NOT EXISTS relationship_narratives (
             id TEXT PRIMARY KEY,
             user_key TEXT NOT NULL,
             content TEXT NOT NULL,
             source_event_ids TEXT NOT NULL,
             salience REAL NOT NULL,
             created_at INTEGER NOT NULL,
             updated_at INTEGER NOT NULL,
             last_accessed_at INTEGER NOT NULL,
             FOREIGN KEY(user_key) REFERENCES memory_users(user_key) ON DELETE CASCADE
         );
         CREATE INDEX IF NOT EXISTS idx_relationship_narratives_user_time
             ON relationship_narratives(user_key, created_at DESC);
         CREATE TABLE IF NOT EXISTS procedural_memories (
             id TEXT PRIMARY KEY,
             user_key TEXT NOT NULL,
             name TEXT NOT NULL,
             steps TEXT NOT NULL,
             confidence REAL NOT NULL,
             source_episode_ids TEXT NOT NULL,
             salience REAL NOT NULL,
             created_at INTEGER NOT NULL,
             updated_at INTEGER NOT NULL,
             last_accessed_at INTEGER NOT NULL,
             FOREIGN KEY(user_key) REFERENCES memory_users(user_key) ON DELETE CASCADE
         );
         CREATE INDEX IF NOT EXISTS idx_procedural_user_time
             ON procedural_memories(user_key, created_at DESC);
         CREATE TABLE IF NOT EXISTS forget_audit (
             audit_id TEXT PRIMARY KEY,
             user_key TEXT NOT NULL,
             target_layer TEXT NOT NULL,
             target_id TEXT NOT NULL,
             created_at INTEGER NOT NULL
         );
         CREATE INDEX IF NOT EXISTS idx_forget_audit_user_time
             ON forget_audit(user_key, created_at DESC);",
    )
    .map_err(|e| e.to_string())?;
    // P7 storage groundwork: vector index for semantic-memory embedding retrieval.
    enable_vec();
    conn.execute_batch(
        "CREATE VIRTUAL TABLE IF NOT EXISTS semantic_vec USING vec0(embedding float[512]);
         CREATE TABLE IF NOT EXISTS semantic_vec_map (
             rowid INTEGER PRIMARY KEY AUTOINCREMENT,
             memory_id TEXT NOT NULL UNIQUE
         );
         CREATE TABLE IF NOT EXISTS todos (
             id TEXT PRIMARY KEY,
             user_key TEXT NOT NULL,
             content TEXT NOT NULL,
             done INTEGER NOT NULL DEFAULT 0,
             due_at INTEGER,
             created_at INTEGER NOT NULL
         );
         CREATE TABLE IF NOT EXISTS agent_log (
             id INTEGER PRIMARY KEY AUTOINCREMENT,
             ts INTEGER NOT NULL,
             action TEXT NOT NULL,
             detail TEXT NOT NULL
         );",
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

fn normalize_user(user_key: &str) -> Result<String, String> {
    let key = user_key.trim();
    let key = if key.is_empty() { DEFAULT_USER } else { key };
    if key.chars().count() > 128 || key.chars().any(char::is_control) {
        return Err("用户标识无效".into());
    }
    Ok(key.to_string())
}

fn ensure_user(conn: &Connection, user_key: &str, now: i64) -> Result<(), String> {
    conn.execute(
        "INSERT OR IGNORE INTO memory_users(user_key, created_at) VALUES(?1, ?2)",
        params![user_key, now],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

fn truncate_chars(text: &str, max: usize) -> String {
    text.trim().chars().take(max).collect()
}

fn text_salience(text: &str) -> f64 {
    let mut score = 0.35_f64;
    let lower = text.to_lowercase();
    for word in ["记住", "重要", "约定", "生日", "喜欢", "讨厌", "决定", "计划", "提醒"] {
        if lower.contains(word) {
            score += 0.08;
        }
    }
    score += (text.chars().count() as f64 / 500.0).min(0.2);
    score.clamp(0.2, 0.95)
}

pub(crate) fn decayed_salience(base: f64, last_accessed_at: i64, now: i64) -> f64 {
    if !base.is_finite() {
        return 0.0;
    }
    let days = (now.saturating_sub(last_accessed_at).max(0) as f64) / DAY_MS;
    (base.clamp(0.0, 1.0) * (-days * std::f64::consts::LN_2 / 30.0).exp()).clamp(0.0, 1.0)
}

fn parse_ids(raw: &str) -> Vec<String> {
    serde_json::from_str::<Vec<String>>(raw).unwrap_or_default()
}

fn ids_json(ids: &[String]) -> String {
    serde_json::to_string(ids).unwrap_or_else(|_| "[]".into())
}

fn contains_id(raw: &str, id: &str) -> bool {
    parse_ids(raw).iter().any(|value| value == id)
}

fn validate_sources(
    conn: &Connection,
    user_key: &str,
    table: &str,
    id_column: &str,
    source_ids: &[String],
) -> Result<(), String> {
    if source_ids.is_empty() {
        return Err("必须提供至少一个来源标识".into());
    }
    let sql = format!(
        "SELECT EXISTS(SELECT 1 FROM {table} WHERE {id_column} = ?1 AND user_key = ?2)"
    );
    for id in source_ids {
        if id.trim().is_empty() {
            return Err("来源标识不能为空".into());
        }
        let exists: bool = conn
            .query_row(&sql, params![id, user_key], |r| r.get(0))
            .map_err(|e| e.to_string())?;
        if !exists {
            return Err("来源不存在或不属于当前用户".into());
        }
    }
    Ok(())
}

fn stage_for(score: f64, repair_open: bool) -> &'static str {
    if repair_open {
        "repairing"
    } else if score <= -30.0 {
        "cold"
    } else if score >= 60.0 {
        "rapport"
    } else if score >= 20.0 {
        "familiar"
    } else {
        "initial"
    }
}

fn stage_label(stage: &str) -> &'static str {
    match stage {
        "familiar" => "熟悉",
        "rapport" => "默契",
        "cold" => "冷淡",
        "repairing" => "修复中",
        _ => "初识",
    }
}

fn read_state(conn: &Connection, user_key: &str) -> Result<RelationshipState, String> {
    Ok(conn.query_row(
        "SELECT stage, score, repair_open, updated_at FROM relationship_state WHERE user_key = ?1",
        [user_key],
        |r| {
            Ok(RelationshipState {
                stage: r.get(0)?,
                score: r.get(1)?,
                repair_open: r.get::<_, i64>(2)? != 0,
                updated_at: r.get(3)?,
            })
        },
    )
    .optional()
    .map_err(|e| e.to_string())?
    .unwrap_or(RelationshipState {
        stage: "initial".into(),
        score: 0.0,
        repair_open: false,
        updated_at: 0,
    }))
}

fn apply_event_tx(
    tx: &Transaction<'_>,
    user_key: &str,
    event_id: &str,
    kind: &str,
    weight: f64,
    now: i64,
) -> Result<RelationshipState, String> {
    let old = read_state(tx, user_key)?;
    let score = (old.score + weight).clamp(-100.0, 100.0);
    let repair_open = match kind {
        "conflict" | "repair" => true,
        "positive" if score >= 10.0 => false,
        _ => old.repair_open,
    };
    let stage = stage_for(score, repair_open);
    tx.execute(
        "INSERT INTO relationship_state(user_key, stage, score, repair_open, updated_at)
         VALUES(?1, ?2, ?3, ?4, ?5)
         ON CONFLICT(user_key) DO UPDATE SET
             stage = excluded.stage,
             score = excluded.score,
             repair_open = excluded.repair_open,
             updated_at = excluded.updated_at",
        params![user_key, stage, score, repair_open as i64, now],
    )
    .map_err(|e| e.to_string())?;
    if old.stage != stage {
        let content = format!(
            "关系阶段从{}进入{}。",
            stage_label(&old.stage),
            stage_label(stage)
        );
        tx.execute(
            "INSERT INTO relationship_narratives
             (id, user_key, content, source_event_ids, salience, created_at, updated_at, last_accessed_at)
             VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?6, ?6)",
            params![
                new_session_id(),
                user_key,
                content,
                ids_json(&[event_id.to_string()]),
                0.8_f64,
                now
            ],
        )
        .map_err(|e| e.to_string())?;
    }
    Ok(RelationshipState {
        stage: stage.into(),
        score,
        repair_open,
        updated_at: now,
    })
}

pub(crate) fn record_turn(
    conn: &mut Connection,
    user_key: &str,
    session_id: &str,
    user_text: &str,
    assistant_text: &str,
) -> Result<String, String> {
    let user_key = normalize_user(user_key)?;
    let now = now_ms();
    ensure_user(conn, &user_key, now)?;
    let user_text = truncate_chars(user_text, 1200);
    let assistant_text = truncate_chars(assistant_text, 1600);
    if user_text.is_empty() {
        return Err("用户消息为空".into());
    }
    let tx = conn.transaction().map_err(|e| e.to_string())?;
    let episode_id = new_session_id();
    let content = format!("用户：{user_text}\n知默：{assistant_text}");
    let salience = text_salience(&user_text);
    let session_id = if session_id.trim().is_empty() {
        None
    } else {
        Some(session_id.to_string())
    };
    tx.execute(
        "INSERT INTO episodes
         (id, user_key, session_id, content, salience, created_at, updated_at, last_accessed_at)
         VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?6, ?6)",
        params![episode_id, user_key, session_id, content, salience, now],
    )
    .map_err(|e| e.to_string())?;
    let working = truncate_chars(&user_text, 400);
    tx.execute(
        "INSERT INTO working_memory
         (user_key, content, salience, created_at, updated_at, last_accessed_at)
         VALUES(?1, ?2, ?3, ?4, ?4, ?4)
         ON CONFLICT(user_key) DO UPDATE SET
             content = excluded.content,
             salience = excluded.salience,
             updated_at = excluded.updated_at,
             last_accessed_at = excluded.last_accessed_at",
        params![user_key, working, salience, now],
    )
    .map_err(|e| e.to_string())?;
    let event_id = new_session_id();
    tx.execute(
        "INSERT INTO relationship_events
         (id, user_key, kind, weight, note, episode_id, created_at)
         VALUES(?1, ?2, 'interaction', 1.0, NULL, ?3, ?4)",
        params![event_id, user_key, episode_id, now],
    )
    .map_err(|e| e.to_string())?;
    apply_event_tx(&tx, &user_key, &event_id, "interaction", 1.0, now)?;
    tx.commit().map_err(|e| e.to_string())?;
    Ok(episode_id)
}

pub(crate) fn prompt_context(conn: &Connection, user_key: &str) -> Result<String, String> {
    let user_key = normalize_user(user_key)?;
    let working: Option<String> = conn
        .query_row(
            "SELECT content FROM working_memory WHERE user_key = ?1",
            [&user_key],
            |r| r.get(0),
        )
        .optional()
        .map_err(|e| e.to_string())?;
    let state = read_state(conn, &user_key)?;
    let mut parts = Vec::new();
    if let Some(content) = working.filter(|value| !value.trim().is_empty()) {
        parts.push(format!(
            "当前工作记忆（仅供你自然接续，不要逐字复述）：{}",
            truncate_chars(&content, 500)
        ));
    }
    if state.stage != "initial" {
        parts.push(format!(
            "内部关系状态：{}。不要主动提起这个分类，按自然语气交流。",
            stage_label(&state.stage)
        ));
    }
    Ok(parts.join("\n"))
}

pub(crate) fn prompt_for_user(user_key: &str) -> String {
    let Ok(guard) = db() else {
        return String::new();
    };
    let Some(conn) = guard.as_ref() else {
        return String::new();
    };
    prompt_context(conn, user_key).unwrap_or_default()
}

pub(crate) fn record_turn_global(
    user_key: &str,
    session_id: &str,
    user_text: &str,
    assistant_text: &str,
) {
    let Ok(mut guard) = db() else {
        return;
    };
    let Some(conn) = guard.as_mut() else {
        return;
    };
    let _ = record_turn(conn, user_key, session_id, user_text, assistant_text);
    // Immediately distill self-disclosure so it is retrievable on the next turn
    // (don't wait for the 5-minute scheduler).
    let _ = consolidate(conn);
}

fn add_semantic_conn(
    conn: &Connection,
    user_key: &str,
    content: &str,
    source_episode_ids: &[String],
    confidence: f64,
) -> Result<String, String> {
    let user_key = normalize_user(user_key)?;
    let content = truncate_chars(content, 4000);
    if content.is_empty() {
        return Err("语义记忆内容为空".into());
    }
    if !confidence.is_finite() || !(0.0..=1.0).contains(&confidence) {
        return Err("置信度必须在 0 到 1 之间".into());
    }
    // Agent 直接写入（如 note）时来源为空是合法的，此时跳过溯源校验。
    if !source_episode_ids.is_empty() {
        validate_sources(conn, &user_key, "episodes", "id", source_episode_ids)?;
    }
    let now = now_ms();
    ensure_user(conn, &user_key, now)?;
    let id = new_session_id();
    conn.execute(
        "INSERT INTO semantic_memories
         (id, user_key, content, confidence, source_episode_ids, salience, created_at, updated_at, last_accessed_at)
         VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?7, ?7)",
        params![
            id,
            user_key,
            content,
            confidence,
            ids_json(source_episode_ids),
            0.65_f64 + confidence * 0.25,
            now
        ],
    )
    .map_err(|e| e.to_string())?;
    let _ = index_semantic(conn, &id, &content);
    Ok(id)
}

/// P7: embed a semantic memory and store it in the sqlite-vec index.
fn index_semantic(conn: &Connection, id: &str, content: &str) -> Result<(), String> {
    if !crate::embed::available() {
        return Ok(());
    }
    let emb = crate::embed::embed(content)?;
    let json = serde_json::to_string(&emb).map_err(|e| e.to_string())?;
    conn.execute(
        "INSERT OR IGNORE INTO semantic_vec_map(memory_id) VALUES(?1)",
        params![id],
    )
    .map_err(|e| e.to_string())?;
    let rowid: i64 = conn
        .query_row(
            "SELECT rowid FROM semantic_vec_map WHERE memory_id = ?1",
            params![id],
            |r| r.get(0),
        )
        .map_err(|e| e.to_string())?;
    conn.execute(
        "INSERT OR REPLACE INTO semantic_vec(rowid, embedding) VALUES(?1, vec_f32(?2))",
        params![rowid, json],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

/// P7: KNN retrieval of semantic memories for a query, ranked by similarity and
/// decayed salience. Returns (content, score) pairs.
pub(crate) fn retrieve_semantic(
    conn: &Connection,
    user_key: &str,
    query: &str,
    k: usize,
) -> Vec<(String, f64)> {
    if !crate::embed::available() {
        return Vec::new();
    }
    let Ok(emb) = crate::embed::embed(query) else {
        return Vec::new();
    };
    let json = match serde_json::to_string(&emb) {
        Ok(v) => v,
        Err(_) => return Vec::new(),
    };
    let now = now_ms();
    let mut stmt = match conn.prepare(
        "SELECT m.content, m.salience, m.last_accessed_at, v.distance
         FROM semantic_vec v
         JOIN semantic_vec_map map ON map.rowid = v.rowid
         JOIN semantic_memories m ON m.id = map.memory_id
         WHERE m.user_key = ?1 AND v.embedding MATCH vec_f32(?2) AND k = ?3
         ORDER BY v.distance",
    ) {
        Ok(s) => s,
        Err(_) => return Vec::new(),
    };
    let rows = stmt.query_map(params![user_key, json, k as i64], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, f64>(1)?,
            r.get::<_, i64>(2)?,
            r.get::<_, f64>(3)?,
        ))
    });
    let Ok(rows) = rows else { return Vec::new() };
    let mut out = Vec::new();
    for row in rows.flatten() {
        let (content, salience, last, distance) = row;
        let sal = decayed_salience(salience, last, now);
        // cosine distance -> similarity; blend with salience.
        let sim = (1.0 - distance).max(0.0);
        out.push((content, sim * 0.7 + sal * 0.3));
    }
    out.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
    out
}

/// P7: combined retrieval prompt (semantic KNN + emotional recall), compressed to
/// a small budget and de-duplicated.
pub(crate) fn prompt_for_user_query(user_key: &str, query: &str) -> String {
    let Ok(guard) = db() else { return String::new() };
    let Some(conn) = guard.as_ref() else { return String::new() };
    let base = prompt_context(conn, user_key).unwrap_or_default();
    let retrieved = retrieval_prompt(conn, user_key, query);
    if retrieved.is_empty() {
        base
    } else if base.is_empty() {
        retrieved
    } else {
        format!("{base}\n{retrieved}")
    }
}

fn is_emotional(text: &str) -> bool {
    ["难过", "伤心", "开心", "高兴", "害怕", "焦虑", "孤独", "想家", "分手", "失眠", "累", "烦", "哭", "喜欢", "爱"]
        .iter()
        .any(|w| text.contains(w))
}

fn retrieval_prompt(conn: &Connection, user_key: &str, query: &str) -> String {
    let mut items = retrieve_semantic(conn, user_key, query, 4);
    // Always surface a couple of high-salience user facts (e.g. name) so recall
    // works even when the query embedding doesn't match closely.
    if let Ok(mut stmt) = conn.prepare(
        "SELECT content, salience FROM semantic_memories WHERE user_key = ?1
         ORDER BY salience DESC, updated_at DESC LIMIT 2",
    ) {
        if let Ok(rows) = stmt.query_map(params![user_key], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, f64>(1)?))
        }) {
            for row in rows.flatten() {
                items.push((row.0, row.1));
            }
        }
    }
    if is_emotional(query) {
        // Emotional recall: surface a couple of recent high-salience episodes.
        if let Ok(mut stmt) = conn.prepare(
            "SELECT content, salience FROM episodes WHERE user_key = ?1
             ORDER BY salience DESC, created_at DESC LIMIT 2",
        ) {
            if let Ok(rows) = stmt.query_map(params![user_key], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, f64>(1)?))
            }) {
                for row in rows.flatten() {
                    items.push((row.0, row.1 * 0.5));
                }
            }
        }
    }
    // Compress: dedup, keep top scores, cap total length.
    let mut seen = std::collections::HashSet::new();
    let mut lines = Vec::new();
    let mut budget = 600usize;
    for (content, score) in items {
        if score < 0.2 {
            continue;
        }
        let key = truncate_chars(&content, 60);
        if !seen.insert(key) {
            continue;
        }
        let piece = truncate_chars(&content, 160);
        if piece.len() > budget {
            break;
        }
        budget -= piece.len();
        lines.push(format!("- {piece}"));
    }
    if lines.is_empty() {
        String::new()
    } else {
        format!("相关长期记忆（仅供背景参考，不要逐字复述）：\n{}", lines.join("\n"))
    }
}

/// P11: relationship stage for proactive quota modulation.
pub(crate) fn stage(user_key: &str) -> String {
    let Ok(guard) = db() else { return "initial".into() };
    let Some(conn) = guard.as_ref() else { return "initial".into() };
    read_state(conn, &normalize_user(user_key).unwrap_or_default())
        .map(|s| s.stage)
        .unwrap_or_else(|_| "initial".into())
}

/// Agent: write a local note into semantic memory (no network).
pub(crate) fn note(user_key: &str, content: &str) -> Result<String, String> {
    let Ok(mut guard) = db() else { return Err("db".into()) };
    let Some(conn) = guard.as_mut() else { return Err("db".into()) };
    add_semantic_conn(conn, user_key, content, &[], 0.6)
}

/// Agent: append a reflection/journal row.
pub(crate) fn journal(action: &str, detail: &str) {
    let Ok(mut guard) = db() else { return };
    let Some(conn) = guard.as_mut() else { return };
    let _ = conn.execute(
        "INSERT INTO agent_log(ts,action,detail) VALUES(?1,?2,?3)",
        params![now_ms(), action, truncate_chars(detail, 500)],
    );
}

/// Agent: semantic search over long-term memory.
pub(crate) fn search_notes(user_key: &str, query: &str) -> Vec<String> {
    let Ok(guard) = db() else { return Vec::new() };
    let Some(conn) = guard.as_ref() else { return Vec::new() };
    retrieve_semantic(conn, user_key, query, 3)
        .into_iter()
        .map(|(c, _)| c)
        .collect()
}

/// P10: local todo store (user-authored via UI; model only reads).
pub(crate) fn todo_add(user_key: &str, content: &str, due_at: Option<i64>) -> Result<String, String> {
    let Ok(mut guard) = db() else { return Err("db".into()) };
    let Some(conn) = guard.as_mut() else { return Err("db".into()) };
    let user = normalize_user(user_key)?;
    let content = truncate_chars(content, 500);
    if content.trim().is_empty() { return Err("待办内容为空".into()); }
    let now = now_ms();
    ensure_user(conn, &user, now)?;
    let id = new_session_id();
    conn.execute(
        "INSERT INTO todos(id,user_key,content,done,due_at,created_at) VALUES(?1,?2,?3,0,?4,?5)",
        params![id, user, content, due_at, now],
    ).map_err(|e| e.to_string())?;
    Ok(id)
}

pub(crate) fn todo_set_done(id: &str, done: bool) -> Result<(), String> {
    let Ok(mut guard) = db() else { return Err("db".into()) };
    let Some(conn) = guard.as_mut() else { return Err("db".into()) };
    conn.execute("UPDATE todos SET done=?1 WHERE id=?2", params![done as i64, id])
        .map_err(|e| e.to_string())?;
    Ok(())
}

/// 修改待办内容与时间；只允许修改未完成的待办。
pub(crate) fn todo_update(id: &str, content: &str, due_at: Option<i64>) -> Result<(), String> {
    let Ok(mut guard) = db() else { return Err("db".into()) };
    let Some(conn) = guard.as_mut() else { return Err("db".into()) };
    let content = truncate_chars(content, 500);
    if content.trim().is_empty() {
        return Err("待办内容为空".into());
    }
    let changed = conn
        .execute(
            "UPDATE todos SET content=?1, due_at=?2 WHERE id=?3 AND done=0",
            params![content, due_at, id],
        )
        .map_err(|e| e.to_string())?;
    if changed == 0 {
        return Err("没有找到这个待办".into());
    }
    Ok(())
}

pub(crate) fn todo_open(user_key: &str) -> Vec<String> {
    let Ok(guard) = db() else { return Vec::new() };
    let Some(conn) = guard.as_ref() else { return Vec::new() };
    let Ok(mut stmt) = conn.prepare(
        "SELECT content FROM todos WHERE user_key=?1 AND done=0 ORDER BY created_at DESC LIMIT 20",
    ) else { return Vec::new() };
    let Ok(rows) = stmt.query_map(params![user_key], |r| r.get::<_, String>(0)) else { return Vec::new() };
    rows.flatten().collect()
}

#[derive(Clone, Debug, Serialize)]
pub struct TodoItem {
    pub id: String,
    pub content: String,
    pub due_at: Option<i64>,
}

/// Structured open todos for the workbench (id needed for edit/delete).
pub(crate) fn todo_items(user_key: &str) -> Vec<TodoItem> {
    let Ok(guard) = db() else { return Vec::new() };
    let Some(conn) = guard.as_ref() else { return Vec::new() };
    let Ok(mut stmt) = conn.prepare(
        "SELECT id, content, due_at FROM todos WHERE user_key=?1 AND done=0 ORDER BY created_at DESC LIMIT 50",
    ) else { return Vec::new() };
    let Ok(rows) = stmt.query_map(params![user_key], |r| {
        Ok(TodoItem { id: r.get(0)?, content: r.get(1)?, due_at: r.get(2)? })
    }) else { return Vec::new() };
    rows.flatten().collect()
}

pub(crate) fn todo_remove(id: &str) -> Result<(), String> {
    let Ok(mut guard) = db() else { return Err("db".into()) };
    let Some(conn) = guard.as_mut() else { return Err("db".into()) };
    let changed = conn
        .execute("DELETE FROM todos WHERE id=?1", params![id])
        .map_err(|e| e.to_string())?;
    if changed == 0 {
        return Err("没有找到这个待办".into());
    }
    Ok(())
}

/// P7: periodic salience-decay checkpoint (30-day half-life). Runs in background.
pub(crate) fn spawn_decay_scheduler() {
    std::thread::spawn(|| loop {
        std::thread::sleep(std::time::Duration::from_secs(6 * 3600));
        let Ok(mut guard) = db() else { continue };
        let Some(conn) = guard.as_mut() else { continue };
        let now = now_ms();
        for table in ["episodes", "semantic_memories", "relationship_narratives", "procedural_memories"] {
            let sql = format!(
                "UPDATE {table} SET salience = salience * 0.5, last_accessed_at = ?1
                 WHERE (?1 - last_accessed_at) >= ?2"
            );
            let _ = conn.execute(&sql, params![now, (30.0 * DAY_MS) as i64]);
        }
    });
}

/// P10: periodic local memory consolidation — distill self-disclosure episodes
/// into semantic memories (no network). Runs every 5 minutes.
pub(crate) fn spawn_consolidation_scheduler() {
    std::thread::spawn(|| loop {
        std::thread::sleep(std::time::Duration::from_secs(300));
        let Ok(mut guard) = db() else { continue };
        let Some(conn) = guard.as_mut() else { continue };
        let _ = consolidate(conn);
    });
}

fn consolidate(conn: &Connection) -> Result<usize, String> {
    const MARKERS: [&str; 8] = ["我叫", "我喜欢", "我讨厌", "我希望", "记住", "我的生日", "我在", "我养"];
    let mut stmt = conn
        .prepare(
            "SELECT id, user_key, content FROM episodes
             WHERE created_at > ?1 ORDER BY created_at DESC LIMIT 200",
        )
        .map_err(|e| e.to_string())?;
    let since = now_ms() - (7 * DAY_MS as i64);
    let rows = stmt
        .query_map(params![since], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?))
        })
        .map_err(|e| e.to_string())?;
    let mut added = 0;
    for row in rows.flatten() {
        let (id, user, content) = row;
        if !MARKERS.iter().any(|m| content.contains(m)) {
            continue;
        }
        // Questions are not facts ("我叫什么名字" must not become a memory).
        if ["吗", "什么", "？", "?", "呢", "谁"].iter().any(|q| content.contains(q)) {
            continue;
        }
        let exists: bool = conn
            .query_row(
                "SELECT 1 FROM semantic_memories WHERE user_key=?1 AND content=?2 LIMIT 1",
                params![user, content],
                |_| Ok(true),
            )
            .optional()
            .map_err(|e| e.to_string())?
            .unwrap_or(false);
        if exists {
            continue;
        }
        if add_semantic_conn(conn, &user, &content, &[id], 0.7).is_ok() {
            added += 1;
        }
    }
    Ok(added)
}

fn add_procedural_conn(
    conn: &Connection,
    user_key: &str,
    name: &str,
    steps: &[String],
    source_episode_ids: &[String],
    confidence: f64,
) -> Result<String, String> {
    let user_key = normalize_user(user_key)?;
    let name = truncate_chars(name, 120);
    if name.is_empty() || steps.is_empty() || steps.len() > 20 {
        return Err("程序名称或步骤数量无效".into());
    }
    if steps.iter().any(|step| step.trim().is_empty() || step.chars().count() > 500) {
        return Err("程序步骤内容无效".into());
    }
    if !confidence.is_finite() || !(0.0..=1.0).contains(&confidence) {
        return Err("置信度必须在 0 到 1 之间".into());
    }
    validate_sources(
        conn,
        &user_key,
        "episodes",
        "id",
        source_episode_ids,
    )?;
    let now = now_ms();
    ensure_user(conn, &user_key, now)?;
    let id = new_session_id();
    let steps_json = serde_json::to_string(steps).map_err(|e| e.to_string())?;
    conn.execute(
        "INSERT INTO procedural_memories
         (id, user_key, name, steps, confidence, source_episode_ids, salience, created_at, updated_at, last_accessed_at)
         VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?8, ?8)",
        params![
            id,
            user_key,
            name,
            steps_json,
            confidence,
            ids_json(source_episode_ids),
            0.65_f64 + confidence * 0.25,
            now
        ],
    )
    .map_err(|e| e.to_string())?;
    Ok(id)
}

fn add_narrative_conn(
    conn: &Connection,
    user_key: &str,
    content: &str,
    source_event_ids: &[String],
) -> Result<String, String> {
    let user_key = normalize_user(user_key)?;
    let content = truncate_chars(content, 2000);
    if content.is_empty() {
        return Err("关系叙事内容为空".into());
    }
    validate_sources(
        conn,
        &user_key,
        "relationship_events",
        "id",
        source_event_ids,
    )?;
    let now = now_ms();
    ensure_user(conn, &user_key, now)?;
    let id = new_session_id();
    conn.execute(
        "INSERT INTO relationship_narratives
         (id, user_key, content, source_event_ids, salience, created_at, updated_at, last_accessed_at)
         VALUES(?1, ?2, ?3, ?4, 0.75, ?5, ?5, ?5)",
        params![id, user_key, content, ids_json(source_event_ids), now],
    )
    .map_err(|e| e.to_string())?;
    Ok(id)
}

pub(crate) fn add_relationship_event_conn(
    conn: &mut Connection,
    user_key: &str,
    kind: &str,
    weight: f64,
    note: Option<&str>,
) -> Result<RelationshipState, String> {
    let user_key = normalize_user(user_key)?;
    if !matches!(kind, "interaction" | "positive" | "negative" | "conflict" | "repair" | "silence") {
        return Err("关系事件类型无效".into());
    }
    if !weight.is_finite() || !(-5.0..=5.0).contains(&weight) {
        return Err("关系事件权重无效".into());
    }
    let now = now_ms();
    ensure_user(conn, &user_key, now)?;
    let note = note.map(|value| truncate_chars(value, 280));
    let tx = conn.transaction().map_err(|e| e.to_string())?;
    let event_id = new_session_id();
    tx.execute(
        "INSERT INTO relationship_events
         (id, user_key, kind, weight, note, episode_id, created_at)
         VALUES(?1, ?2, ?3, ?4, ?5, NULL, ?6)",
        params![event_id, user_key, kind, weight, note, now],
    )
    .map_err(|e| e.to_string())?;
    let state = apply_event_tx(&tx, &user_key, &event_id, kind, weight, now)?;
    tx.commit().map_err(|e| e.to_string())?;
    Ok(state)
}

fn collect_items(
    conn: &Connection,
    user_key: &str,
    layer: &str,
    sql: &str,
    now: i64,
) -> Result<Vec<MemoryItem>, String> {
    let mut stmt = conn.prepare(sql).map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map([user_key], |r| {
            let source_raw: Option<String> = r.get(4)?;
            Ok((
                MemoryItem {
                    id: r.get(0)?,
                    layer: layer.into(),
                    content: r.get(1)?,
                    salience: r.get(2)?,
                    confidence: r.get(3)?,
                    source_ids: source_raw.map(|raw| parse_ids(&raw)).unwrap_or_default(),
                    created_at: r.get(5)?,
                    updated_at: r.get(6)?,
                    last_accessed_at: r.get(7)?,
                },
                r.get::<_, f64>(2)?,
                r.get::<_, i64>(7)?,
            ))
        })
        .map_err(|e| e.to_string())?;
    let mut items = Vec::new();
    for row in rows {
        let (mut item, base, accessed) = row.map_err(|e| e.to_string())?;
        item.salience = decayed_salience(base, accessed, now);
        items.push(item);
    }
    items.sort_by(|a, b| {
        b.salience
            .partial_cmp(&a.salience)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| b.updated_at.cmp(&a.updated_at))
    });
    items.truncate(200);
    Ok(items)
}

pub(crate) fn list_memories(
    conn: &Connection,
    user_key: &str,
    layer: Option<&str>,
) -> Result<Vec<MemoryItem>, String> {
    let user_key = normalize_user(user_key)?;
    let now = now_ms();
    let layer = layer.unwrap_or("all");
    let mut items = Vec::new();
    if matches!(layer, "all" | "working") {
        items.extend(collect_items(
            conn,
            &user_key,
            "working",
            "SELECT user_key, content, salience, NULL, NULL, created_at, updated_at, last_accessed_at
             FROM working_memory WHERE user_key = ?1",
            now,
        )?);
    }
    if matches!(layer, "all" | "episode") {
        items.extend(collect_items(
            conn,
            &user_key,
            "episode",
            "SELECT id, content, salience, NULL, NULL, created_at, updated_at, last_accessed_at
             FROM episodes WHERE user_key = ?1 ORDER BY created_at DESC LIMIT 200",
            now,
        )?);
    }
    if matches!(layer, "all" | "semantic") {
        items.extend(collect_items(
            conn,
            &user_key,
            "semantic",
            "SELECT id, content, salience, confidence, source_episode_ids, created_at, updated_at, last_accessed_at
             FROM semantic_memories WHERE user_key = ?1 ORDER BY created_at DESC LIMIT 200",
            now,
        )?);
    }
    if matches!(layer, "all" | "narrative") {
        items.extend(collect_items(
            conn,
            &user_key,
            "narrative",
            "SELECT id, content, salience, NULL, source_event_ids, created_at, updated_at, last_accessed_at
             FROM relationship_narratives WHERE user_key = ?1 ORDER BY created_at DESC LIMIT 200",
            now,
        )?);
    }
    if matches!(layer, "all" | "procedural") {
        items.extend(collect_items(
            conn,
            &user_key,
            "procedural",
            "SELECT id, name || char(10) || steps, salience, confidence, source_episode_ids, created_at, updated_at, last_accessed_at
             FROM procedural_memories WHERE user_key = ?1 ORDER BY created_at DESC LIMIT 200",
            now,
        )?);
    }
    if !matches!(layer, "all" | "working" | "episode" | "semantic" | "narrative" | "procedural") {
        return Err("记忆层无效".into());
    }
    items.sort_by(|a, b| {
        b.salience
            .partial_cmp(&a.salience)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| b.updated_at.cmp(&a.updated_at))
    });
    items.truncate(200);
    Ok(items)
}

fn target_exists(
    conn: &Connection,
    user_key: &str,
    layer: &str,
    id: &str,
) -> Result<bool, String> {
    let sql = match layer {
        // 工作记忆以 user_key 作为 id，按 id（?2）精确匹配，避免误判同用户其它记录。
        "working" => "SELECT EXISTS(SELECT 1 FROM working_memory WHERE user_key = ?2)",
        "episode" => "SELECT EXISTS(SELECT 1 FROM episodes WHERE user_key = ?1 AND id = ?2)",
        "semantic" => "SELECT EXISTS(SELECT 1 FROM semantic_memories WHERE user_key = ?1 AND id = ?2)",
        "narrative" => "SELECT EXISTS(SELECT 1 FROM relationship_narratives WHERE user_key = ?1 AND id = ?2)",
        "procedural" => "SELECT EXISTS(SELECT 1 FROM procedural_memories WHERE user_key = ?1 AND id = ?2)",
        "event" => "SELECT EXISTS(SELECT 1 FROM relationship_events WHERE user_key = ?1 AND id = ?2)",
        _ => return Err("记忆层无效".into()),
    };
    conn.query_row(sql, params![user_key, id], |r| r.get(0))
        .map_err(|e| e.to_string())
}

fn delete_narratives_for_event(tx: &Transaction<'_>, user_key: &str, event_id: &str) -> Result<(), String> {
    let mut stmt = tx
        .prepare("SELECT id, source_event_ids FROM relationship_narratives WHERE user_key = ?1")
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map([user_key], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))
        .map_err(|e| e.to_string())?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| e.to_string())?;
    for (id, sources) in rows {
        if contains_id(&sources, event_id) {
            tx.execute("DELETE FROM relationship_narratives WHERE id = ?1", [&id])
                .map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

fn delete_derived_for_episode(
    tx: &Transaction<'_>,
    user_key: &str,
    episode_id: &str,
) -> Result<(), String> {
    for table in ["semantic_memories", "procedural_memories"] {
        let mut stmt = tx
            .prepare(&format!(
                "SELECT id, source_episode_ids FROM {table} WHERE user_key = ?1"
            ))
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([user_key], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))
            .map_err(|e| e.to_string())?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())?;
        for (id, sources) in rows {
            if contains_id(&sources, episode_id) {
                tx.execute(&format!("DELETE FROM {table} WHERE id = ?1"), [&id])
                    .map_err(|e| e.to_string())?;
            }
        }
    }
    let mut stmt = tx
        .prepare("SELECT id FROM relationship_events WHERE user_key = ?1 AND episode_id = ?2")
        .map_err(|e| e.to_string())?;
    let event_ids = stmt
        .query_map(params![user_key, episode_id], |r| r.get::<_, String>(0))
        .map_err(|e| e.to_string())?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| e.to_string())?;
    for event_id in event_ids {
        delete_narratives_for_event(tx, user_key, &event_id)?;
        tx.execute("DELETE FROM relationship_events WHERE id = ?1", [&event_id])
            .map_err(|e| e.to_string())?;
    }
    tx.execute("DELETE FROM working_memory WHERE user_key = ?1", [user_key])
        .map_err(|e| e.to_string())?;
    Ok(())
}

fn recompute_state_tx(tx: &Transaction<'_>, user_key: &str, now: i64) -> Result<(), String> {
    let mut stmt = tx
        .prepare("SELECT kind, weight FROM relationship_events WHERE user_key = ?1 ORDER BY created_at ASC, rowid ASC")
        .map_err(|e| e.to_string())?;
    let events = stmt
        .query_map([user_key], |r| Ok((r.get::<_, String>(0)?, r.get::<_, f64>(1)?)))
        .map_err(|e| e.to_string())?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| e.to_string())?;
    let mut score = 0.0_f64;
    let mut repair_open = false;
    for (kind, weight) in events {
        score = (score + weight).clamp(-100.0, 100.0);
        repair_open = match kind.as_str() {
            "conflict" | "repair" => true,
            "positive" if score >= 10.0 => false,
            _ => repair_open,
        };
    }
    let stage = stage_for(score, repair_open);
    tx.execute(
        "INSERT INTO relationship_state(user_key, stage, score, repair_open, updated_at)
         VALUES(?1, ?2, ?3, ?4, ?5)
         ON CONFLICT(user_key) DO UPDATE SET
             stage = excluded.stage,
             score = excluded.score,
             repair_open = excluded.repair_open,
             updated_at = excluded.updated_at",
        params![user_key, stage, score, repair_open as i64, now],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

pub(crate) fn forget_memory_conn(
    conn: &mut Connection,
    user_key: &str,
    layer: &str,
    id: &str,
) -> Result<String, String> {
    let user_key = normalize_user(user_key)?;
    if id.trim().is_empty() {
        return Err("记忆标识不能为空".into());
    }
    let now = now_ms();
    let tx = conn.transaction().map_err(|e| e.to_string())?;
    if !target_exists(&tx, &user_key, layer, id)? {
        return Err("记忆不存在或不属于当前用户".into());
    }
    match layer {
        "working" => {
            // 按 id（即工作记忆的 user_key 主键）删除该用户的工作记忆。
            tx.execute("DELETE FROM working_memory WHERE user_key = ?1", [id])
                .map_err(|e| e.to_string())?;
        }
        "episode" => {
            delete_derived_for_episode(&tx, &user_key, id)?;
            tx.execute("DELETE FROM episodes WHERE id = ?1", [id])
                .map_err(|e| e.to_string())?;
            recompute_state_tx(&tx, &user_key, now)?;
        }
        "semantic" => {
            // 同一事务内先按映射 rowid 删除向量，再删映射与记忆，避免孤儿向量。
            let rowid: Option<i64> = tx
                .query_row(
                    "SELECT rowid FROM semantic_vec_map WHERE memory_id = ?1",
                    [id],
                    |r| r.get(0),
                )
                .optional()
                .map_err(|e| e.to_string())?;
            if let Some(rowid) = rowid {
                tx.execute("DELETE FROM semantic_vec WHERE rowid = ?1", [rowid])
                    .map_err(|e| e.to_string())?;
                tx.execute("DELETE FROM semantic_vec_map WHERE memory_id = ?1", [id])
                    .map_err(|e| e.to_string())?;
            }
            tx.execute("DELETE FROM semantic_memories WHERE id = ?1", [id])
                .map_err(|e| e.to_string())?;
        }
        "procedural" => {
            tx.execute("DELETE FROM procedural_memories WHERE id = ?1", [id])
                .map_err(|e| e.to_string())?;
        }
        "narrative" => {
            tx.execute("DELETE FROM relationship_narratives WHERE id = ?1", [id])
                .map_err(|e| e.to_string())?;
        }
        "event" => {
            delete_narratives_for_event(&tx, &user_key, id)?;
            tx.execute("DELETE FROM relationship_events WHERE id = ?1", [id])
                .map_err(|e| e.to_string())?;
            recompute_state_tx(&tx, &user_key, now)?;
        }
        _ => return Err("记忆层无效".into()),
    }
    let audit_id = new_session_id();
    tx.execute(
        "INSERT INTO forget_audit(audit_id, user_key, target_layer, target_id, created_at)
         VALUES(?1, ?2, ?3, ?4, ?5)",
        params![audit_id, user_key, layer, id, now],
    )
    .map_err(|e| e.to_string())?;
    tx.commit().map_err(|e| e.to_string())?;
    Ok(audit_id)
}

#[tauri::command]
pub fn memory_list(user_key: String, layer: Option<String>) -> Result<Vec<MemoryItem>, String> {
    let guard = db()?;
    let conn = guard.as_ref().ok_or("数据库尚未初始化")?;
    list_memories(conn, &user_key, layer.as_deref())
}

#[tauri::command]
pub fn memory_add_semantic(
    user_key: String,
    content: String,
    source_episode_ids: Vec<String>,
    confidence: f64,
) -> Result<String, String> {
    let guard = db()?;
    let conn = guard.as_ref().ok_or("数据库尚未初始化")?;
    add_semantic_conn(conn, &user_key, &content, &source_episode_ids, confidence)
}

#[tauri::command]
pub fn memory_add_procedural(
    user_key: String,
    name: String,
    steps: Vec<String>,
    source_episode_ids: Vec<String>,
    confidence: f64,
) -> Result<String, String> {
    let guard = db()?;
    let conn = guard.as_ref().ok_or("数据库尚未初始化")?;
    add_procedural_conn(conn, &user_key, &name, &steps, &source_episode_ids, confidence)
}

#[tauri::command]
pub fn memory_add_narrative(
    user_key: String,
    content: String,
    source_event_ids: Vec<String>,
) -> Result<String, String> {
    let guard = db()?;
    let conn = guard.as_ref().ok_or("数据库尚未初始化")?;
    add_narrative_conn(conn, &user_key, &content, &source_event_ids)
}

#[tauri::command]
pub fn relationship_add_event(
    user_key: String,
    kind: String,
    weight: f64,
    note: Option<String>,
) -> Result<RelationshipState, String> {
    let mut guard = db()?;
    let conn = guard.as_mut().ok_or("数据库尚未初始化")?;
    add_relationship_event_conn(conn, &user_key, &kind, weight, note.as_deref())
}

#[tauri::command]
pub fn memory_forget(user_key: String, layer: String, id: String) -> Result<String, String> {
    let mut guard = db()?;
    let conn = guard.as_mut().ok_or("数据库尚未初始化")?;
    forget_memory_conn(conn, &user_key, &layer, &id)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setup() -> Connection {
        enable_vec();
        let conn = Connection::open_in_memory().unwrap();
        init_schema(&conn).unwrap();
        conn
    }

    #[test]
    fn sqlite_vec_extension_loads_and_vec_table_works() {
        let conn = setup();
        let version: String = conn
            .query_row("select vec_version()", [], |r| r.get(0))
            .unwrap();
        assert!(version.starts_with('v'), "vec_version={version}");
        let emb = serde_json::to_string(&vec![0.1f32; 512]).unwrap();
        conn.execute(
            "INSERT INTO semantic_vec(rowid, embedding) VALUES (1, vec_f32(?1))",
            params![emb],
        )
        .unwrap();
        let n: i64 = conn
            .query_row("SELECT count(*) FROM semantic_vec", [], |r| r.get(0))
            .unwrap();
        assert_eq!(n, 1);
    }

    #[test]
    fn semantic_vector_retrieval_returns_relevant_memory() {
        if !crate::embed::available() {
            eprintln!("skip: bge model not present");
            return;
        }
        let conn = setup();
        let now = now_ms();
        ensure_user(&conn, DEFAULT_USER, now).unwrap();
        let id = "sem-test-1".to_string();
        conn.execute(
            "INSERT INTO semantic_memories
             (id,user_key,content,confidence,source_episode_ids,salience,created_at,updated_at,last_accessed_at)
             VALUES(?1,?2,?3,0.9,'[]',0.9,?4,?4,?4)",
            params![id, DEFAULT_USER, "用户喜欢在下雨天喝热茶", now],
        )
        .unwrap();
        index_semantic(&conn, &id, "用户喜欢在下雨天喝热茶").unwrap();
        let hits = retrieve_semantic(&conn, DEFAULT_USER, "下雨天喝什么茶", 4);
        assert!(!hits.is_empty(), "expected a retrieval hit");
        assert!(hits[0].0.contains("热茶"));
    }

    #[test]
    fn name_is_recallable_immediately_after_turn() {
        let mut conn = setup();
        record_turn(&mut conn, DEFAULT_USER, "s1", "我叫小林", "嗯，记住了。").unwrap();
        consolidate(&conn).unwrap();
        let prompt = retrieval_prompt(&conn, DEFAULT_USER, "我叫什么名字");
        assert!(prompt.contains("小林"), "prompt={prompt}");
    }

    #[test]
    fn todo_add_list_and_done() {
        let conn = setup();
        let now = now_ms();
        ensure_user(&conn, DEFAULT_USER, now).unwrap();
        conn.execute(
            "INSERT INTO todos(id,user_key,content,done,due_at,created_at) VALUES('t1',?1,'买牛奶',0,NULL,?2)",
            params![DEFAULT_USER, now],
        ).unwrap();
        let open = {
            let mut stmt = conn.prepare("SELECT content FROM todos WHERE user_key=?1 AND done=0").unwrap();
            let r: Vec<String> = stmt.query_map(params![DEFAULT_USER], |r| r.get(0)).unwrap().flatten().collect();
            r
        };
        assert_eq!(open, vec!["买牛奶".to_string()]);
        conn.execute("UPDATE todos SET done=1 WHERE id='t1'", []).unwrap();
        let n: i64 = conn.query_row("SELECT count(*) FROM todos WHERE done=0", [], |r| r.get(0)).unwrap();
        assert_eq!(n, 0);
    }

    #[test]
    fn consolidation_distills_self_disclosure() {
        let conn = setup();
        let now = now_ms();
        ensure_user(&conn, DEFAULT_USER, now).unwrap();
        conn.execute(
            "INSERT INTO episodes(id,user_key,session_id,content,salience,created_at,updated_at,last_accessed_at)
             VALUES('e1',?1,NULL,'我喜欢在下雨天喝热茶',0.8,?2,?2,?2)",
            params![DEFAULT_USER, now],
        ).unwrap();
        let added = consolidate(&conn).unwrap();
        assert!(added >= 1, "expected consolidation to add a semantic memory");
        let n: i64 = conn.query_row("SELECT count(*) FROM semantic_memories WHERE content LIKE '%热茶%'", [], |r| r.get(0)).unwrap();
        assert!(n >= 1);
    }

    #[test]
    fn salience_has_a_thirty_day_half_life() {
        let now = 1_800_000_000_000_i64;
        let half = decayed_salience(1.0, now - (30.0 * DAY_MS) as i64, now);
        assert!((half - 0.5).abs() < 0.000_001, "half={half}");
    }

    #[test]
    fn turns_are_isolated_by_user() {
        let mut conn = setup();
        record_turn(&mut conn, "alice", "s1", "我叫小林", "你好，小林。").unwrap();
        record_turn(&mut conn, "bob", "s2", "我叫小王", "你好，小王。").unwrap();
        let alice = list_memories(&conn, "alice", Some("working")).unwrap();
        let bob = list_memories(&conn, "bob", Some("working")).unwrap();
        assert_eq!(alice.len(), 1);
        assert_eq!(bob.len(), 1);
        assert_eq!(alice[0].content, "我叫小林");
        assert_eq!(bob[0].content, "我叫小王");
        assert!(prompt_context(&conn, "alice").unwrap().contains("小林"));
        assert!(!prompt_context(&conn, "alice").unwrap().contains("小王"));
    }

    #[test]
    fn semantic_memory_allows_empty_sources_and_forget_cascades() {
        let mut conn = setup();
        let episode = record_turn(&mut conn, "alice", "s1", "记住我周五交报告", "好。").unwrap();
        // 空来源合法（agent note 直接写入），跳过溯源校验。
        assert!(add_semantic_conn(&conn, "carol", "无来源笔记", &[], 0.9).is_ok());
        assert!(add_semantic_conn(&conn, "bob", "周五交报告", &[episode.clone()], 0.9).is_err());
        add_semantic_conn(&conn, "alice", "周五交报告", &[episode.clone()], 0.9).unwrap();
        add_procedural_conn(
            &conn,
            "alice",
            "交报告",
            &["整理结果".into(), "周五提交".into()],
            &[episode.clone()],
            0.8,
        )
        .unwrap();
        assert_eq!(list_memories(&conn, "alice", Some("semantic")).unwrap().len(), 1);
        assert_eq!(list_memories(&conn, "alice", Some("procedural")).unwrap().len(), 1);
        let audit = forget_memory_conn(&mut conn, "alice", "episode", &episode).unwrap();
        assert!(!audit.is_empty());
        assert!(list_memories(&conn, "alice", Some("semantic")).unwrap().is_empty());
        assert!(list_memories(&conn, "alice", Some("procedural")).unwrap().is_empty());
        assert!(list_memories(&conn, "alice", Some("working")).unwrap().is_empty());
        let audit_count: i64 = conn
            .query_row("SELECT COUNT(*) FROM forget_audit", [], |r| r.get(0))
            .unwrap();
        assert_eq!(audit_count, 1);
        let mut stmt = conn.prepare("PRAGMA table_info(forget_audit)").unwrap();
        let columns = stmt
            .query_map([], |r| r.get::<_, String>(1))
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap();
        assert!(!columns.iter().any(|name| name == "content" || name == "note"));
    }

    #[test]
    fn relationship_events_move_through_repair_and_rapport() {
        let mut conn = setup();
        let state = add_relationship_event_conn(&mut conn, "alice", "conflict", -5.0, None).unwrap();
        assert_eq!(state.stage, "repairing");
        let state = add_relationship_event_conn(&mut conn, "alice", "repair", 2.0, None).unwrap();
        assert_eq!(state.stage, "repairing");
        let mut state = RelationshipState {
            stage: "repairing".into(),
            score: -3.0,
            repair_open: true,
            updated_at: 0,
        };
        for _ in 0..5 {
            state = add_relationship_event_conn(&mut conn, "alice", "positive", 5.0, None).unwrap();
        }
        assert_eq!(state.stage, "familiar");
        assert!(!state.repair_open);
        for _ in 0..8 {
            state = add_relationship_event_conn(&mut conn, "alice", "positive", 5.0, None).unwrap();
        }
        assert_eq!(state.stage, "rapport");
        assert!(state.score >= 60.0);
    }
}
