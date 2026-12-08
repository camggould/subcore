use serde::{Deserialize, Serialize};

use crate::schemas::{StateVector, TelemetryTick, ThalamusSnapshot, VibeScore};

/// 8-dimensional normalized sensory + behavioral vector used by the online Vibe Learner:
/// `[energy, friction, surprise, familiarity, hrv_strain, flow_signal, stress_norm, is_daytime]`
pub const VIBE_DIM: usize = 8;

pub const VIBE_NAMES: [&str; 5] = [
    "Worn Thin",
    "Locked In",
    "Scattered",
    "Off-Beat",
    "Clear",
];

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VibePrototype {
    pub name: String,
    pub centroid: [f64; VIBE_DIM],
    pub corrections: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VibeLearnerState {
    pub prototypes: Vec<VibePrototype>,
    /// RBF softness temperature (lower = sharper winner separation).
    pub temperature: f64,
    pub total_corrections: u64,
}

impl Default for VibeLearnerState {
    fn default() -> Self {
        // Minimal, grounded Day-1 priors; online LVQ updates pull these directly toward
        // your actual biometric + phone + Mac fingerprints over time.
        // Vector order: [energy, friction, surprise, familiarity, hrv_strain, flow_signal, stress_norm, is_daytime]
        Self {
            prototypes: vec![
                VibePrototype {
                    name: "Worn Thin".to_string(),
                    centroid: [0.30, 0.55, 0.25, 0.65, 0.85, 0.20, 0.55, 0.50],
                    corrections: 0,
                },
                VibePrototype {
                    name: "Locked In".to_string(),
                    centroid: [0.82, 0.18, 0.15, 0.85, 0.08, 0.88, 0.35, 0.90],
                    corrections: 0,
                },
                VibePrototype {
                    name: "Scattered".to_string(),
                    centroid: [0.55, 0.82, 0.45, 0.50, 0.30, 0.15, 0.80, 0.70],
                    corrections: 0,
                },
                VibePrototype {
                    name: "Off-Beat".to_string(),
                    centroid: [0.60, 0.35, 0.85, 0.20, 0.25, 0.35, 0.35, 0.40],
                    corrections: 0,
                },
                VibePrototype {
                    name: "Clear".to_string(),
                    centroid: [0.82, 0.14, 0.14, 0.82, 0.05, 0.12, 0.15, 0.25],
                    corrections: 0,
                },
            ],
            temperature: 0.32,
            total_corrections: 0,
        }
    }
}

/// Online Learning Vector Quantization (LVQ) Vibe Learner.
/// Replaces static hardcoded vibe formulas with learnable personal physiological prototypes.
pub struct VibeLearner {
    pub state: VibeLearnerState,
}

impl VibeLearner {
    pub fn new(persisted: Option<VibeLearnerState>) -> Self {
        let mut st = persisted.unwrap_or_default();
        if st.prototypes.len() != 5 {
            st = VibeLearnerState::default();
        }
        Self { state: st }
    }

    /// Encode live COROS + Mac + iPhone + Solar state into the 8-D feature vector.
    pub fn encode_features(
        state: &StateVector,
        tick: Option<&TelemetryTick>,
        thalamus: Option<&ThalamusSnapshot>,
        hrv_delta_pct: Option<f64>,
        focus_streak_min: f64,
        context_switches_10m: usize,
    ) -> [f64; VIBE_DIM] {
        let stress = tick.and_then(|t| t.stress_score);
        let hr_bpm = tick.and_then(|t| t.hr_bpm);
        let sleep_hours = tick.and_then(|t| t.sleep_hours);
        let recovery = tick.and_then(|t| t.recovery_pct);
        let app = tick
            .and_then(|t| t.mac_app_category.as_deref())
            .unwrap_or("other");
        let ios = thalamus.and_then(|t| t.ios_state.as_ref());
        let solar_phase = thalamus.map(|t| t.solar_phase.as_str()).unwrap_or("midday");
        let is_daytime = if matches!(solar_phase, "morning" | "midday" | "afternoon") {
            1.0
        } else {
            0.0
        };

        // Physiological strain component (HRV dip + short sleep + low recovery)
        let hrv_dip = hrv_delta_pct
            .map(|d| if d < 0.0 { (-d / 25.0).clamp(0.0, 1.0) } else { 0.0 })
            .unwrap_or(0.0);
        let sleep_dip = sleep_hours
            .map(|h| ((7.2 - h) / 2.5).clamp(0.0, 1.0))
            .unwrap_or(0.0);
        let rec_dip = recovery
            .map(|r| ((68.0 - r) / 45.0).clamp(0.0, 1.0))
            .unwrap_or(0.0);
        let hrv_strain = (0.55 * hrv_dip + 0.25 * sleep_dip + 0.20 * rec_dip).clamp(0.0, 1.0);

        // Unified phone-first + watch + Mac flow signal
        let mac_flow = if matches!(app, "coding" | "reading") {
            (0.35 + 0.65 * (focus_streak_min / 25.0).clamp(0.0, 1.0)).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let ios_focus: f64 = match ios.and_then(|i| i.focus_mode.as_deref()) {
            Some("work") | Some("dnd") | Some("deep_work") => 0.65,
            _ => 0.0,
        };
        let ios_work: f64 = match ios.and_then(|i| i.location_context.as_deref()) {
            Some("work") | Some("office") => 0.50,
            _ => 0.0,
        };
        let watch_flow: f64 = if is_daytime > 0.5 && state.energy >= 0.60 && hrv_strain < 0.40 {
            let s_flow: f64 = stress
                .map(|s| if (25.0..=58.0).contains(&s) { 0.50 } else { 0.0 })
                .unwrap_or(0.0);
            let hr_flow: f64 = hr_bpm
                .map(|h| if (60.0..=95.0).contains(&h) { 0.40 } else { 0.0 })
                .unwrap_or(0.0);
            (s_flow + hr_flow).clamp(0.0, 0.85)
        } else {
            0.0
        };
        let switch_penalty = (context_switches_10m as f64 * 0.12).clamp(0.0, 0.55);
        let flow_signal = (mac_flow.max((ios_focus + ios_work).min(1.0)).max(watch_flow)
            - switch_penalty)
            .clamp(0.0, 1.0);

        let stress_norm = stress
            .map(|s| ((s - 15.0) / 70.0).clamp(0.0, 1.0))
            .unwrap_or(0.25);

        [
            state.energy.clamp(0.0, 1.0),
            state.friction.clamp(0.0, 1.0),
            state.surprise.clamp(0.0, 1.0),
            state.familiarity.clamp(0.0, 1.0),
            hrv_strain,
            flow_signal,
            stress_norm,
            is_daytime,
        ]
    }

    /// Score all 5 learned prototypes via RBF kernel similarity, sorted highest first.
    pub fn score(&self, x: &[f64; VIBE_DIM]) -> Vec<VibeScore> {
        let temp = self.state.temperature.max(0.08);
        let raw: Vec<(&str, f64)> = self
            .state
            .prototypes
            .iter()
            .map(|p| {
                let sq_dist: f64 = p
                    .centroid
                    .iter()
                    .zip(x.iter())
                    .map(|(c, xi)| (c - xi).powi(2))
                    .sum();
                let sim = (-sq_dist / temp).exp();
                (p.name.as_str(), sim)
            })
            .collect();

        let total: f64 = raw.iter().map(|(_, v)| *v).sum::<f64>().max(1e-9);
        let mut vibes: Vec<VibeScore> = raw
            .into_iter()
            .map(|(name, v)| VibeScore {
                name: name.to_string(),
                pct: ((v / total) * 100.0).round().clamp(0.0, 100.0) as u8,
            })
            .collect();

        vibes.sort_by(|a, b| b.pct.cmp(&a.pct));
        vibes
    }

    /// Online LVQ adaptation: pulls the user-confirmed vibe prototype toward `x`
    /// and gently repels a wrongly winning rival prototype away from `x`.
    pub fn adapt_to_label(
        &mut self,
        target_vibe: &str,
        x: &[f64; VIBE_DIM],
        plasticity_locked: bool,
    ) -> Result<String, String> {
        let canonical = VIBE_NAMES
            .iter()
            .copied()
            .find(|n| n.eq_ignore_ascii_case(target_vibe.trim()))
            .ok_or_else(|| format!("Unknown vibe label: {target_vibe}"))?;

        if plasticity_locked {
            return Ok(format!(
                "Plasticity is frozen — noted {canonical} without modifying prototypes."
            ));
        }

        let current_top = self
            .score(x)
            .first()
            .map(|v| v.name.clone())
            .unwrap_or_default();

        // Pull target centroid strongly toward observed live state so 1-2 explicit corrections
        // meaningfully shift the personal boundary
        if let Some(target) = self
            .state
            .prototypes
            .iter_mut()
            .find(|p| p.name == canonical)
        {
            let lr = (0.55 / (1.0 + (target.corrections as f64) * 0.12)).max(0.15);
            for i in 0..VIBE_DIM {
                target.centroid[i] =
                    (target.centroid[i] + lr * (x[i] - target.centroid[i])).clamp(0.0, 1.0);
            }
            target.corrections += 1;
        }

        // Repel wrongly predicted top rival away from x so the boundary moves cleanly
        if !current_top.is_empty() && current_top != canonical {
            if let Some(rival) = self
                .state
                .prototypes
                .iter_mut()
                .find(|p| p.name == current_top)
            {
                let repel_lr = 0.25;
                for i in 0..VIBE_DIM {
                    rival.centroid[i] =
                        (rival.centroid[i] - repel_lr * (x[i] - rival.centroid[i])).clamp(0.0, 1.0);
                }
            }
        }

        self.state.total_corrections += 1;
        Ok(format!(
            "Adapted {canonical} prototype to your live signals ({} total corrections).",
            self.state.total_corrections
        ))
    }

    /// Lightweight 0-token detector for explicit natural-language vibe self-reports in chat
    /// (e.g., "actually I'm locked in", "I'm completely cooked/fried", "feeling scattered").
    pub fn detect_self_reported_vibe(user_text: &str) -> Option<&'static str> {
        let lower = user_text.to_ascii_lowercase();
        let is_self_report = lower.contains("i'm ")
            || lower.contains("i am ")
            || lower.contains("im ")
            || lower.contains("feeling ")
            || lower.contains("actually ");
        if !is_self_report {
            return None;
        }
        if lower.contains("locked in") || lower.contains("in the zone") || lower.contains("dialed in")
        {
            Some("Locked In")
        } else if lower.contains("worn thin")
            || lower.contains("cooked")
            || lower.contains("fried")
            || lower.contains("exhausted")
            || lower.contains("wiped out")
            || lower.contains("drained")
        {
            Some("Worn Thin")
        } else if lower.contains("scattered")
            || lower.contains("all over the place")
            || lower.contains("frenzied")
            || lower.contains("distracted")
        {
            Some("Scattered")
        } else if lower.contains("off-beat") || lower.contains("off beat") || lower.contains("weird day")
        {
            Some("Off-Beat")
        } else if lower.contains("feeling clear") || lower.contains("chilling") || lower.contains("feeling chill")
        {
            Some("Clear")
        } else {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lvq_adaptation_learns_user_personal_locked_in_signature() {
        let mut learner = VibeLearner::new(None);
        // Suppose for this user, their personal "Locked In" happens even with low watch stress + evening
        let personal_x = [0.80, 0.15, 0.12, 0.85, 0.05, 0.15, 0.18, 0.0];
        let before = learner.score(&personal_x);
        assert_eq!(before[0].name, "Clear");

        // User corrects it twice ("actually I'm locked in")
        learner.adapt_to_label("Locked In", &personal_x, false).unwrap();
        learner.adapt_to_label("Locked In", &personal_x, false).unwrap();

        let after = learner.score(&personal_x);
        assert_eq!(
            after[0].name, "Locked In",
            "LVQ prototypes should adapt to user's personal signal signature: {:?}",
            after
        );
    }

    #[test]
    fn detects_natural_language_vibe_corrections() {
        assert_eq!(
            VibeLearner::detect_self_reported_vibe("actually I'm super locked in today"),
            Some("Locked In")
        );
        assert_eq!(
            VibeLearner::detect_self_reported_vibe("man I'm totally fried right now"),
            Some("Worn Thin")
        );
        assert_eq!(
            VibeLearner::detect_self_reported_vibe("how's my recovery?"),
            None
        );
    }
}
