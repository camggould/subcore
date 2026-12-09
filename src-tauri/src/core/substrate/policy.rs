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
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ActionValueField {
    pub feature_dim: usize,
    pub weights: BTreeMap<String, Vec<f64>>,
    pub updates_total: u64,
    pub learning_rate: f64,
}

impl ActionValueField {
    pub fn new(feature_dim: usize, learning_rate: f64) -> Self {
        Self {
            feature_dim,
            weights: BTreeMap::new(),
            updates_total: 0,
            learning_rate: learning_rate.clamp(0.005, 0.5),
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

    /// Online semi-gradient TD / linear reward update for `arm` in state `s`.
    pub fn observe_outcome(&mut self, arm: &str, s: &[f64], reward: f64, plasticity_locked: bool) {
        if plasticity_locked || s.len() != self.feature_dim {
            return;
        }
        self.ensure_arm(arm, None);
        let pred = self.score_arm(arm, s);
        let err = reward.clamp(-1.0, 1.0) - pred;
        let lr = self.learning_rate;
        if let Some(w) = self.weights.get_mut(arm) {
            for (wi, si) in w.iter_mut().zip(s.iter()) {
                *wi = (*wi + lr * err * si).clamp(-2.5, 2.5);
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
}
