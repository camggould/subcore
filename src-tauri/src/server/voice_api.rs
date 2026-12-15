use std::convert::Infallible;
use std::sync::Arc;
use std::time::Duration;

use axum::extract::State;
use axum::http::StatusCode;
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::Json;
use tokio::sync::mpsc;
use tokio_stream::wrappers::UnboundedReceiverStream;
use tokio_stream::StreamExt;

use crate::core::voice::{is_kokoro_reachable, VoiceTurnRequest};
use crate::core::voice_stream::{
    VoiceCatalogResponse, VoicePreviewRequest, VoicePreviewResponse, CURATED_KOKORO_VOICES,
};
use crate::AppState;

/// `POST /api/voice/turn/stream`
/// SSE stream emitting `speaker`, incremental `audio` chunks (sentence 0 first), and `done`.
pub(super) async fn api_voice_turn_stream(
    State(state): State<Arc<AppState>>,
    Json(body): Json<VoiceTurnRequest>,
) -> Sse<impl tokio_stream::Stream<Item = Result<Event, Infallible>>> {
    let (tx, rx) = mpsc::unbounded_channel();
    tokio::spawn(async move {
        state.process_voice_turn_stream(body, tx).await;
    });

    let stream = UnboundedReceiverStream::new(rx).map(|ev| {
        let payload = serde_json::to_string(&ev).unwrap_or_else(|_| "{}".to_string());
        Ok(Event::default().data(payload))
    });

    Sse::new(stream).keep_alive(
        KeepAlive::new()
            .interval(Duration::from_secs(10))
            .text("keep-alive"),
    )
}

/// `GET /api/voice/voices`
/// Returns the curated Kokoro-82M voice catalog, active configured voice, and daemon status.
pub(super) async fn api_voice_voices(
    State(state): State<Arc<AppState>>,
) -> Json<VoiceCatalogResponse> {
    let eff = state.settings.effective();
    let kokoro_reachable = is_kokoro_reachable().await;
    Json(VoiceCatalogResponse {
        agent_id: state.settings.agent_id.clone(),
        selected_voice: eff.tts_voice,
        kokoro_reachable,
        voices: CURATED_KOKORO_VOICES,
    })
}

/// `POST /api/voice/preview`
/// Synthesize a short local preview sample for the requested voice ID.
pub(super) async fn api_voice_preview(
    State(state): State<Arc<AppState>>,
    Json(body): Json<VoicePreviewRequest>,
) -> Result<Json<VoicePreviewResponse>, (StatusCode, String)> {
    state
        .preview_voice(body)
        .await
        .map(Json)
        .map_err(|e| (StatusCode::BAD_REQUEST, e))
}
