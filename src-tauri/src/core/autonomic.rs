use std::collections::BTreeMap;

use chrono::{DateTime, Local, Timelike, Utc};
use serde::{Deserialize, Serialize};

use crate::core::substrate::policy::ActionValueField;
use crate::db::EpisodicDb;

pub const AUTONOMIC_STATE_KV_KEY: &str = "autonomic_motor_v1";
pub const AUTONOMIC_FEATURE_DIM: usize = 8;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PendingReflexCheck {
    pub action: String,
    pub features: Vec<f64>,
    pub applied_brightness: Option<i32>,
    pub applied_color_temp: Option<i32>,
    pub applied_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AutonomicState {
    #[serde(default)]
    pub enabled: bool,
    pub policy: ActionValueField,
    pub reflexes_fired_total: u64,
    pub overrides_learned: u64,
    pub confirmations_learned: u64,
    pub last_reflex_at: Option<DateTime<Utc>>,
    pub last_reflex_summary: Option<String>,
    pub pending_check: Option<PendingReflexCheck>,
}

impl Default for AutonomicState {
    fn default() -> Self {
        // Feature vector:
        // [1.0, daylight_norm, user_strain, music_playing, room_luma, is_evening, is_focus, lights_on]
        let mut policy = ActionValueField::new(AUTONOMIC_FEATURE_DIM, 0.09);
        // Gentle biological priors: quiet hold is the default; dusk/strain/evening music lean warm
        policy.ensure_arm(
            "ambient_hold",
            Some(vec![0.32, 0.15, -0.10, 0.0, 0.10, -0.05, 0.05, 0.0]),
        );
        policy.ensure_arm(
            "warm_dusk_lights",
            Some(vec![-0.25, -0.40, 0.30, 0.10, -0.25, 0.50, -0.10, 0.45]),
        );
        policy.ensure_arm(
            "focus_crisp_lights",
            Some(vec![-0.30, 0.35, -0.15, 0.0, 0.10, -0.35, 0.55, 0.40]),
        );
        policy.ensure_arm(
            "music_ambient_glow",
            Some(vec![-0.28, -0.15, 0.05, 0.60, -0.15, 0.25, -0.10, 0.40]),
        );
        Self {
            enabled: false, // Opt-in toggle so user controls autonomous physical room control
            policy,
            reflexes_fired_total: 0,
            overrides_learned: 0,
            confirmations_learned: 0,
            last_reflex_at: None,
            last_reflex_summary: None,
            pending_check: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AutonomicSnapshot {
    pub enabled: bool,
    pub reflexes_fired_total: u64,
    pub overrides_learned: u64,
    pub confirmations_learned: u64,
    pub policy_updates: u64,
    pub last_reflex_at: Option<DateTime<Utc>>,
    pub last_reflex_summary: Option<String>,
    pub arm_scores: BTreeMap<String, f64>,
}

#[derive(Debug, Clone)]
pub struct AutonomicContext {
    pub solar_elevation_deg: f64,
    pub user_strain: f64,
    pub music_playing: bool,
    pub room_luma: f64,
    pub is_focus: bool,
    pub lights_on: bool,
    pub current_brightness: Option<i32>,
    pub current_color_temp: Option<i32>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AutonomicCommand {
    Hold,
    AdjustLights {
        action: String,
        brightness: i32,
        color_temp: i32,
        reason: String,
    },
}

/// **0-Token Unconscious Autonomic Motor Cortex**.
///
/// Runs continuously in the background without waking any LLM:
/// - Evaluates real-time embodied signals (solar elevation, room brightness, music playback,
///   user strain, focus state, current lights) through our general `substrate::policy::ActionValueField`.
/// - Executes subtle physical room habits (warm dusk softening, daytime focus clarity,
///   music ambient glow) ONLY when `enabled` and room lights are already on (never blinds you in sleep).
/// - **Embodied Override Learning:** Watches whether you keep or manually override a light
///   adjustment over the next 20 minutes—directly reinforcing or inhibiting that reflex online!
pub struct AutonomicMotorCortex {
    pub state: AutonomicState,
}

impl AutonomicMotorCortex {
    pub fn new(db: &EpisodicDb) -> Self {
        let state = db
            .get_kv(AUTONOMIC_STATE_KV_KEY)
            .ok()
            .flatten()
            .and_then(|raw| serde_json::from_str::<AutonomicState>(&raw).ok())
            .unwrap_or_default();
        Self { state }
    }

    pub fn save(&self, db: &EpisodicDb) {
        if let Ok(json) = serde_json::to_string(&self.state) {
            let _ = db.set_kv(AUTONOMIC_STATE_KV_KEY, &json);
        }
    }

    pub fn set_enabled(&mut self, enabled: bool, db: &EpisodicDb) {
        self.state.enabled = enabled;
        self.save(db);
    }

    pub fn encode_features(ctx: &AutonomicContext) -> [f64; AUTONOMIC_FEATURE_DIM] {
        let hour = Local::now().hour();
        let is_evening = if hour >= 18 || hour < 5 { 1.0 } else { 0.0 };
        let daylight = ((ctx.solar_elevation_deg + 10.0) / 70.0).clamp(0.0, 1.0);
        [
            1.0,
            daylight,
            ctx.user_strain.clamp(0.0, 1.0),
            if ctx.music_playing { 1.0 } else { 0.0 },
            ctx.room_luma.clamp(0.0, 1.0),
            is_evening,
            if ctx.is_focus { 1.0 } else { 0.0 },
            if ctx.lights_on { 1.0 } else { 0.0 },
        ]
    }

    /// Check whether the user manually overrode (negative reward) or kept (positive reward)
    /// the last autonomic room adjustment.
    pub fn observe_environment_feedback(
        &mut self,
        ctx: &AutonomicContext,
        plasticity_locked: bool,
        now_utc: DateTime<Utc>,
    ) -> Option<String> {
        let pending = self.state.pending_check.clone()?;
        let elapsed_min = (now_utc - pending.applied_at).num_minutes();
        if elapsed_min < 2 {
            return None; // Give physical bulbs a couple minutes to settle
        }

        // Detect manual override: user turned lights off or moved brightness/temp significantly
        let temp_changed = match (pending.applied_color_temp, ctx.current_color_temp) {
            (Some(target), Some(actual)) => (target - actual).abs() >= 350,
            _ => false,
        };
        let bright_changed = match (pending.applied_brightness, ctx.current_brightness) {
            (Some(target), Some(actual)) => (target - actual).abs() >= 30,
            _ => false,
        };
        let turned_off = !ctx.lights_on && pending.applied_brightness.unwrap_or(0) > 0;

        if temp_changed || bright_changed || turned_off {
            self.state
                .policy
                .observe_outcome(&pending.action, &pending.features, -0.75, plasticity_locked);
            self.state.overrides_learned += 1;
            self.state.pending_check = None;
            return Some(format!(
                "autonomic learned override on `{}` (user adjusted room manually)",
                pending.action
            ));
        }

        // Kept comfortably for >= 18 minutes -> subtle positive reinforcement!
        if elapsed_min >= 18 {
            self.state
                .policy
                .observe_outcome(&pending.action, &pending.features, 0.50, plasticity_locked);
            self.state.confirmations_learned += 1;
            self.state.pending_check = None;
            return Some(format!(
                "autonomic reinforced `{}` (held naturally for {elapsed_min}m)",
                pending.action
            ));
        }
        None
    }

    /// Evaluate one 0-token autonomic motor tick.
    pub fn step(
        &mut self,
        ctx: &AutonomicContext,
        plasticity_locked: bool,
        now_utc: DateTime<Utc>,
    ) -> AutonomicCommand {
        let _ = self.observe_environment_feedback(ctx, plasticity_locked, now_utc);
        if !self.state.enabled || !ctx.lights_on {
            return AutonomicCommand::Hold;
        }
        // Keep physical room shifts gentle & unhurried (at most once every 25 minutes)
        if let Some(prev) = self.state.last_reflex_at {
            if (now_utc - prev).num_minutes() < 25 {
                return AutonomicCommand::Hold;
            }
        }

        let x = Self::encode_features(ctx);
        let ranked = self.state.policy.score_all(&x, &BTreeMap::new());
        let Some((best_arm, best_score)) = ranked.first() else {
            return AutonomicCommand::Hold;
        };
        if best_arm == "ambient_hold" || *best_score < 0.35 {
            return AutonomicCommand::Hold;
        }

        let (brightness, color_temp, reason) = match best_arm.as_str() {
            "warm_dusk_lights" => (
                125,
                2700,
                "unconscious dusk/unwind softening (warm 2700K)".to_string(),
            ),
            "focus_crisp_lights" => (
                195,
                4300,
                "unconscious daytime focus clarity (crisp 4300K)".to_string(),
            ),
            "music_ambient_glow" => (
                105,
                2500,
                "unconscious evening music ambient glow (2500K)".to_string(),
            ),
            _ => return AutonomicCommand::Hold,
        };

        // Skip if lights are already very close to target
        if let (Some(cur_b), Some(cur_t)) = (ctx.current_brightness, ctx.current_color_temp) {
            if (cur_b - brightness).abs() < 20 && (cur_t - color_temp).abs() < 250 {
                return AutonomicCommand::Hold;
            }
        }

        self.state.reflexes_fired_total += 1;
        self.state.last_reflex_at = Some(now_utc);
        self.state.last_reflex_summary = Some(reason.clone());
        self.state.pending_check = Some(PendingReflexCheck {
            action: best_arm.clone(),
            features: x.to_vec(),
            applied_brightness: Some(brightness),
            applied_color_temp: Some(color_temp),
            applied_at: now_utc,
        });

        AutonomicCommand::AdjustLights {
            action: best_arm.clone(),
            brightness,
            color_temp,
            reason,
        }
    }

    pub fn snapshot(&self, ctx: Option<&AutonomicContext>) -> AutonomicSnapshot {
        let arm_scores: BTreeMap<String, f64> = if let Some(c) = ctx {
            let x = Self::encode_features(c);
            self.state
                .policy
                .score_all(&x, &BTreeMap::new())
                .into_iter()
                .map(|(k, v)| (k, (v * 1000.0).round() / 1000.0))
                .collect()
        } else {
            BTreeMap::new()
        };
        AutonomicSnapshot {
            enabled: self.state.enabled,
            reflexes_fired_total: self.state.reflexes_fired_total,
            overrides_learned: self.state.overrides_learned,
            confirmations_learned: self.state.confirmations_learned,
            policy_updates: self.state.policy.updates_total,
            last_reflex_at: self.state.last_reflex_at,
            last_reflex_summary: self.state.last_reflex_summary.clone(),
            arm_scores,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Duration;

    #[test]
    fn autonomic_motor_learns_from_manual_user_overrides() {
        let path = std::env::temp_dir().join(format!(
            "subcore_auto_{}.db",
            Utc::now().timestamp_nanos_opt().unwrap_or(0)
        ));
        let db = EpisodicDb::open(&path).unwrap();
        let mut motor = AutonomicMotorCortex::new(&db);
        motor.set_enabled(true, &db);

        let t0 = Utc::now();
        let music_ctx = AutonomicContext {
            solar_elevation_deg: -8.0,
            user_strain: 0.30,
            music_playing: true,
            room_luma: 0.35,
            is_focus: false,
            lights_on: true,
            current_brightness: Some(220),
            current_color_temp: Some(5000),
        };
        let cmd = motor.step(&music_ctx, false, t0);
        assert!(matches!(cmd, AutonomicCommand::AdjustLights { .. }));

        // User manually overrides lights back to bright cool 5 minutes later -> negative learning!
        let override_ctx = AutonomicContext {
            current_brightness: Some(240),
            current_color_temp: Some(5500),
            ..music_ctx.clone()
        };
        let fb = motor.observe_environment_feedback(&override_ctx, false, t0 + Duration::minutes(5));
        assert!(fb.is_some());
        assert_eq!(motor.state.overrides_learned, 1);

        let _ = std::fs::remove_file(path);
    }
}
