mod ios;
mod monologue;
mod music;
mod proactive;

use std::time::Instant;

use chrono::{Local, Timelike, Utc};
use tracing::{info, warn};

use crate::actuators::music::{
    is_actively_listening, load_now_playing, read_mac_apple_music, save_now_playing,
};
use crate::actuators::push_apns::try_send_apns_silent_music_poll;
use crate::actuators::totem::read_totem_snapshot;
use crate::actuators::{ActuatorRequest, MotorCortex};
use crate::core::amygdala::Amygdala;
use crate::core::associative::{AssociativeMemory, SensoryContextInput};
use crate::core::autonomic::{AutonomicCommand, AutonomicContext};
use crate::core::curiosity::CuriosityEngine;
use crate::core::dmn::DefaultModeNetwork;
use crate::core::energy::EnergyMeter;
use crate::core::monologue::InternalMonologue;
use crate::core::style_learner::StyleLearner;
use crate::core::vibe_learner::VibeLearner;
use crate::cortex::agy::generate_with_agy;
use crate::cortex::modulation::compute_modulation_policy;
use crate::cortex::small_model::SmallModel;
use crate::schemas::TelemetryTick;
use crate::sensors::coros_agy::poll_coros_via_agy;
use crate::sensors::mac_telemetry::sample_mac_telemetry;
use crate::sensors::wiz_udp::read_wiz_state;

use crate::{
    AppState, BASAL_GANGLIA_KV_KEY, CURIOSITY_STATE_KV_KEY, DMN_STATE_KV_KEY,
    INSULA_STATE_KV_KEY, LEARNED_STATE_KV_KEY, LOCUS_COERULEUS_KV_KEY, RECENT_WORKOUTS_KV_KEY,
    THALAMUS_STATE_KV_KEY,
};

use super::tags::{format_action_card, load_agent_identity, vision_latest_frame_path};

impl AppState {
    pub async fn run_sensor_tick(&self, poll_coros: bool) {
        let eff = self.settings.effective();
        let eff_conns = &eff.connections;
        if !eff_conns.physiology.can_read() {
            *self.coros_status.lock().await = "disabled".to_string();
        } else if poll_coros && eff.is_primary_agent {
            *self.coros_status.lock().await = "syncing".to_string();
            match poll_coros_via_agy(&eff).await {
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
                    *self.coros_status.lock().await = if eff.mock_hardware {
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
        if eff.is_primary_agent {
            if eff_conns.room_lights.can_read() && !eff.mock_hardware {
                let _ = crate::actuators::totem::ensure_totemd_running(&eff, false).await;
            } else if !eff_conns.room_lights.can_read() {
                crate::actuators::totem::stop_managed_totemd().await;
            }
        }
        let (mac_tick, wiz_tick, batt_watts) = tokio::join!(
            sample_mac_telemetry(eff.mock_hardware),
            read_wiz_state(&eff),
            EnergyMeter::sample_mac_battery_watts(eff.mock_hardware)
        );
        *self.last_battery_watts.lock().await = batt_watts;
        let coros_tick = if eff_conns.physiology.can_read() {
            self.last_coros_tick.lock().await.clone()
        } else {
            None
        };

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

        // Step the agent's own Insula + 4-D coupled EndocrineField (solar angle, Ambient Vision room luma,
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
        let mut prospective_followups: Vec<String> = Vec::new();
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
                match crate::core::proactive_alignment::route_triggered_intention(&intent) {
                    crate::core::proactive_alignment::TriggeredIntentionAction::QueueStudio {
                        title,
                        goal,
                    } => {
                        if eff_conns.creative_builds.can_write_autonomous() {
                            self.enqueue_subcortex_commitment(
                                crate::core::commitment::EnqueueCommitmentRequest {
                                    title: title.clone(),
                                    goal,
                                    phase: format!("Prospective cue: {title}"),
                                    channel: crate::core::commitment::CommitmentChannel::Dm,
                                    room_id: None,
                                    peer_id: None,
                                    peer_name: None,
                                    source: crate::core::commitment::CommitmentSource::ProspectiveIntention,
                                    linked_task_id: None,
                                    prompt_context: None,
                                },
                            );
                        } else {
                            let mut ins = self.insula.lock().await;
                            ins.nudge_cortical_pull("build_studio", 0.55, Some(goal));
                            if let Ok(json) = serde_json::to_string(&ins.state) {
                                let _ = self.db.set_kv(INSULA_STATE_KV_KEY, &json);
                            }
                        }
                    }
                    crate::core::proactive_alignment::TriggeredIntentionAction::ProactiveUserFollowup {
                        instruction,
                    } => {
                        prospective_followups.push(instruction);
                    }
                    crate::core::proactive_alignment::TriggeredIntentionAction::NudgeCuriosity {
                        topic,
                    } => {
                        let mut ins = self.insula.lock().await;
                        ins.nudge_cortical_pull("explore_novelty", 0.55, Some(topic));
                        if let Ok(json) = serde_json::to_string(&ins.state) {
                            let _ = self.db.set_kv(INSULA_STATE_KV_KEY, &json);
                        }
                        self.agency_wake.notify_one();
                    }
                    crate::core::proactive_alignment::TriggeredIntentionAction::PrivateNote {
                        note,
                    } => {
                        let _ = CuriosityEngine::append_inner_thought(
                            &self.settings.inner_notebook_path,
                            &note,
                        );
                    }
                }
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
        let recovery_pending = self
            .restart_recovery_pending
            .load(std::sync::atomic::Ordering::SeqCst);
        let dispatched_commitment = if !studio_active_now
            && !recovery_pending
            && !self.settings.mock_hardware
            && self.has_dispatchable_commitment()
        {
            self.try_dispatch_next_commitment().await
        } else {
            false
        };
        if !dispatched_commitment
            && !recovery_pending
            && learned_action == "build_studio"
            && learned_q >= 0.45
            && !studio_active_now
            && !self.settings.mock_hardware
            && eff_tick_conns.creative_builds.can_write_autonomous()
        {
            let atelier_snap = crate::core::atelier::Atelier::snapshot(&self.db);
            let dmn_snap = self.dmn.lock().await.snapshot(&self.db);
            let root_data_dir =
                crate::core::backchannel::resolve_root_data_dir(&self.settings.config_path);
            let agent_name = load_agent_identity(&self.db).name;
            let live_work = crate::core::backchannel_tasks::snapshot_live_studio_work();
            let plan = crate::core::proactive_alignment::plan_autonomous_studio_work(
                &root_data_dir,
                &self.settings.agent_id,
                &agent_name,
                &atelier_snap,
                &dmn_snap,
                None,
                &live_work,
                now_utc,
            );
            let _ = InternalMonologue::log_impulse(
                &self.db,
                "impulse",
                &format!(
                    "Q(studio)={learned_q:.2} · {} · energy {:.0}% · itch {:.0}%",
                    plan.source_label,
                    insula_snap.energy * 100.0,
                    insula_snap.creative_itch * 100.0
                ),
                &format!("Learned value surface chose side-channel Studio ({}): {}", plan.source_label, plan.title),
                Some("auto_studio".to_string()),
                true,
                now_utc,
            );
            self.emit_activation(
                "cortex",
                0.92,
                0.65,
                "Autonomous Studio Launch",
                plan.title.clone(),
            )
            .await;
            let _ = self
                .spawn_creative_studio_loop_with_origin(
                    plan.goal,
                    Some(plan.title),
                    plan.phase,
                    Some(0.05),
                    String::new(),
                    Vec::new(),
                    plan.origin,
                    plan.linked_task_id,
                    None,
                )
                .await;
        }

        // Wake the generalized CBGTC closed-loop feedback engine whenever `browse_feed` wins,
        // any active cortical pull is alive in the Insula, or a queued commitment is ready!
        let has_live_pull = self.insula.lock().await.has_active_pull();
        let has_pending_commitment =
            !studio_active_now && !recovery_pending && self.has_dispatchable_commitment();
        if !self.settings.mock_hardware
            && ((learned_action == "browse_feed" && learned_q >= 0.40)
                || has_live_pull
                || has_pending_commitment)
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
                let now_local = Local::now();
                let focus_mode = thalamus_snap
                    .ios_state
                    .as_ref()
                    .and_then(|ios| ios.focus_mode.as_deref());
                if crate::actuators::is_physical_quiet_hours(now_local.hour(), focus_mode) {
                    let _ = MotorCortex::execute_with_guard(
                        ActuatorRequest::WizScene {
                            brightness: brightness as i64,
                            colortemp: color_temp as i64,
                            reason: reason.clone(),
                        },
                        &self.settings,
                        &self.db,
                        now_local,
                        focus_mode,
                        false,
                    )
                    .await;
                } else {
                    let pct = ((brightness as f64 / 255.0) * 100.0).round().clamp(5.0, 100.0) as u8;
                let mut adjusted_labels: Vec<String> = Vec::new();
                if !eff.mock_hardware {
                    let mut snap = read_totem_snapshot(&eff).await;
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
            }

            // Fast Bluesky sensory nerve (every 90s, 0 LLM tokens when quiet!):
            // Turns incoming likes, follows, reposts, replies, and mentions into real brain inputs
            // (Locus Coeruleus arousal + Insula reinforcement + Associative engrams + live SSE pulses).
            if self.settings.bluesky_configured() {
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

        self.run_inner_impulse_phase(
            now_local,
            now_utc,
            &composite,
            &next_state,
            &thalamus_snap,
            &policy,
            &insula_snap,
        )
        .await;

        self.run_proactive_wakes_phase(
            now_local,
            now_utc,
            &today_local,
            &now_hhmm,
            &composite,
            &next_state,
            &thalamus_snap,
            &policy,
            anomalies,
            &checkins,
            &prospective_followups,
        )
        .await;
    }
}
