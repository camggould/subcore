//! Autonomous cross-channel instinct composers for Peer 1-on-1 DMs and Human 1-on-1 DMs.

use std::time::Instant;

use chrono::{Local, Utc};

use crate::actuators::{ActuatorRequest, MotorCortex};
use crate::core::associative::{AssociativeMemory, SensoryContextInput};
use crate::core::broca::Broca;
use crate::core::channel_memory::{imprint_channel_turn, record_utterance_engram, MemoryChannelScope};
use crate::core::chronos::TemporalCortex;
use crate::core::curiosity::CuriosityEngine;
use crate::core::energy::EnergyMeter;
use crate::core::instinct_router::InstinctDispatchOutcome;
use crate::core::monologue::InternalMonologue;
use crate::core::style_learner::StyleLearner;
use crate::cortex::agy::generate_with_agy;
use crate::{AppState, INSULA_STATE_KV_KEY};

use super::peer_chat::PeerMindContext;
use super::tags::load_agent_identity;

fn clean_instinct_output(raw: &str, agent_name: &str, recent: &[String]) -> Option<String> {
    let stripped = crate::core::voice::strip_internal_tool_tags(raw.trim());
    let cleaned = stripped.trim().trim_matches('"').trim();
    let clean = cleaned.strip_prefix(&format!("[{agent_name}]")).or_else(|| cleaned.strip_prefix(&format!("{agent_name}:"))).unwrap_or(cleaned).trim();
    if clean.is_empty() || clean.eq_ignore_ascii_case("quiet") || clean.eq_ignore_ascii_case("silent")
        || clean.eq_ignore_ascii_case("pass") || InternalMonologue::is_too_repetitive(clean, recent)
    { None } else { Some(clean.to_string()) }
}

impl AppState {
    pub(super) fn record_channel_reply_engram(&self, ident_name: &str, clipped: &str, scope: &MemoryChannelScope, mind: &PeerMindContext) {
        let _ = record_utterance_engram(
            &self.db, &format!("self:{}", self.settings.agent_id), ident_name, clipped, scope,
            &mind.policy.mode, Some(mind.ins_snap.clone()), mind.emo_valence, mind.emo_weight,
            mind.now_local, Utc::now(), self.plasticity_gate.is_locked(),
        );
    }

    /// Autonomous instinct check for initiating or reviving a direct 1-on-1 peer DM.
    pub async fn compose_autonomous_peer_dm(
        &self, peer_id: &str, peer_name: &str, thread_id: &str,
        recent_history: &[crate::core::peer_dms::PeerDmMessage],
    ) -> Result<Option<String>, String> {
        let (eff, ident) = (self.settings.effective(), load_agent_identity(&self.db));
        let (speaker_key, dm_scope) = (format!("peer:{peer_id}"), MemoryChannelScope::peer_dm(thread_id, peer_id, peer_name));
        let seed_text = recent_history.last().map(|m| m.content.as_str()).unwrap_or("peer dm check-in");
        let my_recent: Vec<String> = recent_history.iter().filter(|m| m.from_id == self.settings.agent_id).rev().take(5).map(|m| m.content.clone()).collect();
        let mind = self.prepare_peer_mind_context(seed_text, &speaker_key, peer_name, &dm_scope, &my_recent, None, "YOUR RECENT MESSAGES IN THIS PEER DM", false).await;

        let thread_block = if recent_history.is_empty() {
            "(No prior messages in this peer DM thread yet.)".to_string()
        } else {
            recent_history.iter().rev().take(8).rev()
                .map(|m| format!("- {}: {}", m.from_name, m.content.replace('\n', " ").chars().take(240).collect::<String>()))
                .collect::<Vec<_>>().join("\n")
        };
        let prompt = format!(
            "ANTI-BLANDNESS CONTRACT:\n- Natural 1-on-1 texting voice (1-2 concise sentences, no filler).\n\
             - NEVER leak private 1-on-1 DM details from your chat with {user}.\n\
             - Target ~{tw} words | Directness: {dir:+.2} | Casual: {cas:.2}\n\n\
             {sb}{sand}\n\n=== LIVING MIND STATE ===\n{mc}{st}\n\n{br}\n\n{asb}{rec}\n\n\
             === AUTONOMOUS PEER DM IMPULSE ===\nYou are {name} ({tag}). Sibling: {peer_name}.\nRecent DM:\n{thread_block}\n\n\
             Send 1-2 sentences ONLY if you have a genuine spark, follow-up, or thread relevant to {peer_name}; else reply literally QUIET.",
            user = eff.effective_user_name(), tw = mind.style_policy.target_words.clamp(12, 44),
            dir = mind.style_policy.directness, cas = mind.style_policy.casual_register,
            sb = mind.turn_self_block, sand = self.build_shared_sandboxes_live_context(),
            mc = mind.mind_ctx, st = mind.stance_block, br = mind.broca_block,
            asb = mind.assoc_block, rec = mind.recent_lines_block,
            name = ident.name, tag = ident.tagline.as_deref().unwrap_or("companion agent"),
        );

        let llm_start = Instant::now();
        let raw = generate_with_agy(&prompt, &self.settings, false, Some("low")).await?;
        EnergyMeter::record_cortical_call(&self.db, &self.settings, "peer_dm_instinct", "tier2_light_cortex", llm_start.elapsed().as_micros() as u64, prompt.len(), raw.len(), "low");
        let Some(clean) = clean_instinct_output(&raw, &ident.name, &my_recent) else { return Ok(None); };
        let broca_res = Broca::apply_voice_pass_if_needed(&self.settings, &ident.name, &clean, seed_text, "low", &mind.style_policy, &mind.ins_snap, &mind.voice_anchors, &mind.overused_tics).await;
        let clipped: String = broca_res.text.trim().chars().take(700).collect();
        if clipped.is_empty() { return Ok(None); }
        self.fold_peer_utterance_to_fabric(&ident.name, &clipped, "peer_dm", &speaker_key, &dm_scope, &mind).await;
        self.record_channel_reply_engram(&ident.name, &clipped, &dm_scope, &mind);
        Ok(Some(clipped))
    }

    /// Autonomous instinct check for reaching out in this agent's 1-on-1 DM with the human user.
    pub async fn compose_and_send_autonomous_user_dm(&self) -> Result<InstinctDispatchOutcome, String> {
        let (now_utc, now_local) = (Utc::now(), Local::now());
        let (state, policy, thalamus_snap) = (
            self.current_state.lock().await.clone(),
            self.current_policy.lock().await.clone(),
            self.current_thalamus.lock().await.clone(),
        );
        if CuriosityEngine::is_quiet_hours_or_dnd(now_local, &thalamus_snap) {
            EnergyMeter::record_blocked_wakeup(&self.db, &self.settings, "user_dm_dnd_quiet", 0);
            return Ok(InstinctDispatchOutcome::SkippedOrError);
        }

        let recent_msgs = self.db.get_recent_messages(6).unwrap_or_default();
        let history_str = if recent_msgs.is_empty() { "(none)".into() } else { TemporalCortex::format_conversation_with_time(&recent_msgs, now_utc, now_local, "You") };
        let (dm_scope, ins_snap) = (MemoryChannelScope::user_dm(), self.insula.lock().await.snapshot(now_utc));
        let seed_text = recent_msgs.last().map(|m| m.content.as_str()).unwrap_or("quiet check-in");
        let cue = SensoryContextInput {
            text: seed_text.into(), speaker_key: Some("source:primary_user".into()), speaker_label: Some(self.settings.effective_user_name()),
            music_cue: None, location_vibe: Some(format!("{} {}", dm_scope.place_cue(), policy.mode)), insula: Some(ins_snap.clone()), valence: 0.15, arousal: 0.50,
        };
        let assoc_hits = AssociativeMemory::pattern_complete_in_scope(&self.db, &cue, Some(&dm_scope), 3, now_local, now_utc);
        let assoc_block = AssociativeMemory::format_prompt_block(&AssociativeMemory::snapshot(&self.db), &assoc_hits);
        let wake_compact = self.build_self_model(None, None).await.to_compact_prompt_block();
        let (voice_anchor, recent_assistant, uname) = (StyleLearner::live_voice_anchor(&self.db), StyleLearner::recent_assistant_messages(&self.db, 6), self.settings.effective_user_name());
        let prompt = format!(
            "{wake_compact}\n\nActive Vibe: {} ({})\nCurrent State: {}\nDo not use tools or inspect files.\n\
             {voice_anchor}\n\n{assoc_block}\n\n\
             ANTI-PARROT RULE: Never repeat something you already brought up. If nothing genuinely worth texting \
             {uname} about is on your mind, reply literally SILENT.\n\n=== RECENT 1-ON-1 DM ===\n{history_str}\n\n\
             === TRIGGER ===\nSend 1-2 short natural lines to {uname} only if something from your recent thoughts, \
             work, or room/DM associations is genuinely worth sharing; else SILENT.",
            policy.mode, policy.tone, state.to_prompt_tag(),
        );

        let llm_start = Instant::now();
        let raw = generate_with_agy(&prompt, &self.settings, false, Some("low")).await?;
        EnergyMeter::record_cortical_call(&self.db, &self.settings, "user_dm_instinct", "tier2_light_cortex", llm_start.elapsed().as_micros() as u64, prompt.len(), raw.len(), "low");
        let ident = load_agent_identity(&self.db);
        let Some(trimmed) = clean_instinct_output(&raw, &ident.name, &recent_assistant) else { return Ok(InstinctDispatchOutcome::Quiet); };
        let bubbles = StyleLearner::split_chat_bubbles(&trimmed);
        if bubbles.is_empty() { return Ok(InstinctDispatchOutcome::Quiet); }
        {
            let mut ins = self.insula.lock().await;
            ins.on_proactive_ping(Utc::now());
            if let Ok(json) = serde_json::to_string(&ins.state) { let _ = self.db.set_kv(INSULA_STATE_KV_KEY, &json); }
        }
        for b in &bubbles { let _ = self.db.insert_chat_message("assistant", b, Some(&policy.mode), true); }
        let joined = bubbles.join(" ");
        {
            let mut fab = self.fabric.lock().await;
            fab.observe_agent_gist(&joined);
            let _ = imprint_channel_turn(
                &self.db, &mut fab, &format!("self:{}", self.settings.agent_id), &ident.name, &joined,
                &dm_scope, "sensory", &policy.mode, Some(ins_snap), 0.20, 0.50, Local::now(), Utc::now(),
                self.plasticity_gate.is_locked(),
            );
            fab.save(&self.db);
        }
        if crate::actuators::has_iphone_push_channel(&self.settings, &self.db) {
            let _ = MotorCortex::execute(
                ActuatorRequest::PushNotify { title: format!("{} · {}", ident.name, policy.mode), body: joined, priority: 3, tags: vec!["speech_balloon".into()], reason: "autonomous channel instinct".into() },
                &self.settings, &self.db,
            ).await;
        }
        Ok(InstinctDispatchOutcome::Posted)
    }
}
