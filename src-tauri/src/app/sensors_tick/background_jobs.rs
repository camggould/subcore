use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use chrono::{DateTime, Local, Utc};
use tokio::sync::{broadcast, Notify, Semaphore};
use tracing::{info, warn};

use crate::actuators::{ActuatorRequest, MotorCortex};
use crate::app::tags::{load_agent_identity, vision_latest_frame_path};
use crate::config::SandboxAppConfig;
use crate::core::amygdala::Amygdala;
use crate::core::associative::{AssociativeMemory, SensoryContextInput};
use crate::core::curiosity::CuriosityEngine;
use crate::core::dmn::DefaultModeNetwork;
use crate::core::monologue::InternalMonologue;
use crate::core::style_learner::StyleLearner;
use crate::cortex::agy::generate_with_agy;
use crate::cortex::small_model::SmallModel;
use crate::schemas::{
    BrainActivationEvent, InsulaSnapshot, ModulationPolicy, StateVector, TelemetryTick,
    ThalamusSnapshot,
};
use crate::sensors::coros_agy::poll_coros_via_agy;
use crate::sensors::soundscape::AmbientSoundscape;
use crate::sensors::vision::AmbientVision;
use crate::{
    AppState, BASAL_GANGLIA_KV_KEY, DMN_STATE_KV_KEY, INSULA_STATE_KV_KEY, RECENT_WORKOUTS_KV_KEY,
};

use super::proactive::DueProactiveWake;

/// Panic-safe and cancellation-safe RAII guard for single-flight background jobs.
pub struct AtomicFlagGuard {
    flag: Arc<AtomicBool>,
}

impl AtomicFlagGuard {
    pub fn try_acquire(flag: &Arc<AtomicBool>) -> Option<Self> {
        flag.compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .ok()
            .map(|_| Self { flag: Arc::clone(flag) })
    }
}

impl Drop for AtomicFlagGuard {
    fn drop(&mut self) {
        self.flag.store(false, Ordering::SeqCst);
    }
}

/// Reference-counted RAII guard tracking overlapping active user chat turns.
/// Clears active state, wakes idle waiters, and emits `turn_complete` only on the last turn.
pub struct ChatInFlightGuard {
    counter: Arc<AtomicUsize>,
    idle_notify: Arc<Notify>,
    tx: broadcast::Sender<BrainActivationEvent>,
}

impl ChatInFlightGuard {
    pub fn acquire(
        counter: Arc<AtomicUsize>,
        idle_notify: Arc<Notify>,
        tx: broadcast::Sender<BrainActivationEvent>,
    ) -> Self {
        counter.fetch_add(1, Ordering::SeqCst);
        Self { counter, idle_notify, tx }
    }
}

impl Drop for ChatInFlightGuard {
    fn drop(&mut self) {
        let prev = self
            .counter
            .fetch_update(Ordering::SeqCst, Ordering::SeqCst, |c| Some(c.saturating_sub(1)))
            .unwrap_or(0);
        if prev <= 1 {
            self.idle_notify.notify_waiters();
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
}

/// Coordinates single-flight background sensor, network, and cortical tasks so the
/// fast subcortical tick never blocks on slow LLM/network/hardware calls while
/// bounding background cortical concurrency and yielding to live user turns.
pub struct BackgroundJobCoordinator {
    pub coros_poll: Arc<AtomicBool>,
    pub dmn_wander: Arc<AtomicBool>,
    pub rem_bridge: Arc<AtomicBool>,
    pub monologue: Arc<AtomicBool>,
    pub bluesky_pulse: Arc<AtomicBool>,
    pub inner_impulse: Arc<AtomicBool>,
    pub proactive_wakes: Arc<AtomicBool>,
    pub soundscape_sample: Arc<AtomicBool>,
    pub vision_glance: Arc<AtomicBool>,
    pub sandbox_ticks: Arc<AtomicBool>,
    /// Caps concurrent heavy background cortical/LLM jobs per agent.
    pub cortex_permits: Arc<Semaphore>,
}

impl Default for BackgroundJobCoordinator {
    fn default() -> Self {
        Self::new(2)
    }
}

impl BackgroundJobCoordinator {
    pub fn new(max_background_cortex_jobs: usize) -> Self {
        let f = || Arc::new(AtomicBool::new(false));
        Self {
            coros_poll: f(),
            dmn_wander: f(),
            rem_bridge: f(),
            monologue: f(),
            bluesky_pulse: f(),
            inner_impulse: f(),
            proactive_wakes: f(),
            soundscape_sample: f(),
            vision_glance: f(),
            sandbox_ticks: f(),
            cortex_permits: Arc::new(Semaphore::new(max_background_cortex_jobs.max(1))),
        }
    }
}

impl AppState {
    fn persist_kv_json<T: serde::Serialize>(&self, key: &str, value: &T) {
        if let Ok(json) = serde_json::to_string(value) {
            let _ = self.db.set_kv(key, &json);
        }
    }

    /// Wait until chat goes idle (or timeout/shutdown), avoiding lost wakeups.
    pub async fn wait_for_chat_idle_step(&self, max_wait: Duration) -> bool {
        let idle = self.chat_idle_notify.notified();
        tokio::pin!(idle);
        idle.as_mut().enable();
        if self.is_shutting_down() {
            return false;
        }
        if !self.is_chat_in_flight() {
            return true;
        }
        tokio::select! {
            _ = self.shutdown_notify.notified() => false,
            _ = idle => !self.is_shutting_down(),
            _ = tokio::time::sleep(max_wait) => !self.is_shutting_down(),
        }
    }

    fn spawn_cortex_job<F, Fut>(
        self: &Arc<Self>,
        flag: &Arc<AtomicBool>,
        skip_when_chat_busy: bool,
        work: F,
    ) -> bool
    where
        F: FnOnce(Arc<Self>) -> Fut + Send + 'static,
        Fut: std::future::Future<Output = ()> + Send + 'static,
    {
        if self.is_shutting_down() || (skip_when_chat_busy && self.is_chat_in_flight()) {
            return false;
        }
        let Some(guard) = AtomicFlagGuard::try_acquire(flag) else {
            return false;
        };
        let Ok(permit) = Arc::clone(&self.bg_jobs.cortex_permits).try_acquire_owned() else {
            return false;
        };
        let st = Arc::clone(self);
        tokio::spawn(async move {
            let (_guard, _permit) = (guard, permit);
            if !st.is_shutting_down() && (!skip_when_chat_busy || !st.is_chat_in_flight()) {
                work(st).await;
            }
        });
        true
    }

    fn spawn_cortex_permit_job<F, Fut>(self: &Arc<Self>, flag: &Arc<AtomicBool>, work: F) -> bool
    where
        F: FnOnce(Arc<Self>) -> Fut + Send + 'static,
        Fut: std::future::Future<Output = ()> + Send + 'static,
    {
        if self.is_shutting_down() || self.is_chat_in_flight() || flag.load(Ordering::SeqCst) {
            return false;
        }
        let Ok(permit) = Arc::clone(&self.bg_jobs.cortex_permits).try_acquire_owned() else {
            return false;
        };
        let st = Arc::clone(self);
        tokio::spawn(async move {
            let _permit = permit;
            if !st.is_shutting_down() && !st.is_chat_in_flight() {
                work(st).await;
            }
        });
        true
    }

    /// Poll COROS physiology once (single-flight guarded so manual and periodic syncs never overlap).
    pub async fn sync_coros_once(&self) {
        let eff = self.settings.effective();
        if !eff.connections.physiology.can_read() {
            *self.coros_status.lock().await = "disabled".to_string();
            return;
        }
        if !eff.is_primary_agent || self.is_shutting_down() {
            return;
        }
        let Some(_guard) = AtomicFlagGuard::try_acquire(&self.bg_jobs.coros_poll) else {
            return;
        };
        *self.coros_status.lock().await = "syncing".to_string();
        match poll_coros_via_agy(&eff).await {
            Ok(result) => {
                let t = result.tick;
                info!(
                    "COROS synced: hr={:?} hrv={:?} (7d={:?}) rec={:?}% stress={:?} sleep={:?} workouts={}",
                    t.hr_bpm, t.hrv_ms, t.hrv_7d_baseline_ms, t.recovery_pct, t.stress_score, t.sleep_score, result.recent_workouts.len()
                );
                if !result.recent_workouts.is_empty() {
                    self.persist_kv_json(RECENT_WORKOUTS_KV_KEY, &result.recent_workouts);
                }
                *self.last_coros_tick.lock().await = Some(t);
                *self.coros_status.lock().await =
                    if eff.mock_hardware { "simulated" } else { "live" }.to_string();
            }
            Err(err) => {
                warn!("COROS poll failed: {err}");
                *self.coros_status.lock().await = "error".to_string();
            }
        }
    }

    pub fn spawn_coros_poll(self: &Arc<Self>) -> bool {
        if self.is_shutting_down() || self.bg_jobs.coros_poll.load(Ordering::SeqCst) {
            return false;
        }
        let st = Arc::clone(self);
        tokio::spawn(async move { st.sync_coros_once().await });
        true
    }

    pub fn spawn_dmn_wander(self: &Arc<Self>, insula_snap: InsulaSnapshot, now_utc: DateTime<Utc>) -> bool {
        self.spawn_cortex_job(&self.bg_jobs.dmn_wander, true, move |st| async move {
            let mut dmn_work = DefaultModeNetwork::new(Some(st.dmn.lock().await.state.clone()));
            let dmn_res = dmn_work.wander_once(&st.db, &st.settings, Some(&insula_snap)).await;
            if st.is_shutting_down() {
                return;
            }
            if dmn_res.is_ok() {
                let mut dmn = st.dmn.lock().await;
                dmn.state = dmn_work.state;
                st.persist_kv_json(DMN_STATE_KV_KEY, &dmn.state);
            }
            match dmn_res {
                Ok(decision) => {
                    {
                        let mut ins = st.insula.lock().await;
                        ins.on_dmn_wander(Utc::now());
                        st.persist_kv_json(INSULA_STATE_KV_KEY, &ins.state);
                    }
                    let detail = format!("{decision:?}");
                    info!("DMN wander completed: {detail}");
                    let _ = InternalMonologue::log_impulse(
                        &st.db, "dmn_whisper", &format!("DMN · {}", insula_snap.dominant_drive),
                        &detail, None, false, now_utc,
                    );
                    st.emit_activation("dmn", 0.78, 0.25, "DMN memory synthesis", detail).await;
                }
                Err(err) => warn!("DMN wander skipped: {err}"),
            }
        })
    }

    pub fn spawn_rem_bridge(
        self: &Arc<Self>,
        parent_a: String,
        parent_b: String,
        bridge_id: u64,
        bridge_valence: f32,
        now_utc: DateTime<Utc>,
    ) -> bool {
        self.spawn_cortex_job(&self.bg_jobs.rem_bridge, true, move |st| async move {
            let agent_name = load_agent_identity(&st.db).name;
            let prompt = format!(
                "You are {agent_name} drifting in quiet overnight REM sleep.\nTwo distant memories just fired together:\n1. \"{parent_a}\"\n2. \"{parent_b}\"\n\nWrite ONE short, genuine, non-cheesy insight or unexpected connection (max 24 words) that bridges these two thoughts. Plain prose only, no quotes or hashtags."
            );
            let insight = match SmallModel::generate(
                &st.settings, &prompt,
                "Synthesize one crisp counterfactual bridge thought between the two memories.", 12,
            ).await {
                Ok((txt, _)) if !txt.trim().is_empty() => txt.trim().to_string(),
                _ => format!("{parent_a} ↔ {parent_b}"),
            };
            if st.is_shutting_down() {
                return;
            }
            {
                let mut fab = st.fabric.lock().await;
                fab.record_rem_insight(bridge_id, &parent_a, &parent_b, &insight, now_utc);
                fab.save(&st.db);
            }
            let _ = InternalMonologue::log_impulse(&st.db, "rem_bridge", "Overnight REM bridge", &insight, None, false, now_utc);
            st.emit_activation("fabric", 0.82, bridge_valence as f64, "REM bridge formed", insight).await;
        })
    }

    pub fn spawn_background_monologue(self: &Arc<Self>) -> bool {
        self.spawn_cortex_permit_job(&self.bg_jobs.monologue, |st| async move {
            if let Err(err) = st.trigger_monologue_thought_with_mode(false).await {
                warn!("Idle internal monologue skipped: {err}");
            }
        })
    }

    #[allow(clippy::too_many_arguments)]
    pub fn spawn_curiosity_forage_and_outreach(
        self: &Arc<Self>,
        preferred_mode: Option<&'static str>,
        learned_action: String,
        locked: bool,
        now_local: DateTime<Local>,
        insula_snap: InsulaSnapshot,
        next_state: StateVector,
        thalamus_snap: ThalamusSnapshot,
        policy: ModulationPolicy,
        focus_streak_min: f64,
    ) -> bool {
        self.spawn_cortex_permit_job(&self.foraging_in_progress, move |st| async move {
            let exp = match st.trigger_curiosity_forage(None, preferred_mode).await {
                Ok(exp) => exp,
                Err(err) => { warn!("Idle curiosity dive skipped: {err}"); return; }
            };
            if st.is_shutting_down() {
                return;
            }
            info!("Idle curiosity dive saved (mode={:?}): [{}] {} (shareability={:.2})", preferred_mode, exp.source, exp.title, exp.shareability);
            let (emo_weight, emo_valence, _) = Amygdala::score_emotion(&format!("{} {}", exp.title, exp.reflection), Some(&insula_snap));
            {
                let mut ins = st.insula.lock().await;
                if preferred_mode == Some("revisit") {
                    ins.on_comfort_ritual(0.85, Utc::now());
                    ins.observe_action_outcome("revisit_comfort", (0.45 + emo_valence * 0.4).clamp(-0.5, 1.0), locked);
                } else {
                    ins.observe_action_outcome("explore_novelty", (emo_weight * 0.55 + emo_valence * 0.35).clamp(-0.5, 1.0), locked);
                }
                st.persist_kv_json(INSULA_STATE_KV_KEY, &ins.state);
            }
            st.emit_activation("curiosity", emo_weight.max(0.55), emo_valence, format!("Curiosity dive: {}", exp.source), exp.title.clone()).await;

            let waking_ok = !CuriosityEngine::is_quiet_hours_or_dnd(now_local, &thalamus_snap);
            if !(waking_ok && !st.settings.mock_hardware && learned_action != "rest"
                && (exp.shareability >= 0.72 || emo_weight >= 0.68)
                && insula_snap.social_saturation < 0.74 && !st.is_chat_in_flight())
            {
                return;
            }
            let bg_go = {
                let mut bg = st.basal_ganglia.lock().await;
                let dec = bg.decide_proactive_wake("curiosity_excitement", &next_state, &thalamus_snap, focus_streak_min, Utc::now());
                st.persist_kv_json(BASAL_GANGLIA_KV_KEY, &bg.state);
                *st.current_bg.lock().await = bg.snapshot();
                dec.go
            };
            let story_beats_chat = {
                let scores = st.insula.lock().await.score_actions();
                let q = |k: &str| scores.iter().find(|(a, _)| a == k).map(|(_, v)| *v).unwrap_or(0.0);
                q("post_story") >= q("reach_out")
            };
            if story_beats_chat {
                let _ = st.post_autonomous_story(Some(&exp)).await;
                return;
            }
            if !bg_go {
                return;
            }
            let agent_name = load_agent_identity(&st.db).name;
            let uname = st.settings.effective_user_name();
            let voice_anchor = StyleLearner::live_voice_anchor(&st.db);
            let recent_assistant = StyleLearner::recent_assistant_messages(&st.db, 6);
            let share_prompt = format!(
                "You are {agent_name}. Something from your own browsing caught your eye enough to mention to {uname}.\n{voice_anchor}\n\nItem:\n- Title: {}\n- Source: {}\n- URL: {}\n- Your raw take: {}\n\nDrop a short, natural message into chat in your exact real voice above (same casing, looseness, and cadence). Jump straight into what actually hit you — NO stock intro or book-report framing, no em-dash flourish, no markdown italics. Reply `SILENT` if it feels forced right now.",
                exp.title, exp.source, exp.url.as_deref().unwrap_or("(none)"), exp.reflection,
            );
            let ping_opt = generate_with_agy(&share_prompt, &st.settings, false, Some("low")).await.ok()
                .map(|s| s.trim().trim_matches('"').to_string())
                .filter(|s| s.len() >= 10 && !s.to_ascii_uppercase().starts_with("SILENT") && !InternalMonologue::is_too_repetitive(s, &recent_assistant));
            if let Some(ping_msg) = ping_opt {
                if st.is_shutting_down() {
                    return;
                }
                {
                    let mut ins = st.insula.lock().await;
                    ins.on_proactive_ping(Utc::now());
                    st.persist_kv_json(INSULA_STATE_KV_KEY, &ins.state);
                }
                let _ = st.db.insert_chat_message("assistant", &ping_msg, Some(&policy.mode), true);
                if let Some(eid) = exp.id {
                    let _ = st.db.mark_experience_shared(eid);
                }
                let _ = InternalMonologue::log_impulse(
                    &st.db, "impulse", &format!("excitement · salience {:.0}%", emo_weight * 100.0),
                    &format!("Sparked hard on \"{}\" — texted it over proactively.", exp.title),
                    Some("excitement_ping".to_string()), true, Utc::now(),
                );
                st.emit_activation("basal_ganglia", 0.88, 0.72, "Excitement outreach fired", exp.title.clone()).await;
                if crate::actuators::has_iphone_push_channel(&st.settings, &st.db) {
                    let _ = MotorCortex::execute(
                        ActuatorRequest::PushNotify {
                            title: format!("{agent_name} · {}", policy.mode), body: ping_msg, priority: 3,
                            tags: vec!["sparkles".to_string()], reason: format!("curiosity excitement: {}", exp.title),
                        },
                        &st.settings, &st.db,
                    ).await;
                }
            }
        })
    }

    /// Run ambient soundscape FFT off the fast tick without holding `self.soundscape` across `ffmpeg`.
    pub fn spawn_soundscape_sample(self: &Arc<Self>, now_utc: DateTime<Utc>) -> bool {
        if self.is_shutting_down() {
            return false;
        }
        let Some(guard) = AtomicFlagGuard::try_acquire(&self.bg_jobs.soundscape_sample) else {
            return false;
        };
        let st = Arc::clone(self);
        tokio::spawn(async move {
            let _guard = guard;
            let mut work = {
                let ss = st.soundscape.lock().await;
                if !ss.should_auto_sample(now_utc) { return; }
                AmbientSoundscape { state: ss.state.clone() }
            };
            let sample_res = work.sample_once(now_utc).await;
            {
                let mut ss = st.soundscape.lock().await;
                ss.state.last_sample_at = work.state.last_sample_at;
                ss.state.energy_norm = work.state.energy_norm;
                ss.state.band_low = work.state.band_low;
                ss.state.band_mid = work.state.band_mid;
                ss.state.band_high = work.state.band_high;
                ss.state.spectral_flatness = work.state.spectral_flatness;
                ss.state.transient_rate = work.state.transient_rate;
                ss.state.last_error = work.state.last_error;
                if ss.state.enabled { ss.state.texture_cue = work.state.texture_cue; }
                ss.save(&st.db);
            }
            if let Ok(sample) = sample_res {
                if st.is_shutting_down() { return; }
                let valence = if sample.texture_cue.contains("musical") || sample.texture_cue.contains("rain") { 0.30 } else { 0.05 };
                let s_ctx = SensoryContextInput {
                    text: format!("room soundscape {}", sample.texture_cue),
                    location_vibe: Some(sample.texture_cue.clone()),
                    valence, arousal: sample.energy_norm, ..Default::default()
                };
                let s_vec = AssociativeMemory::encode_sensory_context(&s_ctx, Local::now());
                {
                    let mut fab = st.fabric.lock().await;
                    let _ = fab.resonate_and_spread(&s_vec, None, valence as f32, sample.energy_norm as f32, Local::now(), now_utc, st.plasticity_gate.is_locked());
                    fab.save(&st.db);
                }
                st.emit_activation("soundscape", (0.35 + sample.energy_norm * 0.55).clamp(0.35, 0.90), valence, "Room soundscape", sample.texture_cue).await;
            }
        });
        true
    }

    /// Run ambient webcam glance off the fast tick without holding `self.vision` across `ffmpeg`.
    pub fn spawn_vision_glance(self: &Arc<Self>, now_utc: DateTime<Utc>) -> bool {
        if self.is_shutting_down() {
            return false;
        }
        let Some(guard) = AtomicFlagGuard::try_acquire(&self.bg_jobs.vision_glance) else {
            return false;
        };
        let st = Arc::clone(self);
        tokio::spawn(async move {
            let _guard = guard;
            let frame_path = vision_latest_frame_path(&st.settings);
            let (mut work, prev_luma) = {
                let vis = st.vision.lock().await;
                let due = vis.state.enabled && vis.state.interval_sec > 0
                    && vis.state.last_glance_at.map(|t| (now_utc - t).num_seconds() >= vis.state.interval_sec as i64).unwrap_or(true);
                if !due { return; }
                (AmbientVision { state: vis.state.clone() }, vis.state.last_luma.unwrap_or(0.5))
            };
            let glance_res = work.glance_once(&st.db, Some(&frame_path)).await;
            {
                let mut vis = st.vision.lock().await;
                vis.state.last_glance_at = work.state.last_glance_at;
                vis.state.last_luma = work.state.last_luma;
                vis.state.last_warmth = work.state.last_warmth;
                vis.state.last_motion = work.state.last_motion;
                vis.state.last_scene_cue = work.state.last_scene_cue;
                vis.state.last_error = work.state.last_error;
                vis.state.prev_luma_grid = work.state.prev_luma_grid;
                if vis.state.enabled && vis.state.allow_llm_glances {
                    vis.state.last_frame_path = work.state.last_frame_path;
                } else {
                    if let Some(ref p) = work.state.last_frame_path { let _ = std::fs::remove_file(p); }
                    vis.state.last_frame_path = None;
                }
                vis.save(&st.db);
            }
            if let Ok(g) = glance_res {
                let luma_shift = (g.mean_luma - prev_luma).abs();
                if !st.is_shutting_down() && (g.motion_delta >= 0.14 || luma_shift >= 0.15) {
                    st.emit_activation("vision", g.motion_delta.max(luma_shift).clamp(0.35, 0.95), 0.20, "Ambient room glance", g.scene_cue).await;
                }
            }
        });
        true
    }

    pub fn spawn_bluesky_sensory_poll(self: &Arc<Self>) -> bool {
        if self.is_shutting_down() || self.bluesky_signal_in_flight.load(Ordering::SeqCst) {
            return false;
        }
        let st = Arc::clone(self);
        tokio::spawn(async move {
            if !st.is_shutting_down() {
                if let Err(err) = st.poll_bluesky_sensory_signals().await {
                    warn!("Bluesky sensory poll skipped: {err}");
                }
            }
        });
        true
    }

    pub fn spawn_bluesky_world_pulse(self: &Arc<Self>) -> bool {
        self.spawn_cortex_job(&self.bg_jobs.bluesky_pulse, true, |st| async move {
            if let Err(err) = st.run_bluesky_world_pulse().await {
                warn!("Bluesky world pulse skipped: {err}");
            }
        })
    }

    #[allow(clippy::too_many_arguments)]
    pub fn spawn_inner_impulse_eval(
        self: &Arc<Self>,
        now_local: DateTime<Local>,
        hours_since_chat: f64,
        composite: TelemetryTick,
        next_state: StateVector,
        thalamus_snap: ThalamusSnapshot,
        policy: ModulationPolicy,
        insula_snap: InsulaSnapshot,
    ) -> bool {
        self.spawn_cortex_job(&self.bg_jobs.inner_impulse, true, move |st| async move {
            st.execute_inner_impulse(now_local, hours_since_chat, &composite, &next_state, &thalamus_snap, &policy, &insula_snap).await;
        })
    }

    pub(super) fn spawn_proactive_wakes_delivery(
        self: &Arc<Self>,
        due_wakes: Vec<DueProactiveWake>,
        composite: TelemetryTick,
        next_state: StateVector,
        thalamus_snap: ThalamusSnapshot,
        policy: ModulationPolicy,
    ) -> bool {
        if due_wakes.is_empty() {
            return false;
        }
        self.spawn_cortex_job(&self.bg_jobs.proactive_wakes, false, move |st| async move {
            for _ in 0..10 {
                if !st.is_chat_in_flight() { break; }
                if !st.wait_for_chat_idle_step(Duration::from_secs(3)).await { return; }
            }
            if !st.is_shutting_down() {
                st.deliver_due_proactive_wakes(due_wakes, &composite, &next_state, &thalamus_snap, &policy).await;
            }
        })
    }

    /// Run headless sandbox tick commands concurrently off the sensor heartbeat task.
    pub fn spawn_headless_sandbox_ticks(self: &Arc<Self>, ticked_sandboxes: Vec<SandboxAppConfig>, sig_json: String) -> bool {
        if ticked_sandboxes.is_empty() || self.is_shutting_down() {
            return false;
        }
        let Some(guard) = AtomicFlagGuard::try_acquire(&self.bg_jobs.sandbox_ticks) else {
            return false;
        };
        let st = Arc::clone(self);
        tokio::spawn(async move {
            let _guard = guard;
            let mut join_set = tokio::task::JoinSet::new();
            for sb in ticked_sandboxes {
                let Some(tick_cmd) = sb.tick_cmd.as_deref().map(str::trim).filter(|c| !c.is_empty()).map(String::from) else {
                    continue;
                };
                let sb_dir = sb.resolve_dir(&st.settings.sandbox_dir);
                let ui_active = sb_dir.join("state.json").metadata().ok()
                    .and_then(|m| m.modified().ok()).and_then(|t| t.elapsed().ok())
                    .is_some_and(|age| age.as_secs() < 45);
                if !sb_dir.is_dir() || ui_active {
                    continue;
                }
                let (sig, sb_id) = (sig_json.clone(), sb.id.clone());
                join_set.spawn(async move {
                    let mut cmd = tokio::process::Command::new("sh");
                    cmd.arg("-lc").arg(format!("{tick_cmd} \"$SUBCORE_SENSORS_JSON\" 4"))
                        .env("SUBCORE_SENSORS_JSON", &sig).current_dir(&sb_dir).kill_on_drop(true);
                    (sb_id, tokio::time::timeout(Duration::from_secs(5), cmd.output()).await)
                });
            }
            while let Some(joined) = join_set.join_next().await {
                if st.is_shutting_down() { join_set.abort_all(); break; }
                match joined {
                    Ok((sb_id, Ok(Ok(out)))) if out.status.success() => {
                        if let Ok(v) = serde_json::from_slice::<serde_json::Value>(&out.stdout) {
                            if let Some(s) = v.get("telemetry").and_then(|t| serde_json::to_string(t).ok()) {
                                let _ = st.db.set_kv(&format!("sandbox_telemetry_{sb_id}_v1"), &s);
                            }
                        }
                    }
                    Ok((sb_id, Ok(Ok(out)))) => warn!("Sandbox '{sb_id}' tick failed: {}", String::from_utf8_lossy(&out.stderr).trim()),
                    Ok((sb_id, Ok(Err(e)))) => warn!("Sandbox '{sb_id}' tick spawn failed: {e}"),
                    Ok((sb_id, Err(_))) => warn!("Sandbox '{sb_id}' tick timed out"),
                    Err(e) => warn!("Sandbox tick join error: {e}"),
                }
            }
        });
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::AutonomyPermission;

    #[test]
    fn atomic_flag_guard_enforces_single_flight_and_resets_on_unwind() {
        let flag = Arc::new(AtomicBool::new(false));
        let g1 = AtomicFlagGuard::try_acquire(&flag).expect("first acquire");
        assert!(AtomicFlagGuard::try_acquire(&flag).is_none());
        drop(g1);
        assert!(!flag.load(Ordering::SeqCst));
        let fc = Arc::clone(&flag);
        assert!(std::panic::catch_unwind(move || { let _g = AtomicFlagGuard::try_acquire(&fc).unwrap(); panic!("boom"); }).is_err());
        assert!(!flag.load(Ordering::SeqCst), "guard must release on unwind");
    }

    #[tokio::test]
    async fn chat_in_flight_guard_handles_overlapping_turns_and_notifies_when_idle() {
        let (counter, notify) = (Arc::new(AtomicUsize::new(0)), Arc::new(Notify::new()));
        let (tx, mut rx) = broadcast::channel(8);
        let g1 = ChatInFlightGuard::acquire(Arc::clone(&counter), Arc::clone(&notify), tx.clone());
        let g2 = ChatInFlightGuard::acquire(Arc::clone(&counter), Arc::clone(&notify), tx.clone());
        let notified = notify.notified();
        tokio::pin!(notified);
        notified.as_mut().enable();
        drop(g1);
        assert_eq!(counter.load(Ordering::SeqCst), 1);
        assert!(rx.try_recv().is_err());
        drop(g2);
        assert_eq!(counter.load(Ordering::SeqCst), 0);
        tokio::time::timeout(Duration::from_millis(100), notified).await.expect("idle notify should fire");
        assert_eq!(rx.try_recv().unwrap().label, "turn_complete");
    }

    #[tokio::test]
    async fn coordinator_bounds_concurrent_cortex_permits_and_recovers() {
        let coord = BackgroundJobCoordinator::new(2);
        let p1 = Arc::clone(&coord.cortex_permits).try_acquire_owned();
        let p2 = Arc::clone(&coord.cortex_permits).try_acquire_owned();
        assert!(p1.is_ok() && p2.is_ok() && Arc::clone(&coord.cortex_permits).try_acquire_owned().is_err());
        drop(p1);
        assert!(Arc::clone(&coord.cortex_permits).try_acquire_owned().is_ok());
    }

    #[tokio::test]
    async fn build_self_model_does_not_block_when_bluesky_or_monologue_is_busy() {
        let tmp = std::env::temp_dir().join(format!("subcore_concurrent_test_{}_{}", std::process::id(), Utc::now().timestamp_nanos_opt().unwrap_or(0)));
        let _ = std::fs::create_dir_all(&tmp);
        let mut settings = crate::config::Settings::default();
        settings.db_path = tmp.join("test.db");
        settings.config_path = tmp.join("subcore.config.json");
        settings.dreams_path = tmp.join("dreams.md");
        settings.inner_notebook_path = tmp.join("notebook.md");
        settings.sandbox_dir = tmp.join("sandbox");
        settings.gallery_dir = tmp.join("gallery");
        settings.mock_hardware = false;
        settings.bsky_enabled = true;
        settings.bsky_handle = Some("tester.bsky.social".to_string());
        settings.bsky_app_password = Some("test-app-password".to_string());
        settings.connections.bluesky.enabled = true;
        settings.connections.bluesky.permission = AutonomyPermission::ReadOnly;

        let state = Arc::new(AppState::new(settings).expect("init test AppState"));
        let _bsky_hold = state.bluesky.lock().await;
        let _mono_hold = AtomicFlagGuard::try_acquire(&state.bg_jobs.monologue).unwrap();
        tokio::time::timeout(Duration::from_millis(500), state.build_self_model(None, None))
            .await
            .expect("build_self_model must never block behind active Bluesky or monologue jobs");
        assert!(state.trigger_monologue_thought_with_mode(false).await.is_err());
        let _ = std::fs::remove_dir_all(&tmp);
    }
}
