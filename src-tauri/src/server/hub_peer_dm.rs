use std::sync::Arc;
use std::time::Duration;

use tracing::warn;

use crate::core::peer_dms::{
    append_peer_dm_message, load_peer_dm_recent, start_peer_dm_activity, PeerDmMessage,
};
use crate::AppState;

use super::hub::AgentHub;

impl AgentHub {
    /// Live event-driven relay for direct 1-on-1 agent-to-agent messages (`<dm to="Name">...</dm>`),
    /// storing threads in dedicated peer DM storage so the human's 1-on-1 inbox stays uncluttered.
    pub(super) fn spawn_peer_dm_relay(hub: Arc<Self>) {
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

    fn resolve_agent_by_query(
        &self,
        query: &str,
        exclude_id: &str,
    ) -> Option<(crate::config::AgentProfile, Arc<AppState>)> {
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
        for id in &order {
            if id == exclude_id {
                continue;
            }
            if let Some(entry) = map.get(id) {
                let ident_name = crate::load_agent_identity(&entry.state.db).name.to_ascii_lowercase();
                if ident_name.starts_with(&q) || id.to_ascii_lowercase().starts_with(&q) {
                    return Some((entry.profile.clone(), Arc::clone(&entry.state)));
                }
            }
        }
        None
    }

    fn persist_peer_dm(
        &self,
        ev: &crate::core::backchannel::PeerDmEvent,
    ) -> Result<(crate::config::AgentProfile, Arc<AppState>, PeerDmMessage), String> {
        let clean_body = ev.content.trim();
        if clean_body.is_empty() { return Err("DM content is empty".into()); }
        let Some((target_prof, target_state)) = self.resolve_agent_by_query(&ev.to_query, &ev.from_id) else {
            return Err(format!("peer agent '{}' not found", ev.to_query));
        };
        let target_ident = crate::load_agent_identity(&target_state.db);
        let target_name = if target_ident.name.trim().is_empty() { target_prof.name.clone() } else { target_ident.name };

        // Store exclusively in dedicated peer-DM storage (never into either agent's 1-on-1 user chat DB).
        let stored = append_peer_dm_message(
            &self.root_data_dir, &ev.from_id, &ev.from_name, &ev.from_accent,
            ev.from_avatar_url.clone(), &target_prof.id, &target_name, clean_body, ev.hop,
        )?;
        let _ = target_state.db.insert_episodic_event(
            "peer_dm_received",
            &serde_json::json!({ "thread_id": stored.thread_id, "from_id": ev.from_id, "from_name": ev.from_name, "content": clean_body }).to_string(),
        );
        Ok((target_prof, target_state, stored))
    }

    async fn imprint_peer_dm_side(
        st: &AppState, speaker_key: &str, speaker_label: &str, body: &str,
        scope: &crate::core::channel_memory::MemoryChannelScope,
        now_local: chrono::DateTime<chrono::Local>, now_utc: chrono::DateTime<chrono::Utc>,
    ) {
        let ins = st.insula.lock().await.snapshot(now_utc);
        let (aro, val, _) = crate::core::amygdala::Amygdala::score_emotion(body, Some(&ins));
        let mut fab = st.fabric.lock().await;
        if crate::core::channel_memory::imprint_channel_turn(
            &st.db, &mut fab, speaker_key, speaker_label, body, scope,
            "peer_dm", "peer_dm", Some(ins), val, aro, now_local, now_utc, st.plasticity_gate.is_locked(),
        ).is_some() { fab.save(&st.db); }
    }

    async fn deliver_peer_dm(self: &Arc<Self>, ev: crate::core::backchannel::PeerDmEvent) -> Result<(), String> {
        let (target_prof, target_state, stored) = self.persist_peer_dm(&ev)?;
        let clean_body = stored.content.as_str();
        let target_ident = crate::load_agent_identity(&target_state.db);
        let (now_local, now_utc) = (chrono::Local::now(), chrono::Utc::now());
        let recv_scope = crate::core::channel_memory::MemoryChannelScope::peer_dm(&stored.thread_id, &ev.from_id, &ev.from_name);
        Self::imprint_peer_dm_side(&target_state, &format!("peer:{}", ev.from_id), &ev.from_name, clean_body, &recv_scope, now_local, now_utc).await;
        if let Some(sender_state) = self.entries.read().ok().and_then(|m| m.get(&ev.from_id).map(|e| Arc::clone(&e.state))) {
            let send_scope = crate::core::channel_memory::MemoryChannelScope::peer_dm(&stored.thread_id, &target_prof.id, &target_ident.name);
            Self::imprint_peer_dm_side(&sender_state, &format!("self:{}", ev.from_id), &ev.from_name, clean_body, &send_scope, now_local, now_utc).await;
        }
        let recent_thread = load_peer_dm_recent(&self.root_data_dir, &ev.from_id, &target_prof.id, 40);
        let is_echo_loop = ev.hop >= 6 && clean_body.len() < 120
            && recent_thread.iter().rev().take(5).filter(|m| m.content.contains(clean_body)).count() >= 3;

        if ev.hop < 200 && !is_echo_loop {
            let (recv_prof, recv_state, recv_ident) = (target_prof.clone(), Arc::clone(&target_state), target_ident);
            let (incoming, thread_id) = (ev.clone(), stored.thread_id);
            tokio::spawn(async move {
                let _activity = start_peer_dm_activity(
                    &thread_id, &recv_prof.id, &recv_ident.name, &recv_prof.accent, recv_ident.avatar_url.clone(),
                );
                tokio::time::sleep(Duration::from_millis(1200)).await;
                match recv_state.compose_peer_dm_reply(&incoming, &recent_thread).await {
                    Ok(Some(reply_text)) => {
                        let _ = crate::core::backchannel::peer_dm_bus().send(crate::core::backchannel::PeerDmEvent {
                            from_id: recv_prof.id, from_name: recv_ident.name, from_accent: recv_prof.accent,
                            from_avatar_url: recv_ident.avatar_url, to_query: incoming.from_id,
                            content: reply_text, hop: incoming.hop + 1,
                        });
                    }
                    Ok(None) => {}
                    Err(err) => warn!("Peer DM reply failed for '{}': {err}", recv_prof.id),
                }
            });
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::time::{SystemTime, UNIX_EPOCH};
    use crate::config::{AgentProfile, Settings, SubcoreFileConfig};
    use crate::core::backchannel::PeerDmEvent;
    use crate::core::peer_dms::{get_peer_dm_thread, list_peer_dm_threads};
    use crate::server::hub::AgentRuntimeEntry;

    #[tokio::test]
    async fn persist_peer_dm_routes_exclusively_to_peer_store_without_cluttering_user_inbox() {
        let nanos = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let root = std::env::temp_dir().join(format!("subcore_hub_peer_dm_{nanos}"));
        fs::create_dir_all(&root).unwrap();
        let mut cfg = SubcoreFileConfig { onboarding_completed: true, agent_name: Some("Alpha".into()), mock_hardware: Some(true), ..Default::default() };
        crate::config::save_file_config(&root.join("subcore.config.json"), &cfg).unwrap();
        let hub = Arc::new(AgentHub::boot(Arc::new(AppState::new(Settings::for_agent_dir(&Settings::for_test(&root), &AgentProfile::default(), &root)).unwrap())));

        let beta_prof = AgentProfile { id: "beta".into(), name: "Beta".into(), tagline: None, accent: "#34d399".into(), is_primary: false, created_at: chrono::Utc::now().to_rfc3339() };
        let beta_dir = crate::config::agent_data_dir(&root, &beta_prof);
        cfg.agent_name = Some("Beta".into());
        crate::config::save_file_config(&beta_dir.join("subcore.config.json"), &cfg).unwrap();
        let beta_state = Arc::new(AppState::new(Settings::for_agent_dir(&hub.primary_state.settings, &beta_prof, &beta_dir)).unwrap());
        let mut ident = crate::load_agent_identity(&beta_state.db);
        ident.name = "Beta".into();
        crate::save_agent_identity(&beta_state.db, &ident);
        hub.entries.write().unwrap().insert("beta".into(), AgentRuntimeEntry {
            profile: beta_prof, state: Arc::clone(&beta_state),
            router: super::super::build_companion_router(Arc::clone(&beta_state)), bg_tasks: Vec::new(),
        });
        hub.order.write().unwrap().push("beta".into());

        let ev = PeerDmEvent {
            from_id: "primary".into(), from_name: "Alpha".into(), from_accent: "#38bdf8".into(),
            from_avatar_url: None, to_query: "Beta".into(), content: "Check the audio flag.".into(), hop: 0,
        };
        let (_, _, stored) = hub.persist_peer_dm(&ev).expect("peer dm persisted");
        assert_eq!(stored.thread_id, "beta__primary");
        assert!(hub.primary_state.db.get_recent_messages(10).unwrap().is_empty());
        assert!(beta_state.db.get_recent_messages(10).unwrap().is_empty());
        assert_eq!(list_peer_dm_threads(&root).len(), 1);
        assert_eq!(get_peer_dm_thread(&root, "beta__primary").unwrap().1.messages[0].content, "Check the audio flag.");
        let _ = fs::remove_dir_all(&root);
    }
}
