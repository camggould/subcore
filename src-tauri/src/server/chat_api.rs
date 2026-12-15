use std::sync::Arc;

use axum::extract::{Path as AxumPath, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::Json;
use serde::Deserialize;

use crate::actuators::music::{
    load_now_playing, load_playlist_snapshot, read_mac_apple_music, save_now_playing,
};
use crate::actuators::push_apns::{
    is_apns_configured, load_apns_devices, register_apns_device, try_send_apns_push_with_kind,
    ApnsDeviceRecord,
};
use crate::cortex::sleep_cycle::run_sleep_cycle;
use crate::schemas::{
    IosIngestResponse, IosSignalPayload, IosState,
};
use crate::app::commands::{
    open_local_path_with_sandboxes, read_workspace_file_with_sandboxes, SandboxLookupRoot,
};
use crate::AppState;
use super::hub::AgentHub;

#[derive(Deserialize)]
pub(super) struct PageQuery {
    pub(super) before_id: Option<i64>,
    pub(super) offset: Option<usize>,
    pub(super) limit: Option<usize>,
    pub(super) category: Option<String>,
}

#[derive(Deserialize)]
pub(super) struct ChatImagePayload {
    pub(super) image_base64: String,
    pub(super) mime_type: Option<String>,
    pub(super) caption: Option<String>,
    pub(super) source: Option<String>,
    #[serde(default)]
    pub(super) reply_to_id: Option<i64>,
}

#[derive(Deserialize)]
pub(super) struct ChatReactPayload {
    pub(super) message_id: i64,
    pub(super) emoji: String,
}

#[derive(Deserialize)]
pub(super) struct TotemRenamePayload {
    pub(super) device_name: String,
    pub(super) alias: String,
}

#[derive(Deserialize)]
pub(super) struct TextPayload {
    pub(super) text: String,
    #[serde(default)]
    pub(super) source: Option<String>,
    #[serde(default)]
    pub(super) reply_to_id: Option<i64>,
}

#[derive(Deserialize)]
pub(super) struct NotePayload {
    pub(super) note: String,
}

#[derive(Deserialize)]
pub(super) struct FileQuery {
    pub(super) path: String,
    #[serde(default)]
    pub(super) agent: Option<String>,
}

#[derive(Deserialize)]
pub(super) struct FocusPayload {
    pub(super) enabled: bool,
    pub(super) reason: Option<String>,
}

#[derive(Deserialize)]
pub(super) struct PushPayload {
    pub(super) title: Option<String>,
    pub(super) body: Option<String>,
    pub(super) priority: Option<u8>,
}

#[derive(Deserialize)]
pub(super) struct DeviceTokenPayload {
    pub(super) device_token: String,
    pub(super) environment: Option<String>,
    pub(super) device_name: Option<String>,
}

#[derive(Deserialize)]
pub(super) struct IosMusicStatePayload {
    pub(super) is_playing: bool,
    pub(super) title: Option<String>,
    pub(super) artist: Option<String>,
    pub(super) album: Option<String>,
    pub(super) aux_mode: Option<String>,
}

#[derive(Deserialize)]
pub(super) struct PlaylistSyncedPayload {
    pub(super) track_ids: Vec<String>,
}

#[derive(Deserialize)]
pub(super) struct FeedbackPayload {
    pub(super) positive: bool,
}

#[derive(Deserialize)]
pub(super) struct VibeCorrectPayload {
    pub(super) vibe: String,
}

#[derive(Deserialize, Default)]
pub(super) struct ForagePayload {
    pub(super) topic: Option<String>,
    pub(super) mode: Option<String>,
}

#[derive(Deserialize)]
pub(super) struct WizPayload {
    pub(super) brightness: i64,
    pub(super) colortemp: i64,
    pub(super) reason: Option<String>,
}

#[derive(Deserialize)]
pub(super) struct TotemActionPayload {
    pub(super) action: String,
    pub(super) target: String,
    pub(super) setting: Option<String>,
    pub(super) value: Option<String>,
    pub(super) reason: Option<String>,
}


pub(super) fn resolve_ios_ingest_token(state: &AppState) -> (Option<String>, &'static str) {
    if let Ok(Some(saved)) = state.db.get_kv("ios_ingest_token_override") {
        let trimmed = saved.trim().to_string();
        if !trimmed.is_empty() {
            return (Some(trimmed), "app");
        }
    }
    if let Some(env_tok) = state.settings.ios_ingest_token.as_ref() {
        let trimmed = env_tok.trim().to_string();
        if !trimmed.is_empty() {
            return (Some(trimmed), "env");
        }
    }
    (None, "none")
}

#[derive(Deserialize)]
pub(super) struct IosTokenUpdatePayload {
    token: Option<String>,
    generate: Option<bool>,
}

fn format_ios_ingest_settings_json(
    token: Option<String>,
    source: &'static str,
    devices: &[ApnsDeviceRecord],
    last_signal: Option<&IosState>,
) -> serde_json::Value {
    let device_summaries: Vec<serde_json::Value> = devices
        .iter()
        .map(|d| {
            serde_json::json!({
                "name": d.device_name.as_deref().unwrap_or("iPhone"),
                "updated_at": d.updated_at.to_rfc3339(),
            })
        })
        .collect();
    let signal_summary = last_signal.map(|s| {
        serde_json::json!({
            "event_type": s.last_event_type,
            "location_context": s.location_context,
            "focus_mode": s.focus_mode,
            "is_charging": s.is_charging,
            "updated_at": s.updated_at.to_rfc3339(),
        })
    });
    serde_json::json!({
        "configured": token.is_some(),
        "token": token.unwrap_or_default(),
        "source": source,
        "device_count": devices.len(),
        "devices": device_summaries,
        "last_signal": signal_summary,
    })
}

pub(super) async fn api_get_ios_ingest_settings(
    State(state): State<Arc<AppState>>,
) -> Json<serde_json::Value> {
    let (tok, source) = resolve_ios_ingest_token(&state);
    let devices = load_apns_devices(&state.db);
    let last_signal = {
        let th = state.thalamus.lock().await;
        th.snapshot(chrono::Utc::now()).ios_state
    };
    Json(format_ios_ingest_settings_json(
        tok,
        source,
        &devices,
        last_signal.as_ref(),
    ))
}

pub(super) async fn api_set_ios_ingest_settings(
    State(state): State<Arc<AppState>>,
    Json(body): Json<IosTokenUpdatePayload>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    let next_token = if body.generate.unwrap_or(false) {
        let now = chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0) as u64;
        let pid = std::process::id() as u64;
        let mix = now.wrapping_mul(6364136223846793005).wrapping_add(pid ^ 0x9e3779b97f4a7c15);
        format!("subcore_{:016x}{:08x}", mix, (now >> 16) as u32)
    } else {
        body.token.unwrap_or_default().trim().to_string()
    };
    state
        .db
        .set_kv("ios_ingest_token_override", &next_token)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?;
    let (tok, source) = resolve_ios_ingest_token(&state);
    let devices = load_apns_devices(&state.db);
    let last_signal = {
        let th = state.thalamus.lock().await;
        th.snapshot(chrono::Utc::now()).ios_state
    };
    Ok(Json(format_ios_ingest_settings_json(
        tok,
        source,
        &devices,
        last_signal.as_ref(),
    )))
}

fn verify_ios_ingest_auth(headers: &HeaderMap, expected: Option<&str>) -> Result<(), (StatusCode, String)> {
    let Some(secret) = expected else {
        return Ok(());
    };
    let bearer = headers
        .get("authorization")
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.strip_prefix("Bearer "))
        .map(str::trim);
    let custom = headers
        .get("x-subcore-token")
        .and_then(|v| v.to_str().ok())
        .map(str::trim);
    if bearer == Some(secret) || custom == Some(secret) {
        Ok(())
    } else {
        Err((StatusCode::UNAUTHORIZED, "Invalid or missing IOS_INGEST_TOKEN".to_string()))
    }
}

pub(super) async fn api_snapshot(
    State(state): State<Arc<AppState>>,
) -> Result<Json<crate::schemas::LiveSnapshot>, (StatusCode, String)> {
    state
        .build_snapshot()
        .await
        .map(Json)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))
}

pub(super) async fn api_message(
    State(state): State<Arc<AppState>>,
    Json(body): Json<TextPayload>,
) -> Result<Json<crate::ChatReply>, (StatusCode, String)> {
    let text = body.text;
    let reply_to_id = body.reply_to_id;
    let from_ios = body
        .source
        .as_deref()
        .map(|s| s.eq_ignore_ascii_case("ios"))
        .unwrap_or(false);
    let state_bg = Arc::clone(&state);

    // Spawn onto the Tokio runtime so leaving/locking the iPhone app (which drops the HTTP
    // socket) NEVER cancels LLM generation or drops the reply.
    let handle = tokio::spawn(async move {
        let res = state_bg
            .process_user_message_with_reply(&text, None, reply_to_id)
            .await;
        if let Ok(ref reply) = res {
            if from_ios && !reply.silent_closure {
                let raw_preview = if !reply.bubbles.is_empty() {
                    reply.bubbles.join("\n")
                } else {
                    reply.text.clone()
                };
                let preview = raw_preview.trim();
                if !preview.is_empty() {
                    let clipped: String = if preview.chars().count() > 220 {
                        format!("{}…", preview.chars().take(219).collect::<String>())
                    } else {
                        preview.to_string()
                    };
                    let agent_name = crate::load_agent_identity(&state_bg.db).name;
                    let _ = try_send_apns_push_with_kind(
                        &state_bg.settings,
                        &state_bg.db,
                        &agent_name,
                        &clipped,
                        Some("chat_reply"),
                    )
                    .await;
                }
            }
        }
        res
    });

    match handle.await {
        Ok(res) => res.map(Json).map_err(|e| (StatusCode::BAD_REQUEST, e)),
        Err(join_err) => Err((
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("Message task panicked: {join_err}"),
        )),
    }
}

pub(super) async fn api_chat_react(
    State(state): State<Arc<AppState>>,
    Json(body): Json<ChatReactPayload>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    let actor = state.settings.effective_user_name();
    let reactions = state
        .db
        .toggle_chat_message_reaction(body.message_id, &body.emoji, &actor)
        .map_err(|e| (StatusCode::BAD_REQUEST, e))?;
    // Lightweight zero-token emotional feedback into Insula when the user taps a reaction
    {
        let mut ins = state.insula.lock().await;
        let (emo, val, intensity) = match body.emoji.trim() {
            "❤️" | "♥" | "🥰" | "🥹" => ("warmth", 0.55, 0.35),
            "😂" | "🤣" | "💀" => ("joy", 0.50, 0.35),
            "🔥" | "✨" | "👍" | "🙌" => ("joy", 0.40, 0.28),
            "👎" | "😒" | "😤" => ("friction", -0.35, 0.30),
            _ => ("curiosity", 0.15, 0.18),
        };
        ins.on_emotional_stimulus(emo, val, intensity);
        if let Ok(json) = serde_json::to_string(&ins.state) {
            let _ = state.db.set_kv(crate::INSULA_STATE_KV_KEY, &json);
        }
    }
    let _ = state
        .emit_activation("chat_sync", 0.85, 0.0, "chat_react", "synced")
        .await;
    Ok(Json(serde_json::json!({
        "ok": true,
        "message_id": body.message_id,
        "reactions": reactions,
    })))
}

pub(super) async fn api_sync(
    State(state): State<Arc<AppState>>,
) -> Result<Json<crate::schemas::LiveSnapshot>, (StatusCode, String)> {
    state.run_sensor_tick(true).await;
    state
        .build_snapshot()
        .await
        .map(Json)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))
}

pub(super) async fn api_plasticity(State(state): State<Arc<AppState>>) -> Json<serde_json::Value> {
    let locked = state.plasticity_gate.toggle();
    state.current_state.lock().await.plasticity_locked = locked;
    Json(serde_json::json!({ "locked": locked }))
}

pub(super) async fn api_dream(
    State(state): State<Arc<AppState>>,
) -> Result<Json<crate::cortex::sleep_cycle::SleepCycleSummary>, (StatusCode, String)> {
    let cur = state.current_state.lock().await.clone();
    let res = run_sleep_cycle(&state.settings, &state.db, &cur)
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?;
    // Sleep consolidation genuinely restores the agent's finite metabolic energy!
    {
        let mut ins = state.insula.lock().await;
        ins.restore_energy(0.35);
        if let Ok(json) = serde_json::to_string(&ins.state) {
            let _ = state.db.set_kv("insula_state_v1", &json);
        }
    }
    Ok(Json(res))
}

pub(super) async fn api_note(
    State(state): State<Arc<AppState>>,
    Json(body): Json<NotePayload>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    state
        .log_user_note(&body.note)
        .await
        .map(|msg| Json(serde_json::json!({ "message": msg })))
        .map_err(|e| (StatusCode::BAD_REQUEST, e))
}

#[derive(Debug, Deserialize)]
pub(super) struct OpenTargetPayload {
    path: Option<String>,
    url: Option<String>,
    #[serde(default)]
    agent: Option<String>,
}

pub(super) async fn api_file(
    State(state): State<Arc<AppState>>,
    Query(q): Query<FileQuery>,
) -> Result<Json<crate::WorkspaceFileContent>, (StatusCode, String)> {
    let root = SandboxLookupRoot::from_state(&state);
    read_workspace_file_with_sandboxes(&q.path, &[root])
        .map(Json)
        .map_err(|e| (StatusCode::BAD_REQUEST, e))
}

pub(super) async fn api_hub_file(
    State(hub): State<Arc<AgentHub>>,
    Query(q): Query<FileQuery>,
    headers: HeaderMap,
) -> Result<Json<crate::WorkspaceFileContent>, (StatusCode, String)> {
    let preferred = q
        .agent
        .as_deref()
        .or_else(|| headers.get("x-subcore-agent").and_then(|v| v.to_str().ok()));
    let roots = hub.sandbox_lookup_roots(preferred);
    read_workspace_file_with_sandboxes(&q.path, &roots)
        .map(Json)
        .map_err(|e| (StatusCode::BAD_REQUEST, e))
}

pub(super) async fn api_open_target(
    State(state): State<Arc<AppState>>,
    Json(body): Json<OpenTargetPayload>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    if let Some(p) = body.path.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        let root = SandboxLookupRoot::from_state(&state);
        open_local_path_with_sandboxes(p, &[root])
            .await
            .map_err(|e| (StatusCode::BAD_REQUEST, e))?;
        return Ok(Json(serde_json::json!({ "ok": true, "kind": "path" })));
    }
    if let Some(u) = body.url.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        crate::app::commands::open_external_url_in_os(u)
            .await
            .map_err(|e| (StatusCode::BAD_REQUEST, e))?;
        return Ok(Json(serde_json::json!({ "ok": true, "kind": "url" })));
    }
    Err((StatusCode::BAD_REQUEST, "Provide 'path' or 'url'".to_string()))
}

pub(super) async fn api_hub_open_target(
    State(hub): State<Arc<AgentHub>>,
    headers: HeaderMap,
    Json(body): Json<OpenTargetPayload>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    if let Some(p) = body.path.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        let preferred = body
            .agent
            .as_deref()
            .or_else(|| headers.get("x-subcore-agent").and_then(|v| v.to_str().ok()));
        let roots = hub.sandbox_lookup_roots(preferred);
        open_local_path_with_sandboxes(p, &roots)
            .await
            .map_err(|e| (StatusCode::BAD_REQUEST, e))?;
        return Ok(Json(serde_json::json!({ "ok": true, "kind": "path" })));
    }
    if let Some(u) = body.url.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        crate::app::commands::open_external_url_in_os(u)
            .await
            .map_err(|e| (StatusCode::BAD_REQUEST, e))?;
        return Ok(Json(serde_json::json!({ "ok": true, "kind": "url" })));
    }
    Err((StatusCode::BAD_REQUEST, "Provide 'path' or 'url'".to_string()))
}

pub(super) async fn api_list_checkins(
    State(state): State<Arc<AppState>>,
) -> Result<Json<Vec<crate::schemas::ScheduledCheckin>>, (StatusCode, String)> {
    state
        .db
        .list_checkins()
        .map(Json)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))
}

pub(super) async fn api_upsert_checkin(
    State(state): State<Arc<AppState>>,
    Json(item): Json<crate::schemas::ScheduledCheckin>,
) -> Result<Json<crate::schemas::ScheduledCheckin>, (StatusCode, String)> {
    state
        .db
        .upsert_checkin(&item)
        .map(Json)
        .map_err(|e| (StatusCode::BAD_REQUEST, e))
}

pub(super) async fn api_delete_checkin(
    State(state): State<Arc<AppState>>,
    AxumPath(id): AxumPath<i64>,
) -> Result<StatusCode, (StatusCode, String)> {
    state
        .db
        .delete_checkin(id)
        .map(|_| StatusCode::NO_CONTENT)
        .map_err(|e| (StatusCode::BAD_REQUEST, e))
}

pub(super) async fn api_ingest_ios(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(payload): Json<IosSignalPayload>,
) -> Result<Json<IosIngestResponse>, (StatusCode, String)> {
    let (expected_tok, _) = resolve_ios_ingest_token(&state);
    verify_ios_ingest_auth(&headers, expected_tok.as_deref())?;
    state
        .ingest_ios_signal(payload)
        .await
        .map(Json)
        .map_err(|e| (StatusCode::BAD_REQUEST, e))
}

pub(super) async fn api_register_ios_device_token(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(payload): Json<DeviceTokenPayload>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    let (expected_tok, _) = resolve_ios_ingest_token(&state);
    verify_ios_ingest_auth(&headers, expected_tok.as_deref())?;
    let devices = register_apns_device(
        &state.db,
        &payload.device_token,
        payload.environment.as_deref(),
        payload.device_name.as_deref(),
    )
    .map_err(|e| (StatusCode::BAD_REQUEST, e))?;
    Ok(Json(serde_json::json!({
        "registered": true,
        "apns_configured": is_apns_configured(&state.settings),
        "device_count": devices.len(),
        "environment": devices.first().map(|d| d.environment.as_str()).unwrap_or("sandbox"),
    })))
}

pub(super) async fn api_ios_music_state(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(payload): Json<IosMusicStatePayload>,
) -> Result<Json<crate::schemas::NowPlayingState>, (StatusCode, String)> {
    let (expected_tok, _) = resolve_ios_ingest_token(&state);
    verify_ios_ingest_auth(&headers, expected_tok.as_deref())?;
    let prev = load_now_playing(&state.db);
    let aux_mode = payload
        .aux_mode
        .or_else(|| prev.as_ref().and_then(|p| p.aux_mode.clone()));
    let record = crate::schemas::NowPlayingState {
        is_playing: payload.is_playing,
        title: payload.title.filter(|s| !s.trim().is_empty()),
        artist: payload.artist.filter(|s| !s.trim().is_empty()),
        album: payload.album.filter(|s| !s.trim().is_empty()),
        source: "ios".to_string(),
        aux_mode: aux_mode.clone(),
        updated_at: chrono::Utc::now(),
    };
    save_now_playing(&state.db, &record)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?;

    // Refresh local Mac state when phone is idle so an active Mac session still wins.
    if !payload.is_playing {
        if let Some(mut mac_np) = read_mac_apple_music().await {
            mac_np.aux_mode = aux_mode;
            let _ = save_now_playing(&state.db, &mac_np);
            return Ok(Json(mac_np));
        }
    }

    let active = load_now_playing(&state.db).unwrap_or(record);
    // Song change is a live sensory signal for the brain!
    state.on_music_state_updated(prev.as_ref(), &active).await;
    Ok(Json(active))
}

pub(super) async fn api_playlist_get(
    State(state): State<Arc<AppState>>,
) -> Json<crate::schemas::AgentPlaylistSnapshot> {
    Json(load_playlist_snapshot(&state.db))
}

pub(super) async fn api_playlist_mark_synced(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(payload): Json<PlaylistSyncedPayload>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    let (expected_tok, _) = resolve_ios_ingest_token(&state);
    verify_ios_ingest_auth(&headers, expected_tok.as_deref())?;
    let updated = state
        .db
        .mark_playlist_tracks_synced(&payload.track_ids)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?;
    Ok(Json(serde_json::json!({ "marked_synced": updated })))
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Utc;

    #[test]
    fn ios_ingest_settings_json_redacts_device_tokens_and_includes_status() {
        let now = Utc::now();
        let devices = vec![ApnsDeviceRecord {
            device_token: "deadbeef0123456789abcdef01234567".to_string(),
            environment: "sandbox".to_string(),
            device_name: Some("My iPhone".to_string()),
            updated_at: now,
        }];
        let signal = IosState {
            location_context: Some("home".to_string()),
            eta_home_min: None,
            focus_mode: Some("none".to_string()),
            carplay_connected: None,
            is_charging: Some(false),
            battery_pct: Some(82.0),
            steps_today: None,
            active_energy_kcal: None,
            mindful_minutes: None,
            last_event_type: "arrived_home".to_string(),
            updated_at: now,
        };

        let json = format_ios_ingest_settings_json(
            Some("tok_123".to_string()),
            "app",
            &devices,
            Some(&signal),
        );
        let serialized = json.to_string();
        assert!(!serialized.contains("deadbeef"));
        assert_eq!(json["configured"], true);
        assert_eq!(json["source"], "app");
        assert_eq!(json["device_count"], 1);
        assert_eq!(json["devices"][0]["name"], "My iPhone");
        assert_eq!(json["last_signal"]["event_type"], "arrived_home");
        assert_eq!(json["last_signal"]["location_context"], "home");
    }

    #[test]
    fn ios_ingest_settings_json_handles_empty_state() {
        let json = format_ios_ingest_settings_json(None, "none", &[], None);
        assert_eq!(json["configured"], false);
        assert_eq!(json["token"], "");
        assert_eq!(json["source"], "none");
        assert_eq!(json["device_count"], 0);
        assert!(json["last_signal"].is_null());
    }
}

