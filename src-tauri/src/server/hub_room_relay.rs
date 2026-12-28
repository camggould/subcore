use std::sync::Arc;
use std::time::Duration;

use tracing::{info, warn};

use crate::AppState;

use super::hub::{resolve_entry_display_name, AgentHub};

impl AgentHub {
    pub(super) fn spawn_backchannel_relay(hub: Arc<Self>) {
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
                    crate::core::backchannel_debounce::coalesce_queued_room_event(
                        &mut trigger_ev,
                        newer,
                        &mut deferred,
                    );
                }

                let pause_ms = if trigger_ev.message.sender_id == "user" {
                    crate::core::backchannel_debounce::RELAY_USER_DEBOUNCE_MS
                } else {
                    crate::core::backchannel_debounce::RELAY_PEER_DEBOUNCE_MS
                };
                tokio::time::sleep(Duration::from_millis(pause_ms)).await;

                // Trailing debounce drain: coalesce any burst messages that landed during the pause.
                while let Ok(newer) = queue_rx.try_recv() {
                    crate::core::backchannel_debounce::coalesce_queued_room_event(
                        &mut trigger_ev,
                        newer,
                        &mut deferred,
                    );
                }

                let Some(room) =
                    crate::core::rooms::get_room_meta(&hub.root_data_dir, &trigger_ev.room_id)
                else {
                    continue;
                };

                // Guard against exact duplicate echo loops within the room.
                if trigger_ev.message.sender_id != "user" {
                    let log = crate::core::rooms::load_room_log(
                        &hub.root_data_dir,
                        &trigger_ev.room_id,
                    );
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
                            let display_name = resolve_entry_display_name(&e.profile, &e.state);
                            (e.profile.clone(), Arc::clone(&e.state), display_name)
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        if candidates.is_empty() {
            return;
        }

        // 0-token speaker + room memory imprint ("who said what and where") for all room members (including bystanders).
        let room_scope = crate::core::channel_memory::MemoryChannelScope::group_room(&room.id, &room.name);
        let trig_key = if trigger.sender_id == "user" { "source:primary_user".into() } else { format!("peer:{}", trigger.sender_id) };
        let (now_local, now_utc) = (chrono::Local::now(), chrono::Utc::now());
        for (_, st, _) in &candidates {
            let ins_snap = st.insula.lock().await.snapshot(now_utc);
            let (emo_weight, emo_valence, _) = crate::core::amygdala::Amygdala::score_emotion(&trigger.content, Some(&ins_snap));
            let mut fab = st.fabric.lock().await;
            if crate::core::channel_memory::imprint_channel_turn(
                &st.db, &mut fab, &trig_key, &trigger.sender_name, &trigger.content, &room_scope,
                "backchannel", "room", Some(ins_snap), emo_valence, emo_weight,
                now_local, now_utc, st.plasticity_gate.is_locked(),
            ).is_some() {
                fab.save(&st.db);
            }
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

        if crate::core::backchannel_debounce::should_skip_unaddressed_user_reply_cascade(
            &bc_now.messages,
            trigger,
            &addressed_ids,
        ) {
            return;
        }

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
            let mut best_bystander: Option<(f32, crate::config::AgentProfile, Arc<AppState>)> =
                None;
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

        let all_roster: Vec<(String, String)> = self
            .entries
            .read()
            .map(|map| {
                order
                    .iter()
                    .filter(|id| room.includes_agent(id))
                    .filter_map(|id| {
                        map.get(id).map(|e| {
                            (id.clone(), resolve_entry_display_name(&e.profile, &e.state))
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();

        use crate::core::backchannel_debounce::{
            evaluate_generated_reply, evaluate_open_room_debounce, next_dispatch_wave_len,
            staggered_reply_delay_ms, DebounceDecision, ReplyAcceptDecision,
        };
        let mut responded = 0usize;
        let mut slot_index = 0usize;
        let mut remaining: std::collections::VecDeque<_> = plan.into();
        while responded < max_responders && !remaining.is_empty() {
            let queued_modes: Vec<_> = remaining.iter().map(|(_, _, mode, _)| *mode).collect();
            let batch_slots = next_dispatch_wave_len(&queued_modes, max_responders - responded);
            if batch_slots == 0 {
                break;
            }
            let is_staggered =
                queued_modes[0] != crate::core::backchannel::BackchannelAddressMode::Addressed;
            let mut bc_messages =
                crate::core::rooms::load_room_log(&self.root_data_dir, &room.id).messages;
            if is_staggered {
                let DebounceDecision::Proceed { prior_peer_replies } =
                    evaluate_open_room_debounce(&bc_messages, trigger, max_responders)
                else {
                    break;
                };
                let delay_ms = staggered_reply_delay_ms(
                    queued_modes[0],
                    slot_index,
                    prior_peer_replies,
                    trigger.id,
                    remaining[0].0.id.as_str(),
                );
                if delay_ms > 0 {
                    tokio::time::sleep(Duration::from_millis(delay_ms)).await;
                    bc_messages =
                        crate::core::rooms::load_room_log(&self.root_data_dir, &room.id).messages;
                    if matches!(
                        evaluate_open_room_debounce(&bc_messages, trigger, max_responders),
                        DebounceDecision::SkipStaleOrSatisfied
                    ) {
                        break;
                    }
                }
            }

            let mut join_set = tokio::task::JoinSet::new();
            for _ in 0..batch_slots {
                let Some((prof, st, mode, others)) = remaining.pop_front() else {
                    break;
                };
                let ident = crate::load_agent_identity(&st.db);
                let display_name = resolve_entry_display_name(&prof, &st);
                let peers_line = all_roster
                    .iter()
                    .filter(|(id, _)| id != &prof.id)
                    .map(|(_, n)| n.clone())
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
                        .compose_room_reply(
                            &room_id_owned,
                            &peers_str,
                            &msgs_snapshot,
                            mode,
                            &others,
                        )
                        .await;
                    (prof, ident, display_name, mode, res)
                });
            }
            slot_index += batch_slots;

            while let Some(joined) = join_set.join_next().await {
                match joined {
                    Ok((prof, ident, display_name, mode, Ok(Some(reply_text)))) => {
                        if responded >= max_responders {
                            continue;
                        }
                        let latest =
                            crate::core::rooms::load_room_log(&self.root_data_dir, &room.id)
                                .messages;
                        match evaluate_generated_reply(
                            mode,
                            &latest,
                            trigger,
                            &prof.id,
                            &reply_text,
                            max_responders,
                        ) {
                            ReplyAcceptDecision::Accept => {}
                            ReplyAcceptDecision::SkipRedundant => {
                                info!(
                                    "Skipped redundant Backchannel reply from '{}' on trigger #{}",
                                    prof.id, trigger.id
                                );
                                continue;
                            }
                            ReplyAcceptDecision::SkipStaleOrCapped => continue,
                        }
                        if crate::core::rooms::append_room_message(
                            &self.root_data_dir,
                            &room.id,
                            &prof.id,
                            &display_name,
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
                    Ok((_prof, _ident, _display_name, _mode, Ok(None))) => {}
                    Ok((prof, _ident, _display_name, _mode, Err(err))) => {
                        warn!("Backchannel reply failed for '{}': {err}", prof.id);
                    }
                    Err(err) => warn!("Backchannel reply task panicked: {err}"),
                }
            }
        }
    }
}
