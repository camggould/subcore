use std::time::Instant;

use chrono::{DateTime, Local, Utc};
use tracing::info;

use crate::actuators::{ActuatorRequest, MotorCortex};
use crate::app::tags::load_agent_identity;
use crate::config::Settings;
use crate::core::chronos::TemporalCortex;
use crate::core::curiosity::{CuriosityEngine, InnerImpulseOutcome};
use crate::core::energy::EnergyMeter;
use crate::core::locus_coeruleus::ComputeTier;
use crate::core::monologue::InternalMonologue;
use crate::core::predictive::DetectedAnomaly;
use crate::core::style_learner::StyleLearner;
use crate::cortex::agy::generate_with_agy;
use crate::schemas::{
    InsulaSnapshot, ModulationPolicy, ScheduledCheckin, StateVector, TelemetryTick,
    ThalamusSnapshot,
};
use crate::{
    AppState, BASAL_GANGLIA_KV_KEY, CURIOSITY_STATE_KV_KEY, INSULA_STATE_KV_KEY,
    SOCIAL_RHYTHM_KV_KEY,
};

pub(crate) fn allows_autonomous_impulse_studio(settings: &Settings) -> bool {
    settings
        .effective()
        .connections
        .creative_builds
        .can_write_autonomous()
}

impl AppState {
    #[allow(clippy::too_many_arguments)]
    pub(super) async fn run_inner_impulse_phase(
        &self,
        now_local: DateTime<Local>,
        now_utc: DateTime<Utc>,
        composite: &TelemetryTick,
        next_state: &StateVector,
        thalamus_snap: &ThalamusSnapshot,
        policy: &ModulationPolicy,
        insula_snap: &InsulaSnapshot,
    ) {
        // Decoupled Quiet-Default Inner Impulse Check (~9/10 wake-ups stay silent, 0 cloud tokens!)
        let last_user_chat_at = self.social_rhythm.lock().await.state.last_user_chat_at;
        let _ = crate::core::curiosity::CuriosityEngine::sweep_stale_experiences(&self.db, &self.settings);
        let unshared_finds = self.db.count_unshared_experiences();
        let should_impulse = {
            let cur = self.curiosity.lock().await;
            cur.should_run_inner_impulse_with_insula(
                now_local,
                now_utc,
                last_user_chat_at,
                thalamus_snap,
                unshared_finds,
                self.settings.mock_hardware,
                Some(insula_snap),
            )
        };
        if should_impulse {
            let hours_since_chat = last_user_chat_at
                .map(|t| ((now_utc - t).num_minutes().max(0) as f64) / 60.0)
                .unwrap_or(6.0);
            let allow_ping = !CuriosityEngine::is_quiet_hours_or_dnd(now_local, thalamus_snap);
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
                    Some(insula_snap),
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
                    if !allows_autonomous_impulse_studio(&self.settings) {
                        EnergyMeter::record_blocked_wakeup(
                            &self.db,
                            &self.settings,
                            "creative_builds_disabled",
                            0,
                        );
                        let _ = InternalMonologue::log_impulse(
                            &self.db,
                            "impulse",
                            "creative_builds off",
                            &format!(
                                "Skipped autonomous Studio launch \"{title}\" because creative_builds is not set to autonomous."
                            ),
                            Some("creative_builds_disabled".to_string()),
                            false,
                            Utc::now(),
                        );
                        info!(
                            "Inner impulse Studio blocked (creative_builds not autonomous): {title}"
                        );
                    } else {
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
                            next_state,
                            thalamus_snap,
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
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) async fn run_proactive_wakes_phase(
        &self,
        now_local: DateTime<Local>,
        now_utc: DateTime<Utc>,
        today_local: &str,
        now_hhmm: &str,
        composite: &TelemetryTick,
        next_state: &StateVector,
        thalamus_snap: &ThalamusSnapshot,
        policy: &ModulationPolicy,
        anomalies: Vec<DetectedAnomaly>,
        checkins: &[ScheduledCheckin],
    ) {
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
            let trig = sr.evaluate_instinct(now_local, now_utc, next_state, thalamus_snap);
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
        for c in checkins {
            if c.kind == "daily" && c.enabled && c.trigger_key.trim() == now_hhmm {
                let fired_today = c
                    .last_fired_at
                    .as_deref()
                    .map(|s| s.starts_with(today_local))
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
                    next_state,
                    thalamus_snap,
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
                 === RECENT CONVERSATION ===\n{}\n\n\
                 === TRIGGER ===\n{}",
                policy.mode,
                policy.tone,
                next_state.to_prompt_tag(),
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
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{
        clear_runtime_config_cache, save_file_config, AutonomyPermission, ConnectionPolicy,
        SubcoreFileConfig,
    };

    #[test]
    fn impulse_studio_launch_requires_autonomous_creative_builds() {
        let settings = Settings::for_test_ephemeral();

        // Default is Off
        assert!(!allows_autonomous_impulse_studio(&settings));

        // ReadOnly, Ask, or disabled Autonomous must all stay blocked (live config reload)
        for policy in [
            ConnectionPolicy::new(true, AutonomyPermission::ReadOnly),
            ConnectionPolicy::new(true, AutonomyPermission::Ask),
            ConnectionPolicy::new(false, AutonomyPermission::Autonomous),
        ] {
            let mut cfg = SubcoreFileConfig::default();
            cfg.connections.creative_builds = policy;
            save_file_config(&settings.config_path, &cfg).expect("save config");
            assert!(!allows_autonomous_impulse_studio(&settings));
        }

        // Only enabled + Autonomous permits overnight/inner-impulse Studio spawns
        let mut cfg = SubcoreFileConfig::default();
        cfg.connections.creative_builds =
            ConnectionPolicy::new(true, AutonomyPermission::Autonomous);
        save_file_config(&settings.config_path, &cfg).expect("save config");
        assert!(allows_autonomous_impulse_studio(&settings));

        clear_runtime_config_cache();
        if let Some(parent) = settings.config_path.parent() {
            let _ = std::fs::remove_dir_all(parent);
        }
    }
}
