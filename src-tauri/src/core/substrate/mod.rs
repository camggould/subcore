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
