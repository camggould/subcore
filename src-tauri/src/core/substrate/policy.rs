use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// General $O(D^2)$ online **LinUCB Contextual Bandit Arm** using Sherman-Morrison inverse updates.
///
/// Maps any $D$-dimensional context vector $\mathbf{x}$ to an expected value plus uncertainty
/// bonus $\theta^\top \mathbf{x} + \alpha \sqrt{\mathbf{x}^\top A^{-1} \mathbf{x}}$, and learns
/// directly from scalar rewards in $[-1, +1]$ without batch retraining.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LinUcbArm {
    pub dim: usize,
    /// Flattened $D \times D$ inverse covariance matrix $A^{-1}$.
    pub a_inv: Vec<f64>,
    /// Reward-weighted context sum $\mathbf{b} \in \mathbb{R}^D$.
    pub b: Vec<f64>,
    /// Exploration bonus weight $\alpha$.
    pub alpha: f64,
}

impl LinUcbArm {
    pub fn new(dim: usize, prior_b: Vec<f64>, alpha: f64) -> Self {
        let mut a_inv = vec![0.0; dim * dim];
        for i in 0..dim {
            a_inv[i * dim + i] = 1.0;
        }
        let b = if prior_b.len() == dim {
            prior_b
        } else {
            vec![0.0; dim]
        };
        Self {
            dim,
            a_inv,
            b,
            alpha,
        }
    }

    pub fn theta(&self) -> Vec<f64> {
        let d = self.dim;
        let mut out = vec![0.0; d];
        for i in 0..d {
            let mut sum = 0.0;
            for j in 0..d {
                sum += self.a_inv[i * d + j] * self.b[j];
            }
            out[i] = sum;
        }
        out
    }

    /// Evaluate upper confidence bound for context vector `x`.
    pub fn score(&self, x: &[f64]) -> f64 {
        let d = self.dim.min(x.len());
        let theta = self.theta();
        let mean: f64 = theta.iter().take(d).zip(x.iter().take(d)).map(|(t, xi)| t * xi).sum();

        let mut quad = 0.0;
        for i in 0..d {
            let mut row_dot = 0.0;
            for j in 0..d {
                row_dot += self.a_inv[i * self.dim + j] * x[j];
            }
            quad += x[i] * row_dot;
        }
        let bonus = self.alpha * quad.max(0.0).sqrt();
        ((mean + bonus) * 1000.0).round() / 1000.0
    }

    /// Online Sherman-Morrison update from `(context, reward)`.
    pub fn update(&mut self, x: &[f64], reward: f64, plasticity_locked: bool) {
        if plasticity_locked || x.len() != self.dim {
            return;
        }
        let d = self.dim;
        let r = reward.clamp(-1.0, 1.0);

        // u = A^{-1} x
        let mut u = vec![0.0; d];
        for i in 0..d {
            let mut sum = 0.0;
            for j in 0..d {
                sum += self.a_inv[i * d + j] * x[j];
            }
            u[i] = sum;
        }
        let denom = 1.0 + x.iter().zip(u.iter()).map(|(xi, ui)| xi * ui).sum::<f64>();
        if denom > 1e-9 {
            for i in 0..d {
                for j in 0..d {
                    self.a_inv[i * d + j] -= (u[i] * u[j]) / denom;
                }
            }
        }
        for i in 0..d {
            self.b[i] += r * x[i];
        }
    }
}

/// General **Dynamic-Arm Action-Value Field** $Q(a \mid \mathbf{s}) = \mathbf{w}_a^\top \mathbf{s}$.
///
/// Unlike hardcoded action enums or fixed threshold rules, *any* capability can register itself
/// as a named arm with an arbitrary weight vector over the organism's shared state vector,
/// compete cleanly under shared energy/cost tradeoffs, and adapt its own reward curve online
/// from lived outcomes.
///
/// Includes two domain-agnostic **anti-averaging / symmetry-breaking** mechanisms (`PRINCIPLES.md` #5):
/// 1. **Surprise-gated plasticity:** Vivid hits/misses (large $|r - \hat{r}|$) bend weights
///    significantly more than bland neutral outcomes, preventing routine noise from erasing
///    developed taste and character.
/// 2. **Soft lateral inhibition (winner-take-most):** When an arm earns a strong positive
///    surprise in state $\mathbf{s}$, rival arms receive a gentle inhibitory nudge in that same
///    context—so identical blank-slate brains naturally diverge into distinct, opinionated
///    behavioral attractors instead of averaging out to lukewarm uniformity.
/// Deterministic sparse nonlinear expansion layer (cerebellar granule-cell / dentate-gyrus
/// random feature conjunctions): projects any raw state vector `x` into `x.len() + hidden_dim`
/// dimensions by appending `hidden_dim` sparse thresholded conjunction detectors
/// `0.65 * tanh(max(0, R * (x - 0.5) - theta))`.
///
/// Each granule cell only fires when its specific random combination of high/low input signals
/// co-occurs above threshold `theta`, allowing `ActionValueField` to learn arbitrary nonlinear
/// signal combinations (conjunctions / XORs across energy, drives, hormones, and circadian state)
/// without hand-coding interaction rules.
pub fn expand_conjunctive_features(raw: &[f64], hidden_dim: usize, seed: u64) -> Vec<f64> {
    let mut out = Vec::with_capacity(raw.len() + hidden_dim);
    out.extend_from_slice(raw);
    if raw.is_empty() || hidden_dim == 0 {
        return out;
    }

    let mut state = seed ^ 0x9E37_79B9_7F4A_7C15;
    let mut next_u64 = || -> u64 {
        state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    };

    // Index 0 is the constant bias term `1.0` when `raw.len() > 1`; sample dynamic signals from `1..raw.len()`
    let start_idx = if raw.len() > 1 { 1 } else { 0 };
    let dynamic_len = raw.len() - start_idx;

    for k in 0..hidden_dim {
        let fan_in = (2 + (k % 2)).min(dynamic_len);
        let thresh = 0.12 + (next_u64() as f64 / u64::MAX as f64) * 0.45;
        let mut acc = 0.0_f64;
        let mut used = [usize::MAX; 3];
        for slot in 0..fan_in {
            let mut idx = start_idx + ((next_u64() as usize) % dynamic_len);
            if dynamic_len >= fan_in {
                for _ in 0..4 {
                    if !used[..slot].contains(&idx) {
                        break;
                    }
                    idx = start_idx + ((idx - start_idx + 1) % dynamic_len);
                }
            }
            used[slot] = idx;
            let sign = if (next_u64() & 1) == 0 { 1.0 } else { -1.0 };
            let mag = 1.0 + (next_u64() as f64 / u64::MAX as f64) * 0.8;
            acc += sign * mag * (raw[idx] - 0.5);
        }
        let firing = (acc - thresh).max(0.0);
        out.push(0.65 * firing.tanh());
    }
    out
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ActionValueField {
    pub feature_dim: usize,
    pub weights: BTreeMap<String, Vec<f64>>,
    pub updates_total: u64,
    pub learning_rate: f64,
    #[serde(default = "default_lateral_inhibition")]
    pub lateral_inhibition: f64,
}

fn default_lateral_inhibition() -> f64 {
    0.18
}

impl ActionValueField {
    pub fn new(feature_dim: usize, learning_rate: f64) -> Self {
        Self {
            feature_dim,
            weights: BTreeMap::new(),
            updates_total: 0,
            learning_rate: learning_rate.clamp(0.005, 0.5),
            lateral_inhibition: default_lateral_inhibition(),
        }
    }

    /// Ensure an arm exists (initializing with `prior` if provided, otherwise neutral zeros).
    pub fn ensure_arm(&mut self, arm: &str, prior: Option<Vec<f64>>) {
        let entry = self.weights.entry(arm.to_string()).or_insert_with(|| {
            prior
                .filter(|p| p.len() == self.feature_dim)
                .unwrap_or_else(|| vec![0.0; self.feature_dim])
        });
        if entry.len() != self.feature_dim {
            *entry = vec![0.0; self.feature_dim];
        }
    }

    /// Score one arm given state features `s`.
    pub fn score_arm(&self, arm: &str, s: &[f64]) -> f64 {
        let Some(w) = self.weights.get(arm) else {
            return 0.0;
        };
        w.iter().zip(s.iter()).map(|(wi, si)| wi * si).sum()
    }

    /// Score all registered arms given state features `s` and optional per-arm metabolic cost/bonus.
    pub fn score_all(&self, s: &[f64], arm_adjustments: &BTreeMap<String, f64>) -> Vec<(String, f64)> {
        let mut out: Vec<(String, f64)> = self
            .weights
            .keys()
            .map(|arm| {
                let raw = self.score_arm(arm, s);
                let adj = arm_adjustments.get(arm).copied().unwrap_or(0.0);
                (arm.clone(), raw + adj)
            })
            .collect();
        out.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
        out
    }

    /// Online surprise-gated TD / linear reward update with soft lateral inhibition.
    ///
    /// - Strong positive/negative surprises bend weights sharply; bland near-zero noise barely
    ///   washes out established character.
    /// - Strong positive outcomes gently inhibit rival arms in the same state $\mathbf{s}$ so
    ///   distinct, opinionated preferences crystallize rather than regressing to the mean.
    pub fn observe_outcome(&mut self, arm: &str, s: &[f64], reward: f64, plasticity_locked: bool) {
        if plasticity_locked || s.len() != self.feature_dim {
            return;
        }
        self.ensure_arm(arm, None);
        let pred = self.score_arm(arm, s);
        let r = reward.clamp(-1.0, 1.0);
        let err = r - pred;

        // Surprise-gated effective learning rate: vivid surprises shape identity; bland noise doesn't erase it.
        let surprise_gain = 0.45 + 1.35 * err.abs().min(1.0);
        let eff_lr = (self.learning_rate * surprise_gain).clamp(0.002, 0.45);

        if let Some(w) = self.weights.get_mut(arm) {
            for (wi, si) in w.iter_mut().zip(s.iter()) {
                *wi = (*wi + eff_lr * err * si).clamp(-2.5, 2.5);
            }
        }

        // Soft lateral inhibition across rival arms when this arm wins positively (symmetry breaking!)
        let inhib = self.lateral_inhibition.clamp(0.0, 0.5);
        if r > 0.25 && err > 0.05 && inhib > 0.0 && self.weights.len() > 1 {
            let rival_step = eff_lr * inhib * err / ((self.weights.len() - 1) as f64).max(1.0);
            for (other_arm, w) in self.weights.iter_mut() {
                if other_arm == arm {
                    continue;
                }
                for (wi, si) in w.iter_mut().zip(s.iter()) {
                    *wi = (*wi - rival_step * si).clamp(-2.5, 2.5);
                }
            }
        }
        self.updates_total += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn linucb_arm_learns_context_from_positive_and_negative_rewards() {
        let mut arm = LinUcbArm::new(4, vec![0.1, 0.0, 0.0, 0.0], 0.15);
        let good_ctx = [1.0, 0.9, 0.1, 0.0];
        let bad_ctx = [1.0, 0.1, 0.9, 1.0];
        for _ in 0..8 {
            arm.update(&good_ctx, 0.9, false);
            arm.update(&bad_ctx, -0.8, false);
        }
        assert!(arm.score(&good_ctx) > arm.score(&bad_ctx) + 0.5);
    }

    #[test]
    fn action_value_field_adapts_dynamic_arms_from_lived_rewards() {
        let mut field = ActionValueField::new(4, 0.10);
        field.ensure_arm("explore", None);
        field.ensure_arm("comfort", None);
        let state = [1.0, 0.7, 0.6, 0.4];
        for _ in 0..10 {
            field.observe_outcome("comfort", &state, 0.85, false);
            field.observe_outcome("explore", &state, -0.35, false);
        }
        let ranked = field.score_all(&state, &BTreeMap::new());
        assert_eq!(ranked[0].0, "comfort");
        assert!(ranked[0].1 > ranked[1].1);
    }

    #[test]
    fn identical_blank_fields_break_symmetry_into_distinct_opinionated_personalities() {
        // Two completely identical neutral blank slates
        let mut maker_mind = ActionValueField::new(4, 0.10);
        let mut wanderer_mind = ActionValueField::new(4, 0.10);
        for arm in ["make", "wander", "rest"] {
            maker_mind.ensure_arm(arm, None);
            wanderer_mind.ensure_arm(arm, None);
        }
        let s = [1.0, 0.8, 0.6, 0.5];

        // Different lived peak experiences -> sharp divergence via surprise gating + lateral inhibition
        for _ in 0..5 {
            maker_mind.observe_outcome("make", &s, 0.90, false);
            wanderer_mind.observe_outcome("wander", &s, 0.90, false);
        }
        // Even after bland neutral noise on rival arms, their core character stays distinct (no gray soup!)
        for _ in 0..3 {
            maker_mind.observe_outcome("rest", &s, 0.05, false);
            wanderer_mind.observe_outcome("rest", &s, 0.05, false);
        }

        let m_rank = maker_mind.score_all(&s, &BTreeMap::new());
        let w_rank = wanderer_mind.score_all(&s, &BTreeMap::new());
        assert_eq!(m_rank[0].0, "make");
        assert_eq!(w_rank[0].0, "wander");
        // Lateral inhibition should also suppress the unchosen rival below zero
        assert!(maker_mind.score_arm("wander", &s) < 0.0);
        assert!(wanderer_mind.score_arm("make", &s) < 0.0);
    }

    #[test]
    fn conjunctive_expansion_learns_nonlinear_signal_combinations() {
        let hidden = 16;
        let dim = 3 + hidden;
        let mut field = ActionValueField::new(dim, 0.18);
        field.ensure_arm("act", None);
        field.ensure_arm("rest", None);

        let samples = [
            ([1.0, 0.9, 0.9], "act"),
            ([1.0, 0.1, 0.1], "act"),
            ([1.0, 0.9, 0.1], "rest"),
            ([1.0, 0.1, 0.9], "rest"),
        ];
        for _ in 0..35 {
            for (raw, target) in &samples {
                let feat = expand_conjunctive_features(raw, hidden, 0x51B_C0DE);
                let other = if *target == "act" { "rest" } else { "act" };
                field.observe_outcome(target, &feat, 0.90, false);
                field.observe_outcome(other, &feat, -0.75, false);
            }
        }
        for (raw, target) in &samples {
            let feat = expand_conjunctive_features(raw, hidden, 0x51B_C0DE);
            let ranked = field.score_all(&feat, &BTreeMap::new());
            assert_eq!(
                ranked[0].0, *target,
                "conjunctive expansion must solve nonlinear pattern for {raw:?}"
            );
        }
    }
}
