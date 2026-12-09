//! General-purpose, domain-agnostic mathematical substrates for Subcore.
//!
//! Guided by `PRINCIPLES.md`, instead of engineering separate hand-tuned org-chart boxes
//! for every behavior, Subcore's organs delegate to three unified $O(1)/O(D)$ substrates:
//! 1. `dynamics` — continuous signal baselines, LIF membrane integration, and use-it-or-lose-it
//!    plastic capacities (strength + metabolic efficiency + atrophy).
//! 2. `policy` — online contextual value learning (`LinUcbLearner` & dynamic-arm `ActionValueField`)
//!    so actions compete from lived reward curves rather than hardcoded thresholds.
//! 3. `manifold` — shared associative vector math, Ebbinghaus retention/spacing curves, and
//!    Rescorla-Wagner conditioning across both textual and sensory memories.

pub mod dynamics;
pub mod manifold;
pub mod policy;

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Live introspection snapshot of the unified 3-substrate foundation (`GET /api/substrate`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SubstrateSnapshot {
    pub active_capacities: BTreeMap<String, f64>,
    pub overall_stamina: f64,
    pub policy_arms: BTreeMap<String, f64>,
    pub policy_updates: u64,
    pub arousal_potential: f64,
    pub arousal_threshold: f64,
    pub basal_ganglia_decisions: u64,
    pub manifold_engrams: usize,
    pub manifold_memory_traces: usize,
    pub doctrine: String,
}
