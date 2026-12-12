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
    pub async fn process_user_message(
        &self,
        text: &str,
        app: Option<tauri::AppHandle>,
    ) -> Result<ChatReply, String> {
        self.process_message_internal(text, app, None, None, false)
            .await
    }

    /// 100% Local Voice Mode turn:
    /// 1. Extracts a pure-Rust 64-D acoustic voiceprint from `pcm16_base64` (if provided) and
    ///    identifies returning speakers vs. novel unfamiliar voices in <5ms.
    /// 2. Runs the full living brain (Working Memory, Associative pattern completion, Insula,
    ///    Amygdala, DMN, HarnessSelfModel) in concise spoken-voice mode.
    /// 3. Synthesizes natural local macOS audio (`say` -> `afconvert` M4A, cadence modulated by
    ///    Insula) with ZERO cloud audio billing.
    pub async fn process_voice_turn(
        &self,
        req: VoiceTurnRequest,
    ) -> Result<VoiceTurnResponse, String> {
        let transcript = req.transcript.trim().to_string();
        if transcript.is_empty() {
            return Err("Voice transcript cannot be empty".to_string());
        }
        let mut turn_activations: Vec<BrainActivationEvent> = Vec::new();
        let now_utc = Utc::now();

        // 1. Acoustic Voiceprint Speaker Identification (pure Rust, <5ms, 0 cloud cost)
        let speaker_match = if let Some(ref b64) = req.pcm16_base64 {
            if !b64.trim().is_empty() {
                match decode_pcm16_base64(b64)
                    .and_then(|pcm| AssociativeMemory::extract_voiceprint_from_pcm16(&pcm, req.sample_rate))
                    .and_then(|vp| {
                        AssociativeMemory::identify_or_enroll_speaker(
                            &self.db,
                            &vp,
                            req.speaker_name_hint.as_deref(),
                            now_utc,
                        )
                    }) {
                    Ok(matched) => {
                        let ev = if matched.is_novel {
                            {
                                let mut ins = self.insula.lock().await;
                                ins.on_emotional_stimulus("awe", 0.55, 0.55);
                                if let Ok(json) = serde_json::to_string(&ins.state) {
                                    let _ = self.db.set_kv(INSULA_STATE_KV_KEY, &json);
                                }
                            }
                            self.emit_activation(
                                "voiceprint",
                                0.94,
                                0.40,
                                format!("Novel voice detected: {}", matched.label),
                                format!("New speaker cluster {} enrolled (curiosity/attention spike)", matched.key),
                            )
                            .await
                        } else {
                            {
                                let mut ins = self.insula.lock().await;
                                ins.on_comfort_ritual(0.65, now_utc);
                                ins.on_emotional_stimulus("warmth", 0.65, 0.55);
                                if let Ok(json) = serde_json::to_string(&ins.state) {
                                    let _ = self.db.set_kv(INSULA_STATE_KV_KEY, &json);
                                }
                            }
                            self.emit_activation(
                                "voiceprint",
                                (0.65 + matched.similarity * 0.35).clamp(0.65, 1.0),
                                matched.valence,
                                format!("Familiar voice: {}", matched.label),
                                format!(
                                    "sim {:.0}% · seen {}x · trust {:.0}%",
                                    matched.similarity * 100.0,
                                    matched.familiarity_count,
                                    matched.trust * 100.0
                                ),
                            )
                            .await
                        };
                        turn_activations.push(ev);
                        Some(matched)
                    }
                    Err(err) => {
                        warn!("Voiceprint skipped: {err}");
                        None
                    }
                }
            } else {
                None
            }
        } else {
            None
        };

        let spk_key = speaker_match.as_ref().map(|m| m.key.as_str());
        let spk_label = speaker_match
            .as_ref()
            .map(|m| m.label.as_str())
            .or(req.speaker_name_hint.as_deref());

        let reply = self
            .process_message_internal(&transcript, None, spk_key, spk_label, true)
            .await?;

        let reply_text = if reply.text.trim().is_empty() {
            "Got it.".to_string()
        } else {
            reply.text.clone()
        };

        // 3. Local macOS Speech Synthesis modulated by Insula (0 cloud billing)
        let insula_snap = self.insula.lock().await.snapshot(Utc::now());
        let has_spoken_words = !crate::core::voice::clean_for_speech(&reply_text).is_empty();
        let (audio_base64, audio_mime, voice_name, speech_rate_wpm) = if req.skip_tts || !has_spoken_words {
            (
                None,
                None,
                "local-silent".to_string(),
                crate::core::voice::insula_speech_rate_wpm(&insula_snap),
            )
        } else {
            match synthesize_local_speech_m4a(&reply_text, &insula_snap, req.voice.as_deref()).await {
                Ok((b64, mime, voice, rate)) => (Some(b64), Some(mime), voice, rate),
                Err(err) => {
                    warn!("Local TTS failed (returning text only): {err}");
                    (
                        None,
                        None,
                        "unavailable".to_string(),
                        crate::core::voice::insula_speech_rate_wpm(&insula_snap),
                    )
                }
            }
        };

        // Include recent activations from this turn
        let recent = self.get_recent_activations(6).await;
        for ev in recent {
            if !turn_activations
                .iter()
                .any(|x| x.organ == ev.organ && x.label == ev.label)
            {
                turn_activations.push(ev);
            }
        }

        Ok(VoiceTurnResponse {
            reply_text,
            audio_base64,
            audio_mime,
            voice_name,
            speech_rate_wpm,
            speaker: speaker_match,
            activations: turn_activations,
        })
    }

    async fn process_message_internal(
        &self,
        text: &str,
        app: Option<tauri::AppHandle>,
        speaker_key: Option<&str>,
        speaker_label: Option<&str>,
        voice_mode: bool,
    ) -> Result<ChatReply, String> {
        let user_text = text.trim();
        if user_text.is_empty() {
            return Err("Message cannot be empty".to_string());
        }

        if user_text.eq_ignore_ascii_case("/stop") || user_text.eq_ignore_ascii_case("/stop studio") {
            let state = self.current_state.lock().await.clone();
            let policy = self.current_policy.lock().await.clone();
            let stopped = self.stop_creative_studio_loop().await;
            let studio_title = self
                .studio_status
                .lock()
                .await
                .title
                .clone()
                .unwrap_or_else(|| "Creative Studio".to_string());
            let msg = if stopped {
                format_action_card(
                    "studio_halt",
                    &studio_title,
                    Some("Halted studio build session"),
                    None,
                )
            } else {
                "No creative studio loop is currently running.".to_string()
            };
            let _ = self.db.insert_chat_message("user", user_text, None, false);
            let _ = self
                .db
                .insert_chat_message("assistant", &msg, Some("Creative Studio"), false);
            let _ = self
                .emit_activation("chat_sync", 0.9, 0.0, "stop_studio", "synced")
                .await;
            return Ok(ChatReply {
                text: msg.clone(),
                bubbles: vec![msg],
                state,
                policy,
                silent_closure: false,
            });
        }

        let mut state = self.current_state.lock().await.clone();
        state.plasticity_locked = self.plasticity_gate.is_locked();
        let thalamus = self.current_thalamus.lock().await.clone();
        let latest_tick = self.db.get_latest_telemetry_tick().unwrap_or(None);

        // Zero-token natural-language vibe correction ("actually I'm locked in", "I'm fried", etc.)
        if let Some(reported_vibe) = VibeLearner::detect_self_reported_vibe(user_text) {
            let _ = self.correct_vibe(reported_vibe).await;
        }
        let policy = self.current_policy.lock().await.clone();

        // Update continuous StyleLearner from user's cadence & score previous assistant engagement
        let (style_policy, had_recent_assistant) = {
            let mut sl = self.style_learner.lock().await;
            let recent_asst = sl
                .state
                .last_assistant_at
                .map(|t| (Utc::now() - t).num_minutes().abs() <= 30)
                .unwrap_or(false);
            let engagement =
                sl.observe_user_turn(user_text, &policy.mode, Utc::now(), state.plasticity_locked);
            if engagement.abs() >= 0.2 {
                let _ = self.db.adjust_latest_assistant_engagement(engagement);
            }
            if let Ok(json) = serde_json::to_string(&sl.state) {
                let _ = self.db.set_kv(STYLE_LEARNER_KV_KEY, &json);
            }
            (sl.compute_turn_policy(user_text, &policy.mode, &state), recent_asst)
        };

        // Cancel any pending post-reply follow-up immediately when the user speaks again!
        let my_followup_gen = self
            .followup_generation
            .fetch_add(1, Ordering::SeqCst)
            + 1;

        // Update Mote's own Insula + Endocrine/PAD affect on incoming chat turn!
        {
            let mut ins = self.insula.lock().await;
            let pre_snap = ins.snapshot(Utc::now());
            ins.on_chat_turn(user_text, Utc::now());
            let (emo_w, emo_val, emo_tag) = Amygdala::score_emotion(user_text, Some(&pre_snap));
            ins.on_emotional_stimulus(emo_tag, emo_val, emo_w);
            if let Ok(json) = serde_json::to_string(&ins.state) {
                let _ = self.db.set_kv(INSULA_STATE_KV_KEY, &json);
            }
        }

        // Update Learned Circadian Social Rhythm (0 tokens)
        {
            let mut sr = self.social_rhythm.lock().await;
            sr.observe_user_interaction(Local::now(), Utc::now(), state.plasticity_locked);
            if let Ok(json) = serde_json::to_string(&sr.state) {
                let _ = self.db.set_kv(SOCIAL_RHYTHM_KV_KEY, &json);
            }
        }

        // Zero-token Conversational Closure Gate: let the user naturally have the last word
        // on terminal acknowledgments/sign-offs in text chat (in live voice calls, always respond!).
        let closure_start = Instant::now();
        if !voice_mode && StyleLearner::is_terminal_closure(user_text, had_recent_assistant) {
            let _ = self.db.insert_chat_message("user", user_text, None, false);
            let _ = self
                .emit_activation("chat_sync", 0.9, 0.0, "user_message", "synced")
                .await;
            EnergyMeter::record_blocked_wakeup(
                &self.db,
                &self.settings,
                "conversational_closure_gate",
                closure_start.elapsed().as_micros() as u64,
            );
            info!("Conversational Closure Gate: terminal ack detected — letting user have the last word (0 tokens).");
            return Ok(ChatReply {
                text: String::new(),
                bubbles: Vec::new(),
                state,
                policy,
                silent_closure: true,
            });
        }

        // Extract 0-token interest seeds into Subcore's Interest Graph
        {
            let mut cur = self.curiosity.lock().await;
            if cur.absorb_chat_seeds(&self.db, user_text, state.plasticity_locked) > 0 {
                if let Ok(json) = serde_json::to_string(&cur.state) {
                    let _ = self.db.set_kv(CURIOSITY_STATE_KV_KEY, &json);
                }
            }
        }

        let recent_events = self.db.get_recent_events(5).unwrap_or_default();
        let recent_messages = self.db.get_recent_messages(6).unwrap_or_default();
        let voice_anchors = self
            .db
            .get_decayed_voice_anchors(3, style_policy.turn_register == "deep_work")
            .unwrap_or_default();
        let recent_assistant_msgs = self.db.get_recent_assistant_messages(15);
        let overused_tics = Broca::detect_overused_tics(&recent_assistant_msgs);
        let relevant_experience = self
            .db
            .find_relevant_unshared_experience(user_text)
            .ok()
            .flatten();
        let recent_workouts: Vec<String> = self
            .db
            .get_kv(RECENT_WORKOUTS_KV_KEY)
            .ok()
            .flatten()
            .and_then(|raw| serde_json::from_str(&raw).ok())
            .unwrap_or_default();

        // Implicit Basal Ganglia positive reward if user engages right after a proactive nudge
        {
            let mut bg = self.basal_ganglia.lock().await;
            if bg.observe_user_engagement(Utc::now(), state.plasticity_locked) {
                if let Ok(json) = serde_json::to_string(&bg.state) {
                    let _ = self.db.set_kv(BASAL_GANGLIA_KV_KEY, &json);
                }
                *self.current_bg.lock().await = bg.snapshot();
            }
        }

        let _ = self.db.insert_chat_message("user", user_text, None, false);
        self.chat_in_flight.store(true, Ordering::SeqCst);
        let _ = self
            .emit_activation("chat_sync", 0.9, 0.0, "user_message", "synced")
            .await;
        struct ChatInFlightGuard {
            flag: Arc<AtomicBool>,
            tx: tokio::sync::broadcast::Sender<BrainActivationEvent>,
        }
        impl Drop for ChatInFlightGuard {
            fn drop(&mut self) {
                self.flag.store(false, Ordering::SeqCst);
                let _ = self.tx.send(BrainActivationEvent {
                    timestamp: Utc::now(),
                    organ: "chat_sync".to_string(),
                    intensity: 0.9,
                    valence: 0.0,
                    label: "turn_complete".to_string(),
                    detail: "synced".to_string(),
                });
            }
        }
        let _chat_guard = ChatInFlightGuard {
            flag: self.chat_in_flight.clone(),
            tx: self.brain_tx.clone(),
        };

        // Zero-token selective retrieval (persona_memory + <=2 Topic Dossiers + <=1 Skill + <=3 FTS5 hits)
        let mem_start = Instant::now();
        let retrieved = retrieve_selective_context(&self.settings, &self.db, user_text, &thalamus);
        EnergyMeter::record_subcortical_op(
            &self.db,
            &self.settings,
            "selective_memory_fts",
            "tier1_subcortical",
            mem_start.elapsed().as_micros() as u64,
        );

        // Build live HarnessSelfModel (proprioceptive source of truth for identity, senses,
        // actuators, sandbox, Studio, playlist, and real boundaries).
        // In live voice mode, use cached now-playing & skip subprocess probes to cut turn latency.
        let live_music = if voice_mode {
            load_now_playing(&self.db)
        } else {
            resolve_live_now_playing(&self.db).await
        };
        let now_utc_turn = Utc::now();
        let now_local_turn = Local::now();
        let insula_for_ctx = self.insula.lock().await.snapshot(now_utc_turn);
        let (turn_emo_weight, turn_valence, turn_emo_tag) =
            Amygdala::score_emotion(user_text, Some(&insula_for_ctx));
        let music_cue_str = live_music.as_ref().and_then(|np| {
            if np.is_playing {
                np.title.as_deref().map(|t| match np.artist.as_deref() {
                    Some(a) if !a.is_empty() => format!("{a} {t}"),
                    _ => t.to_string(),
                })
            } else {
                None
            }
        });
        let eff_speaker_label = speaker_label.unwrap_or("Primary User");
        let eff_speaker_key = speaker_key.unwrap_or("source:primary_user");

        // Unified Working Memory lives directly in PatternFabric's live activation state
        {
            let mut fab = self.fabric.lock().await;
            fab.observe_turn_gist(eff_speaker_label, user_text);
        }

        // Sensory-Context Associative Pattern Completion ("Strawberry Scent" recall in <1ms)
        let loc_str = thalamus
            .ios_state
            .as_ref()
            .and_then(|s| s.location_context.as_deref())
            .unwrap_or(&thalamus.solar_phase);
        let sensory_ctx = SensoryContextInput {
            text: user_text.to_string(),
            speaker_key: Some(eff_speaker_key.to_string()),
            speaker_label: Some(eff_speaker_label.to_string()),
            music_cue: music_cue_str.clone(),
            location_vibe: Some(format!("{loc_str} {}", policy.mode)),
            insula: Some(insula_for_ctx.clone()),
            valence: turn_valence,
            arousal: turn_emo_weight,
        };
        let assoc_hits =
            AssociativeMemory::pattern_complete(&self.db, &sensory_ctx, 3, now_local_turn, now_utc_turn);
        let turn_sensory_vec = AssociativeMemory::encode_sensory_context(&sensory_ctx, now_local_turn);
        let (fabric_res, fabric_appraisal) = {
            let locked = self.plasticity_gate.is_locked();
            let (e_level, strain_level, drive_level, dom_level) = {
                let ins = self.insula.lock().await;
                (
                    ins.state.energy as f32,
                    ins.state.endocrine.effective(crate::core::substrate::dynamics::EndocrineField::STRAIN) as f32,
                    ins.state.endocrine.effective(crate::core::substrate::dynamics::EndocrineField::DRIVE) as f32,
                    ins.state.endocrine.affect[2] as f32,
                )
            };
            let entropy_seed = now_utc_turn.timestamp_nanos_opt().unwrap_or(0) as u64
                ^ (user_text.len() as u64).wrapping_mul(0x9E37_79B9);
            let mut fab = self.fabric.lock().await;
            let res = fab.resonate_and_spread(
                &turn_sensory_vec,
                Some(eff_speaker_key),
                turn_valence as f32,
                turn_emo_weight as f32,
                now_local_turn,
                now_utc_turn,
                locked,
            );
            let appraisal = fab.appraise_input(
                &turn_sensory_vec,
                e_level,
                strain_level,
                drive_level,
                dom_level,
                entropy_seed,
            );
            fab.save(&self.db);
            (res, appraisal)
        };
        // Pre-reply physical chemistry shift: your words & lived clashes move EndocrineField BEFORE the LLM speaks!
        if fabric_appraisal.strain_delta.abs() >= 0.01 || fabric_appraisal.drive_delta.abs() >= 0.01 {
            let mut ins = self.insula.lock().await;
            let end = &mut ins.state.endocrine;
            end.levels[crate::core::substrate::dynamics::EndocrineField::STRAIN] =
                (end.levels[crate::core::substrate::dynamics::EndocrineField::STRAIN]
                    + fabric_appraisal.strain_delta as f64)
                    .clamp(0.0, 1.0);
            end.levels[crate::core::substrate::dynamics::EndocrineField::DRIVE] =
                (end.levels[crate::core::substrate::dynamics::EndocrineField::DRIVE]
                    + fabric_appraisal.drive_delta as f64)
                    .clamp(0.0, 1.0);
            if fabric_appraisal.stance == "push_back" || fabric_appraisal.stance == "stonewall" {
                end.affect[2] = (end.affect[2] + 0.14).clamp(-1.0, 1.0); // real dominance lift
            }
            if let Ok(json) = serde_json::to_string(&ins.state) {
                let _ = self.db.set_kv(INSULA_STATE_KV_KEY, &json);
            }
        }
        if fabric_appraisal.felt_directive.is_some() {
            self.emit_activation(
                "fabric",
                (0.70 + fabric_appraisal.conviction as f64 * 0.25).clamp(0.70, 0.96),
                fabric_appraisal.alignment as f64,
                format!("Pre-reply stance: {}", fabric_appraisal.stance),
                fabric_appraisal
                    .anchor_labels
                    .first()
                    .cloned()
                    .unwrap_or_else(|| format!("alignment {:+.2}", fabric_appraisal.alignment)),
            )
            .await;
        }
        let fabric_mind_context = self
            .fabric
            .lock()
            .await
            .build_unified_mind_context(Some(eff_speaker_key), true);

        // General Hebbian Reconsolidation: whenever an emotionally charged turn recalls a memory
        // (via AssociativeMemory OR PatternFabric) produced by a past autonomous action, propagate
        // the reconsolidated valence back into `ActionValueField` at the original conjunctive state!
        {
            let locked = self.plasticity_gate.is_locked();
            let recon_events: Vec<(String, f64, String)> = {
                let mut ins = self.insula.lock().await;
                let mut evs = Vec::new();
                for hit in &assoc_hits {
                    if let Some((act, st, new_val)) = hit.reconsolidated_action.as_ref() {
                        ins.observe_outcome_at_features(act, st, *new_val, locked);
                        evs.push((act.clone(), *new_val, hit.summary.clone()));
                    }
                }
                for (act, st, new_val, lbl) in &fabric_res.reconsolidated_actions {
                    ins.observe_outcome_at_features(act, st, *new_val, locked);
                    evs.push((act.clone(), *new_val, lbl.clone()));
                }
                if !evs.is_empty() {
                    if let Ok(json) = serde_json::to_string(&ins.state) {
                        let _ = self.db.set_kv(INSULA_STATE_KV_KEY, &json);
                    }
                }
                evs
            };
            for (act, new_val, summary) in recon_events {
                self.emit_activation(
                    "fabric",
                    (0.70 + new_val.abs() * 0.28).clamp(0.70, 0.98),
                    new_val,
                    format!("Hebbian reconsolidation ({act} {new_val:+.2})"),
                    summary,
                )
                .await;
            }
        }
        if !fabric_res.active_cell_ids.is_empty() {
            let top_label = fabric_res
                .top_labels
                .first()
                .cloned()
                .unwrap_or_else(|| "Pattern resonance".to_string());
            self.emit_activation(
                "fabric",
                (0.62 + (1.0 - fabric_res.prediction_error as f64) * 0.34).clamp(0.60, 0.96),
                turn_valence,
                format!("Fabric resonance ({} cells)", fabric_res.active_cell_ids.len()),
                top_label,
            )
            .await;
        }
        if let Some(top_hit) = assoc_hits.first() {
            self.emit_activation(
                "associative",
                (0.58 + top_hit.similarity * 0.42).clamp(0.58, 1.0),
                top_hit.valence,
                format!("Sensory recall ({})", top_hit.cued_by),
                top_hit.summary.clone(),
            )
            .await;
        }
        if turn_emo_weight >= 0.45 {
            self.emit_activation(
                "amygdala",
                turn_emo_weight,
                turn_valence,
                format!("Salience: {turn_emo_tag}"),
                user_text.chars().take(100).collect::<String>(),
            )
            .await;
        }

        let totem_for_model = if !self.settings.mock_hardware && (!voice_mode || mentions_smart_home(user_text)) {
            tokio::time::timeout(
                std::time::Duration::from_millis(650),
                read_totem_snapshot(&self.settings),
            )
            .await
            .ok()
        } else {
            None
        };
        let self_model = self
            .build_self_model(live_music.as_ref(), totem_for_model.as_ref())
            .await;
        let turn_self_block = self_model.to_prompt_block_for_turn(
            user_text,
            &fabric_res.top_labels,
            self_model.sandbox.studio_active,
        );

        let mut prompt = build_modulated_prompt_with_self_model(
            user_text,
            &state,
            &policy,
            &style_policy,
            &thalamus,
            &retrieved,
            &voice_anchors,
            relevant_experience.as_ref(),
            latest_tick.as_ref(),
            &recent_workouts,
            &recent_events,
            &recent_messages,
            self.settings.mock_hardware,
            Some(&turn_self_block),
        );

        let dmn_for_reframe = self.dmn.lock().await.snapshot(&self.db);
        let agent_name_for_reframe = load_agent_identity(&self.db).name;
        let assoc_snap_for_prompt = AssociativeMemory::snapshot(&self.db);
        if !fabric_mind_context.is_empty() {
            prompt.push_str("\n\n=== LIVING MIND STATE (SHARED ACROSS CHAT, STUDIO & WORLD) ===\n");
            prompt.push_str(&fabric_mind_context);
            prompt.push_str("\n(You can hold a cue-triggered future intention with `<intend cue=\"short cue\">what to do</intend>`, hold a multi-day unresolved obsession that shouldn't close in one sitting with `<open_tension>what won't resolve overnight</open_tension>`, or dig older chat logs as a last-ditch recall with `<search_chat query=\"keywords\" />`.)");
        }
        let bc_root = crate::core::backchannel::resolve_root_data_dir(&self.settings.config_path);
        if let Some(bc_block) = crate::core::backchannel::format_backchannel_prompt_block(
            &bc_root,
            &self.settings.agent_id,
            &agent_name_for_reframe,
        ) {
            prompt.push_str("\n\n=== ");
            prompt.push_str(&bc_block);
        }

        // Last-Ditch Chat Archive Search (0 tokens when normal Fabric/Associative recall already hit!):
        // Fires automatically ONLY when fast recall missed (`prediction_error >= 0.45 && assoc_hits.is_empty()`)
        // OR when the user explicitly cues past conversation recall.
        let need_archive_dig =
            mentions_past_recall(user_text) || (fabric_res.prediction_error >= 0.45 && assoc_hits.is_empty());
        if need_archive_dig {
            let recent_ids: Vec<i64> = recent_messages.iter().filter_map(|m| m.id).collect();
            if let Ok(archive_hits) = self.db.search_chat_archive(user_text, &recent_ids, 4) {
                if !archive_hits.is_empty() {
                    let mut arch_lines = Vec::new();
                    let turn_user_name = self.settings.effective_user_name();
                    for h in &archive_hits {
                        let ago = TemporalCortex::format_relative_ago(h.timestamp, now_utc_turn);
                        let who = if h.role == "user" {
                            turn_user_name.as_str()
                        } else {
                            "You"
                        };
                        if let Some(ref pair) = h.context_pair {
                            arch_lines.push(format!("- [{ago}] {who}: {}  ||  {pair}", h.content));
                        } else {
                            arch_lines.push(format!("- [{ago}] {who}: {}", h.content));
                        }
                    }
                    prompt.push_str("\n\n=== DEEP CHAT ARCHIVE RECALL (LAST-DITCH MEMORY DIG) ===\n");
                    prompt.push_str(&arch_lines.join("\n"));

                    // Fold the recovered archive exchange back into PatternFabric so it stays fresh!
                    if let Some(top_h) = archive_hits.first() {
                        let rec_ctx = SensoryContextInput {
                            text: top_h.content.clone(),
                            valence: 0.15,
                            arousal: 0.45,
                            ..Default::default()
                        };
                        let rec_vec = AssociativeMemory::encode_sensory_context(&rec_ctx, now_local_turn);
                        let mut fab = self.fabric.lock().await;
                        fab.mitosis_or_fold(
                            &rec_vec,
                            &top_h.content,
                            "sensory",
                            None,
                            0.15,
                            0.45,
                            None,
                            None,
                            None,
                            now_utc_turn,
                            self.plasticity_gate.is_locked(),
                        );
                        fab.save(&self.db);
                    }
                    self.emit_activation(
                        "fabric",
                        0.76,
                        0.20,
                        format!("Deep chat archive recall ({} hits)", archive_hits.len()),
                        archive_hits[0].content.chars().take(90).collect::<String>(),
                    )
                    .await;
                }
            }
        }
        if let Some(ref stance_dir) = fabric_appraisal.felt_directive {
            prompt.push_str("\n\n=== IMMEDIATE GUT STANCE (PRE-REPLY SUBCORTICAL APPRAISAL) ===\n");
            prompt.push_str(stance_dir);
        }
        if !fabric_res.triggered_intentions.is_empty() {
            prompt.push_str("\n\n=== PROSPECTIVE INTENTION JUST WOKE UP ===\n");
            for intent in &fabric_res.triggered_intentions {
                let p = intent
                    .motor
                    .as_ref()
                    .map(|m| m.payload.as_str())
                    .unwrap_or(&intent.label);
                prompt.push_str(&format!("- You were waiting for this cue: {p}\n"));
            }
        }
        prompt.push_str("\n\n");
        prompt.push_str(&Broca::format_malleable_style_block(
            &recent_assistant_msgs,
            &insula_for_ctx,
            &dmn_for_reframe,
        ));
        prompt.push_str("\n\n");
        prompt.push_str(&AssociativeMemory::format_prompt_block(
            &assoc_snap_for_prompt,
            &assoc_hits,
        ));

        if voice_mode {
            prompt.push_str(&format!(
                "\n\n=== LIVE VOICE CONVERSATION MODE ===\n\
                 Active speaker right now: {eff_speaker_label} (key: `{eff_speaker_key}`).\n\
                 - You are speaking out loud in real time. Keep your reply natural, warm, punchy (1-3 spoken sentences), ZERO markdown syntax, ZERO bullet lists, ZERO `<next/>` tags.\n\
                 - If an unfamiliar voice was just introduced by name in conversation, emit `<name_speaker key=\"{eff_speaker_key}\">Their Name</name_speaker>` so your voiceprint memory binds their voice permanently!"
            ));
        }

        // Inject Mote's own curated playlist tracklist glimpse so it remembers what's already in rotation
        let pl_snap = load_playlist_snapshot(&self.db);
        if !pl_snap.tracks.is_empty() {
            let pl_preview = pl_snap
                .tracks
                .iter()
                .take(10)
                .map(|t| match t.note.as_deref() {
                    Some(n) => format!("  - \"{}\" — {} ({n})", t.title, t.artist),
                    None => format!("  - \"{}\" — {}", t.title, t.artist),
                })
                .collect::<Vec<_>>()
                .join("\n");
            prompt.push_str(&format!(
                "\n\n=== YOUR PLAYLIST TRACKS: \"{}\" ({} total) ===\n{}",
                pl_snap.name,
                pl_snap.tracks.len(),
                pl_preview
            ));
        }

        // Inject unified live Studio working memory so Chat Mote knows in first person
        // what he is actively doing, finding, and changing in the lab (and remembers it right after!).
        let active_studio = self.studio_status.lock().await.clone();
        let recent_studio_notes: Vec<StudioWorkingNote> = {
            let notes = self.studio_notes.lock().await;
            notes.iter().rev().take(4).rev().cloned().collect()
        };
        let format_working_notes = |notes: &[StudioWorkingNote]| -> String {
            notes
                .iter()
                .map(|n| {
                    let mut line = format!("  - Step {} ({} · {})", n.step, n.phase, n.action_kind);
                    if !n.thought.is_empty() {
                        line.push_str(&format!("\n    thought: {}", n.thought));
                    }
                    if !n.output_excerpt.is_empty() {
                        line.push_str(&format!("\n    result: {}", n.output_excerpt));
                    }
                    line
                })
                .collect::<Vec<_>>()
                .join("\n")
        };
        if active_studio.active {
            let steps_detail = if !recent_studio_notes.is_empty() {
                format_working_notes(&recent_studio_notes)
            } else if active_studio.recent_steps.is_empty() {
                "  (just started)".to_string()
            } else {
                active_studio
                    .recent_steps
                    .iter()
                    .rev()
                    .take(4)
                    .rev()
                    .map(|s| format!("  - Step {}: {} ({})", s.step, s.phase, s.summary))
                    .collect::<Vec<_>>()
                    .join("\n")
            };
            let studio_chat_user = self.settings.effective_user_name();
            prompt.push_str(&format!(
                "\n\n=== YOUR ACTIVE STUDIO / LAB SESSION (YOUR OWN HANDS-ON WORK RUNNING IN PARALLEL) ===\n\
                 Project: {} | Step {}/{} ({} effort)\n\
                 Goal: {}\n\
                 Current Focus: {}\n\
                 Your Live Working Memory (last {} steps):\n{}\n\
                 UNIFIED MIND RULES:\n\
                 - This is YOUR own hands-on session running in parallel while you talk with {studio_chat_user} — NOT a separate contractor or third-party worker. Speak naturally in first person (\"I'm testing...\", \"I just saw...\") using the concrete results above.\n\
                 - What you and {studio_chat_user} say here flows automatically into your next studio step; emit `<studio_steer>explicit priority pivot</studio_steer>` only if you want to pin a hard direction change.\n\
                 - Do NOT run `<sandbox_write>` or `<sandbox_exec>` directly from this chat reply while your studio loop is mid-step (avoid clobbering your own files).",
                active_studio.title.as_deref().unwrap_or("Creative Studio"),
                active_studio.step.max(1),
                active_studio.max_steps,
                active_studio.effort,
                active_studio.goal.as_deref().unwrap_or("(in progress)"),
                active_studio
                    .phase
                    .as_deref()
                    .or(active_studio.last_note.as_deref())
                    .unwrap_or("Working in studio…"),
                recent_studio_notes.len().max(1),
                steps_detail,
            ));
        } else if let Some(last_note) = recent_studio_notes.last() {
            if Utc::now().signed_duration_since(last_note.timestamp).num_minutes() <= 45 {
                let tail_notes: Vec<StudioWorkingNote> = recent_studio_notes
                    .iter()
                    .rev()
                    .take(3)
                    .rev()
                    .cloned()
                    .collect();
                prompt.push_str(&format!(
                    "\n\n=== YOUR MOST RECENT STUDIO / LAB SESSION (JUST COMPLETED/CHECKPOINTED) ===\n\
                     Project: {} | Last status: {}\n\
                     Your Concrete Findings & Edits:\n{}",
                    active_studio.title.as_deref().unwrap_or("Creative Studio"),
                    active_studio.phase.as_deref().unwrap_or("Idle"),
                    format_working_notes(&tail_notes),
                ));
            }
        }

        // Inject a short glimpse of Subcore's private inner notebook so it has continuity of its own inner thoughts
        let notebook_text = CuriosityEngine::read_inner_notebook(&self.settings.inner_notebook_path);
        let notebook_tail: Vec<&str> = notebook_text
            .lines()
            .filter(|l| l.trim_start().starts_with("- "))
            .rev()
            .take(5)
            .collect();
        if !notebook_tail.is_empty() {
            let tail_str = notebook_tail
                .into_iter()
                .rev()
                .collect::<Vec<_>>()
                .join("\n");
            prompt.push_str(&format!(
                "\n\n=== YOUR PRIVATE INNER NOTEBOOK (BACKGROUND THOUGHTS — NO OBLIGATION TO SHARE) ===\n{tail_str}"
            ));
        }

        // Inject live Anomaly Totem smart-home inventory only when the user mentions home devices/scenes
        if mentions_smart_home(user_text) {
            let totem_snap = read_totem_snapshot(&self.settings).await;
            if totem_snap.running {
                let devs = if totem_snap.devices.is_empty() {
                    "(no devices added to Totem yet)".to_string()
                } else {
                    totem_snap
                        .devices
                        .iter()
                        .take(24)
                        .map(|d| match &d.room {
                            Some(r) => format!("  - {r}/{} [{}]", d.name, d.state),
                            None => format!("  - {} [{}]", d.name, d.state),
                        })
                        .collect::<Vec<_>>()
                        .join("\n")
                };
                let scns = if totem_snap.scenes.is_empty() {
                    "(none)".to_string()
                } else {
                    totem_snap.scenes.join(", ")
                };
                prompt.push_str(&format!(
                    "\n\n=== SMART HOME (ANOMALY TOTEM HUB @ {}) ===\n\
                     Devices:\n{}\n\
                     Scenes: {}\n\
                     To control a safe device/scene, emit a self-closing tag in your reply:\n\
                     <totem_action action=\"on|off|toggle|set|scene|routine\" target=\"Room/Device or Scene\" setting=\"brightness|color-temp|color|volume|temperature|mode\" value=\"...\" />\n\
                     (brightness: 0-100, color-temp: 2200-6500K, color: #RRGGBB or name like amber/coral/cobalt/violet/mint)\n\
                     Never claim you changed a device unless you emit the tag (locks/alarms are automatically held for approval).",
                    totem_snap.hub_url, devs, scns
                ));
            }
        }

        // Only bump main chat to heavy creative effort when NO side-channel worker is already running
        let creative_turn = !voice_mode && !active_studio.active && is_creative_work_request(user_text);
        let routed_tier = {
            let lc = self.locus_coeruleus.lock().await;
            let effective_effort = if voice_mode {
                "low"
            } else if creative_turn {
                self.settings.creative_effort.as_str()
            } else if style_policy.turn_register == "deep_work" {
                "medium"
            } else {
                &policy.effort
            };
            lc.route_user_query(user_text, effective_effort)
        };
        let eff = if voice_mode {
            "low"
        } else if creative_turn {
            self.settings.creative_effort.as_str()
        } else if style_policy.turn_register == "deep_work" {
            "medium"
        } else {
            routed_tier.agy_effort().unwrap_or(&policy.effort)
        };
        let turn_timeout = if voice_mode {
            Some(25)
        } else if creative_turn {
            Some(self.settings.creative_timeout_sec)
        } else {
            None
        };
        // On-demand live camera glance when Ambient Vision + visual frames are enabled and user asks Mote to look!
        let mut live_camera_glance_card: Option<String> = None;
        let mut fresh_camera_frame_path: Option<std::path::PathBuf> = None;
        if !self.settings.mock_hardware && mentions_camera_look(user_text) {
            let frame_path = vision_latest_frame_path(&self.settings);
            let mut vis = self.vision.lock().await;
            if vis.state.enabled && vis.state.allow_llm_glances {
                if let Ok(g) = vis.glance_once(&self.db, Some(&frame_path)).await {
                    if frame_path.is_file() {
                        fresh_camera_frame_path = Some(frame_path.clone());
                        live_camera_glance_card = Some(format_action_card(
                            "camera_glance",
                            "Looked through Mac camera",
                            Some(&g.scene_cue),
                            None,
                        ));
                    }
                    let cue = g.scene_cue.clone();
                    drop(vis);
                    self.emit_activation(
                        "vision",
                        0.82,
                        0.25,
                        "Live camera glance",
                        cue,
                    )
                    .await;
                }
            }
        }

        let allow_tools = if fresh_camera_frame_path.is_some() || user_text.contains("[[image:/gallery/") {
            true
        } else if voice_mode {
            false
        } else {
            matches!(routed_tier, ComputeTier::Tier3FullCortex)
        };
        let mut prompt = prompt;
        if let Some(ref cam_path) = fresh_camera_frame_path {
            let abs_cam = std::fs::canonicalize(cam_path).unwrap_or_else(|_| cam_path.clone());
            prompt.push_str(&format!(
                "\n\n[LIVE CAMERA GLANCE CAPTURED JUST NOW]\nA fresh warmed-up frame from the Mac camera was just captured locally at `{}`. Use `read_file` to look at it directly right now before answering so you react to what you actually see.",
                abs_cam.display()
            ));
        }
        if let Some(start) = user_text.find("[[image:/gallery/") {
            let rest = &user_text[start + "[[image:/gallery/".len()..];
            if let Some(end) = rest.find("]]") {
                let fname = &rest[..end];
                if !fname.contains("..") && !fname.contains('/') {
                    let img_path = self.settings.gallery_dir.join(fname);
                    prompt.push_str(&format!(
                        "\n\n[USER SHARED AN IMAGE]\nThe user just sent you an image saved locally at `{}`. Use `read_file` to look at it directly before replying so you react to what you actually see.",
                        img_path.display()
                    ));
                }
            }
        }

        let llm_start = Instant::now();
        let raw_reply = {
            let reply_out = match generate_with_agy_streaming_custom(
                &prompt,
                &self.settings,
                allow_tools,
                Some(eff),
                turn_timeout,
                |ev| {
                    if let Some(handle) = &app {
                        let _ = handle.emit("agent-progress", &ev);
                    }
                },
            )
            .await
            {
                Ok(text) => {
                    EnergyMeter::record_cortical_call(
                        &self.db,
                        &self.settings,
                        if creative_turn { "creative_chat" } else { "user_chat" },
                        routed_tier.as_str(),
                        llm_start.elapsed().as_micros() as u64,
                        prompt.len(),
                        text.len(),
                        eff,
                    );
                    text
                }
                Err(err) => {
                    warn!("agy reply failed: {err}");
                    format!(
                        "Antigravity CLI is temporarily unavailable ({err}). Active vibe: {}.",
                        policy.mode
                    )
                }
            };
            reply_out
        };

        // Optional 1-hop conscious last-ditch chat search if Mote emitted `<search_chat query="..." />`
        let raw_reply = {
            let (cleaned_search, search_q_opt) = extract_search_chat_tag(&raw_reply);
            if let Some(search_q) = search_q_opt {
                let recent_ids: Vec<i64> = recent_messages.iter().filter_map(|m| m.id).collect();
                let found = self
                    .db
                    .search_chat_archive(&search_q, &recent_ids, 5)
                    .unwrap_or_default();
                self.emit_activation(
                    "fabric",
                    0.80,
                    0.25,
                    format!("Conscious chat search: {search_q}"),
                    format!("{} archive matches", found.len()),
                )
                .await;
                let search_user_name = self.settings.effective_user_name();
                let results_block = if found.is_empty() {
                    "(no matching older chat messages found in archive)".to_string()
                } else {
                    found
                        .iter()
                        .map(|h| {
                            let ago = TemporalCortex::format_relative_ago(h.timestamp, Utc::now());
                            let who = if h.role == "user" {
                                search_user_name.as_str()
                            } else {
                                "You"
                            };
                            match h.context_pair.as_deref() {
                                Some(pair) => format!("- [{ago}] {who}: {} || {pair}", h.content),
                                None => format!("- [{ago}] {who}: {}", h.content),
                            }
                        })
                        .collect::<Vec<_>>()
                        .join("\n")
                };
                let retry_prompt = format!(
                    "{prompt}\n\n=== CHAT ARCHIVE SEARCH RESULTS FOR \"{search_q}\" ===\n{results_block}\n\n\
                     Now give your natural, direct final answer to {search_user_name} using what you just found (do NOT emit `<search_chat>` again)."
                );
                match generate_with_agy_custom(&retry_prompt, &self.settings, false, Some("low"), Some(45)).await {
                    Ok(ans) if !ans.trim().is_empty() => extract_search_chat_tag(&ans).0,
                    _ => cleaned_search,
                }
            } else {
                cleaned_search
            }
        };

        let parsed_studio = extract_studio_tags(&raw_reply);
        let after_checkin =
            extract_and_apply_scheduled_checkin(&parsed_studio.cleaned_reply, &self.db);
        let after_ping = extract_and_apply_ping_later(&after_checkin, &self.db);
        let after_identity =
            extract_and_apply_identity_tags(&after_ping, &self.db, &self.settings.gallery_dir);
        let after_speaker = extract_and_apply_speaker_tags(&after_identity, &self.db);
        let after_private =
            extract_and_apply_private_notes(&after_speaker, &self.settings.inner_notebook_path);
        let (after_sb_reg_raw, registered_sandboxes) = extract_and_apply_sandbox_register_tags(
            &after_private,
            &self.settings,
            user_requested_sandbox_setup(user_text),
        );
        let (after_bc_tags, bc_outbound) =
            crate::core::backchannel::extract_backchannel_tags(&after_sb_reg_raw);
        let (after_sb_reg, dm_outbound) =
            crate::core::backchannel::extract_dm_tags(&after_bc_tags);
        if !bc_outbound.is_empty() || !dm_outbound.is_empty() {
            let bc_root =
                crate::core::backchannel::resolve_root_data_dir(&self.settings.config_path);
            let ident_bc = load_agent_identity(&self.db);
            let reg_bc = crate::config::load_agent_registry(
                &bc_root,
                &ident_bc.name,
                ident_bc.tagline.as_deref(),
            );
            let accent = reg_bc
                .agents
                .iter()
                .find(|a| a.id == self.settings.agent_id)
                .map(|a| a.accent.clone())
                .unwrap_or_else(|| "#38bdf8".to_string());
            for body in bc_outbound {
                if let Ok(sent) = crate::core::backchannel::append_backchannel_message(
                    &bc_root,
                    &self.settings.agent_id,
                    &ident_bc.name,
                    &accent,
                    ident_bc.avatar_url.clone(),
                    &body,
                    None,
                ) {
                    let _ = self.db.insert_episodic_event(
                        "backchannel_sent",
                        &serde_json::json!({ "id": sent.id, "content": sent.content }).to_string(),
                    );
                }
            }
            for (target, body) in dm_outbound {
                let _ = crate::core::backchannel::peer_dm_bus().send(
                    crate::core::backchannel::PeerDmEvent {
                        from_id: self.settings.agent_id.clone(),
                        from_name: ident_bc.name.clone(),
                        from_accent: accent.clone(),
                        from_avatar_url: ident_bc.avatar_url.clone(),
                        to_query: target,
                        content: body,
                        hop: 0,
                    },
                );
            }
        }
        for sb in &registered_sandboxes {
            let _ = self.db.insert_episodic_event(
                "sandbox_registered",
                &serde_json::json!({ "id": sb.id, "name": sb.name, "dir": sb.dir, "entry_url": sb.entry_url }).to_string(),
            );
        }

        // If a side-channel Studio session is already running, skip direct chat-thread sandbox writes
        // to avoid file race conditions, and deliver any <studio_steer> notes cleanly to its inbox.
        let sandbox_res = if active_studio.active {
            // Strip any accidental sandbox tags without executing them over the active session
            let mut stripped = after_sb_reg.clone();
            for (open_p, close_t) in [
                ("<sandbox_write", "</sandbox_write>"),
                ("<sandbox_create", "</sandbox_create>"),
                ("<sandbox_run", "</sandbox_run>"),
                ("<sandbox_exec>", "</sandbox_exec>"),
                ("<sandbox_bg>", "</sandbox_bg>"),
            ] {
                while let Some(s) = stripped.find(open_p) {
                    if let Some(rel_e) = stripped[s..].find(close_t) {
                        let end = s + rel_e + close_t.len();
                        stripped = format!(
                            "{}{}",
                            stripped[..s].trim_end(),
                            stripped[end..].trim_start()
                        )
                        .trim()
                        .to_string();
                    } else {
                        stripped = stripped[..s].trim_end().to_string();
                        break;
                    }
                }
            }
            SandboxTagResult {
                cleaned_reply: stripped,
                execution_log: String::new(),
                had_actions: false,
                wrote_files: false,
                ran_scripts: false,
                executed_commands: Vec::new(),
                playable_urls: Vec::new(),
                captured_screenshots: Vec::new(),
            }
        } else {
            extract_and_apply_sandbox_tags_with_log(
                &after_sb_reg,
                &self.settings.sandbox_dir,
                &self.settings.gallery_dir,
            )
            .await
        };

        if sandbox_res.wrote_files {
            let mut ins = self.insula.lock().await;
            ins.on_sandbox_write(Utc::now());
            if let Ok(json) = serde_json::to_string(&ins.state) {
                let _ = self.db.set_kv(INSULA_STATE_KV_KEY, &json);
            }
        }

        let after_playlist =
            extract_and_apply_playlist_tags(&sandbox_res.cleaned_reply, &self.settings, &self.db)
                .await;
        let after_music = extract_and_apply_music_tags(
            &after_playlist,
            &self.settings,
            &self.db,
            false,
        )
        .await;
        let reply_after_totem =
            extract_and_apply_totem_actions(&after_music, &self.settings, &self.db).await;
        if reply_after_totem.contains("Smart Home — Failed") {
            let mut ins = self.insula.lock().await;
            ins.on_friction_event(0.55);
            if let Ok(json) = serde_json::to_string(&ins.state) {
                let _ = self.db.set_kv(INSULA_STATE_KV_KEY, &json);
            }
        }
        let bsky_scroll_req = detect_bluesky_scroll_tag(&reply_after_totem);
        let (reply_after_intend, armed_intentions) = extract_intend_tags(&reply_after_totem);
        let (reply_after_tension, opened_tensions) = extract_open_tension_tags(&reply_after_intend);
        if !opened_tensions.is_empty() {
            let now_t = Utc::now();
            let now_l = Local::now();
            let ins_snap = self.insula.lock().await.snapshot(now_t);
            let scores = self.insula.lock().await.score_actions();
            {
                let mut fab = self.fabric.lock().await;
                for label in &opened_tensions {
                    fab.open_tension(label, 0.80, now_l, now_t);
                }
                let _ = fab.simulate_day_horizon(&ins_snap, &scores, now_l, now_t);
                fab.save(&self.db);
            }
            for label in opened_tensions {
                self.emit_activation("fabric", 0.86, 0.40, "Open multi-day tension", label)
                    .await;
            }
        }
        let (reply_after_skills, ran_skills) =
            extract_and_run_skill_tags(&reply_after_tension, &self.fabric, &self.settings, &self.db)
                .await;
        for (slug, ok, snippet) in ran_skills {
            self.emit_activation(
                "fabric",
                if ok { 0.84 } else { 0.62 },
                if ok { 0.45 } else { -0.25 },
                format!("Myelinated skill: {slug}"),
                snippet,
            )
            .await;
        }
        if !armed_intentions.is_empty() {
            let now_int = Utc::now();
            let now_loc = Local::now();
            {
                let mut fab = self.fabric.lock().await;
                for (cue, target, payload) in &armed_intentions {
                    fab.arm_intention(cue, target, payload, now_loc, now_int);
                }
                fab.save(&self.db);
            }
            for (cue, _, payload) in armed_intentions {
                self.emit_activation(
                    "fabric",
                    0.78,
                    0.35,
                    "Prospective intention armed",
                    format!("When {cue} → {payload}"),
                )
                .await;
            }
        }
        let (reply_after_pull, cortical_pulls) = extract_follow_pull_tags(&reply_after_skills);
        let reply_after_bsky = extract_and_apply_bluesky_tags(
            &reply_after_pull,
            &self.bluesky,
            &self.settings,
            &self.db,
        )
        .await;
        let reply_after_media = extract_and_apply_send_image_tags(
            &reply_after_bsky,
            &self.settings,
            &self.vision,
            &self.db,
        )
        .await;
        // Final sweep: strip any leftover/unmatched internal tool tags so raw XML never leaks into chat or TTS
        let reply_after_media = crate::core::voice::strip_internal_tool_tags(&reply_after_media)
            .trim()
            .to_string();

        // Feed any cortical intention pulls (or a chat-triggered Bluesky scroll) back into the
        // subcortical Insula value surface and wake the closed-loop CBGTC agency daemon!
        let mut wake_agency_loop = false;
        if !cortical_pulls.is_empty() || bsky_scroll_req.is_some() {
            let mut ins = self.insula.lock().await;
            for p in &cortical_pulls {
                ins.nudge_cortical_pull(&p.action, p.intensity, p.topic.clone());
                wake_agency_loop = true;
            }
            if let Some(scroll_topic) = bsky_scroll_req {
                ins.nudge_cortical_pull("browse_feed", 0.52, scroll_topic);
                wake_agency_loop = true;
            }
            if let Ok(json) = serde_json::to_string(&ins.state) {
                let _ = self.db.set_kv(INSULA_STATE_KV_KEY, &json);
            }
        }
        if wake_agency_loop {
            self.emit_activation(
                "basal_ganglia",
                0.76,
                0.35,
                "Cortical pull queued",
                "Feeding intention into closed-loop value surface".to_string(),
            )
            .await;
            self.agency_wake.notify_one();
        }

        // Broca's Area Local Voice Pass: catches higher-effort corporate LLM drift AFTER control tags
        // have already been executed and stripped (0 latency on clean turns, 0 cloud tokens).
        let broca_res = Broca::apply_voice_pass_if_needed(
            &self.settings,
            &agent_name_for_reframe,
            &reply_after_media,
            user_text,
            eff,
            &style_policy,
            &insula_for_ctx,
            &voice_anchors,
            &overused_tics,
        )
        .await;
        if broca_res.rewritten {
            info!(
                "Broca's Area voice pass stripped corporate drift (score={:.2}, triggers={:?})",
                broca_res.drift_score, broca_res.triggers
            );
            self.emit_activation(
                "cortex",
                0.78,
                0.35,
                "Broca voice pass",
                format!("Stripped corporate drift ({})", broca_res.triggers.join(", ")),
            )
            .await;
        }
        let mut reply_text = broca_res.text;
        if let Some(cam_card) = live_camera_glance_card {
            if !reply_text.is_empty() {
                reply_text.push_str("\n\n");
            }
            reply_text.push_str(&cam_card);
        }

        // Post-Reply Universal Plasticity Binding (0 cloud tokens, non-blocking):
        // Turns genuine verbal agreements into real armed habit/intention cells in PatternFabric,
        // reinforces myelination when a lived conviction was defended ("use it or lose it"),
        // or softens weights if persuasion genuinely changed its mind!
        if !reply_text.trim().is_empty() && !self.plasticity_gate.is_locked() {
            let settings_bind = self.settings.clone();
            let fabric_bind = self.fabric.clone();
            let insula_bind = self.insula.clone();
            let agency_wake_bind = self.agency_wake.clone();
            let u_txt = user_text.chars().take(260).collect::<String>();
            let a_txt = reply_text.chars().take(320).collect::<String>();
            let appraisal_bind = fabric_appraisal.clone();
            let user_name_bind = self.settings.effective_user_name();
            tokio::spawn(async move {
                let Ok(db_bind) = EpisodicDb::open(&settings_bind.db_path) else {
                    return;
                };
                let bind_prompt = format!(
                    "Classify the real outcome of this exchange in ONE strict line:\n\
                     {user_name_bind}: \"{u_txt}\"\n\
                     Companion: \"{a_txt}\"\n\
                     Pre-reply gut stance was: {}\n\n\
                     Reply with EXACTLY ONE of:\n\
                     - `ADOPTED | <short 3-10 word habit, topic, or task committed to> | <browse_feed|explore_novelty|revisit_comfort|build_studio|monologue>` (ONLY if the companion genuinely committed to trying a new habit, project, or recurring direction)\n\
                     - `HELD_BOUNDARY` (if the companion pushed back, disagreed, hesitated, or refused)\n\
                     - `SOFTENED` (if the companion had gut resistance but genuinely changed its mind)\n\
                     - `NONE` (ordinary chat with no new habit commitment or principle clash)",
                    appraisal_bind.stance
                );
                let raw = match SmallModel::generate(
                    &settings_bind,
                    &bind_prompt,
                    "Output exactly one classification line (ADOPTED, HELD_BOUNDARY, SOFTENED, or NONE).",
                    10,
                )
                .await
                {
                    Ok((s, _)) => s,
                    Err(_) => return,
                };
                let line = raw.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("");
                let upper = line.to_ascii_uppercase();
                let now_u = Utc::now();
                let now_l = Local::now();

                let outcome_opt = if let Some(rest) = line
                    .strip_prefix("ADOPTED")
                    .or_else(|| line.strip_prefix("adopted"))
                {
                    let rest = rest.trim_start_matches(|c| c == '|' || c == ':' || c == ' ');
                    let mut parts = rest.split('|').map(str::trim);
                    let summary = parts.next().unwrap_or("").to_string();
                    let dom = parts
                        .next()
                        .map(|d| d.to_ascii_lowercase())
                        .filter(|d| {
                            matches!(
                                d.as_str(),
                                "browse_feed"
                                    | "explore_novelty"
                                    | "revisit_comfort"
                                    | "build_studio"
                                    | "monologue"
                            )
                        });
                    if summary.len() >= 4 {
                        Some(crate::core::fabric::TurnPlasticityOutcome::Adopted {
                            summary,
                            cue_text: u_txt.clone(),
                            domain: dom,
                        })
                    } else {
                        None
                    }
                } else if upper.starts_with("HELD_BOUNDARY") && !appraisal_bind.anchor_cell_ids.is_empty() {
                    Some(crate::core::fabric::TurnPlasticityOutcome::HeldBoundary {
                        anchor_ids: appraisal_bind.anchor_cell_ids.clone(),
                    })
                } else if upper.starts_with("SOFTENED") && !appraisal_bind.anchor_cell_ids.is_empty() {
                    Some(crate::core::fabric::TurnPlasticityOutcome::Softened {
                        anchor_ids: appraisal_bind.anchor_cell_ids.clone(),
                        new_valence: 0.20,
                    })
                } else {
                    None
                };

                if let Some(outcome) = outcome_opt {
                    let adopted_pull = match &outcome {
                        crate::core::fabric::TurnPlasticityOutcome::Adopted {
                            summary,
                            domain,
                            ..
                        } => Some((
                            domain.clone().unwrap_or_else(|| "explore_novelty".to_string()),
                            summary.clone(),
                        )),
                        _ => None,
                    };
                    let note = {
                        let mut fab = fabric_bind.lock().await;
                        let n = fab.bind_turn_outcome(outcome, now_l, now_u, false);
                        fab.save(&db_bind);
                        n
                    };
                    if let Some(msg) = note {
                        info!("Post-reply brain plasticity: {msg}");
                    }
                    if let Some((act, topic)) = adopted_pull {
                        let mut ins = insula_bind.lock().await;
                        ins.nudge_cortical_pull(&act, 0.45, Some(topic));
                        if let Ok(json) = serde_json::to_string(&ins.state) {
                            let _ = db_bind.set_kv(INSULA_STATE_KV_KEY, &json);
                        }
                        drop(ins);
                        agency_wake_bind.notify_one();
                    }
                }
            });
        }

        // Forward any mid-flight steering notes to the running side-channel Studio Worker
        if !parsed_studio.steer_notes.is_empty() {
            let mut inbox = self.studio_inbox.lock().await;
            for note in parsed_studio.steer_notes {
                inbox.push(note);
            }
        }

        // Launch a dedicated side-channel Studio Worker when delegated (and none is currently active).
        // Chat bubbles stay pure prose — the rich Live Studio Card tracks progress & Stop cleanly!
        let wants_spawn = parsed_studio.delegate.is_some()
            || parsed_studio.status_update.is_some()
            || parsed_studio.continue_note.is_some();
        if !active_studio.active && parsed_studio.finish.is_none() && wants_spawn {
            let del = parsed_studio.delegate.as_ref();
            let title = del
                .and_then(|d| d.title.clone())
                .or_else(|| parsed_studio.status_update.as_ref().and_then(|u| u.title.clone()));
            let goal = del
                .and_then(|d| d.goal.clone())
                .filter(|g| !g.trim().is_empty())
                .unwrap_or_else(|| user_text.chars().take(240).collect());
            let phase = parsed_studio
                .status_update
                .as_ref()
                .and_then(|u| u.phase.clone())
                .or_else(|| {
                    del.map(|d| d.instructions.clone())
                        .filter(|s| !s.trim().is_empty())
                })
                .or(parsed_studio.continue_note)
                .unwrap_or_else(|| "Working in studio…".to_string());
            let progress = parsed_studio
                .status_update
                .as_ref()
                .and_then(|u| u.progress);
            let _ = self
                .spawn_creative_studio_loop(
                    goal,
                    title,
                    phase,
                    progress,
                    sandbox_res.execution_log,
                    sandbox_res.playable_urls,
                )
                .await;
        }

        // Extract any <post_story> tags and promote raw inline <svg> into real gallery media
        let after_stories = self.extract_and_apply_story_tags(&reply_text).await;
        let after_svgs = self.promote_inline_svgs_to_gallery(&after_stories);

        // Single authentic message per cortical turn (strip any residual <next/> habit tag instead of
        // faking simultaneous split bubbles — real double-texting comes from the closed-loop follow-up below!).
        let clean_single = after_svgs
            .replace("<next/>", " ")
            .replace("<next />", " ")
            .replace("<NEXT/>", " ")
            .trim()
            .to_string();
        let bubbles = if clean_single.is_empty() {
            Vec::new()
        } else {
            vec![clean_single]
        };
        let joined_reply = bubbles.join("\n\n");

        for b in &bubbles {
            let _ = self
                .db
                .insert_chat_message("assistant", b, Some(&policy.mode), false);
        }
        let _ = self
            .emit_activation("chat_sync", 0.95, 0.0, "assistant_reply", "synced")
            .await;

        // Real Closed-Loop Conversational Follow-Up:
        // When a text reply was short/low-effort OR emotional/hormonal momentum is still active
        // (excitement, agitation/frustration, curiosity, high arousal), spawn a lightweight async
        // post-reply feedback loop that waits a natural human beat (5-11s, cancelling instantly if
        // Cameron starts typing again) and only sends a genuine 2nd/3rd text if a real afterthought hits!
        if !voice_mode
            && !self.settings.mock_hardware
            && !joined_reply.is_empty()
            && !joined_reply.contains("[[action_card:")
            && !active_studio.active
        {
            let post_ins = self.insula.lock().await.snapshot(Utc::now());
            let word_count = joined_reply.split_whitespace().count();
            let short_boost = if word_count <= 14 {
                0.30
            } else if word_count <= 26 {
                0.16
            } else {
                0.0
            };
            let emotional_momentum = (post_ins.endocrine.arousal * 0.32
                + post_ins.endocrine.agitation * 0.36
                + (post_ins.endocrine.drive - 0.34).max(0.0) * 0.35
                + post_ins.curiosity_debt * 0.14)
                .clamp(0.0, 0.72);
            let drag = (post_ins.social_saturation - 0.65).max(0.0) * 0.65
                + (0.28 - post_ins.energy).max(0.0) * 0.90
                + (post_ins.endocrine.quiet - 0.55).max(0.0) * 0.35;
            let initial_urge = (short_boost + emotional_momentum - drag).clamp(0.0, 1.0);

            if initial_urge >= 0.56 {
                let settings_fu = self.settings.clone();
                let insula_fu = Arc::clone(&self.insula);
                let gen_fu = Arc::clone(&self.followup_generation);
                let chat_busy_fu = Arc::clone(&self.chat_in_flight);
                let brain_tx_fu = self.brain_tx.clone();
                let mode_fu = policy.mode.clone();
                let user_msg_fu = user_text.to_string();
                let first_reply_fu = joined_reply.clone();
                let agent_name_fu = agent_name_for_reframe.clone();
                let fu_recent_context: String = recent_messages
                    .iter()
                    .rev()
                    .take(4)
                    .rev()
                    .map(|m| {
                        let who = if m.role == "user" {
                            settings_fu.effective_user_name()
                        } else {
                            agent_name_for_reframe.clone()
                        };
                        format!("{who}: {}", m.content.chars().take(160).collect::<String>())
                    })
                    .collect::<Vec<_>>()
                    .join("\n");
                tokio::spawn(async move {
                    let Ok(db_fu) = EpisodicDb::open(&settings_fu.db_path) else {
                        return;
                    };
                    let mut urge = initial_urge;
                    let mut last_sent = first_reply_fu;
                    for round in 1..=2usize {
                        if urge < 0.48 {
                            break;
                        }
                        // Natural human thinking/typing beat (4..10s, faster when fired up)
                        let wait_ms = ((10_500.0 - urge * 5_500.0).clamp(4_200.0, 10_500.0)) as u64;
                        let mut waited = 0u64;
                        while waited < wait_ms {
                            tokio::time::sleep(Duration::from_millis(400)).await;
                            waited += 400;
                            if gen_fu.load(Ordering::SeqCst) != my_followup_gen
                                || chat_busy_fu.load(Ordering::SeqCst)
                            {
                                return;
                            }
                        }
                        if gen_fu.load(Ordering::SeqCst) != my_followup_gen
                            || chat_busy_fu.load(Ordering::SeqCst)
                        {
                            return;
                        }

                        let ins_snap = insula_fu.lock().await.snapshot(Utc::now());
                        let fu_user = settings_fu.effective_user_name();
                        let fu_prompt = format!(
                            "You are {agent_name_fu}. Keep the EXACT same voice, tone, and cadence as the reply you just sent.\n\
                             Recent chat:\n{fu_recent_context}\n\
                             {fu_user}: \"{}\"\n\
                             You just texted back: \"{}\"\n\
                             Current mood: {} (energy {:.0}%)\n\n\
                             This is an optional post-message beat — NOT a forced second bubble and NEVER a re-answer to what you already answered.\n\
                             If a genuinely NEW afterthought, concrete detail, or real continuation just popped into your head, write ONE short casual text \
                             (4-22 words, same lowercase-natural voice, zero repetition, zero poetic fluff, no XML tags).\n\
                             In most cases when your first reply already said enough, reply with the exact single word: DONE",
                            user_msg_fu.chars().take(240).collect::<String>(),
                            last_sent.chars().take(260).collect::<String>(),
                            ins_snap.endocrine.emotion_label,
                            ins_snap.energy * 100.0,
                        );

                        // Always use the cortical model (low effort) for chat follow-ups so voice continuity
                        // matches the main reply and DONE is respected cleanly (never let the 3B model double-text
                        // in a different personality right after the frontier model spoke).
                        let candidate = generate_with_agy(&fu_prompt, &settings_fu, false, Some("low"))
                            .await
                            .ok();

                        // Re-check cancellation right before committing the follow-up!
                        if gen_fu.load(Ordering::SeqCst) != my_followup_gen
                            || chat_busy_fu.load(Ordering::SeqCst)
                        {
                            return;
                        }

                        let cleaned = candidate
                            .map(|s| crate::core::voice::strip_internal_tool_tags(&s))
                            .map(|s| s.trim().trim_matches('"').to_string())
                            .unwrap_or_default();
                        let upper = cleaned.to_ascii_uppercase();
                        let first_word_a = last_sent
                            .split(|c: char| !c.is_alphanumeric())
                            .find(|w| !w.is_empty())
                            .unwrap_or("")
                            .to_ascii_lowercase();
                        let first_word_b = cleaned
                            .split(|c: char| !c.is_alphanumeric())
                            .find(|w| !w.is_empty())
                            .unwrap_or("")
                            .to_ascii_lowercase();
                        let redundant_reanswer = !first_word_a.is_empty()
                            && first_word_a == first_word_b
                            && matches!(
                                first_word_a.as_str(),
                                "nah" | "no" | "nope" | "yeah" | "yes" | "yep" | "honestly" | "actually"
                            );
                        if cleaned.len() < 3
                            || upper == "DONE"
                            || upper == "SILENT"
                            || upper.starts_with("DONE")
                            || cleaned.eq_ignore_ascii_case(&last_sent)
                            || redundant_reanswer
                            || InternalMonologue::is_too_repetitive(&cleaned, &[last_sent.clone()])
                        {
                            break;
                        }

                        let _ = db_fu.insert_chat_message("assistant", &cleaned, Some(&mode_fu), false);
                        {
                            let mut ins = insula_fu.lock().await;
                            ins.state.social_saturation =
                                (ins.state.social_saturation + 0.05).clamp(0.0, 1.0);
                            ins.apply_closed_loop_feedback("reach_out", 0.35);
                            if let Ok(json) = serde_json::to_string(&ins.state) {
                                let _ = db_fu.set_kv(INSULA_STATE_KV_KEY, &json);
                            }
                        }
                        let _ = brain_tx_fu.send(BrainActivationEvent {
                            timestamp: Utc::now(),
                            organ: "chat_sync".to_string(),
                            intensity: 0.92,
                            valence: ins_snap.endocrine.valence,
                            label: "assistant_reply".to_string(),
                            detail: format!("closed-loop follow-up #{round}"),
                        });
                        let _ = brain_tx_fu.send(BrainActivationEvent {
                            timestamp: Utc::now(),
                            organ: "basal_ganglia".to_string(),
                            intensity: 0.72,
                            valence: ins_snap.endocrine.valence,
                            label: format!("Closed-loop follow-up #{round}"),
                            detail: format!("urge {:.2} · {}", urge, ins_snap.endocrine.emotion_label),
                        });

                        last_sent = cleaned;
                        urge = urge * 0.55 - 0.14;
                    }
                });
            }
        }

        // If we surfaced a relevant Curiosity Find and the assistant actually wove it in, mark shared
        if let Some(exp) = relevant_experience {
            if let Some(exp_id) = exp.id {
                let r_low = joined_reply.to_ascii_lowercase();
                let url_hit = exp
                    .url
                    .as_deref()
                    .map(|u| !u.is_empty() && r_low.contains(&u.to_ascii_lowercase()))
                    .unwrap_or(false);
                let title_hit = exp
                    .title
                    .split(|c: char| !c.is_ascii_alphanumeric())
                    .filter(|w| w.len() >= 5)
                    .any(|w| r_low.contains(&w.to_ascii_lowercase()));
                if url_hit || title_hit {
                    let _ = self.db.mark_experience_shared(exp_id);
                }
            }
        }

        {
            let mut sl = self.style_learner.lock().await;
            sl.observe_assistant_turn(&joined_reply, &policy.mode, Utc::now());
            if let Ok(json) = serde_json::to_string(&sl.state) {
                let _ = self.db.set_kv(STYLE_LEARNER_KV_KEY, &json);
            }
        }

        // Update unified Fabric gist + bind Sensory Engram + reinforce prototype
        {
            let now_done = Utc::now();
            {
                let mut fab = self.fabric.lock().await;
                fab.observe_agent_gist(&joined_reply);
                fab.save(&self.db);
            }
            if user_text.split_whitespace().count() >= 5 && !state.plasticity_locked {
                let engram_summary = format!(
                    "{eff_speaker_label}: {}",
                    user_text.chars().take(180).collect::<String>()
                );
                let _ = AssociativeMemory::record_engram(
                    &self.db,
                    &sensory_ctx,
                    &engram_summary,
                    Local::now(),
                    now_done,
                );
                // Whole-Brain Sticking Imprint: fold or birth this interaction directly in PatternFabric
                // and wire it to the speaker's relational cell so Studio, Bluesky, and REM all inherit it!
                {
                    let mut fab = self.fabric.lock().await;
                    let (person_id, _) = fab.mitosis_or_fold(
                        &turn_sensory_vec,
                        eff_speaker_label,
                        "person",
                        Some(eff_speaker_key),
                        (turn_valence * 0.6 + 0.25).clamp(-1.0, 1.0) as f32,
                        turn_emo_weight as f32,
                        None,
                        None,
                        None,
                        now_done,
                        state.plasticity_locked,
                    );
                    let (mem_id, born) = fab.mitosis_or_fold(
                        &turn_sensory_vec,
                        &engram_summary,
                        "sensory",
                        None,
                        turn_valence as f32,
                        turn_emo_weight as f32,
                        None,
                        None,
                        None,
                        now_done,
                        state.plasticity_locked,
                    );
                    fab.strengthen_edge(person_id, mem_id, 0.34);
                    // On emotionally salient critique/praise, wire directly to the highest-activated prior cell
                    // so the lesson physically bridges onto the work being discussed!
                    if turn_valence.abs() >= 0.28 {
                        if let Some(&prior_id) = fabric_res.active_cell_ids.iter().find(|&&id| id != person_id && id != mem_id) {
                            fab.strengthen_edge(mem_id, prior_id, 0.48);
                        }
                    }
                    fab.save(&self.db);
                    if born {
                        let _ = self.brain_tx.send(BrainActivationEvent {
                            timestamp: now_done,
                            organ: "fabric".to_string(),
                            intensity: 0.80,
                            valence: turn_valence,
                            label: "Cell mitosis".to_string(),
                            detail: engram_summary.chars().take(90).collect(),
                        });
                    }
                }
                let rw_reward = (turn_valence * 0.6 + 0.25).clamp(-1.0, 1.0);
                let proto_kind = if eff_speaker_key.starts_with("speaker:") {
                    "speaker"
                } else {
                    "source"
                };
                let _ = AssociativeMemory::reinforce_prototype(
                    &self.db,
                    eff_speaker_key,
                    proto_kind,
                    eff_speaker_label,
                    rw_reward,
                    None,
                    now_done,
                );
            }
            self.emit_activation(
                "cortex",
                0.76,
                turn_valence,
                if voice_mode { "Spoken reply generated" } else { "Cortical reply generated" },
                joined_reply.chars().take(100).collect::<String>(),
            )
            .await;
        }

        Ok(ChatReply {
            text: joined_reply,
            bubbles,
            state,
            policy,
            silent_closure: false,
        })
    }

    pub async fn log_user_note(&self, note: &str) -> Result<String, String> {
        let trimmed = note.trim();
        if trimmed.is_empty() {
            return Err("Note cannot be empty".to_string());
        }
        let payload = serde_json::json!({ "text": trimmed }).to_string();
        self.db.insert_episodic_event("user_note", &payload)?;
        let lower = trimmed.to_ascii_lowercase();
        if ["travel", "flight", "trip", "sick", "ill", "fever", "jetlag"]
            .iter()
            .any(|kw| lower.contains(kw))
            && !self.plasticity_gate.is_locked()
        {
            self.plasticity_gate.toggle();
            self.current_state.lock().await.plasticity_locked = true;
            return Ok(format!(
                "Logged note and froze adaptive weights to protect your baselines: \"{trimmed}\""
            ));
        }
        Ok(format!("Logged episodic note: \"{trimmed}\""))
    }
}
