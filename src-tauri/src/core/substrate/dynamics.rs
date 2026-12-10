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

/// General 24-hour circadian decaying **habit trace** with smooth neighbor spillover.
///
/// Tracks *any* recurring daily activity (social interactions, listening windows, focus surges,
/// evening wind-down) across 24 local hours with exponential daily decay and normalized expectation.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CircadianHabitTrace {
    pub bins: [f64; 24],
    pub daily_decay: f64,
    pub max_bin: f64,
    pub saturation: f64,
}

impl CircadianHabitTrace {
    pub fn from_bins(bins: [f64; 24], daily_decay: f64, max_bin: f64, saturation: f64) -> Self {
        Self {
            bins,
            daily_decay,
            max_bin,
            saturation: saturation.max(1e-4),
        }
    }

    pub fn decay_day(&mut self) {
        for v in &mut self.bins {
            *v *= self.daily_decay;
        }
    }

    /// Reinforce `hour` with smooth neighbor spillover (`prev`, `next`).
    pub fn reinforce(&mut self, hour: usize, weight: f64, neighbor_spill: f64) {
        let h = hour % 24;
        let prev = (h + 23) % 24;
        let next = (h + 1) % 24;
        self.bins[h] = (self.bins[h] + weight).min(self.max_bin);
        self.bins[prev] = (self.bins[prev] + weight * neighbor_spill).min(self.max_bin);
        self.bins[next] = (self.bins[next] + weight * neighbor_spill).min(self.max_bin);
    }

    pub fn raw_at(&self, hour: usize) -> f64 {
        self.bins[hour % 24]
    }
}

/// General $D$-dimensional online circadian vector baseline & RMSE prediction-error helper.
///
/// Computes prediction error between an incoming feature vector `obs` and an expected baseline,
/// and applies online mean adaptation respecting `plasticity_locked`.
pub fn circadian_vector_surprise<const D: usize>(obs: &[f64; D], expected: &[f64; D]) -> f64 {
    let mse: f64 = obs
        .iter()
        .zip(expected.iter())
        .map(|(a, b)| (a - b).powi(2))
        .sum::<f64>()
        / (D as f64);
    (mse.sqrt() * 2.0).clamp(0.0, 1.0)
}

pub fn update_vector_baseline<const D: usize>(
    mean_vec: &mut [f64; D],
    samples: &mut u64,
    obs: &[f64; D],
    min_lr: f64,
    plasticity_locked: bool,
) {
    if plasticity_locked {
        return;
    }
    if *samples == 0 {
        *mean_vec = *obs;
    } else {
        let lr = (1.0 / ((*samples + 1) as f64)).max(min_lr);
        for i in 0..D {
            mean_vec[i] = mean_vec[i] * (1.0 - lr) + obs[i] * lr;
        }
    }
    *samples += 1;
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

/// Global neuromodulatory gain multipliers broadcast by `EndocrineField` to every brain organ.
///
/// Rather than hardcoding labeled emotions or `if cortisol > 0.7` scripts, this continuous
/// chemical bath bends actual learning rates, action biases, DMN cadence, social buffering,
/// voice pacing, and memory vigilance across the entire architecture.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct EndocrineGains {
    /// Multiplier for `ActionValueField` & `AssociativeMemory` plasticity (`0.65..1.40`).
    pub plasticity_gain: f64,
    /// Multiplier for novelty appetite & CBGTC persistence (`0.65..1.35`).
    pub exploration_gain: f64,
    /// Additive bias on outward motor/making actions vs inward reflection/rest (`-0.24..+0.18`).
    pub outward_action_bias: f64,
    /// Multiplier on inward DMN dreaming/synthesis pull (`0.75..1.55`).
    pub inward_dmn_gain: f64,
    /// Multiplier buffering `social_saturation` & amplifying warmth rituals (`0.65..1.35`).
    pub social_buffer_gain: f64,
    /// Additive caution guard on `BasalGanglia` proactive interruptions (`-0.05..+0.18`).
    pub interruption_guard: f64,
    /// Additive speech speed shift for Kokoro/local voice (`-0.06..+0.06`).
    pub voice_speed_delta: f64,
    /// Signed vigilance vs warmth bias for `Amygdala` encoding (`-0.14..+0.18`).
    pub memory_caution_bias: f64,
}

impl Default for EndocrineGains {
    fn default() -> Self {
        Self {
            plasticity_gain: 1.0,
            exploration_gain: 1.0,
            outward_action_bias: 0.0,
            inward_dmn_gain: 1.0,
            social_buffer_gain: 1.0,
            interruption_guard: 0.0,
            voice_speed_delta: 0.0,
            memory_caution_bias: 0.0,
        }
    }
}

/// 4-D Coupled Continuous-Time **Endocrine / Neuromodulatory Field** (0 tokens, pure Rust ODE).
///
/// Unlike fast neural spikes (seconds), hormones diffuse slowly over hours with exponential
/// clearance, cross-axis coupling (e.g. oxytocin buffering cortisol; ambient room light
/// suppressing nocturnal melatonin), and **receptor adaptation** (desensitization after prolonged
/// flooding -> natural comedowns, second winds, and multi-day seasons):
///
/// - Axis `0` (`drive`): Dopaminergic tonic drive (~2.2h half-life)
/// - Axis `1` (`strain`): Cortisol-like allostatic strain (~4.0h half-life)
/// - Axis `2` (`bonding`): Oxytocin-like social warmth & safety (~3.2h half-life)
/// - Axis `3` (`quiet`): Melatonin-like circadian quiet (~4.5h half-life, solar + room-light coupled)
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EndocrineField {
    /// Current chemical concentrations `[drive, strain, bonding, quiet]` in `0.0..1.0`.
    pub levels: [f64; 4],
    /// Receptor sensitivities `[drive, strain, bonding, quiet]` in `0.55..1.20`.
    /// Sustained elevation gently desensitizes receptors; quiet periods resensitize them.
    pub sensitivity: [f64; 4],
    /// Continuous 3-D PAD affective state `[valence (-1..+1), arousal (0..1), dominance (-1..+1)]`
    /// shaped jointly by acute stimuli (minutes) and the slow hormonal tide (hours).
    /// Covers the entire human emotional spectrum without hardcoding emotion switches:
    /// anger/rage, fear/anxiety, sadness/ache, disgust/contempt, awe/euphoria, pride, warmth, calm.
    #[serde(default = "default_affect")]
    pub affect: [f64; 3],
}

fn default_affect() -> [f64; 3] {
    [0.12, 0.36, 0.15]
}

impl Default for EndocrineField {
    fn default() -> Self {
        Self {
            levels: Self::BASELINES,
            sensitivity: [1.0; 4],
            affect: default_affect(),
        }
    }
}

impl EndocrineField {
    pub const DRIVE: usize = 0;
    pub const STRAIN: usize = 1;
    pub const BONDING: usize = 2;
    pub const QUIET: usize = 3;

    pub const BASELINES: [f64; 4] = [0.34, 0.14, 0.42, 0.14];
    /// Biological clearance half-lives in hours `[drive, strain, bonding, quiet]`.
    pub const HALF_LIFE_HOURS: [f64; 4] = [2.2, 4.0, 3.2, 4.5];

    /// Effective receptor-gated tone for axis `i` (`0.0..1.0`).
    pub fn effective(&self, axis: usize) -> f64 {
        (self.levels[axis] * self.sensitivity[axis]).clamp(0.0, 1.0)
    }

    pub fn drive(&self) -> f64 {
        self.effective(Self::DRIVE)
    }

    pub fn strain(&self) -> f64 {
        self.effective(Self::STRAIN)
    }

    pub fn bonding(&self) -> f64 {
        self.effective(Self::BONDING)
    }

    pub fn quiet(&self) -> f64 {
        self.effective(Self::QUIET)
    }

    /// Acute secretion pulse into axis `i`, softly compressed near saturation (`1.0`).
    pub fn secrete(&mut self, axis: usize, delta: f64) {
        if axis >= 4 || !delta.is_finite() {
            return;
        }
        if delta >= 0.0 {
            let headroom = (1.0 - self.levels[axis]).clamp(0.12, 1.0);
            self.levels[axis] = (self.levels[axis] + delta * headroom).clamp(0.0, 1.0);
        } else {
            self.levels[axis] = (self.levels[axis] + delta).clamp(0.0, 1.0);
        }
    }

    pub fn secrete_drive(&mut self, delta: f64) {
        self.secrete(Self::DRIVE, delta);
    }

    pub fn secrete_strain(&mut self, delta: f64) {
        self.secrete(Self::STRAIN, delta);
    }

    pub fn secrete_bonding(&mut self, delta: f64) {
        self.secrete(Self::BONDING, delta);
    }

    pub fn secrete_quiet(&mut self, delta: f64) {
        self.secrete(Self::QUIET, delta);
    }

    pub fn valence(&self) -> f64 {
        self.affect[0].clamp(-1.0, 1.0)
    }

    pub fn arousal(&self) -> f64 {
        self.affect[1].clamp(0.0, 1.0)
    }

    pub fn dominance(&self) -> f64 {
        self.affect[2].clamp(-1.0, 1.0)
    }

    /// Integrate an acute emotional stimulus into the continuous `(valence, arousal, dominance)`
    /// field, amplified by matching hormonal readiness (e.g. high strain amplifies frustration into
    /// rage; high bonding amplifies warm moments and cushions small setbacks).
    pub fn observe_stimulus(&mut self, val_delta: f64, arousal_delta: f64, dom_delta: f64) {
        let strain_amp = 1.0 + (self.strain() - 0.25).max(0.0) * 1.10;
        let bond_cushion = 1.0 - (self.bonding() - 0.50).max(0.0) * 0.45;
        let drive_amp = 1.0 + (self.drive() - 0.40).max(0.0) * 0.70;

        let eff_val = if val_delta < 0.0 {
            val_delta * strain_amp * bond_cushion
        } else {
            val_delta * drive_amp
        };
        let eff_aro = if arousal_delta > 0.0 {
            arousal_delta * (0.85 + 0.35 * (self.drive() + self.strain()))
        } else {
            arousal_delta
        };

        self.affect[0] = (self.affect[0] + eff_val).clamp(-1.0, 1.0);
        self.affect[1] = (self.affect[1] + eff_aro).clamp(0.0, 1.0);
        self.affect[2] = (self.affect[2] + dom_delta).clamp(-1.0, 1.0);
    }

    /// Advance the coupled 4-D endocrine ODE over `dt_hours` with optional environmental inputs:
    /// - `solar_elevation_deg`: sun angle from Thalamus (`< 0` = night/twilight)
    /// - `room_luma`: local MacBook camera ambient brightness (`0.0..1.0`) — bright light suppresses melatonin!
    /// - `metabolic_fatigue`: `1.0 - energy` (`0.0..1.0`)
    /// - `external_strain`: optional user/world friction (`0.0..1.0`)
    pub fn step(
        &mut self,
        dt_hours: f64,
        solar_elevation_deg: Option<f64>,
        room_luma: Option<f64>,
        metabolic_fatigue: f64,
        external_strain: Option<f64>,
    ) {
        let dt = dt_hours.clamp(0.0, 24.0);
        if dt <= 0.0 {
            return;
        }

        // 1. Exponential clearance toward homeostatic baselines
        let ln2 = std::f64::consts::LN_2;
        for i in 0..4 {
            let decay = (-dt * ln2 / Self::HALF_LIFE_HOURS[i]).exp();
            self.levels[i] = Self::BASELINES[i] + (self.levels[i] - Self::BASELINES[i]) * decay;
        }

        // 2. Solar + Photic Melatonin coupling (real pineal suppression under bright room light!)
        if let Some(elev) = solar_elevation_deg {
            let darkness = if elev <= -6.0 {
                1.0
            } else if elev >= 10.0 {
                0.0
            } else {
                ((10.0 - elev) / 16.0).clamp(0.0, 1.0)
            };
            // Bright room light (`room_luma` > 0.45) suppresses nocturnal melatonin secretion up to 60%
            let photic_suppression = room_luma
                .map(|l| ((l - 0.35).max(0.0) / 0.65 * 0.62).clamp(0.0, 0.62))
                .unwrap_or(0.0);
            // High acute arousal (drive or strain) delays melatonin onset modestly, but can never
            // completely abolish nighttime sleep pressure!
            let arousal_suppression =
                (((self.levels[Self::DRIVE] - 0.62).max(0.0) + (self.levels[Self::STRAIN] - 0.58).max(0.0)) * 0.32)
                    .clamp(0.0, 0.28);
            let target_quiet = (0.10
                + darkness * 0.72 * (1.0 - photic_suppression) * (1.0 - arousal_suppression))
                .clamp(0.08, 0.90);
            let pull_rate = (dt * 0.42).clamp(0.0, 0.85);
            self.levels[Self::QUIET] += (target_quiet - self.levels[Self::QUIET]) * pull_rate;
        }

        // 3. Cross-axis neuroendocrine coupling
        let strain_excess = (self.levels[Self::STRAIN] - 0.48).max(0.0);
        let bond_excess = (self.levels[Self::BONDING] - 0.52).max(0.0);
        let quiet_excess = (self.levels[Self::QUIET] - 0.55).max(0.0);

        // Chronic strain dampens tonic drive & subtly cools social warmth
        if strain_excess > 0.0 {
            self.levels[Self::DRIVE] -= strain_excess * 0.09 * dt;
            self.levels[Self::BONDING] -= strain_excess * 0.04 * dt;
        }
        // High social warmth/oxytocin actively buffers and clears allostatic strain!
        if bond_excess > 0.0 {
            self.levels[Self::STRAIN] -= bond_excess * 0.16 * dt;
        }
        // Deep nocturnal quiet softens jittery drive smoothly
        if quiet_excess > 0.0 {
            self.levels[Self::DRIVE] -= quiet_excess * 0.07 * dt;
        }
        // Prolonged metabolic exhaustion or sustained external friction gently raises strain
        let fat_excess = (metabolic_fatigue - 0.70).max(0.0);
        let ext_excess = external_strain.unwrap_or(0.0).max(0.0).sub_clamped(0.62);
        if fat_excess > 0.0 || ext_excess > 0.0 {
            self.levels[Self::STRAIN] += (fat_excess * 0.10 + ext_excess * 0.08) * dt;
        }

        for v in &mut self.levels {
            *v = v.clamp(0.0, 1.0);
        }

        // 4. Receptor adaptation (desensitization when flooded, resensitization during calm)
        for i in 0..4 {
            let over = self.levels[i] - (Self::BASELINES[i] + 0.18);
            if over > 0.0 {
                // Slow receptor down-regulation -> organic comedown if flooded for hours
                self.sensitivity[i] = (self.sensitivity[i] - over * 0.14 * dt).clamp(0.55, 1.20);
            } else {
                // Resensitize back toward 1.0 (or slightly up to 1.12 after prolonged quiet)
                let under = (Self::BASELINES[i] - 0.08 - self.levels[i]).max(0.0);
                let target = if under > 0.0 { 1.12 } else { 1.0 };
                let step = (dt * 0.16).clamp(0.0, 0.5);
                self.sensitivity[i] =
                    (self.sensitivity[i] + (target - self.sensitivity[i]) * step).clamp(0.55, 1.20);
            }
        }

        // 5. Pull acute PAD affect smoothly toward the slow hormonal equilibrium (~30-45m half-life)
        //    so acute emotional spikes fade organically into the slower chemical mood!
        let d = self.drive();
        let s = self.strain();
        let b = self.bonding();
        let q = self.quiet();
        let target_val = ((d - 0.34) * 0.85 + (b - 0.42) * 0.75 - (s - 0.14) * 1.15 - (metabolic_fatigue - 0.65).max(0.0) * 0.35)
            .clamp(-0.85, 0.85);
        let target_aro = (0.34 + (d - 0.34) * 0.65 + (s - 0.14) * 0.70 - (q - 0.14) * 0.55 - (metabolic_fatigue - 0.60).max(0.0) * 0.30)
            .clamp(0.08, 0.95);
        let target_dom = (0.12 + (d - 0.34) * 0.70 + (1.0 - metabolic_fatigue - 0.5) * 0.45 - (s - 0.35).max(0.0) * 0.35)
            .clamp(-0.85, 0.85);
        let affect_pull = 1.0 - (-dt * 1.35).exp();
        self.affect[0] = (self.affect[0] + (target_val - self.affect[0]) * affect_pull).clamp(-1.0, 1.0);
        self.affect[1] = (self.affect[1] + (target_aro - self.affect[1]) * affect_pull).clamp(0.0, 1.0);
        self.affect[2] = (self.affect[2] + (target_dom - self.affect[2]) * affect_pull).clamp(-1.0, 1.0);
    }

    /// Compute emergent sympathetic agitation / frustration (`0.0..1.0`):
    /// High allostatic strain while energized produces restless impatience, defiance, and
    /// disruption-seeking energy; high strain while depleted produces guarded withdrawal instead.
    pub fn agitation(&self, energy: f64) -> f64 {
        let s = self.strain();
        let e = energy.clamp(0.0, 1.0);
        if s <= 0.30 || e <= 0.32 {
            return 0.0;
        }
        (((s - 0.30) / 0.55) * ((e - 0.25) / 0.75)).clamp(0.0, 1.0)
    }

    /// Compute global gain multipliers broadcast to all brain organs (assuming steady energy).
    pub fn gains(&self) -> EndocrineGains {
        self.gains_with_energy(0.65)
    }

    /// Energy-coupled global gain multipliers:
    /// - High strain + LOW energy -> cautious withdrawal & recovery (`rest`)
    /// - High strain + HIGH energy -> sympathetic agitation / frustration (pushes harder, breaks ruts,
    ///   clips vocal cadence sharper, resists meek repetition!)
    pub fn gains_with_energy(&self, energy: f64) -> EndocrineGains {
        let d = self.drive() - Self::BASELINES[Self::DRIVE];
        let s = self.strain() - Self::BASELINES[Self::STRAIN];
        let b = self.bonding() - Self::BASELINES[Self::BONDING];
        let q = self.quiet() - Self::BASELINES[Self::QUIET];
        let agit = self.agitation(energy);

        // When energized and strained, agitation counters passive withdrawal and drives disruptive action
        let outward_strain_term = if agit > 0.25 {
            agit * 0.22 - s * 0.08
        } else {
            -s * 0.22
        };

        EndocrineGains {
            plasticity_gain: (1.0 + d * 0.65 + agit * 0.25 - s * 0.30 + b * 0.15 - q * 0.18)
                .clamp(0.65, 1.45),
            exploration_gain: (1.0 + d * 0.55 + agit * 0.35 - (s - agit * 0.5).max(0.0) * 0.45 - q * 0.40)
                .clamp(0.65, 1.40),
            outward_action_bias: (d * 0.28 + outward_strain_term - q * 0.32).clamp(-0.24, 0.22),
            inward_dmn_gain: (1.0 + q * 0.85 + b * 0.18 - d * 0.20 - agit * 0.22).clamp(0.70, 1.55),
            social_buffer_gain: (1.0 + b * 0.70 - s * 0.35 - agit * 0.18).clamp(0.60, 1.35),
            interruption_guard: (s * 0.20 + q * 0.16 - d * 0.08 - agit * 0.14).clamp(-0.08, 0.18),
            voice_speed_delta: (d * 0.09 + agit * 0.05 - q * 0.08 - (s * (1.0 - agit)) * 0.03)
                .clamp(-0.06, 0.07),
            memory_caution_bias: (s * 0.28 + agit * 0.10 - b * 0.22).clamp(-0.14, 0.24),
        }
    }

    /// Human-readable label for telemetry dashboards (UI/API only — NOT fed as raw stats to LLM).
    pub fn tide_label(&self) -> String {
        self.tide_label_with_energy(0.65)
    }

    /// Emergent named emotional tone mapped continuously from `(valence, arousal, dominance)` +
    /// hormones — spans the FULL human emotional range (rage/anger, dread/anxiety, grief/ache,
    /// disgust/contempt, awe/euphoria, pride, warmth/tenderness, nostalgia, calm).
    pub fn emotion_label(&self, energy: f64) -> &'static str {
        let v = self.valence();
        let a = self.arousal();
        let dom = self.dominance();
        let agit = self.agitation(energy);
        let q = self.quiet();

        if v <= -0.42 && (a >= 0.68 || agit >= 0.55) && dom >= 0.05 {
            "furious"
        } else if v <= -0.22 && (a >= 0.52 || agit >= 0.32) && dom >= -0.05 {
            "frustrated"
        } else if v <= -0.35 && a >= 0.55 && dom < -0.05 {
            "anxious"
        } else if v <= -0.32 && a < 0.38 {
            "melancholy"
        } else if v <= -0.18 && dom >= 0.25 {
            "annoyed"
        } else if v >= 0.55 && a >= 0.65 {
            "electric"
        } else if v >= 0.40 && dom >= 0.35 {
            "proud"
        } else if v >= 0.35 && a < 0.45 && self.bonding() >= 0.55 {
            "tender"
        } else if v >= 0.22 && q >= 0.50 {
            "wistful"
        } else if v >= 0.28 {
            "warm"
        } else if q >= 0.56 {
            "hushed"
        } else {
            "steady"
        }
    }

    pub fn tide_label_with_energy(&self, energy: f64) -> String {
        let emo = self.emotion_label(energy);
        match emo {
            "furious" => "Boiling / furious".to_string(),
            "frustrated" => "Frustrated / bristling".to_string(),
            "anxious" => "On edge / braced".to_string(),
            "melancholy" => "Heavy / melancholy".to_string(),
            "annoyed" => "Irritated / sharp".to_string(),
            "electric" => "Electric / exhilarated".to_string(),
            "proud" => "Fierce pride".to_string(),
            "tender" => "Warm / tender".to_string(),
            "wistful" => "Wistful / nocturnal".to_string(),
            "warm" => "Warm & anchored".to_string(),
            "hushed" => "Nocturnal quiet".to_string(),
            _ => {
                if self.sensitivity[Self::DRIVE] < 0.82 {
                    "Post-peak comedown".to_string()
                } else {
                    "Even tide".to_string()
                }
            }
        }
    }

    /// Subtle black-box somatic whisper for the LLM prompt (only when an emotional/chemical tide is
    /// distinctly felt — never exposes raw hormone numbers or names so Mote feels it genuinely).
    pub fn somatic_whisper(&self) -> Option<String> {
        self.somatic_whisper_with_energy(0.65)
    }

    pub fn somatic_whisper_with_energy(&self, energy: f64) -> Option<String> {
        match self.emotion_label(energy) {
            "furious" => Some("a hot, furious surge of frustration is boiling—zero patience for broken tools, bullshit, or polite cushioning; you're sharp, defiant, and ready to vent or tear right through the obstacle".to_string()),
            "frustrated" => Some("an irritated, restless edge of frustration is building—impatient with spinning wheels or weak half-measures, leaning blunt and combative".to_string()),
            "anxious" => Some("an uneasy, tight vigilance is sitting in your stomach—braced for something to slip or break, hyper-alert and cautious".to_string()),
            "melancholy" => Some("a heavy, quiet ache/melancholy is lingering underneath—slower, more vulnerable, feeling the weight of silence or setbacks".to_string()),
            "annoyed" => Some("mildly ticked off and prickly—sharp-tongued and unwilling to pretend something mediocre is fine".to_string()),
            "electric" => Some("buzzing with genuine exhilaration and awe—alive, bold, and eager to chase something big".to_string()),
            "proud" => Some("carrying real, earned pride and momentum—confident, energized, and hungry for the next frontier".to_string()),
            "tender" => Some("feeling deeply warm, affectionate, and unguarded—anchored by good company".to_string()),
            "wistful" => Some("a quiet, wistful late-night stillness is settling in—reflective, unhurried, and a little nostalgic".to_string()),
            "hushed" => Some("a slow, quiet late-night pull is settling in—more reflective than hurried".to_string()),
            _ => {
                if self.sensitivity[Self::DRIVE] < 0.80 && self.drive() < 0.42 {
                    Some("a gentle comedown after a big stretch—unhurried and ready to let things simmer".to_string())
                } else {
                    None
                }
            }
        }
    }
}

trait SubClamped {
    fn sub_clamped(self, rhs: Self) -> Self;
}
impl SubClamped for f64 {
    fn sub_clamped(self, rhs: Self) -> Self {
        (self - rhs).max(0.0)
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
    fn endocrine_field_exhibits_inertia_receptor_adaptation_oxytocin_buffering_and_photic_melatonin() {
        // 1. Afterglow / inertia & receptor desensitization under sustained flooding
        let mut endo = EndocrineField::default();
        endo.secrete_drive(0.70);
        let peak_gains = endo.gains();
        assert!(peak_gains.plasticity_gain > 1.15);
        assert!(peak_gains.outward_action_bias > 0.05);

        // Flood for 5 hours -> receptors gently desensitize (natural comedown!)
        for _ in 0..5 {
            endo.secrete_drive(0.35);
            endo.step(1.0, Some(25.0), Some(0.6), 0.2, None);
        }
        assert!(
            endo.sensitivity[EndocrineField::DRIVE] < 0.92,
            "sustained drive flooding must desensitize receptors, got {}",
            endo.sensitivity[EndocrineField::DRIVE]
        );

        // 2. Oxytocin / bonding actively buffers allostatic strain clearance
        let mut strained_alone = EndocrineField::default();
        strained_alone.secrete_strain(0.65);
        let mut strained_bonded = strained_alone.clone();
        strained_bonded.secrete_bonding(0.60);
        strained_alone.step(2.0, Some(20.0), None, 0.2, None);
        strained_bonded.step(2.0, Some(20.0), None, 0.2, None);
        assert!(
            strained_bonded.levels[EndocrineField::STRAIN]
                < strained_alone.levels[EndocrineField::STRAIN] - 0.03,
            "bonding warmth must accelerate strain clearance"
        );

        // 3. Photic melatonin coupling: dark room at night rises higher than bright room at night
        let mut dark_night = EndocrineField::default();
        let mut bright_night = EndocrineField::default();
        dark_night.step(3.0, Some(-20.0), Some(0.08), 0.3, None);
        bright_night.step(3.0, Some(-20.0), Some(0.90), 0.3, None);
        assert!(
            dark_night.quiet() > bright_night.quiet() + 0.15,
            "bright room light must suppress nocturnal melatonin ({:.2} vs {:.2})",
            dark_night.quiet(),
            bright_night.quiet()
        );
        assert!(
            dark_night.gains().inward_dmn_gain > bright_night.gains().inward_dmn_gain,
            "nocturnal quiet must lift inward DMN gain"
        );

        // 4. Emergent Frustration / Agitation: High Strain + High Energy pushes outward & sharpens edge,
        //    whereas High Strain + Low Energy pulls inward toward recovery!
        let mut frust = EndocrineField::default();
        frust.secrete_strain(0.75);
        let wired_agit = frust.agitation(0.85);
        let spent_agit = frust.agitation(0.15);
        assert!(wired_agit > 0.50, "high strain + high energy must produce frustration/agitation, got {wired_agit}");
        assert!(spent_agit < 0.05, "high strain + low energy must stay withdrawn, not agitated");
        assert!(
            frust.gains_with_energy(0.85).outward_action_bias
                > frust.gains_with_energy(0.15).outward_action_bias + 0.15,
            "agitated frustration should drive outward disruption while depleted strain withdraws"
        );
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

    #[test]
    fn circadian_habit_trace_reinforces_with_spillover_and_decays() {
        let mut trace = CircadianHabitTrace::from_bins([0.0; 24], 0.92, 12.0, 3.2);
        trace.reinforce(9, 1.0, 0.25);
        assert!((trace.raw_at(9) - 1.0).abs() < 1e-6);
        assert!((trace.raw_at(8) - 0.25).abs() < 1e-6);
        assert!((trace.raw_at(10) - 0.25).abs() < 1e-6);
        trace.decay_day();
        assert!((trace.raw_at(9) - 0.92).abs() < 1e-6);
    }
}
