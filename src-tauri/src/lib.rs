#![allow(unused_imports)]
pub mod actuators;
pub mod app;
pub mod config;
pub mod core;
pub mod cortex;
pub mod db;
pub mod schemas;
pub mod sensors;
pub mod server;

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use chrono::{Local, Utc};
use serde::Serialize;
use tauri::{Emitter, State};
use tokio::sync::{broadcast, Mutex};
use tracing::{info, warn};

use crate::actuators::bluesky::{BlueskyClient, BskyReplyRef, ExternalScreenVerdict};
use crate::actuators::music::{
    add_track_to_agent_playlist, dispatch_music_takeover, is_actively_listening, load_now_playing,
    load_playlist_snapshot, read_mac_apple_music, remove_track_from_agent_playlist,
    resolve_live_now_playing, save_now_playing, set_playlist_meta,
};
use crate::actuators::push_apns::try_send_apns_silent_music_poll;
use crate::actuators::totem::{read_totem_snapshot, TotemHubSnapshot};
use crate::actuators::{ActuatorRequest, MotorCortex};
use crate::config::Settings;
use crate::core::amygdala::Amygdala;
use crate::core::associative::{AssociativeMemory, SensoryContextInput};
use crate::core::autonomic::{AutonomicCommand, AutonomicContext, AutonomicMotorCortex};
use crate::core::basal_ganglia::{BasalGanglia, BasalGangliaState};
use crate::core::broca::Broca;
use crate::core::chronos::TemporalCortex;
use crate::core::curiosity::{CuriosityEngine, CuriosityState, InnerImpulseOutcome};
use crate::core::dmn::{DefaultModeNetwork, DmnState};
use crate::core::energy::EnergyMeter;
use crate::core::fabric::PatternFabric;
use crate::core::insula::{Insula, InsulaState};
use crate::core::locus_coeruleus::{ComputeTier, LocusCoeruleus, LocusCoeruleusState};
use crate::core::memory::{ensure_memory_initialized, retrieve_selective_context};
use crate::core::monologue::{InternalMonologue, MonologueState};
use crate::core::plasticity::PlasticityGate;
use crate::core::predictive::{LearnedPatternState, PredictiveCore};
use crate::core::sandbox::{
    capture_webpage_screenshot, exec_bg_in_sandbox, exec_in_sandbox, run_sandbox_script,
    write_sandbox_file,
};
use crate::core::self_model::HarnessSelfModel;
use crate::core::social_rhythm::{SocialRhythm, SocialRhythmState};
use crate::core::style_learner::{StyleLearner, StyleLearnerState};
use crate::core::thalamus::{Thalamus, ThalamusState};
use crate::core::vibe_learner::{VibeLearner, VibeLearnerState};
use crate::core::voice::{
    decode_pcm16_base64, synthesize_local_speech_m4a, VoiceTurnRequest, VoiceTurnResponse,
};
use crate::cortex::agy::{
    cleanup_agy_conversation, generate_with_agy, generate_with_agy_custom,
    generate_with_agy_session, generate_with_agy_streaming_custom,
};
use crate::cortex::modulation::{
    build_modulated_prompt_with_self_model, compute_modulation_policy,
};
use crate::cortex::sleep_cycle::{run_sleep_cycle, SleepCycleSummary};
use crate::cortex::small_model::SmallModel;
use crate::db::EpisodicDb;
use crate::schemas::{
    ActuatorActionLog, AgentExperience, AgentIdentity, BasalGangliaSnapshot, BrainActivationEvent,
    CompiledSkill, CuriositySnapshot, EnergySummary, FtsHit, HealthResponse, IosIngestResponse,
    IosSignalPayload, LiveSnapshot, LocusCoeruleusSnapshot, MemoryTopic, ModulationPolicy,
    MonologueEntry, NowPlayingState, ScheduledCheckin, SocialRhythmSnapshot, StateVector,
    StudioLoopStatus, StudioStepLog, TelemetryTick, ThalamusSnapshot,
};
use crate::sensors::coros_agy::poll_coros_via_agy;
use crate::sensors::mac_telemetry::sample_mac_telemetry;
use crate::sensors::soundscape::AmbientSoundscape;
use crate::sensors::vision::AmbientVision;
use crate::sensors::wiz_udp::{read_wiz_state, set_wiz_scene, WizSceneResult};


pub use app::commands::{read_workspace_file_inner, WorkspaceFileContent};
pub use app::tags::{load_agent_identity, save_agent_identity, vision_latest_frame_path};

pub(crate) const LEARNED_STATE_KV_KEY: &str = "learned_pattern_state_v1";
pub(crate) const RECENT_WORKOUTS_KV_KEY: &str = "coros_recent_workouts_v1";
pub(crate) const THALAMUS_STATE_KV_KEY: &str = "thalamus_state_v1";
pub(crate) const LOCUS_COERULEUS_KV_KEY: &str = "locus_coeruleus_v1";
pub(crate) const BASAL_GANGLIA_KV_KEY: &str = "basal_ganglia_v1";
pub(crate) const VIBE_LEARNER_KV_KEY: &str = "vibe_learner_v1";
pub(crate) const STYLE_LEARNER_KV_KEY: &str = "style_learner_v1";
pub(crate) const SOCIAL_RHYTHM_KV_KEY: &str = "social_rhythm_v1";
pub(crate) const CURIOSITY_STATE_KV_KEY: &str = "curiosity_state_v1";
pub(crate) const INSULA_STATE_KV_KEY: &str = "insula_state_v1";
pub(crate) const DMN_STATE_KV_KEY: &str = "dmn_state_v1";
pub(crate) const MONOLOGUE_STATE_KV_KEY: &str = "monologue_state_v1";
pub(crate) const AGENT_IDENTITY_KV_KEY: &str = "agent_identity_v1";


#[derive(Debug, Clone)]
pub struct StudioWorkingNote {
    pub step: usize,
    pub phase: String,
    pub action_kind: String,
    pub thought: String,
    pub output_excerpt: String,
    pub timestamp: chrono::DateTime<Utc>,
}

pub struct AppState {
    pub settings: Settings,
    pub db: EpisodicDb,
    pub predictive_core: Mutex<PredictiveCore>,
    pub thalamus: Mutex<Thalamus>,
    pub locus_coeruleus: Mutex<LocusCoeruleus>,
    pub basal_ganglia: Mutex<BasalGanglia>,
    pub vibe_learner: Mutex<VibeLearner>,
    pub style_learner: Mutex<StyleLearner>,
    pub social_rhythm: Mutex<SocialRhythm>,
    pub curiosity: Mutex<CuriosityEngine>,
    pub insula: Arc<Mutex<Insula>>,
    pub fabric: Arc<Mutex<PatternFabric>>,
    pub dmn: Mutex<DefaultModeNetwork>,
    pub monologue: Mutex<InternalMonologue>,
    pub brain_tx: broadcast::Sender<BrainActivationEvent>,
    pub recent_activations: Mutex<VecDeque<BrainActivationEvent>>,
    pub last_decay_pass_at: Mutex<Option<chrono::DateTime<Utc>>>,
    pub foraging_in_progress: AtomicBool,
    pub plasticity_gate: PlasticityGate,
    pub current_state: Mutex<StateVector>,
    pub current_policy: Mutex<ModulationPolicy>,
    pub current_thalamus: Mutex<ThalamusSnapshot>,
    pub current_lc: Mutex<LocusCoeruleusSnapshot>,
    pub current_bg: Mutex<BasalGangliaSnapshot>,
    pub last_battery_watts: Mutex<Option<f64>>,
    pub last_coros_tick: Mutex<Option<TelemetryTick>>,
    pub coros_status: Mutex<String>,
    pub studio_status: Arc<Mutex<StudioLoopStatus>>,
    pub studio_cancel: Arc<AtomicBool>,
    pub studio_inbox: Arc<Mutex<Vec<String>>>,
    pub studio_notes: Arc<Mutex<VecDeque<StudioWorkingNote>>>,
    pub last_music_poll_at: Mutex<Option<chrono::DateTime<Utc>>>,
    pub music_reaction_in_flight: Arc<AtomicBool>,
    pub bluesky: Mutex<BlueskyClient>,
    pub autonomic: Mutex<AutonomicMotorCortex>,
    pub vision: Mutex<AmbientVision>,
    pub soundscape: Mutex<AmbientSoundscape>,
    pub last_bluesky_poll_at: Mutex<Option<chrono::DateTime<Utc>>>,
    pub last_bluesky_signal_at: Mutex<Option<chrono::DateTime<Utc>>>,
    pub bluesky_signal_in_flight: AtomicBool,
    pub chat_in_flight: Arc<AtomicBool>,
    pub agency_wake: Arc<tokio::sync::Notify>,
    pub agency_loop_active: Arc<AtomicBool>,
    pub followup_generation: Arc<std::sync::atomic::AtomicU64>,
}

impl AppState {
    pub fn new(settings: Settings) -> Result<Self, String> {
        let db = EpisodicDb::open(&settings.db_path)?;
        ensure_memory_initialized(&settings, &db);
        if db.get_kv(AGENT_IDENTITY_KV_KEY).ok().flatten().is_none()
            && !settings.default_agent_name.trim().is_empty()
        {
            let mut init_id = AgentIdentity::default();
            init_id.name = settings.default_agent_name.clone();
            save_agent_identity(&db, &init_id);
        }
        CuriosityEngine::seed_defaults_if_empty(&db);
        AssociativeMemory::seed_default_prototypes(&db);
        if db.backfill_memory_traces_if_empty() > 0 {
            let _ = Amygdala::run_decay_pass(&db, Utc::now());
        }
        let initial_state = db.get_latest_state()?.unwrap_or_default();
        let persisted_learned: Option<LearnedPatternState> = db
            .get_kv(LEARNED_STATE_KV_KEY)?
            .and_then(|raw| serde_json::from_str(&raw).ok());
        let persisted_thalamus: Option<ThalamusState> = db
            .get_kv(THALAMUS_STATE_KV_KEY)?
            .and_then(|raw| serde_json::from_str(&raw).ok());
        let persisted_lc: Option<LocusCoeruleusState> = db
            .get_kv(LOCUS_COERULEUS_KV_KEY)?
            .and_then(|raw| serde_json::from_str(&raw).ok());
        let persisted_bg: Option<BasalGangliaState> = db
            .get_kv(BASAL_GANGLIA_KV_KEY)?
            .and_then(|raw| serde_json::from_str(&raw).ok());
        let persisted_vibe: Option<VibeLearnerState> = db
            .get_kv(VIBE_LEARNER_KV_KEY)?
            .and_then(|raw| serde_json::from_str(&raw).ok());
        let persisted_style: Option<StyleLearnerState> = db
            .get_kv(STYLE_LEARNER_KV_KEY)?
            .and_then(|raw| serde_json::from_str(&raw).ok());
        let persisted_social: Option<SocialRhythmState> = db
            .get_kv(SOCIAL_RHYTHM_KV_KEY)?
            .and_then(|raw| serde_json::from_str(&raw).ok());
        let persisted_curiosity: Option<CuriosityState> = db
            .get_kv(CURIOSITY_STATE_KV_KEY)?
            .and_then(|raw| serde_json::from_str(&raw).ok());
        let persisted_insula: Option<InsulaState> = db
            .get_kv(INSULA_STATE_KV_KEY)?
            .and_then(|raw| serde_json::from_str(&raw).ok());
        let persisted_dmn: Option<DmnState> = db
            .get_kv(DMN_STATE_KV_KEY)?
            .and_then(|raw| serde_json::from_str(&raw).ok());
        let persisted_mono: Option<MonologueState> = db
            .get_kv(MONOLOGUE_STATE_KV_KEY)?
            .and_then(|raw| serde_json::from_str(&raw).ok());

        let mut core = PredictiveCore::new(settings.ema_alpha, persisted_learned);
        if let Ok(last_wid) = db.get_last_known_workout_id() {
            core.set_last_workout_id(last_wid);
        }

        let thalamus = Thalamus::new(persisted_thalamus, settings.latitude, settings.longitude);
        let initial_thalamus = thalamus.snapshot(Utc::now());
        let lc = LocusCoeruleus::new(persisted_lc);
        let initial_lc = lc.snapshot(None);
        let bg = BasalGanglia::new(persisted_bg);
        let initial_bg = bg.snapshot();
        let vibe_learner = VibeLearner::new(persisted_vibe);
        let style_learner = StyleLearner::new(persisted_style);
        let social_rhythm = SocialRhythm::new(persisted_social);
        let curiosity = CuriosityEngine::new(persisted_curiosity);
        let insula = Insula::new(persisted_insula);
        let fabric = PatternFabric::load_or_seed(&db);
        let dmn = DefaultModeNetwork::new(persisted_dmn);
        let monologue = InternalMonologue::new(persisted_mono);
        let autonomic = AutonomicMotorCortex::new(&db);
        let vision = AmbientVision::new(&db);
        let soundscape = AmbientSoundscape::new(&db);
        let (brain_tx, _) = broadcast::channel(128);

        let initial_tick = db.get_latest_telemetry_tick().unwrap_or(None);
        let init_style = style_learner.compute_policy("Clear", &initial_state);
        let initial_policy = compute_modulation_policy(
            &vibe_learner,
            &init_style,
            &initial_state,
            initial_tick.as_ref(),
            Some(&initial_thalamus),
            initial_tick
                .as_ref()
                .and_then(|t| core.hrv_delta_pct(t)),
            0.0,
            0,
            core.learned_hours_count(),
        );

        let coros_status = if settings.mock_hardware {
            "simulated".to_string()
        } else {
            "syncing".to_string()
        };

        let initial_studio = StudioLoopStatus {
            active: false,
            title: None,
            phase: None,
            progress: None,
            goal: None,
            step: 0,
            max_steps: settings.creative_max_steps,
            effort: settings.creative_effort.clone(),
            last_note: None,
            started_at: None,
            recent_steps: Vec::new(),
            artifacts: Vec::new(),
        };

        Ok(Self {
            settings,
            db,
            predictive_core: Mutex::new(core),
            thalamus: Mutex::new(thalamus),
            locus_coeruleus: Mutex::new(lc),
            basal_ganglia: Mutex::new(bg),
            vibe_learner: Mutex::new(vibe_learner),
            style_learner: Mutex::new(style_learner),
            social_rhythm: Mutex::new(social_rhythm),
            curiosity: Mutex::new(curiosity),
            insula: Arc::new(Mutex::new(insula)),
            fabric: Arc::new(Mutex::new(fabric)),
            dmn: Mutex::new(dmn),
            monologue: Mutex::new(monologue),
            brain_tx,
            recent_activations: Mutex::new(VecDeque::with_capacity(64)),
            last_decay_pass_at: Mutex::new(None),
            foraging_in_progress: AtomicBool::new(false),
            plasticity_gate: PlasticityGate::new(),
            current_state: Mutex::new(initial_state),
            current_policy: Mutex::new(initial_policy),
            current_thalamus: Mutex::new(initial_thalamus),
            current_lc: Mutex::new(initial_lc),
            current_bg: Mutex::new(initial_bg),
            last_battery_watts: Mutex::new(None),
            last_coros_tick: Mutex::new(initial_tick),
            coros_status: Mutex::new(coros_status),
            studio_status: Arc::new(Mutex::new(initial_studio)),
            studio_cancel: Arc::new(AtomicBool::new(false)),
            studio_inbox: Arc::new(Mutex::new(Vec::new())),
            studio_notes: Arc::new(Mutex::new(VecDeque::with_capacity(8))),
            last_music_poll_at: Mutex::new(None),
            music_reaction_in_flight: Arc::new(AtomicBool::new(false)),
            bluesky: Mutex::new(BlueskyClient::new()),
            autonomic: Mutex::new(autonomic),
            vision: Mutex::new(vision),
            soundscape: Mutex::new(soundscape),
            last_bluesky_poll_at: Mutex::new(None),
            last_bluesky_signal_at: Mutex::new(None),
            bluesky_signal_in_flight: AtomicBool::new(false),
            chat_in_flight: Arc::new(AtomicBool::new(false)),
            agency_wake: Arc::new(tokio::sync::Notify::new()),
            agency_loop_active: Arc::new(AtomicBool::new(false)),
            followup_generation: Arc::new(std::sync::atomic::AtomicU64::new(0)),
        })
    }

    /// Broadcast a real-time organ activation pulse to `/api/brain/stream` SSE subscribers
    /// and store it in the recent ring buffer (zero tokens).
    pub async fn emit_activation(
        &self,
        organ: &str,
        intensity: f64,
        valence: f64,
        label: impl Into<String>,
        detail: impl Into<String>,
    ) -> BrainActivationEvent {
        let ev = BrainActivationEvent {
            timestamp: Utc::now(),
            organ: organ.to_string(),
            intensity: intensity.clamp(0.0, 1.0),
            valence: valence.clamp(-1.0, 1.0),
            label: label.into(),
            detail: detail.into(),
        };
        {
            let mut ring = self.recent_activations.lock().await;
            ring.push_back(ev.clone());
            while ring.len() > 64 {
                ring.pop_front();
            }
        }
        let _ = self.brain_tx.send(ev.clone());
        ev
    }

    pub async fn get_recent_activations(&self, limit: usize) -> Vec<BrainActivationEvent> {
        let ring = self.recent_activations.lock().await;
        ring.iter().rev().take(limit).cloned().collect()
    }

}


#[derive(Debug, Serialize)]
pub struct ChatReply {
    pub text: String,
    pub bubbles: Vec<String>,
    pub state: StateVector,
    pub policy: ModulationPolicy,
    pub silent_closure: bool,
}


/// Spawn the pure-Rust lightweight (~0W idle) background sensor, agency, and sandbox tick loops
/// for a single agent instance. Only the primary agent polls host-level COROS biometrics;
/// secondary agents optionally mirror the primary host's latest physiology reading when their
/// `connections.physiology` policy allows reads.
pub fn spawn_agent_background_loops(
    bg_state: Arc<AppState>,
    host_state: Option<Arc<AppState>>,
) {
    let agency_state = Arc::clone(&bg_state);
    tokio::spawn(async move {
        agency_state.run_agency_feedback_daemon().await;
    });

    tokio::spawn(async move {
        let is_primary = host_state.is_none() && bg_state.settings.is_primary_agent;
        // Immediate Mac + baseline tick
        bg_state.run_sensor_tick(false).await;

        // Initial COROS sync (primary host only, when physiology connection enabled)
        if is_primary && bg_state.settings.effective().connections.physiology.can_read() {
            let coros_init_state = Arc::clone(&bg_state);
            tokio::spawn(async move {
                coros_init_state.run_sensor_tick(true).await;
            });
        }

        let coros_every_secs = bg_state.settings.coros_poll_interval_min * 60;
        let mut elapsed_since_coros: u64 = 0;
        let mut elapsed_since_sandbox_ticks: u64 = 0;

        loop {
            let sleep_secs = bg_state.current_lc.lock().await.recommended_poll_sec.max(10);
            tokio::time::sleep(Duration::from_secs(sleep_secs)).await;
            elapsed_since_coros += sleep_secs;
            elapsed_since_sandbox_ticks += sleep_secs;

            // Secondary agents mirror host physiology tick without duplicating network polls
            if let Some(ref host) = host_state {
                if bg_state.settings.effective().connections.physiology.can_read() {
                    let host_tick = host.last_coros_tick.lock().await.clone();
                    if host_tick.is_some() {
                        *bg_state.last_coros_tick.lock().await = host_tick;
                        *bg_state.coros_status.lock().await = "synced (host)".to_string();
                    }
                }
            }

            let should_poll_coros = is_primary && elapsed_since_coros >= coros_every_secs;
            if should_poll_coros {
                elapsed_since_coros = 0;
            }
            bg_state.run_sensor_tick(should_poll_coros).await;

            // Run optional lightweight headless ticks for any user-registered sandboxes
            // that configured `tick_cmd` (skips if UI recently wrote `state.json`).
            if elapsed_since_sandbox_ticks >= 180 {
                elapsed_since_sandbox_ticks = 0;
                let ticked_sandboxes: Vec<_> = bg_state
                    .settings
                    .effective()
                    .sandboxes
                    .into_iter()
                    .filter(|sb| sb.tick_cmd.as_deref().is_some_and(|c| !c.trim().is_empty()))
                    .collect();
                if !ticked_sandboxes.is_empty() {
                    use chrono::Timelike;
                    let now_loc = chrono::Local::now();
                    let hour = now_loc.hour() as f64 + (now_loc.minute() as f64 / 60.0);
                    let (ambient_light, ambient_motion) = {
                        let vis = bg_state.vision.lock().await;
                        let luma = vis.state.last_luma.unwrap_or_else(|| {
                            let rad = std::f64::consts::PI * ((hour - 6.0) / 12.0);
                            (0.15 + 0.70 * rad.sin().max(0.0)).clamp(0.05, 0.95)
                        });
                        (luma.clamp(0.0, 1.0), vis.state.last_motion.unwrap_or(0.0).clamp(0.0, 1.0))
                    };
                    let (sound_energy, sound_low, sound_high) = {
                        let ss = bg_state.soundscape.lock().await;
                        (
                            ss.state.energy_norm.clamp(0.0, 1.0),
                            ss.state.band_low.clamp(0.0, 1.0),
                            ss.state.band_high.clamp(0.0, 1.0),
                        )
                    };
                    let sig_json = serde_json::json!({
                        "hour": hour,
                        "ambientLight": ambient_light,
                        "ambientMotion": ambient_motion,
                        "soundEnergy": sound_energy,
                        "soundLow": sound_low,
                        "soundHigh": sound_high,
                        "presence": 0,
                        "quietSec": 180
                    })
                    .to_string();

                    for sb in ticked_sandboxes {
                        let Some(tick_cmd) = sb.tick_cmd.as_deref().map(str::trim).filter(|c| !c.is_empty()) else {
                            continue;
                        };
                        let sb_dir = sb.resolve_dir(&bg_state.settings.sandbox_dir);
                        if !sb_dir.is_dir() {
                            continue;
                        }
                        let state_file = sb_dir.join("state.json");
                        let ui_active = state_file
                            .metadata()
                            .ok()
                            .and_then(|m| m.modified().ok())
                            .and_then(|t| t.elapsed().ok())
                            .is_some_and(|age| age.as_secs() < 45);
                        if ui_active {
                            continue;
                        }
                        let mut cmd = tokio::process::Command::new("sh");
                        cmd.arg("-lc")
                            .arg(format!("{tick_cmd} \"$SUBCORE_SENSORS_JSON\" 4"))
                            .env("SUBCORE_SENSORS_JSON", &sig_json)
                            .current_dir(&sb_dir)
                            .kill_on_drop(true);
                        match tokio::time::timeout(Duration::from_secs(5), cmd.output()).await {
                            Ok(Ok(out)) if out.status.success() => {
                                if let Ok(v) = serde_json::from_slice::<serde_json::Value>(&out.stdout) {
                                    if let Some(tel) = v.get("telemetry") {
                                        if let Ok(s) = serde_json::to_string(tel) {
                                            let kv_key = format!("sandbox_telemetry_{}_v1", sb.id);
                                            let _ = bg_state.db.set_kv(&kv_key, &s);
                                        }
                                    }
                                }
                            }
                            Ok(Ok(out)) => {
                                warn!(
                                    "Sandbox '{}' headless tick failed: {}",
                                    sb.id,
                                    String::from_utf8_lossy(&out.stderr).trim()
                                );
                            }
                            Ok(Err(e)) => warn!("Sandbox '{}' headless tick spawn failed: {e}", sb.id),
                            Err(_) => warn!("Sandbox '{}' headless tick timed out", sb.id),
                        }
                    }
                }
            }
        }
    });
}

pub fn run() {
    let _ = tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .try_init();

    let settings = Settings::load();
    let app_state = Arc::new(AppState::new(settings).expect("failed to initialize Subcore state"));
    let hub = Arc::new(server::AgentHub::boot(Arc::clone(&app_state)));

    let hub_http = Arc::clone(&hub);
    let hub_bg = Arc::clone(&hub);
    tauri::Builder::default()
        .manage(app_state)
        .setup(move |_app| {
            tauri::async_runtime::spawn(async move {
                server::start_companion_hub_server(hub_http).await;
            });
            tauri::async_runtime::spawn(async move {
                hub_bg.spawn_all_background_loops();
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            app::commands::get_health,
            app::commands::get_snapshot,
            app::commands::send_message,
            app::commands::sync_coros_now,
            app::commands::toggle_plasticity,
            app::commands::set_ambient_scene,
            app::commands::trigger_sleep_cycle,
            app::commands::log_note,
            app::commands::read_workspace_file,
            app::commands::open_workspace_file,
            app::commands::open_external_url,
            app::commands::list_checkins,
            app::commands::upsert_checkin,
            app::commands::delete_checkin,
            app::commands::ingest_ios_signal,
            app::commands::trigger_focus_mode,
            app::commands::send_test_push,
            app::commands::list_actuator_actions,
            app::commands::get_energy_summary,
            app::commands::search_memory,
            app::commands::list_memory_topics,
            app::commands::list_skills,
            app::commands::record_feedback,
            app::commands::correct_vibe,
            app::commands::get_curiosity,
            app::commands::trigger_curiosity_forage,
            app::commands::get_social_rhythm,
            app::commands::get_totem_status,
            app::commands::trigger_totem_action,
        ])
        .run(tauri::generate_context!())
        .expect("error while running Subcore desktop app");
}

