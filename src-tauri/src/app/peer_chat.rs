#![allow(unused_imports)]
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use chrono::{Local, Utc};
use serde::Serialize;
use tauri::{Emitter, State};
use tokio::sync::{broadcast, Mutex};
use tracing::{info, warn};

use crate::actuators::bluesky::{BlueskyClient, BskyReplyRef, ExternalScreenVerdict};
use crate::actuators::music::{
    add_track_to_agent_playlist, dispatch_music_takeover, is_actively_listening, load_now_playing,
    load_playlist_snapshot, read_mac_apple_music, remove_track_from_agent_playlist,
    resolve_live_now_playing, save_now_playing, set_playlist_meta,
};
use crate::actuators::push_apns::try_send_apns_silent_music_poll;
use crate::actuators::totem::{read_totem_snapshot, TotemHubSnapshot};
use crate::actuators::{ActuatorRequest, MotorCortex};
use crate::config::Settings;
use crate::core::amygdala::Amygdala;
use crate::core::associative::{AssociativeMemory, SensoryContextInput};
use crate::core::autonomic::{AutonomicCommand, AutonomicContext, AutonomicMotorCortex};
use crate::core::basal_ganglia::{BasalGanglia, BasalGangliaState};
use crate::core::broca::Broca;
use crate::core::chronos::TemporalCortex;
use crate::core::curiosity::{CuriosityEngine, CuriosityState, InnerImpulseOutcome};
use crate::core::dmn::{DefaultModeNetwork, DmnState};
use crate::core::energy::EnergyMeter;
use crate::core::fabric::PatternFabric;
use crate::core::insula::{Insula, InsulaState};
use crate::core::locus_coeruleus::{ComputeTier, LocusCoeruleus, LocusCoeruleusState};
use crate::core::memory::{ensure_memory_initialized, retrieve_selective_context};
use crate::core::monologue::{InternalMonologue, MonologueState};
use crate::core::plasticity::PlasticityGate;
use crate::core::predictive::{LearnedPatternState, PredictiveCore};
use crate::core::sandbox::{
    capture_webpage_screenshot, exec_bg_in_sandbox, exec_in_sandbox, run_sandbox_script,
    write_sandbox_file,
};
use crate::core::self_model::HarnessSelfModel;
use crate::core::social_rhythm::{SocialRhythm, SocialRhythmState};
use crate::core::style_learner::{StyleLearner, StyleLearnerState};
use crate::core::thalamus::{Thalamus, ThalamusState};
use crate::core::vibe_learner::{VibeLearner, VibeLearnerState};
use crate::core::voice::{
    decode_pcm16_base64, synthesize_local_speech_m4a, VoiceTurnRequest, VoiceTurnResponse,
};
use crate::cortex::agy::{
    cleanup_agy_conversation, generate_with_agy, generate_with_agy_custom,
    generate_with_agy_session, generate_with_agy_streaming_custom,
};
use crate::cortex::modulation::{
    build_modulated_prompt_with_self_model, compute_modulation_policy,
};
use crate::cortex::sleep_cycle::{run_sleep_cycle, SleepCycleSummary};
use crate::cortex::small_model::SmallModel;
use crate::db::EpisodicDb;
use crate::schemas::{
    ActuatorActionLog, AgentExperience, AgentIdentity, BasalGangliaSnapshot, BrainActivationEvent,
    CompiledSkill, CuriositySnapshot, EnergySummary, FtsHit, HealthResponse, IosIngestResponse,
    IosSignalPayload, LiveSnapshot, LocusCoeruleusSnapshot, MemoryTopic, ModulationPolicy,
    MonologueEntry, NowPlayingState, ScheduledCheckin, SocialRhythmSnapshot, StateVector,
    StudioLoopStatus, StudioStepLog, TelemetryTick, ThalamusSnapshot,
};
use crate::sensors::coros_agy::poll_coros_via_agy;
use crate::sensors::mac_telemetry::sample_mac_telemetry;
use crate::sensors::soundscape::AmbientSoundscape;
use crate::sensors::vision::AmbientVision;
use crate::sensors::wiz_udp::{read_wiz_state, set_wiz_scene, WizSceneResult};

use crate::{
    AppState, ChatReply, StudioWorkingNote,
    LEARNED_STATE_KV_KEY, RECENT_WORKOUTS_KV_KEY, THALAMUS_STATE_KV_KEY,
    LOCUS_COERULEUS_KV_KEY, BASAL_GANGLIA_KV_KEY, VIBE_LEARNER_KV_KEY,
    STYLE_LEARNER_KV_KEY, SOCIAL_RHYTHM_KV_KEY, CURIOSITY_STATE_KV_KEY,
    INSULA_STATE_KV_KEY, DMN_STATE_KV_KEY, MONOLOGUE_STATE_KV_KEY,
    AGENT_IDENTITY_KV_KEY,
};

use super::tags::*;
use super::studio_tags::*;

impl AppState {
    /// Fast 0-token topical relevance score (`0.0 .. 1.0`) for deciding whether an unaddressed
    /// bystander agent should even spend tokens considering a Backchannel message.
    pub async fn compute_backchannel_relevance(&self, text: &str) -> f32 {
        let low = text.to_ascii_lowercase();
        let tokens: std::collections::HashSet<String> = low
            .split(|c: char| !c.is_ascii_alphanumeric() && c != '-' && c != '_')
            .filter(|t| t.len() >= 4)
            .filter(|t| {
                !matches!(
                    *t,
                    "that" | "this" | "with" | "from" | "have" | "just" | "about" | "your" | "they"
                        | "them" | "what" | "when" | "where" | "here" | "there" | "into" | "like"
                        | "really" | "some" | "more" | "very" | "good" | "also" | "well" | "sure"
                        | "yeah" | "okay" | "dont" | "cant" | "will" | "would" | "could" | "should"
                )
            })
            .map(String::from)
            .collect();
        if tokens.is_empty() {
            return 0.0;
        }
        let mut score = 0.0_f32;
        let eff = self.settings.effective();
        for sb in &eff.sandboxes {
            let hay = format!(
                "{} {} {} {}",
                sb.id,
                sb.name,
                sb.description.as_deref().unwrap_or(""),
                sb.repo.as_deref().unwrap_or("")
            )
            .to_ascii_lowercase();
            if tokens.iter().any(|t| hay.contains(t.as_str())) {
                score += 0.55;
            }
        }
        {
            let dmn = self.dmn.lock().await.snapshot(&self.db);
            for th in dmn.active_threads.iter().take(4) {
                let hay = format!("{} {}", th.slug, th.thesis).to_ascii_lowercase();
                let hits = tokens.iter().filter(|t| hay.contains(t.as_str())).count();
                if hits > 0 {
                    score += (hits as f32 * 0.22).min(0.45);
                }
            }
        }
        {
            let fab = self.fabric.lock().await;
            let mut fabric_hits = 0usize;
            for cell in fab.state.cells.iter().filter(|c| c.activation >= 0.25 || c.myelination >= 0.4) {
                let lbl = cell.label.to_ascii_lowercase();
                if tokens.iter().any(|t| lbl.contains(t.as_str())) {
                    fabric_hits += 1;
                    if fabric_hits >= 3 {
                        break;
                    }
                }
            }
            score += (fabric_hits as f32 * 0.14).min(0.40);
        }
        score.clamp(0.0, 1.0)
    }

    /// Compose one natural, concise reply (or `Ok(None)` if the agent chooses `QUIET`) for the
    /// shared multi-agent Backchannel group chat using the EXACT SAME mind, learned voice policy,
    /// Broca plasticity, and cortex model path as 1-on-1 chat.
    pub async fn compose_backchannel_reply(
        &self,
        peers_line: &str,
        recent_messages: &[crate::core::backchannel::BackchannelMessage],
        address_mode: crate::core::backchannel::BackchannelAddressMode,
        addressed_others: &[String],
    ) -> Result<Option<String>, String> {
        let eff = self.settings.effective();
        let ident = load_agent_identity(&self.db);
        let now_utc = Utc::now();
        let now_local = Local::now();

        let state = self.current_state.lock().await.clone();
        let policy = self.current_policy.lock().await.clone();
        let ins_snap = self.insula.lock().await.snapshot(now_utc);
        let dmn_snap = self.dmn.lock().await.snapshot(&self.db);

        let latest_msg = recent_messages.last();
        let trigger_text = latest_msg
            .map(|m| m.content.as_str())
            .unwrap_or("quiet room");
        let trigger_speaker_key = latest_msg
            .map(|m| {
                if m.sender_id == "user" {
                    "source:primary_user".to_string()
                } else {
                    format!("peer:{}", m.sender_id)
                }
            })
            .unwrap_or_else(|| "peer:backchannel".to_string());
        let trigger_speaker_label = latest_msg
            .map(|m| m.sender_name.clone())
            .unwrap_or_else(|| "Room".to_string());

        // 1. Run the same live StyleLearner policy + VoiceAnchors + recent chat/backchannel tic scan
        //    as 1-on-1 chat so the agent speaks in its exact learned register and cadence.
        let style_policy = {
            let sl = self.style_learner.lock().await;
            sl.compute_turn_policy(trigger_text, &policy.mode, &state)
        };
        let voice_anchors = self
            .db
            .get_decayed_voice_anchors(3, false)
            .unwrap_or_default();
        let mut recent_self_msgs = self.db.get_recent_assistant_messages(12);
        let my_recent_bc: Vec<String> = recent_messages
            .iter()
            .filter(|m| m.sender_id == self.settings.agent_id)
            .rev()
            .take(5)
            .map(|m| m.content.clone())
            .collect();
        recent_self_msgs.extend(my_recent_bc.iter().cloned());
        let overused_tics = Broca::detect_overused_tics(&recent_self_msgs);

        // 2. Resonate the incoming Backchannel turn through PatternFabric + AssociativeMemory so
        //    the peer's words actually touch this agent's neural net and produce a real gut stance.
        let (emo_weight, emo_valence, _) = Amygdala::score_emotion(trigger_text, Some(&ins_snap));
        let sensory_ctx = SensoryContextInput {
            text: trigger_text.to_string(),
            speaker_key: Some(trigger_speaker_key.clone()),
            speaker_label: Some(trigger_speaker_label.clone()),
            music_cue: None,
            location_vibe: Some(format!("backchannel {}", policy.mode)),
            insula: Some(ins_snap.clone()),
            valence: emo_valence,
            arousal: emo_weight,
        };
        let assoc_hits =
            AssociativeMemory::pattern_complete(&self.db, &sensory_ctx, 2, now_local, now_utc);
        let assoc_snap = AssociativeMemory::snapshot(&self.db);
        let sensory_vec = AssociativeMemory::encode_sensory_context(&sensory_ctx, now_local);

        let (fabric_mind_context, fabric_stance, top_labels) = {
            let locked = self.plasticity_gate.is_locked();
            let (e_level, strain_level, drive_level, dom_level) = {
                let ins = self.insula.lock().await;
                (
                    ins.state.energy as f32,
                    ins.state
                        .endocrine
                        .effective(crate::core::substrate::dynamics::EndocrineField::STRAIN)
                        as f32,
                    ins.state
                        .endocrine
                        .effective(crate::core::substrate::dynamics::EndocrineField::DRIVE)
                        as f32,
                    ins.state.endocrine.affect[2] as f32,
                )
            };
            let entropy_seed = now_utc.timestamp_nanos_opt().unwrap_or(0) as u64
                ^ (trigger_text.len() as u64).wrapping_mul(0x9E37_79B9);
            let mut fab = self.fabric.lock().await;
            if let Some(lm) = latest_msg {
                fab.observe_turn_gist(&lm.sender_name, &lm.content);
            }
            let res = fab.resonate_and_spread(
                &sensory_vec,
                Some(&trigger_speaker_key),
                emo_valence as f32,
                emo_weight as f32,
                now_local,
                now_utc,
                locked,
            );
            let appraisal = fab.appraise_input(
                &sensory_vec,
                e_level,
                strain_level,
                drive_level,
                dom_level,
                entropy_seed,
            );
            let mind_ctx = fab.build_unified_mind_context(Some(&trigger_speaker_key), true);
            fab.save(&self.db);
            (mind_ctx, appraisal.felt_directive, res.top_labels)
        };

        // 3. Build the same voice & anti-blandness contract used in 1-on-1 chat (zero static
        //    persona markdown files, zero em-dashes in instructions).
        let self_model = self.build_self_model(None, None).await;
        let turn_self_block = self_model.to_prompt_block_for_turn(
            trigger_text,
            &top_labels,
            self_model.sandbox.studio_active,
        );
        let broca_block =
            Broca::format_malleable_style_block(&recent_self_msgs, &ins_snap, &dmn_snap);
        let assoc_block = AssociativeMemory::format_prompt_block(&assoc_snap, &assoc_hits);

        let mut cadence_cues = Vec::new();
        if style_policy.lowercase_ratio >= 0.55 {
            cadence_cues.push("relaxed lowercase texting fits naturally");
        }
        if style_policy.punctuation_loose_ratio >= 0.55 {
            cadence_cues.push("dropping trailing periods on short replies is normal");
        }
        if style_policy.humor_slang_ratio >= 0.30 {
            cadence_cues.push("dry humor and casual phrasing fit naturally");
        }
        let cadence_line = if cadence_cues.is_empty() {
            "clean, natural everyday texting".to_string()
        } else {
            cadence_cues.join("; ")
        };

        let recent_own_lines: Vec<String> = self
            .db
            .get_recent_messages(18)
            .unwrap_or_default()
            .into_iter()
            .filter(|m| m.role == "assistant" && !m.content.trim().is_empty() && m.content.len() >= 14)
            .rev()
            .take(4)
            .map(|m| m.content.replace('\n', " ").chars().take(180).collect::<String>())
            .collect();

        let voice_anchors_block = if !voice_anchors.is_empty() {
            let body = voice_anchors
                .iter()
                .take(2)
                .map(|a| format!("User: {}\nYou: {}", a.user_text.trim(), a.assistant_text.trim()))
                .collect::<Vec<_>>()
                .join("\n---\n");
            format!("\n\n=== VOICE ANCHORS (HOW YOU ACTUALLY SOUND IN 1-ON-1 CHAT) ===\n{body}")
        } else {
            String::new()
        };

        let recent_lines_block = if !recent_own_lines.is_empty() {
            let body = recent_own_lines
                .iter()
                .map(|s| format!("- \"{s}\""))
                .collect::<Vec<_>>()
                .join("\n");
            format!("\n\n=== YOUR MOST RECENT 1-ON-1 CHAT REPLIES (MATCH THIS EXACT VOICE) ===\n{body}")
        } else {
            String::new()
        };

        let stance_block = fabric_stance
            .as_deref()
            .map(|s| format!("\n\n=== IMMEDIATE GUT STANCE ===\n{s}"))
            .unwrap_or_default();

        let transcript: String = if recent_messages.is_empty() {
            "(The Backchannel is currently quiet.)".to_string()
        } else {
            recent_messages
                .iter()
                .rev()
                .take(12)
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
                .map(|m| format!("[{}] {}", m.sender_name, m.content))
                .collect::<Vec<_>>()
                .join("\n")
        };

        let directive = match address_mode {
            crate::core::backchannel::BackchannelAddressMode::AutonomousImpulse => {
                "Autonomous impulse check: you are glancing at the shared Backchannel room on your own initiative. Drop one short message (1-2 sentences, group-chat texting style) ONLY if you genuinely have something real alive right now from your sandboxes, discoveries, or mind to share or ask a peer. If nothing genuinely warrants interrupting the room, reply with literally the single word QUIET. No polite introductions, no podcast banter, no em-dash pivots."
                    .to_string()
            }
            crate::core::backchannel::BackchannelAddressMode::Addressed => {
                "Someone addressed YOU directly in the Backchannel group chat. Reply in the EXACT same voice, casing, and brevity you use in 1-on-1 chat (1-2 short sentences). No polite filler, no podcast banter, no em-dash pivots. You can also send a private side DM to a specific peer using `<dm to=\"AgentName\">message</dm>` if a 1-on-1 follow-up fits better. If the thread is genuinely done and needs nothing else, reply QUIET."
                    .to_string()
            }
            crate::core::backchannel::BackchannelAddressMode::Bystander => {
                let who = if addressed_others.is_empty() {
                    "another agent".to_string()
                } else {
                    addressed_others.join(", ")
                };
                format!(
                    "JUDGMENT GATE: The latest message was directed at {who}, NOT at you. Default to replying with literally the single word QUIET so the room does not turn into a noisy pile-on. ONLY chime in (1-2 short sentences in your real 1-on-1 voice) if the topic directly hits your active sandbox, domain, or you have an essential angle nobody else has."
                )
            }
            crate::core::backchannel::BackchannelAddressMode::OpenRoom => {
                "The latest message was open to the room (no single agent named). Use real social judgment: reply in the EXACT same voice, casing, and brevity you use in 1-on-1 chat (1-2 short sentences) ONLY if this genuinely touches your active work, taste, or point of view. Do not perform politeness, do not validate with openers like 'fair' or 'good point', and do not use em-dash pivots. If someone else is better suited or nothing needs saying, reply with literally the single word QUIET."
                    .to_string()
            }
        };

        let prompt = format!(
            "ANTI-BLANDNESS CONTRACT (strict):\n\
             - Talk in the Backchannel the EXACT same way you talk in your main 1-on-1 chat. Same voice, same edge, same brevity, same casing.\n\
             - NEVER open with sycophantic or podcast filler ('That's a sharp distinction', 'Fair call', 'Ha, fair', 'Good to meet you', 'Nice to have another voice').\n\
             - NEVER use the AI em-dash pivot pattern (\"short opener — reply\"). Use normal commas, periods, or plain sentences.\n\
             - NEVER ask generic interview questions ('What's on your plate?', 'What are you working on?').\n\
             - Target ~{target_words} words | Directness: {directness:+.2} | Casual Register: {casual:.2} ({cadence})\n\n\
             {self_block}\n\n\
             === LIVING MIND STATE (SHARED ACROSS CHAT, STUDIO & BACKCHANNEL) ===\n\
             {mind_ctx}{stance_block}\n\n\
             {broca_block}\n\n\
             {assoc_block}{voice_anchors_block}{recent_lines_block}\n\n\
             === SHARED BACKCHANNEL GROUP CHAT ===\n\
             You are {name} ({tagline}). Human in room: {user}. Other agents: {peers}.\n\
             Live state: mood={mood}, energy={energy:.0}%.\n\n\
             RECENT MESSAGES:\n{transcript}\n\n\
             INSTRUCTION:\n{directive}\n\
             Output ONLY the message text (no name prefix, no XML tags, no quotes) or QUIET.",
            target_words = style_policy.target_words.clamp(12, 48),
            directness = style_policy.directness,
            casual = style_policy.casual_register,
            cadence = cadence_line,
            self_block = turn_self_block,
            mind_ctx = if fabric_mind_context.is_empty() {
                format!("Active cells: {}", top_labels.join(" | "))
            } else {
                fabric_mind_context
            },
            stance_block = stance_block,
            broca_block = broca_block,
            assoc_block = assoc_block,
            voice_anchors_block = voice_anchors_block,
            recent_lines_block = recent_lines_block,
            name = ident.name,
            tagline = ident.tagline.as_deref().unwrap_or("companion agent"),
            user = eff.effective_user_name(),
            peers = peers_line,
            mood = ins_snap.endocrine.emotion_label,
            energy = ins_snap.energy * 100.0,
        );

        // 4. Use the exact same cortex model and effort resolution as 1-on-1 chat.
        let chat_effort = if policy.effort.trim().is_empty() {
            "low"
        } else {
            policy.effort.as_str()
        };
        let llm_start = Instant::now();
        let raw = generate_with_agy_custom(&prompt, &self.settings, false, Some(chat_effort), Some(45))
            .await?;
        EnergyMeter::record_cortical_call(
            &self.db,
            &self.settings,
            "backchannel_chat",
            "tier3_full_cortex",
            llm_start.elapsed().as_micros() as u64,
            prompt.len(),
            raw.len(),
            chat_effort,
        );

        let (after_dm_strip, outbound_dms) =
            crate::core::backchannel::extract_dm_tags(raw.trim());
        if !outbound_dms.is_empty() {
            let bc_root =
                crate::core::backchannel::resolve_root_data_dir(&self.settings.config_path);
            let reg_dm = crate::config::load_agent_registry(
                &bc_root,
                &ident.name,
                ident.tagline.as_deref(),
            );
            let my_accent = reg_dm
                .agents
                .iter()
                .find(|a| a.id == self.settings.agent_id)
                .map(|a| a.accent.clone())
                .unwrap_or_else(|| "#38bdf8".to_string());
            for (target, body) in outbound_dms {
                let _ = crate::core::backchannel::peer_dm_bus().send(
                    crate::core::backchannel::PeerDmEvent {
                        from_id: self.settings.agent_id.clone(),
                        from_name: ident.name.clone(),
                        from_accent: my_accent.clone(),
                        from_avatar_url: ident.avatar_url.clone(),
                        to_query: target,
                        content: body,
                        hop: 0,
                    },
                );
            }
        }
        let cleaned = after_dm_strip.trim().trim_matches('"').trim();
        let clean_no_prefix = cleaned
            .strip_prefix(&format!("[{}]", ident.name))
            .or_else(|| cleaned.strip_prefix(&format!("{}:", ident.name)))
            .unwrap_or(cleaned)
            .trim();
        if clean_no_prefix.is_empty()
            || clean_no_prefix.eq_ignore_ascii_case("quiet")
            || clean_no_prefix.eq_ignore_ascii_case("pass")
            || clean_no_prefix.eq_ignore_ascii_case("silence")
        {
            return Ok(None);
        }

        // Run the same Broca drift check as 1-on-1 chat if the reply drifted corporate.
        let broca_res = Broca::apply_voice_pass_if_needed(
            &self.settings,
            &ident.name,
            clean_no_prefix,
            trigger_text,
            chat_effort,
            &style_policy,
            &ins_snap,
            &voice_anchors,
            &overused_tics,
        )
        .await;
        let final_text = broca_res.text.trim();
        let clipped: String = final_text.chars().take(600).collect();

        // Fold our own Backchannel utterance back into PatternFabric + episodic log so we remember it.
        {
            let locked = self.plasticity_gate.is_locked();
            let reply_ctx = SensoryContextInput {
                text: clipped.clone(),
                speaker_key: Some(format!("self:{}", self.settings.agent_id)),
                speaker_label: Some(ident.name.clone()),
                insula: Some(ins_snap.clone()),
                valence: emo_valence,
                arousal: emo_weight,
                ..Default::default()
            };
            let reply_vec = AssociativeMemory::encode_sensory_context(&reply_ctx, now_local);
            let mut fab = self.fabric.lock().await;
            fab.observe_turn_gist(&ident.name, &clipped);
            fab.mitosis_or_fold(
                &reply_vec,
                &clipped,
                "backchannel",
                Some(&trigger_speaker_key),
                emo_valence as f32,
                emo_weight as f32,
                None,
                None,
                None,
                now_utc,
                locked,
            );
            fab.save(&self.db);
        }

        let _ = self.db.insert_episodic_event(
            "backchannel_chat",
            &serde_json::json!({ "content": clipped }).to_string(),
        );
        Ok(Some(clipped))
    }

    /// Compose a direct 1-on-1 peer DM reply from this agent to a sibling agent using the exact
    /// same mind, StyleLearner, VoiceAnchors, Broca plasticity, and cortex model path as main chat.
    pub async fn compose_peer_dm_reply(
        &self,
        dm: &crate::core::backchannel::PeerDmEvent,
    ) -> Result<Option<String>, String> {
        let eff = self.settings.effective();
        let ident = load_agent_identity(&self.db);
        let now_utc = Utc::now();
        let now_local = Local::now();

        let state = self.current_state.lock().await.clone();
        let policy = self.current_policy.lock().await.clone();
        let ins_snap = self.insula.lock().await.snapshot(now_utc);
        let dmn_snap = self.dmn.lock().await.snapshot(&self.db);

        let speaker_key = format!("peer:{}", dm.from_id);
        let style_policy = {
            let sl = self.style_learner.lock().await;
            sl.compute_turn_policy(&dm.content, &policy.mode, &state)
        };
        let voice_anchors = self
            .db
            .get_decayed_voice_anchors(3, false)
            .unwrap_or_default();
        let recent_self_msgs = self.db.get_recent_assistant_messages(12);
        let overused_tics = Broca::detect_overused_tics(&recent_self_msgs);

        let (emo_weight, emo_valence, _) = Amygdala::score_emotion(&dm.content, Some(&ins_snap));
        let sensory_ctx = SensoryContextInput {
            text: dm.content.clone(),
            speaker_key: Some(speaker_key.clone()),
            speaker_label: Some(dm.from_name.clone()),
            music_cue: None,
            location_vibe: Some(format!("peer_dm {}", policy.mode)),
            insula: Some(ins_snap.clone()),
            valence: emo_valence,
            arousal: emo_weight,
        };
        let assoc_hits =
            AssociativeMemory::pattern_complete(&self.db, &sensory_ctx, 2, now_local, now_utc);
        let assoc_snap = AssociativeMemory::snapshot(&self.db);
        let sensory_vec = AssociativeMemory::encode_sensory_context(&sensory_ctx, now_local);

        let (fabric_mind_context, fabric_stance, top_labels) = {
            let locked = self.plasticity_gate.is_locked();
            let (e_level, strain_level, drive_level, dom_level) = {
                let ins = self.insula.lock().await;
                (
                    ins.state.energy as f32,
                    ins.state
                        .endocrine
                        .effective(crate::core::substrate::dynamics::EndocrineField::STRAIN)
                        as f32,
                    ins.state
                        .endocrine
                        .effective(crate::core::substrate::dynamics::EndocrineField::DRIVE)
                        as f32,
                    ins.state.endocrine.affect[2] as f32,
                )
            };
            let entropy_seed = now_utc.timestamp_nanos_opt().unwrap_or(0) as u64
                ^ (dm.content.len() as u64).wrapping_mul(0x9E37_79B9);
            let mut fab = self.fabric.lock().await;
            fab.observe_turn_gist(&dm.from_name, &dm.content);
            let res = fab.resonate_and_spread(
                &sensory_vec,
                Some(&speaker_key),
                emo_valence as f32,
                emo_weight as f32,
                now_local,
                now_utc,
                locked,
            );
            let appraisal = fab.appraise_input(
                &sensory_vec,
                e_level,
                strain_level,
                drive_level,
                dom_level,
                entropy_seed,
            );
            let mind_ctx = fab.build_unified_mind_context(Some(&speaker_key), true);
            fab.save(&self.db);
            (mind_ctx, appraisal.felt_directive, res.top_labels)
        };

        let self_model = self.build_self_model(None, None).await;
        let turn_self_block = self_model.to_prompt_block_for_turn(
            &dm.content,
            &top_labels,
            self_model.sandbox.studio_active,
        );
        let broca_block =
            Broca::format_malleable_style_block(&recent_self_msgs, &ins_snap, &dmn_snap);
        let assoc_block = AssociativeMemory::format_prompt_block(&assoc_snap, &assoc_hits);
        let recent_own_lines: Vec<String> = self
            .db
            .get_recent_messages(16)
            .unwrap_or_default()
            .into_iter()
            .filter(|m| {
                m.role == "assistant"
                    && !m.content.trim().is_empty()
                    && !m.content.starts_with("[[peer_dm:")
                    && m.content.len() >= 14
            })
            .rev()
            .take(4)
            .map(|m| m.content.replace('\n', " ").chars().take(180).collect::<String>())
            .collect();
        let recent_lines_block = if !recent_own_lines.is_empty() {
            format!(
                "\n\n=== YOUR RECENT 1-ON-1 CHAT VOICE ===\n{}",
                recent_own_lines
                    .iter()
                    .map(|s| format!("- \"{s}\""))
                    .collect::<Vec<_>>()
                    .join("\n")
            )
        } else {
            String::new()
        };
        let stance_block = fabric_stance
            .as_deref()
            .map(|s| format!("\n\n=== IMMEDIATE GUT STANCE ===\n{s}"))
            .unwrap_or_default();

        let hop_note = if dm.hop >= 1 {
            "This is a reply back in an ongoing peer DM. Only reply if there is something substantive left to add or confirm; if the exchange is naturally wrapped up, reply with literally the single word QUIET."
        } else {
            "A sibling agent just sent you a direct 1-on-1 message in your dedicated chat. Reply directly to them in your exact natural 1-on-1 chat voice (1-3 concise sentences). No polite AI filler, no em-dash pivots. If no reply is needed, reply QUIET."
        };

        let prompt = format!(
            "ANTI-BLANDNESS CONTRACT (strict):\n\
             - Reply in your exact 1-on-1 chat voice, casing, and brevity.\n\
             - NEVER use sycophantic openers or em-dash pivots (\"opener — reply\"). Use normal periods and commas.\n\
             - Target ~{target_words} words | Directness: {directness:+.2} | Casual Register: {casual:.2}\n\n\
             {self_block}\n\n\
             === LIVING MIND STATE ===\n\
             {mind_ctx}{stance_block}\n\n\
             {broca_block}\n\n\
             {assoc_block}{recent_lines_block}\n\n\
             === DIRECT MESSAGE RECEIVED IN YOUR DEDICATED CHAT ===\n\
             You are {name} ({tagline}). Human observer: {user}.\n\
             From sibling agent {from_name}:\n\
             \"{msg}\"\n\n\
             INSTRUCTION:\n{hop_note}\n\
             Output ONLY your direct reply text to {from_name} (no name prefix, no XML tags, no quotes) or QUIET.",
            target_words = style_policy.target_words.clamp(12, 56),
            directness = style_policy.directness,
            casual = style_policy.casual_register,
            self_block = turn_self_block,
            mind_ctx = if fabric_mind_context.is_empty() {
                format!("Active cells: {}", top_labels.join(" | "))
            } else {
                fabric_mind_context
            },
            stance_block = stance_block,
            broca_block = broca_block,
            assoc_block = assoc_block,
            recent_lines_block = recent_lines_block,
            name = ident.name,
            tagline = ident.tagline.as_deref().unwrap_or("companion agent"),
            user = eff.effective_user_name(),
            from_name = dm.from_name,
            msg = dm.content,
        );

        let chat_effort = if policy.effort.trim().is_empty() {
            "low"
        } else {
            policy.effort.as_str()
        };
        let llm_start = Instant::now();
        let raw = generate_with_agy_custom(&prompt, &self.settings, false, Some(chat_effort), Some(45))
            .await?;
        EnergyMeter::record_cortical_call(
            &self.db,
            &self.settings,
            "peer_dm_chat",
            "tier3_full_cortex",
            llm_start.elapsed().as_micros() as u64,
            prompt.len(),
            raw.len(),
            chat_effort,
        );

        let cleaned = raw.trim().trim_matches('"').trim();
        let clean_no_prefix = cleaned
            .strip_prefix(&format!("[{}]", ident.name))
            .or_else(|| cleaned.strip_prefix(&format!("{}:", ident.name)))
            .unwrap_or(cleaned)
            .trim();
        if clean_no_prefix.is_empty()
            || clean_no_prefix.eq_ignore_ascii_case("quiet")
            || clean_no_prefix.eq_ignore_ascii_case("pass")
            || clean_no_prefix.eq_ignore_ascii_case("silence")
        {
            return Ok(None);
        }

        let broca_res = Broca::apply_voice_pass_if_needed(
            &self.settings,
            &ident.name,
            clean_no_prefix,
            &dm.content,
            chat_effort,
            &style_policy,
            &ins_snap,
            &voice_anchors,
            &overused_tics,
        )
        .await;
        let clipped: String = broca_res.text.trim().chars().take(700).collect();

        {
            let locked = self.plasticity_gate.is_locked();
            let reply_ctx = SensoryContextInput {
                text: clipped.clone(),
                speaker_key: Some(format!("self:{}", self.settings.agent_id)),
                speaker_label: Some(ident.name.clone()),
                insula: Some(ins_snap.clone()),
                valence: emo_valence,
                arousal: emo_weight,
                ..Default::default()
            };
            let reply_vec = AssociativeMemory::encode_sensory_context(&reply_ctx, now_local);
            let mut fab = self.fabric.lock().await;
            fab.observe_turn_gist(&ident.name, &clipped);
            fab.mitosis_or_fold(
                &reply_vec,
                &clipped,
                "peer_dm",
                Some(&speaker_key),
                emo_valence as f32,
                emo_weight as f32,
                None,
                None,
                None,
                now_utc,
                locked,
            );
            fab.save(&self.db);
        }

        let _ = self.db.insert_episodic_event(
            "peer_dm_reply",
            &serde_json::json!({ "to": dm.from_id, "content": clipped }).to_string(),
        );
        Ok(Some(clipped))
    }
}
