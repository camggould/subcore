use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::schemas::{LocusCoeruleusSnapshot, StateVector, ThalamusSnapshot};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ComputeTier {
    Tier0Reflex,
    Tier1Subcortical,
    Tier2LightCortex,
    Tier3FullCortex,
}

impl ComputeTier {
    pub fn as_str(&self) -> &'static str {
        match self {
            ComputeTier::Tier0Reflex => "tier0_reflex",
            ComputeTier::Tier1Subcortical => "tier1_subcortical",
            ComputeTier::Tier2LightCortex => "tier2_light_cortex",
            ComputeTier::Tier3FullCortex => "tier3_full_cortex",
        }
    }

    pub fn agy_effort(&self) -> Option<&'static str> {
        match self {
            ComputeTier::Tier0Reflex | ComputeTier::Tier1Subcortical => None,
            ComputeTier::Tier2LightCortex => Some("low"),
            ComputeTier::Tier3FullCortex => Some("medium"),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LocusCoeruleusState {
    /// Continuous-time LIF membrane potential [0.0..1.0].
    pub arousal: f64,
    pub tau_decay_sec: f64,
    pub spike_threshold: f64,
    pub last_updated: DateTime<Utc>,
    pub spikes_24h: u64,
    pub last_spike_reason: Option<String>,
}

impl Default for LocusCoeruleusState {
    fn default() -> Self {
        Self {
            arousal: 0.20,
            tau_decay_sec: 900.0, // 15-minute natural decay time constant
            spike_threshold: 0.72,
            last_updated: Utc::now(),
            spikes_24h: 0,
            last_spike_reason: None,
        }
    }
}

/// Stage 2 Brain Unit: Locus Coeruleus (Neuromodulatory Arousal & Compute Tier Router)
///
/// Models a Leaky Integrate-and-Fire (LIF) arousal accumulator that integrates Thalamus
/// prediction-error spikes and physiological strain, dynamically routing events across
/// 4 power tiers (0-token Reflex -> Subcortical -> Light Cortex -> Full Cortex) and scaling
/// sensor polling cadence during idle vs. high-arousal transitions.
pub struct LocusCoeruleus {
    pub state: LocusCoeruleusState,
}

impl LocusCoeruleus {
    pub fn new(persisted: Option<LocusCoeruleusState>) -> Self {
        Self {
            state: persisted.unwrap_or_default(),
        }
    }

    /// Integrate a fresh Thalamus + StateVector tick into the LIF neuron.
    /// Returns `(spiked, snapshot)`.
    pub fn integrate(
        &mut self,
        state_vec: &StateVector,
        thalamus: &ThalamusSnapshot,
        mac_idle_sec: Option<f64>,
        now: DateTime<Utc>,
    ) -> (bool, LocusCoeruleusSnapshot) {
        let dt_sec = (now - self.state.last_updated).num_seconds().max(1) as f64;
        // 1. Exponential leak toward resting potential (0.12)
        let resting = 0.12;
        let decay = (-dt_sec / self.state.tau_decay_sec.max(60.0)).exp();
        let leaked = resting + (self.state.arousal - resting) * decay;

        // 2. Drive from Thalamus top salience + strain + surprise
        let max_z = thalamus
            .top_salience
            .first()
            .map(|d| d.z_score.abs())
            .unwrap_or(0.0);
        let salience_drive = (max_z / 4.5).clamp(0.0, 0.55);
        let strain_drive = (thalamus.fused_strain * 0.25 + state_vec.surprise * 0.20).clamp(0.0, 0.35);

        // Dampen drive if Mac is deeply idle (>5 min) and phone isn't actively transitioning
        let idle_damp = if mac_idle_sec.unwrap_or(0.0) >= 300.0 && max_z < 1.5 {
            0.55
        } else {
            1.0
        };

        let mut next_v = (leaked + (salience_drive + strain_drive) * 0.45 * idle_damp).clamp(0.05, 1.0);
        let mut spiked = false;

        if next_v >= self.state.spike_threshold {
            spiked = true;
            self.state.spikes_24h += 1;
            self.state.last_spike_reason = thalamus
                .top_salience
                .first()
                .map(|d| format!("{} ({:+.1}σ)", d.label, d.z_score))
                .or_else(|| Some(format!("strain={:.2}", thalamus.fused_strain)));
            // Soft post-spike reset (refractory dip) so it doesn't fire every tick
            next_v = 0.48;
        }

        self.state.arousal = (next_v * 1000.0).round() / 1000.0;
        self.state.last_updated = now;
        (spiked, self.snapshot(mac_idle_sec))
    }

    /// Route a user message or anomaly event to the lowest-power ComputeTier sufficient to handle it.
    pub fn route_user_query(&self, user_text: &str, policy_effort: &str) -> ComputeTier {
        let lower = user_text.trim().to_ascii_lowercase();
        let word_count = lower.split_whitespace().count();

        let needs_tools_or_depth = [
            "coros", "workout", "split", "marathon", "plan", "schedule", "analyze", "compare",
            "why", "pattern", "week", "trend", "budget", "movie",
        ]
        .iter()
        .any(|kw| lower.contains(kw))
            || word_count > 24
            || policy_effort == "medium"
            || policy_effort == "high"
            || self.state.arousal >= 0.62;

        if needs_tools_or_depth {
            ComputeTier::Tier3FullCortex
        } else {
            ComputeTier::Tier2LightCortex
        }
    }

    /// Route an ambient/proactive wake trigger before waking `agy`.
    pub fn route_proactive_trigger(&self, event_type: &str, graduated_reflex_available: bool) -> ComputeTier {
        if graduated_reflex_available {
            return ComputeTier::Tier0Reflex;
        }
        match event_type {
            "hrv_deviation" | "workout_completed" | "daily_checkin" | "daily" | "social_rhythm" => {
                ComputeTier::Tier2LightCortex
            }
            "focus_strain" | "routine_shift" => {
                if self.state.arousal >= 0.35 {
                    ComputeTier::Tier2LightCortex
                } else {
                    ComputeTier::Tier1Subcortical
                }
            }
            _ => ComputeTier::Tier1Subcortical,
        }
    }

    pub fn active_tier(&self) -> ComputeTier {
        if self.state.arousal >= 0.65 {
            ComputeTier::Tier3FullCortex
        } else if self.state.arousal >= 0.42 {
            ComputeTier::Tier2LightCortex
        } else if self.state.arousal >= 0.22 {
            ComputeTier::Tier1Subcortical
        } else {
            ComputeTier::Tier0Reflex
        }
    }

    pub fn recommended_poll_sec(&self, mac_idle_sec: Option<f64>) -> u64 {
        if self.state.arousal >= 0.58 {
            15
        } else if mac_idle_sec.unwrap_or(0.0) >= 600.0 && self.state.arousal < 0.25 {
            90
        } else {
            30
        }
    }

    pub fn snapshot(&self, mac_idle_sec: Option<f64>) -> LocusCoeruleusSnapshot {
        LocusCoeruleusSnapshot {
            arousal: self.state.arousal,
            active_tier: self.active_tier().as_str().to_string(),
            recommended_poll_sec: self.recommended_poll_sec(mac_idle_sec),
            spikes_24h: self.state.spikes_24h,
            last_spike_reason: self.state.last_spike_reason.clone(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::thalamus::Thalamus;
    use crate::schemas::{IosSignalPayload, SalienceDelta};
    use chrono::Duration;

    #[test]
    fn lif_integrates_salience_spikes_and_decays_during_quiet() {
        let mut lc = LocusCoeruleus::new(None);
        let t0 = Utc::now();
        let mut st = StateVector::default();
        st.energy = 0.35;
        st.friction = 0.80;
        st.surprise = 0.70;

        let th = Thalamus::new(None, None, None);
        let mut snap = th.snapshot(t0);
        snap.fused_strain = 0.78;
        snap.top_salience = vec![SalienceDelta {
            channel: "hrv".to_string(),
            label: "HRV".to_string(),
            z_score: -3.2,
            direction: "down".to_string(),
            detail: "HRV drop".to_string(),
        }];

        let mut spiked_once = false;
        for step in 1..=5 {
            let (spiked, _) = lc.integrate(&st, &snap, Some(5.0), t0 + Duration::seconds(30 * step));
            if spiked {
                spiked_once = true;
            }
        }
        assert!(spiked_once, "sustained high salience + strain should fire LIF spike");
        assert!(lc.state.spikes_24h >= 1);

        // 45 minutes of quiet idle should decay arousal back near resting and slow polling
        let quiet_snap = Thalamus::new(None, None, None).snapshot(t0 + Duration::minutes(45));
        let quiet_st = StateVector::default();
        let (_, quiet_lc) = lc.integrate(&quiet_st, &quiet_snap, Some(900.0), t0 + Duration::minutes(45));
        assert!(quiet_lc.arousal < 0.30);
        assert_eq!(quiet_lc.recommended_poll_sec, 90);
    }

    #[test]
    fn router_distinguishes_light_vs_full_cortex_and_graduated_reflex() {
        let lc = LocusCoeruleus::new(None);
        assert_eq!(
            lc.route_proactive_trigger("arriving_home", true),
            ComputeTier::Tier0Reflex
        );
        assert_eq!(
            lc.route_user_query("hey how's it going", "low"),
            ComputeTier::Tier2LightCortex
        );
        assert_eq!(
            lc.route_user_query("analyze my coros tempo splits from last week", "low"),
            ComputeTier::Tier3FullCortex
        );
        let _ = IosSignalPayload::default();
    }
}
