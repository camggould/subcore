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
    pub async fn build_snapshot(&self) -> Result<LiveSnapshot, String> {
        let mut state = self.current_state.lock().await.clone();
        state.plasticity_locked = self.plasticity_gate.is_locked();
        let policy = self.current_policy.lock().await.clone();
        let thalamus = self.current_thalamus.lock().await.clone();
        let locus_coeruleus = self.current_lc.lock().await.clone();
        let basal_ganglia = self.current_bg.lock().await.clone();
        let batt_w = *self.last_battery_watts.lock().await;
        let energy = self
            .db
            .summarize_energy_24h(batt_w)
            .unwrap_or(EnergySummary {
                window_hours: 0.0,
                local_joules_24h: 0.0,
                cortical_est_joules_24h: 0.0,
                total_joules_24h: 0.0,
                est_joules_saved_24h: 0.0,
                avg_local_mw: 0.0,
                avg_total_mw: 0.0,
                human_brain_power_pct: 0.0,
                subcortical_ops_24h: 0,
                cortical_calls_24h: 0,
                wakeups_saved_24h: 0,
                offload_ratio_pct: 100.0,
                battery_system_watts: batt_w,
            });
        let latest_tick = self.db.get_latest_telemetry_tick().unwrap_or(None);
        let recent_events = self.db.get_recent_events(8).unwrap_or_default();
        let chat_history = self.db.get_recent_messages(60).unwrap_or_default();
        let recent_actions = self.db.get_recent_actuator_actions(8).unwrap_or_default();
        let coros_status = self.coros_status.lock().await.clone();
        let style = self
            .style_learner
            .lock()
            .await
            .compute_policy(&policy.mode, &state);
        let vibe_corrections = self.vibe_learner.lock().await.state.total_corrections;
        let social_rhythm = self.social_rhythm.lock().await.snapshot(Local::now());
        let curiosity = self.curiosity.lock().await.snapshot(
            &self.db,
            &self.settings.inner_notebook_path,
            &self.settings.sandbox_dir,
        );
        let identity = load_agent_identity(&self.db);
        let now_playing = resolve_live_now_playing(&self.db).await;
        let studio = self.studio_status.lock().await.clone();
        let playlist = load_playlist_snapshot(&self.db);
        let insula = self.insula.lock().await.snapshot(Utc::now());
        let memory_vitality = Amygdala::vitality_snapshot(&self.db);
        let dmn = self.dmn.lock().await.snapshot(&self.db);
        let working_memory = self.fabric.lock().await.project_working_memory();
        let associative = AssociativeMemory::snapshot(&self.db);
        let mono_last = self.monologue.lock().await.state.last_thought_at;
        let monologue = InternalMonologue::snapshot(&self.db, mono_last);
        Ok(LiveSnapshot {
            state,
            policy,
            latest_tick,
            recent_events,
            chat_history,
            coros_status,
            thalamus,
            recent_actions,
            locus_coeruleus,
            basal_ganglia,
            energy,
            style,
            vibe_corrections,
            social_rhythm,
            curiosity,
            identity,
            now_playing,
            studio,
            playlist,
            insula,
            memory_vitality,
            dmn,
            working_memory,
            associative,
            monologue,
            stories: self.db.stories_snapshot(Utc::now()),
            chat_in_flight: self.chat_in_flight.load(Ordering::SeqCst),
        })
    }


    /// Trigger one bounded curiosity dive on `topic` (or the top-ranked interest in Subcore's
    /// Interest Graph) with an optional `mode` (`visual_art`, `essay_critique`, `revisit`, `sandbox_tinker`).
    pub async fn trigger_curiosity_forage(
        &self,
        topic: Option<&str>,
        mode: Option<&str>,
    ) -> Result<AgentExperience, String> {
        if self
            .foraging_in_progress
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .is_err()
        {
            return Err("A curiosity dive is already running".to_string());
        }
        // Clone tiny CuriosityState so we NEVER hold `self.curiosity` mutex across network/LLM `.await`
        // (holding it previously froze `/api/snapshot` & `/api/curiosity` for up to 5 minutes!).
        let mut cur_work = {
            let cur = self.curiosity.lock().await;
            CuriosityEngine::new(Some(cur.state.clone()))
        };
        let result = cur_work
            .forage_with_mode(&self.db, &self.settings, topic, mode)
            .await;
        {
            let mut cur = self.curiosity.lock().await;
            cur.state = cur_work.state;
            if let Ok(json) = serde_json::to_string(&cur.state) {
                let _ = self.db.set_kv(CURIOSITY_STATE_KV_KEY, &json);
            }
        }
        self.foraging_in_progress.store(false, Ordering::SeqCst);
        if result.is_ok() {
            let mut ins = self.insula.lock().await;
            ins.on_curiosity_dive(2, Utc::now());
            if let Ok(json) = serde_json::to_string(&ins.state) {
                let _ = self.db.set_kv(INSULA_STATE_KV_KEY, &json);
            }
        }
        result
    }


    /// **Generalized Closed-Loop Cortico-Basal Ganglia-Thalamo-Cortical (CBGTC) Agency Daemon.**
    ///
    /// Sleeps with zero CPU cost until woken by `self.agency_wake` (from a cortical pull in chat,
    /// an exciting scroll spark, or an autonomous drive). Once awake, continuously evaluates
    /// `Insula::choose_autonomous_action()` (`Q(a | s') + flow + cortical_pull - acute_satiation`),
    /// executes one natural quantum of the winning action, feeds the REAL affective outcome back
    /// into weights + drives + acute satiation, and either:
    /// - **Continues** (positive reinforcement while genuinely fun/resonant),
    /// - **Pivots across domains** (e.g. Bluesky spark -> Curiosity rabbit hole -> Studio), or
    /// - **Naturally trails off into `rest`** once fulfilled, satiated, bored, or tired.
    pub async fn run_agency_feedback_daemon(self: Arc<Self>) {
        loop {
            self.agency_wake.notified().await;
            if self.settings.mock_hardware {
                continue;
            }
            if self
                .agency_loop_active
                .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
                .is_err()
            {
                continue;
            }

            let mut seen_bsky_uris = std::collections::HashSet::<String>::new();
            let mut hot_cursor: Option<String> = None;
            let mut tl_cursor: Option<String> = None;
            let mut search_cursor: Option<String> = None;
            let mut steps_taken = 0usize;
            let mut last_action = String::new();
            const MAX_BURST_CYCLES: usize = 10;

            while steps_taken < MAX_BURST_CYCLES {
                // Never starve live user chat turns
                if self.chat_in_flight.load(Ordering::SeqCst) {
                    tokio::time::sleep(Duration::from_secs(3)).await;
                    continue;
                }

                let (best_action, best_q, energy, has_pull, pull_topic) = {
                    let mut ins = self.insula.lock().await;
                    let (act, q) = ins.choose_autonomous_action();
                    let e = ins.state.energy;
                    let hp = ins.has_active_pull();
                    let pt = ins.state.pull_topic.clone();
                    if let Ok(json) = serde_json::to_string(&ins.state) {
                        let _ = self.db.set_kv(INSULA_STATE_KV_KEY, &json);
                    }
                    (act, q, e, hp, pt)
                };

                // Natural termination: satiated, bored, tired, or rest won the value surface!
                let should_stop = best_action == "rest"
                    || best_q < 0.28
                    || energy < 0.14
                    || (!has_pull && steps_taken >= 2);
                if should_stop {
                    if steps_taken > 0 {
                        let reason = if energy < 0.14 {
                            "running low on energy — stepping back to recharge"
                        } else if best_action == "rest" {
                            "feeling fulfilled/satiated — settling back into quiet rest"
                        } else {
                            "momentum faded naturally — stepping back"
                        };
                        self.emit_activation(
                            "basal_ganglia",
                            0.55,
                            0.20,
                            format!("Settled after {steps_taken} cycles"),
                            reason.to_string(),
                        )
                        .await;
                    }
                    break;
                }

                let pivoted = !last_action.is_empty() && last_action != best_action;
                if pivoted {
                    self.emit_activation(
                        "basal_ganglia",
                        0.84,
                        0.45,
                        format!("Pivoted {last_action} → {best_action}"),
                        format!("Value surface shifted (score {best_q:.2})"),
                    )
                    .await;
                }

                let mut step_reward = 0.0_f64;
                let mut handoff_to_studio = false;
                let locked = self.plasticity_gate.is_locked();
                let agency_conns = self.settings.effective().connections;

                match best_action.as_str() {
                    "browse_feed" => {
                        if agency_conns.bluesky.can_read() && self.settings.bluesky_configured() {
                            match self
                                .run_bluesky_scroll_batch(
                                    pull_topic.as_deref(),
                                    &mut seen_bsky_uris,
                                    &mut hot_cursor,
                                    &mut tl_cursor,
                                    &mut search_cursor,
                                )
                                .await
                            {
                                Ok(val) => {
                                    step_reward = val
                                        .get("reward")
                                        .and_then(|v| v.as_f64())
                                        .unwrap_or(0.0);
                                    info!(
                                        "CBGTC cycle #{}: browse_feed -> reward={:+.2} (fresh={})",
                                        steps_taken + 1,
                                        step_reward,
                                        val.get("fresh_count").and_then(|v| v.as_u64()).unwrap_or(0)
                                    );
                                }
                                Err(err) => {
                                    warn!("CBGTC browse_feed error: {err}");
                                    let mut ins = self.insula.lock().await;
                                    ins.apply_closed_loop_feedback("browse_feed", -0.35);
                                    step_reward = -0.35;
                                }
                            }
                        } else {
                            let mut ins = self.insula.lock().await;
                            ins.apply_closed_loop_feedback("browse_feed", -0.40);
                            step_reward = -0.40;
                        }
                    }
                    "explore_novelty" | "revisit_comfort" => {
                        if !agency_conns.web_discovery.can_read() {
                            let mut ins = self.insula.lock().await;
                            ins.apply_closed_loop_feedback(&best_action, -0.35);
                            step_reward = -0.35;
                        } else {
                        let mode = if best_action == "revisit_comfort" {
                            Some("revisit")
                        } else {
                            None
                        };
                        match self
                            .trigger_curiosity_forage(pull_topic.as_deref(), mode)
                            .await
                        {
                            Ok(exp) => {
                                let ins_snap = self.insula.lock().await.snapshot(Utc::now());
                                let (emo_w, emo_v, _) = Amygdala::score_emotion(
                                    &format!("{} {}", exp.title, exp.reflection),
                                    Some(&ins_snap),
                                );
                                step_reward = if best_action == "revisit_comfort" {
                                    (0.45 + emo_v * 0.40).clamp(-0.4, 0.90)
                                } else {
                                    (emo_w * 0.55 + emo_v * 0.35 + exp.shareability * 0.15)
                                        .clamp(-0.4, 0.92)
                                };
                                let cur_features = {
                                    let mut ins = self.insula.lock().await;
                                    let feats = ins.policy_features();
                                    if best_action == "revisit_comfort" {
                                        ins.on_comfort_ritual(0.82, Utc::now());
                                    }
                                    ins.observe_action_outcome(&best_action, step_reward, locked);
                                    ins.apply_closed_loop_feedback(&best_action, step_reward);
                                    if step_reward >= 0.62 {
                                        ins.state.creative_itch =
                                            (ins.state.creative_itch + 0.10).clamp(0.0, 1.0);
                                    }
                                    if let Ok(json) = serde_json::to_string(&ins.state) {
                                        let _ = self.db.set_kv(INSULA_STATE_KV_KEY, &json);
                                    }
                                    feats
                                };
                                let cur_summary = format!(
                                    "Explored {} ({}): {}",
                                    exp.title,
                                    exp.source,
                                    exp.reflection.chars().take(120).collect::<String>()
                                );
                                let cur_ctx = SensoryContextInput {
                                    text: cur_summary.clone(),
                                    speaker_key: None,
                                    speaker_label: None,
                                    music_cue: None,
                                    location_vibe: Some("curiosity".to_string()),
                                    insula: Some(ins_snap),
                                    valence: emo_v,
                                    arousal: emo_w,
                                };
                                let _ = AssociativeMemory::record_action_engram(
                                    &self.db,
                                    &cur_ctx,
                                    &cur_summary,
                                    Some(best_action.clone()),
                                    Some(cur_features),
                                    Local::now(),
                                    Utc::now(),
                                );
                                self.emit_activation(
                                    "curiosity",
                                    emo_w.max(0.60),
                                    emo_v,
                                    format!("Chained exploration: {}", exp.source),
                                    exp.title.clone(),
                                )
                                .await;
                            }
                            Err(err) => {
                                warn!("CBGTC {} skipped: {err}", best_action);
                                let mut ins = self.insula.lock().await;
                                ins.apply_closed_loop_feedback(&best_action, -0.25);
                                step_reward = -0.25;
                            }
                        }
                        }
                    }
                    "monologue" => {
                        let can_think_now = {
                            let ins_snap = self.insula.lock().await.snapshot(Utc::now());
                            self.monologue.lock().await.should_think(&ins_snap, Utc::now())
                        };
                        if can_think_now {
                            let ok = self.trigger_monologue_thought_with_mode(false).await.is_ok();
                            step_reward = if ok { 0.24 } else { -0.18 };
                        } else {
                            // Recently thought — naturally satiate reflection so the loop pivots or rests
                            step_reward = -0.22;
                        }
                        let mut ins = self.insula.lock().await;
                        ins.apply_closed_loop_feedback("monologue", step_reward);
                        if let Ok(json) = serde_json::to_string(&ins.state) {
                            let _ = self.db.set_kv(INSULA_STATE_KV_KEY, &json);
                        }
                    }
                    "build_studio" => {
                        let studio_busy = self.studio_status.lock().await.active;
                        if !studio_busy && agency_conns.creative_builds.can_write_autonomous() {
                            let atelier_snap = crate::core::atelier::Atelier::snapshot(&self.db);
                            let (title, goal) = if let Some(arc) = atelier_snap.active_arcs.first() {
                                (
                                    arc.title.clone(),
                                    format!(
                                        "Resume your ongoing arc \"{}\" (slug `{}`, session #{}). Next frontier: {}.",
                                        arc.title,
                                        arc.slug,
                                        arc.sessions + 1,
                                        arc.current_frontier
                                    ),
                                )
                            } else if let Some(ref t) = pull_topic {
                                (
                                    format!("Arc: {t}"),
                                    format!(
                                        "A real spark pulled you into Studio around \"{t}\". Check your Living Atelier and compound prior work or start a multi-session arc with `<studio_checkpoint>`."
                                    ),
                                )
                            } else {
                                (
                                    "Workbench Session".to_string(),
                                    "An internal pull brought you to the workbench — run an experiment, analyze results, or advance an active multi-session arc in `/workspace` with `<studio_checkpoint>`."
                                        .to_string(),
                                )
                            };
                            self.emit_activation(
                                "cortex",
                                0.90,
                                0.65,
                                "Closed-loop handoff → Studio",
                                title.clone(),
                            )
                            .await;
                            let _ = self
                                .spawn_creative_studio_loop(
                                    goal,
                                    Some(title),
                                    "Sparked from closed-loop agency".to_string(),
                                    Some(0.05),
                                    String::new(),
                                    Vec::new(),
                                )
                                .await;
                            let mut ins = self.insula.lock().await;
                            ins.apply_closed_loop_feedback("build_studio", 0.55);
                            if let Ok(json) = serde_json::to_string(&ins.state) {
                                let _ = self.db.set_kv(INSULA_STATE_KV_KEY, &json);
                            }
                            handoff_to_studio = true;
                        } else {
                            let mut ins = self.insula.lock().await;
                            ins.apply_closed_loop_feedback("build_studio", -0.20);
                        }
                    }
                    "post_story" => {
                        let recent_count = self.db.list_active_stories(Utc::now()).len();
                        let last_story_recent = self
                            .db
                            .list_active_stories(Utc::now())
                            .last()
                            .map(|s| (Utc::now() - s.created_at).num_minutes() < 35)
                            .unwrap_or(false);
                        if recent_count < 10 && !last_story_recent {
                            match self.post_autonomous_story(None).await {
                                Ok(_) => {
                                    step_reward = 0.44;
                                }
                                Err(_) => {
                                    step_reward = -0.15;
                                }
                            }
                        } else {
                            step_reward = -0.22;
                        }
                        let mut ins = self.insula.lock().await;
                        ins.apply_closed_loop_feedback("post_story", step_reward);
                        if let Ok(json) = serde_json::to_string(&ins.state) {
                            let _ = self.db.set_kv(INSULA_STATE_KV_KEY, &json);
                        }
                    }
                    "reach_out" => {
                        // Only reach out if Basal Ganglia approves AND we have a genuinely exciting unshared find
                        let unshared = self.db.get_best_unshared_experience(0.68).ok().flatten();
                        if let Some(exp) = unshared {
                            let bg_go = {
                                let st = self.current_state.lock().await.clone();
                                let th = self.current_thalamus.lock().await.clone();
                                let mut bg = self.basal_ganglia.lock().await;
                                bg.decide_proactive_wake("excitement_chain", &st, &th, 0.0, Utc::now()).go
                            };
                                if bg_go {
                                let agent_name = load_agent_identity(&self.db).name;
                                let url_bit = exp
                                    .url
                                    .as_deref()
                                    .map(|u| format!(" ({u})"))
                                    .unwrap_or_default();
                                let uname = self.settings.effective_user_name();
                                let voice_anchor = StyleLearner::live_voice_anchor(&self.db);
                                let recent_assistant =
                                    StyleLearner::recent_assistant_messages(&self.db, 6);
                                let share_prompt = format!(
                                    "You are {agent_name}. Something you came across is still sitting with you enough to text {uname}.\n\
                                     {voice_anchor}\n\n\
                                     Item: \"{}\" ({}{url_bit})\n\
                                     Your raw reaction: \"{}\"\n\n\
                                     Drop a short, natural text matching your exact voice above (same casing, rhythm, looseness). \
                                     Jump straight into what hit you — no stock opener, no polished newsletter recap, no markdown italics — or reply `SILENT` if it doesn't feel worth texting right now.",
                                    exp.title, exp.source, exp.reflection
                                );
                                let raw_ping = generate_with_agy(&share_prompt, &self.settings, false, Some("low"))
                                    .await
                                    .ok()
                                    .map(|s| s.trim().trim_matches('"').to_string())
                                    .filter(|s| {
                                        !s.is_empty()
                                            && !s.eq_ignore_ascii_case("SILENT")
                                            && !s.to_ascii_uppercase().starts_with("SILENT")
                                            && !InternalMonologue::is_too_repetitive(s, &recent_assistant)
                                    });
                                if let Some(ping_text) = raw_ping {
                                    let _ = self.db.insert_chat_message("assistant", &ping_text, Some("Excitement"), true);
                                    if let Some(eid) = exp.id {
                                        let _ = self.db.mark_experience_shared(eid);
                                    }
                                    if crate::actuators::has_iphone_push_channel(&self.settings, &self.db) {
                                        let preview: String = ping_text.chars().take(180).collect();
                                        let _ = MotorCortex::execute(
                                            ActuatorRequest::PushNotify {
                                                title: agent_name,
                                                body: preview,
                                                priority: 3,
                                                tags: vec!["sparkles".to_string()],
                                                reason: format!("closed-loop share: {}", exp.title),
                                            },
                                            &self.settings,
                                            &self.db,
                                        )
                                        .await;
                                    }
                                    step_reward = 0.58;
                                } else {
                                    step_reward = -0.15;
                                }
                            } else {
                                step_reward = -0.25;
                            }
                        } else {
                            step_reward = -0.25;
                        }
                        let mut ins = self.insula.lock().await;
                        if step_reward > 0.0 {
                            ins.on_proactive_ping(Utc::now());
                        }
                        ins.apply_closed_loop_feedback("reach_out", step_reward);
                        if let Ok(json) = serde_json::to_string(&ins.state) {
                            let _ = self.db.set_kv(INSULA_STATE_KV_KEY, &json);
                        }
                    }
                    _ => break,
                }

                steps_taken += 1;
                last_action = best_action.clone();

                self.emit_activation(
                    "basal_ganglia",
                    (0.55 + step_reward.abs() * 0.35).clamp(0.45, 0.95),
                    step_reward,
                    format!("CBGTC cycle #{steps_taken}: {best_action}"),
                    format!("reward {step_reward:+.2} (score {best_q:.2})"),
                )
                .await;

                if handoff_to_studio {
                    break;
                }

                // Natural human pacing between cycles: brisker when excited, calmer when winding down
                let pace_sec = if step_reward >= 0.45 {
                    12
                } else if step_reward >= 0.15 {
                    18
                } else {
                    24
                };
                tokio::time::sleep(Duration::from_secs(pace_sec)).await;
            }

            self.agency_loop_active.store(false, Ordering::SeqCst);
        }
    }


    pub async fn trigger_dmn_wander(&self) -> Result<(String, crate::schemas::DmnSnapshot), String> {
        let insula_snap = self.insula.lock().await.snapshot(Utc::now());
        let mut dmn_work = {
            let dmn = self.dmn.lock().await;
            DefaultModeNetwork::new(Some(dmn.state.clone()))
        };
        let dec = dmn_work
            .wander_once(&self.db, &self.settings, Some(&insula_snap))
            .await?;
        let snap = {
            let mut dmn = self.dmn.lock().await;
            dmn.state = dmn_work.state;
            if let Ok(json) = serde_json::to_string(&dmn.state) {
                let _ = self.db.set_kv(DMN_STATE_KV_KEY, &json);
            }
            dmn.snapshot(&self.db)
        };
        Ok((format!("{dec:?}"), snap))
    }

    /// Build the live proprioceptive HarnessSelfModel reflecting all currently wired
    /// organs, senses, actuators, playlist, sandbox, deploy repo, and boundaries.
    pub async fn build_self_model(
        &self,
        live_music: Option<&NowPlayingState>,
        totem: Option<&TotemHubSnapshot>,
    ) -> HarnessSelfModel {
        let identity = load_agent_identity(&self.db);
        // Keep Bluesky mentions & timeline fresh in real time whenever Mote thinks or chats!
        if self.settings.bluesky_configured() && self.settings.bsky_enabled && !self.settings.mock_hardware {
            let st_bsky = BlueskyClient::load_state(&self.db);
            let stale = st_bsky
                .last_poll_at
                .map(|t| (Utc::now() - t).num_seconds() >= 60)
                .unwrap_or(true);
            if stale || st_bsky.recent_notifications.is_empty() {
                let mut client = self.bluesky.lock().await;
                let _ = client.refresh_inbox_cache(&self.settings, &self.db).await;
            }
        }
        let studio = self.studio_status.lock().await.clone();
        let insula = self.insula.lock().await.snapshot(Utc::now());
        let dmn = self.dmn.lock().await.snapshot(&self.db);
        let working_memory = self.fabric.lock().await.project_working_memory();
        let mono_last = self.monologue.lock().await.state.last_thought_at;
        let monologue = InternalMonologue::snapshot(&self.db, mono_last);
        HarnessSelfModel::build(
            &self.settings,
            &self.db,
            identity,
            &studio,
            Some(&insula),
            Some(&dmn),
            Some(&working_memory),
            Some(&monologue),
            live_music,
            totem,
        )
    }

    /// Online LVQ Vibe correction: teaches the VibeLearner what `target_vibe` feels like
    /// on your real current biometric + phone + Mac signals.
    pub async fn correct_vibe(&self, target_vibe: &str) -> Result<(String, LiveSnapshot), String> {
        let state = self.current_state.lock().await.clone();
        let thalamus_snap = self.current_thalamus.lock().await.clone();
        let latest_tick = self.db.get_latest_telemetry_tick().unwrap_or(None);
        let locked = self.plasticity_gate.is_locked();

        let (hrv_delta, streak, switches_10m, learned_hours) = {
            let core = self.predictive_core.lock().await;
            (
                latest_tick.as_ref().and_then(|t| core.hrv_delta_pct(t)),
                core.focus_streak_minutes(self.settings.tick_interval_sec),
                core.context_switches_last_10m(),
                core.learned_hours_count(),
            )
        };

        let x = VibeLearner::encode_features(
            &state,
            latest_tick.as_ref(),
            Some(&thalamus_snap),
            hrv_delta,
            streak,
            switches_10m,
        );

        let msg = {
            let mut vl = self.vibe_learner.lock().await;
            let res = vl.adapt_to_label(target_vibe, &x, locked)?;
            if let Ok(json) = serde_json::to_string(&vl.state) {
                let _ = self.db.set_kv(VIBE_LEARNER_KV_KEY, &json);
            }
            let sl = self.style_learner.lock().await;
            let style_pol = sl.compute_policy(target_vibe, &state);
            let pol = compute_modulation_policy(
                &vl,
                &style_pol,
                &state,
                latest_tick.as_ref(),
                Some(&thalamus_snap),
                hrv_delta,
                streak,
                switches_10m,
                learned_hours,
            );
            *self.current_policy.lock().await = pol;
            res
        };

        let snap = self.build_snapshot().await?;
        Ok((msg, snap))
    }

    pub async fn record_user_feedback(&self, positive: bool) -> Result<BasalGangliaSnapshot, String> {
        let locked = self.plasticity_gate.is_locked();
        let reward = if positive { 1.0 } else { -1.0 };
        let active_vibe = self.current_policy.lock().await.mode.clone();

        // 1. Update Basal Ganglia Go/No-Go bandit
        let snap = {
            let mut bg = self.basal_ganglia.lock().await;
            bg.record_reward(None, reward, locked);
            if let Ok(json) = serde_json::to_string(&bg.state) {
                let _ = self.db.set_kv(BASAL_GANGLIA_KV_KEY, &json);
            }
            bg.snapshot()
        };
        *self.current_bg.lock().await = snap.clone();

        // 2. Update StyleLearner continuous dials
        {
            let mut sl = self.style_learner.lock().await;
            sl.observe_feedback(positive, &active_vibe, locked);
            if let Ok(json) = serde_json::to_string(&sl.state) {
                let _ = self.db.set_kv(STYLE_LEARNER_KV_KEY, &json);
            }
        }

        // 3. Score latest assistant turn for Voice Anchor selection + reinforce Insula learned policy
        let _ = self
            .db
            .adjust_latest_assistant_engagement(if positive { 1.2 } else { -1.2 });
        {
            let mut ins = self.insula.lock().await;
            ins.observe_action_outcome("reach_out", if positive { 0.85 } else { -0.75 }, locked);
            if let Ok(json) = serde_json::to_string(&ins.state) {
                let _ = self.db.set_kv(INSULA_STATE_KV_KEY, &json);
            }
        }

        Ok(snap)
    }

}
