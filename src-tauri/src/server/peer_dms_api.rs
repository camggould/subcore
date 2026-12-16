use std::collections::HashMap;
use std::sync::Arc;

use axum::extract::{Path as AxumPath, State};
use axum::http::StatusCode;
use axum::Json;
use chrono::Utc;
use serde::Serialize;

use crate::core::peer_dms::{
    clear_peer_dm_thread, get_peer_dm_thread, list_peer_dm_threads, snapshot_peer_dm_activity,
    PeerDmActiveAgent, PeerDmThreadMeta,
};

use super::hub::AgentHub;
use super::rooms_api::{ordered_agent_entries, participant_chip, ParticipantChip};

type ApiResult = Result<Json<serde_json::Value>, (StatusCode, String)>;

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct PeerDmThreadSummary {
    pub thread_id: String,
    pub agent_ids: [String; 2],
    pub participants: Vec<ParticipantChip>,
    pub message_count: usize,
    pub active_agents: Vec<PeerDmActiveAgent>,
    pub last_message_id: Option<u64>,
    pub last_sender_id: Option<String>,
    pub last_sender_name: Option<String>,
    pub last_snippet: Option<String>,
    pub last_at: Option<String>,
}

fn err_to_http(e: String) -> (StatusCode, String) {
    (if e.contains("not found") { StatusCode::NOT_FOUND } else { StatusCode::BAD_REQUEST }, e)
}

fn summarize_thread(meta: PeerDmThreadMeta, chip_map: &HashMap<&str, &ParticipantChip>) -> PeerDmThreadSummary {
    let participants = meta.agent_ids.iter().map(|id| {
        chip_map.get(id.as_str()).map(|c| (*c).clone()).unwrap_or_else(|| ParticipantChip {
            id: id.clone(), name: id.clone(), accent: "#38bdf8".into(), avatar_url: None,
        })
    }).collect();
    let last_sender_name = meta.last_sender_id.as_deref()
        .and_then(|sid| chip_map.get(sid).map(|c| c.name.clone()))
        .or(meta.last_sender_name);
    let mut active_agents = snapshot_peer_dm_activity(&meta.id);
    for act in &mut active_agents {
        if let Some(chip) = chip_map.get(act.agent_id.as_str()) {
            if !chip.name.trim().is_empty() {
                act.name = chip.name.clone();
            }
            act.accent = chip.accent.clone();
            if chip.avatar_url.is_some() {
                act.avatar_url = chip.avatar_url.clone();
            }
        }
    }
    PeerDmThreadSummary {
        thread_id: meta.id, agent_ids: meta.agent_ids, participants, message_count: meta.message_count,
        active_agents, last_message_id: meta.last_message_id, last_sender_id: meta.last_sender_id,
        last_sender_name, last_snippet: meta.last_snippet, last_at: meta.last_at,
    }
}

pub(super) fn build_peer_dm_summaries(hub: &AgentHub, all_chips: &[ParticipantChip]) -> Vec<PeerDmThreadSummary> {
    let chip_map: HashMap<&str, &ParticipantChip> = all_chips.iter().map(|c| (c.id.as_str(), c)).collect();
    list_peer_dm_threads(&hub.root_data_dir).into_iter().map(|m| summarize_thread(m, &chip_map)).collect()
}

fn current_agent_chips(hub: &AgentHub) -> Vec<ParticipantChip> {
    ordered_agent_entries(hub).iter().map(|(p, s)| participant_chip(p, &crate::load_agent_identity(&s.db))).collect()
}

pub(super) async fn api_peer_dms_list(State(hub): State<Arc<AgentHub>>) -> Json<serde_json::Value> {
    let chips = current_agent_chips(&hub);
    let threads = build_peer_dm_summaries(&hub, &chips);
    Json(serde_json::json!({ "threads": threads, "agents": chips, "server_ts": Utc::now().to_rfc3339() }))
}

pub(super) async fn api_peer_dms_get(
    State(hub): State<Arc<AgentHub>>, AxumPath(thread_id): AxumPath<String>,
) -> ApiResult {
    let (meta, log) = get_peer_dm_thread(&hub.root_data_dir, &thread_id)
        .ok_or_else(|| (StatusCode::NOT_FOUND, format!("Peer DM thread '{thread_id}' not found.")))?;
    let chips = current_agent_chips(&hub);
    let chip_map: HashMap<&str, &ParticipantChip> = chips.iter().map(|c| (c.id.as_str(), c)).collect();
    let summary = summarize_thread(meta, &chip_map);
    Ok(Json(serde_json::json!({
        "thread": summary, "messages": log.messages, "active_agents": summary.active_agents,
    })))
}

pub(super) async fn api_peer_dms_clear(
    State(hub): State<Arc<AgentHub>>, AxumPath(thread_id): AxumPath<String>,
) -> ApiResult {
    clear_peer_dm_thread(&hub.root_data_dir, &thread_id).map_err(err_to_http)?;
    Ok(Json(serde_json::json!({ "ok": true, "thread_id": thread_id })))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::path::PathBuf;
    use std::time::{SystemTime, UNIX_EPOCH};
    use crate::core::peer_dms::append_peer_dm_message;

    #[test]
    fn summarize_thread_enriches_live_participant_metadata() {
        let nanos = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let dir: PathBuf = std::env::temp_dir().join(format!("subcore_peer_dms_api_{nanos}"));
        append_peer_dm_message(&dir, "alpha", "OldAlpha", "#38bdf8", None, "beta", "Beta", "Ping", 0).unwrap();
        let meta = list_peer_dm_threads(&dir).pop().unwrap();
        let chips = vec![
            ParticipantChip { id: "alpha".into(), name: "Alpha Renamed".into(), accent: "#a78bfa".into(), avatar_url: Some("/gallery/a.png".into()) },
            ParticipantChip { id: "beta".into(), name: "Beta".into(), accent: "#34d399".into(), avatar_url: None },
        ];
        let chip_map: HashMap<&str, &ParticipantChip> = chips.iter().map(|c| (c.id.as_str(), c)).collect();
        let summary = summarize_thread(meta, &chip_map);
        assert_eq!((summary.thread_id.as_str(), summary.participants[0].name.as_str(), summary.last_sender_name.as_deref()), ("alpha__beta", "Alpha Renamed", Some("Alpha Renamed")));
        let _ = fs::remove_dir_all(dir);
    }
}
