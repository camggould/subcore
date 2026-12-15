mod background_jobs;
mod ios;
mod monologue;
mod music;
mod proactive;

pub use background_jobs::{AtomicFlagGuard, BackgroundJobCoordinator, ChatInFlightGuard};

use std::sync::Arc;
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
use crate::core::energy::EnergyMeter;
use crate::core::monologue::InternalMonologue;
use crate::core::vibe_learner::VibeLearner;
use crate::cortex::modulation::compute_modulation_policy;
use crate::schemas::TelemetryTick;
use crate::sensors::mac_telemetry::sample_mac_telemetry;
use crate::sensors::wiz_udp::read_wiz_state;

use crate::{
    AppState, BASAL_GANGLIA_KV_KEY, CURIOSITY_STATE_KV_KEY, INSULA_STATE_KV_KEY,
    LEARNED_STATE_KV_KEY, LOCUS_COERULEUS_KV_KEY, THALAMUS_STATE_KV_KEY,
};

use super::tags::format_action_card;

impl AppState {
    /// Background heartbeat entry point: never blocks the fast subcortical loop on COROS MCP
    /// or slow cortical/network jobs.
    pub async fn run_background_sensor_tick(self: &Arc<Self>, poll_coros: bool) {
        if poll_coros {
            self.spawn_coros_poll();
        }
        self.run_sensor_tick(false).await;
    }

    pub async fn run_sensor_tick(self: &Arc<Self>, poll_coros_inline: bool) {
        let eff = self.settings.effective();
        let eff_conns = &eff.connections;
        if !eff_conns.physiology.can_read() {
            *self.coros_status.lock().await = "disabled".to_string();
        } else if poll_coros_inline && eff.is_primary_agent {
            self.sync_coros_once().await;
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
            self.spawn_dmn_wander(insula_snap.clone(), now_utc);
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
                self.spawn_rem_bridge(
                    parent_a.label,
                    parent_b.label,
                    bridge.id,
                    bridge.valence,
                    now_utc,
                );
            }
        }

        // Low-power Private Internal Monologue (Apple 3B, 0 cloud tokens, zero social saturation!)
        let should_monologue = !self.settings.mock_hardware
            && self.monologue.lock().await.should_think(&insula_snap, now_utc);
        if should_monologue {
            self.spawn_background_monologue();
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
            self.spawn_curiosity_forage_and_outreach(
                preferred_mode,
                learned_action.clone(),
                locked,
                now_local,
                insula_snap.clone(),
                next_state.clone(),
                thalamus_snap.clone(),
                policy.clone(),
                composite.focus_streak_min.unwrap_or(0.0),
            );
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

            // Opt-in Zero-Word Ambient Soundscape FFT (offloaded off fast sensor tick)
            if self.soundscape.lock().await.should_auto_sample(now_utc) {
                self.spawn_soundscape_sample(now_utc);
            }

            // Opt-in 100% local ambient webcam eyes (offloaded off fast sensor tick)
            let (room_luma, vision_due) = {
                let vis = self.vision.lock().await;
                let due = vis.state.enabled
                    && vis.state.interval_sec > 0
                    && vis
                        .state
                        .last_glance_at
                        .map(|t| (now_utc - t).num_seconds() >= vis.state.interval_sec as i64)
                        .unwrap_or(true);
                (vis.state.last_luma.unwrap_or(0.5), due)
            };
            if vision_due {
                self.spawn_vision_glance(now_utc);
            }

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

            // Fast Bluesky sensory nerve (every 90s, 0 LLM tokens when quiet!) — offloaded off fast tick
            if self.settings.bluesky_configured() && self.settings.bsky_enabled {
                let signal_due = {
                    let last = self.last_bluesky_signal_at.lock().await;
                    last.map(|t| (now_utc - t).num_seconds() >= 90)
                        .unwrap_or(true)
                };
                if signal_due && self.spawn_bluesky_sensory_poll() {
                    *self.last_bluesky_signal_at.lock().await = Some(now_utc);
                }

                // Broader Bluesky world-browsing pulse (every ~18 min: browse timeline/topics, follow, post)
                let bsky_due = {
                    let last = self.last_bluesky_poll_at.lock().await;
                    last.map(|t| (now_utc - t).num_minutes() >= 18)
                        .unwrap_or(true)
                };
                if bsky_due && self.spawn_bluesky_world_pulse() {
                    *self.last_bluesky_poll_at.lock().await = Some(now_utc);
                }
            }
        }

        if let Some(hours_since_chat) = self
            .check_inner_impulse_due(now_local, now_utc, &thalamus_snap, &insula_snap)
            .await
        {
            self.spawn_inner_impulse_eval(
                now_local,
                hours_since_chat,
                composite.clone(),
                next_state.clone(),
                thalamus_snap.clone(),
                policy.clone(),
                insula_snap,
            );
        }

        let due_wakes = self
            .collect_due_proactive_wakes(
                now_local,
                now_utc,
                &today_local,
                &now_hhmm,
                &next_state,
                &thalamus_snap,
                anomalies,
                &checkins,
            )
            .await;
        if !due_wakes.is_empty() {
            self.spawn_proactive_wakes_delivery(
                due_wakes,
                composite,
                next_state,
                thalamus_snap,
                policy,
            );
        }
    }
}
