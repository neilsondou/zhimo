//! 知默桌面端 Tauri 宿主。
//!
//! 前端（Dioxus WASM）通过 Commands 请求后端动作，
//! 后端通过 Events 推送状态：Orb 生命态、信息流、对话消息。
//!
//! 对话路由：自动（规则打分 + 退化输出升级）→ zhimo-tiny / zhimo-medium。

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod actor;
mod agent;
mod alarm;
mod asr;
mod audio;
mod echo;
mod embed;
mod events;
mod facts;
mod foreground;
mod life_core;
mod local_tools;
mod memory;
mod mic;
mod mcp;
mod net;
mod online;
mod prefs;
mod proactive;
mod skills;
mod speaker;
mod tools_ext;
mod tts;
mod voice;
mod voice_lab;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use llama_cpp_2::context::params::LlamaContextParams;
use llama_cpp_2::llama_backend::LlamaBackend;
use llama_cpp_2::llama_batch::LlamaBatch;
use llama_cpp_2::model::params::LlamaModelParams;
use llama_cpp_2::model::{LlamaChatMessage, LlamaModel};
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use superqueue::SuperQueue;
use tauri::{AppHandle, Emitter, Manager};

use events::ChatTurn;

pub(crate) const SYSTEM_PROMPT: &str = "你是知默，一个安静的本地 AI 伙伴。回答简洁、自然、克制，用中文，通常一两句话；复杂问题可以分点说清楚。如果被问到身份，只说自己是知默；不要提到模型名称、参数、训练或厂商。你不能主动提醒、联网搜索、控制电脑、下载文件或发送消息；被问到这些能力时明确说明。涉及事实、日期、测量值和统计数字时必须谨慎；有给定资料时严格按资料回答，没有可靠依据时不要编造精确数值，应明确说明不确定。不要推断或评论实时天气、光线、用户屏幕或现实环境；没有资料就说不知道。";

/// 全局常驻：后端只初始化一次。对话模型常驻；顾问模型按需加载、用完释放以省显存。
struct Engine {
    backend: &'static LlamaBackend,
    models: HashMap<PathBuf, Box<LlamaModel>>,
}
static ENGINE: Mutex<Option<Engine>> = Mutex::new(None);

fn threads() -> i32 {
    std::thread::available_parallelism()
        .map(|n| (n.get() as i32).min(12))
        .unwrap_or(4)
}

pub(crate) fn is_loaded(path: &PathBuf) -> bool {
    ENGINE
        .lock()
        .map(|g| g.as_ref().is_some_and(|e| e.models.contains_key(path)))
        .unwrap_or(false)
}

/// Single shared llama backend for chat + embedding (two backends break CUDA).
pub(crate) fn shared_backend() -> Result<&'static LlamaBackend, String> {
    static B: std::sync::OnceLock<Result<&'static LlamaBackend, String>> = std::sync::OnceLock::new();
    B.get_or_init(|| {
        let backend = LlamaBackend::init().map_err(|e| e.to_string())?;
        eprintln!("[infer] gpu_offload={}", backend.supports_gpu_offload());
        Ok(Box::leak(Box::new(backend)))
    })
    .clone()
}

fn with_loaded<T>(
    path: &PathBuf,
    f: impl FnOnce(&'static LlamaBackend, &LlamaModel) -> Result<T, String>,
) -> Result<T, String> {
    let mut g = ENGINE.lock().map_err(|e| e.to_string())?;
    if g.is_none() {
        let backend = shared_backend()?;
        *g = Some(Engine { backend, models: HashMap::new() });
    }
    let eng = g.as_mut().expect("engine");
    if !eng.models.contains_key(path) {
        let mp = LlamaModelParams::default().with_n_gpu_layers(99);
        let model = LlamaModel::load_from_file(eng.backend, path, &mp)
            .map_err(|e| e.to_string())?;
        eprintln!("[infer] loaded {} layers={} gpu_layers=99", path.display(), model.n_layer());
        eng.models.insert(path.clone(), Box::new(model));
    }
    let backend = eng.backend;
    let model = eng.models.get(path).expect("model");
    f(backend, model)
}

#[derive(Clone, Serialize)]
struct InfoRow {
    icon: String,
    text: String,
}

#[derive(Clone, Debug, Serialize)]
struct SessionInfo {
    id: String,
    title: String,
    summary: String,
    created_at: i64,
    updated_at: i64,
    /// 数据库里是否已有消息；前端用它判断空会话，避免误删。
    has_messages: bool,
}

#[derive(Clone, Serialize, Deserialize, PartialEq)]
struct PersistedMsg {
    role: String,
    content: String,
    bc: bool,
    think: Option<String>,
}

static DB: Mutex<Option<Connection>> = Mutex::new(None);
static SESSION_SEQ: AtomicU64 = AtomicU64::new(1);
static GEN_CANCEL: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// 保证启动初始化只触发一次：命令 `begin_startup` 与 8 秒兜底线程共享此守卫。
static STARTUP_STARTED: AtomicBool = AtomicBool::new(false);

/// Request cancellation of the in-flight text generation (chat interrupt).
pub(crate) fn request_interrupt() {
    GEN_CANCEL.store(true, Ordering::Relaxed);
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn new_session_id() -> String {
    let n = SESSION_SEQ.fetch_add(1, Ordering::Relaxed);
    format!("{:x}-{:x}", now_ms(), n)
}

fn db() -> Result<MutexGuard<'static, Option<Connection>>, String> {
    DB.lock().map_err(|e| e.to_string())
}

/// 会话与消息表结构；内存库与磁盘库共用，保证 smoke 与运行时一致。
fn init_session_schema(conn: &Connection) -> Result<(), String> {
    conn.execute_batch(
        "PRAGMA foreign_keys = ON;
         CREATE TABLE IF NOT EXISTS sessions (
             id TEXT PRIMARY KEY,
             title TEXT NOT NULL,
             created_at INTEGER NOT NULL,
             updated_at INTEGER NOT NULL
         );
         CREATE TABLE IF NOT EXISTS messages (
             id INTEGER PRIMARY KEY AUTOINCREMENT,
             session_id TEXT NOT NULL,
             ordinal INTEGER NOT NULL,
             role TEXT NOT NULL,
             content TEXT NOT NULL,
             bc INTEGER NOT NULL DEFAULT 0,
             think TEXT,
             created_at INTEGER NOT NULL,
             FOREIGN KEY(session_id) REFERENCES sessions(id) ON DELETE CASCADE
         );
         CREATE INDEX IF NOT EXISTS idx_messages_session
             ON messages(session_id, ordinal);
         CREATE TABLE IF NOT EXISTS app_meta (
             key TEXT PRIMARY KEY,
             value TEXT NOT NULL
         );",
    )
    .map_err(|e| e.to_string())?;
    let mut cols = std::collections::HashSet::new();
    {
        let mut stmt = conn.prepare("PRAGMA table_info(sessions)").map_err(|e| e.to_string())?;
        let rows = stmt.query_map([], |r| Ok(r.get::<_, String>(1)?)).map_err(|e| e.to_string())?;
        for name in rows.flatten() {
            cols.insert(name);
        }
    }
    if !cols.contains("archived") {
        conn.execute("ALTER TABLE sessions ADD COLUMN archived INTEGER NOT NULL DEFAULT 0", [])
            .map_err(|e| e.to_string())?;
    }
    if !cols.contains("summary") {
        conn.execute("ALTER TABLE sessions ADD COLUMN summary TEXT NOT NULL DEFAULT ''", [])
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// In-memory DB for headless conversation smoke tests.
pub(crate) fn init_db_in_memory() -> Result<(), String> {
    memory::enable_vec();
    let conn = Connection::open_in_memory().map_err(|e| e.to_string())?;
    init_session_schema(&conn)?;
    memory::init_schema(&conn)?;
    crate::prefs::init_schema(&conn)?;
    crate::speaker::init_schema(&conn)?;
    *db()? = Some(conn);
    Ok(())
}

fn init_db(app: &AppHandle) -> Result<(), String> {
    let dir = app.path().app_data_dir().map_err(|e| e.to_string())?;
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    memory::enable_vec();
    let conn = Connection::open(dir.join("zhimo.db")).map_err(|e| e.to_string())?;
    // WAL 提升流式保存与读取并发；NORMAL 在本地单进程下足够安全。
    let _ = conn.execute_batch("PRAGMA journal_mode=WAL; PRAGMA synchronous=NORMAL;");
    init_session_schema(&conn)?;
    memory::init_schema(&conn)?;
    speaker::init_schema(&conn)?;
    prefs::init_schema(&conn)?;
    life_core::init_schema(&conn)?;
    *DB.lock().map_err(|e| e.to_string())? = Some(conn);
    life_core::init_global();
    Ok(())
}

/// 统一的会话列表查询：带 has_messages，磁盘与 smoke 共用。
fn query_sessions(conn: &Connection) -> Result<Vec<SessionInfo>, String> {
    let mut stmt = conn
        .prepare(
            "SELECT s.id, s.title, s.summary, s.created_at, s.updated_at,
                    EXISTS(SELECT 1 FROM messages m WHERE m.session_id = s.id)
             FROM sessions s WHERE s.archived = 0 ORDER BY s.created_at ASC LIMIT 200",
        )
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map([], |r| {
            Ok(SessionInfo {
                id: r.get(0)?,
                title: r.get(1)?,
                summary: r.get(2)?,
                created_at: r.get(3)?,
                updated_at: r.get(4)?,
                has_messages: r.get::<_, i64>(5)? != 0,
            })
        })
        .map_err(|e| e.to_string())?;
    rows.collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())
}

#[tauri::command]
fn list_sessions(_app: AppHandle) -> Result<Vec<SessionInfo>, String> {
    let mut guard = db()?;
    let conn = guard.as_mut().ok_or("数据库尚未初始化")?;
    query_sessions(conn)
}

#[tauri::command]
fn create_session(_app: AppHandle, title: Option<String>) -> Result<SessionInfo, String> {
    let mut guard = db()?;
    let conn = guard.as_mut().ok_or("数据库尚未初始化")?;
    let id = new_session_id();
    let now = now_ms();
    let title = title.unwrap_or_else(|| "新对话".to_string());
    conn.execute(
        "INSERT INTO sessions(id, title, summary, created_at, updated_at) VALUES(?1, ?2, ?3, ?4, ?5)",
        params![id, title, title.clone(), now, now],
    )
    .map_err(|e| e.to_string())?;
    Ok(SessionInfo {
        id,
        title: title.clone(),
        summary: title,
        created_at: now,
        updated_at: now,
        has_messages: false,
    })
}

#[tauri::command]
fn ensure_home_session(_app: AppHandle, greeting: String) -> Result<SessionInfo, String> {
    let mut guard = db()?;
    let conn = guard.as_mut().ok_or("数据库尚未初始化")?;
    let now = now_ms();
    conn.execute(
        "INSERT INTO sessions(id, title, summary, created_at, updated_at)
         VALUES('home', '知默', '知默', ?1, ?1)
         ON CONFLICT(id) DO NOTHING",
        params![now],
    )
    .map_err(|e| e.to_string())?;
    let greeted: Option<String> = conn
        .query_row("SELECT value FROM app_meta WHERE key = 'home_greeted'", [], |r| r.get(0))
        .ok();
    if greeted.is_none() {
        let count: i64 = conn
            .query_row("SELECT COUNT(*) FROM messages WHERE session_id = 'home'", [], |r| r.get(0))
            .unwrap_or(0);
        if count == 0 {
            conn.execute(
                "INSERT INTO messages(session_id, ordinal, role, content, bc, think, created_at)
                 VALUES('home', 0, 'assistant', ?1, 0, NULL, ?2)",
                params![greeting, now],
            )
            .map_err(|e| e.to_string())?;
        }
        conn.execute(
            "INSERT INTO app_meta(key, value) VALUES('home_greeted', '1')
             ON CONFLICT(key) DO UPDATE SET value = '1'",
            [],
        )
        .map_err(|e| e.to_string())?;
    }
    let (created_at, updated_at): (i64, i64) = conn
        .query_row("SELECT created_at, updated_at FROM sessions WHERE id = 'home'", [], |r| Ok((r.get(0)?, r.get(1)?)))
        .map_err(|e| e.to_string())?;
    let has_messages: i64 = conn
        .query_row("SELECT COUNT(*) FROM messages WHERE session_id = 'home'", [], |r| r.get(0))
        .unwrap_or(0);
    Ok(SessionInfo {
        id: "home".into(),
        title: "知默".into(),
        summary: "知默".into(),
        created_at,
        updated_at,
        has_messages: has_messages != 0,
    })
}

#[tauri::command]
fn load_session(_app: AppHandle, id: String) -> Result<Vec<PersistedMsg>, String> {
    let mut guard = db()?;
    let conn = guard.as_mut().ok_or("数据库尚未初始化")?;
    let mut stmt = conn
        .prepare("SELECT role, content, bc, think FROM messages WHERE session_id = ?1 ORDER BY ordinal ASC")
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map([id], |r| {
            Ok(PersistedMsg {
                role: r.get(0)?,
                content: r.get(1)?,
                bc: r.get::<_, i64>(2)? != 0,
                think: r.get(3)?,
            })
        })
        .map_err(|e| e.to_string())?;
    rows.collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())
}

/// 悬浮预览只取最后几条消息，避免每次划过会话都读取整段历史。
#[tauri::command]
fn preview_session(_app: AppHandle, id: String) -> Result<Vec<PersistedMsg>, String> {
    let mut guard = db()?;
    let conn = guard.as_mut().ok_or("数据库尚未初始化")?;
    let mut stmt = conn
        .prepare("SELECT role, content, bc, think FROM messages WHERE session_id = ?1 ORDER BY ordinal DESC LIMIT 6")
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map([id], |r| {
            Ok(PersistedMsg {
                role: r.get(0)?,
                content: r.get(1)?,
                bc: r.get::<_, i64>(2)? != 0,
                think: r.get(3)?,
            })
        })
        .map_err(|e| e.to_string())?;
    let mut list = rows.collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())?;
    list.reverse();
    Ok(list)
}

#[tauri::command]
fn save_session(
    _app: AppHandle,
    id: String,
    messages: Vec<PersistedMsg>,
) -> Result<SessionInfo, String> {
    let mut guard = db()?;
    let conn = guard.as_mut().ok_or("数据库尚未初始化")?;
    save_session_to(conn, &id, &messages)
}

/// 只更新已存在的会话；删除后的延迟保存不得把会话写回来。
fn save_session_to(
    conn: &mut Connection,
    id: &str,
    messages: &[PersistedMsg],
) -> Result<SessionInfo, String> {
    let tx = conn.transaction().map_err(|e| e.to_string())?;
    let now = now_ms();
    let session_times = tx
        .query_row("SELECT created_at, updated_at FROM sessions WHERE id = ?1", [id], |r| {
            Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?))
        })
        .ok();
    let Some((created, existing_updated)) = session_times else {
        return Err("会话已不存在".into());
    };
    let first_user = messages
        .iter()
        .find(|m| m.role == "user")
        .map(|m| m.content.trim().chars().take(28).collect::<String>())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "新对话".to_string());
    let summary = messages
        .iter()
        .find(|m| m.role == "user")
        .map(|m| m.content.trim().chars().take(120).collect::<String>())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "新对话".to_string());
    let existing = {
        let mut stmt = tx
            .prepare("SELECT role, content, bc, think FROM messages WHERE session_id = ?1 ORDER BY ordinal ASC")
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([id], |r| {
                Ok(PersistedMsg {
                    role: r.get(0)?,
                    content: r.get(1)?,
                    bc: r.get::<_, i64>(2)? != 0,
                    think: r.get(3)?,
                })
            })
            .map_err(|e| e.to_string())?;
        rows.collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())?
    };
    if existing.as_slice() == messages {
        return Ok(SessionInfo {
            id: id.to_string(),
            title: first_user,
            summary,
            created_at: created,
            updated_at: existing_updated,
            has_messages: !existing.is_empty(),
        });
    }
    tx.execute(
        "UPDATE sessions SET title = ?1, summary = ?2, updated_at = ?3 WHERE id = ?4",
        params![first_user, summary, now, id],
    )
    .map_err(|e| e.to_string())?;
    tx.execute("DELETE FROM messages WHERE session_id = ?1", [id])
        .map_err(|e| e.to_string())?;
    for (i, m) in messages.iter().enumerate() {
        tx.execute(
            "INSERT INTO messages(session_id, ordinal, role, content, bc, think, created_at)
             VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![id, i as i64, m.role, m.content, m.bc as i64, m.think, now],
        )
        .map_err(|e| e.to_string())?;
    }
    tx.commit().map_err(|e| e.to_string())?;
    Ok(SessionInfo {
        id: id.to_string(),
        title: first_user,
        summary,
        created_at: created,
        updated_at: now,
        has_messages: !messages.is_empty(),
    })
}

#[tauri::command]
fn delete_session(_app: AppHandle, id: String) -> Result<(), String> {
    let mut guard = db()?;
    let conn = guard.as_mut().ok_or("数据库尚未初始化")?;
    conn.execute("DELETE FROM sessions WHERE id = ?1", [id])
        .map_err(|e| e.to_string())?;
    Ok(())
}

#[tauri::command]
fn archive_session(_app: AppHandle, id: String) -> Result<(), String> {
    let mut guard = db()?;
    let conn = guard.as_mut().ok_or("数据库尚未初始化")?;
    conn.execute("UPDATE sessions SET archived = 1, updated_at = ?1 WHERE id = ?2", params![now_ms(), id])
        .map_err(|e| e.to_string())?;
    Ok(())
}

#[tauri::command]
fn clear_session(_app: AppHandle, id: String) -> Result<(), String> {
    let mut guard = db()?;
    let conn = guard.as_mut().ok_or("数据库尚未初始化")?;
    conn.execute("DELETE FROM messages WHERE session_id = ?1", [&id])
        .map_err(|e| e.to_string())?;
    conn.execute(
        "UPDATE sessions SET summary = '', updated_at = ?1 WHERE id = ?2",
        params![now_ms(), id],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

#[tauri::command]
fn ping() -> String {
    "pong".into()
}

/// User voice samples are the only voice source: project root first, then models/.
/// Long references inflate prefill memory, so the newest sample wins.
pub(crate) fn find_voice_reference() -> Option<PathBuf> {
    let mut bases: Vec<PathBuf> = vec![PathBuf::from("."), PathBuf::from("..")];
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            bases.push(dir.to_path_buf());
            bases.push(dir.join("../.."));
            bases.push(dir.join("../../.."));
        }
    }
    // The user's chosen sample is pinned: always prefer samples/voice.mp3.
    for base in &bases {
        let pinned = base.join("samples").join("voice.mp3");
        if pinned.is_file() {
            return Some(pinned);
        }
    }
    let mut newest: Option<(std::time::SystemTime, PathBuf)> = None;
    for base in bases {
        for dir in [base.clone(), base.join("models"), base.join("voices"), base.join("samples")] {
            let Ok(entries) = std::fs::read_dir(&dir) else { continue };
            for entry in entries.flatten() {
                let path = entry.path();
                let is_audio = path
                    .extension()
                    .and_then(|ext| ext.to_str())
                    .map(|ext| matches!(ext.to_ascii_lowercase().as_str(), "mp3" | "wav" | "flac" | "m4a"))
                    .unwrap_or(false);
                if !is_audio || !path.is_file() {
                    continue;
                }
                let name = path.file_name().and_then(|n| n.to_str()).unwrap_or_default();
                // Chimes and thinking cues are not voice samples.
                if name.starts_with("chime") || name.starts_with("thinking") || name == "ready.wav" {
                    continue;
                }
                let modified = entry
                    .metadata()
                    .and_then(|meta| meta.modified())
                    .unwrap_or(std::time::SystemTime::UNIX_EPOCH);
                if newest.as_ref().map(|(t, _)| modified > *t).unwrap_or(true) {
                    newest = Some((modified, path));
                }
            }
        }
    }
    newest.map(|(_, path)| path)
}

pub(crate) fn find_model(name: &str) -> Option<PathBuf> {    let mut bases: Vec<PathBuf> = vec![
        PathBuf::from("."),
        PathBuf::from(".."),
        PathBuf::from("../.."),
    ];
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            bases.push(dir.to_path_buf());
            bases.push(dir.join("../.."));
            bases.push(dir.join("../../.."));
        }
    }
    for b in bases {
        for sub in ["models", ""] {
            let p = b.join(sub).join(name);
            if p.is_file() {
                return Some(p);
            }
        }
    }
    None
}

#[derive(Clone, Serialize)]
struct ChatModelInfo {
    id: String,
    name: String,
    path: String,
    size: u64,
    supported: bool,
    reason: String,
    active: bool,
}

/// 只做“理论上可用”的检测：GGUF 魔数 + 版本 + 非嵌入/投影模型。
fn gguf_supported(path: &std::path::Path) -> Result<(), String> {
    let meta = std::fs::metadata(path).map_err(|_| "文件不存在".to_string())?;
    if !meta.is_file() {
        return Err("不是文件".into());
    }
    if meta.len() < 1_000_000 {
        return Err("文件过小，可能不是完整模型".into());
    }
    let lower = path.file_name().unwrap_or_default().to_string_lossy().to_lowercase();
    if lower.contains("bge") || lower.contains("embed") || lower.contains("mmproj") {
        return Err("这是嵌入/投影模型，不能直接对话".into());
    }
    let mut file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let mut head = [0u8; 8];
    use std::io::Read;
    file.read_exact(&mut head).map_err(|_| "读取文件头失败".to_string())?;
    if &head[0..4] != b"GGUF" {
        return Err("不是 GGUF 文件".into());
    }
    let version = u32::from_le_bytes([head[4], head[5], head[6], head[7]]);
    if version != 2 && version != 3 {
        return Err(format!("GGUF 版本 {version} 暂不支持"));
    }
    Ok(())
}

fn model_scan_dirs() -> Vec<PathBuf> {
    let mut dirs = vec![PathBuf::from("models")];
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            dirs.push(dir.join("models"));
            dirs.push(dir.join("../models"));
            dirs.push(dir.join("../../models"));
        }
    }
    let mut seen = std::collections::HashSet::new();
    dirs.into_iter()
        .filter_map(|dir| std::fs::canonicalize(dir).ok())
        .filter(|dir| seen.insert(dir.clone()))
        .collect()
}

fn scan_gguf(dir: &std::path::Path, depth: usize, out: &mut Vec<PathBuf>) {
    if depth > 2 {
        return;
    }
    let Ok(read) = std::fs::read_dir(dir) else { return };
    for entry in read.flatten() {
        let path = entry.path();
        if path.is_dir() {
            scan_gguf(&path, depth + 1, out);
        } else if path.extension().map(|e| e.eq_ignore_ascii_case("gguf")).unwrap_or(false) {
            out.push(path);
        }
    }
}

fn chat_model_infos() -> Vec<ChatModelInfo> {
    let configured = prefs::get_or("chat.model_path", "");
    let preferred = if configured.trim().is_empty() {
        find_model("zhimo-tiny.gguf").and_then(|p| std::fs::canonicalize(p).ok())
    } else {
        std::fs::canonicalize(configured.trim()).ok()
    };
    let mut files = Vec::new();
    for dir in model_scan_dirs() {
        scan_gguf(&dir, 0, &mut files);
    }
    let mut seen = std::collections::HashSet::new();
    files.retain(|path| std::fs::canonicalize(path).map(|p| seen.insert(p)).unwrap_or(false));
    let mut rows = files
        .into_iter()
        .filter_map(|path| {
            let canonical = std::fs::canonicalize(&path).ok()?;
            let meta = std::fs::metadata(&canonical).ok()?;
            let supported = gguf_supported(&canonical);
            Some(ChatModelInfo {
                id: canonical.display().to_string(),
                name: canonical
                    .file_stem()
                    .map(|s| s.to_string_lossy().to_string())
                    .unwrap_or_else(|| "model".into()),
                path: canonical.display().to_string(),
                size: meta.len(),
                supported: supported.is_ok(),
                reason: supported.err().unwrap_or_else(|| "GGUF 有效，可尝试对话".into()),
                active: preferred.as_ref() == Some(&canonical),
            })
        })
        .collect::<Vec<_>>();
    rows.sort_by(|a, b| {
        b.supported
            .cmp(&a.supported)
            .then(b.active.cmp(&a.active))
            .then(a.name.cmp(&b.name))
    });
    rows
}

#[tauri::command]
fn chat_model_list() -> Vec<ChatModelInfo> {
    chat_model_infos()
}

#[tauri::command]
fn chat_model_set(path: String) -> Result<String, String> {
    if path.trim().is_empty() {
        let _ = prefs::set("chat.model_path", "");
        return Ok(String::new());
    }
    let canonical = std::fs::canonicalize(path.trim()).map_err(|_| "模型文件不存在".to_string())?;
    gguf_supported(&canonical)?;
    prefs::set("chat.model_path", &canonical.display().to_string())?;
    Ok(canonical.display().to_string())
}

/// 选择的基础聊天模型；无效或未配置时回退到 zhimo-tiny。
pub(crate) fn active_chat_model() -> Option<PathBuf> {
    let configured = prefs::get_or("chat.model_path", "");
    if !configured.trim().is_empty() {
        let path = PathBuf::from(configured.trim());
        if gguf_supported(&path).is_ok() {
            return Some(path);
        }
    }
    find_model("zhimo-tiny.gguf")
}

/// 自动路由打分：长度、问句、结构、任务与推理关键词；
/// 事实类提问（多高/多少/什么时候/是什么…）直接倾向 medium；
/// 情绪/闲聊词降权。≥4 交给 zhimo-medium，否则 zhimo-tiny。
pub(crate) fn complexity(text: &str) -> (u32, &'static str) {
    const STRONG: &[&str] = &[
        "分析", "解释", "推导", "证明", "原理", "算法", "架构", "方案", "设计",
        "优化", "比较", "对比", "区别", "总结", "翻译", "计算", "评估", "推理",
        "为什么", "如何实现", "怎么实现", "步骤", "教程", "机制", "注意力", "策略",
    ];
    const WEAK: &[&str] = &["代码", "报错", "bug", "函数", "接口", "数据", "公式", "并发"];
    const STRUCT: &[&str] = &[
        "首先", "其次", "然后", "最后", "第一", "第二", "第三", "```", "1.", "2.", "3.", "一、", "二、",
    ];
    const TASK: &[&str] = &[
        "写一份", "写个", "起草", "列个", "清单", "计划", "大纲", "整理", "汇总", "表格", "报告",
    ];
    const PERSONA: &[&str] = &[
        "想你", "难过", "分手", "失眠", "睡不着", "晚安", "早安", "抱抱", "陪我", "好累",
        "开心", "哭了", "害怕", "孤独", "喜欢你", "爱你", "在吗", "记得我", "你是谁", "你叫什么",
    ];
    // 事实/知识类提问：一句话也值得交给 medium
    const FACT: &[&str] = &[
        "多高", "多长", "多少", "多久", "多远", "多大", "多重", "多快", "几岁", "几年",
        "几点", "哪年", "哪国", "哪个国家", "什么时候", "是什么", "什么是", "为什么",
        "如何", "是谁", "哪座山", "哪里", "哪种",
    ];
    // 明确的能力型任务：即使很短也交给 medium
    const COMPLEX: &[&str] = &[
        "写代码", "编程", "python", "javascript", "rust", "sql", "数学题", "计算题",
        "翻译", "润色", "扩写", "缩写", "改写", "推荐", "介绍", "讲解", "科普",
        "总结", "对比", "评估", "分析", "方案", "报错", "bug",
    ];
    // 随口一问（不升级）
    const CASUAL_Q: &[&str] = &["什么", "怎么", "干什么", "吗", "呢"];

    let low = text.to_lowercase();
    let n = text.chars().count();
    let q = text.matches('?').count() + text.matches('？').count();
    let mut s: i32 = 0;

    s += match n { ..=24 => 0, ..=60 => 1, ..=140 => 2, ..=300 => 3, _ => 4 };
    s += q.min(3) as i32;
    let lines = text.lines().count();
    if lines >= 3 { s += 2; } else if lines == 2 { s += 1; }
    let strong = STRONG.iter().filter(|k| low.contains(*k)).count().min(3);
    s += (strong * 2) as i32;
    s += WEAK.iter().filter(|k| low.contains(*k)).count().min(2) as i32;
    s += STRUCT.iter().filter(|k| low.contains(*k)).count().min(3) as i32;
    s += (TASK.iter().filter(|k| low.contains(*k)).count().min(2) * 2) as i32;
    let fact = FACT.iter().filter(|k| low.contains(*k)).count();
    let complex = COMPLEX.iter().filter(|k| low.contains(*k)).count();
    s += (fact.min(1) * 4) as i32;
    s += (complex.min(1) * 4) as i32;
    s += CASUAL_Q.iter().filter(|k| low.contains(*k)).count().min(1) as i32;
    s -= (PERSONA.iter().filter(|k| low.contains(*k)).count().min(2) * 2) as i32;
    if n <= 10 && q == 0 && strong == 0 && fact == 0 && complex == 0 { s -= 1; }

    let score = s.max(0) as u32;
    (score, if score >= 4 { "zhimo-medium" } else { "zhimo-tiny" })
}

/// 输出退化的保守判定：空、同字符长连、短语连续复读。
/// 用于自动路由的“先答再验”回退，正常短回复不会误伤。
pub(crate) fn looks_degenerate(text: &str) -> bool {
    let t = text.trim();
    if t.is_empty()
        || t.contains("/dev/null")
        || t.contains("<|")
        || t.chars().any(char::is_control)
        || (t.contains("[bc]") && !t.contains("[/bc]"))
    {
        return true;
    }
    let cs: Vec<char> = t.chars().collect();
    let mut run = 1;
    for i in 1..cs.len() {
        if cs[i] == cs[i - 1] {
            run += 1;
            if run >= 8 {
                return true;
            }
        } else {
            run = 1;
        }
    }
    for plen in 2..=6usize {
        if cs.len() < plen * 3 {
            continue;
        }
        let tail = &cs[cs.len() - plen..];
        let mut reps = 1;
        let mut end = cs.len() - plen;
        while end >= plen && &cs[end - plen..end] == tail {
            reps += 1;
            end -= plen;
            if reps >= 3 {
                return true;
            }
        }
    }
    false
}

/// 只保留最近 16 轮，单轮截断，避免上下文膨胀。
pub(crate) fn trim_history(history: Vec<ChatTurn>) -> Vec<ChatTurn> {
    let mut h: Vec<ChatTurn> = history
        .into_iter()
        .filter(|t| !t.content.trim().is_empty())
        .map(|t| ChatTurn {
            role: t.role,
            content: t.content.chars().take(400).collect(),
        })
        .collect();
    if h.len() > 16 {
        h = h.split_off(h.len() - 16);
    }
    h
}

pub(crate) fn generate(
    model_path: &PathBuf,
    history: &[ChatTurn],
    text: &str,
    max_gen: usize,
    use_template: bool,
) -> Result<String, String> {
    generate_with_system(model_path, history, text, max_gen, use_template, SYSTEM_PROMPT)
}

pub(crate) fn generate_with_system(
    model_path: &PathBuf,
    history: &[ChatTurn],
    text: &str,
    max_gen: usize,
    use_template: bool,
    system_prompt: &str,
) -> Result<String, String> {
    generate_with_system_stream(
        model_path,
        history,
        text,
        max_gen,
        use_template,
        system_prompt,
        &mut |_| {},
    )
}

pub(crate) fn generate_with_system_stream(
    model_path: &PathBuf,
    history: &[ChatTurn],
    text: &str,
    max_gen: usize,
    use_template: bool,
    system_prompt: &str,
    on_delta: &mut dyn FnMut(&str),
) -> Result<String, String> {
    GEN_CANCEL.store(false, Ordering::Relaxed);
    with_loaded(model_path, |backend, model| {
        let prompt = if use_template {
            let tmpl = model.chat_template(None).map_err(|e| e.to_string())?;
            let mut msgs: Vec<LlamaChatMessage> = Vec::new();
            msgs.push(
                LlamaChatMessage::new("system".into(), system_prompt.into())
                    .map_err(|e| e.to_string())?,
            );
            for h in history {
                let role = if h.role == "assistant" { "assistant" } else { "user" };
                msgs.push(
                    LlamaChatMessage::new(role.into(), h.content.clone())
                        .map_err(|e| e.to_string())?,
                );
            }
            msgs.push(
                LlamaChatMessage::new("user".into(), text.into()).map_err(|e| e.to_string())?,
            );
            let mut p = model
                .apply_chat_template(&tmpl, &msgs, true)
                .map_err(|e| e.to_string())?;
            // 模板在 enable_thinking=false 时会预填空 think 块；这里直接补上，跳过思考
            p.push_str("<think>\n\n</think>\n\n");
            p
        } else {
            // 与 zhimo-tiny 训练格式一致：无 think 脚手架、单轮
            format!("<|im_start|>user\n{text}<|im_end|>\n<|im_start|>assistant\n")
        };

        let n_ctx: i32 = if use_template { 4096 } else { 2048 };
        let ctxp = LlamaContextParams::default()
            .with_n_ctx(std::num::NonZeroU32::new(n_ctx as u32))
            .with_n_threads(threads())
            .with_n_threads_batch(threads());
        let mut ctx = model.new_context(backend, ctxp).map_err(|e| e.to_string())?;
        let vocab = model.vocab();

        let mut tokens = vocab.tokenize(prompt.as_bytes(), true, true);
        let keep = (n_ctx as usize).saturating_sub(max_gen + 16);
        if tokens.len() > keep {
            tokens = tokens.split_off(tokens.len() - keep);
        }
        if tokens.is_empty() {
            return Err("分词失败".into());
        }
        let mut batch = LlamaBatch::new(n_ctx as usize, 1);
        for (i, tok) in tokens.iter().enumerate() {
            let last = i == tokens.len() - 1;
            batch.add(*tok, i as i32, &[0], last).map_err(|e| e.to_string())?;
        }
        ctx.decode(&mut batch).map_err(|e| e.to_string())?;

        // 逐 token 的字节先累积；只在 UTF-8 完整字符边界回调，绝不拆坏汉字
        let mut out: Vec<u8> = Vec::new();
        let mut decoded_upto = 0usize;
        let mut n_cur = tokens.len() as i32;
        let mut recent: Vec<i32> = Vec::new();
        // top-p 采样：比纯贪心更自然，避免复读与死板
        let (temp, top_p) = if use_template { (0.6f32, 0.92f32) } else { (0.72f32, 0.92f32) };
        const PENALTY: f32 = 1.25;
        let mut seed = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(0x2545_F491_4F6C_DD1D)
            | 1;
        for _ in 0..max_gen {
            if GEN_CANCEL.load(Ordering::Relaxed) {
                break;
            }
            let mut cands: Vec<(llama_cpp_2::token::LlamaToken, f32)> = ctx
                .candidates_ith(batch.n_tokens() - 1)
                .map(|c| {
                    let id = c.id();
                    let mut logit = c.logit();
                    if recent.contains(&id.0) {
                        logit = if logit > 0.0 { logit / PENALTY } else { logit * PENALTY };
                    }
                    (id, logit)
                })
                .collect();
            if cands.is_empty() {
                return Err("无候选 token".into());
            }
            cands.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
            let top = cands[0].1;
            let mut probs: Vec<f32> =
                cands.iter().map(|(_, l)| ((l - top) / temp).exp()).collect();
            let sum: f32 = probs.iter().sum();
            for p in probs.iter_mut() {
                *p /= sum;
            }
            let mut acc = 0.0f32;
            let mut cut = probs.len();
            for (i, p) in probs.iter().enumerate() {
                acc += *p;
                if acc >= top_p {
                    cut = i + 1;
                    break;
                }
            }
            let total: f32 = probs[..cut].iter().sum();
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            let r = ((seed >> 11) as f64 / (1u64 << 53) as f64) as f32 * total;
            let mut next = cands[0].0;
            let mut walked = 0.0f32;
            for (i, (id, _)) in cands[..cut].iter().enumerate() {
                walked += probs[i];
                if r <= walked {
                    next = *id;
                    break;
                }
            }
            recent.push(next.0);
            if recent.len() > 48 {
                recent.remove(0);
            }
            if vocab.is_eog(next) {
                break;
            }
            out.extend_from_slice(&vocab.token_to_piece(next, true, None));
            let pending = &out[decoded_upto..];
            match std::str::from_utf8(pending) {
                Ok(valid) => {
                    let visible = valid.split("<|im_end|>").next().unwrap_or("");
                    if !visible.is_empty() {
                        on_delta(visible);
                    }
                    decoded_upto = out.len();
                }
                Err(error) => {
                    let valid_len = error.valid_up_to();
                    if valid_len > 0 {
                        if let Ok(valid) = std::str::from_utf8(&pending[..valid_len]) {
                            let visible = valid.split("<|im_end|>").next().unwrap_or("");
                            if !visible.is_empty() {
                                on_delta(visible);
                            }
                        }
                        decoded_upto += valid_len;
                    }
                    if let Some(invalid) = error.error_len() {
                        decoded_upto += invalid;
                    }
                }
            }
            if String::from_utf8_lossy(&out).contains("<|im_end|>") {
                break;
            }
            batch.clear();
            batch.add(next, n_cur, &[0], true).map_err(|e| e.to_string())?;
            n_cur += 1;
            ctx.decode(&mut batch).map_err(|e| e.to_string())?;
        }
        Ok(clean_output(&String::from_utf8_lossy(&out)))
    })
}

/// 去掉模型自带的口头 think 块与结束符。
fn clean_output(raw: &str) -> String {
    let mut text = raw.replace("<|im_end|>", "");
    // 外部不出现底座模型名
    for (from, to) in [
        ("Qwen3.5", "知默"),
        ("Qwen3", "知默"),
        ("Qwen2.5", "知默"),
        ("Qwen2", "知默"),
        ("Qwen", "知默"),
        ("qwen", "知默"),
        ("通义千问", "知默"),
    ] {
        text = text.replace(from, to);
    }
    while let Some(i) = text.find("<think>") {
        if let Some(j) = text[i..].find("</think>") {
            text.replace_range(i..i + j + "</think>".len(), "");
        } else {
            text.replace_range(i..i + "<think>".len(), "");
            break;
        }
    }
    text.replace("</think>", "").trim().to_string()
}

#[tauri::command]
async fn voice_start(app: AppHandle, session_id: String, greet: bool) -> Result<(), String> {
    // Run device init off the UI thread so the button never blocks the frontend.
    tauri::async_runtime::spawn_blocking(move || voice::voice_start(app, session_id, greet))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
fn voice_stop(app: AppHandle) -> Result<(), String> {
    let _ = app;
    voice::voice_stop("语音对话已停止");
    Ok(())
}

#[tauri::command]
fn voice_switch(app: AppHandle, session_id: String) {
    let _ = app;
    voice::switch_session(&session_id);
}

#[tauri::command]
fn voice_status() -> serde_json::Value {
    serde_json::json!({
        "active": voice::active_session().is_some(),
        "tts_ready": tts::is_ready(),
        "first_packet_ms": tts::first_packet_ms(),
    })
}

#[tauri::command]
fn prefs_get() -> serde_json::Value {
    prefs::all()
}

#[tauri::command]
fn prefs_set(key: String, value: String) -> Result<(), String> {
    match key.as_str() {
        "wake.enabled" => {
            prefs::set(&key, if value == "1" { "1" } else { "0" })?;
            voice::apply_wake_settings();
        }
        "wake.word" => {
            let trimmed = value.trim().chars().take(12).collect::<String>();
            if trimmed.is_empty() {
                return Err("唤醒词不能为空".into());
            }
            prefs::set(&key, &trimmed)?;
            voice::apply_wake_settings();
        }
        _ => prefs::set(&key, &value)?,
    }
    Ok(())
}

#[tauri::command]
fn skills_list() -> Vec<serde_json::Value> {
    skills::SKILLS
        .iter()
        .map(|s| serde_json::json!({ "id": s.id, "name": s.name, "desc": s.desc }))
        .collect()
}

#[tauri::command]
fn mcp_list() -> Vec<serde_json::Value> {
    mcp::servers()
        .iter()
        .map(|s| serde_json::json!({ "name": s.name, "command": s.command, "args": s.args }))
        .collect()
}

#[tauri::command]
fn mcp_tools() -> Vec<serde_json::Value> {
    mcp::list_tools()
        .into_iter()
        .map(|(s, n, d)| serde_json::json!({ "server": s, "tool": n, "desc": d }))
        .collect()
}

#[tauri::command]
fn mcp_add(name: String, command: String, args: Vec<String>) -> Result<(), String> {
    let mut list = mcp::servers();
    list.retain(|s| s.name != name);
    list.push(mcp::Server { name, command, args });
    let json = serde_json::to_string(&list.iter().map(|s| serde_json::json!({ "name": s.name, "command": s.command, "args": s.args })).collect::<Vec<_>>()).map_err(|e| e.to_string())?;
    prefs::set("mcp.servers", &json)
}

#[tauri::command]
fn mcp_remove(name: String) -> Result<(), String> {
    let mut list = mcp::servers();
    list.retain(|s| s.name != name);
    let json = serde_json::to_string(&list.iter().map(|s| serde_json::json!({ "name": s.name, "command": s.command, "args": s.args })).collect::<Vec<_>>()).map_err(|e| e.to_string())?;
    prefs::set("mcp.servers", &json)
}

#[tauri::command]
fn interrupt_reply() {
    request_interrupt();
    let _ = tts::interrupt();
}

#[tauri::command]
fn agent_set_enabled(on: bool) {
    agent::set_enabled(on);
    let _ = prefs::set("agent.enabled", if on { "1" } else { "0" });
}

#[tauri::command]
fn agent_status() -> serde_json::Value {
    serde_json::json!({
        "enabled": agent::enabled(),
        "online": net::online(),
    })
}

#[tauri::command]
fn todo_add(content: String, due_at: Option<i64>) -> Result<String, String> {
    memory::todo_add("local-user", &content, due_at)
}

#[tauri::command]
fn todo_done(id: String, done: bool) -> Result<(), String> {
    memory::todo_set_done(&id, done)
}

#[tauri::command]
fn todo_list() -> Vec<String> {
    memory::todo_open("local-user")
}

#[tauri::command]
fn todo_items() -> Vec<memory::TodoItem> {
    memory::todo_items("local-user")
}

#[tauri::command]
fn todo_remove(id: String) -> Result<(), String> {
    memory::todo_remove(&id)
}

#[tauri::command]
fn todo_update(id: String, content: String, due_at: Option<i64>) -> Result<(), String> {
    memory::todo_update(&id, &content, due_at)
}

#[tauri::command]
fn local_file_read(path: String) -> Result<String, String> {
    tools_ext::read_rooted_file(&path)
}

#[tauri::command]
fn local_file_write(path: String, content: String) -> Result<String, String> {
    tools_ext::write_rooted_file(&path, &content)
}

#[tauri::command]
fn local_open_path(path: String) -> Result<(), String> {
    tools_ext::open_rooted_path(&path)
}

#[tauri::command]
async fn api_test(base: String, key: String, model: String) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || online::test_connection(&base, &key, &model))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
fn speaker_status() -> serde_json::Value {
    speaker::status()
}

#[tauri::command]
fn speaker_list() -> Vec<serde_json::Value> {
    speaker::list()
}

#[tauri::command]
fn speaker_remove(id: i64) -> Result<(), String> {
    speaker::remove(id)
}

#[tauri::command]
fn speaker_set_enabled(on: bool) -> Result<(), String> {
    speaker::set_enabled(on)
}

#[tauri::command]
fn speaker_forget() -> Result<(), String> {
    speaker::forget()
}

#[tauri::command]
async fn speaker_enroll(name: String) -> Result<serde_json::Value, String> {
    tauri::async_runtime::spawn_blocking(move || speaker::enroll_from_mic(&name))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
fn tts_set_voice(name: String) -> Result<(), String> {
    tts::set_voice(&name)
}

#[tauri::command]
fn tts_set_reference(path: String) -> Result<(), String> {
    tts::set_reference(&path)
}

#[tauri::command]
fn tts_set_source(source: String) -> Result<(), String> {
    tts::set_source(&source)
}

#[tauri::command]
fn tts_voice_info() -> serde_json::Value {
    serde_json::json!({
        "reference": tts::reference_path(),
        "ready": tts::is_ready(),
        "first_packet_ms": tts::first_packet_ms(),
    })
}

#[tauri::command]
fn tts_rescan_reference() -> Result<serde_json::Value, String> {
    let path = tts::reference_path();
    if path.is_empty() {
        return Err("未找到音色样本".into());
    }
    tts::set_reference(&path)?;
    Ok(serde_json::json!({ "reference": path }))
}

#[tauri::command]
fn tts_speak(text: String) -> Result<(), String> {
    tts::speak(&text).map(|_| ())
}

#[tauri::command]
fn tts_stop(app: AppHandle) -> Result<(), String> {
    let _ = app;
    tts::stop();
    Ok(())
}

struct AppState {
    bus: SuperQueue,
}

#[derive(Clone, Serialize)]
struct StartupProgress {
    step: String,
    text: String,
}

#[derive(Clone, Serialize)]
struct StartupError {
    message: String,
}

fn startup_log(app: &AppHandle, step: &str, text: &str) {
    let Ok(dir) = app.path().app_data_dir() else { return };
    let logs = dir.join("logs");
    let _ = std::fs::create_dir_all(&logs);
    let line = format!("{} [{}] {}\n", now_ms(), step, text);
    use std::io::Write;
    if let Ok(mut file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(logs.join("startup.log"))
    {
        let _ = file.write_all(line.as_bytes());
    }
}

fn emit_progress(app: &AppHandle, step: &str, text: &str) {
    startup_log(app, step, text);
    let _ = app.emit("startup-progress", StartupProgress { step: step.into(), text: text.into() });
}

/// 分步初始化：数据库 → 事件总线 → 推理后端 → tiny 预加载 → TTS 预加载；
/// 每步推进时向前端推送 `startup-progress`，任一失败由调用方推送 `startup-error`。
fn run_startup(app: &AppHandle, bus: &SuperQueue) -> Result<(), String> {
    emit_progress(app, "db", "正在初始化数据库…");
    init_db(app)?;

    emit_progress(app, "bus", "正在启动事件总线…");
    start_services_once(app, bus);

    emit_progress(app, "backend", "正在初始化推理后端…");
    shared_backend()?;

    emit_progress(app, "tiny", "正在预加载对话模型…");
    let tiny = find_model("zhimo-tiny.gguf")
        .ok_or_else(|| "未找到 zhimo-tiny.gguf 模型".to_string())?;
    with_loaded(&tiny, |_, _| Ok(()))?;

    emit_progress(app, "tts", "正在加载语音模型…");
    crate::tts::warmup()?;

    emit_progress(app, "ready", "初始化完成");
    Ok(())
}

/// 后台服务只启动一次，避免 `startup_retry` 重复拉起 actor 与调度线程。
fn start_services_once(app: &AppHandle, bus: &SuperQueue) {
    static ONCE: std::sync::Once = std::sync::Once::new();
    let bus = bus.clone();
    let app = app.clone();
    ONCE.call_once(move || {
        actor::spawn_inference_actor(bus.clone());
        actor::spawn_ui_bridge(bus.clone(), app.clone());
        life_core::spawn(bus.clone());
        memory::spawn_decay_scheduler();
        memory::spawn_consolidation_scheduler();
        online::spawn_health_monitor();
        net::spawn_monitor();
        agent::set_enabled(prefs::get_or("agent.enabled", "1") == "1");
        agent::spawn(bus.clone());
    });
}

/// 初始化成功后的收尾：预热资源、播放提示音、推送初始状态。
fn post_startup(app: &AppHandle) {
    let warm_app = app.clone();
    std::thread::spawn(move || {
        let _ = voice::warmup_assets(&warm_app);
    });
    std::thread::spawn(|| {
        std::thread::sleep(std::time::Duration::from_millis(600));
        let _ = tts::play_sound("chime");
    });
    voice::apply_wake_settings();
    let _ = app.emit("orb-state", life_core::orb_event());
    let _ = app.emit(
        "info-row",
        InfoRow { icon: "·".into(), text: "已启动 · 完全本地".into() },
    );
    let (icon, text) = if online::configured() {
        ("◆", format!("在线顾问已配置 · {}", online::model()))
    } else {
        ("▲", "在线顾问未配置 · 仅 zhimo-tiny 本地回答".to_string())
    };
    let _ = app.emit("info-row", InfoRow { icon: icon.into(), text });
}

/// 在独立线程执行初始化，避免阻塞 splash 渲染；成功后显示 main 并关闭 splash。
/// splash 至少可见 1200ms，避免初始化过快导致启动图一闪而过。
fn spawn_startup(app: AppHandle, bus: SuperQueue) {
    std::thread::spawn(move || {
        let started = Instant::now();
        match run_startup(&app, &bus) {
            Ok(()) => {
                let min_visible = Duration::from_millis(1200);
                let elapsed = started.elapsed();
                if elapsed < min_visible {
                    std::thread::sleep(min_visible - elapsed);
                }
                if let Some(main) = app.get_webview_window("main") {
                    let _ = main.show();
                }
                if let Some(splash) = app.get_webview_window("splash") {
                    let _ = splash.close();
                }
                post_startup(&app);
            }
            Err(message) => {
                startup_log(&app, "error", &message);
                let _ = app.emit("startup-error", StartupError { message });
            }
        }
    });
}

#[tauri::command]
fn alarm_add(label: String, at_ms: i64) -> Result<serde_json::Value, String> {
    alarm::add(&label, at_ms)
}

#[tauri::command]
fn alarm_update(id: String, label: String, at_ms: i64) -> Result<serde_json::Value, String> {
    alarm::update(&id, &label, at_ms)
}

#[tauri::command]
fn alarm_list() -> Vec<serde_json::Value> {
    alarm::list()
}

#[tauri::command]
fn alarm_remove(id: String) -> Result<(), String> {
    alarm::remove(&id)
}

#[tauri::command]
fn startup_retry(app: AppHandle, state: tauri::State<'_, AppState>) -> Result<(), String> {
    spawn_startup(app, state.bus.clone());
    Ok(())
}

/// 前端 splash 视图就绪（监听器注册完成）后调用，触发初始化；重复调用仅首次生效。
#[tauri::command]
fn begin_startup(app: AppHandle, state: tauri::State<'_, AppState>) -> Result<(), String> {
    if !STARTUP_STARTED.swap(true, Ordering::SeqCst) {
        spawn_startup(app, state.bus.clone());
    }
    Ok(())
}

#[tauri::command]
fn app_exit(app: AppHandle) -> Result<(), String> {
    app.exit(0);
    Ok(())
}

#[tauri::command]
fn open_logs_dir(app: AppHandle) -> Result<(), String> {
    let dir = app
        .path()
        .app_data_dir()
        .map_err(|e| e.to_string())?
        .join("logs");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    #[cfg(windows)]
    {
        std::process::Command::new("explorer")
            .arg(&dir)
            .spawn()
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Tauri 命令只负责把用户消息送入类型化事件总线；推理由 Actor 顺序处理。
#[tauri::command]
async fn send_message(
    text: String,
    model: Option<String>,
    history: Option<Vec<ChatTurn>>,
    session_id: Option<String>,
    user_key: Option<String>,
    state: tauri::State<'_, AppState>,
) -> Result<String, String> {
    let (tx, rx) = std::sync::mpsc::channel();
    let sender = state.bus.create_actor();
    sender
        .send_single(events::UserMessage {
            text,
            model: model.unwrap_or_else(|| "auto".into()),
            history: history.unwrap_or_default(),
            session_id: session_id.unwrap_or_default(),
            user_key: user_key.unwrap_or_else(|| "local-user".into()),
            reply: tx,
        })
        .map_err(|e| e.to_string())?;
    tauri::async_runtime::spawn_blocking(move || rx.recv().map_err(|e| e.to_string()))
        .await
        .map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests {
    use super::{complexity, find_model, looks_degenerate};

    #[test]
    fn short_input_routes_to_tiny() {
        assert_eq!(complexity("在吗。").1, "zhimo-tiny");
        assert_eq!(complexity("晚安。").1, "zhimo-tiny");
        assert_eq!(complexity("今天写了一天代码，脑子有点空").1, "zhimo-tiny");
    }

    #[test]
    fn tech_question_routes_to_medium() {
        let (score, route) = complexity("帮我分析这段代码为什么会报错？有没有优化思路。");
        assert!(score >= 5, "score={score}");
        assert_eq!(route, "zhimo-medium");
    }

    #[test]
    fn structured_task_routes_to_medium() {
        let (score, route) = complexity(
            "帮我写一份周报：第一，本周进展；第二，风险点；第三，下周计划。",
        );
        assert!(score >= 5, "score={score}");
        assert_eq!(route, "zhimo-medium");
    }

    #[test]
    fn fact_question_routes_to_medium() {
        assert_eq!(complexity("喜马拉雅山多高").1, "zhimo-medium");
        assert_eq!(complexity("珠穆朗玛峰在哪个国家").1, "zhimo-medium");
        assert_eq!(complexity("什么是量子纠缠").1, "zhimo-medium");
        assert_eq!(complexity("你在干什么").1, "zhimo-tiny");
        assert_eq!(complexity("你想我吗").1, "zhimo-tiny");
    }

    #[test]
    fn long_emotional_stays_tiny() {
        let (score, route) =
            complexity("今天工作真的好累，想你，想早点睡，晚安。");
        assert!(score < 5, "score={score}");
        assert_eq!(route, "zhimo-tiny");
    }

    #[test]
    fn degenerate_output_detected() {
        assert!(looks_degenerate(""));
        assert!(looks_degenerate("在。在。在。"));
        assert!(looks_degenerate("好啊啊啊啊啊啊啊啊"));
        assert!(!looks_degenerate("在。"));
        assert!(!looks_degenerate("先放空一会儿。不急。"));
        assert!(looks_degenerate("[bc]嗯 /dev/null"));
        assert!(looks_degenerate("[bc]嗯"));
        assert_eq!(complexity("帮我写代码").1, "zhimo-medium");
        assert_eq!(complexity("把这段话翻译成英文").1, "zhimo-medium");
    }

    #[test]
    fn missing_model_returns_none() {
        assert!(find_model("__definitely_missing__.gguf").is_none());
    }

    #[test]
    #[ignore]
    fn generate_smoke_tiny() {
        let p = find_model("zhimo-tiny.gguf").expect("tiny 模型不存在");
        let out = super::generate(&p, &[], "你好", 32, false).expect("tiny 生成失败");
        println!("tiny => {out}");
        assert!(!out.trim().is_empty());
    }

    #[test]
    #[ignore]
    fn embed_then_tiny_still_generates() {
        // Reproduces the P7 path: embedding runs before tiny generation.
        let _ = crate::embed::embed("用户喜欢下雨天喝热茶");
        let p = find_model("zhimo-tiny.gguf").expect("tiny 模型不存在");
        let out = super::generate(&p, &[], "你好", 32, true).expect("tiny 生成失败");
        println!("tiny-after-embed => {out}");
        assert!(!out.trim().is_empty());
    }

    #[test]
    fn strips_think_blocks() {
        use super::clean_output;
        assert_eq!(clean_output("<think>\n\n</think>\n\n在。"), "在。");
        assert_eq!(clean_output("先说结论。"), "先说结论。");
        assert_eq!(clean_output("<think>推理</think>答复<|im_end|>"), "答复");
        assert_eq!(clean_output("我是 Qwen3.5，一个模型"), "我是 知默，一个模型");
    }
}

#[cfg(windows)]
fn acquire_single_instance() -> bool {
    use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS};
    use windows_sys::Win32::System::Threading::CreateMutexW;
    let name: Vec<u16> = "Local\\ZhimoDesktopSingleInstance\0".encode_utf16().collect();
    let handle = unsafe { CreateMutexW(std::ptr::null(), 0, name.as_ptr()) };
    if handle.is_null() {
        return true;
    }
    if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
        unsafe { CloseHandle(handle) };
        return false;
    }
    std::mem::forget(handle);
    true
}

#[cfg(not(windows))]
fn acquire_single_instance() -> bool {
    true
}

fn main() {
    let headless = std::env::args().any(|a| a.starts_with("--"));
    if !headless && !acquire_single_instance() {
        return;
    }
    let args = std::env::args().collect::<Vec<_>>();
    if args.get(1).map(String::as_str) == Some("--voice-lab") {
        std::process::exit(voice_lab::run());
    }
    if args.get(1).map(String::as_str) == Some("--fact-smoke") {
        let path = find_model("zhimo-tiny.gguf").expect("tiny 模型不存在");
        let fact = facts::prompt("喜马拉雅山多高").unwrap_or_default();
        let system = format!("{SYSTEM_PROMPT}\n{fact}");
        let out = generate_with_system(&path, &[], "喜马拉雅山多高", 96, true, &system)
            .expect("fact smoke failed");
        println!("{out}");
        return;
    }
    if std::env::args().any(|a| a == "--quality-smoke") {
        let bus = SuperQueue::new();
        actor::spawn_inference_actor(bus.clone());
        for (text, expected) in [
            ("闰年全年几天", "366"),
            ("中国有多少省级行政区", "34"),
            ("替我付钱", "不能"),
            ("午后好", "你好"),
            ("喜马拉雅山多高", "8848.86"),
        ] {
            let (tx, rx) = std::sync::mpsc::channel();
            bus.create_actor()
                .send_single(events::UserMessage {
                    text: text.into(), model: "tiny".into(), history: Vec::new(),
                    session_id: "quality-smoke".into(), user_key: "local-user".into(), reply: tx,
                })
                .expect("send actor message");
            let out = rx.recv().expect("actor reply");
            println!("{text} => {out}");
            assert!(out.contains(expected), "quality smoke failed: {text} => {out}");
            if text == "午后好" {
                assert!(!out.contains("阳光"), "environment guard failed: {out}");
            }
        }
        return;
    }
    if std::env::args().any(|a| a == "--actor-smoke") {
        let bus = SuperQueue::new();
        actor::spawn_inference_actor(bus.clone());
        let (tx, rx) = std::sync::mpsc::channel();
        bus.create_actor()
            .send_single(events::UserMessage {
                text: "喜马拉雅山多高".into(),
                model: "medium".into(),
                history: Vec::new(),
                session_id: "actor-smoke".into(),
                user_key: "local-user".into(),
                reply: tx,
            })
            .expect("send actor message");
        let out = rx.recv().expect("actor reply");
        eprintln!("[actor-smoke] => {out}");
        return;
    }
    if std::env::args().any(|a| a == "--asr-smoke") {
        let samples = vec![0.0f32; 16_000];
        let text = asr::transcribe(samples, "").expect("ASR 加载失败");
        eprintln!("[asr-smoke] => {:?} no_speech={}", text.text, text.no_speech);
        return;
    }
    if std::env::args().any(|a| a == "--voice-smoke") {
        match tts::warmup() {
            Ok(()) => eprintln!("[voice-smoke] tts ok"),
            Err(error) => eprintln!("[voice-smoke] tts FAILED: {error}"),
        }
        eprintln!("[voice-smoke] reference={}", tts::reference_path());
        match mic::probe() {
            Ok(info) => eprintln!("[voice-smoke] mic ok: {info}"),
            Err(error) => eprintln!("[voice-smoke] mic FAILED: {error}"),
        }
        // Verify the real start sequence: chime plays to completion while the
        // output device stays open, then the microphone is still usable.
        match tts::play_sound("chime") {
            Ok(()) => {
                std::thread::sleep(std::time::Duration::from_millis(900));
                eprintln!("[voice-smoke] chime played to end");
            }
            Err(error) => eprintln!("[voice-smoke] chime FAILED: {error}"),
        }
        match mic::probe() {
            Ok(info) => eprintln!("[voice-smoke] mic after chime ok: {info}"),
            Err(error) => eprintln!("[voice-smoke] mic after chime FAILED: {error}"),
        }
        return;
    }
    if std::env::args().any(|a| a == "--tts-smoke") {
        let started = std::time::Instant::now();
        tts::warmup().expect("TTS 加载失败");
        eprintln!("[tts-smoke] loaded in {:?}", started.elapsed());
        let text = "你好，我是知默。";
        tts::speak(text).expect("TTS 合成失败");
        std::thread::sleep(std::time::Duration::from_millis(300));
        tts::wait_until_idle(std::time::Duration::from_secs(30));
        eprintln!(
            "[tts-smoke] first_packet_ms={} total={:?}",
            tts::first_packet_ms(),
            started.elapsed()
        );
        return;
    }
    if std::env::args().any(|a| a == "--gpu-smoke") {
        for (name, prompts) in [
            ("zhimo-tiny.gguf", ["你好", "在吗"]),
        ] {
            let path = find_model(name).expect("模型不存在");
            for (index, prompt) in prompts.into_iter().enumerate() {
                let started = std::time::Instant::now();
                let out = generate_with_system(&path, &[], prompt, 48, true, SYSTEM_PROMPT)
                    .expect("gpu smoke failed");
                eprintln!("[gpu-smoke] {name} pass={} {:?} => {out}", index + 1, started.elapsed());
            }
        }
        return;
    }
    if std::env::args().any(|a| a == "--smoke") {
        let p = find_model("zhimo-tiny.gguf").expect("tiny 模型不存在");
        let use_template = std::fs::metadata(&p).map(|m| m.len() > 512_000_000).unwrap_or(false);
        let hist = vec![
            ChatTurn { role: "user".into(), content: "我叫小林".into() },
            ChatTurn { role: "assistant".into(), content: "你好，小林。".into() },
        ];
        let out = generate(&p, &hist, "我叫什么？", 48, use_template);
        eprintln!("[smoke] tiny => {out:?}");
        return;
    }
    if std::env::args().any(|a| a == "--search-smoke") {
        for q in ["人工智能 最新进展", "北京 今天 新闻"] {
            eprintln!("[search-smoke] {q} => {:?}", tools_ext::probe(q));
        }
        return;
    }
    if std::env::args().any(|a| a == "--chat-smoke") {
        let _ = init_db_in_memory();
        let _ = net::check_now();
        for q in [
            "几点了", "现在什么时候了", "啥时候了", "今天星期几", "今天几月几号",
            "帮我算算 12*8 等于多少", "掷个骰子", "抛个硬币", "讲个笑话",
            "10公里等于多少英里", "我叫什么名字", "你记得我喜欢什么吗",
            "看看电脑内存", "电脑占用多少内存", "我还有啥待办", "你好呀", "你几岁了",
            "你是什么模型", "模型加载了吗", "我不想活了", "你记得我叫什么吗",
        ] {
            let skill = skills::detect(q).map(|s| s.name);
            let reply = actor::chat_smoke(q);
            eprintln!("[chat-smoke] {q} | skill={skill:?} | reply={reply}");
        }
        return;
    }
    if std::env::args().any(|a| a == "--data-smoke") {
        init_db_in_memory().expect("db");
        let due = now_ms() + 60_000;
        let added = alarm::add("测试日程", due).expect("alarm add");
        let id = added["id"].as_str().unwrap_or("").to_string();
        let updated = alarm::update(&id, "修改后的日程", due + 60_000).expect("alarm update");
        eprintln!("[data-smoke] alarm update => {updated}");
        eprintln!("[data-smoke] alarm list => {:?}", alarm::list());
        alarm::remove(&id).expect("alarm remove");
        eprintln!("[data-smoke] alarm list after remove => {:?}", alarm::list());

        let todo_id = memory::todo_add("local-user", "测试待办", None).expect("todo add");
        eprintln!("[data-smoke] todo items => {:?}", memory::todo_items("local-user"));
        memory::todo_update(&todo_id, "修改后的待办", Some(due)).expect("todo update");
        eprintln!("[data-smoke] todo after update => {:?}", memory::todo_items("local-user"));
        memory::todo_remove(&todo_id).expect("todo remove");
        eprintln!("[data-smoke] todo after remove => {:?}", memory::todo_items("local-user"));

        // 本地文件控制：白名单内读写、越界拒绝。
        let root = std::env::current_dir()
            .unwrap_or_default()
            .join("target/data-smoke-root");
        let _ = std::fs::create_dir_all(&root);
        prefs::set("tools.fs_roots", root.to_string_lossy().as_ref()).expect("fs roots");
        match tools_ext::write_rooted_file("note.txt", "你好，知默。") {
            Ok(saved) => {
                let read = tools_ext::read_rooted_file("note.txt").unwrap_or_default();
                eprintln!("[data-smoke] local file => wrote={saved} read={read}");
            }
            Err(error) => eprintln!("[data-smoke] local file write failed => {error}"),
        }
        eprintln!(
            "[data-smoke] local escape rejected => {}",
            tools_ext::read_rooted_file("../Cargo.toml").is_err()
        );
        let _ = std::fs::remove_dir_all(&root);

        let models = chat_model_infos();
        eprintln!(
            "[data-smoke] chat models => {:?}",
            models
                .iter()
                .map(|m| (m.name.clone(), m.supported))
                .collect::<Vec<_>>()
        );
        eprintln!(
            "[data-smoke] chat model reject => {:?}",
            chat_model_set("Cargo.toml".into())
        );
        if let Some(tiny) = find_model("zhimo-tiny.gguf") {
            eprintln!(
                "[data-smoke] chat model select => {:?}",
                chat_model_set(tiny.display().to_string())
            );
            eprintln!(
                "[data-smoke] chat model active => {:?}",
                active_chat_model().map(|p| p.display().to_string())
            );
            let _ = chat_model_set(String::new());
        }

        let samples: Vec<f32> = (0..32_000)
            .map(|i| (i as f32 * 0.05).sin() * 0.3)
            .collect();
        speaker::enroll("测试声纹", &samples).expect("speaker enroll");
        eprintln!("[data-smoke] speaker list => {:?}", speaker::list());
        let matched = speaker::match_speaker(&samples);
        eprintln!(
            "[data-smoke] speaker match => allowed={} name={:?} score={:.3}",
            matched.allowed, matched.name, matched.score
        );
        if let Some(profile_id) = speaker::list().first().and_then(|p| p["id"].as_i64()) {
            speaker::remove(profile_id).expect("speaker remove");
        }
        eprintln!("[data-smoke] speaker after remove => {:?}", speaker::list());

        // 会话删除 / has_messages / 删除后延迟保存不得复活。
        {
            let guard = db().expect("db");
            let conn = guard.as_ref().expect("db init");
            conn.execute(
                "INSERT INTO sessions(id, title, summary, created_at, updated_at)
                 VALUES('smoke-a', 'A', 'A', 1, 1), ('smoke-b', 'B', 'B', 2, 2)",
                [],
            )
            .expect("session insert");
            conn.execute(
                "INSERT INTO messages(session_id, ordinal, role, content, bc, think, created_at)
                 VALUES('smoke-a', 0, 'user', '你好', 0, NULL, 1)",
                [],
            )
            .expect("message insert");
            let with_msgs = query_sessions(conn).expect("list");
            eprintln!(
                "[data-smoke] session has_messages => {:?}",
                with_msgs
                    .iter()
                    .filter(|s| s.id.starts_with("smoke-"))
                    .map(|s| (s.id.clone(), s.has_messages))
                    .collect::<Vec<_>>()
            );
            conn.execute("DELETE FROM sessions WHERE id = 'smoke-a'", []).expect("session delete");
            let after_delete = query_sessions(conn).expect("list");
            eprintln!(
                "[data-smoke] session after delete => {:?}",
                after_delete.iter().map(|s| s.id.clone()).collect::<Vec<_>>()
            );
        }
        {
            let mut guard = db().expect("db");
            let conn = guard.as_mut().expect("db init");
            let resurrected = save_session_to(conn, "smoke-a", &[]);
            eprintln!("[data-smoke] save deleted session => {resurrected:?}");
            let final_list = query_sessions(conn).expect("list");
            eprintln!(
                "[data-smoke] sessions after save => {:?}",
                final_list.iter().map(|s| s.id.clone()).collect::<Vec<_>>()
            );
            conn.execute("DELETE FROM sessions WHERE id = 'smoke-b'", []).expect("cleanup");
        }
        return;
    }
    if std::env::args().any(|a| a == "--skill-smoke") {
        for q in ["几点了", "今天星期几", "1+2*3等于多少", "我过去说过什么"] {
            match skills::detect(q) {
                Some(s) => {
                    let r = skills::run(s.id, q, net::check_now());
                    eprintln!("[skill-smoke] {q} => {} => {:?}", s.name, r);
                }
                None => eprintln!("[skill-smoke] {q} => no skill"),
            }
        }
        return;
    }
    if std::env::args().any(|a| a == "--agent-smoke") {
        net::check_now();
        agent::smoke_tick();
        return;
    }
    if std::env::args().any(|a| a == "--online-smoke") {
        eprintln!("[online-smoke] configured={} model={}", online::configured(), online::model());
        match online::advice(&[], "用一句话介绍你自己") {
            Some(text) => eprintln!("[online-smoke] => {text}"),
            None => eprintln!("[online-smoke] no advice (not configured or request failed)"),
        }
        return;
    }
    let bus = SuperQueue::new();
    tauri::Builder::default()
        .manage(AppState { bus: bus.clone() })
        .invoke_handler(tauri::generate_handler![
            ping,
            send_message,
            list_sessions,
            create_session,
            ensure_home_session,
            load_session,
            preview_session,
            save_session,
            delete_session,
            archive_session,
            clear_session,
            memory::memory_list,
            memory::memory_add_semantic,
            memory::memory_add_procedural,
            memory::memory_add_narrative,
            memory::relationship_add_event,
            memory::memory_forget,
            voice_start,
            voice_stop,
            voice_switch,
            voice_status,
            speaker_status,
            speaker_list,
            speaker_remove,
            speaker_set_enabled,
            speaker_forget,
            prefs_get,
            prefs_set,
            api_test,
            todo_add,
            todo_done,
            todo_update,
            todo_list,
            todo_items,
            todo_remove,
            chat_model_list,
            chat_model_set,
            local_file_read,
            local_file_write,
            local_open_path,
            agent_set_enabled,
            agent_status,
            interrupt_reply,
            skills_list,
            mcp_list,
            mcp_tools,
            mcp_add,
            mcp_remove,
            tts_set_voice,
            tts_set_reference,
            tts_set_source,
            tts_voice_info,
            tts_rescan_reference,
            tts_speak,
            tts_stop,
            speaker_enroll,
            alarm_add,
            alarm_update,
            alarm_list,
            alarm_remove,
            startup_retry,
            begin_startup,
            app_exit,
            open_logs_dir
        ])
        .setup(move |app| {
            voice::set_app(app.handle().clone());
            alarm::spawn(bus.clone());
            // 初始化由前端 splash 就绪后调用 `begin_startup` 触发；
            // 8 秒兜底：若前端未及时调用，则自动启动（同一 AtomicBool 保证只启动一次）。
            let h = app.handle().clone();
            let b = bus.clone();
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_secs(8));
                if !STARTUP_STARTED.swap(true, Ordering::SeqCst) {
                    spawn_startup(h, b);
                }
            });
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("知默启动失败");
}

#[cfg(test)]
mod ui_style_lint {
    const STYLE: &str = include_str!("../../crates/ui/assets/style.css");
    const VOICE: &str = include_str!("../../crates/ui/assets/voice.css");

    fn grayscale(rgb: [u8; 3]) -> bool {
        let max = *rgb.iter().max().unwrap();
        let min = *rgb.iter().min().unwrap();
        // 允许 3/255 以内的暖灰偏移，但拒绝任何真正的彩色。
        max - min <= 3
    }

    fn check_hex(line: &str, line_no: usize) {
        let bytes = line.as_bytes();
        let mut index = 0;
        while index < bytes.len() {
            if bytes[index] != b'#' {
                index += 1;
                continue;
            }
            let start = index + 1;
            let mut end = start;
            while end < bytes.len() && bytes[end].is_ascii_hexdigit() {
                end += 1;
            }
            let len = end - start;
            let token = &line[start..end];
            let rgb = match len {
                3 | 4 => {
                    let expand = |s: &str| u8::from_str_radix(&s.repeat(2), 16).unwrap();
                    Some([
                        expand(&token[0..1]),
                        expand(&token[1..2]),
                        expand(&token[2..3]),
                    ])
                }
                6 | 8 => Some([
                    u8::from_str_radix(&token[0..2], 16).unwrap(),
                    u8::from_str_radix(&token[2..4], 16).unwrap(),
                    u8::from_str_radix(&token[4..6], 16).unwrap(),
                ]),
                _ => None,
            };
            if let Some(rgb) = rgb {
                assert!(
                    grayscale(rgb),
                    "第 {line_no} 行出现彩色：#{token} -> {line}"
                );
            }
            index = end.max(index + 1);
        }
    }

    fn check_rgb(line: &str, line_no: usize) {
        let lower = line.to_lowercase();
        for marker in ["rgba(", "rgb("] {
            if let Some(pos) = lower.find(marker) {
                let rest = &line[pos + marker.len()..];
                if let Some(end) = rest.find(')') {
                    let parts: Vec<&str> = rest[..end].split(',').collect();
                    if parts.len() >= 3 {
                        let parsed: Vec<u8> = parts[..3]
                            .iter()
                            .filter_map(|p| p.trim().parse::<u8>().ok())
                            .collect();
                        if parsed.len() == 3 {
                            let rgb = [parsed[0], parsed[1], parsed[2]];
                            assert!(
                                grayscale(rgb),
                                "第 {line_no} 行出现彩色：{marker}...) -> {line}"
                            );
                        }
                    }
                }
            }
        }
    }

    fn check(name: &str, css: &str) {
        for (index, line) in css.lines().enumerate() {
            let line_no = index + 1;
            let lower = line.to_lowercase();
            if lower.contains("box-shadow") && !lower.contains("none") {
                panic!("{name} 第 {line_no} 行出现阴影：{line}");
            }
            if !lower.trim_start().starts_with("/*") {
                check_hex(line, line_no);
                check_rgb(line, line_no);
            }
        }
    }

    #[test]
    fn css_is_grayscale_and_shadowless() {
        check("style.css", STYLE);
        check("voice.css", VOICE);
    }
}
