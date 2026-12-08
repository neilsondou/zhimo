use serde::{Deserialize, Serialize};
use std::sync::mpsc::Sender as ChannelSender;

#[derive(Debug)]
pub struct UserMessage {
    pub text: String,
    pub model: String,
    pub history: Vec<ChatTurn>,
    pub session_id: String,
    pub user_key: String,
    pub reply: ChannelSender<String>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct ChatTurn {
    pub role: String,
    pub content: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct InfoEvent {
    pub icon: String,
    pub text: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct OrbEvent {
    pub breath_hz: f32,
    pub fatigue: f32,
    pub phase: &'static str,
    pub valence: f32,
    pub arousal: f32,
    pub focus: f32,
    pub afterglow: f32,
    pub voice_active: bool,
    pub voice_energy: f32,
}

#[derive(Clone, Debug, Serialize)]
pub struct AdvisorEvent {
    pub summary: String,
    pub advice: String,
    pub facts: Vec<String>,
    pub risks: Vec<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct VoiceStateEvent {
    pub active: bool,
    pub loading: bool,
    pub listening: bool,
    pub speaking: bool,
    pub phase: String,
    pub session_id: String,
    pub message: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct SttEvent {
    pub text: String,
    pub is_final: bool,
    pub session_id: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct SoundEvent {
    pub name: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct VoiceLevelEvent {
    pub level: f32,
}

#[derive(Clone, Debug, Serialize)]
pub struct ProactiveEvent {
    pub text: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct AgentCallEvent {
    pub tool: String,
    pub args: String,
    pub result: String,
}
