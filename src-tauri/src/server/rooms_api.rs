use std::collections::HashMap;
use std::sync::atomic::Ordering;
use std::sync::Arc;

use axum::extract::{Path as AxumPath, State};
use axum::http::StatusCode;
use axum::Json;
use chrono::Utc;
use serde::{Deserialize, Serialize};

use crate::config::AgentProfile;
use crate::core::backchannel::{
    snapshot_room_activity, BackchannelAddressMode, BackchannelAgentActivity,
};
use crate::core::rooms::{
    append_room_message, clear_room_messages, create_room, delete_room, get_room_meta, list_rooms,
    load_room_log, toggle_room_reaction, update_room, RoomMeta, RoomPatch, DEFAULT_ROOM_ID,
};
use crate::AppState;

use super::backchannel_api::collect_hub_workspaces;
use super::hub::{resolve_entry_display_name, AgentHub};

type ApiResult = Result<Json<serde_json::Value>, (StatusCode, String)>;

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct ParticipantChip {
    pub id: String,
    pub name: String,
    pub accent: String,
    pub avatar_url: Option<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct DmThreadSummary {
    pub agent_id: String,
    pub is_primary: bool,
    pub name: String,
    pub accent: String,
    pub avatar_url: Option<String>,
    pub tagline: Option<String>,
    pub tts_voice: String,
    pub mood: String,
    pub energy_state: String,
    pub studio_active: bool,
    pub chat_in_flight: bool,
    pub last_message_id: Option<i64>,
    pub last_snippet: Option<String>,
    pub last_role: Option<String>,
    pub last_at: Option<String>,
    pub unseen_stories: usize,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct RoomThreadSummary {
    pub room_id: String,
    pub name: String,
    pub member_ids: Vec<String>,
    pub members: Vec<ParticipantChip>,
    pub auto_reply: bool,
    pub active_agents: Vec<BackchannelAgentActivity>,
    pub last_message_id: Option<u64>,
    pub last_snippet: Option<String>,
    pub last_sender_name: Option<String>,
    pub last_at: Option<String>,
}

#[derive(Deserialize)]
pub(super) struct CreateRoomPayload {
    name: String,
    #[serde(default)] member_ids: Vec<String>,
}

#[derive(Deserialize, Default)]
pub(super) struct UpdateRoomPayload {
    #[serde(default)] name: Option<String>,
    #[serde(default)] member_ids: Option<Vec<String>>,
    #[serde(default)] auto_reply: Option<bool>,
    #[serde(default)] archived: Option<bool>,
}

#[derive(Deserialize)]
pub(super) struct RoomSendPayload {
    pub(super) text: String,
    #[serde(default)] pub(super) reply_to: Option<u64>,
}

#[derive(Deserialize)]
pub(super) struct RoomImagePayload {
    pub(super) image_base64: String,
    #[serde(default)] pub(super) mime_type: Option<String>,
    #[serde(default)] pub(super) caption: Option<String>,
    #[serde(default)] pub(super) reply_to: Option<u64>,
}

#[derive(Deserialize)]
pub(super) struct RoomReactPayload {
    pub(super) message_id: u64,
    pub(super) emoji: String,
}

#[derive(Deserialize, Default)]
pub(super) struct RoomSparkPayload {
    #[serde(default)] pub(super) agent_id: Option<String>,
}

fn err_to_http(e: String) -> (StatusCode, String) {
    let code = if e.contains("not found") { StatusCode::NOT_FOUND } else { StatusCode::BAD_REQUEST };
    (code, e)
}

fn snippet_preview(raw: &str) -> String {
    crate::core::chat_elements::summarize_message_for_preview(raw, 120).snippet
}

fn sort_dm_summaries(dms: &mut [DmThreadSummary]) {
    dms.sort_by(|a, b| {
        b.last_at.as_deref().cmp(&a.last_at.as_deref())
            .then_with(|| a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase()))
            .then_with(|| a.agent_id.cmp(&b.agent_id))
    });
}

fn sort_room_summaries(rooms: &mut [RoomThreadSummary]) {
    rooms.sort_by(|a, b| {
        b.last_at.as_deref().cmp(&a.last_at.as_deref())
            .then_with(|| (b.room_id == DEFAULT_ROOM_ID).cmp(&(a.room_id == DEFAULT_ROOM_ID)))
            .then_with(|| a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase()))
            .then_with(|| a.room_id.cmp(&b.room_id))
    });
}

pub(super) fn ordered_agent_entries(hub: &AgentHub) -> Vec<(AgentProfile, Arc<AppState>)> {
    let order = hub.order.read().map(|g| g.clone()).unwrap_or_default();
    hub.entries
        .read()
        .map(|map| order.iter().filter_map(|id| map.get(id).map(|e| (e.profile.clone(), Arc::clone(&e.state)))).collect())
        .unwrap_or_default()
}

pub(super) fn participant_chip(prof: &AgentProfile, ident: &crate::AgentIdentity) -> ParticipantChip {
    let name = if ident.name.trim().is_empty() { prof.name.clone() } else { ident.name.clone() };
    ParticipantChip { id: prof.id.clone(), name, accent: prof.accent.clone(), avatar_url: ident.avatar_url.clone() }
}

fn enrich_room_activity(
    mut active: Vec<BackchannelAgentActivity>,
    chip_map: &HashMap<&str, &ParticipantChip>,
) -> Vec<BackchannelAgentActivity> {
    for item in &mut active {
        if let Some(chip) = chip_map.get(item.agent_id.as_str()) {
            if !chip.name.trim().is_empty() {
                item.name = chip.name.clone();
            }
            item.accent = chip.accent.clone();
            if chip.avatar_url.is_some() {
                item.avatar_url = chip.avatar_url.clone();
            }
        }
    }
    active
}

fn build_room_summaries(hub: &AgentHub, all_chips: &[ParticipantChip]) -> Vec<RoomThreadSummary> {
    let chip_map: HashMap<&str, &ParticipantChip> = all_chips.iter().map(|c| (c.id.as_str(), c)).collect();
    let mut rooms: Vec<RoomThreadSummary> = list_rooms(&hub.root_data_dir)
        .into_iter()
        .map(|meta| {
            let log = load_room_log(&hub.root_data_dir, &meta.id);
            let last = log.messages.last();
            let members = all_chips.iter().filter(|c| meta.includes_agent(&c.id)).cloned().collect();
            let last_sender_name = last.map(|m| {
                if m.sender_id == "user" {
                    m.sender_name.clone()
                } else {
                    chip_map
                        .get(m.sender_id.as_str())
                        .map(|c| c.name.clone())
                        .unwrap_or_else(|| m.sender_name.clone())
                }
            });
            RoomThreadSummary {
                room_id: meta.id.clone(),
                name: meta.name,
                member_ids: meta.member_ids,
                members,
                auto_reply: meta.auto_reply,
                active_agents: enrich_room_activity(snapshot_room_activity(&meta.id), &chip_map),
                last_message_id: last.map(|m| m.id),
                last_snippet: last.map(|m| snippet_preview(&m.content)),
                last_sender_name,
                last_at: last.map(|m| m.timestamp.clone()),
            }
        })
        .collect();
    sort_room_summaries(&mut rooms);
    rooms
}

pub(super) async fn api_inbox(State(hub): State<Arc<AgentHub>>) -> Json<serde_json::Value> {
    let now = Utc::now();
    let entries = ordered_agent_entries(&hub);
    let (mut dms, mut chips) = (Vec::with_capacity(entries.len()), Vec::with_capacity(entries.len()));

    for (prof, st) in entries {
        let ident = crate::load_agent_identity(&st.db);
        let chip = participant_chip(&prof, &ident);
        let insula = st.insula.lock().await.snapshot(now);
        let studio_active = st.studio_status.lock().await.active;
        let chat_in_flight = st.chat_in_flight.load(Ordering::SeqCst);
        let last = st.db.get_recent_messages(1).ok().and_then(|mut v| v.pop());
        let unseen_stories = st.db.stories_snapshot(now).unseen_count;

        dms.push(DmThreadSummary {
            agent_id: prof.id,
            is_primary: prof.is_primary,
            name: chip.name.clone(),
            accent: prof.accent,
            avatar_url: chip.avatar_url.clone(),
            tagline: prof.tagline.or(ident.tagline),
            tts_voice: st.settings.effective().tts_voice,
            mood: insula.felt_texture,
            energy_state: insula.energy_state,
            studio_active,
            chat_in_flight,
            last_message_id: last.as_ref().and_then(|m| m.id),
            last_snippet: last.as_ref().map(|m| snippet_preview(&m.content)),
            last_role: last.as_ref().map(|m| m.role.clone()),
            last_at: last.as_ref().map(|m| m.timestamp.to_rfc3339()),
            unseen_stories,
        });
        chips.push(chip);
    }
    sort_dm_summaries(&mut dms);
    let rooms = build_room_summaries(&hub, &chips);
    let peer_dms = super::peer_dms_api::build_peer_dm_summaries(&hub, &chips);
    Json(serde_json::json!({
        "dms": dms,
        "rooms": rooms,
        "peer_dms": peer_dms,
        "server_ts": now.to_rfc3339(),
    }))
}

pub(super) async fn api_rooms_list(State(hub): State<Arc<AgentHub>>) -> Json<serde_json::Value> {
    let chips: Vec<ParticipantChip> = ordered_agent_entries(&hub)
        .iter()
        .map(|(p, s)| participant_chip(p, &crate::load_agent_identity(&s.db)))
        .collect();
    Json(serde_json::json!({ "rooms": build_room_summaries(&hub, &chips) }))
}

pub(super) async fn api_rooms_create(
    State(hub): State<Arc<AgentHub>>, Json(body): Json<CreateRoomPayload>,
) -> ApiResult {
    let room = create_room(&hub.root_data_dir, &body.name, body.member_ids).map_err(err_to_http)?;
    Ok(Json(serde_json::json!({ "ok": true, "room": room })))
}

pub(super) async fn api_rooms_update(
    State(hub): State<Arc<AgentHub>>, AxumPath(room_id): AxumPath<String>, Json(body): Json<UpdateRoomPayload>,
) -> ApiResult {
    let patch = RoomPatch { name: body.name, member_ids: body.member_ids, auto_reply: body.auto_reply, archived: body.archived };
    let room = update_room(&hub.root_data_dir, &room_id, patch).map_err(err_to_http)?;
    Ok(Json(serde_json::json!({ "ok": true, "room": room })))
}

pub(super) async fn api_rooms_delete(
    State(hub): State<Arc<AgentHub>>, AxumPath(room_id): AxumPath<String>,
) -> ApiResult {
    delete_room(&hub.root_data_dir, &room_id).map_err(err_to_http)?;
    Ok(Json(serde_json::json!({ "ok": true, "deleted": room_id })))
}

pub(super) async fn api_rooms_clear(
    State(hub): State<Arc<AgentHub>>, AxumPath(room_id): AxumPath<String>,
) -> ApiResult {
    clear_room_messages(&hub.root_data_dir, &room_id).map_err(err_to_http)?;
    Ok(Json(serde_json::json!({ "ok": true, "cleared": room_id })))
}

pub(super) async fn build_room_detail_json(hub: &AgentHub, room: &RoomMeta) -> serde_json::Value {
    let log = load_room_log(&hub.root_data_dir, &room.id);
    let mut participants = Vec::new();
    let mut room_chips = Vec::new();
    let mut live_studio_work = crate::core::backchannel_tasks::snapshot_live_studio_work();
    for (profile, state) in ordered_agent_entries(hub) {
        if !room.includes_agent(&profile.id) { continue; }
        let ident = crate::load_agent_identity(&state.db);
        let chip = participant_chip(&profile, &ident);
        let display_name = chip.name.clone();
        let studio = state.studio_status.lock().await.clone();
        if studio.active {
            super::backchannel_tasks_api::merge_studio_loop_into_live_work(
                &mut live_studio_work,
                &profile.id,
                &display_name,
                &studio,
            );
        }
        participants.push(serde_json::json!({
            "id": profile.id,
            "name": display_name,
            "tagline": profile.tagline.or(ident.tagline),
            "accent": profile.accent,
            "avatar_url": ident.avatar_url,
            "studio": studio,
        }));
        room_chips.push(chip);
    }
    let chip_map: HashMap<&str, &ParticipantChip> =
        room_chips.iter().map(|c| (c.id.as_str(), c)).collect();
    serde_json::json!({
        "room": room,
        "auto_reply": room.auto_reply,
        "messages": log.messages,
        "participants": participants,
        "workspaces": collect_hub_workspaces(hub).await,
        "active_agents": enrich_room_activity(snapshot_room_activity(&room.id), &chip_map),
        "tasks": crate::core::backchannel_tasks::list_task_views_for_room_with_work(
            &hub.root_data_dir,
            &room.id,
            &live_studio_work,
            chrono::Utc::now(),
        ),
    })
}

pub(super) async fn api_rooms_get(
    State(hub): State<Arc<AgentHub>>, AxumPath(room_id): AxumPath<String>,
) -> ApiResult {
    let room = get_room_meta(&hub.root_data_dir, &room_id)
        .ok_or_else(|| (StatusCode::NOT_FOUND, format!("Room '{room_id}' not found.")))?;
    Ok(Json(build_room_detail_json(&hub, &room).await))
}

pub(super) fn send_room_message_inner(
    hub: &AgentHub, room_id: &str, body: &RoomSendPayload,
) -> Result<serde_json::Value, (StatusCode, String)> {
    let user_name = hub.primary_state.settings.effective_user_name();
    let msg = append_room_message(
        &hub.root_data_dir, room_id, "user", &user_name, "#e4e4e7", None, &body.text, body.reply_to,
    )
    .map_err(err_to_http)?;
    Ok(serde_json::json!({ "ok": true, "room_id": room_id, "message": msg }))
}

pub(super) async fn api_rooms_send(
    State(hub): State<Arc<AgentHub>>, AxumPath(room_id): AxumPath<String>, Json(body): Json<RoomSendPayload>,
) -> ApiResult {
    Ok(Json(send_room_message_inner(&hub, &room_id, &body)?))
}

pub(super) fn send_room_image_inner(
    hub: &AgentHub, room_id: &str, body: RoomImagePayload,
) -> Result<serde_json::Value, (StatusCode, String)> {
    if get_room_meta(&hub.root_data_dir, room_id).is_none() {
        return Err((StatusCode::NOT_FOUND, format!("Room '{room_id}' not found.")));
    }
    let combined = super::world_api::save_base64_gallery_image(
        &hub.primary_state.settings.gallery_dir,
        "bc",
        &body.image_base64,
        body.mime_type.as_deref(),
        body.caption,
    )?;
    let user_name = hub.primary_state.settings.effective_user_name();
    let msg = append_room_message(
        &hub.root_data_dir, room_id, "user", &user_name, "#e4e4e7", None, &combined, body.reply_to,
    )
    .map_err(err_to_http)?;
    Ok(serde_json::json!({ "ok": true, "room_id": room_id, "message": msg }))
}

pub(super) async fn api_rooms_image(
    State(hub): State<Arc<AgentHub>>, AxumPath(room_id): AxumPath<String>, Json(body): Json<RoomImagePayload>,
) -> ApiResult {
    Ok(Json(send_room_image_inner(&hub, &room_id, body)?))
}

pub(super) fn react_room_message_inner(
    hub: &AgentHub, room_id: &str, body: &RoomReactPayload,
) -> Result<serde_json::Value, (StatusCode, String)> {
    let actor = hub.primary_state.settings.effective_user_name();
    let reactions = toggle_room_reaction(&hub.root_data_dir, room_id, body.message_id, &body.emoji, &actor)
        .map_err(err_to_http)?;
    Ok(serde_json::json!({ "ok": true, "room_id": room_id, "message_id": body.message_id, "reactions": reactions }))
}

pub(super) async fn api_rooms_react(
    State(hub): State<Arc<AgentHub>>, AxumPath(room_id): AxumPath<String>, Json(body): Json<RoomReactPayload>,
) -> ApiResult {
    Ok(Json(react_room_message_inner(&hub, &room_id, &body)?))
}

pub(super) async fn spark_room_inner(
    hub: &AgentHub, room_id: &str, body: RoomSparkPayload,
) -> Result<serde_json::Value, (StatusCode, String)> {
    let room = get_room_meta(&hub.root_data_dir, room_id)
        .ok_or_else(|| (StatusCode::NOT_FOUND, format!("Room '{room_id}' not found.")))?;
    let log = load_room_log(&hub.root_data_dir, &room.id);
    let last_sender = log.messages.last().map(|m| m.sender_id.as_str()).unwrap_or("");
    let members: Vec<(AgentProfile, Arc<AppState>)> = ordered_agent_entries(hub)
        .into_iter().filter(|(p, _)| room.includes_agent(&p.id)).collect();

    let picked = if let Some(req_id) = body.agent_id.as_deref() {
        members.iter().find(|(p, _)| p.id == req_id).cloned()
    } else {
        members.iter().find(|(p, _)| p.id.as_str() != last_sender).or_else(|| members.first()).cloned()
    };
    let Some((prof, st)) = picked else {
        return Err((StatusCode::BAD_REQUEST, "No eligible agents available in this room.".to_string()));
    };
    let ident = crate::load_agent_identity(&st.db);
    let self_display_name = resolve_entry_display_name(&prof, &st);
    let peers_line = members
        .iter()
        .filter(|(p, _)| p.id != prof.id)
        .map(|(p, s)| resolve_entry_display_name(p, s))
        .collect::<Vec<_>>()
        .join(", ");
    let peers_str = if peers_line.is_empty() { "none yet".to_string() } else { peers_line };

    let Some(text) = st
        .compose_room_reply(&room.id, &peers_str, &log.messages, BackchannelAddressMode::AutonomousImpulse, &[])
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?
    else {
        return Ok(serde_json::json!({ "ok": true, "room_id": room.id, "message": null }));
    };
    let msg = append_room_message(
        &hub.root_data_dir, &room.id, &prof.id, &self_display_name, &prof.accent, ident.avatar_url.clone(), &text, None,
    )
    .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?;
    Ok(serde_json::json!({ "ok": true, "room_id": room.id, "message": msg }))
}

pub(super) async fn api_rooms_spark(
    State(hub): State<Arc<AgentHub>>, AxumPath(room_id): AxumPath<String>, Json(body): Json<RoomSparkPayload>,
) -> ApiResult {
    Ok(Json(spark_room_inner(&hub, &room_id, body).await?))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dm(id: &str, name: &str, last_at: Option<&str>) -> DmThreadSummary {
        DmThreadSummary {
            agent_id: id.into(), is_primary: id == "primary", name: name.into(), accent: "#38bdf8".into(), avatar_url: None,
            tagline: None, tts_voice: crate::core::voice_stream::DEFAULT_TTS_VOICE.into(), mood: "calm".into(), energy_state: "charged".into(), studio_active: false,
            chat_in_flight: false, last_message_id: last_at.map(|_| 1), last_snippet: None,
            last_role: None, last_at: last_at.map(str::to_string), unseen_stories: 0,
        }
    }

    fn room(id: &str, name: &str, last_at: Option<&str>) -> RoomThreadSummary {
        RoomThreadSummary {
            room_id: id.into(), name: name.into(), member_ids: vec![], members: vec![], auto_reply: true,
            active_agents: vec![], last_message_id: last_at.map(|_| 1), last_snippet: None,
            last_sender_name: None, last_at: last_at.map(str::to_string),
        }
    }

    #[test]
    fn inbox_sorts_dms_and_rooms_by_recency_with_stable_tiebreakers() {
        let mut dms = vec![
            dm("c", "Zed", None),
            dm("a", "Alpha", Some("2026-01-01T10:00:00Z")),
            dm("b", "Beta", Some("2026-01-02T12:00:00Z")),
            dm("d", "Aaron", None),
        ];
        sort_dm_summaries(&mut dms);
        assert_eq!(dms.iter().map(|d| d.agent_id.as_str()).collect::<Vec<_>>(), vec!["b", "a", "d", "c"]);

        let mut rooms = vec![
            room("design", "Design", None),
            room(DEFAULT_ROOM_ID, "General", None),
            room("lab", "Lab", Some("2026-01-03T08:00:00Z")),
        ];
        sort_room_summaries(&mut rooms);
        assert_eq!(rooms.iter().map(|r| r.room_id.as_str()).collect::<Vec<_>>(), vec!["lab", DEFAULT_ROOM_ID, "design"]);
    }

    #[test]
    fn snippet_preview_cleans_images_and_peer_dm_headers() {
        assert_eq!(snippet_preview("[[image:/gallery/bc-1.jpg]]"), "Photo");
        assert_eq!(snippet_preview("[[image:/gallery/bc-1.jpg]]\nCheck this frame"), "Check this frame");
        assert_eq!(snippet_preview("[[peer_dm:{\"direction\":\"in\"}]]\nhey quick question"), "hey quick question");
    }

    #[test]
    fn enrich_room_activity_replaces_stale_or_internal_names_with_live_chip_names() {
        let chip = ParticipantChip {
            id: "legacy_slug".into(),
            name: "Nova".into(),
            accent: "#34d399".into(),
            avatar_url: Some("/gallery/nova.png".into()),
        };
        let mut chip_map = HashMap::new();
        chip_map.insert(chip.id.as_str(), &chip);
        let active = vec![BackchannelAgentActivity {
            agent_id: "legacy_slug".into(),
            name: "OldSlugName".into(),
            accent: "#38bdf8".into(),
            avatar_url: None,
            kind: "thinking".into(),
            label: "Thinking…".into(),
            steps: vec![],
            started_at_ms: 1,
            updated_at_ms: 2,
        }];
        let enriched = enrich_room_activity(active, &chip_map);
        assert_eq!(enriched[0].name, "Nova");
        assert_eq!(enriched[0].accent, "#34d399");
        assert_eq!(enriched[0].avatar_url.as_deref(), Some("/gallery/nova.png"));
    }
}
