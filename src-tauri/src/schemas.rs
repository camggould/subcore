use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TelemetryTick {
    pub timestamp: DateTime<Utc>,
    pub source: String,
    pub hr_bpm: Option<f64>,
    pub hrv_ms: Option<f64>,
    pub hrv_7d_baseline_ms: Option<f64>,
    pub stress_score: Option<f64>,
    pub sleep_score: Option<f64>,
    pub sleep_hours: Option<f64>,
    pub recovery_pct: Option<f64>,
    pub training_load: Option<f64>,
    pub last_workout_id: Option<String>,
    pub last_workout_summary: Option<String>,
    pub wiz_power_on: Option<bool>,
    pub wiz_brightness: Option<i64>,
    pub wiz_color_temp: Option<i64>,
    pub mac_idle_sec: Option<f64>,
    pub mac_app_category: Option<String>,
    pub focus_streak_min: Option<f64>,
}

impl TelemetryTick {
    pub fn empty(source: &str) -> Self {
        Self {
            timestamp: Utc::now(),
            source: source.to_string(),
            hr_bpm: None,
            hrv_ms: None,
            hrv_7d_baseline_ms: None,
            stress_score: None,
            sleep_score: None,
            sleep_hours: None,
            recovery_pct: None,
            training_load: None,
            last_workout_id: None,
            last_workout_summary: None,
            wiz_power_on: None,
            wiz_brightness: None,
            wiz_color_temp: None,
            mac_idle_sec: None,
            mac_app_category: None,
            focus_streak_min: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StateVector {
    pub timestamp: DateTime<Utc>,
    pub familiarity: f64,
    pub energy: f64,
    pub surprise: f64,
    pub friction: f64,
    pub plasticity_locked: bool,
}

impl Default for StateVector {
    fn default() -> Self {
        Self {
            timestamp: Utc::now(),
            familiarity: 0.75,
            energy: 0.75,
            surprise: 0.25,
            friction: 0.25,
            plasticity_locked: false,
        }
    }
}

impl StateVector {
    pub fn to_prompt_tag(&self) -> String {
        format!(
            "<state>familiarity={:.2} energy={:.2} surprise={:.2} friction={:.2} plasticity_locked={}</state>",
            self.familiarity, self.energy, self.surprise, self.friction, self.plasticity_locked
        )
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VibeScore {
    pub name: String,
    pub pct: u8,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModulationPolicy {
    pub mode: String,
    pub effort: String,
    pub max_sentences: usize,
    pub tone: String,
    pub rationale: String,
    pub directives: Vec<String>,
    pub vibes: Vec<VibeScore>,
    pub hrv_delta_pct: Option<f64>,
    pub focus_streak_min: f64,
    pub context_switches_10m: usize,
    pub learned_hours: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EpisodicEvent {
    pub id: Option<i64>,
    pub timestamp: DateTime<Utc>,
    pub event_type: String,
    pub payload_json: String,
    pub processed_in_sleep: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChatMessage {
    pub id: Option<i64>,
    pub timestamp: DateTime<Utc>,
    pub role: String,
    pub content: String,
    pub mode: Option<String>,
    pub proactive: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScheduledCheckin {
    pub id: Option<i64>,
    pub label: String,
    pub kind: String,        // "anomaly" | "daily"
    pub trigger_key: String, // e.g. "hrv_deviation" or "08:30"
    pub prompt: String,
    pub cooldown_min: i64,
    pub enabled: bool,
    pub last_fired_at: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HealthResponse {
    pub status: String,
    pub runtime: String,
    pub llm_backend: String,
    pub mock_hardware: bool,
    pub coros_status: String,
    pub wiz_bulbs_configured: usize,
    pub timestamp: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LiveSnapshot {
    pub state: StateVector,
    pub policy: ModulationPolicy,
    pub latest_tick: Option<TelemetryTick>,
    pub recent_events: Vec<EpisodicEvent>,
    pub chat_history: Vec<ChatMessage>,
    pub coros_status: String,
}
