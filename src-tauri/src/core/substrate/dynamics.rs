use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

/// General-purpose, domain-agnostic **use-it-or-lose-it plastic capacity**.
///
/// Any capability, skill, or activity can be backed by a `PlasticCapacity`:
/// - Practicing it strengthens `strength` (up to `max_strength`), lowering its metabolic cost
///   proportionally (`base_cost / strength`) as patterns compress and become second nature.
/// - Prolonged neglect past `atrophy_grace_hours` gently decays `strength` back toward a soft
///   floor (`min_strength`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlasticCapacity {
    pub strength: f64,
    pub min_strength: f64,
    pub max_strength: f64,
    pub practice_count: u64,
    pub last_used_at: DateTime<Utc>,
}

impl PlasticCapacity {
    pub fn new(now: DateTime<Utc>) -> Self {
        Self {
            strength: 1.0,
            min_strength: 0.55,
            max_strength: 2.0,
            practice_count: 0,
            last_used_at: now,
        }
    }

    pub fn from_existing(strength: f64, last_used_at: DateTime<Utc>) -> Self {
        Self {
            strength: strength.clamp(0.55, 2.0),
            min_strength: 0.55,
            max_strength: 2.0,
            practice_count: 0,
            last_used_at,
        }
    }

    /// Strengthen this capacity with diminishing returns near `max_strength`.
    pub fn reinforce(&mut self, gain: f64, now: DateTime<Utc>) {
        let headroom = ((self.max_strength - self.strength) / (self.max_strength - self.min_strength))
            .clamp(0.15, 1.0);
        self.strength = (self.strength + gain.max(0.0) * headroom)
            .clamp(self.min_strength, self.max_strength);
        self.practice_count += 1;
        self.last_used_at = now;
    }

    /// Apply gentle neglect atrophy when unused longer than `grace_hours`.
    pub fn atrophy_step(&mut self, now: DateTime<Utc>, dt_hours: f64, grace_hours: f64, rate_per_hr: f64) {
        let idle_hours = ((now - self.last_used_at).num_seconds().max(0) as f64) / 3600.0;
        if idle_hours > grace_hours {
            self.strength = (self.strength - rate_per_hr.max(0.0) * dt_hours.max(0.0))
                .clamp(self.min_strength, self.max_strength);
        }
    }

    /// Metabolic cost scales inversely with practiced strength.
    pub fn effective_cost(&self, base_cost: f64) -> f64 {
        (base_cost / self.strength.clamp(self.min_strength, self.max_strength)).max(0.001)
    }
}

/// General 24-hour circadian Welford signal tracker.
///
/// Learns the expected mean and variance of *any* continuous scalar stream by local hour
/// (biometrics, ambient light, chat cadence, music tempo, future analog sensors) in $O(1)$
/// memory and emits signed prediction-error z-scores.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CircadianSignal {
    pub counts: [u64; 24],
    pub means: [f64; 24],
    pub m2: [f64; 24],
    pub min_std: f64,
}

impl CircadianSignal {
    pub fn new(min_std: f64) -> Self {
        Self {
            counts: [0; 24],
            means: [0.0; 24],
            m2: [0.0; 24],
            min_std: min_std.max(1e-4),
        }
    }

    /// Compute signed prediction-error z-score for `(hour, value)` BEFORE updating the baseline.
    pub fn prediction_error_z(&self, hour: usize, value: f64) -> f64 {
        let h = hour % 24;
        let n = self.counts[h];
        if n < 3 {
            return 0.0;
        }
        let variance = (self.m2[h] / ((n - 1) as f64)).max(0.0);
        let std = variance.sqrt().max(self.min_std);
        (value - self.means[h]) / std
    }

    /// Online Welford update for `(hour, value)`. Respects `plasticity_locked`.
    pub fn observe(&mut self, hour: usize, value: f64, plasticity_locked: bool) -> f64 {
        let z = self.prediction_error_z(hour, value);
        if plasticity_locked || !value.is_finite() {
            return z;
        }
        let h = hour % 24;
        self.counts[h] += 1;
        let n = self.counts[h] as f64;
        let delta = value - self.means[h];
        self.means[h] += delta / n;
        let delta2 = value - self.means[h];
        self.m2[h] += delta * delta2;
        z
    }

    pub fn learned_hours(&self) -> usize {
        self.counts.iter().filter(|&&c| c >= 3).count()
    }
}

/// General continuous-time **Leaky Integrate-and-Fire (LIF) membrane**.
///
/// Integrates arbitrary prediction-error or salience currents over real elapsed time $\Delta t$,
/// leaks exponentially back toward resting potential during quiet, and spikes with a soft
/// refractory reset when crossing threshold.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LifMembrane {
    pub potential: f64,
    pub resting: f64,
    pub tau_decay_sec: f64,
    pub threshold: f64,
    pub refractory_reset: f64,
}

impl LifMembrane {
    pub fn new(resting: f64, tau_decay_sec: f64, threshold: f64, refractory_reset: f64) -> Self {
        Self {
            potential: resting,
            resting,
            tau_decay_sec: tau_decay_sec.max(1.0),
            threshold,
            refractory_reset,
        }
    }

    /// Step the membrane forward by `dt_sec` with incoming `drive`. Returns `true` if spiked.
    pub fn step(&mut self, dt_sec: f64, drive: f64) -> bool {
        let dt = dt_sec.max(0.0);
        let decay = (-dt / self.tau_decay_sec.max(1.0)).exp();
        let leaked = self.resting + (self.potential - self.resting) * decay;
        let next = (leaked + drive).clamp(0.05, 1.0);
        if next >= self.threshold {
            self.potential = self.refractory_reset.clamp(0.05, 1.0);
            true
        } else {
            self.potential = (next * 1000.0).round() / 1000.0;
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Duration;

    #[test]
    fn plastic_capacity_strengthens_with_practice_and_atrophies_with_neglect() {
        let t0 = Utc::now();
        let mut cap = PlasticCapacity::new(t0);
        let c0 = cap.effective_cost(0.10);
        cap.reinforce(0.15, t0);
        cap.reinforce(0.15, t0);
        assert!(cap.strength > 1.15);
        assert!(cap.effective_cost(0.10) < c0);

        let after_strengthen = cap.strength;
        cap.atrophy_step(t0 + Duration::hours(48), 24.0, 18.0, 0.008);
        assert!(cap.strength < after_strengthen);
    }

    #[test]
    fn circadian_signal_detects_prediction_error_and_respects_lock() {
        let mut sig = CircadianSignal::new(2.0);
        for v in [60.0, 62.0, 58.0, 61.0, 59.0] {
            sig.observe(9, v, false);
        }
        let z = sig.observe(9, 85.0, true);
        assert!(z > 5.0, "spike should emit strong positive prediction error");
        assert_eq!(sig.counts[9], 5, "plasticity lock must freeze baseline");
    }

    #[test]
    fn lif_membrane_leaks_and_spikes_cleanly() {
        let mut lif = LifMembrane::new(0.12, 900.0, 0.72, 0.48);
        assert!(!lif.step(60.0, 0.25));
        assert!(lif.step(30.0, 0.45), "strong drive should cross threshold and spike");
        assert!((lif.potential - 0.48).abs() < 1e-6);
        lif.step(1800.0, 0.0);
        assert!(lif.potential < 0.25, "quiet period should leak back toward resting");
    }
}
