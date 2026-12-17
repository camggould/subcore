//! Hub-level generic cross-channel autonomous instinct scheduler (~0 mW idle).

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use chrono::{DateTime, Local, Utc};
use tracing::{info, warn};

use crate::core::associative::AssociativeMemory;
use crate::core::channel_memory::score_channel_memory_affinity;
use crate::core::curiosity::CuriosityEngine;
use crate::core::instinct_router::{
    select_best_across_agents, ChannelCandidate, ChannelInstinctPolicy, InstinctChannel,
    InstinctDispatchOutcome, CHANNEL_INSTINCT_POLICY_KV_KEY, DEFAULT_OUTCOME_WINDOW_MINS,
};
use crate::schemas::InsulaSnapshot;
use crate::AppState;

use super::hub::{resolve_entry_display_name, AgentHub};

fn make_cand(
    agent_id: &str, channel: InstinctChannel, ins: &InsulaSnapshot, memory_affinity: f64,
    last_message_at: Option<DateTime<Utc>>, last_sender_is_self: bool, message_count: usize, quiet_hours_or_dnd: bool,
) -> ChannelCandidate {
    ChannelCandidate {
        agent_id: agent_id.to_string(), channel, energy: ins.energy, curiosity_debt: ins.curiosity_debt,
        creative_itch: ins.creative_itch, social_saturation: ins.social_saturation,
        last_message_at, last_sender_is_self, message_count, memory_affinity, quiet_hours_or_dnd,
    }
}

fn parse_utc(ts: &str) -> Option<DateTime<Utc>> { DateTime::parse_from_rfc3339(ts).ok().map(|dt| dt.with_timezone(&Utc)) }

impl AgentHub {
    /// Background pure-Rust instinct loop (~0 mW idle): settles pending outcomes from actual
    /// room/DM reply logs, then routes across all DMs and group rooms via `ChannelInstinctPolicy`.
    pub(super) fn spawn_autonomous_channel_impulses(hub: Arc<Self>) {
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_secs(480)).await;
            let mut ticker = tokio::time::interval(Duration::from_secs(360));
            loop {
                ticker.tick().await;
                let (now_utc, now_local) = (Utc::now(), Local::now());
                let mut policies = hub.settle_instinct_outcomes(now_utc).await;
                let candidates = hub.collect_instinct_candidates(now_local, now_utc, false).await;
                let Some(sel) = select_best_across_agents(&policies, &candidates, now_utc) else { continue; };
                let outcome = hub.dispatch_selected_instinct(&sel.agent_id, &sel.channel).await;
                if outcome == InstinctDispatchOutcome::SkippedOrError { continue; }
                if let Some(st) = hub.entries.read().ok().and_then(|m| m.get(&sel.agent_id).map(|e| Arc::clone(&e.state))) {
                    if let Some(pol) = policies.get_mut(&sel.agent_id) {
                        pol.record_outcome(&sel.channel, &sel.context, Utc::now(), outcome, st.plasticity_gate.is_locked());
                        if let Ok(json) = serde_json::to_string(pol) { let _ = st.db.set_kv(CHANNEL_INSTINCT_POLICY_KV_KEY, &json); }
                    }
                }
            }
        });
    }

    fn snapshot_agents(&self) -> Vec<(crate::config::AgentProfile, Arc<AppState>, String)> {
        let order = self.order.read().map(|g| g.clone()).unwrap_or_default();
        self.entries.read().map(|map| {
            order.iter().filter_map(|id| map.get(id).map(|e| (e.profile.clone(), Arc::clone(&e.state), resolve_entry_display_name(&e.profile, &e.state)))).collect()
        }).unwrap_or_default()
    }

    pub(crate) async fn settle_instinct_outcomes(&self, now_utc: DateTime<Utc>) -> HashMap<String, ChannelInstinctPolicy> {
        let mut policies = HashMap::new();
        for (prof, st, _) in self.snapshot_agents() {
            let mut pol = ChannelInstinctPolicy::from_persisted(st.db.get_kv(CHANNEL_INSTINCT_POLICY_KV_KEY).ok().flatten().as_deref());
            let locked = st.plasticity_gate.is_locked();
            let pending: Vec<_> = pol.pending.iter().map(|(k, v)| (k.clone(), v.channel.clone())).collect();
            let mut changed = false;
            for (k, ch) in pending {
                let (other_at, human) = self.latest_other_reply(&prof.id, &st, &ch);
                let Some(settled) = pol.settle_pending(&k, other_at, human, now_utc, DEFAULT_OUTCOME_WINDOW_MINS, locked) else { continue; };
                changed = true;
                if !locked {
                    let (scope, rw) = (settled.channel.memory_scope(), if settled.replied { 0.55 } else { -0.30 });
                    let _ = AssociativeMemory::reinforce_prototype(&st.db, &scope.prototype_key(), "channel", &scope.channel_label(), rw, None, now_utc);
                    match &settled.channel {
                        InstinctChannel::PeerDm { peer_id, peer_name, .. } => { let _ = AssociativeMemory::reinforce_prototype(&st.db, &format!("peer:{peer_id}"), "source", peer_name, rw * 0.75, None, now_utc); }
                        InstinctChannel::UserDm => { let _ = AssociativeMemory::reinforce_prototype(&st.db, "source:primary_user", "source", &st.settings.effective_user_name(), rw * 0.5, None, now_utc); }
                        InstinctChannel::GroupRoom { .. } => {}
                    }
                }
            }
            if changed {
                if let Ok(json) = serde_json::to_string(&pol) { let _ = st.db.set_kv(CHANNEL_INSTINCT_POLICY_KV_KEY, &json); }
            }
            policies.insert(prof.id, pol);
        }
        policies
    }

    fn latest_other_reply(&self, agent_id: &str, st: &AppState, channel: &InstinctChannel) -> (Option<DateTime<Utc>>, bool) {
        match channel {
            InstinctChannel::GroupRoom { room_id, .. } => crate::core::rooms::load_room_log(&self.root_data_dir, room_id)
                .messages.iter().rev().find(|m| !m.sender_id.eq_ignore_ascii_case(agent_id))
                .and_then(|m| parse_utc(&m.timestamp).map(|dt| (Some(dt), m.sender_id == "user"))).unwrap_or((None, false)),
            InstinctChannel::PeerDm { peer_id, .. } => crate::core::peer_dms::load_peer_dm_recent(&self.root_data_dir, agent_id, peer_id, 12)
                .iter().rev().find(|m| !m.from_id.eq_ignore_ascii_case(agent_id))
                .and_then(|m| parse_utc(&m.timestamp).map(|dt| (Some(dt), false))).unwrap_or((None, false)),
            InstinctChannel::UserDm => st.db.get_recent_messages(10).unwrap_or_default()
                .iter().rev().find(|m| m.role == "user").map(|m| (Some(m.timestamp), true)).unwrap_or((None, false)),
        }
    }

    pub(crate) async fn collect_instinct_candidates(&self, now_local: DateTime<Local>, now_utc: DateTime<Utc>, include_mock: bool) -> Vec<ChannelCandidate> {
        let agents = self.snapshot_agents();
        if agents.is_empty() { return Vec::new(); }
        let room_logs: Vec<_> = crate::core::rooms::list_rooms(&self.root_data_dir)
            .into_iter().map(|r| { let l = crate::core::rooms::load_room_log(&self.root_data_dir, &r.id); (r, l) }).collect();
        let mut out = Vec::new();
        for (prof, st, _) in &agents {
            if !include_mock && st.settings.effective().mock_hardware { continue; }
            let ins = st.insula.lock().await.snapshot(now_utc);
            let q_dnd = CuriosityEngine::is_quiet_hours_or_dnd(now_local, &st.current_thalamus.lock().await.clone());
            let mut add = |ch: InstinctChannel, peer_k: Option<&str>, last_at: Option<DateTime<Utc>>, self_last: bool, cnt: usize, fab: &crate::core::fabric::PatternFabric| {
                let scope = ch.memory_scope();
                let aff = score_channel_memory_affinity(&st.db, &scope, peer_k, fab.active_thought_vector(Some(&scope)).as_deref(), now_utc);
                out.push(make_cand(&prof.id, ch, &ins, aff, last_at, self_last, cnt, q_dnd));
            };
            let fab = st.fabric.lock().await;
            for (room, log) in &room_logs {
                if !room.includes_agent(&prof.id) || (room.id == crate::core::rooms::DEFAULT_ROOM_ID && agents.len() < 2 && log.messages.is_empty()) { continue; }
                let last = log.messages.last();
                add(InstinctChannel::GroupRoom { room_id: room.id.clone(), room_name: room.name.clone() }, None, last.and_then(|m| parse_utc(&m.timestamp)), last.is_some_and(|m| m.sender_id.eq_ignore_ascii_case(&prof.id)), log.messages.len(), &fab);
            }
            for (peer, _, peer_name) in &agents {
                if peer.id == prof.id { continue; }
                let Ok((tid, _)) = crate::core::peer_dms::peer_thread_id(&prof.id, &peer.id) else { continue; };
                let recent = crate::core::peer_dms::load_peer_dm_recent(&self.root_data_dir, &prof.id, &peer.id, 4);
                let last = recent.last();
                let pk = format!("peer:{}", peer.id);
                add(InstinctChannel::PeerDm { thread_id: tid, peer_id: peer.id.clone(), peer_name: peer_name.clone() }, Some(&pk), last.and_then(|m| parse_utc(&m.timestamp)), last.is_some_and(|m| m.from_id.eq_ignore_ascii_case(&prof.id)), recent.len(), &fab);
            }
            let rdm = st.db.get_recent_messages(4).unwrap_or_default();
            let last = rdm.last();
            add(InstinctChannel::UserDm, Some("source:primary_user"), last.map(|m| m.timestamp), last.is_some_and(|m| m.role == "assistant"), rdm.len(), &fab);
        }
        out
    }

    async fn dispatch_selected_instinct(&self, agent_id: &str, channel: &InstinctChannel) -> InstinctDispatchOutcome {
        let Some((prof, st, self_name)) = self.snapshot_agents().into_iter().find(|(p, _, _)| p.id == agent_id) else { return InstinctDispatchOutcome::SkippedOrError; };
        let ident = crate::load_agent_identity(&st.db);
        match channel {
            InstinctChannel::GroupRoom { room_id, room_name } => {
                let Some(room) = crate::core::rooms::get_room_meta(&self.root_data_dir, room_id) else { return InstinctDispatchOutcome::SkippedOrError; };
                let peers: Vec<String> = self.snapshot_agents().into_iter().filter(|(p, _, _)| p.id != agent_id && room.includes_agent(&p.id)).map(|(_, _, n)| n).collect();
                let peers_str = if peers.is_empty() { "none yet".into() } else { peers.join(", ") };
                let log = crate::core::rooms::load_room_log(&self.root_data_dir, room_id);
                match st.compose_room_reply(room_id, &peers_str, &log.messages, crate::core::backchannel::BackchannelAddressMode::AutonomousImpulse, &[]).await {
                    Ok(Some(text)) if crate::core::rooms::append_room_message(&self.root_data_dir, room_id, &prof.id, &self_name, &prof.accent, ident.avatar_url.clone(), &text, None).is_ok() => {
                        info!("Autonomous channel instinct posted by '{}' in #{room_name}", self_name); InstinctDispatchOutcome::Posted
                    }
                    Ok(None) => InstinctDispatchOutcome::Quiet,
                    Ok(Some(_)) => InstinctDispatchOutcome::SkippedOrError,
                    Err(err) => { warn!("Autonomous room instinct failed for '{}' in #{room_name}: {err}", prof.id); InstinctDispatchOutcome::SkippedOrError }
                }
            }
            InstinctChannel::PeerDm { thread_id, peer_id, peer_name } => {
                let recent = crate::core::peer_dms::load_peer_dm_recent(&self.root_data_dir, &prof.id, peer_id, 12);
                match st.compose_autonomous_peer_dm(peer_id, peer_name, thread_id, &recent).await {
                    Ok(Some(text)) => {
                        let _ = crate::core::backchannel::peer_dm_bus().send(crate::core::backchannel::PeerDmEvent {
                            from_id: prof.id, from_name: self_name.clone(), from_accent: prof.accent,
                            from_avatar_url: ident.avatar_url, to_query: peer_id.clone(), content: text, hop: 0,
                        });
                        info!("Autonomous peer DM instinct sent from '{}' to '{}'", self_name, peer_name); InstinctDispatchOutcome::Posted
                    }
                    Ok(None) => InstinctDispatchOutcome::Quiet,
                    Err(err) => { warn!("Autonomous peer DM instinct failed for '{}' -> '{}': {err}", prof.id, peer_id); InstinctDispatchOutcome::SkippedOrError }
                }
            }
            InstinctChannel::UserDm => match st.compose_and_send_autonomous_user_dm().await {
                Ok(out) => { if out == InstinctDispatchOutcome::Posted { info!("Autonomous 1-on-1 DM instinct sent by '{}'", self_name); } out }
                Err(err) => { warn!("Autonomous user DM instinct failed for '{}': {err}", prof.id); InstinctDispatchOutcome::SkippedOrError }
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::time::{SystemTime, UNIX_EPOCH};
    use crate::config::{AgentProfile, Settings, SubcoreFileConfig};
    use crate::server::hub::AgentRuntimeEntry;

    #[tokio::test]
    async fn collects_channels_and_settles_outcomes_from_real_room_replies() {
        let nanos = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let root = std::env::temp_dir().join(format!("subcore_hub_instincts_{nanos}"));
        fs::create_dir_all(&root).unwrap();
        let mut cfg = SubcoreFileConfig { onboarding_completed: true, agent_name: Some("Alpha".into()), mock_hardware: Some(true), ..Default::default() };
        crate::config::save_file_config(&root.join("subcore.config.json"), &cfg).unwrap();
        let hub = Arc::new(AgentHub::boot(Arc::new(AppState::new(Settings::for_agent_dir(&Settings::for_test(&root), &AgentProfile::default(), &root)).unwrap())));
        let beta_prof = AgentProfile { id: "beta".into(), name: "Beta".into(), tagline: None, accent: "#34d399".into(), is_primary: false, created_at: Utc::now().to_rfc3339() };
        let beta_dir = crate::config::agent_data_dir(&root, &beta_prof);
        cfg.agent_name = Some("Beta".into());
        crate::config::save_file_config(&beta_dir.join("subcore.config.json"), &cfg).unwrap();
        let beta_state = Arc::new(AppState::new(Settings::for_agent_dir(&hub.primary_state.settings, &beta_prof, &beta_dir)).unwrap());
        hub.entries.write().unwrap().insert("beta".into(), AgentRuntimeEntry {
            profile: beta_prof, state: Arc::clone(&beta_state),
            router: super::super::build_companion_router(Arc::clone(&beta_state)), bg_tasks: Vec::new(),
        });
        hub.order.write().unwrap().push("beta".into());

        let custom = crate::core::rooms::create_room(&root, "Synth Lab", vec!["primary".into()]).unwrap();
        let cands = hub.collect_instinct_candidates(Local::now(), Utc::now(), true).await;
        assert!(cands.iter().any(|c| c.agent_id == "primary" && matches!(&c.channel, InstinctChannel::GroupRoom { room_id, .. } if room_id == &custom.id)));
        assert!(!cands.iter().any(|c| c.agent_id == "beta" && matches!(&c.channel, InstinctChannel::GroupRoom { room_id, .. } if room_id == &custom.id)));
        assert!(cands.iter().any(|c| c.agent_id == "primary" && matches!(&c.channel, InstinctChannel::PeerDm { peer_id, .. } if peer_id == "beta")));
        assert!(cands.iter().any(|c| c.agent_id == "primary" && matches!(c.channel, InstinctChannel::UserDm)));

        let past = Utc::now() - chrono::Duration::minutes(5);
        let mut pol = ChannelInstinctPolicy::default();
        let ch = InstinctChannel::GroupRoom { room_id: custom.id.clone(), room_name: custom.name.clone() };
        let ctx = pol.encode_context(&cands[0], past);
        pol.record_dispatch(&ch, &ctx, past, true, false);
        hub.primary_state.db.set_kv(CHANNEL_INSTINCT_POLICY_KV_KEY, &serde_json::to_string(&pol).unwrap()).unwrap();
        crate::core::rooms::append_room_message(&root, &custom.id, "user", "Owner", "#fff", None, "love that synth idea", None).unwrap();
        let settled = hub.settle_instinct_outcomes(Utc::now()).await;
        assert!(settled["primary"].pending.is_empty());
        assert_eq!(settled["primary"].channels[&ch.channel_key()].replies, 1);
        assert!(hub.primary_state.db.get_associative_prototype(&ch.memory_scope().prototype_key()).is_some());
        let _ = fs::remove_dir_all(&root);
    }
}
