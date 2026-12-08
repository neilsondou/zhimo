use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU32, Ordering};
use std::sync::Mutex;
use std::thread;
use std::time::Duration;

use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use superqueue::SuperQueue;

use crate::{db, events::OrbEvent, now_ms};

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct LifeState {
    pub valence: f32,
    pub arousal: f32,
    pub focus: f32,
    pub fatigue: f32,
    pub afterglow: f32,
    pub phase: String,
    pub updated_at: i64,
    pub last_interaction_at: i64,
    pub phase_started_at: i64,
}

impl Default for LifeState {
    fn default() -> Self {
        let now = now_ms();
        Self {
            valence: 0.05,
            arousal: 0.24,
            focus: 0.42,
            fatigue: 0.20,
            afterglow: 0.0,
            phase: "breathing".into(),
            updated_at: now,
            last_interaction_at: now,
            phase_started_at: now,
        }
    }
}

static LIFE: Mutex<Option<LifeState>> = Mutex::new(None);
static LAST_PERSISTED: AtomicI64 = AtomicI64::new(0);
static VOICE_ACTIVE: AtomicBool = AtomicBool::new(false);
static VOICE_ENERGY: AtomicU32 = AtomicU32::new(0);

fn clamp01(value: f32) -> f32 {
    if value.is_finite() {
        value.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

fn smooth(current: f32, target: f32, elapsed_ms: i64, tau_ms: f32) -> f32 {
    let elapsed = elapsed_ms.max(0) as f32;
    let amount = 1.0 - (-elapsed / tau_ms.max(1.0)).exp();
    current + (target - current) * amount
}

fn set_phase(state: &mut LifeState, phase: &str, now: i64) {
    if state.phase != phase {
        state.phase = phase.to_string();
        state.phase_started_at = now;
    }
}

fn sentiment(text: &str) -> f32 {
    let positive = ["谢谢", "感谢", "喜欢", "开心", "高兴", "太好了", "真棒", "不错"];
    let negative = ["烦", "难过", "生气", "讨厌", "失望", "崩溃", "焦虑", "心累"];
    let pos = positive.iter().filter(|word| text.contains(**word)).count() as f32;
    let neg = negative.iter().filter(|word| text.contains(**word)).count() as f32;
    (pos - neg).clamp(-2.0, 2.0) / 2.0
}

fn drift(state: &mut LifeState, now: i64) {
    let elapsed = now.saturating_sub(state.updated_at).max(0);
    let idle = now.saturating_sub(state.last_interaction_at).max(0);
    let seconds = now as f64 / 1000.0;
    let slow = (seconds / 83.0).sin() as f32;
    let slower = (seconds / 197.0).cos() as f32;

    let phase_age = now.saturating_sub(state.phase_started_at).max(0);
    match state.phase.as_str() {
        "composing" if phase_age >= 2_500 => set_phase(state, "afterglow", now),
        "afterglow" if phase_age >= 20_000 => set_phase(state, "breathing", now),
        "solving" if phase_age >= 60_000 => set_phase(state, "resting", now),
        "resting" if phase_age >= 30_000 => set_phase(state, "breathing", now),
        _ => {}
    }

    let resting = state.phase == "breathing" || state.phase == "afterglow";
    let valence_target = 0.05 + slow * 0.035;
    let arousal_target = if resting { 0.18 + slower * 0.045 } else { 0.46 };
    let focus_target = if resting { 0.34 + slow * 0.06 } else { 0.72 };
    let fatigue_target = if idle >= 15 * 60_000 {
        0.12
    } else if resting {
        0.22 + slower * 0.035
    } else {
        0.34
    };

    state.valence = clamp01(smooth(state.valence, valence_target, elapsed, 90_000.0));
    state.arousal = clamp01(smooth(state.arousal, arousal_target, elapsed, 24_000.0));
    state.focus = clamp01(smooth(state.focus, focus_target, elapsed, 36_000.0));
    state.fatigue = clamp01(smooth(state.fatigue, fatigue_target, elapsed, 180_000.0));
    let glow_target = if state.phase == "afterglow" { 0.28 } else { 0.0 };
    state.afterglow = clamp01(smooth(state.afterglow, glow_target, elapsed, 38_000.0));
    state.updated_at = now;
}

pub(crate) fn init_schema(conn: &Connection) -> Result<(), String> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS life_state (
             id INTEGER PRIMARY KEY CHECK(id = 1),
             valence REAL NOT NULL,
             arousal REAL NOT NULL,
             focus REAL NOT NULL,
             fatigue REAL NOT NULL,
             afterglow REAL NOT NULL,
             phase TEXT NOT NULL,
             updated_at INTEGER NOT NULL,
             last_interaction_at INTEGER NOT NULL,
             phase_started_at INTEGER NOT NULL
         );",
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

fn save_state(conn: &Connection, state: &LifeState) -> Result<(), String> {
    conn.execute(
        "INSERT INTO life_state
         (id, valence, arousal, focus, fatigue, afterglow, phase, updated_at, last_interaction_at, phase_started_at)
         VALUES(1, ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
         ON CONFLICT(id) DO UPDATE SET
             valence = excluded.valence,
             arousal = excluded.arousal,
             focus = excluded.focus,
             fatigue = excluded.fatigue,
             afterglow = excluded.afterglow,
             phase = excluded.phase,
             updated_at = excluded.updated_at,
             last_interaction_at = excluded.last_interaction_at,
             phase_started_at = excluded.phase_started_at",
        params![
            state.valence,
            state.arousal,
            state.focus,
            state.fatigue,
            state.afterglow,
            state.phase,
            state.updated_at,
            state.last_interaction_at,
            state.phase_started_at
        ],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

fn load_state(conn: &Connection) -> Result<Option<LifeState>, String> {
    conn.query_row(
        "SELECT valence, arousal, focus, fatigue, afterglow, phase, updated_at, last_interaction_at, phase_started_at
         FROM life_state WHERE id = 1",
        [],
        |r| {
            Ok(LifeState {
                valence: r.get(0)?,
                arousal: r.get(1)?,
                focus: r.get(2)?,
                fatigue: r.get(3)?,
                afterglow: r.get(4)?,
                phase: r.get(5)?,
                updated_at: r.get(6)?,
                last_interaction_at: r.get(7)?,
                phase_started_at: r.get(8)?,
            })
        },
    )
    .optional()
    .map_err(|e| e.to_string())
}

fn persist(state: &LifeState, force: bool) {
    let now = state.updated_at;
    if !force && now.saturating_sub(LAST_PERSISTED.load(Ordering::Relaxed)) < 10_000 {
        return;
    }
    let Ok(guard) = db() else {
        return;
    };
    let Some(conn) = guard.as_ref() else {
        return;
    };
    if save_state(conn, state).is_ok() {
        LAST_PERSISTED.store(now, Ordering::Relaxed);
    }
}

pub(crate) fn init_global() {
    let loaded = match db() {
        Ok(guard) => guard.as_ref().and_then(|conn| load_state(conn).ok().flatten()),
        Err(_) => None,
    };
    let mut state = loaded.unwrap_or_default();
    let now = now_ms();
    drift(&mut state, now);
    persist(&state, true);
    *LIFE.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(state);
}

fn with_state_update(update: impl FnOnce(&mut LifeState, i64), force_persist: bool) -> LifeState {
    let now = now_ms();
    let mut guard = LIFE.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let state = guard.get_or_insert_with(LifeState::default);
    update(state, now);
    state.updated_at = now;
    let snapshot = state.clone();
    drop(guard);
    persist(&snapshot, force_persist);
    snapshot
}

pub(crate) fn user_message(text: &str) -> LifeState {
    let mood = sentiment(text);
    with_state_update(
        |state, now| {
            state.valence = clamp01(state.valence + mood * 0.10);
            state.arousal = clamp01(state.arousal + 0.20);
            state.focus = clamp01(state.focus + 0.18);
            state.fatigue = clamp01(state.fatigue + 0.025);
            state.afterglow *= 0.35;
            state.last_interaction_at = now;
            set_phase(state, "solving", now);
        },
        true,
    )
}

pub(crate) fn reply() -> LifeState {
    with_state_update(
        |state, now| {
            state.afterglow = clamp01(state.afterglow + 0.42);
            state.arousal = clamp01(state.arousal - 0.12);
            state.focus = clamp01(state.focus - 0.08);
            state.last_interaction_at = now;
            set_phase(state, "composing", now);
        },
        true,
    )
}

pub(crate) fn tool_used() -> LifeState {
    with_state_update(
        |state, now| {
            state.arousal = clamp01(state.arousal + 0.06);
            state.focus = clamp01(state.focus + 0.08);
            state.last_interaction_at = now;
        },
        true,
    )
}

pub(crate) fn error() -> LifeState {
    with_state_update(
        |state, now| {
            state.valence = clamp01(state.valence - 0.06);
            state.arousal = clamp01(state.arousal + 0.08);
            state.fatigue = clamp01(state.fatigue + 0.02);
            set_phase(state, "resting", now);
        },
        true,
    )
}

pub(crate) fn tick() -> LifeState {
    with_state_update(
        |state, now| {
            drift(state, now);
        },
        false,
    )
}

pub(crate) fn snapshot() -> LifeState {
    LIFE.lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .get_or_insert_with(LifeState::default)
        .clone()
}

fn orb_phase(state: &LifeState) -> &'static str {
    match state.phase.as_str() {
        "solving" => "solving",
        "composing" => "composing",
        "afterglow" => "afterglow",
        "resting" => "shaping",
        _ => "breathing",
    }
}

pub(crate) fn voice_phase(phase: &str) {
    let (active, energy) = match phase {
        "loading" => (true, 0.22),
        "greeting" => (true, 0.46),
        "listening" => (true, 0.62),
        "thinking" => (true, 0.78),
        "speaking" => (true, 0.92),
        _ => (false, 0.0),
    };
    VOICE_ACTIVE.store(active, Ordering::Relaxed);
    VOICE_ENERGY.store((energy * 1000.0) as u32, Ordering::Relaxed);
}

pub(crate) fn orb_event() -> OrbEvent {
    let state = snapshot();
    let voice_active = VOICE_ACTIVE.load(Ordering::Relaxed);
    let voice_energy = VOICE_ENERGY.load(Ordering::Relaxed) as f32 / 1000.0;
    let voice_phase = if voice_energy > 0.75 {
        "composing"
    } else if voice_energy > 0.5 {
        "listening"
    } else if voice_active {
        "solving"
    } else {
        orb_phase(&state)
    };
    let arousal = if voice_active {
        (state.arousal + 0.16 + voice_energy * 0.22).clamp(0.0, 1.0)
    } else {
        state.arousal
    };
    let focus = if voice_active {
        (state.focus + 0.08 + voice_energy * 0.12).clamp(0.0, 1.0)
    } else {
        state.focus
    };
    OrbEvent {
        breath_hz: if voice_active {
            (0.22 + voice_energy * 0.34).clamp(0.20, 0.58)
        } else {
            (0.10 + (1.0 - state.fatigue) * 0.10).clamp(0.08, 0.24)
        },
        fatigue: state.fatigue,
        phase: voice_phase,
        valence: state.valence,
        arousal,
        focus,
        afterglow: state.afterglow,
        voice_active,
        voice_energy,
    }
}

pub(crate) fn spawn(bus: SuperQueue) {
    thread::spawn(move || loop {
        thread::sleep(Duration::from_secs(2));
        tick();
        let _ = bus.create_actor().send(orb_event());
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state() -> LifeState {
        LifeState::default()
    }

    #[test]
    fn user_message_raises_arousal_and_focus() {
        let mut value = state();
        let now = value.updated_at;
        value.valence = 0.5;
        value.arousal = 0.2;
        value.focus = 0.3;
        value.afterglow = 0.4;
        let mood = sentiment("谢谢你，我真的很开心");
        value.valence = clamp01(value.valence + mood * 0.10);
        value.arousal = clamp01(value.arousal + 0.20);
        value.focus = clamp01(value.focus + 0.18);
        value.afterglow *= 0.35;
        set_phase(&mut value, "solving", now);
        assert_eq!(value.phase, "solving");
        assert!(value.arousal > 0.35);
        assert!(value.focus > 0.45);
        assert!(value.afterglow < 0.2);
        assert!(value.valence > 0.5);
    }

    #[test]
    fn composing_moves_to_afterglow_then_breathing() {
        let mut value = state();
        let now = value.updated_at;
        value.phase = "composing".into();
        value.phase_started_at = now;
        value.afterglow = 0.7;
        drift(&mut value, now + 3_000);
        assert_eq!(value.phase, "afterglow");
        value.phase_started_at = now + 3_000;
        drift(&mut value, now + 24_000);
        assert_eq!(value.phase, "breathing");
    }

    #[test]
    fn long_idle_recovers_fatigue() {
        let mut value = state();
        value.fatigue = 0.9;
        let now = value.updated_at;
        value.last_interaction_at = now - 30 * 60_000;
        value.phase = "breathing".into();
        drift(&mut value, now + 30 * 60_000);
        assert!(value.fatigue < 0.5);
    }

    #[test]
    fn state_persists_and_loads() {
        let conn = Connection::open_in_memory().unwrap();
        init_schema(&conn).unwrap();
        let mut value = state();
        value.valence = 0.7;
        value.fatigue = 0.4;
        value.phase = "afterglow".into();
        save_state(&conn, &value).unwrap();
        let loaded = load_state(&conn).unwrap().unwrap();
        assert!((loaded.valence - 0.7).abs() < 0.000_1);
        assert!((loaded.fatigue - 0.4).abs() < 0.000_1);
        assert_eq!(loaded.phase, "afterglow");
    }

    #[test]
    fn orb_event_maps_afterglow_and_bounds_values() {
        let mut value = state();
        value.phase = "afterglow".into();
        value.fatigue = 2.0;
        assert_eq!(orb_phase(&value), "afterglow");
        let event = orb_event();
        assert!(event.fatigue >= 0.0 && event.fatigue <= 1.0);
        assert!(event.breath_hz >= 0.08 && event.breath_hz <= 0.24);
    }
}
