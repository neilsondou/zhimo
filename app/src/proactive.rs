//! P11: probabilistic heartbeat — occasional proactive utterances when idle,
//! present, and not focused elsewhere. Never interrupts a reply or voice session.

use std::sync::atomic::{AtomicI64, Ordering};

use superqueue::SuperQueue;

use crate::events::ProactiveEvent;
use crate::{life_core, now_ms};

static LAST_PROACTIVE: AtomicI64 = AtomicI64::new(0);

/// Per-tick probability of speaking, weighted by boredom/fatigue/relationship.
pub(crate) fn chance(idle_s: f64, fatigue: f32, stage: &str) -> f64 {
    // base ~ once per few minutes when idle.
    let boredom = (idle_s / 120.0).min(1.0);
    let energy = 1.0 - fatigue as f64;
    let closeness = match stage {
        "close" => 1.3,
        "familiar" => 1.1,
        "acquainted" => 0.9,
        _ => 0.6,
    };
    (0.03 * boredom * energy * closeness).clamp(0.0, 0.2)
}

pub(crate) fn spawn(bus: SuperQueue) {
    std::thread::spawn(move || loop {
        std::thread::sleep(std::time::Duration::from_secs(5));
        if crate::actor::is_busy() || crate::tts::is_speaking() {
            continue;
        }
        if crate::voice::active_session().is_some() {
            continue; // voice flow owns speech
        }
        if crate::foreground::user_focused_elsewhere() {
            continue; // respect focus: stay silent
        }
        let state = life_core::snapshot();
        let now = now_ms();
        let idle_s = (now.saturating_sub(state.last_interaction_at)) as f64 / 1000.0;
        if idle_s < 20.0 {
            continue;
        }
        if now.saturating_sub(LAST_PROACTIVE.load(Ordering::Relaxed)) < 60_000 {
            continue;
        }
        let stage = crate::memory::stage("local-user");
        let p = chance(idle_s, state.fatigue, &stage);
        let roll = (now % 1000) as f64 / 1000.0;
        if roll > p {
            continue;
        }
        let Some(path) = crate::find_model("zhimo-tiny.gguf") else { continue };
        let system = format!(
            "{}\n用户有一阵子没说话。主动说一句简短、自然、克制的关心或开场的话，不超过20字，不要连续提问。",
            crate::SYSTEM_PROMPT
        );
        let Ok(text) = crate::generate_with_system(&path, &[], "（主动开口）", 40, true, &system) else {
            continue;
        };
        let text = text.trim().to_string();
        if text.is_empty() || crate::looks_degenerate(&text) {
            continue;
        }
        LAST_PROACTIVE.store(now, Ordering::Relaxed);
        let _ = bus.create_actor().send(ProactiveEvent { text });
    });
}

#[cfg(test)]
mod tests {
    use super::chance;

    #[test]
    fn chance_rises_with_idle_and_closeness() {
        assert!(chance(300.0, 0.2, "close") > chance(300.0, 0.2, "initial"));
        assert!(chance(300.0, 0.2, "familiar") > chance(10.0, 0.2, "familiar"));
        assert!(chance(300.0, 0.9, "familiar") < chance(300.0, 0.1, "familiar"));
        assert!(chance(0.0, 0.2, "close") <= 0.001);
    }
}
