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

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ReplyPreview {
    pub id: i64,
    pub sender: String,
    pub snippet: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blurb: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct MessageReaction {
    pub emoji: String,
    #[serde(default)]
    pub by: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChatMessage {
    pub id: Option<i64>,
    pub timestamp: DateTime<Utc>,
    pub role: String,
    pub content: String,
    pub mode: Option<String>,
    pub proactive: bool,
    #[serde(default)]
    pub reply_to_id: Option<i64>,
    #[serde(default)]
    pub reply_preview: Option<ReplyPreview>,
    #[serde(default)]
    pub reactions: Vec<MessageReaction>,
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

/// Incoming telemetry & lifecycle payload from iPhone Apple Shortcuts (`POST /api/ingest/ios`).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct IosSignalPayload {
    /// e.g. "commute_start" | "arriving_home" | "arrived_home" | "left_home" |
    /// "focus_change" | "charging_night" | "wake_up" | "health_sync" | "manual_mood" | "state_ping"
    pub event_type: String,
    /// e.g. "home" | "work" | "commuting" | "gym" | "travel" | "other"
    pub location_context: Option<String>,
    pub eta_home_min: Option<f64>,
    /// e.g. "none" | "dnd" | "work" | "sleep" | "personal" | "fitness"
    pub focus_mode: Option<String>,
    pub carplay_connected: Option<bool>,
    pub is_charging: Option<bool>,
    pub battery_pct: Option<f64>,
    pub steps_today: Option<i64>,
    pub active_energy_kcal: Option<f64>,
    pub mindful_minutes: Option<f64>,
    pub mood_note: Option<String>,
    pub timestamp: Option<DateTime<Utc>>,
}

/// Latest fused iPhone edge state persisted in the Thalamus.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IosState {
    pub location_context: Option<String>,
    pub eta_home_min: Option<f64>,
    pub focus_mode: Option<String>,
    pub carplay_connected: Option<bool>,
    pub is_charging: Option<bool>,
    pub battery_pct: Option<f64>,
    pub steps_today: Option<i64>,
    pub active_energy_kcal: Option<f64>,
    pub mindful_minutes: Option<f64>,
    pub last_event_type: String,
    pub updated_at: DateTime<Utc>,
}

/// Single high-signal prediction error surfaced by the Thalamus salience filter.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SalienceDelta {
    pub channel: String,
    pub label: String,
    /// Standardized Kalman innovation magnitude (sigma units, signed).
    pub z_score: f64,
    /// "up" | "down" | "shift"
    pub direction: String,
    pub detail: String,
}

/// Fused continuous-time state and top-K salience deltas emitted by the Thalamus.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ThalamusSnapshot {
    pub fused_hr: Option<f64>,
    pub fused_hrv: Option<f64>,
    pub fused_stress: Option<f64>,
    pub fused_sleep: Option<f64>,
    pub fused_recovery: Option<f64>,
    pub fused_energy: f64,
    pub fused_strain: f64,
    pub solar_elevation_deg: Option<f64>,
    pub solar_phase: String,
    pub top_salience: Vec<SalienceDelta>,
    pub ios_state: Option<IosState>,
    pub fusion_count: u64,
    pub last_fusion_at: DateTime<Utc>,
}

/// Persistent audit log entry for every Motor Cortex actuator execution or staged proposal.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ActuatorActionLog {
    pub id: Option<i64>,
    pub timestamp: DateTime<Utc>,
    pub actuator: String,
    /// "tier0_reflex" | "tier1_device" | "tier2_staged"
    pub tier: String,
    pub summary: String,
    /// "executed" | "simulated" | "staged_pending_approval" | "skipped" | "error"
    pub status: String,
    pub payload_json: String,
    pub reversible: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IosIngestResponse {
    pub status: String,
    pub plasticity_auto_locked: bool,
    pub thalamus: ThalamusSnapshot,
    pub state: StateVector,
    pub policy: ModulationPolicy,
    pub triggered_actions: Vec<ActuatorActionLog>,
}

/// Structured semantic belief with real numeric confidence, reinforcement count, and optional TTL.
/// Decayed and pruned nightly by pure-Rust Synaptic Homeostasis (0 LLM tokens).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BeliefRecord {
    pub id: Option<i64>,
    pub topic_slug: String,
    pub text: String,
    pub confidence: f64,
    pub reinforcement_count: i64,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    pub expires_at: Option<DateTime<Utc>>,
}

/// Sleep-compiled external memory dossier about a specific durable topic (replaces append-only notes).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MemoryTopic {
    pub slug: String,
    pub title: String,
    pub summary_md: String,
    pub keywords: Vec<String>,
    pub updated_at: DateTime<Utc>,
    pub access_count: i64,
}

/// Fast, 0-token SQLite FTS5 search hit over raw past experience.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FtsHit {
    pub source_table: String,
    pub source_id: i64,
    pub snippet: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChatArchiveHit {
    pub id: i64,
    pub role: String,
    pub content: String,
    pub timestamp: DateTime<Utc>,
    pub context_pair: Option<String>,
}

/// Stage 2 Locus Coeruleus LIF arousal & compute routing telemetry.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LocusCoeruleusSnapshot {
    pub arousal: f64,
    pub active_tier: String, // "tier0_reflex" | "tier1_subcortical" | "tier2_light_cortex" | "tier3_full_cortex"
    pub recommended_poll_sec: u64,
    pub spikes_24h: u64,
    pub last_spike_reason: Option<String>,
}

/// Stage 3 Basal Ganglia Go/No-Go contextual bandit telemetry.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BasalGangliaSnapshot {
    pub decisions_total: u64,
    pub go_count: u64,
    pub nogo_count: u64,
    pub positive_rewards: u64,
    pub negative_rewards: u64,
    pub last_decision_summary: Option<String>,
}

/// Rolling 24-hour energy & brain efficiency telemetry.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EnergySummary {
    pub window_hours: f64,
    pub local_joules_24h: f64,
    pub cortical_est_joules_24h: f64,
    pub total_joules_24h: f64,
    pub est_joules_saved_24h: f64,
    pub avg_local_mw: f64,
    pub avg_total_mw: f64,
    /// Percentage of the human brain's ~20W baseline (avg_total_mw / 20_000 * 100).
    pub human_brain_power_pct: f64,
    pub subcortical_ops_24h: u64,
    pub cortical_calls_24h: u64,
    pub wakeups_saved_24h: u64,
    /// Percentage of decisions handled subcortically without invoking the LLM.
    pub offload_ratio_pct: f64,
    pub battery_system_watts: Option<f64>,
}

/// Continuous learned interaction style dials computed by pure-Rust StyleLearner (0 LLM tokens).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StylePolicySnapshot {
    pub target_words: usize,
    /// -1.0 (soft/protective) .. +1.0 (blunt/challenging, zero fluff).
    pub directness: f64,
    /// 0.0 (formal) .. 1.0 (casual texting cadence).
    pub casual_register: f64,
    pub question_rate: f64,
    pub allow_question: bool,
    pub turns_observed: u64,
    /// Per-turn dynamic gear: "banter" | "riff" | "vent" | "deep_work"
    #[serde(default = "default_turn_register")]
    pub turn_register: String,
    /// Learned ratio (0..1) of user messages starting lowercase.
    #[serde(default)]
    pub lowercase_ratio: f64,
    /// Learned ratio (0..1) of user messages omitting trailing period punctuation.
    #[serde(default)]
    pub punctuation_loose_ratio: f64,
    /// Learned ratio (0..1) of user messages using casual laugh/slang markers.
    #[serde(default)]
    pub humor_slang_ratio: f64,
    /// Short real samples of how the user actually texts (in-context cadence reference).
    #[serde(default)]
    pub cadence_samples: Vec<String>,
}

fn default_turn_register() -> String {
    "riff".to_string()
}

/// Snapshot of the 0-token learned circadian social interaction habit model.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SocialRhythmSnapshot {
    pub total_chats_observed: u64,
    pub days_observed: usize,
    /// Peak local hours (0..23) where the user habitually chats most.
    pub peak_hours: Vec<u32>,
    /// Current hour's learned interaction expectation (0.0..1.0).
    pub current_hour_expectation: f64,
    /// Normalized 24-hour expectation curve for today's day type (weekday vs weekend).
    pub hourly_curve: Vec<f64>,
    pub last_instinct_summary: Option<String>,
}

/// A topic/rabbit-hole seed tracked in Subcore's own Interest Graph.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InterestRecord {
    pub slug: String,
    pub topic: String,
    pub category: String,
    pub salience: f64,
    pub mentions: i64,
    pub last_mentioned_at: DateTime<Utc>,
    pub last_explored_at: Option<DateTime<Utc>>,
}

/// An independent discovery or creation Subcore gathered while exploring its own curiosity.
/// Explicitly separated from the user's biometrics/telemetry so the agent has its own experiences.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AgentExperience {
    pub id: Option<i64>,
    pub created_at: DateTime<Utc>,
    pub topic_slug: String,
    pub source: String,
    /// Exploration mode: "visual_art" | "essay_critique" | "revisit" | "sandbox_tinker" | "forage"
    #[serde(default = "default_exp_mode")]
    pub mode: String,
    pub title: String,
    pub url: Option<String>,
    /// Local served image preview URL (e.g. "/gallery/artic-111810.jpg") when artwork pixels were fetched.
    #[serde(default)]
    pub image_url: Option<String>,
    pub excerpt: String,
    pub reflection: String,
    pub shareability: f64,
    pub shared_at: Option<DateTime<Utc>>,
}

fn default_exp_mode() -> String {
    "forage".to_string()
}

/// Live telemetry for Subcore's Curiosity Drive, Private Inner Notebook, Sandbox, & Idle Forager.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CuriositySnapshot {
    pub curiosity_pressure: f64,
    pub forages_today: u32,
    pub daily_cap: u32,
    pub unshared_finds: usize,
    pub top_interests: Vec<InterestRecord>,
    pub recent_experiences: Vec<AgentExperience>,
    pub last_forage_topic: Option<String>,
    #[serde(default)]
    pub impulse_checks_total: u64,
    #[serde(default)]
    pub quiet_decisions_total: u64,
    #[serde(default)]
    pub notebook_entries: usize,
    #[serde(default)]
    pub last_impulse_outcome: Option<String>,
    #[serde(default)]
    pub sandbox_artifacts: Vec<crate::core::sandbox::SandboxArtifact>,
}

/// A real past (User -> Subcore) exchange with high implicit/explicit engagement,
/// injected as an in-context Voice Anchor instead of bland adjective-salad instructions.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VoiceAnchor {
    pub user_text: String,
    pub assistant_text: String,
    pub mode: Option<String>,
    pub engagement_score: f64,
}

/// Self-authored companion identity (name, optional tagline, and self-generated avatar/PFP URL).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AgentIdentity {
    pub name: String,
    #[serde(default)]
    pub tagline: Option<String>,
    /// Relative served URL such as "/gallery/avatar.svg" or "/sandbox/pfp.png"
    #[serde(default)]
    pub avatar_url: Option<String>,
    pub updated_at: DateTime<Utc>,
}

impl Default for AgentIdentity {
    fn default() -> Self {
        Self {
            name: crate::config::current_agent_name(),
            tagline: None,
            avatar_url: None,
            updated_at: Utc::now(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NowPlayingState {
    pub is_playing: bool,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub artist: Option<String>,
    #[serde(default)]
    pub album: Option<String>,
    /// "ios" or "mac"
    #[serde(default)]
    pub source: String,
    /// "off" | "ask" | "queue_next" | "direct_hijack"
    #[serde(default)]
    pub aux_mode: Option<String>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StudioStepLog {
    pub step: usize,
    pub phase: String,
    pub summary: String,
    pub timestamp: DateTime<Utc>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct StudioLoopStatus {
    pub active: bool,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub phase: Option<String>,
    #[serde(default)]
    pub progress: Option<f32>,
    #[serde(default)]
    pub goal: Option<String>,
    pub step: usize,
    pub max_steps: usize,
    pub effort: String,
    #[serde(default)]
    pub last_note: Option<String>,
    #[serde(default)]
    pub started_at: Option<DateTime<Utc>>,
    #[serde(default)]
    pub recent_steps: Vec<StudioStepLog>,
    #[serde(default)]
    pub artifacts: Vec<String>,
    #[serde(default)]
    pub origin: Option<crate::core::studio_origin::StudioOrigin>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AgentPlaylistTrack {
    pub id: Option<i64>,
    pub track_id: String,
    pub title: String,
    pub artist: String,
    #[serde(default)]
    pub album: Option<String>,
    #[serde(default)]
    pub note: Option<String>,
    pub added_at: DateTime<Utc>,
    #[serde(default)]
    pub synced_to_ios: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AgentPlaylistSnapshot {
    pub name: String,
    #[serde(default)]
    pub description: Option<String>,
    pub tracks: Vec<AgentPlaylistTrack>,
    #[serde(default)]
    pub unsynced_track_ids: Vec<String>,
}

impl Default for AgentPlaylistSnapshot {
    fn default() -> Self {
        let name = crate::config::current_agent_name();
        Self {
            name: format!("{name}'s Rotation"),
            description: Some(format!("Tracks {name} quietly collects and edits over time.")),
            tracks: Vec::new(),
            unsynced_track_ids: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct MemoryVitalitySnapshot {
    pub total_traces: usize,
    pub vivid_count: usize,
    pub blurred_count: usize,
    pub faded_count: usize,
    pub avg_emotional_weight: f64,
    pub reconsolidations_total: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DmnThread {
    pub slug: String,
    pub thesis: String,
    pub status: String, // active | evolved | released
    pub conviction: f64,
    pub emotional_charge: f64,
    pub revision_count: u64,
    pub stance_history: Vec<String>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct DmnSnapshot {
    pub total_wanderings: u64,
    pub mind_changes_total: u64,
    pub last_wander_at: Option<DateTime<Utc>>,
    pub last_synthesis: Option<String>,
    pub active_threads: Vec<DmnThread>,
    pub evolved_threads: Vec<DmnThread>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct EndocrineSnapshot {
    pub drive: f64,
    pub strain: f64,
    pub bonding: f64,
    pub quiet: f64,
    pub agitation: f64,
    pub valence: f64,
    pub arousal: f64,
    pub dominance: f64,
    pub emotion_label: String,
    pub drive_sensitivity: f64,
    pub strain_sensitivity: f64,
    pub tide_label: String,
    pub plasticity_gain: f64,
    pub inward_dmn_gain: f64,
    pub outward_action_bias: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InsulaSnapshot {
    #[serde(default = "default_insula_energy")]
    pub energy: f64,
    #[serde(default = "default_energy_state")]
    pub energy_state: String,
    #[serde(default)]
    pub energy_spent_today: f64,
    #[serde(default = "default_comfort_warmth")]
    pub comfort_warmth: f64,
    #[serde(default = "default_stamina")]
    pub stamina: f64,
    #[serde(default)]
    pub muscle_strengths: std::collections::BTreeMap<String, f64>,
    #[serde(default)]
    pub preferred_action: String,
    #[serde(default)]
    pub policy_updates: u64,
    pub boredom: f64,
    pub creative_itch: f64,
    pub curiosity_debt: f64,
    pub social_saturation: f64,
    pub boredom_annoyance: f64,
    pub studio_urge: f64,
    pub impulse_pace_multiplier: f64,
    pub dominant_drive: String,
    pub felt_texture: String,
    #[serde(default)]
    pub endocrine: EndocrineSnapshot,
}

fn default_insula_energy() -> f64 {
    0.82
}

fn default_energy_state() -> String {
    "charged".to_string()
}

fn default_comfort_warmth() -> f64 {
    0.55
}

fn default_stamina() -> f64 {
    1.0
}

impl Default for InsulaSnapshot {
    fn default() -> Self {
        Self {
            energy: 0.82,
            energy_state: "charged".to_string(),
            energy_spent_today: 0.0,
            comfort_warmth: 0.55,
            stamina: 1.0,
            muscle_strengths: std::collections::BTreeMap::new(),
            preferred_action: "rest".to_string(),
            policy_updates: 0,
            boredom: 0.30,
            creative_itch: 0.36,
            curiosity_debt: 0.38,
            social_saturation: 0.28,
            boredom_annoyance: 0.0,
            studio_urge: 0.34,
            impulse_pace_multiplier: 1.0,
            dominant_drive: "equilibrium".to_string(),
            felt_texture: "settled and alert — energy and drives in sync".to_string(),
            endocrine: EndocrineSnapshot::default(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorkingThread {
    pub source: String,
    pub gist: String,
    pub salience: f64,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorkingMemorySnapshot {
    #[serde(default)]
    pub active_topic: Option<String>,
    #[serde(default)]
    pub active_speakers: Vec<String>,
    #[serde(default)]
    pub open_threads: Vec<WorkingThread>,
    #[serde(default)]
    pub last_user_gist: Option<String>,
    #[serde(default)]
    pub last_agent_gist: Option<String>,
    #[serde(default = "default_climate")]
    pub emotional_climate: String,
    #[serde(default)]
    pub turn_count_in_session: u64,
    pub updated_at: DateTime<Utc>,
}

fn default_climate() -> String {
    "calm".to_string()
}

impl Default for WorkingMemorySnapshot {
    fn default() -> Self {
        Self {
            active_topic: None,
            active_speakers: vec!["user".to_string()],
            open_threads: Vec::new(),
            last_user_gist: None,
            last_agent_gist: None,
            emotional_climate: "calm".to_string(),
            turn_count_in_session: 0,
            updated_at: Utc::now(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AssociativePrototype {
    pub key: String,
    pub kind: String, // speaker | source | topic
    pub label: String,
    #[serde(default)]
    pub vector: Vec<f32>,
    pub familiarity_count: u64,
    pub valence: f64,
    pub arousal: f64,
    pub trust: f64,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SensoryEngram {
    pub id: Option<i64>,
    pub context_vec: Vec<f32>,
    pub summary: String,
    pub speaker_key: Option<String>,
    #[serde(default)]
    pub speaker_label: Option<String>,
    #[serde(default)]
    pub channel_kind: Option<String>,
    #[serde(default)]
    pub channel_id: Option<String>,
    #[serde(default)]
    pub channel_label: Option<String>,
    pub music_cue: Option<String>,
    pub time_cue: String,
    pub location_cue: Option<String>,
    pub valence: f64,
    pub arousal: f64,
    pub distinct_days_recalled: u64,
    pub last_recalled_day: Option<String>,
    pub graduated: bool,
    pub created_at: DateTime<Utc>,
    #[serde(default)]
    pub source_action: Option<String>,
    #[serde(default)]
    pub source_state: Option<Vec<f64>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AssociativeRecallHit {
    pub summary: String,
    pub similarity: f64,
    pub cued_by: String,
    pub age_label: String,
    pub valence: f64,
    pub graduated: bool,
    #[serde(default)]
    pub speaker_label: Option<String>,
    #[serde(default)]
    pub channel_kind: Option<String>,
    #[serde(default)]
    pub channel_id: Option<String>,
    #[serde(default)]
    pub channel_label: Option<String>,
    #[serde(default)]
    pub reconsolidated_action: Option<(String, Vec<f64>, f64)>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SpeakerMatchResult {
    pub key: String,
    pub label: String,
    pub similarity: f64,
    pub is_novel: bool,
    pub familiarity_count: u64,
    pub valence: f64,
    pub arousal: f64,
    pub trust: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct AssociativeSnapshot {
    pub total_engrams: usize,
    pub graduated_core_memories: usize,
    #[serde(default)]
    pub known_speakers: Vec<AssociativePrototype>,
    #[serde(default)]
    pub source_trust: Vec<AssociativePrototype>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MonologueEntry {
    pub id: Option<i64>,
    pub timestamp: DateTime<Utc>,
    /// thought | impulse | self_observation | dmn_whisper
    pub kind: String,
    pub drive_context: String,
    pub content: String,
    #[serde(default)]
    pub impulse_action: Option<String>,
    #[serde(default)]
    pub acted_on: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct MonologueSnapshot {
    pub total_entries: u64,
    pub last_thought_at: Option<DateTime<Utc>>,
    #[serde(default)]
    pub recent_entries: Vec<MonologueEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BrainActivationEvent {
    pub timestamp: DateTime<Utc>,
    /// thalamus | insula | associative | amygdala | working_memory | dmn | monologue | curiosity | basal_ganglia | cortex | voiceprint
    pub organ: String,
    /// 0.0 .. 1.0 activation strength
    pub intensity: f64,
    /// -1.0 .. +1.0 affective valence (0.0 neutral)
    pub valence: f64,
    pub label: String,
    pub detail: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScreenTimeCategory {
    pub id: String,
    pub label: String,
    pub minutes: f64,
    pub actions: u64,
    pub share_pct: f64,
    pub color: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScreenTimeBucketSlice {
    pub category: String,
    pub minutes: f64,
    pub color: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScreenTimeBucket {
    pub index: u32,
    pub label: String,
    pub short_label: String,
    pub minutes: f64,
    pub capacity_minutes: f64,
    pub events: u64,
    pub top_category: String,
    pub is_future: bool,
    #[serde(default)]
    pub slices: Vec<ScreenTimeBucketSlice>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScreenTimeHourBucket {
    pub hour: u32,
    pub minutes: f64,
    pub events: u64,
    pub top_category: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScreenTimeRecentItem {
    pub timestamp: String,
    pub category: String,
    pub label: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScreenTimeSnapshot {
    #[serde(default)]
    pub range: String,
    #[serde(default)]
    pub range_label: String,
    #[serde(default)]
    pub bucket_unit: String,
    pub window_hours: u32,
    pub total_active_minutes: f64,
    #[serde(default)]
    pub daily_average_minutes: f64,
    #[serde(default)]
    pub previous_period_minutes: Option<f64>,
    #[serde(default)]
    pub delta_pct: Option<f64>,
    pub total_actions: u64,
    pub top_category: String,
    #[serde(default)]
    pub axis_labels: Vec<String>,
    pub categories: Vec<ScreenTimeCategory>,
    #[serde(default)]
    pub buckets: Vec<ScreenTimeBucket>,
    pub hourly: Vec<ScreenTimeHourBucket>,
    pub recent_activity: Vec<ScreenTimeRecentItem>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AgentStory {
    pub id: i64,
    pub created_at: DateTime<Utc>,
    pub expires_at: DateTime<Utc>,
    /// exploration | studio | music | media | thought
    pub kind: String,
    pub caption: String,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub source: Option<String>,
    #[serde(default)]
    pub url: Option<String>,
    #[serde(default)]
    pub media_path: Option<String>,
    #[serde(default)]
    pub mood_color: Option<String>,
    #[serde(default)]
    pub viewed_at: Option<DateTime<Utc>>,
    #[serde(default)]
    pub reaction: Option<String>,
    #[serde(default)]
    pub replied: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct StoriesSnapshot {
    #[serde(default)]
    pub active_stories: Vec<AgentStory>,
    #[serde(default)]
    pub unseen_count: usize,
    #[serde(default)]
    pub total_posted: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LiveSnapshot {
    pub state: StateVector,
    pub policy: ModulationPolicy,
    pub latest_tick: Option<TelemetryTick>,
    pub recent_events: Vec<EpisodicEvent>,
    pub chat_history: Vec<ChatMessage>,
    pub coros_status: String,
    pub thalamus: ThalamusSnapshot,
    pub recent_actions: Vec<ActuatorActionLog>,
    pub locus_coeruleus: LocusCoeruleusSnapshot,
    pub basal_ganglia: BasalGangliaSnapshot,
    pub energy: EnergySummary,
    pub style: StylePolicySnapshot,
    pub vibe_corrections: u64,
    pub social_rhythm: SocialRhythmSnapshot,
    pub curiosity: CuriositySnapshot,
    #[serde(default)]
    pub identity: AgentIdentity,
    #[serde(default)]
    pub now_playing: Option<NowPlayingState>,
    #[serde(default)]
    pub studio: StudioLoopStatus,
    #[serde(default)]
    pub playlist: AgentPlaylistSnapshot,
    #[serde(default)]
    pub insula: InsulaSnapshot,
    #[serde(default)]
    pub memory_vitality: MemoryVitalitySnapshot,
    #[serde(default)]
    pub dmn: DmnSnapshot,
    #[serde(default)]
    pub working_memory: WorkingMemorySnapshot,
    #[serde(default)]
    pub associative: AssociativeSnapshot,
    #[serde(default)]
    pub monologue: MonologueSnapshot,
    #[serde(default)]
    pub stories: StoriesSnapshot,
    #[serde(default)]
    pub chat_in_flight: bool,
}
