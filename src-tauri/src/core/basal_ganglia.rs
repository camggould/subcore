use chrono::{DateTime, Local, Timelike, Utc};
use serde::{Deserialize, Serialize};

use crate::core::substrate::policy::LinUcbArm;
use crate::core::user_rhythm::AvailabilityPrior;
use crate::schemas::{BasalGangliaSnapshot, StateVector, ThalamusSnapshot};

const D: usize = 8;

/// Feature vector fed into the Basal Ganglia Go/No-Go contextual bandit:
/// `[bias, energy, friction, surprise, is_evening, focus_streak_norm, mins_since_nudge_norm, dnd_active]`
pub type ContextVec = [f64; D];

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BasalGangliaState {
    /// Inverse covariance matrix A^{-1} (D x D, flattened) maintained via Sherman-Morrison updates.
    pub a_inv: Vec<f64>,
    /// Reward-weighted feature sum vector `b` (length D).
    pub b: Vec<f64>,
    /// UCB exploration weight.
    pub alpha: f64,
    /// Minimum UCB score required to issue a "Go" (wake cortex).
    pub go_threshold: f64,
    pub decisions_total: u64,
    pub go_count: u64,
    pub nogo_count: u64,
    pub positive_rewards: u64,
    pub negative_rewards: u64,
    pub last_nudge_at: Option<DateTime<Utc>>,
    pub last_nudge_context: Option<Vec<f64>>,
    pub last_nudge_rewarded: bool,
    pub last_decision_summary: Option<String>,
}

impl Default for BasalGangliaState {
    fn default() -> Self {
        let mut a_inv = vec![0.0; D * D];
        for i in 0..D {
            a_inv[i * D + i] = 1.0; // Identity matrix I_D
        }
        // Gentle sensible priors:
        // +bias, +surprise, +mins_since_nudge, -focus_streak, -dnd_active
        let b = vec![0.25, 0.0, 0.15, 0.25, 0.05, -0.30, 0.35, -0.85];
        Self {
            a_inv,
            b,
            alpha: 0.22,
            go_threshold: 0.10,
            decisions_total: 0,
            go_count: 0,
            nogo_count: 0,
            positive_rewards: 0,
            negative_rewards: 0,
            last_nudge_at: None,
            last_nudge_context: None,
            last_nudge_rewarded: true,
            last_decision_summary: None,
        }
    }
}

#[derive(Debug, Clone)]
pub struct GateDecision {
    pub go: bool,
    pub score: f64,
    pub reason: String,
    pub context: ContextVec,
}

/// Stage 3 Brain Unit: Basal Ganglia (Go / No-Go Action & Interruption Gate)
///
/// Online LinUCB contextual bandit in pure Rust (~100 floats persisted in SQLite).
/// Decides BEFORE waking the LLM whether interrupting the user has positive expected value,
/// learning directly from implicit engagement (replied vs ignored) and explicit feedback.
pub struct BasalGanglia {
    pub state: BasalGangliaState,
}

impl BasalGanglia {
    pub fn new(persisted: Option<BasalGangliaState>) -> Self {
        let mut st = persisted.unwrap_or_default();
        if st.a_inv.len() != D * D || st.b.len() != D {
            st = BasalGangliaState::default();
        }
        Self { state: st }
    }

    pub fn encode_context(
        &self,
        state_vec: &StateVector,
        thalamus: &ThalamusSnapshot,
        focus_streak_min: f64,
        now: DateTime<Utc>,
    ) -> ContextVec {
        let hour = Local::now().hour();
        let is_evening = if hour >= 18 || hour < 5 { 1.0 } else { 0.0 };
        let focus_norm = (focus_streak_min / 60.0).clamp(0.0, 1.5);
        let mins_since_nudge = self
            .state
            .last_nudge_at
            .map(|t| (now - t).num_minutes().max(0) as f64)
            .unwrap_or(180.0);
        let nudge_gap_norm = (mins_since_nudge / 120.0).clamp(0.0, 1.5);
        let dnd_active = thalamus
            .ios_state
            .as_ref()
            .and_then(|ios| ios.focus_mode.as_deref())
            .map(|fm| matches!(fm, "dnd" | "sleep" | "work"))
            .unwrap_or(false);

        [
            1.0,
            state_vec.energy.clamp(0.0, 1.0),
            state_vec.friction.clamp(0.0, 1.0),
            state_vec.surprise.clamp(0.0, 1.0),
            is_evening,
            focus_norm,
            nudge_gap_norm,
            if dnd_active { 1.0 } else { 0.0 },
        ]
    }

    fn as_linucb_arm(&self) -> LinUcbArm {
        LinUcbArm {
            dim: D,
            a_inv: self.state.a_inv.clone(),
            b: self.state.b.clone(),
            alpha: self.state.alpha,
        }
    }

    /// Compute LinUCB upper confidence bound via `substrate::policy::LinUcbArm`.
    pub fn score_context(&self, x: &ContextVec) -> f64 {
        self.as_linucb_arm().score(x)
    }

    /// Evaluate Go / No-Go before waking the cortex for a proactive check-in.
    pub fn decide_proactive_wake(
        &mut self,
        trigger_kind: &str,
        state_vec: &StateVector,
        thalamus: &ThalamusSnapshot,
        focus_streak_min: f64,
        now: DateTime<Utc>,
    ) -> GateDecision {
        self.decide_proactive_wake_with_rhythm(trigger_kind, state_vec, thalamus, focus_streak_min, now, None)
    }

    /// Evaluate Go / No-Go with an optional smooth `AvailabilityPrior` from `UserRhythmModel`.
    ///
    /// Never hard-gates circadian quiet hours: applies `prior.score_bias` smoothly so the LinUCB
    /// bandit can still learn late-night responsiveness (and immediately lifts when live session
    /// presence is active). Only explicit OS Focus (`dnd` / `sleep`) acts as a hard suppressor.
    pub fn decide_proactive_wake_with_rhythm(
        &mut self,
        trigger_kind: &str,
        state_vec: &StateVector,
        thalamus: &ThalamusSnapshot,
        focus_streak_min: f64,
        now: DateTime<Utc>,
        rhythm_prior: Option<&AvailabilityPrior>,
    ) -> GateDecision {
        let ctx = self.encode_context(state_vec, thalamus, focus_streak_min, now);
        let focus_mode = thalamus
            .ios_state
            .as_ref()
            .and_then(|ios| ios.focus_mode.as_deref())
            .map(|s| s.trim().to_ascii_lowercase());
        let sleep_focus = matches!(focus_mode.as_deref(), Some("sleep"));
        let dnd_active = ctx[7] > 0.5 || rhythm_prior.is_some_and(|p| p.focus_blocked);
        let score = self.score_context(&ctx);
        let rhythm_bias = rhythm_prior
            .filter(|p| !p.focus_blocked)
            .map(|p| p.score_bias)
            .unwrap_or(0.0);

        // User-explicit daily schedules respect Sleep Focus; otherwise strong positive boost
        let base_score = match trigger_kind {
            "daily" => score + 0.45,
            "hrv_deviation" => score + 0.20,
            "workout_completed" => score + 0.15,
            _ => score,
        };
        let effective_score = base_score + rhythm_bias;

        let (go, reason) = if sleep_focus {
            (
                false,
                format!("No-Go ({trigger_kind}): iPhone Sleep Focus active (score {effective_score:.2})"),
            )
        } else if dnd_active && trigger_kind != "hrv_deviation" {
            (
                false,
                format!("No-Go ({trigger_kind}): iPhone Focus/DND active (score {effective_score:.2})"),
            )
        } else if effective_score >= self.state.go_threshold {
            (
                true,
                format!(
                    "Go ({trigger_kind}): expected value {effective_score:.2} >= {:.2} (rhythm bias {rhythm_bias:+.2})",
                    self.state.go_threshold
                ),
            )
        } else {
            (
                false,
                format!(
                    "No-Go ({trigger_kind}): expected value {effective_score:.2} < {:.2} (rhythm bias {rhythm_bias:+.2})",
                    self.state.go_threshold
                ),
            )
        };

        self.state.decisions_total += 1;
        if go {
            self.state.go_count += 1;
            self.state.last_nudge_at = Some(now);
            self.state.last_nudge_context = Some(ctx.to_vec());
            self.state.last_nudge_rewarded = false;
        } else {
            self.state.nogo_count += 1;
        }
        self.state.last_decision_summary = Some(reason.clone());

        GateDecision {
            go,
            score: effective_score,
            reason,
            context: ctx,
        }
    }

    /// Online Sherman-Morrison rank-1 update:
    /// `A_inv <- A_inv - (A_inv x x^T A_inv) / (1 + x^T A_inv x)`
    /// `b     <- b + reward * x`
    pub fn record_reward(
        &mut self,
        context_opt: Option<&ContextVec>,
        reward: f64,
        plasticity_locked: bool,
    ) -> bool {
        if plasticity_locked {
            return false;
        }
        let x: ContextVec = if let Some(c) = context_opt {
            *c
        } else if let Some(last) = &self.state.last_nudge_context {
            if last.len() == D {
                let mut arr = [0.0; D];
                arr.copy_from_slice(last);
                arr
            } else {
                return false;
            }
        } else {
            return false;
        };

        let r = reward.clamp(-1.0, 1.0);
        let mut arm = self.as_linucb_arm();
        arm.update(&x, r, plasticity_locked);
        self.state.a_inv = arm.a_inv;
        self.state.b = arm.b;

        if r >= 0.0 {
            self.state.positive_rewards += 1;
        } else {
            self.state.negative_rewards += 1;
        }
        self.state.last_nudge_rewarded = true;
        true
    }

    /// Implicit reward hook: if a user replies within 25 minutes of a proactive nudge, reward `+0.8`.
    pub fn observe_user_engagement(&mut self, now: DateTime<Utc>, plasticity_locked: bool) -> bool {
        if self.state.last_nudge_rewarded {
            return false;
        }
        let Some(ts) = self.state.last_nudge_at else {
            return false;
        };
        if (now - ts).num_minutes().abs() <= 25 {
            return self.record_reward(None, 0.8, plasticity_locked);
        }
        false
    }

    /// Implicit penalty hook: if a proactive nudge went completely ignored for >45 minutes, apply `-0.4`.
    pub fn penalize_ignored_nudge_if_stale(
        &mut self,
        now: DateTime<Utc>,
        plasticity_locked: bool,
    ) -> bool {
        if self.state.last_nudge_rewarded {
            return false;
        }
        let Some(ts) = self.state.last_nudge_at else {
            return false;
        };
        if (now - ts).num_minutes() >= 45 {
            return self.record_reward(None, -0.4, plasticity_locked);
        }
        false
    }

    pub fn snapshot(&self) -> BasalGangliaSnapshot {
        BasalGangliaSnapshot {
            decisions_total: self.state.decisions_total,
            go_count: self.state.go_count,
            nogo_count: self.state.nogo_count,
            positive_rewards: self.state.positive_rewards,
            negative_rewards: self.state.negative_rewards,
            last_decision_summary: self.state.last_decision_summary.clone(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::thalamus::Thalamus;
    use crate::schemas::IosSignalPayload;

    #[test]
    fn bandit_suppresses_during_dnd_and_learns_from_negative_rewards() {
        let mut bg = BasalGanglia::new(None);
        let now = Utc::now();
        let st = StateVector::default();

        // 1. iPhone DND active -> No-Go on routine_shift
        let mut th = Thalamus::new(None, None, None);
        let snap_dnd = th.ingest_ios(&IosSignalPayload {
            event_type: "focus_change".to_string(),
            focus_mode: Some("dnd".to_string()),
            ..Default::default()
        });
        let dec = bg.decide_proactive_wake("routine_shift", &st, &snap_dnd, 10.0, now);
        assert!(!dec.go, "DND should suppress non-critical routine_shift wake");

        // 2. Repeated negative rewards on a specific context drive score down to No-Go
        let snap_open = th.ingest_ios(&IosSignalPayload {
            event_type: "focus_change".to_string(),
            focus_mode: Some("none".to_string()),
            ..Default::default()
        });
        let ctx = bg.encode_context(&st, &snap_open, 55.0, now);
        let before = bg.score_context(&ctx);
        for _ in 0..6 {
            bg.record_reward(Some(&ctx), -1.0, false);
        }
        let after = bg.score_context(&ctx);
        assert!(after < before, "negative rewards should lower expected value ({before} -> {after})");
        let dec2 = bg.decide_proactive_wake("focus_strain", &st, &snap_open, 55.0, now);
        assert!(!dec2.go, "repeated negative feedback should learn No-Go");
    }

    #[test]
    fn plasticity_lock_prevents_bandit_weight_updates() {
        let mut bg = BasalGanglia::new(None);
        let b_before = bg.state.b.clone();
        let ctx = [1.0, 0.5, 0.5, 0.5, 0.0, 0.5, 1.0, 0.0];
        let updated = bg.record_reward(Some(&ctx), -1.0, true);
        assert!(!updated);
        assert_eq!(bg.state.b, b_before);
    }

    #[test]
    fn rhythm_prior_guides_3am_smoothly_and_lets_bandit_learn_late_nights() {
        use crate::core::user_rhythm::{LocalHourSample, UserRhythmModel};
        use chrono::NaiveDate;

        let mut samples = Vec::new();
        let base = NaiveDate::from_ymd_opt(2026, 12, 1).unwrap();
        for d in 0..6 {
            for &h in &[9, 12, 15, 18, 21] {
                samples.push(LocalHourSample {
                    local_date: base + chrono::Duration::days(d),
                    hour: h,
                    is_weekend: false,
                    age_days: 2.0,
                });
            }
        }
        let rhythm = UserRhythmModel::from_hour_samples(&samples);
        let asleep_3am = rhythm.availability_prior_at(3, false, None, Some(300.0));
        let awake_3am = rhythm.availability_prior_at(3, false, None, Some(8.0));

        let mut bg_asleep = BasalGanglia::new(None);
        // Set a recent nudge gap so the baseline sits near threshold and the prior actually steers Go/No-Go.
        let now = Utc::now();
        bg_asleep.state.last_nudge_at = Some(now - chrono::Duration::minutes(20));
        let mut bg_awake = BasalGanglia::new(Some(bg_asleep.state.clone()));

        let st = StateVector::default();
        let mut th = Thalamus::new(None, None, None);
        let snap = th.ingest_ios(&IosSignalPayload {
            event_type: "focus_change".to_string(),
            focus_mode: Some("none".to_string()),
            ..Default::default()
        });

        let dec_asleep = bg_asleep.decide_proactive_wake_with_rhythm("social_rhythm", &st, &snap, 55.0, now, Some(&asleep_3am));
        let dec_awake = bg_awake.decide_proactive_wake_with_rhythm("social_rhythm", &st, &snap, 55.0, now, Some(&awake_3am));
        assert!(
            dec_awake.score > dec_asleep.score + 0.30,
            "live late-night presence should lift score smoothly ({} vs {})",
            dec_awake.score,
            dec_asleep.score
        );
        assert!(dec_awake.go, "active 3am late-night session should be Go: {}", dec_awake.reason);

        // Even without live presence, repeated positive late-night rewards teach the bandit to Go at 3am.
        let mut bg_learn = BasalGanglia::new(Some(bg_asleep.state.clone()));
        bg_learn.state.last_nudge_at = Some(now - chrono::Duration::minutes(20));
        let ctx = bg_learn.encode_context(&st, &snap, 55.0, now);
        for _ in 0..6 {
            bg_learn.record_reward(Some(&ctx), 1.0, false);
        }
        let dec_learned = bg_learn.decide_proactive_wake_with_rhythm("social_rhythm", &st, &snap, 55.0, now, Some(&asleep_3am));
        assert!(
            dec_learned.go && dec_learned.score > dec_asleep.score,
            "bandit should overcome 3am quiet prior after positive late-night rewards: {}",
            dec_learned.reason
        );
    }
}
