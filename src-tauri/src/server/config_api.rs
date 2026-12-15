use std::sync::Arc;
use std::time::Duration;

use axum::extract::{Path as AxumPath, State};
use axum::http::StatusCode;
use axum::Json;
use serde::Deserialize;

use crate::actuators::music::load_playlist_snapshot;
use crate::actuators::totem::read_totem_snapshot;
use crate::AppState;

#[derive(Deserialize, Default)]
pub(super) struct ConfigUpdatePayload {
    #[serde(default)]
    onboarding_completed: Option<bool>,
    #[serde(default)]
    user_name: Option<String>,
    #[serde(default)]
    agent_name: Option<String>,
    #[serde(default)]
    agent_tagline: Option<String>,
    #[serde(default)]
    cortex_provider: Option<String>,
    #[serde(default)]
    cortex_api_url: Option<String>,
    #[serde(default)]
    cortex_api_key: Option<String>,
    #[serde(default)]
    cortex_model: Option<String>,
    #[serde(default)]
    agy_bin: Option<String>,
    #[serde(default)]
    agy_model: Option<String>,
    #[serde(default)]
    agy_effort: Option<String>,
    #[serde(default)]
    tts_voice: Option<String>,
    #[serde(default)]
    small_llm_url: Option<String>,
    #[serde(default)]
    small_llm_model: Option<String>,
    #[serde(default)]
    small_llm_api_key: Option<String>,
    #[serde(default)]
    mock_hardware: Option<bool>,
    #[serde(default)]
    latitude: Option<f64>,
    #[serde(default)]
    longitude: Option<f64>,
    #[serde(default)]
    bsky_handle: Option<String>,
    #[serde(default)]
    bsky_app_password: Option<String>,
    #[serde(default)]
    bsky_pds_url: Option<String>,
    #[serde(default)]
    bsky_enabled: Option<bool>,
    #[serde(default)]
    totem_url: Option<String>,
    #[serde(default)]
    totem_token: Option<String>,
    #[serde(default)]
    sandbox_github_repo: Option<String>,
    #[serde(default)]
    sandbox_deploy_url: Option<String>,
    #[serde(default)]
    ntfy_topic_url: Option<String>,
    #[serde(default)]
    apns_bundle_id: Option<String>,
    #[serde(default)]
    local_repo_path: Option<String>,
    #[serde(default)]
    codesign_identity: Option<String>,
    #[serde(default)]
    allow_agent_rebuild: Option<bool>,
    #[serde(default)]
    ios_device_id: Option<String>,
    #[serde(default)]
    auto_deploy_ios_on_rebuild: Option<bool>,
}

async fn probe_local_http(url: &str) -> bool {
    let Ok(client) = reqwest::Client::builder()
        .timeout(Duration::from_millis(350))
        .build()
    else {
        return false;
    };
    client
        .get(url)
        .send()
        .await
        .map(|r| r.status().is_success())
        .unwrap_or(false)
}

async fn build_config_response(state: &AppState) -> serde_json::Value {
    let eff = state.settings.effective();
    let file_cfg = crate::config::load_file_config(&state.settings.config_path);
    let identity = crate::load_agent_identity(&state.db);
    let has_existing_history = state
        .db
        .get_recent_messages(1)
        .map(|v| !v.is_empty())
        .unwrap_or(false);
    let onboarding_completed = file_cfg.onboarding_completed || has_existing_history;

    let agy_resolved = crate::cortex::agy::resolve_agy_binary(&eff.agy_bin);
    let codex_resolved = crate::cortex::agy::resolve_codex_binary();
    let claude_resolved = crate::cortex::agy::resolve_claude_binary();
    let resolved_provider = crate::cortex::agy::resolve_cortex_provider(&eff);
    let docker_installed = which::which("docker").is_ok();
    let ffmpeg_installed = which::which("ffmpeg").is_ok();
    let totem_installed = crate::actuators::totem::resolve_totem_binary(&eff.totem_bin).is_some();
    let (ollama_reachable, kokoro_reachable) = tokio::join!(
        probe_local_http("http://127.0.0.1:11434/api/tags"),
        probe_local_http("http://127.0.0.1:8089/health"),
    );

    let diagnostics = serde_json::json!({
        "agy_installed": agy_resolved.is_some(),
        "agy_path": agy_resolved.map(|p| p.display().to_string()),
        "codex_installed": codex_resolved.is_some(),
        "claude_installed": claude_resolved.is_some(),
        "apple_fm_available": cfg!(target_os = "macos"),
        "docker_installed": docker_installed,
        "ffmpeg_installed": ffmpeg_installed,
        "totem_installed": totem_installed,
        "ollama_reachable": ollama_reachable,
        "kokoro_reachable": kokoro_reachable,
    });

    serde_json::json!({
        "app_version": env!("CARGO_PKG_VERSION"),
        "running_git_sha": crate::core::local_rebuild::RUNNING_GIT_SHA,
        "onboarding_completed": onboarding_completed,
        "config_path": state.settings.config_path.display().to_string(),
        "user_name": eff.user_name,
        "agent_name": identity.name,
        "agent_tagline": identity.tagline,
        "cortex_provider": eff.cortex_provider,
        "resolved_cortex_provider": resolved_provider,
        "cortex_api_url": eff.cortex_api_url,
        "cortex_model": eff.cortex_model,
        "has_cortex_api_key": eff.cortex_api_key.as_deref().is_some_and(|s| !s.is_empty()),
        "agy_bin": eff.agy_bin,
        "agy_model": eff.agy_model,
        "agy_effort": eff.agy_effort,
        "tts_voice": eff.tts_voice,
        "small_llm_url": eff.small_llm_url,
        "small_llm_model": eff.small_llm_model,
        "has_small_llm_api_key": eff.small_llm_api_key.as_deref().is_some_and(|s| !s.is_empty()),
        "small_llm_backend": crate::cortex::small_model::SmallModel::backend_label(&eff),
        "mock_hardware": eff.mock_hardware,
        "api_port": eff.api_port,
        "latitude": eff.latitude,
        "longitude": eff.longitude,
        "bsky_handle": eff.bsky_handle,
        "has_bsky_app_password": eff.bsky_app_password.as_deref().is_some_and(|s| !s.is_empty()),
        "bsky_pds_url": eff.bsky_pds_url,
        "bsky_enabled": eff.bsky_enabled,
        "totem_url": eff.totem_url,
        "has_totem_token": eff.totem_token.as_deref().is_some_and(|s| !s.is_empty()),
        "sandbox_github_repo": eff.sandbox_github_repo,
        "sandbox_deploy_url": eff.sandbox_deploy_url,
        "ntfy_topic_url": eff.ntfy_topic_url,
        "apns_bundle_id": eff.apns_bundle_id,
        "local_repo_path": file_cfg.local_repo_path,
        "codesign_identity": file_cfg.codesign_identity,
        "allow_agent_rebuild": file_cfg.allow_agent_rebuild.unwrap_or(false),
        "ios_device_id": file_cfg.ios_device_id,
        "auto_deploy_ios_on_rebuild": file_cfg.auto_deploy_ios_on_rebuild.unwrap_or(false),
        "diagnostics": diagnostics,
    })
}

pub(super) async fn api_get_config(State(state): State<Arc<AppState>>) -> Json<serde_json::Value> {
    Json(build_config_response(&state).await)
}

pub(super) async fn api_set_config(
    State(state): State<Arc<AppState>>,
    Json(body): Json<ConfigUpdatePayload>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    let mut cfg = crate::config::load_file_config(&state.settings.config_path);

    if let Some(done) = body.onboarding_completed {
        cfg.onboarding_completed = done;
    }
    if let Some(v) = body.user_name {
        let t = v.trim().to_string();
        if !t.is_empty() {
            cfg.user_name = Some(t);
        }
    }
    if let Some(v) = body.agent_name {
        let t = v.trim().to_string();
        if !t.is_empty() {
            cfg.agent_name = Some(t.clone());
            let mut ident = crate::load_agent_identity(&state.db);
            ident.name = t.clone();
            if let Some(ref tag) = body.agent_tagline {
                let tt = tag.trim().to_string();
                ident.tagline = if tt.is_empty() { None } else { Some(tt) };
            }
            ident.updated_at = chrono::Utc::now();
            crate::save_agent_identity(&state.db, &ident);
            // Update empty default playlist name to match the newly chosen companion name
            let pl = load_playlist_snapshot(&state.db);
            if pl.tracks.is_empty() {
                let mut updated_pl = pl;
                updated_pl.name = format!("{t}'s Rotation");
                updated_pl.description = Some(format!("Tracks {t} quietly collects and edits over time."));
                let _ = state.db.set_kv(
                    "agent_playlist_v1",
                    &serde_json::to_string(&updated_pl).unwrap_or_default(),
                );
            }
        }
    } else if let Some(ref tag) = body.agent_tagline {
        let tt = tag.trim().to_string();
        cfg.agent_tagline = if tt.is_empty() { None } else { Some(tt.clone()) };
        let mut ident = crate::load_agent_identity(&state.db);
        ident.tagline = cfg.agent_tagline.clone();
        ident.updated_at = chrono::Utc::now();
        crate::save_agent_identity(&state.db, &ident);
    }

    if let Some(v) = body.cortex_provider {
        let t = v.trim().to_string();
        if !t.is_empty() {
            cfg.cortex_provider = Some(t);
        }
    }
    if let Some(v) = body.cortex_api_url {
        let t = v.trim().to_string();
        cfg.cortex_api_url = if t.is_empty() { None } else { Some(t) };
    }
    // Preserve existing secret when field is submitted blank
    if let Some(v) = body.cortex_api_key {
        let t = v.trim().to_string();
        if !t.is_empty() {
            cfg.cortex_api_key = Some(t);
        }
    }
    if let Some(v) = body.cortex_model {
        let t = v.trim().to_string();
        cfg.cortex_model = if t.is_empty() { None } else { Some(t) };
    }
    if let Some(v) = body.agy_bin {
        let t = v.trim().to_string();
        if !t.is_empty() {
            cfg.agy_bin = Some(t);
        }
    }
    if let Some(v) = body.agy_model {
        let t = v.trim().to_string();
        cfg.agy_model = if t.is_empty() { None } else { Some(t) };
    }
    if let Some(v) = body.agy_effort {
        let t = v.trim().to_string();
        if !t.is_empty() {
            cfg.agy_effort = Some(t);
        }
    }
    if let Some(v) = body.tts_voice {
        let t = v.trim().to_string();
        if !t.is_empty() {
            cfg.tts_voice = Some(t);
        }
    }
    if let Some(v) = body.small_llm_url {
        let t = v.trim().to_string();
        cfg.small_llm_url = if t.is_empty() { None } else { Some(t) };
    }
    if let Some(v) = body.small_llm_model {
        let t = v.trim().to_string();
        cfg.small_llm_model = if t.is_empty() { None } else { Some(t) };
    }
    if let Some(v) = body.small_llm_api_key {
        let t = v.trim().to_string();
        if !t.is_empty() {
            cfg.small_llm_api_key = Some(t);
        }
    }
    if let Some(v) = body.mock_hardware {
        cfg.mock_hardware = Some(v);
    }
    if let Some(v) = body.latitude {
        if (-90.0..=90.0).contains(&v) {
            cfg.latitude = Some(v);
        }
    }
    if let Some(v) = body.longitude {
        if (-180.0..=180.0).contains(&v) {
            cfg.longitude = Some(v);
        }
    }
    if let Some(v) = body.bsky_handle {
        let t = v.trim().trim_start_matches('@').to_string();
        cfg.bsky_handle = if t.is_empty() { None } else { Some(t) };
    }
    if let Some(v) = body.bsky_app_password {
        let t = v.trim().to_string();
        if !t.is_empty() {
            cfg.bsky_app_password = Some(t);
        }
    }
    if let Some(v) = body.bsky_pds_url {
        let t = v.trim().to_string();
        if !t.is_empty() {
            cfg.bsky_pds_url = Some(t);
        }
    }
    if let Some(v) = body.bsky_enabled {
        cfg.bsky_enabled = Some(v);
    }
    if let Some(v) = body.totem_url {
        let t = v.trim().to_string();
        cfg.totem_url = if t.is_empty() { None } else { Some(t) };
    }
    if let Some(v) = body.totem_token {
        let t = v.trim().to_string();
        if !t.is_empty() {
            cfg.totem_token = Some(t);
        }
    }
    if let Some(v) = body.sandbox_github_repo {
        let t = v.trim().to_string();
        cfg.sandbox_github_repo = if t.is_empty() { None } else { Some(t) };
    }
    if let Some(v) = body.sandbox_deploy_url {
        let t = v.trim().to_string();
        cfg.sandbox_deploy_url = if t.is_empty() { None } else { Some(t) };
    }
    if let Some(v) = body.ntfy_topic_url {
        let t = v.trim().to_string();
        cfg.ntfy_topic_url = if t.is_empty() { None } else { Some(t) };
    }
    if let Some(v) = body.apns_bundle_id {
        let t = v.trim().to_string();
        if !t.is_empty() {
            cfg.apns_bundle_id = Some(t);
        }
    }
    if let Some(v) = body.local_repo_path {
        let t = v.trim().to_string();
        cfg.local_repo_path = if t.is_empty() { None } else { Some(t) };
    }
    if let Some(v) = body.codesign_identity {
        let t = v.trim().to_string();
        cfg.codesign_identity = if t.is_empty() { None } else { Some(t) };
    }
    if let Some(v) = body.allow_agent_rebuild {
        cfg.allow_agent_rebuild = Some(v);
    }
    if let Some(v) = body.ios_device_id {
        let t = v.trim().to_string();
        cfg.ios_device_id = if t.is_empty() { None } else { Some(t) };
    }
    if let Some(v) = body.auto_deploy_ios_on_rebuild {
        cfg.auto_deploy_ios_on_rebuild = Some(v);
    }

    crate::config::save_file_config(&state.settings.config_path, &cfg)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?;

    // If demo/simulated sensors were turned off, immediately purge any cached mock COROS reading.
    if cfg.mock_hardware == Some(false) {
        let mut last = state.last_coros_tick.lock().await;
        if last
            .as_ref()
            .and_then(|t| t.last_workout_id.as_deref())
            == Some("coros-mock-001")
        {
            *last = None;
            let eff_after = state.settings.effective();
            *state.coros_status.lock().await = if eff_after.connections.physiology.can_read() {
                "idle".to_string()
            } else {
                "disabled".to_string()
            };
        }
    }

    Ok(Json(build_config_response(&state).await))
}

pub(super) async fn api_test_cortex(
    State(state): State<Arc<AppState>>,
    Json(body): Json<ConfigUpdatePayload>,
) -> Json<serde_json::Value> {
    let mut probe_settings = state.settings.effective();
    if let Some(v) = body.cortex_provider.filter(|s| !s.trim().is_empty()) {
        probe_settings.cortex_provider = v.trim().to_string();
    }
    if let Some(v) = body.cortex_api_url.filter(|s| !s.trim().is_empty()) {
        probe_settings.cortex_api_url = Some(v.trim().to_string());
    }
    if let Some(v) = body.cortex_api_key.filter(|s| !s.trim().is_empty()) {
        probe_settings.cortex_api_key = Some(v.trim().to_string());
    }
    if let Some(v) = body.cortex_model.filter(|s| !s.trim().is_empty()) {
        probe_settings.cortex_model = Some(v.trim().to_string());
    }
    if let Some(v) = body.agy_bin.filter(|s| !s.trim().is_empty()) {
        probe_settings.agy_bin = v.trim().to_string();
    }
    if let Some(v) = body.agy_model {
        probe_settings.agy_model = v.trim().to_string();
    }

    // Temporarily evaluate against candidate settings without mutating persisted config
    let prev = crate::config::current_runtime_config();
    let mut tmp = prev.clone();
    tmp.cortex_provider = Some(probe_settings.cortex_provider.clone());
    tmp.cortex_api_url = probe_settings.cortex_api_url.clone();
    tmp.cortex_api_key = probe_settings.cortex_api_key.clone();
    tmp.cortex_model = probe_settings.cortex_model.clone();
    tmp.agy_bin = Some(probe_settings.agy_bin.clone());
    tmp.agy_model = Some(probe_settings.agy_model.clone());
    crate::config::set_runtime_config(tmp);

    let provider = crate::cortex::agy::resolve_cortex_provider(&probe_settings);
    let started = std::time::Instant::now();
    let res = crate::cortex::agy::generate_with_agy_custom(
        "Reply with the single word OK.",
        &probe_settings,
        false,
        Some("low"),
        Some(18),
    )
    .await;
    crate::config::set_runtime_config(prev);

    let latency_ms = started.elapsed().as_millis() as u64;
    match res {
        Ok(reply) => Json(serde_json::json!({
            "ok": true,
            "provider": provider,
            "latency_ms": latency_ms,
            "reply": reply.chars().take(120).collect::<String>(),
        })),
        Err(err) => Json(serde_json::json!({
            "ok": false,
            "provider": provider,
            "latency_ms": latency_ms,
            "error": err,
        })),
    }
}

#[derive(Deserialize)]
pub(super) struct ConnectionsUpdatePayload {
    #[serde(default)]
    connections: Option<crate::config::ConnectionsConfig>,
    #[serde(default)]
    hub_widgets: Option<Vec<String>>,
    #[serde(default)]
    hub_layout: Option<Vec<crate::config::HubWidgetPlacement>>,
}

#[derive(Deserialize, Default)]
pub(super) struct ConnectionConfigurePayload {
    #[serde(default)]
    enabled: Option<bool>,
    #[serde(default)]
    permission: Option<crate::config::AutonomyPermission>,
    // Bluesky fields
    #[serde(default)]
    bsky_handle: Option<String>,
    #[serde(default)]
    bsky_app_password: Option<String>,
    #[serde(default)]
    bsky_pds_url: Option<String>,
    // Room lights (Totem / WiZ) fields
    #[serde(default)]
    totem_url: Option<String>,
    #[serde(default)]
    totem_token: Option<String>,
    #[serde(default)]
    totem_arrival_scene: Option<String>,
    #[serde(default)]
    wiz_bulb_ips: Option<String>,
    // Vision fields
    #[serde(default)]
    device_index: Option<String>,
    #[serde(default)]
    interval_sec: Option<u64>,
    #[serde(default)]
    allow_llm_glances: Option<bool>,
}

async fn build_connections_payload(state: &AppState) -> serde_json::Value {
    let eff = state.settings.effective();
    let conns = &eff.connections;

    let bsky_has_handle = eff.bsky_handle.as_deref().is_some_and(|s| !s.trim().is_empty());
    let bsky_has_pass = eff.bsky_app_password.as_deref().is_some_and(|s| !s.trim().is_empty());
    let bsky_configured = bsky_has_handle && bsky_has_pass;
    let bsky_status = if !conns.bluesky.enabled {
        "off"
    } else if !bsky_configured {
        "unconfigured"
    } else {
        "connected"
    };
    let bsky_detail = if !bsky_configured {
        "Add handle & app password".to_string()
    } else {
        format!("@{}", eff.bsky_handle.as_deref().unwrap_or("").trim_start_matches('@'))
    };

    let pl_count = load_playlist_snapshot(&state.db).tracks.len();
    let music_configured = cfg!(target_os = "macos") || pl_count > 0;
    let music_status = if !conns.apple_music.enabled {
        "off"
    } else if music_configured {
        "connected"
    } else {
        "unconfigured"
    };
    let music_detail = if pl_count > 0 {
        format!("{pl_count} tracks curated")
    } else if cfg!(target_os = "macos") {
        "macOS Apple Music ready".to_string()
    } else {
        "macOS Music app not detected".to_string()
    };

    let coros_status_str = state.coros_status.lock().await.clone();
    let has_coros_tick = state.last_coros_tick.lock().await.is_some();
    let phys_status = if !conns.physiology.enabled {
        "off"
    } else if has_coros_tick {
        "connected"
    } else if coros_status_str.contains("error") || coros_status_str.contains("offline") {
        "offline"
    } else {
        "unconfigured"
    };
    let phys_detail = if has_coros_tick {
        if state.settings.is_primary_agent {
            "Receiving host biometrics".to_string()
        } else {
            "Mirroring host biometrics".to_string()
        }
    } else if !conns.physiology.enabled {
        "Detached from host biometrics".to_string()
    } else {
        "Awaiting host biometric sync".to_string()
    };

    let has_wiz = !eff.wiz_bulb_ips.is_empty();
    let totem_snap = if conns.room_lights.enabled {
        Some(read_totem_snapshot(&eff).await)
    } else {
        None
    };
    let totem_installed = crate::actuators::totem::resolve_totem_binary(&eff.totem_bin).is_some();
    let lights_configured = has_wiz
        || totem_snap.as_ref().is_some_and(|s| s.running)
        || eff.totem_url.as_deref().is_some_and(|s| !s.trim().is_empty());
    let lights_status = if !conns.room_lights.enabled {
        "off"
    } else if totem_snap.as_ref().is_some_and(|s| s.running) || has_wiz {
        "connected"
    } else if totem_installed {
        "offline"
    } else {
        "unconfigured"
    };
    let lights_detail = if !conns.room_lights.enabled {
        "Disabled — enable to connect smart lights".to_string()
    } else if let Some(ref ts) = totem_snap {
        if ts.running {
            if ts.device_count > 0 {
                format!("Totem online ({} devices)", ts.device_count)
            } else {
                "Totem online (0 devices paired)".to_string()
            }
        } else if has_wiz {
            format!("{} WiZ bulbs configured", eff.wiz_bulb_ips.len())
        } else if ts.installed {
            "Totem hub offline — press Test or Restart".to_string()
        } else {
            "Add Totem URL or WiZ bulb IPs".to_string()
        }
    } else if has_wiz {
        format!("{} WiZ bulbs configured", eff.wiz_bulb_ips.len())
    } else {
        "Add Totem URL or WiZ bulb IPs".to_string()
    };

    let (vis_enabled_hw, vis_dev, vis_iv, vis_llm, vis_cue) = {
        let v = state.vision.lock().await;
        (
            v.state.enabled,
            v.state.device_index.clone(),
            v.state.interval_sec,
            v.state.allow_llm_glances,
            v.state.last_scene_cue.clone(),
        )
    };
    let ffmpeg_ok = which::which("ffmpeg").is_ok();
    let vis_status = if !conns.ambient_vision.enabled {
        "off"
    } else if !ffmpeg_ok {
        "unconfigured"
    } else if vis_enabled_hw {
        "connected"
    } else {
        "offline"
    };
    let vis_detail = if !ffmpeg_ok {
        "Requires ffmpeg on host".to_string()
    } else if vis_enabled_hw {
        vis_cue.unwrap_or_else(|| format!("Camera #{vis_dev} active"))
    } else {
        "Camera paused (enable in setup)".to_string()
    };

    let (ss_enabled_hw, ss_cue) = {
        let s = state.soundscape.lock().await;
        (s.state.enabled, s.state.texture_cue.clone())
    };
    let ss_status = if !conns.ambient_soundscape.enabled {
        "off"
    } else if !ffmpeg_ok {
        "unconfigured"
    } else if ss_enabled_hw {
        "connected"
    } else {
        "offline"
    };
    let ss_detail = if !ffmpeg_ok {
        "Requires ffmpeg on host".to_string()
    } else if ss_enabled_hw {
        if ss_cue.trim().is_empty() {
            "Listening to room acoustics".to_string()
        } else {
            ss_cue
        }
    } else {
        "Microphone paused (enable in setup)".to_string()
    };

    let items = serde_json::json!([
        {
            "id": "bluesky",
            "name": "Bluesky",
            "category": "agent",
            "summary": "Social feed browsing, replies, and posting",
            "status": bsky_status,
            "status_detail": bsky_detail,
            "configured": bsky_configured,
            "enabled": conns.bluesky.enabled,
            "permission": conns.bluesky.permission,
            "supports_autonomous": true,
            "fields": {
                "bsky_handle": eff.bsky_handle.clone().unwrap_or_default(),
                "bsky_pds_url": eff.bsky_pds_url.clone(),
                "has_app_password": bsky_has_pass
            }
        },
        {
            "id": "apple_music",
            "name": "Apple Music",
            "category": "agent",
            "summary": "Curated rotation playlist & macOS playback",
            "status": music_status,
            "status_detail": music_detail,
            "configured": music_configured,
            "enabled": conns.apple_music.enabled,
            "permission": conns.apple_music.permission,
            "supports_autonomous": true,
            "fields": {}
        },
        {
            "id": "web_discovery",
            "name": "Web Discovery",
            "category": "agent",
            "summary": "Autonomous reading, research, and article notes",
            "status": if conns.web_discovery.enabled { "connected" } else { "off" },
            "status_detail": if conns.web_discovery.enabled { "Active web foraging" } else { "Disabled for this agent" },
            "configured": true,
            "enabled": conns.web_discovery.enabled,
            "permission": conns.web_discovery.permission,
            "supports_autonomous": true,
            "fields": {}
        },
        {
            "id": "creative_builds",
            "name": "Creative Builds",
            "category": "agent",
            "summary": "Autonomous impulse demos outside explicit chats",
            "status": if conns.creative_builds.enabled { "connected" } else { "off" },
            "status_detail": if conns.creative_builds.enabled { "Autonomous builds allowed" } else { "Paused (chat requests still work)" },
            "configured": true,
            "enabled": conns.creative_builds.enabled,
            "permission": conns.creative_builds.permission,
            "supports_autonomous": true,
            "fields": {}
        },
        {
            "id": "physiology",
            "name": "Live Physiology",
            "category": "host",
            "summary": "Shared wearable heart rate, HRV, sleep, and recovery",
            "status": phys_status,
            "status_detail": phys_detail,
            "configured": has_coros_tick,
            "enabled": conns.physiology.enabled,
            "permission": conns.physiology.permission,
            "supports_autonomous": false,
            "fields": {}
        },
        {
            "id": "room_lights",
            "name": "Room Lights",
            "category": "host",
            "summary": "Smart home bridge (Totem daemon or WiZ UDP bulbs)",
            "status": lights_status,
            "status_detail": lights_detail,
            "configured": lights_configured,
            "enabled": conns.room_lights.enabled,
            "permission": conns.room_lights.permission,
            "supports_autonomous": true,
            "fields": {
                "totem_url": eff.totem_url.clone().unwrap_or_default(),
                "totem_arrival_scene": eff.totem_arrival_scene.clone().unwrap_or_default(),
                "wiz_bulb_ips": eff.wiz_bulb_ips.join(", "),
                "has_totem_token": eff.totem_token.as_deref().is_some_and(|s| !s.trim().is_empty())
            }
        },
        {
            "id": "ambient_vision",
            "name": "Ambient Vision",
            "category": "host",
            "summary": "Host camera room light, warmth, and on-demand glances",
            "status": vis_status,
            "status_detail": vis_detail,
            "configured": ffmpeg_ok && vis_enabled_hw,
            "enabled": conns.ambient_vision.enabled,
            "permission": conns.ambient_vision.permission,
            "supports_autonomous": false,
            "fields": {
                "camera_enabled": vis_enabled_hw,
                "device_index": vis_dev,
                "interval_sec": vis_iv,
                "allow_llm_glances": vis_llm
            }
        },
        {
            "id": "ambient_soundscape",
            "name": "Ambient Soundscape",
            "category": "host",
            "summary": "Local host microphone acoustic band sensing",
            "status": ss_status,
            "status_detail": ss_detail,
            "configured": ffmpeg_ok && ss_enabled_hw,
            "enabled": conns.ambient_soundscape.enabled,
            "permission": conns.ambient_soundscape.permission,
            "supports_autonomous": false,
            "fields": {
                "mic_enabled": ss_enabled_hw
            }
        }
    ]);

    serde_json::json!({
        "agent_id": state.settings.agent_id,
        "connections": eff.connections,
        "hub_widgets": eff.hub_widgets,
        "hub_layout": eff.hub_layout,
        "items": items,
    })
}

pub(super) async fn api_get_connections(State(state): State<Arc<AppState>>) -> Json<serde_json::Value> {
    Json(build_connections_payload(&state).await)
}

pub(super) async fn api_set_connections(
    State(state): State<Arc<AppState>>,
    Json(body): Json<ConnectionsUpdatePayload>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    let mut file_cfg = crate::config::load_file_config(&state.settings.config_path);
    if let Some(conns) = body.connections {
        file_cfg.connections = conns;
    }
    if let Some(layout) = body.hub_layout {
        let mut seen = std::collections::HashSet::new();
        let valid: Vec<crate::config::HubWidgetPlacement> = layout
            .into_iter()
            .filter(|p| crate::config::is_known_hub_widget(&p.id) && seen.insert(p.id.clone()))
            .map(|p| {
                let (def_w, def_h) = crate::config::default_widget_dims(&p.id);
                let w = if p.w >= 4 && p.w <= 12 { p.w } else { def_w };
                let h = if p.h >= 3 && p.h <= 16 { p.h } else { def_h };
                let x = p.x.min(12u16.saturating_sub(w));
                crate::config::HubWidgetPlacement {
                    id: p.id,
                    x,
                    y: p.y.min(64),
                    w,
                    h,
                    size: None,
                }
            })
            .collect();
        if !valid.is_empty() {
            file_cfg.hub_widgets = valid.iter().map(|p| p.id.clone()).collect();
            file_cfg.hub_layout = valid;
        }
    } else if let Some(widgets) = body.hub_widgets {
        let mut seen = std::collections::HashSet::new();
        let valid: Vec<String> = widgets
            .into_iter()
            .filter(|w| crate::config::is_known_hub_widget(w) && seen.insert(w.clone()))
            .collect();
        if !valid.is_empty() {
            let next_layout: Vec<crate::config::HubWidgetPlacement> = valid
                .iter()
                .map(|id| {
                    if let Some(existing) = file_cfg.hub_layout.iter().find(|p| &p.id == id) {
                        existing.clone()
                    } else {
                        let (w, h) = crate::config::default_widget_dims(id);
                        crate::config::HubWidgetPlacement {
                            id: id.clone(),
                            x: 0,
                            y: 0,
                            w,
                            h,
                            size: None,
                        }
                    }
                })
                .collect();
            file_cfg.hub_layout = crate::config::normalize_hub_layout(next_layout);
            file_cfg.hub_widgets = valid;
        }
    }
    crate::config::save_file_config(&state.settings.config_path, &file_cfg)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?;

    if file_cfg.connections.room_lights.can_read() {
        let eff_after = state.settings.effective();
        tokio::spawn(async move {
            let _ = crate::actuators::totem::ensure_totemd_running(&eff_after, false).await;
        });
    } else {
        crate::actuators::totem::stop_managed_totemd().await;
    }

    Ok(Json(build_connections_payload(&state).await))
}

pub(super) async fn api_configure_connection(
    State(state): State<Arc<AppState>>,
    AxumPath(conn_id): AxumPath<String>,
    Json(body): Json<ConnectionConfigurePayload>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    let mut file_cfg = crate::config::load_file_config(&state.settings.config_path);
    let apply_policy = |pol: &mut crate::config::ConnectionPolicy| {
        if let Some(en) = body.enabled {
            pol.enabled = en;
        }
        if let Some(perm) = body.permission {
            pol.permission = perm;
            if matches!(perm, crate::config::AutonomyPermission::Off) {
                pol.enabled = false;
            } else if body.enabled.is_none() {
                pol.enabled = true;
            }
        }
    };

    match conn_id.as_str() {
        "bluesky" => {
            apply_policy(&mut file_cfg.connections.bluesky);
            if let Some(h) = body.bsky_handle {
                let clean = h.trim().trim_start_matches('@').to_string();
                file_cfg.bsky_handle = if clean.is_empty() { None } else { Some(clean) };
            }
            if let Some(pw) = body.bsky_app_password {
                let clean = pw.trim().to_string();
                if !clean.is_empty() {
                    file_cfg.bsky_app_password = Some(clean);
                }
            }
            if let Some(pds) = body.bsky_pds_url {
                let clean = pds.trim().to_string();
                if !clean.is_empty() {
                    file_cfg.bsky_pds_url = Some(clean);
                }
            }
            file_cfg.bsky_enabled = Some(file_cfg.connections.bluesky.enabled);
        }
        "apple_music" => apply_policy(&mut file_cfg.connections.apple_music),
        "web_discovery" => apply_policy(&mut file_cfg.connections.web_discovery),
        "creative_builds" => apply_policy(&mut file_cfg.connections.creative_builds),
        "physiology" => apply_policy(&mut file_cfg.connections.physiology),
        "room_lights" => {
            apply_policy(&mut file_cfg.connections.room_lights);
            if let Some(u) = body.totem_url {
                let clean = u.trim().to_string();
                file_cfg.totem_url = if clean.is_empty() { None } else { Some(clean) };
            }
            if let Some(tok) = body.totem_token {
                let clean = tok.trim().to_string();
                if !clean.is_empty() {
                    file_cfg.totem_token = Some(clean);
                }
            }
            if let Some(sc) = body.totem_arrival_scene {
                let clean = sc.trim().to_string();
                file_cfg.totem_arrival_scene = if clean.is_empty() { None } else { Some(clean) };
            }
            if let Some(ips_raw) = body.wiz_bulb_ips {
                let list: Vec<String> = ips_raw
                    .split(',')
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
                    .collect();
                file_cfg.wiz_bulb_ips = Some(list);
            }
        }
        "ambient_vision" => {
            apply_policy(&mut file_cfg.connections.ambient_vision);
            let mut vis = state.vision.lock().await;
            if let Some(en) = body.enabled {
                vis.state.enabled = en;
            }
            if let Some(dev) = body.device_index.filter(|s| !s.trim().is_empty()) {
                vis.state.device_index = dev.trim().to_string();
            }
            if let Some(iv) = body.interval_sec {
                vis.state.interval_sec = iv;
            }
            if let Some(llm) = body.allow_llm_glances {
                vis.state.allow_llm_glances = llm;
            }
            vis.save(&state.db);
        }
        "ambient_soundscape" => {
            apply_policy(&mut file_cfg.connections.ambient_soundscape);
            let mut ss = state.soundscape.lock().await;
            if let Some(en) = body.enabled {
                ss.state.enabled = en;
            }
            ss.save(&state.db);
        }
        _ => {
            return Err((StatusCode::NOT_FOUND, format!("Unknown connection '{conn_id}'")));
        }
    }

    crate::config::save_file_config(&state.settings.config_path, &file_cfg)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?;

    if conn_id == "room_lights" {
        if file_cfg.connections.room_lights.can_read() {
            let eff_after = state.settings.effective();
            tokio::spawn(async move {
                let _ = crate::actuators::totem::ensure_totemd_running(&eff_after, false).await;
            });
        } else {
            crate::actuators::totem::stop_managed_totemd().await;
        }
    }

    Ok(Json(build_connections_payload(&state).await))
}

pub(super) async fn api_test_connection(
    State(state): State<Arc<AppState>>,
    AxumPath(conn_id): AxumPath<String>,
) -> Json<serde_json::Value> {
    let eff = state.settings.effective();
    match conn_id.as_str() {
        "bluesky" => {
            if !eff.bsky_handle.as_deref().is_some_and(|s| !s.trim().is_empty())
                || !eff.bsky_app_password.as_deref().is_some_and(|s| !s.trim().is_empty())
            {
                return Json(serde_json::json!({
                    "ok": false,
                    "status": "unconfigured",
                    "detail": "Enter a Bluesky handle and app password first."
                }));
            }
            let mut client = state.bluesky.lock().await;
            match client.refresh_inbox_cache(&state.settings, &state.db).await {
                Ok((notifs, _)) => Json(serde_json::json!({
                    "ok": true,
                    "status": "connected",
                    "detail": format!(
                        "Verified @{} ({} recent notifications)",
                        eff.bsky_handle.as_deref().unwrap_or(""),
                        notifs.len()
                    )
                })),
                Err(err) => {
                    let clean = err.lines().next().unwrap_or("Authentication failed");
                    Json(serde_json::json!({
                        "ok": false,
                        "status": "error",
                        "detail": clean.chars().take(140).collect::<String>()
                    }))
                }
            }
        }
        "room_lights" => {
            let snap = read_totem_snapshot(&eff).await;
            if snap.running {
                Json(serde_json::json!({
                    "ok": true,
                    "status": "connected",
                    "detail": format!("Bridge online — {} devices", snap.device_count)
                }))
            } else if !eff.wiz_bulb_ips.is_empty() {
                Json(serde_json::json!({
                    "ok": true,
                    "status": "connected",
                    "detail": format!("{} WiZ bulbs configured", eff.wiz_bulb_ips.len())
                }))
            } else {
                Json(serde_json::json!({
                    "ok": false,
                    "status": "offline",
                    "detail": "Smart home bridge offline — start totemd or add WiZ IPs"
                }))
            }
        }
        "apple_music" => {
            let count = load_playlist_snapshot(&state.db).tracks.len();
            let mac = cfg!(target_os = "macos");
            Json(serde_json::json!({
                "ok": mac,
                "status": if mac { "connected" } else { "unconfigured" },
                "detail": if mac { format!("Apple Music ready ({count} curated tracks)") } else { "macOS Apple Music not available on this host".to_string() }
            }))
        }
        "physiology" => {
            let has_tick = state.last_coros_tick.lock().await.is_some();
            Json(serde_json::json!({
                "ok": has_tick,
                "status": if has_tick { "connected" } else { "offline" },
                "detail": if has_tick { "Live host biometrics active" } else { "No wearable reading cached yet — click Sync COROS on Vibe" }
            }))
        }
        "ambient_vision" => {
            let ok = which::which("ffmpeg").is_ok();
            Json(serde_json::json!({
                "ok": ok,
                "status": if ok { "connected" } else { "unconfigured" },
                "detail": if ok { "Camera pipeline ready (ffmpeg detected)" } else { "Install ffmpeg to enable camera glances" }
            }))
        }
        "ambient_soundscape" => {
            let ok = which::which("ffmpeg").is_ok();
            Json(serde_json::json!({
                "ok": ok,
                "status": if ok { "connected" } else { "unconfigured" },
                "detail": if ok { "Audio pipeline ready (ffmpeg detected)" } else { "Install ffmpeg to enable soundscape" }
            }))
        }
        "web_discovery" | "creative_builds" => Json(serde_json::json!({
            "ok": true,
            "status": "connected",
            "detail": "Built-in agent ability ready"
        })),
        _ => Json(serde_json::json!({
            "ok": false,
            "status": "error",
            "detail": "Unknown connection"
        })),
    }
}

fn parse_semver_triple(raw: &str) -> Option<(u64, u64, u64)> {
    let trimmed = raw.trim().trim_start_matches(['v', 'V']);
    let core = trimmed.split(['-', '+']).next()?;
    let mut parts = core.split('.');
    let major = parts.next()?.parse::<u64>().ok()?;
    let minor = parts.next().and_then(|s| s.parse::<u64>().ok()).unwrap_or(0);
    let patch = parts.next().and_then(|s| s.parse::<u64>().ok()).unwrap_or(0);
    Some((major, minor, patch))
}

fn is_newer_semver(current: &str, latest: &str) -> bool {
    match (parse_semver_triple(current), parse_semver_triple(latest)) {
        (Some(c), Some(l)) => l > c,
        _ => false,
    }
}

fn extract_github_repo_slug(repo_url: &str) -> Option<String> {
    let clean = repo_url
        .trim()
        .trim_end_matches('/')
        .trim_end_matches(".git");
    if let Some(rest) = clean
        .strip_prefix("https://github.com/")
        .or_else(|| clean.strip_prefix("http://github.com/"))
        .or_else(|| clean.strip_prefix("git@github.com:"))
    {
        let mut segs = rest.split('/').filter(|s| !s.is_empty());
        let owner = segs.next()?;
        let repo = segs.next()?;
        return Some(format!("{owner}/{repo}"));
    }
    None
}

pub(super) async fn api_check_app_update() -> Json<serde_json::Value> {
    let current = env!("CARGO_PKG_VERSION").to_string();
    let repo_src = std::env::var("SUBCORE_UPDATE_REPO")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .or_else(|| {
            option_env!("CARGO_PKG_REPOSITORY")
                .map(str::to_string)
                .filter(|s| !s.trim().is_empty())
        })
        .unwrap_or_default();

    let Some(slug) = extract_github_repo_slug(&repo_src).or_else(|| {
        let t = repo_src.trim();
        if t.contains('/') && !t.contains("://") && !t.contains(' ') {
            Some(t.to_string())
        } else {
            None
        }
    }) else {
        return Json(serde_json::json!({
            "ok": false,
            "current_version": current,
            "update_available": false,
            "error": "No release repository configured"
        }));
    };

    let api_url = format!("https://api.github.com/repos/{slug}/releases/latest");
    let client = match reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(8))
        .user_agent(format!("Subcore/{current}"))
        .build()
    {
        Ok(c) => c,
        Err(e) => {
            return Json(serde_json::json!({
                "ok": false,
                "current_version": current,
                "update_available": false,
                "error": format!("HTTP client error: {e}")
            }));
        }
    };

    let resp = match client
        .get(&api_url)
        .header("Accept", "application/vnd.github+json")
        .send()
        .await
    {
        Ok(r) => r,
        Err(e) => {
            return Json(serde_json::json!({
                "ok": false,
                "current_version": current,
                "update_available": false,
                "error": format!("Could not reach GitHub Releases: {e}")
            }));
        }
    };

    if !resp.status().is_success() {
        let code = resp.status().as_u16();
        return Json(serde_json::json!({
            "ok": false,
            "current_version": current,
            "update_available": false,
            "release_url": format!("https://github.com/{slug}/releases"),
            "error": format!("GitHub Releases returned HTTP {code}")
        }));
    }

    let payload: serde_json::Value = match resp.json().await {
        Ok(v) => v,
        Err(e) => {
            return Json(serde_json::json!({
                "ok": false,
                "current_version": current,
                "update_available": false,
                "error": format!("Invalid release response: {e}")
            }));
        }
    };

    let latest_tag = payload
        .get("tag_name")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    let latest_version = latest_tag.trim_start_matches(['v', 'V']).to_string();
    let update_available = is_newer_semver(&current, &latest_version);
    let release_url = payload
        .get("html_url")
        .and_then(|v| v.as_str())
        .map(str::to_string)
        .unwrap_or_else(|| format!("https://github.com/{slug}/releases"));
    let published_at = payload
        .get("published_at")
        .and_then(|v| v.as_str())
        .map(str::to_string);
    let dmg_url = payload
        .get("assets")
        .and_then(|v| v.as_array())
        .and_then(|assets| {
            assets.iter().find_map(|a| {
                let name = a.get("name").and_then(|v| v.as_str())?;
                if name.to_ascii_lowercase().ends_with(".dmg") {
                    a.get("browser_download_url")
                        .and_then(|v| v.as_str())
                        .map(str::to_string)
                } else {
                    None
                }
            })
        });
    let tarball_url = payload
        .get("assets")
        .and_then(|v| v.as_array())
        .and_then(|assets| {
            assets.iter().find_map(|a| {
                let name = a.get("name").and_then(|v| v.as_str())?;
                if name.to_ascii_lowercase().ends_with(".app.tar.gz") {
                    a.get("browser_download_url")
                        .and_then(|v| v.as_str())
                        .map(str::to_string)
                } else {
                    None
                }
            })
        });

    let app_bundle = detect_running_app_bundle();
    let in_place_supported = app_bundle
        .as_deref()
        .is_some_and(is_app_bundle_writable)
        && tarball_url.is_some();

    Json(serde_json::json!({
        "ok": true,
        "current_version": current,
        "latest_version": latest_version,
        "latest_tag": latest_tag,
        "update_available": update_available,
        "release_url": release_url,
        "dmg_url": dmg_url,
        "tarball_url": tarball_url,
        "in_place_supported": in_place_supported,
        "published_at": published_at
    }))
}

#[derive(Debug, Clone, serde::Serialize)]
struct UpdateInstallState {
    phase: String, // "idle" | "downloading" | "extracting" | "verifying" | "restarting" | "error"
    progress_pct: u8,
    detail: String,
    target_version: Option<String>,
}

impl Default for UpdateInstallState {
    fn default() -> Self {
        Self {
            phase: "idle".to_string(),
            progress_pct: 0,
            detail: String::new(),
            target_version: None,
        }
    }
}

fn update_install_state() -> &'static std::sync::Mutex<UpdateInstallState> {
    static STATE: std::sync::OnceLock<std::sync::Mutex<UpdateInstallState>> =
        std::sync::OnceLock::new();
    STATE.get_or_init(|| std::sync::Mutex::new(UpdateInstallState::default()))
}

fn set_update_state(phase: &str, progress_pct: u8, detail: impl Into<String>, target: Option<String>) {
    if let Ok(mut st) = update_install_state().lock() {
        st.phase = phase.to_string();
        st.progress_pct = progress_pct;
        st.detail = detail.into();
        if target.is_some() {
            st.target_version = target;
        }
    }
}

fn detect_running_app_bundle() -> Option<std::path::PathBuf> {
    let exe = std::env::current_exe().ok()?.canonicalize().ok()?;
    for anc in exe.ancestors() {
        if anc.extension().and_then(|e| e.to_str()) == Some("app") && anc.is_dir() {
            return Some(anc.to_path_buf());
        }
    }
    None
}

fn is_app_bundle_writable(bundle: &std::path::Path) -> bool {
    let Some(parent) = bundle.parent() else {
        return false;
    };
    let probe = parent.join(format!(".subcore-write-probe-{}", std::process::id()));
    match std::fs::OpenOptions::new().create_new(true).write(true).open(&probe) {
        Ok(_) => {
            let _ = std::fs::remove_file(&probe);
            true
        }
        Err(_) => false,
    }
}

fn extract_codesign_team_id(app_path: &std::path::Path) -> Option<String> {
    let out = std::process::Command::new("codesign")
        .arg("-dv")
        .arg("--verbose=2")
        .arg(app_path)
        .output()
        .ok()?;
    let combined = format!(
        "{}\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    for line in combined.lines() {
        if let Some(rest) = line.trim().strip_prefix("TeamIdentifier=") {
            let id = rest.trim();
            if !id.is_empty() && id != "not set" {
                return Some(id.to_string());
            }
        }
    }
    None
}

fn verify_downloaded_app_bundle(
    candidate: &std::path::Path,
    running_bundle: &std::path::Path,
) -> Result<(), String> {
    // 1. Strict cryptographic signature check on macOS
    let sig = std::process::Command::new("codesign")
        .arg("--verify")
        .arg("--deep")
        .arg("--strict")
        .arg(candidate)
        .output()
        .map_err(|e| format!("Failed running codesign verify: {e}"))?;
    if !sig.status.success() {
        let stderr = String::from_utf8_lossy(&sig.stderr).trim().to_string();
        return Err(format!("Downloaded app failed signature verification: {stderr}"));
    }

    // 2. Ensure signing TeamIdentifier matches the currently running app bundle
    if let Some(cur_team) = extract_codesign_team_id(running_bundle) {
        let new_team = extract_codesign_team_id(candidate);
        if new_team.as_deref() != Some(cur_team.as_str()) {
            return Err(format!(
                "Signing team mismatch (expected {cur_team}, got {:?})",
                new_team
            ));
        }
    }

    // 3. Confirm bundle identifier matches com.subcore.desktop
    let plist_path = candidate.join("Contents/Info.plist");
    let bid_out = std::process::Command::new("/usr/libexec/PlistBuddy")
        .arg("-c")
        .arg("Print :CFBundleIdentifier")
        .arg(&plist_path)
        .output()
        .map_err(|e| format!("Failed reading bundle Info.plist: {e}"))?;
    let bid = String::from_utf8_lossy(&bid_out.stdout).trim().to_string();
    if bid != "com.subcore.desktop" {
        return Err(format!("Unexpected bundle identifier: {bid}"));
    }
    Ok(())
}

pub(super) async fn api_app_update_status() -> Json<serde_json::Value> {
    let st = update_install_state()
        .lock()
        .map(|s| s.clone())
        .unwrap_or_default();
    Json(serde_json::json!({
        "phase": st.phase,
        "progress_pct": st.progress_pct,
        "detail": st.detail,
        "target_version": st.target_version,
    }))
}

pub(super) async fn api_install_app_update() -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    // Prevent duplicate concurrent installs
    if let Ok(st) = update_install_state().lock() {
        if matches!(
            st.phase.as_str(),
            "downloading" | "extracting" | "verifying" | "restarting"
        ) {
            return Ok(Json(serde_json::json!({
                "ok": true,
                "already_running": true,
                "phase": st.phase,
                "progress_pct": st.progress_pct,
                "detail": st.detail,
            })));
        }
    }

    let Some(running_bundle) = detect_running_app_bundle() else {
        return Err((
            StatusCode::BAD_REQUEST,
            "In-place update requires running from Subcore.app".to_string(),
        ));
    };
    if !is_app_bundle_writable(&running_bundle) {
        return Err((
            StatusCode::FORBIDDEN,
            format!(
                "{} is not writable by the current user; download the .dmg instead.",
                running_bundle.display()
            ),
        ));
    }

    let check = api_check_app_update().await.0;
    if !check.get("ok").and_then(|v| v.as_bool()).unwrap_or(false) {
        let err = check
            .get("error")
            .and_then(|v| v.as_str())
            .unwrap_or("Failed to query latest release");
        return Err((StatusCode::BAD_GATEWAY, err.to_string()));
    }
    let tarball_url = check
        .get("tarball_url")
        .and_then(|v| v.as_str())
        .map(str::to_string)
        .ok_or_else(|| {
            (
                StatusCode::NOT_FOUND,
                "Latest release has no macOS .app.tar.gz archive".to_string(),
            )
        })?;
    let target_version = check
        .get("latest_version")
        .and_then(|v| v.as_str())
        .map(str::to_string);

    if !(tarball_url.starts_with("https://github.com/")
        || tarball_url.starts_with("https://objects.githubusercontent.com/"))
    {
        return Err((
            StatusCode::BAD_REQUEST,
            "Refusing to download update from untrusted host".to_string(),
        ));
    }

    set_update_state(
        "downloading",
        2,
        format!(
            "Downloading Subcore {}…",
            target_version.as_deref().unwrap_or("update")
        ),
        target_version.clone(),
    );

    tokio::spawn(async move {
        if let Err(err) =
            run_in_place_update_task(tarball_url, running_bundle, target_version.clone()).await
        {
            set_update_state("error", 0, err, target_version);
        }
    });

    Ok(Json(serde_json::json!({
        "ok": true,
        "phase": "downloading",
        "progress_pct": 2,
    })))
}

async fn run_in_place_update_task(
    tarball_url: String,
    running_bundle: std::path::PathBuf,
    target_version: Option<String>,
) -> Result<(), String> {
    use tokio::io::AsyncWriteExt;

    let stage_dir = std::env::temp_dir().join(format!(
        "subcore-update-{}-{}",
        std::process::id(),
        chrono::Utc::now().timestamp()
    ));
    std::fs::create_dir_all(&stage_dir)
        .map_err(|e| format!("Failed creating update staging dir: {e}"))?;
    let archive_path = stage_dir.join("Subcore.app.tar.gz");

    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(300))
        .user_agent(format!("Subcore/{}", env!("CARGO_PKG_VERSION")))
        .build()
        .map_err(|e| format!("HTTP client error: {e}"))?;

    let mut resp = client
        .get(&tarball_url)
        .send()
        .await
        .map_err(|e| format!("Download failed: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!("Download returned HTTP {}", resp.status()));
    }

    let total_bytes = resp.content_length().unwrap_or(0);
    let mut downloaded: u64 = 0;
    let mut file = tokio::fs::File::create(&archive_path)
        .await
        .map_err(|e| format!("Failed creating temp archive: {e}"))?;
    while let Some(chunk) = resp
        .chunk()
        .await
        .map_err(|e| format!("Download stream interrupted: {e}"))?
    {
        file.write_all(&chunk)
            .await
            .map_err(|e| format!("Failed writing archive: {e}"))?;
        downloaded = downloaded.saturating_add(chunk.len() as u64);
        let pct = if total_bytes > 0 {
            ((downloaded as f64 / total_bytes as f64) * 78.0).round() as u8 + 2
        } else {
            35
        };
        let mb = downloaded as f64 / (1024.0 * 1024.0);
        set_update_state(
            "downloading",
            pct.min(80),
            format!("Downloading… {mb:.1} MB"),
            target_version.clone(),
        );
    }
    file.flush().await.ok();
    drop(file);

    set_update_state("extracting", 84, "Extracting app bundle…", target_version.clone());
    let extract_dir = stage_dir.join("extracted");
    std::fs::create_dir_all(&extract_dir)
        .map_err(|e| format!("Failed creating extract dir: {e}"))?;
    let tar_out = tokio::process::Command::new("tar")
        .arg("-xzf")
        .arg(&archive_path)
        .arg("-C")
        .arg(&extract_dir)
        .output()
        .await
        .map_err(|e| format!("Failed extracting archive: {e}"))?;
    if !tar_out.status.success() {
        return Err(format!(
            "Archive extraction failed: {}",
            String::from_utf8_lossy(&tar_out.stderr).trim()
        ));
    }

    let new_app = extract_dir.join("Subcore.app");
    if !new_app.is_dir() {
        return Err("Archive did not contain Subcore.app".to_string());
    }

    set_update_state("verifying", 92, "Verifying Apple signature…", target_version.clone());
    let verify_candidate = new_app.clone();
    let verify_running = running_bundle.clone();
    tokio::task::spawn_blocking(move || verify_downloaded_app_bundle(&verify_candidate, &verify_running))
        .await
        .map_err(|e| format!("Verification task failed: {e}"))??;

    // Clear quarantine xattr just in case before swapping
    let _ = tokio::process::Command::new("xattr")
        .arg("-dr")
        .arg("com.apple.quarantine")
        .arg(&new_app)
        .output()
        .await;

    set_update_state(
        "restarting",
        98,
        "Installing and relaunching Subcore…",
        target_version.clone(),
    );

    // Stop any managed totemd child cleanly before swapping binaries
    crate::actuators::totem::stop_managed_totemd().await;

    let parent_dir = running_bundle
        .parent()
        .ok_or_else(|| "Invalid app bundle parent directory".to_string())?;
    let backup_bundle = parent_dir.join(format!(
        ".Subcore.app.prev-{}",
        std::process::id()
    ));
    let old_pid = std::process::id();

    // Give the UI one beat to receive the "restarting" status before exiting.
    tokio::time::sleep(std::time::Duration::from_millis(600)).await;

    // Detached POSIX shell helper: wait for this PID to exit, atomically swap the .app bundle
    // (rolling back if anything fails), clean temp staging, and relaunch natively via `open -a`.
    let swap_script = r#"
trap '' HUP
OLD_PID="$1"
TARGET="$2"
NEW_APP="$3"
BACKUP="$4"
STAGE="$5"
for _ in $(seq 1 60); do
  kill -0 "$OLD_PID" 2>/dev/null || break
  sleep 0.2
done
rm -rf "$BACKUP"
if mv "$TARGET" "$BACKUP"; then
  if mv "$NEW_APP" "$TARGET"; then
    rm -rf "$BACKUP" "$STAGE"
  else
    mv "$BACKUP" "$TARGET"
    rm -rf "$STAGE"
    exit 1
  fi
else
  rm -rf "$STAGE"
  exit 1
fi
sleep 0.4
open -a "$TARGET"
"#;

    let mut cmd = std::process::Command::new("/bin/sh");
    cmd.arg("-c")
        .arg(swap_script)
        .arg("subcore-updater")
        .arg(old_pid.to_string())
        .arg(&running_bundle)
        .arg(&new_app)
        .arg(&backup_bundle)
        .arg(&stage_dir)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    cmd.spawn()
        .map_err(|e| format!("Failed launching swap helper: {e}"))?;

    // Exit cleanly so the swap script replaces the bundle and relaunches the new version.
    std::process::exit(0);
}

#[cfg(test)]
mod update_tests {
    use super::*;

    #[test]
    fn semver_comparison_detects_newer_releases() {
        assert!(is_newer_semver("0.3.0", "0.3.1"));
        assert!(is_newer_semver("0.3.1", "v0.4.0"));
        assert!(is_newer_semver("0.9.9", "1.0.0"));
        assert!(!is_newer_semver("0.3.1", "0.3.1"));
        assert!(!is_newer_semver("0.3.2", "0.3.1"));
        assert_eq!(
            extract_github_repo_slug("https://github.com/org/subcore.git").as_deref(),
            Some("org/subcore")
        );
    }
}

