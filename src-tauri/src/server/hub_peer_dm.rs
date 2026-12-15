use std::sync::Arc;
use std::time::Duration;

use tracing::warn;

use crate::AppState;

use super::hub::AgentHub;

impl AgentHub {
    /// Live event-driven relay for direct 1-on-1 agent-to-agent messages (`<dm to="Name">...</dm>`),
    /// delivering rich presence cards directly into both dedicated chats.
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
    ) -> Result<(), String> {
        let clean_body = ev.content.trim();
        if clean_body.is_empty() {
            return Err("DM content is empty".to_string());
        }
        let Some((target_prof, target_state)) =
            self.resolve_agent_by_query(&ev.to_query, &ev.from_id)
        else {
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
            let _ = s_st
                .db
                .insert_chat_message("assistant", &out_content, Some("peer_dm"), true);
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

        Ok(())
    }
}
