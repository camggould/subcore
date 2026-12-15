use std::convert::Infallible;
use std::sync::Arc;
use std::time::Duration;

use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::Json;
use serde::Deserialize;
use tokio_stream::wrappers::BroadcastStream;
use tokio_stream::StreamExt;

use crate::sensors::speech_stt::{SttAvailability, SttStartResult};
use crate::server::AgentHub;

#[derive(Debug, Deserialize, Default)]
pub(super) struct SttLocaleBody {
    pub locale: Option<String>,
}

#[derive(Debug, Deserialize, Default)]
pub(super) struct SttStopBody {
    pub session_id: Option<u64>,
    pub immediate: Option<bool>,
}

pub(super) async fn api_stt_status(
    State(hub): State<Arc<AgentHub>>,
    Query(q): Query<SttLocaleBody>,
) -> Json<SttAvailability> {
    Json(hub.stt.availability(q.locale.as_deref()))
}

pub(super) async fn api_stt_start(
    State(hub): State<Arc<AgentHub>>,
    body: Option<Json<SttLocaleBody>>,
) -> Result<Json<SttStartResult>, (StatusCode, String)> {
    let locale = body.and_then(|Json(b)| b.locale);
    hub.stt.start(locale.as_deref()).map(Json).map_err(|e| (StatusCode::BAD_REQUEST, e))
}

pub(super) async fn api_stt_stop(
    State(hub): State<Arc<AgentHub>>,
    body: Option<Json<SttStopBody>>,
) -> StatusCode {
    let (sid, immediate) = body.map_or((None, false), |Json(b)| (b.session_id, b.immediate.unwrap_or(false)));
    hub.stt.stop(sid, immediate);
    StatusCode::NO_CONTENT
}

pub(super) async fn api_stt_stream(
    State(hub): State<Arc<AgentHub>>,
) -> Sse<impl tokio_stream::Stream<Item = Result<Event, Infallible>>> {
    let stream = BroadcastStream::new(hub.stt.subscribe()).filter_map(|item| {
        item.ok().map(|ev| Ok(Event::default().data(serde_json::to_string(&ev).unwrap_or_else(|_| "{}".into()))))
    });
    Sse::new(stream).keep_alive(KeepAlive::new().interval(Duration::from_secs(15)).text("keep-alive"))
}
