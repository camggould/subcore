use std::convert::Infallible;
use std::sync::Arc;
use std::time::Duration;

use axum::extract::State;
use axum::http::{header, StatusCode};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::IntoResponse;
use axum::Json;
use serde::Deserialize;
use tokio_stream::wrappers::BroadcastStream;
use tokio_stream::StreamExt;

use crate::core::monologue::InternalMonologue;
use crate::core::voice::{VoiceTurnRequest, VoiceTurnResponse};
use crate::sensors::live_vision::{
    ExternalSurprise, LiveVisionFrameRequest, LiveVisionFrameResponse, LiveVisionSnapshotRequest,
    LiveVisionSnapshotResponse, SurpriseBackend,
};
use crate::sensors::vjepa::{
    VjepaClient, VjepaStatusSnapshot, MAX_VJEPA_CLIP_FRAMES, MIN_VJEPA_CLIP_FRAMES,
};
use crate::schemas::{
    AgentExperience, BrainActivationEvent, CuriositySnapshot, MonologueEntry, MonologueSnapshot,
};
use crate::AppState;
use super::chat_api::*;

pub(super) async fn api_vibe_correct(
    State(state): State<Arc<AppState>>,
    Json(body): Json<VibeCorrectPayload>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    state
        .correct_vibe(&body.vibe)
        .await
        .map(|(msg, snap)| Json(serde_json::json!({ "message": msg, "snapshot": snap })))
        .map_err(|e| (StatusCode::BAD_REQUEST, e))
}

pub(super) async fn api_curiosity(State(state): State<Arc<AppState>>) -> Json<CuriositySnapshot> {
    Json(state.curiosity.lock().await.snapshot(
        &state.db,
        &state.settings.inner_notebook_path,
        &state.settings.sandbox_dir,
    ))
}

#[derive(Debug, Deserialize)]
pub(super) struct InterestUpsertPayload {
    topic: String,
    #[serde(default)]
    category: Option<String>,
    #[serde(default)]
    salience: Option<f64>,
}

pub(super) async fn api_curiosity_add_interest(
    State(state): State<Arc<AppState>>,
    Json(body): Json<InterestUpsertPayload>,
) -> Result<Json<CuriositySnapshot>, (StatusCode, String)> {
    let clean = body.topic.trim();
    if clean.is_empty() {
        return Err((StatusCode::BAD_REQUEST, "topic is required".to_string()));
    }
    let slug = crate::core::curiosity::CuriosityEngine::slugify(clean);
    if slug.is_empty() {
        return Err((StatusCode::BAD_REQUEST, "invalid topic".to_string()));
    }
    let cat = body
        .category
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| {
            if clean.starts_with("http://") || clean.starts_with("https://") {
                "docs".to_string()
            } else {
                crate::core::curiosity::CuriosityEngine::categorize_topic(clean).to_string()
            }
        });
    let sal = body.salience.unwrap_or(0.90).clamp(0.25, 1.0);
    state
        .db
        .upsert_interest(&slug, clean, &cat, sal)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?;
    Ok(Json(state.curiosity.lock().await.snapshot(
        &state.db,
        &state.settings.inner_notebook_path,
        &state.settings.sandbox_dir,
    )))
}

pub(super) async fn api_curiosity_delete_interest(
    State(state): State<Arc<AppState>>,
    axum::extract::Path(slug): axum::extract::Path<String>,
) -> Result<Json<CuriositySnapshot>, (StatusCode, String)> {
    state
        .db
        .delete_interest(&slug)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?;
    Ok(Json(state.curiosity.lock().await.snapshot(
        &state.db,
        &state.settings.inner_notebook_path,
        &state.settings.sandbox_dir,
    )))
}

pub(super) async fn api_curiosity_forage(
    State(state): State<Arc<AppState>>,
    body: Option<Json<ForagePayload>>,
) -> Result<Json<AgentExperience>, (StatusCode, String)> {
    let (topic, mode) = match body {
        Some(Json(p)) => (p.topic, p.mode),
        None => (None, None),
    };
    state
        .trigger_curiosity_forage(topic.as_deref(), mode.as_deref())
        .await
        .map(Json)
        .map_err(|e| (StatusCode::BAD_REQUEST, e))
}


pub(super) async fn api_brain_activations(
    State(state): State<Arc<AppState>>,
) -> Json<Vec<BrainActivationEvent>> {
    Json(state.get_recent_activations(32).await)
}

pub(super) async fn api_brain_stream(
    State(state): State<Arc<AppState>>,
) -> Sse<impl tokio_stream::Stream<Item = Result<Event, Infallible>>> {
    let rx = state.brain_tx.subscribe();
    let stream = BroadcastStream::new(rx).filter_map(|msg| match msg {
        Ok(ev) => serde_json::to_string(&ev)
            .ok()
            .map(|json| Ok(Event::default().event("activation").data(json))),
        Err(_) => None,
    });
    Sse::new(stream).keep_alive(
        KeepAlive::new()
            .interval(Duration::from_secs(15))
            .text("pulse"),
    )
}

pub(super) async fn api_monologue(State(state): State<Arc<AppState>>) -> Json<MonologueSnapshot> {
    let last = state.monologue.lock().await.state.last_thought_at;
    Json(InternalMonologue::snapshot(&state.db, last))
}

pub(super) async fn api_monologue_think(
    State(state): State<Arc<AppState>>,
) -> Result<Json<MonologueEntry>, (StatusCode, String)> {
    state
        .trigger_monologue_thought()
        .await
        .map(Json)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))
}

pub(super) async fn api_stories(State(state): State<Arc<AppState>>) -> Json<crate::schemas::StoriesSnapshot> {
    Json(state.db.stories_snapshot(chrono::Utc::now()))
}

pub(super) async fn api_story_view(
    State(state): State<Arc<AppState>>,
    axum::extract::Path(id): axum::extract::Path<i64>,
) -> Result<Json<crate::schemas::StoriesSnapshot>, (StatusCode, String)> {
    state
        .handle_story_view(id)
        .await
        .map(Json)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))
}

#[derive(Deserialize)]
pub(super) struct StoryReactReq {
    reaction: String,
}

pub(super) async fn api_story_react(
    State(state): State<Arc<AppState>>,
    axum::extract::Path(id): axum::extract::Path<i64>,
    Json(req): Json<StoryReactReq>,
) -> Result<Json<crate::schemas::StoriesSnapshot>, (StatusCode, String)> {
    state
        .handle_story_reaction(id, &req.reaction)
        .await
        .map(Json)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))
}

#[derive(Deserialize)]
pub(super) struct StoryReplyReq {
    text: String,
}

pub(super) async fn api_story_reply(
    State(state): State<Arc<AppState>>,
    axum::extract::Path(id): axum::extract::Path<i64>,
    Json(req): Json<StoryReplyReq>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    let reply = state
        .handle_story_reply(id, &req.text)
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?;
    Ok(Json(serde_json::json!({ "ok": true, "reply": reply })))
}

pub(super) async fn api_fabric(
    State(state): State<Arc<AppState>>,
) -> Json<crate::core::fabric::FabricSnapshot> {
    let now = chrono::Utc::now();
    let (ins_snap, action_scores) = {
        let ins = state.insula.lock().await;
        (ins.snapshot(now), ins.score_actions())
    };
    let mut fab = state.fabric.lock().await;
    if fab.state.day_horizon.is_none() {
        let _ = fab.simulate_day_horizon(&ins_snap, &action_scores, chrono::Local::now(), now);
        fab.save(&state.db);
    }
    Json(fab.snapshot(
        Some(ins_snap.endocrine.clone()),
        ins_snap.energy,
        &ins_snap.felt_texture,
        now,
    ))
}

#[derive(Deserialize)]
pub(super) struct FabricForgetBody {
    cell_id: u64,
}

pub(super) async fn api_fabric_forget(
    State(state): State<Arc<AppState>>,
    Json(body): Json<FabricForgetBody>,
) -> Json<serde_json::Value> {
    let removed = {
        let mut fab = state.fabric.lock().await;
        let ok = fab.forget_cell(body.cell_id);
        if ok {
            fab.save(&state.db);
        }
        ok
    };
    Json(serde_json::json!({ "ok": removed, "cell_id": body.cell_id }))
}

pub(super) async fn api_soundscape(
    State(state): State<Arc<AppState>>,
) -> Json<crate::sensors::soundscape::SoundscapeState> {
    Json(state.soundscape.lock().await.state.clone())
}

#[derive(Deserialize)]
pub(super) struct SoundscapeToggleBody {
    enabled: bool,
    interval_sec: Option<u64>,
    device_index: Option<String>,
}

pub(super) async fn api_soundscape_toggle(
    State(state): State<Arc<AppState>>,
    Json(body): Json<SoundscapeToggleBody>,
) -> Json<crate::sensors::soundscape::SoundscapeState> {
    let mut ss = state.soundscape.lock().await;
    ss.set_config(body.enabled, body.interval_sec, body.device_index);
    ss.save(&state.db);
    Json(ss.state.clone())
}

pub(super) async fn api_soundscape_sample(
    State(state): State<Arc<AppState>>,
) -> Result<Json<crate::sensors::soundscape::SoundscapeSample>, (StatusCode, String)> {
    let now = chrono::Utc::now();
    let res = {
        let mut ss = state.soundscape.lock().await;
        let r = ss.sample_once(now).await;
        ss.save(&state.db);
        r
    };
    res.map(Json)
        .map_err(|e| (StatusCode::BAD_GATEWAY, e))
}

pub(super) async fn api_fabric_rem(
    State(state): State<Arc<AppState>>,
) -> Json<serde_json::Value> {
    let now = chrono::Utc::now();
    let rem_pair = {
        let mut fab = state.fabric.lock().await;
        // Allow manual REM trigger regardless of cooldown by clearing last_rem_at temporarily
        fab.state.last_rem_at = None;
        let pair = fab.quiet_rem_replay(0.85, now);
        fab.save(&state.db);
        pair
    };
    if let Some((parent_a, parent_b, bridge)) = rem_pair {
        let agent_name = crate::load_agent_identity(&state.db).name;
        let rem_prompt = format!(
            "You are {agent_name} drifting in quiet REM reflection.\n\
             Two distant memories just fired together:\n\
             1. \"{}\"\n\
             2. \"{}\"\n\n\
             Write ONE short, genuine insight or unexpected connection (max 24 words) bridging them. Plain prose only.",
            parent_a.label, parent_b.label
        );
        let insight = match crate::cortex::small_model::SmallModel::generate(
            &state.settings,
            &rem_prompt,
            "Synthesize one crisp bridge thought between these two memories.",
            12,
        )
        .await
        {
            Ok((txt, _)) if !txt.trim().is_empty() => txt.trim().to_string(),
            _ => format!("{} ↔ {}", parent_a.label, parent_b.label),
        };
        {
            let mut fab = state.fabric.lock().await;
            fab.record_rem_insight(bridge.id, &parent_a.label, &parent_b.label, &insight, now);
            fab.save(&state.db);
        }
        state
            .emit_activation("fabric", 0.85, bridge.valence as f64, "REM bridge formed", insight.clone())
            .await;
        Json(serde_json::json!({
            "ok": true,
            "cell_id": bridge.id,
            "parent_a": parent_a.label,
            "parent_b": parent_b.label,
            "insight": insight
        }))
    } else {
        Json(serde_json::json!({ "ok": false, "reason": "not enough distant cells yet" }))
    }
}

#[derive(Deserialize)]
pub(super) struct PlayMacMusicPayload {
    #[serde(default)]
    track_id: Option<String>,
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    artist: Option<String>,
    #[serde(default)]
    playlist_name: Option<String>,
}

pub(super) async fn api_music_play_mac(
    State(state): State<Arc<AppState>>,
    Json(body): Json<PlayMacMusicPayload>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    let playlist = body.playlist_name.or_else(|| {
        if body.track_id.is_none() && body.title.is_none() {
            Some(crate::actuators::music::load_playlist_snapshot(&state.db).name)
        } else {
            None
        }
    });
    let detail = crate::actuators::music::play_on_mac_apple_music(
        body.track_id.as_deref(),
        body.title.as_deref(),
        body.artist.as_deref(),
        playlist.as_deref(),
    )
    .await
    .map_err(|e| (StatusCode::BAD_REQUEST, e))?;
    Ok(Json(serde_json::json!({ "ok": true, "detail": detail })))
}

pub(super) async fn api_voice_turn(
    State(state): State<Arc<AppState>>,
    Json(body): Json<VoiceTurnRequest>,
) -> Result<Json<VoiceTurnResponse>, (StatusCode, String)> {
    state
        .process_voice_turn(body)
        .await
        .map(Json)
        .map_err(|e| (StatusCode::BAD_REQUEST, e))
}

fn live_vision_turn_request(transcript: String, voice: Option<String>, skip_tts: bool) -> VoiceTurnRequest {
    VoiceTurnRequest {
        transcript, pcm16_base64: None, sample_rate: 16000, speaker_name_hint: None,
        voice, skip_tts, include_live_frame: true, bypass_reflex: true,
    }
}

pub(super) async fn api_live_vision_frame(
    State(state): State<Arc<AppState>>,
    Json(body): Json<LiveVisionFrameRequest>,
) -> Result<Json<LiveVisionFrameResponse>, (StatusCode, String)> {
    let now = std::time::Instant::now();
    let eff = state.settings.effective();
    let (prepared, clip_frames) = {
        let mut ring = state.live_vision.lock().await;
        let prep = ring.push_frame(&body, now).map_err(|e| (StatusCode::BAD_REQUEST, e))?;
        let clip = if eff.vjepa_enabled && !prep.audio_only { ring.recent_jpegs_base64(MAX_VJEPA_CLIP_FRAMES) } else { Vec::new() };
        (prep, clip)
    };
    // Release the ring-buffer lock before awaiting optional local V-JEPA 2 sidecar inference.
    let external = if eff.vjepa_enabled && !prepared.audio_only && clip_frames.len() >= MIN_VJEPA_CLIP_FRAMES {
        let base_url = VjepaClient::resolve_base_url(eff.vjepa_url.as_deref());
        let mut client = state.vjepa.lock().await;
        client.predict_surprise(&base_url, clip_frames, prepared.imu, prepared.panning, now).await.map(|pred| ExternalSurprise {
            backend: SurpriseBackend::Vjepa2, raw_error: pred.latent_surprise,
            spatial_hotspot: pred.spatial_hotspot, inference_ms: Some(pred.inference_ms),
        })
    } else { None };
    let outcome = state.live_vision.lock().await.score_frame(&prepared, external, now);

    if outcome.triggered && outcome.backend == SurpriseBackend::Vjepa2 {
        let spot = outcome.spatial_hotspot.as_deref().unwrap_or("center");
        let _ = state.emit_activation(
            "vjepa2", (outcome.surprise_z / 6.0).clamp(0.6, 1.0) as f64, 0.25,
            format!("V-JEPA 2 visual surprise ({spot})"),
            format!("latent_err {:.3} · z {:.2} · {}ms", outcome.latent_error.unwrap_or(0.0), outcome.surprise_z, outcome.vjepa_latency_ms.unwrap_or(0)),
        ).await;
    }

    let (mut reply_text, mut audio_base64, mut audio_mime) = (None, None, None);
    if outcome.triggered && !state.chat_in_flight.load(std::sync::atomic::Ordering::SeqCst) {
        let prompt = match outcome.spatial_hotspot.as_deref() {
            Some(spot) if spot != "center" => format!("Something noticeably changed near the {spot} of the live camera frame. React briefly out loud in 1 natural sentence only if it is genuinely worth mentioning."),
            _ => "Something noticeably changed in the live camera frame. React briefly out loud in 1 natural sentence only if it is genuinely worth mentioning.".to_string(),
        };
        if let Ok(turn) = state.process_voice_turn(live_vision_turn_request(prompt, body.voice.clone(), false)).await {
            reply_text = Some(turn.reply_text); audio_base64 = turn.audio_base64; audio_mime = turn.audio_mime;
        }
    }

    Ok(Json(LiveVisionFrameResponse {
        ok: true, buffered_frames: outcome.buffered_frames, surprise_z: outcome.surprise_z,
        triggered: outcome.triggered, cooldown_remaining_ms: outcome.cooldown_remaining_ms,
        surprise_backend: outcome.backend.as_str().to_string(), latent_error: outcome.latent_error,
        spatial_hotspot: outcome.spatial_hotspot, vjepa_latency_ms: outcome.vjepa_latency_ms,
        reply_text, audio_base64, audio_mime,
    }))
}

pub(super) async fn api_live_vision_vjepa_status(State(state): State<Arc<AppState>>) -> Json<VjepaStatusSnapshot> {
    let eff = state.settings.effective();
    Json(state.vjepa.lock().await.probe_status(eff.vjepa_enabled, eff.vjepa_url.as_deref()).await)
}

pub(super) async fn api_live_vision_snapshot_get(
    State(state): State<Arc<AppState>>,
) -> Result<impl IntoResponse, (StatusCode, String)> {
    let hdrs = [(header::CONTENT_TYPE, "image/jpeg"), (header::CACHE_CONTROL, "no-store")];
    if let Some(bytes) = state.live_vision.lock().await.latest_jpeg_bytes(Duration::from_secs(10), std::time::Instant::now()) {
        return Ok((hdrs, bytes));
    }
    if state.settings.effective().connections.ambient_vision.can_read() {
        let vis = state.vision.lock().await;
        if vis.state.enabled && vis.state.allow_llm_glances {
            if let Ok(bytes) = std::fs::read(crate::vision_latest_frame_path(&state.settings)) {
                if !bytes.is_empty() { return Ok((hdrs, bytes)); }
            }
        }
    }
    Err((StatusCode::NOT_FOUND, "No active live vision snapshot available".to_string()))
}

pub(super) async fn api_live_vision_snapshot_post(
    State(state): State<Arc<AppState>>,
    Json(body): Json<LiveVisionSnapshotRequest>,
) -> Result<Json<LiveVisionSnapshotResponse>, (StatusCode, String)> {
    let now = std::time::Instant::now();
    let (captured_from, backend, hotspot) = {
        let mut ring = state.live_vision.lock().await;
        let source = match body.jpeg_base64.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            Some(b64) => { ring.push_snapshot_jpeg(b64, now).map_err(|e| (StatusCode::BAD_REQUEST, e))?; "request" }
            None => "ring_buffer",
        };
        if ring.latest_jpeg_bytes(Duration::from_secs(10), now).is_none() {
            return Err((StatusCode::BAD_REQUEST, "No fresh live camera frame available for snapshot".to_string()));
        }
        (source.to_string(), ring.active_backend_str().to_string(), ring.recent_spatial_hotspot(Duration::from_secs(10), now))
    };

    let (mut reply_text, mut audio_base64, mut audio_mime) = (None, None, None);
    if !state.chat_in_flight.load(std::sync::atomic::Ordering::SeqCst) {
        let prompt = body.prompt.as_deref().map(str::trim).filter(|s| !s.is_empty())
            .unwrap_or("Take a quick look at this live camera snapshot and react concisely out loud in 1-2 natural sentences.")
            .to_string();
        if let Ok(turn) = state.process_voice_turn(live_vision_turn_request(prompt, body.voice.clone(), body.skip_tts)).await {
            reply_text = Some(turn.reply_text); audio_base64 = turn.audio_base64; audio_mime = turn.audio_mime;
        }
    }

    Ok(Json(LiveVisionSnapshotResponse {
        ok: true, captured_from, surprise_backend: backend, spatial_hotspot: hotspot,
        reply_text, audio_base64, audio_mime,
    }))
}

pub(super) async fn api_live_vision_clear(
    State(state): State<Arc<AppState>>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    state.live_vision.lock().await.clear();
    Ok(Json(serde_json::json!({ "ok": true })))
}

#[cfg(test)]
mod live_vision_vjepa_tests {
    use std::sync::{Arc, Mutex as StdMutex};
    use axum::{extract::State, routing::{get, post}, Json, Router};
    use base64::{engine::general_purpose::STANDARD as B64, Engine as _};
    use serde_json::{json, Value};
    use tokio::net::TcpListener;
    use super::*;
    use crate::config::{save_file_config, Settings, SubcoreFileConfig};

    #[derive(Clone)]
    struct MockSidecar { scores: Arc<StdMutex<Vec<(f32, &'static str)>>> }

    async fn mock_health() -> Json<Value> {
        Json(json!({"status":"ok","engine":"vjepa2","model":"facebook/vjepa2-vitl-fpc64-256","device":"mps","loaded":true,"tubelet_size":2,"patch_size":16,"crop_size":256}))
    }
    async fn mock_predict(State(st): State<MockSidecar>, Json(body): Json<Value>) -> Json<Value> {
        let mut q = st.scores.lock().unwrap();
        let (score, spot) = if q.len() > 1 { q.remove(0) } else { q[0] };
        let n = body["frames_b64"].as_array().map(|a| a.len()).unwrap_or(0);
        Json(json!({"ok":true,"engine":"vjepa2","model":"facebook/vjepa2-vitl-fpc64-256","device":"mps","latent_surprise":score,"mean_latent_error":score*0.7,"peak_patch_error":score*1.2,"cosine_distance":0.2,"spatial_hotspot":spot,"clip_frames":n,"num_tubelets":n/2,"inference_ms":37}))
    }
    fn make_frame(luma: f32) -> LiveVisionFrameRequest {
        LiveVisionFrameRequest { jpeg_base64: B64.encode([0xFFu8, 0xD8, 0xFF, 0xD9]), imu_header_base64: None, luma_grid: vec![luma; 64], tier1_score: 0.01, panning: false, thermal_mode: Some("8hz".into()), voice: None }
    }

    #[tokio::test]
    async fn live_vision_routes_to_vjepa2_and_serves_volatile_snapshots() {
        let app = Router::new().route("/health", get(mock_health)).route("/predict-surprise", post(mock_predict))
            .with_state(MockSidecar { scores: Arc::new(StdMutex::new(vec![(0.15, "center"), (0.16, "center"), (0.95, "upper-right")])) });
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { let _ = axum::serve(listener, app).await; });

        let root = std::env::temp_dir().join(format!("subcore-vjepa-e2e-{}", std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        std::fs::create_dir_all(&root).unwrap();
        let mut cfg = SubcoreFileConfig::default();
        cfg.onboarding_completed = true; cfg.mock_hardware = Some(true);
        cfg.vjepa_enabled = Some(true); cfg.vjepa_url = Some(format!("http://{addr}"));
        save_file_config(&root.join("subcore.config.json"), &cfg).unwrap();

        let state = Arc::new(AppState::new(Settings::for_test(&root)).unwrap());
        state.chat_in_flight.store(true, std::sync::atomic::Ordering::SeqCst);

        for _ in 0..3 { let Json(r) = api_live_vision_frame(State(state.clone()), Json(make_frame(0.3))).await.unwrap(); assert_eq!(r.surprise_backend, "luma_heuristic"); assert!(!r.triggered); }
        for _ in 0..2 { let Json(r) = api_live_vision_frame(State(state.clone()), Json(make_frame(0.3))).await.unwrap(); assert_eq!(r.surprise_backend, "vjepa2"); assert!(!r.triggered); }
        let Json(spike) = api_live_vision_frame(State(state.clone()), Json(make_frame(0.3))).await.unwrap();
        assert!(spike.triggered && spike.surprise_backend == "vjepa2" && spike.spatial_hotspot.as_deref() == Some("upper-right") && spike.vjepa_latency_ms == Some(37));

        let Json(status) = api_live_vision_vjepa_status(State(state.clone())).await;
        assert!(status.enabled && status.reachable && status.predictions_served == 3 && status.last_spatial_hotspot.as_deref() == Some("upper-right"));

        assert!(api_live_vision_snapshot_get(State(state.clone())).await.is_ok());
        let Json(snap) = api_live_vision_snapshot_post(State(state.clone()), Json(LiveVisionSnapshotRequest { jpeg_base64: Some(B64.encode([0xFFu8, 0xD8, 0xFF, 0xD9])), prompt: None, voice: None, skip_tts: true })).await.unwrap();
        assert!(snap.ok && snap.captured_from == "request" && snap.surprise_backend == "vjepa2" && snap.spatial_hotspot.as_deref() == Some("upper-right"));

        let _ = api_live_vision_clear(State(state.clone())).await.unwrap();
        assert!(api_live_vision_snapshot_get(State(state.clone())).await.is_err());
        let _ = std::fs::remove_dir_all(&root);
    }
}

