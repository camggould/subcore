//! Unified associative vector math, Ebbinghaus retention/spacing, and Rescorla-Wagner conditioning.
//!
//! Shared across both textual traces (`core/amygdala.rs`) and 64-D sensory-context engrams
//! (`core/associative.rs`) so every memory in the organism obeys one biological law of
//! strengthening, comfort/repetition protection, blurring, and associative conditioning.

/// Biological memory half-life in days.
///
/// Mundane one-off noise fades within ~2 days, while both emotionally salient moments AND
/// lovingly repeated familiar rituals endure across weeks and months.
pub fn ebbinghaus_half_life_days(salience_weight: f64, recall_count: u64) -> f64 {
    let w = salience_weight.clamp(0.0, 1.0);
    let repetition_bonus =
        9.5 * ((1 + recall_count) as f64).ln() + 2.5 * (recall_count.min(6) as f64);
    2.0 + 18.0 * w * w + repetition_bonus
}

/// Decayed retention strength after `elapsed_days` without reactivation.
pub fn ebbinghaus_retention(
    current_retention: f64,
    salience_weight: f64,
    recall_count: u64,
    elapsed_days: f64,
) -> f64 {
    if elapsed_days <= 0.0 {
        return current_retention.clamp(0.0, 1.0);
    }
    let hl = ebbinghaus_half_life_days(salience_weight, recall_count).max(0.5);
    let factor = (0.5_f64).powf(elapsed_days / hl);
    (current_retention * factor).clamp(0.0, 1.0)
}

/// Single Rescorla-Wagner associative conditioning step:
/// $\Delta V = \alpha \cdot (\lambda - V)$.
pub fn rescorla_wagner_step(current: f64, target: f64, alpha: f64, min: f64, max: f64) -> f64 {
    let next = current + alpha.clamp(0.0, 1.0) * (target - current);
    next.clamp(min, max)
}

/// In-place L2 normalization for continuous manifold vectors.
pub fn l2_normalize(v: &mut [f32]) {
    let norm: f32 = v.iter().map(|x| x * x).sum::<f32>().sqrt();
    if norm > 1e-6 {
        for x in v.iter_mut() {
            *x /= norm;
        }
    }
}

/// Cosine similarity between two continuous manifold vectors.
pub fn cosine_similarity(a: &[f32], b: &[f32]) -> f32 {
    let len = a.len().min(b.len());
    if len == 0 {
        return 0.0;
    }
    let mut dot = 0.0f32;
    let mut na = 0.0f32;
    let mut nb = 0.0f32;
    for i in 0..len {
        dot += a[i] * b[i];
        na += a[i] * a[i];
        nb += b[i] * b[i];
    }
    let denom = (na * nb).sqrt();
    if denom > 1e-6 {
        dot / denom
    } else {
        0.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repetition_protects_familiar_memories_alongside_emotional_peaks() {
        let mundane_once = ebbinghaus_retention(0.85, 0.18, 0, 7.0);
        let familiar_repeated = ebbinghaus_retention(0.85, 0.35, 5, 7.0);
        assert!(
            familiar_repeated > mundane_once + 0.35,
            "repeated comfort memories should endure far longer than one-off noise"
        );
    }

    #[test]
    fn rescorla_wagner_and_cosine_behave_smoothly() {
        let mut v = 0.0;
        for _ in 0..6 {
            v = rescorla_wagner_step(v, 0.9, 0.25, -1.0, 1.0);
        }
        assert!(v > 0.70 && v <= 0.90);

        let mut a = [3.0f32, 4.0];
        l2_normalize(&mut a);
        assert!((cosine_similarity(&a, &[0.6, 0.8]) - 1.0).abs() < 1e-5);
    }
}
