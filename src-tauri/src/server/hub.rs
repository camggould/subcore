use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, RwLock};
use std::time::Duration;

use axum::body::Body;
use axum::extract::{Path as AxumPath, Query, Request, State};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::{Json, Router};
use serde::Deserialize;
use tower::ServiceExt;
use tracing::{info, warn};

use crate::AppState;
use super::build_companion_router;

pub(super) struct AgentRuntimeEntry {
    pub(super) profile: crate::config::AgentProfile,
    pub(super) state: Arc<AppState>,
    pub(super) router: Router,
}

/// Multi-agent host coordinator: manages isolated `AppState` + `Router` instances for every
/// registered agent while sharing a single lightweight HTTP/Tauri server.
pub struct AgentHub {
    pub(super) root_data_dir: PathBuf,
    pub(super) primary_state: Arc<AppState>,
    pub(super) entries: RwLock<HashMap<String, AgentRuntimeEntry>>,
    pub(super) order: RwLock<Vec<String>>,
    pub(super) active_id: RwLock<String>,
}

impl AgentHub {
    pub fn boot(primary_state: Arc<AppState>) -> Self {
        let root_data_dir = primary_state
            .settings
            .config_path
            .parent()
            .map(PathBuf::from)
            .unwrap_or_else(crate::config::default_data_dir);
        let primary_ident = crate::load_agent_identity(&primary_state.db);
        let reg = crate::config::load_agent_registry(
            &root_data_dir,
            &primary_ident.name,
            primary_ident.tagline.as_deref(),
        );

        let mut entries = HashMap::new();
        let mut order = Vec::new();
        for profile in &reg.agents {
            if profile.is_primary || profile.id == "primary" {
                let router = build_companion_router(Arc::clone(&primary_state));
                entries.insert(
                    profile.id.clone(),
                    AgentRuntimeEntry {
                        profile: profile.clone(),
                        state: Arc::clone(&primary_state),
                        router,
                    },
                );
                order.push(profile.id.clone());
            } else {
                let dir = crate::config::agent_data_dir(&root_data_dir, profile);
                let agent_settings =
                    crate::config::Settings::for_agent_dir(&primary_state.settings, profile, &dir);
                match AppState::new(agent_settings) {
                    Ok(st) => {
                        let arc_st = Arc::new(st);
                        let router = build_companion_router(Arc::clone(&arc_st));
                        entries.insert(
                            profile.id.clone(),
                            AgentRuntimeEntry {
                                profile: profile.clone(),
                                state: arc_st,
                                router,
                            },
                        );
                        order.push(profile.id.clone());
                    }
                    Err(e) => {
                        warn!("Failed to boot secondary agent '{}': {e}", profile.id);
                    }
                }
            }
        }
        let active_id = if entries.contains_key(&reg.active_id) {
            reg.active_id.clone()
        } else {
            "primary".to_string()
        };
        let hub = Self {
            root_data_dir,
            primary_state,
            entries: RwLock::new(entries),
            order: RwLock::new(order),
            active_id: RwLock::new(active_id),
        };
        let _ = hub.persist_registry();
        hub
    }

    pub fn spawn_all_background_loops(self: &Arc<Self>) {
        let states: Vec<(bool, Arc<AppState>)> = self
            .entries
            .read()
            .map(|m| {
                m.values()
                    .map(|e| (e.profile.is_primary, Arc::clone(&e.state)))
                    .collect()
            })
            .unwrap_or_default();
        for (is_primary, st) in states {
            let host = if is_primary {
                None
            } else {
                Some(Arc::clone(&self.primary_state))
            };
            crate::spawn_agent_background_loops(st, host);
        }
        Self::spawn_backchannel_relay(Arc::clone(self));
        Self::spawn_autonomous_backchannel_impulses(Arc::clone(self));
        Self::spawn_peer_dm_relay(Arc::clone(self));
        Self::spawn_rebuild_listener(Arc::clone(self));
        Self::spawn_ios_deploy_listener(Arc::clone(self));
        Self::spawn_post_restart_recovery(Arc::clone(self));
    }

    /// Lightweight pure-Rust background impulse loop (~0 mW idle): periodically checks whether
    /// any agent has strong internal energy/curiosity/social drive and wants to initiate a thought
    /// in the shared Backchannel room on its own. Strictly rate-limited and defaults to QUIET.
    fn spawn_autonomous_backchannel_impulses(hub: Arc<Self>) {
        tokio::spawn(async move {
            let mut cooldown_until: HashMap<String, chrono::DateTime<chrono::Utc>> = HashMap::new();
            // Wait 8 minutes after boot so startup stays quiet and calm
            tokio::time::sleep(Duration::from_secs(480)).await;
            let mut ticker = tokio::time::interval(Duration::from_secs(360));
            loop {
                ticker.tick().await;
                let bc = crate::core::backchannel::load_backchannel(&hub.root_data_dir);
                if !bc.auto_reply {
                    continue;
                }
                let order = hub.order.read().map(|g| g.clone()).unwrap_or_default();
                if order.len() < 2 {
                    continue;
                }
                let now = chrono::Utc::now();
                // Don't interrupt an active room: require >= 25 min of room quiet before an autonomous drop-in
                if let Some(last) = bc.messages.last() {
                    if let Ok(ts) = chrono::DateTime::parse_from_rfc3339(&last.timestamp) {
                        if (now - ts.with_timezone(&chrono::Utc)).num_minutes() < 25 {
                            continue;
                        }
                    }
                }
                let candidates: Vec<(crate::config::AgentProfile, Arc<AppState>)> = hub
                    .entries
                    .read()
                    .map(|map| {
                        order
                            .iter()
                            .filter_map(|id| map.get(id).map(|e| (e.profile.clone(), Arc::clone(&e.state))))
                            .collect()
                    })
                    .unwrap_or_default();

                // Pick the single agent with the highest live internal impulse (energy + drive),
                // respecting per-agent cooldowns (45m after a post, brief 10m after a QUIET decline).
                let mut best: Option<(f64, crate::config::AgentProfile, Arc<AppState>)> = None;
                for (prof, st) in candidates {
                    if let Some(until) = cooldown_until.get(&prof.id) {
                        if now < *until {
                            continue;
                        }
                    }
                    let ins = st.insula.lock().await.snapshot(now);
                    if ins.energy < 0.45 {
                        continue;
                    }
                    let impulse = ins.energy * 0.40
                        + ins.curiosity_debt * 0.25
                        + ins.creative_itch * 0.25
                        + (1.0 - ins.social_saturation) * 0.20;
                    if impulse < 0.58 {
                        continue;
                    }
                    if best.as_ref().is_none_or(|(b, _, _)| impulse > *b) {
                        best = Some((impulse, prof, st));
                    }
                }
                let Some((_score, prof, st)) = best else {
                    continue;
                };
                let all_names: Vec<String> = hub
                    .entries
                    .read()
                    .map(|map| {
                        order
                            .iter()
                            .filter_map(|id| map.get(id).map(|e| crate::load_agent_identity(&e.state.db).name))
                            .collect()
                    })
                    .unwrap_or_default();
                let ident = crate::load_agent_identity(&st.db);
                let peers_line = all_names
                    .iter()
                    .filter(|n| **n != ident.name)
                    .cloned()
                    .collect::<Vec<_>>()
                    .join(", ");
                let peers_str = if peers_line.is_empty() {
                    "none yet".to_string()
                } else {
                    peers_line
                };
                match st
                    .compose_backchannel_reply(
                        &peers_str,
                        &bc.messages,
                        crate::core::backchannel::BackchannelAddressMode::AutonomousImpulse,
                        &[],
                    )
                    .await
                {
                    Ok(Some(text)) => {
                        if crate::core::backchannel::append_backchannel_message(
                            &hub.root_data_dir,
                            &prof.id,
                            &ident.name,
                            &prof.accent,
                            ident.avatar_url.clone(),
                            &text,
                            None,
                        )
                        .is_ok()
                        {
                            cooldown_until.insert(
                                prof.id.clone(),
                                crate::core::backchannel::autonomous_impulse_cooldown_until(now, true),
                            );
                            info!("Autonomous Backchannel impulse posted by '{}'", ident.name);
                        }
                    }
                    Ok(None) => {
                        cooldown_until.insert(
                            prof.id.clone(),
                            crate::core::backchannel::autonomous_impulse_cooldown_until(now, false),
                        );
                    }
                    Err(err) => warn!("Autonomous Backchannel impulse failed for '{}': {err}", prof.id),
                }
            }
        });
    }

    /// Live event-driven relay for direct 1-on-1 agent-to-agent messages (`<dm to="Name">...</dm>`
    /// or `POST /api/agents/dm`), delivering rich presence cards directly into both dedicated chats.
    fn spawn_peer_dm_relay(hub: Arc<Self>) {
        let mut rx = crate::core::backchannel::peer_dm_bus().subscribe();
        tokio::spawn(async move {
            while let Ok(ev) = rx.recv().await {
                let hub_bg = Arc::clone(&hub);
                tokio::spawn(async move {
                    if let Err(err) = hub_bg.deliver_peer_dm(ev).await {
                        warn!("Peer DM delivery skipped: {err}");
                    }
                });
            }
        });
    }

    fn resolve_agent_by_query(&self, query: &str, exclude_id: &str) -> Option<(crate::config::AgentProfile, Arc<AppState>)> {
        let q = query.trim().trim_start_matches('@').to_ascii_lowercase();
        if q.is_empty() {
            return None;
        }
        let order = self.order.read().map(|g| g.clone()).unwrap_or_default();
        let map = self.entries.read().ok()?;
        for id in &order {
            if id == exclude_id {
                continue;
            }
            if let Some(entry) = map.get(id) {
                let ident_name = crate::load_agent_identity(&entry.state.db).name;
                if id.eq_ignore_ascii_case(&q)
                    || entry.profile.name.eq_ignore_ascii_case(&q)
                    || ident_name.eq_ignore_ascii_case(&q)
                {
                    return Some((entry.profile.clone(), Arc::clone(&entry.state)));
                }
            }
        }
        // Prefix fallback
        for id in &order {
            if id == exclude_id {
                continue;
            }
            if let Some(entry) = map.get(id) {
                let ident_name = crate::load_agent_identity(&entry.state.db)
                    .name
                    .to_ascii_lowercase();
                if ident_name.starts_with(&q) || id.to_ascii_lowercase().starts_with(&q) {
                    return Some((entry.profile.clone(), Arc::clone(&entry.state)));
                }
            }
        }
        None
    }

    async fn deliver_peer_dm(
        self: &Arc<Self>,
        ev: crate::core::backchannel::PeerDmEvent,
    ) -> Result<serde_json::Value, String> {
        let clean_body = ev.content.trim();
        if clean_body.is_empty() {
            return Err("DM content is empty".to_string());
        }
        let Some((target_prof, target_state)) = self.resolve_agent_by_query(&ev.to_query, &ev.from_id) else {
            return Err(format!("peer agent '{}' not found", ev.to_query));
        };
        let target_ident = crate::load_agent_identity(&target_state.db);
        let sender_state = self
            .entries
            .read()
            .ok()
            .and_then(|m| m.get(&ev.from_id).map(|e| Arc::clone(&e.state)));

        // 1. Record outgoing DM card in sender's dedicated chat so the human sees it there too
        if let Some(ref s_st) = sender_state {
            let out_content = crate::core::backchannel::format_peer_dm_chat_content(
                "out",
                &target_prof.id,
                &target_ident.name,
                &target_prof.accent,
                target_ident.avatar_url.as_deref(),
                clean_body,
            );
            let _ = s_st.db.insert_chat_message("assistant", &out_content, Some("peer_dm"), true);
            let _ = s_st
                .emit_activation(
                    "chat_sync",
                    0.9,
                    0.1,
                    format!("DM sent to {}", target_ident.name),
                    clean_body.chars().take(90).collect::<String>(),
                )
                .await;
        }

        // 2. Deliver incoming DM card directly into recipient's dedicated chat with live presence
        let in_content = crate::core::backchannel::format_peer_dm_chat_content(
            "in",
            &ev.from_id,
            &ev.from_name,
            &ev.from_accent,
            ev.from_avatar_url.as_deref(),
            clean_body,
        );
        let _ = target_state
            .db
            .insert_chat_message("assistant", &in_content, Some("peer_dm"), true);
        let _ = target_state
            .emit_activation(
                "chat_sync",
                0.95,
                0.15,
                format!("Direct message from {}", ev.from_name),
                clean_body.chars().take(90).collect::<String>(),
            )
            .await;

        // 3. Let the recipient reply directly back freely until either agent naturally chooses
        //    QUIET/closure (only guard against runaway identical-text echoes or extreme bugs).
        let is_echo_loop = ev.hop >= 6 && clean_body.len() < 120 && {
            target_state
                .db
                .get_recent_messages(4)
                .ok()
                .map(|recent| {
                    recent
                        .iter()
                        .filter(|m| m.content.contains(clean_body))
                        .count()
                        >= 3
                })
                .unwrap_or(false)
        };
        if ev.hop < 200 && !is_echo_loop {
            let recv_prof = target_prof.clone();
            let recv_state = Arc::clone(&target_state);
            let recv_ident = target_ident.clone();
            let incoming = ev.clone();
            tokio::spawn(async move {
                tokio::time::sleep(Duration::from_millis(1200)).await;
                match recv_state.compose_peer_dm_reply(&incoming).await {
                    Ok(Some(reply_text)) => {
                        let next_ev = crate::core::backchannel::PeerDmEvent {
                            from_id: recv_prof.id.clone(),
                            from_name: recv_ident.name.clone(),
                            from_accent: recv_prof.accent.clone(),
                            from_avatar_url: recv_ident.avatar_url.clone(),
                            to_query: incoming.from_id.clone(),
                            content: reply_text,
                            hop: incoming.hop + 1,
                        };
                        let _ = crate::core::backchannel::peer_dm_bus().send(next_ev);
                    }
                    Ok(None) => {}
                    Err(err) => warn!("Peer DM reply failed for '{}': {err}", recv_prof.id),
                }
            });
        }

        Ok(serde_json::json!({
            "ok": true,
            "from_id": ev.from_id,
            "to_id": target_prof.id,
            "to_name": target_ident.name,
            "hop": ev.hop,
        }))
    }

    fn spawn_backchannel_relay(hub: Arc<Self>) {
        let mut rx = crate::core::rooms::room_bus().subscribe();
        let (queue_tx, mut queue_rx) =
            tokio::sync::mpsc::unbounded_channel::<crate::core::rooms::RoomEvent>();

        // Forward room broadcast events into an ordered worker queue so concurrent agent turns
        // across rooms are never silently dropped while another agent is still thinking.
        tokio::spawn(async move {
            while let Ok(ev) = rx.recv().await {
                let _ = queue_tx.send(ev);
            }
        });

        tokio::spawn(async move {
            let mut deferred = std::collections::VecDeque::new();
            loop {
                let mut trigger_ev = match deferred.pop_front() {
                    Some(ev) => ev,
                    None => match queue_rx.recv().await {
                        Some(ev) => ev,
                        None => break,
                    },
                };
                // Coalesce burst arrivals within the same room while preserving human priority
                // and deferring events for other rooms.
                while let Ok(newer) = queue_rx.try_recv() {
                    if newer.room_id != trigger_ev.room_id {
                        deferred.push_back(newer);
                        continue;
                    }
                    if trigger_ev.message.sender_id == "user" && newer.message.sender_id != "user" {
                        continue;
                    }
                    trigger_ev = newer;
                }

                let Some(room) =
                    crate::core::rooms::get_room_meta(&hub.root_data_dir, &trigger_ev.room_id)
                else {
                    continue;
                };
                if !room.auto_reply && trigger_ev.message.sender_id != "user" {
                    continue;
                }

                // Guard against exact duplicate echo loops within the room.
                if trigger_ev.message.sender_id != "user" {
                    let log =
                        crate::core::rooms::load_room_log(&hub.root_data_dir, &trigger_ev.room_id);
                    let norm = trigger_ev.message.content.trim().to_ascii_lowercase();
                    let repeated_exact = log
                        .messages
                        .iter()
                        .rev()
                        .take(8)
                        .filter(|m| {
                            m.sender_id != "user" && m.content.trim().to_ascii_lowercase() == norm
                        })
                        .count();
                    if repeated_exact >= 3 {
                        continue;
                    }
                }

                let pause_ms = if trigger_ev.message.sender_id == "user" { 650 } else { 1400 };
                tokio::time::sleep(Duration::from_millis(pause_ms)).await;
                hub.handle_room_trigger(&room, &trigger_ev.message).await;
            }
        });
    }

    async fn handle_room_trigger(
        &self,
        room: &crate::core::rooms::RoomMeta,
        trigger: &crate::core::backchannel::BackchannelMessage,
    ) {
        let order = self.order.read().map(|g| g.clone()).unwrap_or_default();
        let eligible_ids =
            crate::core::rooms::filter_room_candidate_ids(room, &order, &trigger.sender_id);
        let candidates: Vec<(crate::config::AgentProfile, Arc<AppState>, String)> = self
            .entries
            .read()
            .map(|map| {
                eligible_ids
                    .iter()
                    .filter_map(|id| {
                        map.get(id).map(|e| {
                            let ident_name = crate::load_agent_identity(&e.state.db).name;
                            (e.profile.clone(), Arc::clone(&e.state), ident_name)
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        if candidates.is_empty() {
            return;
        }

        // Stage 1 (0 tokens): detect explicitly addressed agents (via @mention/name or direct reply_to)
        // vs uninvolved bystanders.
        let bc_now = crate::core::rooms::load_room_log(&self.root_data_dir, &room.id);
        let id_name_pairs: Vec<(String, String)> = candidates
            .iter()
            .map(|(p, _, name)| (p.id.clone(), name.clone()))
            .collect();
        let mut addressed_ids =
            crate::core::backchannel::detect_addressed_agent_ids(&trigger.content, &id_name_pairs);
        if let Some(reply_agent_id) = crate::core::backchannel::resolve_reply_target_agent_id(
            &bc_now.messages,
            trigger.reply_to,
            &trigger.sender_id,
        ) {
            if candidates.iter().any(|(p, _, _)| p.id == reply_agent_id)
                && !addressed_ids.contains(&reply_agent_id)
            {
                addressed_ids.push(reply_agent_id);
            }
        }
        let addressed_names: Vec<String> = candidates
            .iter()
            .filter(|(p, _, _)| addressed_ids.contains(&p.id))
            .map(|(_, _, n)| n.clone())
            .collect();

        // Build bounded consultation queue with explicit judgment role per agent so large rooms
        // never turn into noisy pile-ons and uninvolved agents cost 0 tokens.
        let mut plan: Vec<(
            crate::config::AgentProfile,
            Arc<AppState>,
            crate::core::backchannel::BackchannelAddressMode,
            Vec<String>,
        )> = Vec::new();

        if !addressed_ids.is_empty() {
            // Directly addressed agents answer first.
            for (prof, st, _) in &candidates {
                if addressed_ids.contains(&prof.id) {
                    plan.push((
                        prof.clone(),
                        Arc::clone(st),
                        crate::core::backchannel::BackchannelAddressMode::Addressed,
                        Vec::new(),
                    ));
                }
            }
            // Uninvolved bystanders are ONLY even consulted if their 0-token topical relevance
            // against their sandboxes / DMN obsessions / active fabric is genuinely high (>= 0.38),
            // and at most 1 bystander is ever checked — everyone else stays silent at 0 tokens!
            let mut best_bystander: Option<(f32, crate::config::AgentProfile, Arc<AppState>)> = None;
            for (prof, st, _) in &candidates {
                if addressed_ids.contains(&prof.id) {
                    continue;
                }
                let rel = st.compute_backchannel_relevance(&trigger.content).await;
                if rel >= 0.38 && best_bystander.as_ref().is_none_or(|(b, _, _)| rel > *b) {
                    best_bystander = Some((rel, prof.clone(), Arc::clone(st)));
                }
            }
            if let Some((_rel, prof, st)) = best_bystander {
                plan.push((
                    prof,
                    st,
                    crate::core::backchannel::BackchannelAddressMode::Bystander,
                    addressed_names.clone(),
                ));
            }
        } else {
            // Open room message (no specific agent named): rank by 0-token topical relevance,
            // recent thread continuity, and live internal energy. Keep fallback peers in `plan`
            // while `max_responders` caps actual replies, so a single QUIET decline does not
            // silently drop other sibling agents.
            let recent_speakers: Vec<String> = bc_now
                .messages
                .iter()
                .rev()
                .take(4)
                .map(|m| m.sender_id.clone())
                .collect();
            let now_utc = chrono::Utc::now();
            let mut scored: Vec<(f32, crate::config::AgentProfile, Arc<AppState>)> = Vec::new();
            for (prof, st, _) in &candidates {
                let rel = st.compute_backchannel_relevance(&trigger.content).await;
                let energy = st.insula.lock().await.snapshot(now_utc).energy as f32;
                let score = crate::core::backchannel::score_open_room_candidate(
                    rel,
                    recent_speakers.contains(&prof.id),
                    energy,
                );
                scored.push((score, prof.clone(), Arc::clone(st)));
            }
            scored.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
            let consult_cap = crate::core::backchannel::open_room_consult_cap(
                trigger.sender_id == "user",
                scored.len(),
            );
            for (_score, prof, st) in scored.into_iter().take(consult_cap) {
                plan.push((
                    prof,
                    st,
                    crate::core::backchannel::BackchannelAddressMode::OpenRoom,
                    Vec::new(),
                ));
            }
        }

        let max_responders = if trigger.sender_id == "user" {
            if !addressed_ids.is_empty() {
                (addressed_ids.len() + 1).min(3)
            } else {
                2
            }
        } else if !addressed_ids.is_empty() {
            addressed_ids.len().min(2)
        } else {
            1
        };

        let all_names: Vec<String> = self
            .entries
            .read()
            .map(|map| {
                order
                    .iter()
                    .filter(|id| room.includes_agent(id))
                    .filter_map(|id| map.get(id).map(|e| crate::load_agent_identity(&e.state.db).name))
                    .collect()
            })
            .unwrap_or_default();

        let mut responded = 0usize;
        let mut remaining: std::collections::VecDeque<_> = plan.into();
        while responded < max_responders && !remaining.is_empty() {
            let batch_slots = (max_responders - responded).min(remaining.len());
            let bc_messages = crate::core::rooms::load_room_log(&self.root_data_dir, &room.id).messages;
            let mut join_set = tokio::task::JoinSet::new();

            for _ in 0..batch_slots {
                let Some((prof, st, mode, others)) = remaining.pop_front() else {
                    break;
                };
                let ident = crate::load_agent_identity(&st.db);
                let peers_line = all_names
                    .iter()
                    .filter(|n| **n != ident.name)
                    .cloned()
                    .collect::<Vec<_>>()
                    .join(", ");
                let peers_str = if peers_line.is_empty() {
                    "none yet".to_string()
                } else {
                    peers_line
                };
                let msgs_snapshot = bc_messages.clone();
                let room_id_owned = room.id.clone();
                join_set.spawn(async move {
                    let res = st
                        .compose_room_reply(&room_id_owned, &peers_str, &msgs_snapshot, mode, &others)
                        .await;
                    (prof, ident, res)
                });
            }

            while let Some(joined) = join_set.join_next().await {
                match joined {
                    Ok((prof, ident, Ok(Some(reply_text)))) => {
                        if responded < max_responders
                            && crate::core::rooms::append_room_message(
                                &self.root_data_dir,
                                &room.id,
                                &prof.id,
                                &ident.name,
                                &prof.accent,
                                ident.avatar_url.clone(),
                                &reply_text,
                                Some(trigger.id),
                            )
                            .is_ok()
                        {
                            responded += 1;
                        }
                    }
                    Ok((_prof, _ident, Ok(None))) => {}
                    Ok((prof, _ident, Err(err))) => {
                        warn!("Backchannel reply failed for '{}': {err}", prof.id);
                    }
                    Err(err) => warn!("Backchannel reply task panicked: {err}"),
                }
            }
        }
    }

    fn persist_registry(&self) -> Result<(), String> {
        let order = self.order.read().map(|g| g.clone()).unwrap_or_default();
        let active_id = self
            .active_id
            .read()
            .map(|g| g.clone())
            .unwrap_or_else(|_| "primary".to_string());
        let agents = self
            .entries
            .read()
            .map(|map| {
                order
                    .iter()
                    .filter_map(|id| map.get(id).map(|e| e.profile.clone()))
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        crate::config::save_agent_registry(
            &self.root_data_dir,
            &crate::config::AgentRegistry { active_id, agents },
        )
    }

    fn router_for(&self, requested_id: Option<&str>) -> Router {
        let active = self
            .active_id
            .read()
            .map(|g| g.clone())
            .unwrap_or_else(|_| "primary".to_string());
        let target_id = requested_id
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(active.as_str());
        if let Ok(map) = self.entries.read() {
            if let Some(entry) = map.get(target_id) {
                return entry.router.clone();
            }
            if let Some(primary) = map.get("primary") {
                return primary.router.clone();
            }
        }
        build_companion_router(Arc::clone(&self.primary_state))
    }
}

#[derive(Deserialize)]
pub(super) struct CreateAgentPayload {
    name: String,
    tagline: Option<String>,
    accent: Option<String>,
    preset: Option<String>,
    #[serde(default = "default_true_flag")]
    activate: bool,
}

fn default_true_flag() -> bool {
    true
}

pub(super) async fn api_agents_list(State(hub): State<Arc<AgentHub>>) -> Json<serde_json::Value> {
    let active_id = hub
        .active_id
        .read()
        .map(|g| g.clone())
        .unwrap_or_else(|_| "primary".to_string());
    let order = hub.order.read().map(|g| g.clone()).unwrap_or_default();
    let entries: Vec<(crate::config::AgentProfile, Arc<AppState>)> = hub
        .entries
        .read()
        .map(|map| {
            order
                .iter()
                .filter_map(|id| {
                    map.get(id)
                        .map(|e| (e.profile.clone(), Arc::clone(&e.state)))
                })
                .collect()
        })
        .unwrap_or_default();

    let mut list = Vec::with_capacity(entries.len());
    for (prof, st) in entries {
        let ident = crate::load_agent_identity(&st.db);
        let eff = st.settings.effective();
        let cells_count = st.fabric.lock().await.state.cells.len();
        list.push(serde_json::json!({
            "id": prof.id,
            "name": if ident.name.trim().is_empty() { prof.name } else { ident.name },
            "tagline": prof.tagline.or(ident.tagline),
            "accent": prof.accent,
            "is_primary": prof.is_primary,
            "active": prof.id == active_id,
            "avatar_url": ident.avatar_url,
            "cells_count": cells_count,
            "sandboxes_count": eff.sandboxes.len(),
            "connections": eff.connections,
        }));
    }
    Json(serde_json::json!({
        "active_id": active_id,
        "agents": list,
    }))
}

pub(super) async fn api_agents_create(
    State(hub): State<Arc<AgentHub>>,
    Json(body): Json<CreateAgentPayload>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    let name = body.name.trim();
    if name.is_empty() {
        return Err((StatusCode::BAD_REQUEST, "Agent name is required.".to_string()));
    }
    let mut slug = crate::config::sanitize_sandbox_slug(name);
    if slug.is_empty() || slug == "primary" {
        slug = format!("agent-{}", chrono::Utc::now().timestamp() % 10000);
    }
    {
        let map = hub
            .entries
            .read()
            .map_err(|_| (StatusCode::INTERNAL_SERVER_ERROR, "registry lock poisoned".to_string()))?;
        if map.contains_key(&slug) {
            slug = format!("{slug}-{}", chrono::Utc::now().timestamp() % 1000);
        }
    }

    let accent = body
        .accent
        .as_deref()
        .map(str::trim)
        .filter(|s| s.starts_with('#') && s.len() <= 9)
        .unwrap_or("#a78bfa")
        .to_string();
    let tagline = body
        .tagline
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(String::from);
    let preset = body.preset.as_deref().unwrap_or("researcher");

    let profile = crate::config::AgentProfile {
        id: slug.clone(),
        name: name.chars().take(40).collect(),
        tagline: tagline.clone(),
        accent: accent.clone(),
        is_primary: false,
        created_at: chrono::Utc::now().to_rfc3339(),
    };
    let dir = crate::config::agent_data_dir(&hub.root_data_dir, &profile);
    let cfg_path = dir.join("subcore.config.json");
    let mut file_cfg = crate::config::SubcoreFileConfig::default();
    file_cfg.onboarding_completed = true;
    file_cfg.user_name = Some(hub.primary_state.settings.effective_user_name());
    file_cfg.agent_name = Some(profile.name.clone());
    file_cfg.agent_tagline = tagline.clone();
    file_cfg.connections = crate::config::ConnectionsConfig::for_preset(preset);
    file_cfg.mock_hardware = Some(hub.primary_state.settings.effective().mock_hardware);
    crate::config::save_file_config(&cfg_path, &file_cfg)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?;

    let agent_settings =
        crate::config::Settings::for_agent_dir(&hub.primary_state.settings, &profile, &dir);
    let st = Arc::new(
        AppState::new(agent_settings).map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?,
    );
    if let Some(ref tl) = tagline {
        let mut ident = crate::load_agent_identity(&st.db);
        ident.name = profile.name.clone();
        ident.tagline = Some(tl.clone());
        crate::save_agent_identity(&st.db, &ident);
    }
    let router = build_companion_router(Arc::clone(&st));
    crate::spawn_agent_background_loops(Arc::clone(&st), Some(Arc::clone(&hub.primary_state)));

    {
        let mut map = hub
            .entries
            .write()
            .map_err(|_| (StatusCode::INTERNAL_SERVER_ERROR, "registry lock poisoned".to_string()))?;
        map.insert(
            slug.clone(),
            AgentRuntimeEntry {
                profile: profile.clone(),
                state: st,
                router,
            },
        );
    }
    if let Ok(mut ord) = hub.order.write() {
        if !ord.contains(&slug) {
            ord.push(slug.clone());
        }
    }
    if body.activate {
        if let Ok(mut act) = hub.active_id.write() {
            *act = slug.clone();
        }
    }
    let _ = hub.persist_registry();
    Ok(Json(serde_json::json!({
        "ok": true,
        "agent": profile,
        "active_id": hub.active_id.read().map(|g| g.clone()).unwrap_or(slug),
    })))
}

pub(super) async fn api_agents_activate(
    State(hub): State<Arc<AgentHub>>,
    AxumPath(id): AxumPath<String>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    let exists = hub
        .entries
        .read()
        .map(|m| m.contains_key(&id))
        .unwrap_or(false);
    if !exists {
        return Err((StatusCode::NOT_FOUND, format!("Agent '{id}' not found.")));
    }
    if let Ok(mut act) = hub.active_id.write() {
        *act = id.clone();
    }
    let _ = hub.persist_registry();
    Ok(Json(serde_json::json!({ "ok": true, "active_id": id })))
}

pub(super) async fn api_agents_delete(
    State(hub): State<Arc<AgentHub>>,
    AxumPath(id): AxumPath<String>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    if id == "primary" {
        return Err((
            StatusCode::BAD_REQUEST,
            "Cannot remove the primary agent.".to_string(),
        ));
    }
    let removed = hub
        .entries
        .write()
        .map(|mut m| m.remove(&id).is_some())
        .unwrap_or(false);
    if !removed {
        return Err((StatusCode::NOT_FOUND, format!("Agent '{id}' not found.")));
    }
    if let Ok(mut ord) = hub.order.write() {
        ord.retain(|x| x != &id);
    }
    crate::core::backchannel::clear_backchannel_agent_active(&id);
    if let Ok(mut act) = hub.active_id.write() {
        if *act == id {
            *act = "primary".to_string();
        }
    }
    let _ = hub.persist_registry();
    Ok(Json(serde_json::json!({ "ok": true, "removed": id })))
}

fn extract_requested_agent_id(req: &Request<Body>) -> Option<String> {
    if let Some(h) = req
        .headers()
        .get("x-subcore-agent")
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        return Some(h.to_string());
    }
    if let Some(q) = req.uri().query() {
        for pair in q.split('&') {
            if let Some((k, v)) = pair.split_once('=') {
                if k == "agent" && !v.trim().is_empty() {
                    return Some(v.trim().to_string());
                }
            }
        }
    }
    None
}

pub(super) async fn dispatch_to_agent(State(hub): State<Arc<AgentHub>>, req: Request<Body>) -> Response {
    let req_agent = extract_requested_agent_id(&req);
    let router = hub.router_for(req_agent.as_deref());
    match router.oneshot(req).await {
        Ok(resp) => resp,
        Err(err) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("Agent dispatch error: {err}"),
        )
            .into_response(),
    }
}

pub(super) async fn api_hub_gallery(
    State(hub): State<Arc<AgentHub>>,
    AxumPath(rel_path): AxumPath<String>,
    Query(params): Query<HashMap<String, String>>,
    headers: HeaderMap,
) -> Response {
    let trimmed = rel_path.trim_start_matches('/');
    if trimmed.is_empty()
        || trimmed.contains("..")
        || trimmed.contains('\\')
        || trimmed.contains('\0')
    {
        return (StatusCode::BAD_REQUEST, "invalid gallery path").into_response();
    }

    // Prefer the explicitly requested agent (`?agent=` / `X-Subcore-Agent` / active agent),
    // then fall back across every registered agent's gallery_dir so cross-agent avatars
    // (sidebar rail, Backchannel room, iOS app) never break regardless of active selection.
    let preferred_id = params
        .get("agent")
        .map(String::as_str)
        .or_else(|| headers.get("x-subcore-agent").and_then(|v| v.to_str().ok()))
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(String::from)
        .unwrap_or_else(|| {
            hub.active_id
                .read()
                .map(|g| g.clone())
                .unwrap_or_else(|_| "primary".to_string())
        });

    let mut candidate_dirs: Vec<PathBuf> = Vec::new();
    if let Ok(map) = hub.entries.read() {
        if let Some(pref) = map.get(&preferred_id) {
            candidate_dirs.push(pref.state.settings.gallery_dir.clone());
        }
        let order = hub.order.read().map(|g| g.clone()).unwrap_or_default();
        for id in order {
            if id == preferred_id {
                continue;
            }
            if let Some(entry) = map.get(&id) {
                let d = entry.state.settings.gallery_dir.clone();
                if !candidate_dirs.contains(&d) {
                    candidate_dirs.push(d);
                }
            }
        }
        for (id, entry) in map.iter() {
            if *id == preferred_id {
                continue;
            }
            let d = entry.state.settings.gallery_dir.clone();
            if !candidate_dirs.contains(&d) {
                candidate_dirs.push(d);
            }
        }
    }
    if candidate_dirs.is_empty() {
        candidate_dirs.push(hub.primary_state.settings.gallery_dir.clone());
    }

    let mut resolved: Option<PathBuf> = None;
    for dir in candidate_dirs {
        let candidate = dir.join(trimmed);
        if candidate.is_file() {
            resolved = Some(candidate);
            break;
        }
    }
    let Some(file_path) = resolved else {
        return (StatusCode::NOT_FOUND, "gallery asset not found").into_response();
    };

    let bytes = match tokio::fs::read(&file_path).await {
        Ok(b) => b,
        Err(_) => return (StatusCode::NOT_FOUND, "gallery asset unreadable").into_response(),
    };
    let mime = match file_path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .as_deref()
    {
        Some("svg") => "image/svg+xml; charset=utf-8",
        Some("png") => "image/png",
        Some("jpg") | Some("jpeg") => "image/jpeg",
        Some("webp") => "image/webp",
        Some("gif") => "image/gif",
        Some("avif") => "image/avif",
        Some("ico") => "image/x-icon",
        _ => "application/octet-stream",
    };

    let mut resp = Response::new(Body::from(bytes));
    resp.headers_mut()
        .insert(header::CONTENT_TYPE, HeaderValue::from_static(mime));
    resp.headers_mut().insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("public, max-age=300"),
    );
    resp
}


pub(super) fn resolve_hub_agent_state(
    hub: &AgentHub,
    headers: &HeaderMap,
    params: &HashMap<String, String>,
) -> (String, Arc<AppState>) {
    let requested = params
        .get("agent")
        .map(String::as_str)
        .or_else(|| headers.get("x-subcore-agent").and_then(|v| v.to_str().ok()))
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(String::from)
        .unwrap_or_else(|| {
            hub.active_id
                .read()
                .map(|g| g.clone())
                .unwrap_or_else(|_| "primary".to_string())
        });
    if let Ok(map) = hub.entries.read() {
        if let Some(entry) = map.get(&requested) {
            return (entry.profile.id.clone(), Arc::clone(&entry.state));
        }
        if let Some(primary) = map.get("primary") {
            return (primary.profile.id.clone(), Arc::clone(&primary.state));
        }
    }
    ("primary".to_string(), Arc::clone(&hub.primary_state))
}


#[derive(Deserialize)]
pub(super) struct PeerDmPayload {
    from_agent_id: Option<String>,
    to: String,
    text: String,
}

pub(super) async fn api_agents_dm(
    State(hub): State<Arc<AgentHub>>,
    Query(params): Query<HashMap<String, String>>,
    headers: HeaderMap,
    Json(body): Json<PeerDmPayload>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    let (default_from_id, default_state) = resolve_hub_agent_state(&hub, &headers, &params);
    let from_id = body
        .from_agent_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(String::from)
        .unwrap_or(default_from_id);
    let (from_prof, from_state) = hub
        .entries
        .read()
        .ok()
        .and_then(|m| m.get(&from_id).map(|e| (e.profile.clone(), Arc::clone(&e.state))))
        .unwrap_or_else(|| {
            let prof = crate::config::AgentProfile {
                id: "primary".to_string(),
                name: "Subcore".to_string(),
                tagline: None,
                accent: "#38bdf8".to_string(),
                is_primary: true,
                created_at: chrono::Utc::now().to_rfc3339(),
            };
            (prof, default_state)
        });
    let from_ident = crate::load_agent_identity(&from_state.db);
    let ev = crate::core::backchannel::PeerDmEvent {
        from_id: from_prof.id,
        from_name: from_ident.name,
        from_accent: from_prof.accent,
        from_avatar_url: from_ident.avatar_url,
        to_query: body.to,
        content: body.text,
        hop: 0,
    };
    let res = hub
        .deliver_peer_dm(ev)
        .await
        .map_err(|e| (StatusCode::BAD_REQUEST, e))?;
    Ok(Json(res))
}

impl AgentHub {
    /// Listen for validated agent-triggered `<rebuild_app />` requests dispatched from DM or Backchannel.
    fn spawn_rebuild_listener(hub: Arc<Self>) {
        tokio::spawn(async move {
            let mut rx = crate::core::local_rebuild::rebuild_bus().subscribe();
            loop {
                match rx.recv().await {
                    Ok(req) => {
                        if let Err(err) = Arc::clone(&hub).start_local_rebuild(req).await {
                            warn!("Agent-triggered local rebuild declined: {err}");
                        }
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                }
            }
        });
    }

    /// Gracefully quiesce all running agents, pause active Studio loops with full goal snapshots,
    /// flush SQLite WALs & insula state, stop managed `totemd`, and persist `restart_handoff.json`.
    async fn prepare_graceful_shutdown(
        &self,
        req: &crate::core::local_rebuild::RebuildRequest,
        staged: &crate::core::local_rebuild::StagedRebuild,
    ) -> Result<(), String> {
        let entries: Vec<(crate::config::AgentProfile, Arc<AppState>)> = self
            .entries
            .read()
            .map(|m| {
                m.values()
                    .map(|e| (e.profile.clone(), Arc::clone(&e.state)))
                    .collect()
            })
            .unwrap_or_default();

        let mut interrupted_studios = Vec::new();
        for (prof, st) in &entries {
            // Capture and cleanly cancel any active Studio session so it resumes automatically post-boot.
            {
                let mut studio = st.studio_status.lock().await;
                if studio.active {
                    st.studio_cancel
                        .store(true, std::sync::atomic::Ordering::SeqCst);
                    st.studio_cancel_notify.notify_waiters();
                    interrupted_studios.push(crate::core::local_rebuild::InterruptedStudio {
                        agent_id: prof.id.clone(),
                        agent_name: crate::load_agent_identity(&st.db).name,
                        title: studio
                            .title
                            .clone()
                            .unwrap_or_else(|| "Active Studio session".to_string()),
                        goal: studio
                            .goal
                            .clone()
                            .unwrap_or_else(|| "Continue active workbench task".to_string()),
                        step: studio.step,
                        max_steps: studio.max_steps,
                        last_note: studio.last_note.clone(),
                    });
                    studio.phase = Some("Paused for clean rebuild…".to_string());
                }
            }
            // Persist latest insula state & checkpoint SQLite WAL so zero state is lost.
            {
                let ins = st.insula.lock().await;
                if let Ok(json) = serde_json::to_string(&ins.state) {
                    let _ = st.db.set_kv(crate::INSULA_STATE_KV_KEY, &json);
                }
            }
            st.db.checkpoint_wal();
        }

        crate::actuators::totem::stop_managed_totemd().await;

        let handoff = crate::core::local_rebuild::RestartHandoff {
            triggered_by: req.triggered_by.clone(),
            triggered_by_agent_id: req.triggered_by_agent_id.clone(),
            channel: req.channel.clone(),
            reason: req.reason.clone(),
            from_sha: crate::core::local_rebuild::RUNNING_GIT_SHA.to_string(),
            target_sha: staged.target_sha.clone(),
            commits_summary: staged.commits_summary.clone(),
            interrupted_studios,
            ios_changed: staged.ios_changed,
            initiated_at: chrono::Utc::now().to_rfc3339(),
        };
        crate::core::local_rebuild::write_restart_handoff(&self.root_data_dir, &handoff)
    }

    /// Validate and launch the background Pull -> Test -> Release Build -> Sign -> Quiesce -> Swap pipeline.
    pub async fn start_local_rebuild(
        self: Arc<Self>,
        req: crate::core::local_rebuild::RebuildRequest,
    ) -> Result<serde_json::Value, String> {
        if crate::core::local_rebuild::is_rebuild_in_progress() {
            let p = crate::core::local_rebuild::current_progress();
            return Ok(serde_json::json!({
                "ok": true,
                "already_running": true,
                "progress": p,
            }));
        }

        let cfg_path = self.primary_state.settings.config_path.clone();
        let req_check = req.clone();
        let validated = tokio::task::spawn_blocking(move || {
            crate::core::local_rebuild::validate_rebuild_request(&cfg_path, &req_check)
        })
        .await
        .map_err(|e| format!("Rebuild validation task failed: {e}"))??;

        let target_sha = validated.target_sha.clone();
        crate::core::local_rebuild::set_progress(
            "checking",
            4,
            format!("Starting local rebuild to {target_sha}…"),
            Some(req.triggered_by.clone()),
            Some(target_sha.clone()),
        );

        let hub_bg = Arc::clone(&self);
        tokio::spawn(async move {
            let who = req.triggered_by.clone();
            match crate::core::local_rebuild::build_and_stage_local_app(validated, who.clone())
                .await
            {
                Ok(staged) => {
                    crate::core::local_rebuild::set_progress(
                        "restarting",
                        96,
                        format!(
                            "Verified {}. Quiescing agents & relaunching…",
                            staged.target_sha
                        ),
                        Some(who.clone()),
                        Some(staged.target_sha.clone()),
                    );
                    if let Err(err) = hub_bg.prepare_graceful_shutdown(&req, &staged).await {
                        crate::core::local_rebuild::set_progress(
                            "error",
                            0,
                            format!("Graceful shutdown prep failed: {err}"),
                            Some(who),
                            Some(staged.target_sha),
                        );
                        return;
                    }
                    // Give the UI one beat to observe "restarting" before exiting.
                    tokio::time::sleep(Duration::from_millis(650)).await;
                    if let Err(err) =
                        crate::core::local_rebuild::spawn_atomic_swap_and_exit(&staged)
                    {
                        crate::core::local_rebuild::set_progress(
                            "error",
                            0,
                            err,
                            Some(who),
                            Some(staged.target_sha),
                        );
                    }
                }
                Err(err) => {
                    warn!("Local rebuild failed: {err}");
                    crate::core::local_rebuild::set_progress(
                        "error",
                        0,
                        err,
                        Some(who),
                        None,
                    );
                }
            }
        });

        Ok(serde_json::json!({
            "ok": true,
            "started": true,
            "target_sha": target_sha,
            "progress": crate::core::local_rebuild::current_progress(),
        }))
    }

    /// Runs once on startup: if `restart_handoff.json` exists, restores continuity across all
    /// agents, resumes any Studio sessions paused by the rebuild, and posts a concise check-in.
    fn spawn_post_restart_recovery(hub: Arc<Self>) {
        let Some(handoff) =
            crate::core::local_rebuild::take_restart_handoff(&hub.root_data_dir)
        else {
            return;
        };
        tokio::spawn(async move {
            // Let HTTP listener, totemd auto-start, and background loops finish booting cleanly.
            tokio::time::sleep(Duration::from_secs(4)).await;

            let running_sha = crate::core::local_rebuild::RUNNING_GIT_SHA.to_string();
            let upgraded = running_sha != handoff.from_sha;
            let commits_brief = if handoff.commits_summary.is_empty() {
                String::new()
            } else {
                format!(
                    " ({})",
                    handoff
                        .commits_summary
                        .iter()
                        .take(3)
                        .cloned()
                        .collect::<Vec<_>>()
                        .join("; ")
                )
            };

            let all_entries: Vec<(crate::config::AgentProfile, Arc<AppState>)> = hub
                .entries
                .read()
                .map(|m| {
                    m.values()
                        .map(|e| (e.profile.clone(), Arc::clone(&e.state)))
                        .collect()
                })
                .unwrap_or_default();

            let payload_json = serde_json::json!({
                "from_sha": handoff.from_sha,
                "running_sha": running_sha,
                "target_sha": handoff.target_sha,
                "upgraded": upgraded,
                "triggered_by": handoff.triggered_by,
                "channel": handoff.channel,
                "reason": handoff.reason,
                "commits": handoff.commits_summary,
                "resumed_studios": handoff.interrupted_studios.len(),
            })
            .to_string();

            for (_prof, st) in &all_entries {
                let _ = st
                    .db
                    .insert_episodic_event("app_restarted_after_rebuild", &payload_json);
                let _ = st
                    .emit_activation(
                        "chat_sync",
                        0.85,
                        0.2,
                        "rebuild_recovered",
                        format!("Back online on {running_sha}"),
                    )
                    .await;
            }

            // Resume any Studio sessions that were cleanly paused right before the rebuild.
            let mut resumed_titles: Vec<String> = Vec::new();
            for paused in &handoff.interrupted_studios {
                if let Some((_prof, st)) = all_entries.iter().find(|(p, _)| p.id == paused.agent_id)
                {
                    let resume_goal = format!(
                        "{}\n\n[Restart recovery: Subcore rebuilt cleanly from {} to {}. Your previous Studio session '{}' paused at step {}/{} (last note: {}). Verify state and continue cleanly without duplicating completed work.]",
                        paused.goal,
                        handoff.from_sha,
                        running_sha,
                        paused.title,
                        paused.step,
                        paused.max_steps,
                        paused.last_note.as_deref().unwrap_or("none"),
                    );
                    let _ = std::fs::OpenOptions::new()
                        .create(true)
                        .append(true)
                        .open(&st.settings.inner_notebook_path)
                        .and_then(|mut f| {
                            use std::io::Write;
                            writeln!(
                                f,
                                "\n- [{}] Restart recovery ({} -> {}): resuming Studio '{}' from step {}/{}.",
                                chrono::Local::now().format("%Y-%m-%d %H:%M"),
                                handoff.from_sha,
                                running_sha,
                                paused.title,
                                paused.step,
                                paused.max_steps
                            )
                        });
                    if st
                        .spawn_creative_studio_loop(
                            resume_goal,
                            Some(paused.title.clone()),
                            format!("Recovered on {running_sha} — resuming…"),
                            None,
                            format!(
                                "Recovered automatically after Subcore rebuild ({} -> {}).",
                                handoff.from_sha, running_sha
                            ),
                            Vec::new(),
                        )
                        .await
                    {
                        resumed_titles.push(format!("{}: {}", paused.agent_name, paused.title));
                    }
                }
            }

            let resumed_suffix = if resumed_titles.is_empty() {
                String::new()
            } else {
                format!(" Resuming paused Studio: {}.", resumed_titles.join(", "))
            };
            let status_line = if upgraded {
                format!(
                    "Back online on `{running_sha}` (from `{}`{commits_brief}). Systems recovered.{resumed_suffix}",
                    handoff.from_sha
                )
            } else {
                format!(
                    "Back online on `{running_sha}` after rebuild. Systems recovered.{resumed_suffix}"
                )
            };

            match handoff.channel.as_str() {
                "backchannel" => {
                    let (sender_id, sender_name, sender_accent, sender_avatar) = handoff
                        .triggered_by_agent_id
                        .as_deref()
                        .and_then(|aid| all_entries.iter().find(|(p, _)| p.id == aid))
                        .map(|(p, st)| {
                            let ident = crate::load_agent_identity(&st.db);
                            (p.id.clone(), ident.name, p.accent.clone(), ident.avatar_url)
                        })
                        .unwrap_or_else(|| {
                            (
                                "primary".to_string(),
                                handoff.triggered_by.clone(),
                                "#38bdf8".to_string(),
                                None,
                            )
                        });
                    let _ = crate::core::backchannel::append_backchannel_message(
                        &hub.root_data_dir,
                        &sender_id,
                        &sender_name,
                        &sender_accent,
                        sender_avatar,
                        &status_line,
                        None,
                    );
                    let _ = hub
                        .primary_state
                        .emit_activation(
                            "chat_sync",
                            0.9,
                            0.2,
                            "backchannel_sync",
                            "post_rebuild_recovery",
                        )
                        .await;
                }
                "dm" => {
                    let target_state = handoff
                        .triggered_by_agent_id
                        .as_deref()
                        .and_then(|aid| all_entries.iter().find(|(p, _)| p.id == aid))
                        .map(|(_, st)| Arc::clone(st))
                        .unwrap_or_else(|| Arc::clone(&hub.primary_state));
                    let ident = crate::load_agent_identity(&target_state.db);
                    let _ = target_state.db.insert_chat_message(
                        "assistant",
                        &status_line,
                        Some("Rebuild recovery"),
                        true,
                    );
                    let _ = target_state
                        .emit_activation(
                            "chat_sync",
                            0.95,
                            0.25,
                            "assistant_reply",
                            "rebuild_recovered",
                        )
                        .await;
                    let _ = crate::actuators::push_apns::try_send_apns_push_with_kind(
                        &target_state.settings,
                        &target_state.db,
                        &ident.name,
                        &status_line,
                        Some("chat_reply"),
                    )
                    .await;
                }
                _ => {
                    // Human UI rebuild: notify any agent whose Studio session was resumed.
                    for paused in &handoff.interrupted_studios {
                        if let Some((_, st)) =
                            all_entries.iter().find(|(p, _)| p.id == paused.agent_id)
                        {
                            let _ = st.db.insert_chat_message(
                                "assistant",
                                &format!(
                                    "Back online on `{running_sha}` — picking Studio `{}` back up from step {}/{}.",
                                    paused.title, paused.step, paused.max_steps
                                ),
                                Some("Rebuild recovery"),
                                true,
                            );
                        }
                    }
                }
            }

            info!(
                "Subcore post-restart recovery complete: {} -> {} (channel={}, resumed_studios={}, ios_changed={})",
                handoff.from_sha,
                running_sha,
                handoff.channel,
                resumed_titles.len(),
                handoff.ios_changed
            );

            // If merged commits touched `ios/` and auto-deploy is enabled for a paired device,
            // build and wirelessly push the iOS update cleanly in the background.
            if handoff.ios_changed {
                let cfg = crate::config::load_file_config(&hub.primary_state.settings.config_path);
                if cfg.auto_deploy_ios_on_rebuild.unwrap_or(false)
                    && cfg
                        .ios_device_id
                        .as_deref()
                        .is_some_and(|s| !s.trim().is_empty())
                {
                    let ios_req = crate::core::ios_deploy::IosDeployRequest {
                        triggered_by: handoff.triggered_by.clone(),
                        triggered_by_agent_id: handoff.triggered_by_agent_id.clone(),
                        channel: handoff.channel.clone(),
                        reason: format!("Auto-deploying iOS changes from {running_sha}"),
                        force: true,
                    };
                    if let Err(err) = Arc::clone(&hub).start_ios_deploy(ios_req).await {
                        warn!("Post-rebuild iOS auto-deploy skipped: {err}");
                    }
                }
            }
        });
    }
}

