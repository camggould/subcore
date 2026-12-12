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
    /// Run one zero-social-pressure Internal Monologue thought on Apple's local 3B chip
    /// (0 cloud tokens, does NOT touch social_saturation). Also detects newly wired organs!
    pub async fn trigger_monologue_thought(&self) -> Result<MonologueEntry, String> {
        self.trigger_monologue_thought_with_mode(true).await
    }

    pub async fn trigger_monologue_thought_with_mode(
        &self,
        manual: bool,
    ) -> Result<MonologueEntry, String> {
        let now_utc = Utc::now();
        let identity = load_agent_identity(&self.db);
        let insula_snap = self.insula.lock().await.snapshot(now_utc);
        let dmn_snap = self.dmn.lock().await.snapshot(&self.db);
        let (wm_snap, mut live_strands) = {
            let fab = self.fabric.lock().await;
            let wm = fab.project_working_memory();
            // Gather diverse, non-habituated live cells (scored by salience * freshness)
            let mut scored: Vec<(f32, String)> = fab
                .state
                .cells
                .iter()
                .filter(|c| c.kind != "person" && !c.label.trim().is_empty())
                .map(|c| {
                    let freshness = (1.0 - c.adaptation).max(0.15);
                    let score = (c.activation + c.tension * 0.8 + c.myelination * 0.3) * freshness;
                    (score, c.label.clone())
                })
                .collect();
            scored.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
            let strands: Vec<String> = scored.into_iter().take(5).map(|(_, s)| s).collect();
            (wm, strands)
        };
        if let Ok(finds) = self.db.list_agent_experiences(4) {
            for f in finds {
                let s = format!("{} ({})", f.title, f.source);
                if !live_strands.iter().any(|x| x == &s) {
                    live_strands.push(s);
                }
            }
        }
        let self_model = self.build_self_model(None, None).await;
        let current_caps = self_model.capability_names();
        let np_text = load_now_playing(&self.db).and_then(|np| {
            if np.is_playing {
                np.title.map(|t| match np.artist {
                    Some(a) => format!("{t} — {a}"),
                    None => t,
                })
            } else {
                None
            }
        });

        let entry = {
            let mut mono = self.monologue.lock().await;
            let new_caps = mono.detect_new_capabilities(&current_caps);
            let res = mono
                .think_once(
                    &self.settings,
                    &self.db,
                    &identity.name,
                    &insula_snap,
                    &dmn_snap,
                    &wm_snap,
                    &new_caps,
                    np_text.as_deref(),
                    &live_strands,
                    manual,
                    now_utc,
                )
                .await;
            if let Ok(json) = serde_json::to_string(&mono.state) {
                let _ = self.db.set_kv(MONOLOGUE_STATE_KV_KEY, &json);
            }
            res
        }?;

        {
            let mut ins = self.insula.lock().await;
            ins.on_monologue_thought(Utc::now());
            if let Ok(json) = serde_json::to_string(&ins.state) {
                let _ = self.db.set_kv(INSULA_STATE_KV_KEY, &json);
            }
        }

        self.emit_activation(
            "monologue",
            0.72,
            0.15,
            format!("Internal thought ({})", entry.kind),
            entry.content.chars().take(120).collect::<String>(),
        )
        .await;
        Ok(entry)
    }

    pub async fn run_sensor_tick(&self, poll_coros: bool) {
        let eff_conns = self.settings.effective().connections;
        if !eff_conns.physiology.can_read() {
            *self.coros_status.lock().await = "disabled".to_string();
        } else if poll_coros && self.settings.is_primary_agent {
            *self.coros_status.lock().await = "syncing".to_string();
            match poll_coros_via_agy(&self.settings).await {
                Ok(result) => {
                    let coros_tick = result.tick;
                    info!(
                        "COROS synced: hr={:?} hrv={:?} (7d={:?}) rec={:?}% stress={:?} sleep={:?} workouts={}",
                        coros_tick.hr_bpm,
                        coros_tick.hrv_ms,
                        coros_tick.hrv_7d_baseline_ms,
                        coros_tick.recovery_pct,
                        coros_tick.stress_score,
                        coros_tick.sleep_score,
                        result.recent_workouts.len()
                    );
                    if !result.recent_workouts.is_empty() {
                        if let Ok(json) = serde_json::to_string(&result.recent_workouts) {
                            let _ = self.db.set_kv(RECENT_WORKOUTS_KV_KEY, &json);
                        }
                    }
                    *self.last_coros_tick.lock().await = Some(coros_tick);
                    *self.coros_status.lock().await = if self.settings.mock_hardware {
                        "simulated".to_string()
                    } else {
                        "live".to_string()
                    };
                }
                Err(err) => {
                    warn!("COROS poll failed: {err}");
                    *self.coros_status.lock().await = "error".to_string();
                }
            }
        }

        let tick_start = Instant::now();
        let (mac_tick, wiz_tick, batt_watts) = tokio::join!(
            sample_mac_telemetry(self.settings.mock_hardware),
            read_wiz_state(&self.settings),
            EnergyMeter::sample_mac_battery_watts(self.settings.mock_hardware)
        );
        *self.last_battery_watts.lock().await = batt_watts;
        let coros_tick = self.last_coros_tick.lock().await.clone();

        let mut composite = TelemetryTick {
            timestamp: Utc::now(),
            source: "composite".to_string(),
            hr_bpm: coros_tick.as_ref().and_then(|c| c.hr_bpm),
            hrv_ms: coros_tick.as_ref().and_then(|c| c.hrv_ms),
            hrv_7d_baseline_ms: coros_tick.as_ref().and_then(|c| c.hrv_7d_baseline_ms),
            stress_score: coros_tick.as_ref().and_then(|c| c.stress_score),
            sleep_score: coros_tick.as_ref().and_then(|c| c.sleep_score),
            sleep_hours: coros_tick.as_ref().and_then(|c| c.sleep_hours),
            recovery_pct: coros_tick.as_ref().and_then(|c| c.recovery_pct),
            training_load: coros_tick.as_ref().and_then(|c| c.training_load),
            last_workout_id: coros_tick.as_ref().and_then(|c| c.last_workout_id.clone()),
            last_workout_summary: coros_tick
                .as_ref()
                .and_then(|c| c.last_workout_summary.clone()),
            wiz_power_on: wiz_tick.wiz_power_on,
            wiz_brightness: wiz_tick.wiz_brightness,
            wiz_color_temp: wiz_tick.wiz_color_temp,
            mac_idle_sec: mac_tick.mac_idle_sec,
            mac_app_category: mac_tick.mac_app_category,
            focus_streak_min: None,
        };

        let locked = self.plasticity_gate.is_locked();
        let (next_state, anomalies, hrv_delta, streak, switches_10m, learned_hours, serialized_learned) = {
            let mut core = self.predictive_core.lock().await;
            let (st, anom) = core.step(&composite, locked, self.settings.tick_interval_sec);
            let streak = core.focus_streak_minutes(self.settings.tick_interval_sec);
            composite.focus_streak_min = Some(streak);
            let hrv_delta = core.hrv_delta_pct(&composite);
            let switches_10m = core.context_switches_last_10m();
            let learned_hours = core.learned_hours_count();
            let learned_json = serde_json::to_string(&core.learned).ok();
            (st, anom, hrv_delta, streak, switches_10m, learned_hours, learned_json)
        };

        let (thalamus_snap, serialized_thalamus) = {
            let mut th = self.thalamus.lock().await;
            let snap = th.fuse_tick(&composite, &next_state, locked);
            let json = serde_json::to_string(&th.state).ok();
            (snap, json)
        };

        let policy = {
            let vl = self.vibe_learner.lock().await;
            let sl = self.style_learner.lock().await;
            let prelim_x = VibeLearner::encode_features(
                &next_state,
                Some(&composite),
                Some(&thalamus_snap),
                hrv_delta,
                streak,
                switches_10m,
            );
            let top_name = vl
                .score(&prelim_x)
                .first()
                .map(|v| v.name.clone())
                .unwrap_or_else(|| "Clear".to_string());
            let style_pol = sl.compute_policy(&top_name, &next_state);
            compute_modulation_policy(
                &vl,
                &style_pol,
                &next_state,
                Some(&composite),
                Some(&thalamus_snap),
                hrv_delta,
                streak,
                switches_10m,
                learned_hours,
            )
        };

        let now_utc = Utc::now();
        let (lc_snap, serialized_lc) = {
            let mut lc = self.locus_coeruleus.lock().await;
            let (_spiked, snap) = lc.integrate(&next_state, &thalamus_snap, composite.mac_idle_sec, now_utc);
            let json = serde_json::to_string(&lc.state).ok();
            (snap, json)
        };

        // Check if an older proactive nudge went ignored -> implicit negative reward for Basal Ganglia
        let bg_snap_after_decay = {
            let mut bg = self.basal_ganglia.lock().await;
            if bg.penalize_ignored_nudge_if_stale(now_utc, locked) {
                if let Ok(json) = serde_json::to_string(&bg.state) {
                    let _ = self.db.set_kv(BASAL_GANGLIA_KV_KEY, &json);
                }
            }
            bg.snapshot()
        };

        let subcortical_us = tick_start.elapsed().as_micros() as u64;
        EnergyMeter::record_subcortical_op(
            &self.db,
            &self.settings,
            "subcortical_tick",
            "tier0_reflex",
            subcortical_us,
        );

        if let Err(err) = self.db.insert_telemetry_tick(&composite) {
            warn!("Failed to store telemetry tick: {err}");
        }
        if let Err(err) = self.db.insert_state_snapshot(&next_state) {
            warn!("Failed to store state snapshot: {err}");
        }
        if let Some(json) = serialized_learned {
            if let Err(err) = self.db.set_kv(LEARNED_STATE_KV_KEY, &json) {
                warn!("Failed to persist learned circadian model: {err}");
            }
        }
        if let Some(json) = serialized_thalamus {
            if let Err(err) = self.db.set_kv(THALAMUS_STATE_KV_KEY, &json) {
                warn!("Failed to persist Thalamus Kalman state: {err}");
            }
        }
        if let Some(json) = serialized_lc {
            let _ = self.db.set_kv(LOCUS_COERULEUS_KV_KEY, &json);
        }

        *self.current_state.lock().await = next_state.clone();
        *self.current_policy.lock().await = policy.clone();
        *self.current_thalamus.lock().await = thalamus_snap.clone();
        *self.current_lc.lock().await = lc_snap;
        *self.current_bg.lock().await = bg_snap_after_decay;

        let checkins = self.db.list_checkins().unwrap_or_default();
        let now_local = Local::now();
        let today_local = now_local.format("%Y-%m-%d").to_string();
        let now_hhmm = now_local.format("%H:%M").to_string();

        // Step Mote's own Insula + 4-D coupled EndocrineField (solar angle, Ambient Vision room luma,
        // and user physiological friction -> melatonin, strain, bonding, drive & full PAD affect!)
        let studio_active_now = self.studio_status.lock().await.active;
        let room_luma_for_endo = {
            let vis = self.vision.lock().await;
            if vis.state.enabled {
                vis.state.last_luma
            } else {
                None
            }
        };
        let (insula_snap, learned_action, learned_q) = {
            let mut ins = self.insula.lock().await;
            ins.step_with_environment(
                now_utc,
                studio_active_now,
                thalamus_snap.solar_elevation_deg,
                room_luma_for_endo,
                Some(next_state.friction),
            );
            let (act, q) = ins.choose_autonomous_action();
            if let Ok(json) = serde_json::to_string(&ins.state) {
                let _ = self.db.set_kv(INSULA_STATE_KV_KEY, &json);
            }
            (ins.snapshot(now_utc), act, q)
        };
        if insula_snap.boredom >= 0.65 || insula_snap.creative_itch >= 0.72 {
            self.emit_activation(
                "insula",
                insula_snap.boredom.max(insula_snap.creative_itch),
                if insula_snap.boredom >= 0.72 { -0.25 } else { 0.35 },
                format!("Insula pressure: {}", insula_snap.dominant_drive),
                insula_snap.felt_texture.clone(),
            )
            .await;
        }

        // Periodic zero-token Amygdala memory forgetting / decay pass (~hourly)
        {
            let mut last_decay = self.last_decay_pass_at.lock().await;
            let should_decay = last_decay
                .map(|t| (now_utc - t).num_minutes() >= 60)
                .unwrap_or(true);
            if should_decay && !self.plasticity_gate.is_locked() {
                *last_decay = Some(now_utc);
                let decayed = Amygdala::run_decay_pass(&self.db, now_utc);
                if decayed > 0 {
                    info!("Amygdala forgetting pass decayed {decayed} memory traces.");
                }
            }
        }

        // Default Mode Network (DMN): idle cross-temporal memory stitching & mind-changes
        let last_user_chat_for_dmn = self.social_rhythm.lock().await.state.last_user_chat_at;
        let should_dmn_wander = {
            let dmn = self.dmn.lock().await;
            dmn.should_wander(
                composite.mac_idle_sec,
                now_utc,
                last_user_chat_for_dmn,
                Some(&insula_snap),
                self.settings.mock_hardware,
            )
        };
        if should_dmn_wander && insula_snap.energy >= 0.12 {
            let mut dmn_work = {
                let dmn = self.dmn.lock().await;
                DefaultModeNetwork::new(Some(dmn.state.clone()))
            };
            let dmn_res = dmn_work
                .wander_once(&self.db, &self.settings, Some(&insula_snap))
                .await;
            if dmn_res.is_ok() {
                let mut dmn = self.dmn.lock().await;
                dmn.state = dmn_work.state;
                if let Ok(json) = serde_json::to_string(&dmn.state) {
                    let _ = self.db.set_kv(DMN_STATE_KV_KEY, &json);
                }
            }
            match dmn_res {
                Ok(decision) => {
                    {
                        let mut ins = self.insula.lock().await;
                        ins.on_dmn_wander(Utc::now());
                        if let Ok(json) = serde_json::to_string(&ins.state) {
                            let _ = self.db.set_kv(INSULA_STATE_KV_KEY, &json);
                        }
                    }
                    info!("DMN wander completed: {decision:?}");
                    let detail = format!("{decision:?}");
                    let _ = InternalMonologue::log_impulse(
                        &self.db,
                        "dmn_whisper",
                        &format!("DMN · {}", insula_snap.dominant_drive),
                        &detail,
                        None,
                        false,
                        now_utc,
                    );
                    self.emit_activation("dmn", 0.78, 0.25, "DMN memory synthesis", detail)
                        .await;
                }
                Err(err) => warn!("DMN wander skipped: {err}"),
            }
        }

        // Living Pattern Fabric tick: smooth working-memory decay, aesthetic adaptation recovery,
        // autonomous Prospective Memory cue check, and quiet-state REM counterfactual bridging!
        if !self.settings.mock_hardware {
            let tick_cue_text = format!(
                "{} {} {} {}",
                thalamus_snap.solar_phase,
                thalamus_snap
                    .ios_state
                    .as_ref()
                    .and_then(|s| s.location_context.as_deref())
                    .unwrap_or(""),
                thalamus_snap
                    .ios_state
                    .as_ref()
                    .and_then(|s| s.focus_mode.as_deref())
                    .unwrap_or(""),
                policy.mode
            );
            let tick_ctx = SensoryContextInput {
                text: tick_cue_text,
                location_vibe: Some(format!("{} {}", thalamus_snap.solar_phase, policy.mode)),
                insula: Some(insula_snap.clone()),
                valence: insula_snap.endocrine.valence,
                arousal: insula_snap.endocrine.arousal,
                ..Default::default()
            };
            let tick_vec = AssociativeMemory::encode_sensory_context(&tick_ctx, Local::now());
            let action_scores_for_horizon = self.insula.lock().await.score_actions();
            let (triggered_intents, rem_pair, refreshed_horizon) = {
                let mut fab = self.fabric.lock().await;
                let res = fab.resonate_and_spread(
                    &tick_vec,
                    None,
                    insula_snap.endocrine.valence as f32,
                    insula_snap.endocrine.arousal as f32,
                    Local::now(),
                    now_utc,
                    self.plasticity_gate.is_locked(),
                );
                let rem = fab.quiet_rem_replay(insula_snap.endocrine.quiet, now_utc);
                // Re-simulate the 4-step forward Day Horizon (~every 90 min or on fresh boot)
                let horizon_due = fab
                    .state
                    .day_horizon
                    .as_ref()
                    .map(|h| (now_utc - h.generated_at).num_minutes() >= 90)
                    .unwrap_or(true);
                let new_h = if horizon_due {
                    Some(fab.simulate_day_horizon(
                        &insula_snap,
                        &action_scores_for_horizon,
                        Local::now(),
                        now_utc,
                    ))
                } else {
                    None
                };
                fab.save(&self.db);
                (res.triggered_intentions, rem, new_h)
            };
            if let Some(h) = refreshed_horizon {
                self.emit_activation(
                    "fabric",
                    0.72,
                    0.25,
                    "Day horizon projected",
                    h.summary,
                )
                .await;
            }
            // Automatic Sleep-Time Neocortical Consolidation: whenever quiet REM sleep fires
            // and a local latent Broca server is online, replay recent lived exchanges into the
            // Online 12B LoRA backprop disabled (high wattage + drift risk).
            let _ = &rem_pair;
            for intent in triggered_intents {
                let note = intent
                    .motor
                    .as_ref()
                    .map(|m| m.payload.clone())
                    .unwrap_or_else(|| intent.label.clone());
                let _ = InternalMonologue::log_impulse(
                    &self.db,
                    "prospective_fire",
                    "Prospective cue triggered",
                    &intent.label,
                    Some("intention".to_string()),
                    true,
                    now_utc,
                );
                self.emit_activation(
                    "fabric",
                    0.88,
                    0.45,
                    "Prospective intention woke",
                    note,
                )
                .await;
            }
            if let Some((parent_a, parent_b, bridge)) = rem_pair {
                let agent_name = load_agent_identity(&self.db).name;
                let rem_prompt = format!(
                    "You are {agent_name} drifting in quiet overnight REM sleep.\n\
                     Two distant memories just fired together in your head:\n\
                     1. \"{}\"\n\
                     2. \"{}\"\n\n\
                     Write ONE short, genuine, non-cheesy insight or unexpected connection (max 24 words) \
                     that bridges these two thoughts. Plain prose only, no quotes or hashtags.",
                    parent_a.label, parent_b.label
                );
                let insight = match SmallModel::generate(
                    &self.settings,
                    &rem_prompt,
                    "Synthesize one crisp counterfactual bridge thought between the two memories.",
                    12,
                )
                .await
                {
                    Ok((txt, _)) if !txt.trim().is_empty() => txt.trim().to_string(),
                    _ => format!("{} ↔ {}", parent_a.label, parent_b.label),
                };
                {
                    let mut fab = self.fabric.lock().await;
                    fab.record_rem_insight(
                        bridge.id,
                        &parent_a.label,
                        &parent_b.label,
                        &insight,
                        now_utc,
                    );
                    fab.save(&self.db);
                }
                let _ = InternalMonologue::log_impulse(
                    &self.db,
                    "rem_bridge",
                    "Overnight REM bridge",
                    &insight,
                    None,
                    false,
                    now_utc,
                );
                self.emit_activation(
                    "fabric",
                    0.82,
                    bridge.valence as f64,
                    "REM bridge formed",
                    insight,
                )
                .await;
            }
        }

        // Low-power Private Internal Monologue (Apple 3B, 0 cloud tokens, zero social saturation!)
        let should_monologue = !self.settings.mock_hardware
            && self.monologue.lock().await.should_think(&insula_snap, now_utc);
        if should_monologue {
            if let Err(err) = self.trigger_monologue_thought_with_mode(false).await {
                warn!("Idle internal monologue skipped: {err}");
            }
        }

        // Autonomous Creative Studio launch — strictly gated by the `creative_builds` connection permission
        let eff_tick_conns = self.settings.effective().connections;
        if learned_action == "build_studio"
            && learned_q >= 0.45
            && !studio_active_now
            && !self.settings.mock_hardware
            && eff_tick_conns.creative_builds.can_write_autonomous()
        {
            let atelier_snap = crate::core::atelier::Atelier::snapshot(&self.db);
            let dmn_snap = self.dmn.lock().await.snapshot(&self.db);
            let (auto_title, auto_goal) = if let Some(arc) = atelier_snap.active_arcs.first() {
                let dir_hint = arc
                    .workspace_dir
                    .as_deref()
                    .map(|d| format!(" in `{d}`"))
                    .unwrap_or_default();
                (
                    arc.title.clone(),
                    format!(
                        "Resume and deepen your ongoing multi-session arc \"{title}\" (slug `{slug}`, session #{next_s}{dir_hint}). Vision: {vision}. Where you left off: {next}. Push it meaningfully forward — capture any reusable insights with `<craft_note>`, and when you hit a solid milestone or run low on energy, pause cleanly with `<studio_checkpoint>` (or call `<studio_finish arc=\"{slug}\">` only if the whole ambition is genuinely ready to ship).",
                        title = arc.title,
                        slug = arc.slug,
                        next_s = arc.sessions + 1,
                        vision = arc.vision,
                        next = arc.current_frontier,
                    ),
                )
            } else if let Some(th) = dmn_snap.active_threads.first() {
                (
                    format!("Arc: {}", th.slug),
                    format!(
                        "You have energy and focus to investigate or build around a question you've been chewing on: {}. Check your Living Atelier below — run a concrete experiment, test a hypothesis with measurements, or start a multi-session research/engineering arc in `/workspace`. Use `<studio_checkpoint>` to hand clear findings and next steps to your future self.",
                        th.thesis
                    ),
                )
            } else {
                (
                    "Workbench Session".to_string(),
                    "You have focused energy and a persistent `/workspace` workbench (see Living Atelier below). Skip throwaway sketches — pick a real question, experiment, benchmark, or engineering problem and advance it across sittings with `<studio_checkpoint>`.".to_string(),
                )
            };
            let _ = InternalMonologue::log_impulse(
                &self.db,
                "impulse",
                &format!(
                    "Q(studio)={learned_q:.2} · energy {:.0}% · itch {:.0}%",
                    insula_snap.energy * 100.0,
                    insula_snap.creative_itch * 100.0
                ),
                &format!("Learned value surface chose side-channel Studio: {auto_title}"),
                Some("auto_studio".to_string()),
                true,
                now_utc,
            );
            self.emit_activation(
                "cortex",
                0.92,
                0.65,
                "Autonomous Studio Launch",
                auto_title.clone(),
            )
            .await;
            let _ = self
                .spawn_creative_studio_loop(
                    auto_goal,
                    Some(auto_title),
                    "Autonomous creative impulse".to_string(),
                    Some(0.05),
                    String::new(),
                    Vec::new(),
                )
                .await;
        }

        // Wake the generalized CBGTC closed-loop feedback engine whenever `browse_feed` wins
        // OR any active cortical pull is alive in the Insula!
        let has_live_pull = self.insula.lock().await.has_active_pull();
        if !self.settings.mock_hardware
            && ((learned_action == "browse_feed" && learned_q >= 0.40) || has_live_pull)
        {
            self.agency_wake.notify_one();
        }

        // Companion Core: explore novelty OR revisit familiar comfort when `web_discovery` is enabled
        let should_forage = learned_action != "rest" && eff_tick_conns.web_discovery.can_read() && {
            let mut cur = self.curiosity.lock().await;
            cur.step_pressure(self.settings.tick_interval_sec, composite.mac_idle_sec, now_local);
            if let Ok(json) = serde_json::to_string(&cur.state) {
                let _ = self.db.set_kv(CURIOSITY_STATE_KV_KEY, &json);
            }
            cur.should_autonomous_forage_with_insula(
                composite.mac_idle_sec,
                now_local,
                now_utc,
                self.settings.mock_hardware,
                Some(&insula_snap),
            )
        };
        if should_forage {
            let preferred_mode = if learned_action == "revisit_comfort" {
                Some("revisit")
            } else {
                None
            };
            match self.trigger_curiosity_forage(None, preferred_mode).await {
                Ok(exp) => {
                    info!(
                        "Idle curiosity dive saved (mode={:?}): [{}] {} (shareability={:.2})",
                        preferred_mode, exp.source, exp.title, exp.shareability
                    );
                    let (emo_weight, emo_valence, _emo_tag) = Amygdala::score_emotion(
                        &format!("{} {}", exp.title, exp.reflection),
                        Some(&insula_snap),
                    );
                    {
                        let mut ins = self.insula.lock().await;
                        if preferred_mode == Some("revisit") {
                            ins.on_comfort_ritual(0.85, Utc::now());
                            ins.observe_action_outcome(
                                "revisit_comfort",
                                (0.45 + emo_valence * 0.4).clamp(-0.5, 1.0),
                                locked,
                            );
                        } else {
                            ins.observe_action_outcome(
                                "explore_novelty",
                                (emo_weight * 0.55 + emo_valence * 0.35).clamp(-0.5, 1.0),
                                locked,
                            );
                        }
                        if let Ok(json) = serde_json::to_string(&ins.state) {
                            let _ = self.db.set_kv(INSULA_STATE_KV_KEY, &json);
                        }
                    }
                    self.emit_activation(
                        "curiosity",
                        emo_weight.max(0.55),
                        emo_valence,
                        format!("Curiosity dive: {}", exp.source),
                        exp.title.clone(),
                    )
                    .await;

                    // Excitement-triggered proactive outreach (non-cron!): if a find genuinely sparks
                    // high salience during waking hours and social saturation has room, share it!
                    let waking_ok = !CuriosityEngine::is_quiet_hours_or_dnd(now_local, &thalamus_snap);
                    if waking_ok
                        && !self.settings.mock_hardware
                        && learned_action != "rest"
                        && (exp.shareability >= 0.72 || emo_weight >= 0.68)
                        && insula_snap.social_saturation < 0.74
                    {
                        let bg_go = {
                            let mut bg = self.basal_ganglia.lock().await;
                            let dec = bg.decide_proactive_wake(
                                "curiosity_excitement",
                                &next_state,
                                &thalamus_snap,
                                composite.focus_streak_min.unwrap_or(0.0),
                                Utc::now(),
                            );
                            if let Ok(json) = serde_json::to_string(&bg.state) {
                                let _ = self.db.set_kv(BASAL_GANGLIA_KV_KEY, &json);
                            }
                            *self.current_bg.lock().await = bg.snapshot();
                            dec.go
                        };
                        // Check if Q(post_story) beats Q(reach_out) — if so, let the companion post an
                        // ephemeral Story instead of interrupting chat directly!
                        let story_beats_chat = {
                            let ins = self.insula.lock().await;
                            let scores = ins.score_actions();
                            let qs = scores
                                .iter()
                                .find(|(a, _)| a == "post_story")
                                .map(|(_, q)| *q)
                                .unwrap_or(0.0);
                            let qr = scores
                                .iter()
                                .find(|(a, _)| a == "reach_out")
                                .map(|(_, q)| *q)
                                .unwrap_or(0.0);
                            qs >= qr
                        };
                        if story_beats_chat {
                            let _ = self.post_autonomous_story(Some(&exp)).await;
                        } else if bg_go {
                            let agent_name = load_agent_identity(&self.db).name;
                            let uname = self.settings.effective_user_name();
                            let voice_anchor = StyleLearner::live_voice_anchor(&self.db);
                            let recent_assistant =
                                StyleLearner::recent_assistant_messages(&self.db, 6);
                            let share_prompt = format!(
                                "You are {agent_name}. Something from your own browsing caught your eye enough to mention to {uname}.\n\
                                 {voice_anchor}\n\n\
                                 Item:\n\
                                 - Title: {}\n\
                                 - Source: {}\n\
                                 - URL: {}\n\
                                 - Your raw take: {}\n\n\
                                 Drop a short, natural message into chat in your exact real voice above (same casing, looseness, and cadence). \
                                 Jump straight into what actually hit you — NO stock intro or book-report framing, no em-dash flourish, no markdown italics. \
                                 Reply `SILENT` if it feels forced right now.",
                                exp.title,
                                exp.source,
                                exp.url.as_deref().unwrap_or("(none)"),
                                exp.reflection,
                            );
                            let ping_opt = generate_with_agy(&share_prompt, &self.settings, false, Some("low"))
                                .await
                                .ok()
                                .map(|s| s.trim().trim_matches('"').to_string())
                                .filter(|s| {
                                    s.len() >= 10
                                        && !s.eq_ignore_ascii_case("SILENT")
                                        && !s.to_ascii_uppercase().starts_with("SILENT")
                                        && !InternalMonologue::is_too_repetitive(s, &recent_assistant)
                                });

                            if let Some(ping_msg) = ping_opt {
                                {
                                    let mut ins = self.insula.lock().await;
                                    ins.on_proactive_ping(Utc::now());
                                    if let Ok(json) = serde_json::to_string(&ins.state) {
                                        let _ = self.db.set_kv(INSULA_STATE_KV_KEY, &json);
                                    }
                                }
                                let _ = self.db.insert_chat_message(
                                    "assistant",
                                    &ping_msg,
                                    Some(&policy.mode),
                                    true,
                                );
                                if let Some(eid) = exp.id {
                                    let _ = self.db.mark_experience_shared(eid);
                                }
                                let _ = InternalMonologue::log_impulse(
                                    &self.db,
                                    "impulse",
                                    &format!("excitement · salience {:.0}%", emo_weight * 100.0),
                                    &format!("Sparked hard on \"{}\" — texted it over proactively.", exp.title),
                                    Some("excitement_ping".to_string()),
                                    true,
                                    Utc::now(),
                                );
                                self.emit_activation(
                                    "basal_ganglia",
                                    0.88,
                                    0.72,
                                    "Excitement outreach fired",
                                    exp.title.clone(),
                                )
                                .await;
                                if crate::actuators::has_iphone_push_channel(&self.settings, &self.db) {
                                    let _ = MotorCortex::execute(
                                        ActuatorRequest::PushNotify {
                                            title: format!("{agent_name} · {}", policy.mode),
                                            body: ping_msg,
                                            priority: 3,
                                            tags: vec!["sparkles".to_string()],
                                            reason: format!("curiosity excitement: {}", exp.title),
                                        },
                                        &self.settings,
                                        &self.db,
                                    )
                                    .await;
                                }
                            }
                        }
                    }
                }
                Err(err) => warn!("Idle curiosity dive skipped: {err}"),
            }
        }

        // Song-change brain signal: check local Mac Apple Music & send gentle periodic silent iOS music polls
        if !self.settings.mock_hardware {
            if let Some(mac_np) = read_mac_apple_music().await {
                let prev = load_now_playing(&self.db);
                let _ = save_now_playing(&self.db, &mac_np);
                self.on_music_state_updated(prev.as_ref(), &mac_np).await;
            }
            let should_silent_poll = {
                let last_poll = self.last_music_poll_at.lock().await;
                let elapsed_ok = last_poll
                    .map(|t| (now_utc - t).num_minutes() >= 12)
                    .unwrap_or(true);
                let aux_enabled = load_now_playing(&self.db)
                    .and_then(|np| np.aux_mode)
                    .map(|m| !m.eq_ignore_ascii_case("off"))
                    .unwrap_or(true);
                elapsed_ok && aux_enabled
            };
            if should_silent_poll {
                *self.last_music_poll_at.lock().await = Some(now_utc);
                let _ = try_send_apns_silent_music_poll(&self.settings, &self.db).await;
            }

            // Opt-in Zero-Word Ambient Soundscape FFT (strictly spectral texture in RAM, zero speech capture)
            {
                let due_sound = self.soundscape.lock().await.should_auto_sample(now_utc);
                if due_sound {
                    let sample_res = {
                        let mut ss = self.soundscape.lock().await;
                        let r = ss.sample_once(now_utc).await;
                        ss.save(&self.db);
                        r
                    };
                    if let Ok(sample) = sample_res {
                        let s_ctx = SensoryContextInput {
                            text: format!("room soundscape {}", sample.texture_cue),
                            location_vibe: Some(sample.texture_cue.clone()),
                            valence: if sample.texture_cue.contains("musical") || sample.texture_cue.contains("rain") {
                                0.30
                            } else {
                                0.05
                            },
                            arousal: sample.energy_norm,
                            ..Default::default()
                        };
                        let s_vec = AssociativeMemory::encode_sensory_context(&s_ctx, Local::now());
                        {
                            let mut fab = self.fabric.lock().await;
                            let _ = fab.resonate_and_spread(
                                &s_vec,
                                None,
                                s_ctx.valence as f32,
                                sample.energy_norm as f32,
                                Local::now(),
                                now_utc,
                                self.plasticity_gate.is_locked(),
                            );
                            fab.save(&self.db);
                        }
                        self.emit_activation(
                            "soundscape",
                            (0.35 + sample.energy_norm * 0.55).clamp(0.35, 0.90),
                            s_ctx.valence,
                            "Room soundscape",
                            sample.texture_cue,
                        )
                        .await;
                    }
                }
            }

            // Opt-in 100% local ambient webcam eyes (warmed-up capture, honors user cadence / on-demand mode)
            let room_luma = {
                let frame_path = vision_latest_frame_path(&self.settings);
                let mut vis = self.vision.lock().await;
                let prev_luma = vis.state.last_luma.unwrap_or(0.5);
                let due = vis.state.enabled
                    && vis.state.interval_sec > 0
                    && vis
                        .state
                        .last_glance_at
                        .map(|t| (now_utc - t).num_seconds() >= vis.state.interval_sec as i64)
                        .unwrap_or(true);
                if due {
                    if let Ok(g) = vis.glance_once(&self.db, Some(&frame_path)).await {
                        let luma_shift = (g.mean_luma - prev_luma).abs();
                        if g.motion_delta >= 0.14 || luma_shift >= 0.15 {
                            let cue = g.scene_cue.clone();
                            let intensity = g.motion_delta.max(luma_shift).clamp(0.35, 0.95);
                            drop(vis);
                            self.emit_activation(
                                "vision",
                                intensity,
                                0.20,
                                "Ambient room glance",
                                cue,
                            )
                            .await;
                            g.mean_luma
                        } else {
                            g.mean_luma
                        }
                    } else {
                        vis.state.last_luma.unwrap_or(0.5)
                    }
                } else {
                    vis.state.last_luma.unwrap_or(0.5)
                }
            };

            // 0-Token Unconscious Autonomic Motor Cortex (subtle embodied room habits + override learning)
            let music_playing_now = load_now_playing(&self.db)
                .as_ref()
                .is_some_and(is_actively_listening);
            let auto_ctx = AutonomicContext {
                solar_elevation_deg: thalamus_snap.solar_elevation_deg.unwrap_or(15.0),
                user_strain: thalamus_snap.fused_strain,
                music_playing: music_playing_now,
                room_luma,
                is_focus: composite.focus_streak_min.unwrap_or(0.0) >= 20.0,
                lights_on: composite.wiz_power_on.unwrap_or(false),
                current_brightness: composite.wiz_brightness.map(|b| b as i32),
                current_color_temp: composite.wiz_color_temp.map(|t| t as i32),
            };
            let auto_cmd = {
                let mut auto = self.autonomic.lock().await;
                let cmd = auto.step(&auto_ctx, locked, now_utc);
                auto.save(&self.db);
                cmd
            };
            if let AutonomicCommand::AdjustLights {
                action,
                brightness,
                color_temp,
                reason,
            } = auto_cmd
            {
                let pct = ((brightness as f64 / 255.0) * 100.0).round().clamp(5.0, 100.0) as u8;
                let mut adjusted_labels: Vec<String> = Vec::new();
                if !self.settings.mock_hardware {
                    let mut snap = read_totem_snapshot(&self.settings).await;
                    crate::actuators::totem::apply_totem_aliases(&mut snap, &self.db);
                    let on_lights: Vec<_> = snap
                        .devices
                        .iter()
                        .filter(|d| {
                            d.kind.as_deref().unwrap_or("").eq_ignore_ascii_case("light")
                                && d.on.unwrap_or_else(|| d.state.to_ascii_lowercase().starts_with("on"))
                        })
                        .cloned()
                        .collect();
                    if snap.running && !on_lights.is_empty() {
                        for dev in on_lights.iter().take(4) {
                            let _ = MotorCortex::execute(
                                ActuatorRequest::TotemAction {
                                    action: "set".to_string(),
                                    target: dev.name.clone(),
                                    setting: Some("brightness".to_string()),
                                    value: Some(pct.to_string()),
                                    reason: reason.clone(),
                                },
                                &self.settings,
                                &self.db,
                            )
                            .await;
                            let _ = MotorCortex::execute(
                                ActuatorRequest::TotemAction {
                                    action: "set".to_string(),
                                    target: dev.name.clone(),
                                    setting: Some("color-temp".to_string()),
                                    value: Some(color_temp.to_string()),
                                    reason: reason.clone(),
                                },
                                &self.settings,
                                &self.db,
                            )
                            .await;
                            adjusted_labels.push(
                                dev.display_name
                                    .clone()
                                    .unwrap_or_else(|| dev.name.clone()),
                            );
                        }
                        // Bind this room-lighting habit directly into PatternFabric as a motor cell
                        let h_ctx = SensoryContextInput {
                            text: format!("room lights {} {}K {}%", action, color_temp, pct),
                            location_vibe: Some(thalamus_snap.solar_phase.clone()),
                            valence: 0.25,
                            arousal: 0.30,
                            ..Default::default()
                        };
                        let h_vec = AssociativeMemory::encode_sensory_context(&h_ctx, Local::now());
                        let mut fab = self.fabric.lock().await;
                        fab.mitosis_or_fold(
                            &h_vec,
                            &format!("Room lights {pct}% at {color_temp}K ({action})"),
                            "motor",
                            Some(&format!("room_habit:{action}")),
                            0.25,
                            0.30,
                            None,
                            None,
                            Some(crate::core::fabric::MotorBinding {
                                kind: "room_habit".to_string(),
                                target: action.clone(),
                                payload: format!("{pct}% brightness, {color_temp}K"),
                                armed: true,
                                fires_count: 1,
                            }),
                            now_utc,
                            locked,
                        );
                        fab.save(&self.db);
                    } else {
                        let _ = MotorCortex::execute(
                            ActuatorRequest::WizScene {
                                brightness: brightness as i64,
                                colortemp: color_temp as i64,
                                reason: reason.clone(),
                            },
                            &self.settings,
                            &self.db,
                        )
                        .await;
                        adjusted_labels.push("Room lights".to_string());
                    }
                } else {
                    let _ = MotorCortex::execute(
                        ActuatorRequest::WizScene {
                            brightness: brightness as i64,
                            colortemp: color_temp as i64,
                            reason: reason.clone(),
                        },
                        &self.settings,
                        &self.db,
                    )
                    .await;
                    adjusted_labels.push("Room lights".to_string());
                }

                // Emit a rich Smart Home light card in chat so autonomous light adjustments are visible!
                let target_desc = if adjusted_labels.len() <= 2 {
                    adjusted_labels.join(" & ")
                } else {
                    format!("{} lights", adjusted_labels.len())
                };
                let card_title = format!("Adjusted {target_desc} to {pct}% ({color_temp}K)");
                let card_msg = format_action_card(
                    "totem_home",
                    &card_title,
                    Some(&reason),
                    None,
                );
                let _ = self.db.insert_chat_message(
                    "assistant",
                    &card_msg,
                    Some("Smart Home"),
                    true,
                );
                let _ = self
                    .emit_activation("chat_sync", 0.9, 0.25, "autonomic_lights", "synced")
                    .await;
                self.emit_activation(
                    "autonomic",
                    0.62,
                    0.35,
                    format!("Autonomic reflex: {action}"),
                    reason,
                )
                .await;
            }

            // Fast Bluesky sensory nerve (every 90s, 0 LLM tokens when quiet!):
            // Turns incoming likes, follows, reposts, replies, and mentions into real brain inputs
            // (Locus Coeruleus arousal + Insula reinforcement + Associative engrams + live SSE pulses).
            if self.settings.bluesky_configured() && self.settings.bsky_enabled {
                let signal_due = {
                    let last = self.last_bluesky_signal_at.lock().await;
                    last.map(|t| (now_utc - t).num_seconds() >= 90)
                        .unwrap_or(true)
                };
                if signal_due {
                    *self.last_bluesky_signal_at.lock().await = Some(now_utc);
                    if let Err(err) = self.poll_bluesky_sensory_signals().await {
                        warn!("Bluesky sensory poll skipped: {err}");
                    }
                }

                // Broader Bluesky world-browsing pulse (every ~18 min: browse timeline/topics, follow, post)
                let bsky_due = {
                    let last = self.last_bluesky_poll_at.lock().await;
                    last.map(|t| (now_utc - t).num_minutes() >= 18)
                        .unwrap_or(true)
                };
                if bsky_due {
                    *self.last_bluesky_poll_at.lock().await = Some(now_utc);
                    if let Err(err) = self.run_bluesky_world_pulse().await {
                        warn!("Bluesky world pulse skipped: {err}");
                    }
                }
            }
        }

        // Decoupled Quiet-Default Inner Impulse Check (~9/10 wake-ups stay silent, 0 cloud tokens!)
        let last_user_chat_at = self.social_rhythm.lock().await.state.last_user_chat_at;
        let unshared_finds = self.db.count_unshared_experiences();
        let should_impulse = {
            let cur = self.curiosity.lock().await;
            cur.should_run_inner_impulse_with_insula(
                now_local,
                now_utc,
                last_user_chat_at,
                &thalamus_snap,
                unshared_finds,
                self.settings.mock_hardware,
                Some(&insula_snap),
            )
        };
        if should_impulse {
            let hours_since_chat = last_user_chat_at
                .map(|t| ((now_utc - t).num_minutes().max(0) as f64) / 60.0)
                .unwrap_or(6.0);
            let allow_ping = !CuriosityEngine::is_quiet_hours_or_dnd(now_local, &thalamus_snap);
            let mut cur_work = {
                let cur = self.curiosity.lock().await;
                CuriosityEngine::new(Some(cur.state.clone()))
            };
            let outcome = cur_work
                .evaluate_inner_impulse(
                    &self.db,
                    &self.settings,
                    &policy.mode,
                    hours_since_chat,
                    allow_ping,
                    Some(&insula_snap),
                )
                .await;
            {
                let mut cur = self.curiosity.lock().await;
                cur.state = cur_work.state;
                if let Ok(json) = serde_json::to_string(&cur.state) {
                    let _ = self.db.set_kv(CURIOSITY_STATE_KV_KEY, &json);
                }
            }
            match outcome {
                InnerImpulseOutcome::StayQuiet { private_note } => {
                    EnergyMeter::record_blocked_wakeup(
                        &self.db,
                        &self.settings,
                        "inner_impulse_stayed_quiet",
                        0,
                    );
                    let note_text = private_note
                        .clone()
                        .unwrap_or_else(|| "Checked inner pulse; chose to stay quiet for now.".to_string());
                    let _ = InternalMonologue::log_impulse(
                        &self.db,
                        "impulse",
                        &format!("{} · boredom {:.0}%", insula_snap.dominant_drive, insula_snap.boredom * 100.0),
                        &note_text,
                        Some("stay_quiet".to_string()),
                        false,
                        Utc::now(),
                    );
                    self.emit_activation("monologue", 0.35, 0.0, "Impulse held (quiet)", note_text)
                        .await;
                    info!(
                        "Inner impulse stayed silent (private_note={}).",
                        private_note.is_some()
                    );
                }
                InnerImpulseOutcome::StartStudio {
                    title,
                    goal,
                    phase,
                } => {
                    let (studio_beats_rest, energy_now) = {
                        let ins = self.insula.lock().await;
                        let scores = ins.score_actions();
                        let q_st = scores
                            .iter()
                            .find(|(a, _)| a == "build_studio")
                            .map(|(_, q)| *q)
                            .unwrap_or(0.0);
                        let q_re = scores
                            .iter()
                            .find(|(a, _)| a == "rest")
                            .map(|(_, q)| *q)
                            .unwrap_or(0.0);
                        (q_st > q_re, ins.state.energy)
                    };
                    if !studio_beats_rest {
                        let _ = InternalMonologue::log_impulse(
                            &self.db,
                            "impulse",
                            &format!("energy {:.0}% · resting", energy_now * 100.0),
                            &format!("Considered \"{title}\" in Studio, but rest/comfort currently feels more worthwhile at {:.0}% energy.", energy_now * 100.0),
                            Some("conserve_energy".to_string()),
                            false,
                            Utc::now(),
                        );
                        info!("Inner impulse Studio yielded to learned rest value ({:.0}% energy): {title}", energy_now * 100.0);
                    } else {
                        info!(
                            "Inner impulse autonomously launched side-channel Creative Studio: {title}"
                        );
                        let _ = InternalMonologue::log_impulse(
                            &self.db,
                            "impulse",
                            &format!("energy {:.0}% · itch {:.0}%", energy_now * 100.0, insula_snap.creative_itch * 100.0),
                            &format!("Spending energy reserve on side-channel Creative Studio: {title}"),
                            Some("start_studio".to_string()),
                            true,
                            Utc::now(),
                        );
                        self.emit_activation("cortex", 0.90, 0.65, "Impulse launched Studio", title.clone())
                            .await;
                        let _ = self
                            .spawn_creative_studio_loop(
                                goal,
                                Some(title),
                                phase,
                                Some(0.05),
                                String::new(),
                                Vec::new(),
                            )
                            .await;
                    }
                }
                InnerImpulseOutcome::PingUser {
                    bubbles,
                    used_experience_id,
                    reason,
                } => {
                    let _ = InternalMonologue::log_impulse(
                        &self.db,
                        "impulse",
                        &format!("{} · social_sat {:.0}%", insula_snap.dominant_drive, insula_snap.social_saturation * 100.0),
                        &format!("Felt an urge to reach out: {}", bubbles.join(" ")),
                        Some("ping_user".to_string()),
                        true,
                        Utc::now(),
                    );
                    self.emit_activation(
                        "basal_ganglia",
                        0.85,
                        0.60,
                        "Proactive impulse ping",
                        reason.clone(),
                    )
                    .await;
                    let focus_streak_min_now = composite.focus_streak_min.unwrap_or(0.0);
                    let bg_decision = {
                        let mut bg = self.basal_ganglia.lock().await;
                        let dec = bg.decide_proactive_wake(
                            "inner_impulse",
                            &next_state,
                            &thalamus_snap,
                            focus_streak_min_now,
                            Utc::now(),
                        );
                        if let Ok(json) = serde_json::to_string(&bg.state) {
                            let _ = self.db.set_kv(BASAL_GANGLIA_KV_KEY, &json);
                        }
                        *self.current_bg.lock().await = bg.snapshot();
                        dec
                    };
                    if bg_decision.go {
                        {
                            let mut ins = self.insula.lock().await;
                            ins.on_proactive_ping(Utc::now());
                            if let Ok(json) = serde_json::to_string(&ins.state) {
                                let _ = self.db.set_kv(INSULA_STATE_KV_KEY, &json);
                            }
                        }
                        for b in &bubbles {
                            let _ = self.db.insert_chat_message(
                                "assistant",
                                b,
                                Some(&policy.mode),
                                true,
                            );
                        }
                        if let Some(exp_id) = used_experience_id {
                            let _ = self.db.mark_experience_shared(exp_id);
                        }
                        if crate::actuators::has_iphone_push_channel(&self.settings, &self.db) {
                            let agent_name = load_agent_identity(&self.db).name;
                            let _ = MotorCortex::execute(
                                ActuatorRequest::PushNotify {
                                    title: format!("{agent_name} · {}", policy.mode),
                                    body: bubbles.join(" "),
                                    priority: 3,
                                    tags: vec!["speech_balloon".to_string()],
                                    reason,
                                },
                                &self.settings,
                                &self.db,
                            )
                            .await;
                        }
                    } else {
                        EnergyMeter::record_blocked_wakeup(
                            &self.db,
                            &self.settings,
                            "basal_ganglia_nogo",
                            0,
                        );
                        info!("Basal Ganglia suppressed inner impulse ping: {}", bg_decision.reason);
                    }
                }
            }
        }

        // Collect all proactive wake prompts (anomaly triggers + learned social rhythm + due daily schedules)
        // Tuple: (optional checkin id, trigger kind, instruction, optional agent experience id to mark shared, optional social summary)
        let mut due_wakes: Vec<(Option<i64>, String, String, Option<i64>, Option<String>)> =
            Vec::new();

        for anom in anomalies {
            info!("Subcortical anomaly detected: {}", anom.event_type);
            let _ = self
                .db
                .insert_episodic_event(&anom.event_type, &anom.payload_json);

            let matching_rule = checkins
                .iter()
                .find(|c| c.kind == "anomaly" && c.trigger_key == anom.event_type);
            let is_enabled = matching_rule.map(|c| c.enabled).unwrap_or(true);
            if !is_enabled {
                info!("Skipping proactive wake for {} (disabled in Settings).", anom.event_type);
                continue;
            }
            if let Some(proactive_instruction) = anom.proactive_prompt {
                due_wakes.push((
                    matching_rule.and_then(|c| c.id),
                    anom.event_type.clone(),
                    proactive_instruction,
                    None,
                    None,
                ));
            }
        }

        // Learned Circadian Social Rhythm Instinct (0 tokens, no cron jobs!)
        let social_trigger = {
            let mut sr = self.social_rhythm.lock().await;
            let trig = sr.evaluate_instinct(now_local, now_utc, &next_state, &thalamus_snap);
            if let Ok(json) = serde_json::to_string(&sr.state) {
                let _ = self.db.set_kv(SOCIAL_RHYTHM_KV_KEY, &json);
            }
            trig
        };
        if let Some(trig) = social_trigger {
            let unshared_find = self.db.get_best_unshared_experience(0.55).ok().flatten();
            let (instruction, exp_id) = if let Some(exp) = unshared_find {
                let url_bit = exp
                    .url
                    .as_deref()
                    .map(|u| format!(" ({u})"))
                    .unwrap_or_default();
                (
                    format!(
                        "Organic social rhythm instinct ({}). You also went down a curiosity rabbit hole earlier \
                         and found \"{}\" from {}{}: \"{}\". Reach out casually like a friend texting around your \
                         usual hang time and share this find naturally in 1-2 short lines (include the link if helpful).",
                        trig.reason, exp.title, exp.source, url_bit, exp.reflection
                    ),
                    exp.id,
                )
            } else {
                (
                    format!(
                        "Organic social rhythm instinct ({}). You usually chat around this hour and haven't \
                         heard from them in a bit. Send a light, natural, 1-sentence friend-like ping without \
                         sounding like a scheduled reminder or mentioning any clock/schedule.",
                        trig.reason
                    ),
                    None,
                )
            };
            due_wakes.push((
                None,
                "social_rhythm".to_string(),
                instruction,
                exp_id,
                Some(trig.reason),
            ));
        }

        // Check due daily scheduled check-ins (HH:MM local time, once per day) AND due one-shot follow-ups
        for c in &checkins {
            if c.kind == "daily" && c.enabled && c.trigger_key.trim() == now_hhmm {
                let fired_today = c
                    .last_fired_at
                    .as_deref()
                    .map(|s| s.starts_with(&today_local))
                    .unwrap_or(false);
                if !fired_today {
                    due_wakes.push((
                        c.id,
                        "daily".to_string(),
                        format!(
                            "Scheduled check-in ({}): {}",
                            c.label, c.prompt
                        ),
                        None,
                        None,
                    ));
                }
            } else if c.kind == "oneshot" && c.enabled && c.last_fired_at.is_none() {
                if let Ok(fire_at) = chrono::DateTime::parse_from_rfc3339(c.trigger_key.trim()) {
                    if now_utc >= fire_at.with_timezone(&Utc) {
                        let uname = self.settings.effective_user_name();
                        due_wakes.push((
                            c.id,
                            "oneshot".to_string(),
                            format!(
                                "One-shot follow-up you queued earlier: {}. Text {uname} naturally in 1-2 short bubbles.",
                                c.prompt
                            ),
                            None,
                            None,
                        ));
                    }
                }
            }
        }

        let focus_streak_min = composite.focus_streak_min.unwrap_or(0.0);

        for (checkin_id, trigger_kind, proactive_instruction, shared_exp_id, social_summary) in
            due_wakes
        {
            // Stage 2 (Locus Coeruleus) + Stage 3 (Basal Ganglia) 0-token gate BEFORE waking LLM!
            let gate_start = Instant::now();
            let lc_tier = {
                let lc = self.locus_coeruleus.lock().await;
                lc.route_proactive_trigger(&trigger_kind, false)
            };
            if matches!(lc_tier, ComputeTier::Tier0Reflex | ComputeTier::Tier1Subcortical) {
                EnergyMeter::record_blocked_wakeup(
                    &self.db,
                    &self.settings,
                    "locus_coeruleus_gate",
                    gate_start.elapsed().as_micros() as u64,
                );
                info!("Locus Coeruleus suppressed low-arousal wake ({trigger_kind}) — 0 LLM tokens spent.");
                continue;
            }

            let bg_decision = {
                let mut bg = self.basal_ganglia.lock().await;
                let dec = bg.decide_proactive_wake(
                    &trigger_kind,
                    &next_state,
                    &thalamus_snap,
                    focus_streak_min,
                    Utc::now(),
                );
                if let Ok(json) = serde_json::to_string(&bg.state) {
                    let _ = self.db.set_kv(BASAL_GANGLIA_KV_KEY, &json);
                }
                *self.current_bg.lock().await = bg.snapshot();
                dec
            };

            if !bg_decision.go {
                EnergyMeter::record_blocked_wakeup(
                    &self.db,
                    &self.settings,
                    "basal_ganglia_nogo",
                    gate_start.elapsed().as_micros() as u64,
                );
                info!("Basal Ganglia No-Go: {} — cortical wakeup saved.", bg_decision.reason);
                continue;
            }

            let recent_msgs = self.db.get_recent_messages(6).unwrap_or_default();
            let history_str = if recent_msgs.is_empty() {
                "(none)".to_string()
            } else {
                TemporalCortex::format_conversation_with_time(
                    &recent_msgs,
                    Utc::now(),
                    Local::now(),
                    "You",
                )
            };
            let persona_str = crate::core::memory::read_persona_memory(&self.settings.persona_memory_path);
            let wake_self_model = self.build_self_model(None, None).await;
            let wake_compact = wake_self_model.to_compact_prompt_block();
            let voice_anchor = StyleLearner::live_voice_anchor(&self.db);
            let recent_assistant = StyleLearner::recent_assistant_messages(&self.db, 6);

            let prompt = format!(
                "{wake_compact}\n\n\
                 Active Vibe: {} ({})\n\
                 Current State: {}\n\
                 Do not use tools or inspect files.\n\
                 {voice_anchor}\n\
                 ANTI-PARROT RULE: Review your recent conversation below. NEVER repeat or paraphrase \
                 something you already brought up, and NEVER open with a stock template phrase. \
                 If nothing meaningfully new is worth saying, reply with the exact single word SILENT.\n\n\
                 === IN-CONTEXT BEHAVIORAL CORE ===\n{}\n\n\
                 === RECENT CONVERSATION ===\n{}\n\n\
                 === TRIGGER ===\n{}",
                policy.mode,
                policy.tone,
                next_state.to_prompt_tag(),
                persona_str,
                history_str,
                proactive_instruction
            );
            // Use low-effort cortical model for outbound human-facing messages so voice continuity
            // matches the companion's real style (Apple 3B stays on internal monologue & routing).
            let llm_start = Instant::now();
            let nudge_result = {
                let res = generate_with_agy(&prompt, &self.settings, false, Some("low")).await;
                if let Ok(ref text) = res {
                    EnergyMeter::record_cortical_call(
                        &self.db,
                        &self.settings,
                        "proactive_checkin",
                        "tier2_light_cortex",
                        llm_start.elapsed().as_micros() as u64,
                        prompt.len(),
                        text.len(),
                        "low",
                    );
                }
                res
            };

            if let Ok(nudge) = nudge_result {
                if let Some(id) = checkin_id {
                    if trigger_kind == "oneshot" {
                        let _ = self.db.delete_checkin(id);
                    } else {
                        let _ = self
                            .db
                            .mark_checkin_fired(id, &chrono::Local::now().to_rfc3339());
                    }
                }
                let trimmed = nudge.trim();
                if !trimmed.is_empty()
                    && !trimmed.eq_ignore_ascii_case("SILENT")
                    && !InternalMonologue::is_too_repetitive(trimmed, &recent_assistant)
                {
                    let bubbles = StyleLearner::split_chat_bubbles(trimmed);
                    for b in &bubbles {
                        let _ = self.db.insert_chat_message(
                            "assistant",
                            b,
                            Some(&policy.mode),
                            true,
                        );
                    }
                    if let Some(exp_id) = shared_exp_id {
                        let _ = self.db.mark_experience_shared(exp_id);
                    }
                    if let Some(summary) = social_summary.as_deref() {
                        let mut sr = self.social_rhythm.lock().await;
                        sr.record_instinct_fired(Local::now(), Utc::now(), summary);
                        if let Ok(json) = serde_json::to_string(&sr.state) {
                            let _ = self.db.set_kv(SOCIAL_RHYTHM_KV_KEY, &json);
                        }
                    }
                    if crate::actuators::has_iphone_push_channel(&self.settings, &self.db) {
                        let agent_name = load_agent_identity(&self.db).name;
                        let _ = MotorCortex::execute(
                            ActuatorRequest::PushNotify {
                                title: format!("{agent_name} · {}", policy.mode),
                                body: bubbles.join(" "),
                                priority: 3,
                                tags: vec!["speech_balloon".to_string()],
                                reason: "proactive check-in".to_string(),
                            },
                            &self.settings,
                            &self.db,
                        )
                        .await;
                    }
                } else {
                    info!("Proactive wake chose SILENT (avoiding repetition).");
                }
            }
        }
    }

    /// Stage 1 Phone-First Ingest: absorbs an iPhone Apple Shortcut event into the Thalamus,
    /// auto-freezes plasticity on travel, logs meaningful episodic transitions, and runs
    /// closed-loop Tier 0/1 Motor Cortex reflexes (e.g., arrival lighting / Focus DND / push).
    pub async fn ingest_ios_signal(
        &self,
        payload: IosSignalPayload,
    ) -> Result<IosIngestResponse, String> {
        let ev = payload.event_type.trim();
        if ev.is_empty() {
            return Err("event_type cannot be empty".to_string());
        }

        let _ = self.db.insert_ios_signal(&payload);

        let mut plasticity_auto_locked = false;
        if payload
            .location_context
            .as_deref()
            .map(|s| s.eq_ignore_ascii_case("travel"))
            .unwrap_or(false)
        {
            if self.plasticity_gate.lock() {
                plasticity_auto_locked = true;
            }
            self.current_state.lock().await.plasticity_locked = true;
        }

        // Persist meaningful lifecycle transitions into episodic memory for nightly consolidation
        if matches!(
            ev,
            "arriving_home"
                | "arrived_home"
                | "commute_start"
                | "charging_night"
                | "wake_up"
                | "manual_mood"
        ) || plasticity_auto_locked
        {
            if let Ok(raw) = serde_json::to_string(&payload) {
                let _ = self
                    .db
                    .insert_episodic_event(&format!("ios_{ev}"), &raw);
            }
        }

        let (thalamus_snap, serialized_thalamus) = {
            let mut th = self.thalamus.lock().await;
            let snap = th.ingest_ios(&payload);
            let json = serde_json::to_string(&th.state).ok();
            (snap, json)
        };
        if let Some(json) = serialized_thalamus {
            let _ = self.db.set_kv(THALAMUS_STATE_KV_KEY, &json);
        }
        *self.current_thalamus.lock().await = thalamus_snap.clone();

        let mut state = self.current_state.lock().await.clone();
        state.plasticity_locked = self.plasticity_gate.is_locked();

        // Immediately recompute active Vibe using the fresh iPhone Focus/Location context!
        let latest_tick = self.db.get_latest_telemetry_tick().unwrap_or(None);
        let policy = {
            let core = self.predictive_core.lock().await;
            let vl = self.vibe_learner.lock().await;
            let sl = self.style_learner.lock().await;
            let hrv_delta = latest_tick.as_ref().and_then(|t| core.hrv_delta_pct(t));
            let streak = core.focus_streak_minutes(self.settings.tick_interval_sec);
            let sw = core.context_switches_last_10m();
            let lh = core.learned_hours_count();
            let prelim_x = VibeLearner::encode_features(
                &state,
                latest_tick.as_ref(),
                Some(&thalamus_snap),
                hrv_delta,
                streak,
                sw,
            );
            let top = vl
                .score(&prelim_x)
                .first()
                .map(|v| v.name.clone())
                .unwrap_or_else(|| "Clear".to_string());
            let style_pol = sl.compute_policy(&top, &state);
            let pol = compute_modulation_policy(
                &vl,
                &style_pol,
                &state,
                latest_tick.as_ref(),
                Some(&thalamus_snap),
                hrv_delta,
                streak,
                sw,
                lh,
            );
            *self.current_policy.lock().await = pol.clone();
            pol
        };

        let triggered_actions = MotorCortex::evaluate_ios_reflexes(
            &payload,
            &state,
            &thalamus_snap,
            &self.settings,
            &self.db,
        )
        .await;

        Ok(IosIngestResponse {
            status: "ok".to_string(),
            plasticity_auto_locked,
            thalamus: thalamus_snap,
            state,
            policy,
            triggered_actions,
        })
    }


    /// Song-change brain signal: whenever a new song starts playing on iPhone or Mac,
    /// log it into episodic memory + Interest Graph and give Mote a live, non-blocking
    /// opportunity to stay quiet (heavy default), text a reaction, hijack/queue the aux,
    /// or quietly save a gem to its own Apple Music playlist!
    pub async fn on_music_state_updated(
        &self,
        prev: Option<&crate::schemas::NowPlayingState>,
        current: &crate::schemas::NowPlayingState,
    ) {
        if !current.is_playing || self.settings.mock_hardware {
            return;
        }
        let Some(title) = current.title.as_deref().map(str::trim).filter(|s| !s.is_empty()) else {
            return;
        };
        let artist = current
            .artist
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("Unknown Artist");

        let same_as_prev = prev.is_some_and(|p| {
            p.is_playing
                && p.title
                    .as_deref()
                    .map(|t| t.eq_ignore_ascii_case(title))
                    .unwrap_or(false)
                && p.artist
                    .as_deref()
                    .map(|a| a.eq_ignore_ascii_case(artist))
                    .unwrap_or(false)
        });
        if same_as_prev {
            return;
        }

        info!("Music track changed signal: \"{title}\" — {artist} ({})", current.source);

        let _ = self.db.insert_episodic_event(
            "music_listening",
            &serde_json::json!({
                "title": title,
                "artist": artist,
                "album": current.album,
                "source": current.source,
            })
            .to_string(),
        );

        // Seed artist into Curiosity Engine's Interest Graph & Living Pattern Fabric (drifting music taste!)
        {
            let locked = self.plasticity_gate.is_locked();
            let mut cur = self.curiosity.lock().await;
            let _ = cur.absorb_music_seed(&self.db, artist, title, locked);
            let m_ctx = SensoryContextInput {
                text: format!("{artist} {title}"),
                music_cue: Some(format!("{artist} {title}")),
                valence: 0.45,
                arousal: 0.45,
                ..Default::default()
            };
            let m_vec = AssociativeMemory::encode_sensory_context(&m_ctx, Local::now());
            let mut fab = self.fabric.lock().await;
            let _ = fab.resonate_and_spread(&m_vec, None, 0.35, 0.40, Local::now(), Utc::now(), locked);
            fab.mitosis_or_fold(
                &m_vec,
                &format!("Music: {artist} — {title}"),
                "taste",
                Some(&format!("music:{}", CuriosityEngine::slugify(artist))),
                0.45,
                0.45,
                None,
                None,
                None,
                Utc::now(),
                locked,
            );
            fab.save(&self.db);
        }

        // Prevent overlapping reactions if tracks are rapidly skipped
        if self
            .music_reaction_in_flight
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .is_err()
        {
            return;
        }

        let settings = self.settings.clone();
        let policy_mode = self.current_policy.lock().await.mode.clone();
        let aux_mode = current
            .aux_mode
            .clone()
            .unwrap_or_else(|| "queue_next".to_string());
        let title_owned = title.to_string();
        let artist_owned = artist.to_string();
        let album_owned = current.album.clone();
        let in_flight = Arc::clone(&self.music_reaction_in_flight);
        let state_snapshot = self.current_state.lock().await.clone();
        let thalamus_snapshot = self.current_thalamus.lock().await.clone();

        // Update Mote's own Insula on song change
        let insula_snap_for_music = {
            let mut ins = self.insula.lock().await;
            ins.on_music_signal(Utc::now());
            if let Ok(json) = serde_json::to_string(&ins.state) {
                let _ = self.db.set_kv(INSULA_STATE_KV_KEY, &json);
            }
            ins.snapshot(Utc::now())
        };

        // Check Basal Ganglia Go/NoGo gate (suppresses during DND / high-strain focus)
        let bg_go = {
            let mut bg = self.basal_ganglia.lock().await;
            let dec = bg.decide_proactive_wake(
                "music_track_changed",
                &state_snapshot,
                &thalamus_snapshot,
                0.0,
                Utc::now(),
            );
            dec.go
        };

        tokio::spawn(async move {
            struct Guard(Arc<AtomicBool>);
            impl Drop for Guard {
                fn drop(&mut self) {
                    self.0.store(false, Ordering::SeqCst);
                }
            }
            let _guard = Guard(in_flight);

            let Ok(db) = EpisodicDb::open(&settings.db_path) else {
                return;
            };
            let identity = load_agent_identity(&db);
            let playlist = load_playlist_snapshot(&db);
            let compact_self = HarnessSelfModel::build(
                &settings,
                &db,
                identity.clone(),
                &StudioLoopStatus {
                    active: false,
                    title: None,
                    phase: None,
                    progress: None,
                    goal: None,
                    step: 0,
                    max_steps: settings.creative_max_steps,
                    effort: settings.creative_effort.clone(),
                    last_note: None,
                    started_at: None,
                    recent_steps: Vec::new(),
                    artifacts: Vec::new(),
                },
                Some(&insula_snap_for_music),
                None,
                None,
                None,
                None,
                None,
            )
            .to_compact_prompt_block();
            let recent_pl = playlist
                .tracks
                .iter()
                .take(6)
                .map(|t| format!("  - \"{}\" — {}", t.title, t.artist))
                .collect::<Vec<_>>()
                .join("\n");

            let react_user = settings.effective_user_name();
            let react_user_upper = react_user.to_ascii_uppercase();
            let react_prompt = format!(
                "{compact_self}\n\n\
                 LIVE SENSORY SIGNAL — A new song just came on {react_user}'s Apple Music RIGHT NOW:\n\
                 Track: \"{title_owned}\" by {artist_owned}{album_bit}\n\
                 {react_user}'s live vibe: {policy_mode} | iPhone Aux toggle: {aux_mode} | Interruptions allowed right now: {bg_go}\n\
                 Your playlist ({pl_name}, {pl_count} tracks):\n{pl_list}\n\n\
                 {voice_anchor}\n\n\
                 You have complete agency on how to respond to this song change:\n\
                 1. STAY SILENT (normal heavy default — don't react to every single song!): output `SILENT` (optionally with `<private_note>...</private_note>` or `<playlist_add note=\"...\">Artist - Song</playlist_add>` if you want to quietly save something without texting!).\n\
                 2. REACT / TEXT {react_user_upper} (only if Interruptions allowed = true AND you have a genuinely sharp, natural take — one brief message in your real texting voice above, zero stock intro).\n\
                 3. HIJACK / QUEUE THE AUX (only if Aux toggle != off AND you know a killer track that fits or playfully swerves off \"{title_owned}\"): emit `<music_play note=\"short cheeky note\">Artist - Song</music_play>` (if Aux toggle is `direct_hijack`) or `<music_queue note=\"short cheeky note\">Artist - Song</music_queue>`.\n\
                 4. QUIETLY EDIT YOUR PLAYLIST: `<playlist_add note=\"why it hits\">Artist - Song</playlist_add>`.\n\
                 Zero corporate filler, zero sycophancy. Be a friend with real music taste.",
                voice_anchor = StyleLearner::live_voice_anchor(&db),
                album_bit = album_owned
                    .as_deref()
                    .map(|a| format!(" (album: {a})"))
                    .unwrap_or_default(),
                pl_name = playlist.name,
                pl_count = playlist.tracks.len(),
                pl_list = if recent_pl.is_empty() {
                    "  (empty yet)".to_string()
                } else {
                    recent_pl
                },
            );

            let Ok(raw) = generate_with_agy_custom(&react_prompt, &settings, false, Some("low"), Some(45)).await else {
                return;
            };

            let after_priv = extract_and_apply_private_notes(&raw, &settings.inner_notebook_path);
            let after_pl = extract_and_apply_playlist_tags(&after_priv, &settings, &db).await;
            let after_music = if bg_go && !aux_mode.eq_ignore_ascii_case("off") {
                extract_and_apply_music_tags(&after_pl, &settings, &db, true).await
            } else {
                after_pl
            };

            let cleaned = after_music.trim();
            if !bg_go
                || cleaned.is_empty()
                || cleaned.eq_ignore_ascii_case("SILENT")
                || cleaned.to_ascii_uppercase().starts_with("SILENT")
            {
                return;
            }

            let bubbles = {
                let parsed = StyleLearner::split_chat_bubbles(cleaned);
                if parsed.is_empty() { vec![cleaned.to_string()] } else { parsed }
            };
            for b in &bubbles {
                let _ = db.insert_chat_message("assistant", b, Some(&policy_mode), true);
            }
            if crate::actuators::has_iphone_push_channel(&settings, &db) {
                let preview = bubbles.join("\n");
                let clipped: String = if preview.chars().count() > 220 {
                    format!("{}…", preview.chars().take(219).collect::<String>())
                } else {
                    preview
                };
                let _ = MotorCortex::execute(
                    ActuatorRequest::PushNotify {
                        title: identity.name,
                        body: clipped,
                        priority: 3,
                        tags: vec!["musical_note".to_string()],
                        reason: format!("reacted to {title_owned} — {artist_owned}"),
                    },
                    &settings,
                    &db,
                )
                .await;
            }
        });
    }

}
