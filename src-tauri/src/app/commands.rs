#![allow(unused_imports)]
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

use crate::{
    AppState, ChatReply, StudioWorkingNote,
    LEARNED_STATE_KV_KEY, RECENT_WORKOUTS_KV_KEY, THALAMUS_STATE_KV_KEY,
    LOCUS_COERULEUS_KV_KEY, BASAL_GANGLIA_KV_KEY, VIBE_LEARNER_KV_KEY,
    STYLE_LEARNER_KV_KEY, SOCIAL_RHYTHM_KV_KEY, CURIOSITY_STATE_KV_KEY,
    INSULA_STATE_KV_KEY, DMN_STATE_KV_KEY, MONOLOGUE_STATE_KV_KEY,
    AGENT_IDENTITY_KV_KEY,
};

use super::tags::*;

#[tauri::command]
pub async fn get_health(app_state: State<'_, Arc<AppState>>) -> Result<HealthResponse, String> {
    let coros_status = app_state.coros_status.lock().await.clone();
    Ok(HealthResponse {
        status: "ok".to_string(),
        runtime: "rust-tauri".to_string(),
        llm_backend: "agy".to_string(),
        mock_hardware: app_state.settings.mock_hardware,
        coros_status,
        wiz_bulbs_configured: app_state.settings.wiz_bulb_ips.len(),
        timestamp: Utc::now().to_rfc3339(),
    })
}


#[tauri::command]
pub async fn get_snapshot(app_state: State<'_, Arc<AppState>>) -> Result<LiveSnapshot, String> {
    app_state.build_snapshot().await
}

#[tauri::command]
pub async fn send_message(
    text: String,
    app: tauri::AppHandle,
    app_state: State<'_, Arc<AppState>>,
) -> Result<ChatReply, String> {
    app_state.process_user_message(&text, Some(app)).await
}

#[tauri::command]
pub async fn sync_coros_now(app_state: State<'_, Arc<AppState>>) -> Result<LiveSnapshot, String> {
    app_state.run_sensor_tick(true).await;
    get_snapshot(app_state).await
}

#[tauri::command]
pub async fn toggle_plasticity(app_state: State<'_, Arc<AppState>>) -> Result<bool, String> {
    let locked = app_state.plasticity_gate.toggle();
    app_state.current_state.lock().await.plasticity_locked = locked;
    Ok(locked)
}

#[tauri::command]
pub async fn set_ambient_scene(
    brightness: i64,
    colortemp: i64,
    app_state: State<'_, Arc<AppState>>,
) -> Result<WizSceneResult, String> {
    let res = set_wiz_scene(&app_state.settings, brightness, colortemp).await;
    let _ = app_state.db.insert_actuator_action(&ActuatorActionLog {
        id: None,
        timestamp: Utc::now(),
        actuator: "wiz_lights".to_string(),
        tier: "tier0_reflex".to_string(),
        summary: format!(
            "Manual WiZ scene {}K @ {:.0}%",
            res.colortemp,
            (res.brightness as f64 / 255.0) * 100.0
        ),
        status: res.status.clone(),
        payload_json: serde_json::to_string(&res).unwrap_or_default(),
        reversible: true,
    });
    Ok(res)
}

#[tauri::command]
pub async fn ingest_ios_signal(
    payload: IosSignalPayload,
    app_state: State<'_, Arc<AppState>>,
) -> Result<IosIngestResponse, String> {
    app_state.ingest_ios_signal(payload).await
}

#[tauri::command]
pub async fn trigger_focus_mode(
    enabled: bool,
    reason: Option<String>,
    app_state: State<'_, Arc<AppState>>,
) -> Result<ActuatorActionLog, String> {
    Ok(MotorCortex::execute(
        ActuatorRequest::FocusMode {
            enabled,
            reason: reason.unwrap_or_else(|| "manual trigger".to_string()),
        },
        &app_state.settings,
        &app_state.db,
    )
    .await)
}

#[tauri::command]
pub async fn send_test_push(
    title: Option<String>,
    body: Option<String>,
    app_state: State<'_, Arc<AppState>>,
) -> Result<ActuatorActionLog, String> {
    Ok(MotorCortex::execute(
        ActuatorRequest::PushNotify {
            title: title.unwrap_or_else(|| "Subcore Connected".to_string()),
            body: body.unwrap_or_else(|| {
                "Your Mac Hub can now reach your iPhone proactively.".to_string()
            }),
            priority: 3,
            tags: vec!["brain".to_string()],
            reason: "manual test".to_string(),
        },
        &app_state.settings,
        &app_state.db,
    )
    .await)
}

#[tauri::command]
pub async fn list_actuator_actions(
    app_state: State<'_, Arc<AppState>>,
) -> Result<Vec<ActuatorActionLog>, String> {
    app_state.db.get_recent_actuator_actions(20)
}

#[tauri::command]
pub async fn get_energy_summary(
    app_state: State<'_, Arc<AppState>>,
) -> Result<EnergySummary, String> {
    let batt = *app_state.last_battery_watts.lock().await;
    app_state.db.summarize_energy_24h(batt)
}

#[tauri::command]
pub async fn search_memory(
    query: String,
    app_state: State<'_, Arc<AppState>>,
) -> Result<Vec<FtsHit>, String> {
    app_state.db.search_past_experience(&query, 10)
}

#[tauri::command]
pub async fn list_memory_topics(
    app_state: State<'_, Arc<AppState>>,
) -> Result<Vec<MemoryTopic>, String> {
    app_state.db.list_memory_topics()
}

#[tauri::command]
pub async fn list_skills(app_state: State<'_, Arc<AppState>>) -> Result<Vec<CompiledSkill>, String> {
    app_state.db.list_skills()
}

#[tauri::command]
pub async fn record_feedback(
    positive: bool,
    app_state: State<'_, Arc<AppState>>,
) -> Result<BasalGangliaSnapshot, String> {
    app_state.record_user_feedback(positive).await
}

#[tauri::command]
pub async fn correct_vibe(
    vibe: String,
    app_state: State<'_, Arc<AppState>>,
) -> Result<LiveSnapshot, String> {
    let (_, snap) = app_state.correct_vibe(&vibe).await?;
    Ok(snap)
}

#[tauri::command]
pub async fn get_curiosity(
    app_state: State<'_, Arc<AppState>>,
) -> Result<CuriositySnapshot, String> {
    Ok(app_state.curiosity.lock().await.snapshot(
        &app_state.db,
        &app_state.settings.inner_notebook_path,
        &app_state.settings.sandbox_dir,
    ))
}

#[tauri::command]
pub async fn trigger_curiosity_forage(
    topic: Option<String>,
    mode: Option<String>,
    app_state: State<'_, Arc<AppState>>,
) -> Result<AgentExperience, String> {
    app_state
        .trigger_curiosity_forage(topic.as_deref(), mode.as_deref())
        .await
}

#[tauri::command]
pub async fn get_social_rhythm(
    app_state: State<'_, Arc<AppState>>,
) -> Result<SocialRhythmSnapshot, String> {
    Ok(app_state.social_rhythm.lock().await.snapshot(Local::now()))
}

#[tauri::command]
pub async fn get_totem_status(app_state: State<'_, Arc<AppState>>) -> Result<TotemHubSnapshot, String> {
    let mut snap = read_totem_snapshot(&app_state.settings).await;
    crate::actuators::totem::apply_totem_aliases(&mut snap, &app_state.db);
    Ok(snap)
}

#[tauri::command]
pub async fn trigger_totem_action(
    action: String,
    target: String,
    setting: Option<String>,
    value: Option<String>,
    reason: Option<String>,
    app_state: State<'_, Arc<AppState>>,
) -> Result<ActuatorActionLog, String> {
    Ok(MotorCortex::execute(
        ActuatorRequest::TotemAction {
            action,
            target,
            setting,
            value,
            reason: reason.unwrap_or_else(|| "manual trigger".to_string()),
        },
        &app_state.settings,
        &app_state.db,
    )
    .await)
}

#[tauri::command]
pub async fn trigger_sleep_cycle(
    app_state: State<'_, Arc<AppState>>,
) -> Result<SleepCycleSummary, String> {
    let state = app_state.current_state.lock().await.clone();
    {
        let mut fab = app_state.fabric.lock().await;
        let _ = fab.quiet_rem_replay(0.92, Utc::now());
        fab.save(&app_state.db);
    }
    run_sleep_cycle(&app_state.settings, &app_state.db, &state).await
}

#[derive(Debug, Serialize)]
pub struct WorkspaceFileContent {
    pub path: String,
    pub name: String,
    pub is_markdown: bool,
    pub content: String,
}

pub fn resolve_safe_workspace_path(raw_path: &str) -> Result<std::path::PathBuf, String> {
    let cleaned = raw_path
        .trim()
        .trim_start_matches("file://")
        .split('#')
        .next()
        .unwrap_or("")
        .trim();
    if cleaned.is_empty() {
        return Err("Empty file path".to_string());
    }
    let cwd = std::env::current_dir().map_err(|e| format!("Failed to resolve workspace: {e}"))?;
    let cwd_canon = cwd.canonicalize().map_err(|e| e.to_string())?;
    let candidate = if std::path::Path::new(cleaned).is_absolute() {
        std::path::PathBuf::from(cleaned)
    } else {
        cwd_canon.join(cleaned)
    };
    let canon = candidate
        .canonicalize()
        .map_err(|e| format!("File not found ({cleaned}): {e}"))?;
    if !canon.starts_with(&cwd_canon) {
        return Err("Access outside the Subcore workspace is not allowed".to_string());
    }
    if !canon.is_file() {
        return Err("Path is not a file".to_string());
    }
    Ok(canon)
}

pub fn read_workspace_file_inner(path: &str) -> Result<WorkspaceFileContent, String> {
    let canon = resolve_safe_workspace_path(path)?;
    let meta = std::fs::metadata(&canon).map_err(|e| e.to_string())?;
    if meta.len() > 512 * 1024 {
        return Err("File is larger than 512 KB preview limit".to_string());
    }
    let content = std::fs::read_to_string(&canon).map_err(|e| format!("Failed to read file: {e}"))?;
    let name = canon
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| path.to_string());
    let is_markdown = name.to_ascii_lowercase().ends_with(".md")
        || name.to_ascii_lowercase().ends_with(".markdown");
    Ok(WorkspaceFileContent {
        path: canon.display().to_string(),
        name,
        is_markdown,
        content,
    })
}

#[tauri::command]
pub async fn read_workspace_file(path: String) -> Result<WorkspaceFileContent, String> {
    read_workspace_file_inner(&path)
}

#[tauri::command]
pub async fn open_workspace_file(path: String) -> Result<(), String> {
    let canon = resolve_safe_workspace_path(&path)?;
    tokio::process::Command::new("open")
        .arg(&canon)
        .spawn()
        .map_err(|e| format!("Failed to open file: {e}"))?;
    Ok(())
}

#[tauri::command]
pub async fn open_external_url(url: String) -> Result<(), String> {
    let trimmed = url.trim();
    if !(trimmed.starts_with("http://") || trimmed.starts_with("https://")) {
        return Err("Only http:// or https:// URLs can be opened externally".to_string());
    }
    tokio::process::Command::new("open")
        .arg(trimmed)
        .spawn()
        .map_err(|e| format!("Failed to open URL in browser: {e}"))?;
    Ok(())
}

#[tauri::command]
pub async fn log_note(note: String, app_state: State<'_, Arc<AppState>>) -> Result<String, String> {
    app_state.log_user_note(&note).await
}

#[tauri::command]
pub async fn list_checkins(
    app_state: State<'_, Arc<AppState>>,
) -> Result<Vec<ScheduledCheckin>, String> {
    app_state.db.list_checkins()
}

#[tauri::command]
pub async fn upsert_checkin(
    checkin: ScheduledCheckin,
    app_state: State<'_, Arc<AppState>>,
) -> Result<ScheduledCheckin, String> {
    app_state.db.upsert_checkin(&checkin)
}

#[tauri::command]
pub async fn delete_checkin(id: i64, app_state: State<'_, Arc<AppState>>) -> Result<(), String> {
    app_state.db.delete_checkin(id)
}

