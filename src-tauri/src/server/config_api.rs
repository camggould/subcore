use std::sync::Arc;
use std::time::Duration;

use axum::extract::State;
use axum::http::StatusCode;
use axum::Json;
use serde::Deserialize;

use crate::actuators::music::load_playlist_snapshot;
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
    voice_reflex_enabled: Option<bool>,
    #[serde(default)]
    voice_reflex_url: Option<String>,
    #[serde(default)]
    voice_reflex_model: Option<String>,
    #[serde(default)]
    voice_reflex_api_key: Option<String>,
    #[serde(default)]
    vjepa_enabled: Option<bool>,
    #[serde(default)]
    vjepa_url: Option<String>,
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

    let mut resp = serde_json::json!({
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
    });
    if let Some(map) = resp.as_object_mut() {
        map.insert("voice_reflex_enabled".into(), serde_json::json!(eff.voice_reflex_enabled));
        map.insert("voice_reflex_url".into(), serde_json::json!(eff.voice_reflex_url));
        map.insert("voice_reflex_model".into(), serde_json::json!(eff.voice_reflex_model));
        map.insert("has_voice_reflex_api_key".into(), serde_json::json!(eff.voice_reflex_api_key.as_deref().is_some_and(|s| !s.is_empty())));
        map.insert("voice_reflex_backend".into(), serde_json::json!(crate::core::voice_reflex::reflex_backend_label(&eff)));
        map.insert("vjepa_enabled".into(), serde_json::json!(eff.vjepa_enabled));
        map.insert("vjepa_url".into(), serde_json::json!(eff.vjepa_url));
    }
    resp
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
            let root_dir = crate::core::backchannel::resolve_root_data_dir(&state.settings.config_path);
            let _ = crate::config::sync_agent_registry_identity(
                &root_dir,
                &state.settings.agent_id,
                Some(&ident.name),
                ident.tagline.as_deref(),
            );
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
        let root_dir = crate::core::backchannel::resolve_root_data_dir(&state.settings.config_path);
        let _ = crate::config::sync_agent_registry_identity(
            &root_dir,
            &state.settings.agent_id,
            None,
            ident.tagline.as_deref(),
        );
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
    if let Some(v) = body.voice_reflex_enabled {
        cfg.voice_reflex_enabled = Some(v);
    }
    if let Some(v) = body.voice_reflex_url {
        let t = v.trim().to_string();
        cfg.voice_reflex_url = if t.is_empty() { None } else { Some(t) };
    }
    if let Some(v) = body.voice_reflex_model {
        let t = v.trim().to_string();
        cfg.voice_reflex_model = if t.is_empty() { None } else { Some(t) };
    }
    if let Some(v) = body.voice_reflex_api_key {
        let t = v.trim().to_string();
        if !t.is_empty() {
            cfg.voice_reflex_api_key = Some(t);
        }
    }
    if let Some(v) = body.vjepa_enabled {
        cfg.vjepa_enabled = Some(v);
    }
    if let Some(v) = body.vjepa_url {
        let t = v.trim().to_string();
        cfg.vjepa_url = if t.is_empty() { None } else { Some(t) };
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

    // Evaluate against candidate settings on an isolated non-persisted path so
    // `probe_settings.effective()` keeps these overrides without mutating global runtime config.
    probe_settings.config_path = state
        .settings
        .config_path
        .with_extension("cortex-probe.ephemeral");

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

