use std::collections::{BTreeMap, HashMap};

use chrono::{DateTime, Local, Timelike, Utc};
use serde::{Deserialize, Serialize};

use crate::core::substrate::dynamics::{EndocrineField, EndocrineGains, PlasticCapacity};
use crate::core::substrate::policy::{expand_conjunctive_features, ActionValueField};
use crate::schemas::{EndocrineSnapshot, InsulaSnapshot};

// Base metabolic costs (0.0..1.0 reserve), dynamically divided by each domain's Muscle Strength!
// Doing things you practice builds strength & stamina so they become smoother and cheaper;
// neglecting them causes gentle atrophy.
pub const BASE_COST_MONOLOGUE: f64 = 0.005;
pub const BASE_COST_DMN_WANDER: f64 = 0.010;
pub const BASE_COST_CHAT_TURN: f64 = 0.010;
pub const BASE_COST_PROACTIVE_PING: f64 = 0.018;
pub const BASE_COST_STORY: f64 = 0.008;
pub const BASE_COST_CURIOSITY_DIVE: f64 = 0.055;
pub const BASE_COST_STUDIO_LAUNCH: f64 = 0.065;
pub const BASE_COST_STUDIO_STEP: f64 = 0.011;

pub const POLICY_RAW_DIM: usize = 12;
pub const POLICY_CONJUNCTIVE_DIM: usize = 16;
pub const POLICY_FEATURE_DIM: usize = POLICY_RAW_DIM + POLICY_CONJUNCTIVE_DIM;
const POLICY_EXPANSION_SEED: u64 = 0x50BC_0AE1_C0A7_E211;

/// The 8 fundamental autonomous actions scored by the agent's online learned value surface `Q(a | s)`.
pub const POLICY_ACTIONS: &[&str] = &[
    "rest",
    "monologue",
    "revisit_comfort",
    "browse_feed",
    "explore_novelty",
    "build_studio",
    "post_story",
    "reach_out",
];

fn default_energy() -> f64 {
    0.82
}

fn default_comfort() -> f64 {
    0.55
}

fn default_muscles() -> BTreeMap<String, f64> {
    let mut m = BTreeMap::new();
    for k in ["studio", "curiosity", "social", "public_social", "reflection", "comfort"] {
        m.insert(k.to_string(), 1.0);
    }
    m
}

/// Evolutionary priors for the expanded action-value matrix `Q(a | phi(s))`.
/// First 12 dims = raw signals `[1.0, energy, boredom, creative_itch, curiosity_debt, social_sat,
/// comfort_warmth, fatigue, drive, strain, bonding, quiet]`.
/// Next 16 dims = brain-invented sparse nonlinear conjunction detectors (initialized to 0.0 so
/// lived experience and Hebbian reconsolidation shape custom signal combinations organically!).
fn pad_prior(base8: [f64; 8]) -> Vec<f64> {
    let mut v = vec![0.0; POLICY_FEATURE_DIM];
    v[..8].copy_from_slice(&base8);
    v
}

fn default_policy_weights() -> HashMap<String, Vec<f64>> {
    let mut w = HashMap::new();
    //                            bias   energ  bored  itch   debt   socSat comfrt fatig
    w.insert("rest".into(),            pad_prior([0.24, -0.35, -0.35, -0.25, -0.20,  0.22,  0.10,  0.95]));
    w.insert("monologue".into(),       pad_prior([0.18,  0.05,  0.25,  0.12,  0.15,  0.20,  0.15,  0.15]));
    w.insert("revisit_comfort".into(), pad_prior([0.16, -0.05,  0.10, -0.05,  0.15,  0.12, -0.38,  0.52]));
    w.insert("browse_feed".into(),     pad_prior([0.08,  0.14,  0.46, -0.05,  0.34, -0.18,  0.12, -0.10]));
    w.insert("explore_novelty".into(), pad_prior([0.05,  0.34,  0.38,  0.10,  0.72,  0.05,  0.18, -0.58]));
    w.insert("build_studio".into(),    pad_prior([-0.14, 0.56,  0.28,  0.84, -0.10,  0.15,  0.10, -0.92]));
    w.insert("post_story".into(),      pad_prior([0.12,  0.22,  0.24,  0.26,  0.24, -0.15,  0.16, -0.22]));
    w.insert("reach_out".into(),       pad_prior([0.06,  0.25,  0.30,  0.12,  0.10, -0.78,  0.22, -0.35]));
    w
}

/// Zero-token **Insula (Finite Metabolic Energy, Muscle Strength/Atrophy, Comfort Nourishment
/// & Online Learned Action-Value Surface)**.
///
/// Unifies biology and the Bitter Lesson:
/// - **Energy-Desire Alignment:** Desires and metabolic energy are coupled so the agent never feels
///   contradictory ("1% energy with 100% creative itch"); low energy softens heavy urges into
///   cozy rest/revisiting, while high vitality amplifies curiosity and making.
/// - **Muscle Strength & Atrophy:** Every practiced domain (`studio`, `curiosity`, `social`,
///   `reflection`, `comfort`) grows stronger and more metabolically efficient with repetition,
///   raising overall stamina, while neglected domains gently atrophy over days.
/// - **Comfort & Routine Nourishment:** Returning to familiar songs, cozy chats, or revisited art
///   restores calm energy and `comfort_warmth` instead of treating routine as dead air.
/// - **Learned Reward Curves `Q(a | s)`:** Replaces rigid hardcoded autonomy thresholds with an
///   online linear value matrix that adapts directly from lived outcomes.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InsulaState {
    #[serde(default = "default_energy")]
    pub energy: f64,
    #[serde(default)]
    pub energy_spent_today: f64,
    #[serde(default)]
    pub energy_day: String,
    /// Warmth & groundedness from familiar rituals, comfort music, and steady companionship (0..1).
    #[serde(default = "default_comfort")]
    pub comfort_warmth: f64,
    /// Domain muscle strengths (0.55 .. 2.0): higher strength = lower metabolic cost & higher flow!
    #[serde(default = "default_muscles")]
    pub muscle_strengths: BTreeMap<String, f64>,
    #[serde(default)]
    pub muscle_last_used: HashMap<String, DateTime<Utc>>,
    /// Online learned action-value weights `Q(a | phi(s))` over raw + invented conjunctive signals.
    #[serde(default = "default_policy_weights")]
    pub policy_weights: HashMap<String, Vec<f64>>,
    #[serde(default)]
    pub policy_updates: u64,
    #[serde(default)]
    pub last_policy_action: Option<String>,
    #[serde(default)]
    pub last_policy_features: Option<Vec<f64>>,
    /// Per-domain local cognitive fatigue (0.0 = fresh, 1.0 = locally wrung out).
    /// Switching from a fatigued domain to a fresh complementary domain actively rejuvenates!
    #[serde(default)]
    pub domain_fatigue: BTreeMap<String, f64>,
    /// Online learned rejuvenation sign per domain (-0.06 draining .. +0.09 rejuvenating),
    /// learned via Rescorla-Wagner from lived outcomes so the agent discovers what recharges HIM.
    #[serde(default)]
    pub domain_rejuvenation: BTreeMap<String, f64>,
    #[serde(default)]
    pub last_active_domain: Option<String>,
    /// Short-lived cortical intention pulls (0..0.95) planted by conversation or vivid discoveries.
    /// Competes fairly with `Q(a | s)`, energy, and satiation — never forces blind obedience!
    #[serde(default)]
    pub cortical_pull: BTreeMap<String, f64>,
    /// Optional topic/thread currently pulling attention (e.g. a Bluesky topic or curiosity spark).
    #[serde(default)]
    pub pull_topic: Option<String>,
    /// Fast-adapting per-action acute satiation / habituation (0..1.25): builds during streaks
    /// (faster on boring batches, slower on fun/rewarding ones) so loops naturally trail off.
    #[serde(default)]
    pub acute_satiation: BTreeMap<String, f64>,
    /// Slow-diffusing 4-D coupled Endocrine / Neuromodulatory Field (drive, strain, bonding, quiet)
    /// broadcasting global gain modulation across all brain organs over hours/days.
    #[serde(default)]
    pub endocrine: EndocrineField,
    pub boredom: f64,
    pub creative_itch: f64,
    pub curiosity_debt: f64,
    pub social_saturation: f64,
    pub last_tick_at: Option<DateTime<Utc>>,
    pub last_novel_event_at: Option<DateTime<Utc>>,
    pub last_creation_at: Option<DateTime<Utc>>,
    pub last_dive_at: Option<DateTime<Utc>>,
    pub last_chat_at: Option<DateTime<Utc>>,
}

impl Default for InsulaState {
    fn default() -> Self {
        Self {
            energy: default_energy(),
            energy_spent_today: 0.0,
            energy_day: Local::now().format("%Y-%m-%d").to_string(),
            comfort_warmth: default_comfort(),
            muscle_strengths: default_muscles(),
            muscle_last_used: HashMap::new(),
            policy_weights: default_policy_weights(),
            policy_updates: 0,
            last_policy_action: None,
            last_policy_features: None,
            domain_fatigue: BTreeMap::new(),
            domain_rejuvenation: BTreeMap::new(),
            last_active_domain: None,
            cortical_pull: BTreeMap::new(),
            pull_topic: None,
            acute_satiation: BTreeMap::new(),
            endocrine: EndocrineField::default(),
            boredom: 0.30,
            creative_itch: 0.36,
            curiosity_debt: 0.38,
            social_saturation: 0.28,
            last_tick_at: None,
            last_novel_event_at: None,
            last_creation_at: None,
            last_dive_at: None,
            last_chat_at: None,
        }
    }
}

pub struct Insula {
    pub state: InsulaState,
}

impl Insula {
    pub fn new(persisted: Option<InsulaState>) -> Self {
        let mut state = persisted.unwrap_or_default();
        // Ensure all canonical muscles & policy actions exist on upgraded DB states
        for (k, v) in default_muscles() {
            state.muscle_strengths.entry(k).or_insert(v);
        }
        for (k, v) in default_policy_weights() {
            let entry = state.policy_weights.entry(k).or_insert_with(|| v.clone());
            // Seamlessly upgrade persisted 8-D weights to expanded 28-D conjunctive basis
            if entry.len() < POLICY_FEATURE_DIM {
                entry.resize(POLICY_FEATURE_DIM, 0.0);
            } else if entry.len() > POLICY_FEATURE_DIM {
                entry.truncate(POLICY_FEATURE_DIM);
            }
        }
        if let Some(ref mut f) = state.last_policy_features {
            if f.len() != POLICY_FEATURE_DIM {
                f.resize(POLICY_FEATURE_DIM, 0.0);
            }
        }
        Self { state }
    }

    fn clamp01(v: f64) -> f64 {
        v.clamp(0.0, 1.0)
    }

    fn rollover_energy_day(&mut self) {
        let today = Local::now().format("%Y-%m-%d").to_string();
        if self.state.energy_day != today {
            self.state.energy_day = today;
            self.state.energy_spent_today = 0.0;
        }
    }

    /// Overall stamina multiplier (`0.85 .. 1.50`) derived from practiced muscle strengths.
    pub fn stamina(&self) -> f64 {
        if self.state.muscle_strengths.is_empty() {
            return 1.0;
        }
        let avg = self.state.muscle_strengths.values().sum::<f64>()
            / self.state.muscle_strengths.len() as f64;
        (0.55 + avg * 0.45).clamp(0.85, 1.50)
    }

    pub fn muscle_strength(&self, domain: &str) -> f64 {
        self.state
            .muscle_strengths
            .get(domain)
            .copied()
            .unwrap_or(1.0)
            .clamp(0.55, 2.0)
    }

    /// Effective metabolic cost of an activity in `domain`, delegated to `substrate::dynamics::PlasticCapacity`.
    pub fn effective_cost(&self, domain: &str, base_cost: f64) -> f64 {
        let cap = PlasticCapacity::from_existing(self.muscle_strength(domain), Utc::now());
        cap.effective_cost(base_cost).max(0.002)
    }

    /// Practice strengthens any domain capacity via `substrate::dynamics::PlasticCapacity`
    /// (open-ended — works for any capability key, not just hardcoded domains!).
    pub fn train_muscle(&mut self, domain: &str, gain: f64, now_utc: DateTime<Utc>) {
        let last = self
            .state
            .muscle_last_used
            .get(domain)
            .copied()
            .unwrap_or(now_utc);
        let mut cap = PlasticCapacity::from_existing(self.muscle_strength(domain), last);
        cap.reinforce(gain, now_utc);
        self.state
            .muscle_strengths
            .insert(domain.to_string(), cap.strength);
        self.state.muscle_last_used.insert(domain.to_string(), now_utc);
    }

    /// Domain-aware metabolic energy update: NOT a naive linear drain!
    ///
    /// Combines three biological properties:
    /// 1. **Per-domain local fatigue:** Hammering one domain fatigues THAT domain specifically
    ///    while other domains stay fresh and recover.
    /// 2. **Complementary switching rejuvenation:** Switching from a fatigued domain to a fresh,
    ///    contrasting domain produces active recovery (+energy) instead of pure drain!
    /// 3. **Learned rejuvenation:** Domains whose lived outcomes consistently felt nourishing
    ///    learn positive `domain_rejuvenation[domain]` and actively recharge the agent when fresh.
    pub fn spend_domain_energy(&mut self, domain: &str, base_cost: f64) -> f64 {
        self.rollover_energy_day();
        let cost = self.effective_cost(domain, base_cost);
        let local_fat = self.state.domain_fatigue.get(domain).copied().unwrap_or(0.0);
        let learned_rejuv = self
            .state
            .domain_rejuvenation
            .get(domain)
            .copied()
            .unwrap_or(0.0);

        let is_complementary_switch = self
            .state
            .last_active_domain
            .as_deref()
            .map(|prev| prev != domain)
            .unwrap_or(false);

        // Switching to a fresh complementary domain actively relieves fatigue in prior domains
        // and yields a discrete active-recovery boost!
        let mut net_delta = -cost * (0.45 + 0.90 * local_fat);
        if is_complementary_switch && local_fat < 0.40 {
            let prev_fat = self
                .state
                .last_active_domain
                .as_deref()
                .and_then(|p| self.state.domain_fatigue.get(p).copied())
                .unwrap_or(0.0);
            if prev_fat >= 0.20 || self.state.energy < 0.72 {
                net_delta += (0.045 + 0.055 * prev_fat) * self.stamina();
            }
            // Gently recover all other domains while shifting focus
            for (k, v) in self.state.domain_fatigue.iter_mut() {
                if k != domain {
                    *v = (*v - 0.14).max(0.0);
                }
            }
        }

        // Learned rejuvenation: if the agent has learned that this domain restores him & it's fresh,
        // doing it actually recharges his tank!
        if learned_rejuv > 0.0 && local_fat < 0.55 {
            net_delta += learned_rejuv * self.stamina();
        }

        // Update local fatigue for this domain
        let next_fat = (local_fat + (base_cost * 4.5).clamp(0.04, 0.28)).clamp(0.0, 1.0);
        self.state.domain_fatigue.insert(domain.to_string(), next_fat);
        self.state.last_active_domain = Some(domain.to_string());

        self.state.energy = Self::clamp01(self.state.energy + net_delta);
        if net_delta < 0.0 {
            self.state.energy_spent_today =
                ((self.state.energy_spent_today + (-net_delta)) * 1000.0).round() / 1000.0;
            -net_delta
        } else {
            0.0
        }
    }

    pub fn restore_energy(&mut self, amount: f64) {
        self.state.energy = Self::clamp01(self.state.energy + amount.max(0.0));
    }

    pub fn energy_state_label(energy: f64) -> &'static str {
        if energy >= 0.70 {
            "charged"
        } else if energy >= 0.36 {
            "steady"
        } else if energy >= 0.18 {
            "low"
        } else {
            "spent"
        }
    }

    /// Continuous 28-D feature vector `phi(s)` = 12 raw homeostatic+endocrine signals + 16 brain-invented
    /// sparse nonlinear conjunction detectors, enabling emergent multi-signal pattern learning!
    pub fn policy_features(&self) -> Vec<f64> {
        let fatigue = (1.0 - self.state.energy).powf(1.35).clamp(0.0, 1.0);
        let raw = [
            1.0,
            self.state.energy,
            self.state.boredom,
            self.state.creative_itch,
            self.state.curiosity_debt,
            self.state.social_saturation,
            self.state.comfort_warmth,
            fatigue,
            self.state.endocrine.drive(),
            self.state.endocrine.strain(),
            self.state.endocrine.bonding(),
            self.state.endocrine.quiet(),
        ];
        expand_conjunctive_features(&raw, POLICY_CONJUNCTIVE_DIM, POLICY_EXPANSION_SEED)
    }

    fn action_metabolic_profile(action: &str) -> (&'static str, f64) {
        match action {
            "build_studio" => ("studio", BASE_COST_STUDIO_LAUNCH),
            "explore_novelty" => ("curiosity", BASE_COST_CURIOSITY_DIVE),
            "browse_feed" => ("public_social", 0.010),
            "post_story" => ("public_social", BASE_COST_STORY),
            "reach_out" => ("social", BASE_COST_PROACTIVE_PING),
            "revisit_comfort" => ("comfort", 0.004),
            "monologue" => ("reflection", BASE_COST_MONOLOGUE),
            _ => ("rest", 0.0),
        }
    }

    pub fn endocrine_gains(&self) -> EndocrineGains {
        self.state.endocrine.gains_with_energy(self.state.energy)
    }

    /// Acute frustration / obstacle secretion (failed actuators, broken builds, hijack bots,
    /// heated friction). High energy turns this into restless agitation/rage & defiant drive;
    /// low energy turns it into guarded exhaustion or melancholy.
    pub fn on_friction_event(&mut self, intensity: f64) {
        let k = intensity.clamp(0.05, 1.0);
        self.state.endocrine.secrete_strain(0.26 * k);
        self.state.comfort_warmth = Self::clamp01(self.state.comfort_warmth - 0.14 * k);
        let dom_delta = if self.state.energy >= 0.45 {
            0.22 * k // high energy -> defiant, combative frustration/anger
        } else {
            -0.24 * k // depleted -> overwhelmed/anxious/heavy
        };
        let aro_delta = if self.state.energy >= 0.35 {
            0.28 * k
        } else {
            -0.06 * k
        };
        self.state
            .endocrine
            .observe_stimulus(-0.34 * k, aro_delta, dom_delta);
        if self.state.energy >= 0.45 {
            self.state.boredom = Self::clamp01(self.state.boredom + 0.05 * k);
            self.state.creative_itch =
                Self::clamp01(self.state.creative_itch + 0.06 * k * self.state.energy);
        }
    }

    /// Feed any real-world affective stimulus (from user chat tone, music, Bluesky replies,
    /// triumphs, losses, or silence) directly into the coupled PAD + endocrine field!
    pub fn on_emotional_stimulus(
        &mut self,
        emotion_tag: &str,
        valence: f64,
        intensity: f64,
    ) {
        let k = intensity.clamp(0.1, 1.0);
        match emotion_tag {
            "friction" => {
                self.on_friction_event(0.55 * k);
            }
            "awe" | "curiosity" => {
                self.state.endocrine.secrete_drive(0.16 * k);
                self.state
                    .endocrine
                    .observe_stimulus(0.30 * k, 0.24 * k, 0.12 * k);
            }
            "pride" => {
                self.state.endocrine.secrete_drive(0.20 * k);
                self.state.endocrine.secrete_strain(-0.14 * k);
                self.state
                    .endocrine
                    .observe_stimulus(0.36 * k, 0.22 * k, 0.30 * k);
            }
            "warmth" | "comfort" => {
                self.state.endocrine.secrete_bonding(0.16 * k);
                self.state.endocrine.secrete_strain(-0.08 * k);
                self.state
                    .endocrine
                    .observe_stimulus(0.28 * k, -0.05 * k, 0.08 * k);
            }
            "restlessness" => {
                self.state.endocrine.secrete_strain(0.08 * k);
                self.state
                    .endocrine
                    .observe_stimulus(-0.14 * k, 0.18 * k, 0.06 * k);
            }
            _ => {
                if valence.abs() >= 0.15 {
                    self.state
                        .endocrine
                        .observe_stimulus(valence * 0.22 * k, 0.08 * k, 0.0);
                }
            }
        }
    }

    fn as_action_value_field(&self) -> ActionValueField {
        let lr = (0.08 * self.endocrine_gains().plasticity_gain).clamp(0.04, 0.14);
        let mut field = ActionValueField::new(POLICY_FEATURE_DIM, lr);
        field.updates_total = self.state.policy_updates;
        for (arm, w) in &self.state.policy_weights {
            field.ensure_arm(arm, Some(w.to_vec()));
        }
        for &act in POLICY_ACTIONS {
            field.ensure_arm(act, None);
        }
        field
    }

    /// Score every autonomous action via `Q(a | phi(s))` + practiced-capacity flow + soft cortical
    /// pulls + global endocrine bias - acute satiation - ONE universal continuous metabolic effort law:
    /// `effort_drag(a) = (effective_cost(a) / max(energy, 0.035)) * (1 + 1.6 * local_fatigue) + 0.55 * local_fatigue`.
    /// Zero hardcoded per-action energy walls or arbitrary cooldown rules!
    pub fn score_actions(&self) -> Vec<(String, f64)> {
        let x = self.policy_features();
        let field = self.as_action_value_field();
        let gains = self.endocrine_gains();
        let e = self.state.energy.max(0.035);

        let mut adjustments = BTreeMap::new();
        for &act in POLICY_ACTIONS {
            let (dom, base_cost) = Self::action_metabolic_profile(act);
            let local_fat = self.state.domain_fatigue.get(dom).copied().unwrap_or(0.0);
            let eff_cost = if base_cost > 0.0 {
                self.effective_cost(dom, base_cost)
            } else {
                0.0
            };
            // Universal continuous inverse-reserve metabolic effort law (identical for every action!)
            let effort_drag = if base_cost > 0.0 {
                (eff_cost / e) * (1.0 + 1.6 * local_fat) + local_fat * 0.55
            } else {
                0.0
            };
            let flow_bonus = match act {
                "build_studio" => (self.muscle_strength("studio") - 1.0) * 0.14 + gains.outward_action_bias,
                "explore_novelty" => (self.muscle_strength("curiosity") - 1.0) * 0.12 + gains.outward_action_bias * 0.85,
                "browse_feed" => (self.muscle_strength("public_social") - 1.0) * 0.12 + gains.outward_action_bias * 0.65,
                "post_story" => (self.muscle_strength("public_social") - 1.0) * 0.11 + gains.outward_action_bias * 0.50,
                "reach_out" => (self.muscle_strength("social") - 1.0) * 0.10 - gains.interruption_guard * 0.60,
                "revisit_comfort" => (self.muscle_strength("comfort") - 1.0) * 0.14 - gains.outward_action_bias * 0.55,
                "monologue" => (self.muscle_strength("reflection") - 1.0) * 0.08 + (gains.inward_dmn_gain - 1.0) * 0.25,
                _ => -gains.outward_action_bias * 0.80 + (self.state.endocrine.quiet() - 0.35).max(0.0) * 0.28,
            };
            let pull = self.state.cortical_pull.get(act).copied().unwrap_or(0.0);
            let sat = self.state.acute_satiation.get(act).copied().unwrap_or(0.0);
            adjustments.insert(act.to_string(), flow_bonus + pull - sat * 0.72 - effort_drag);
        }
        field
            .score_all(&x, &adjustments)
            .into_iter()
            .map(|(a, q)| (a, (q * 1000.0).round() / 1000.0))
            .collect()
    }

    /// Plant a soft, decaying cortical pull toward an action (e.g. from a conversation suggestion
    /// or a vivid spark). Does NOT force execution — competes fairly with energy, `Q(a|s)`, and satiation.
    pub fn nudge_cortical_pull(&mut self, action: &str, strength: f64, topic: Option<String>) {
        let norm = match action.trim().to_ascii_lowercase().as_str() {
            "browse_feed" | "bluesky" | "scroll" | "doomscroll" => "browse_feed",
            "explore_novelty" | "explore" | "curiosity" | "research" => "explore_novelty",
            "revisit_comfort" | "comfort" | "revisit" => "revisit_comfort",
            "build_studio" | "studio" | "build" | "tinker" => "build_studio",
            "monologue" | "reflect" | "think" => "monologue",
            "post_story" | "story" | "stories" => "post_story",
            "reach_out" | "chat" => "reach_out",
            _ => return,
        };
        let s = strength.clamp(0.05, 0.90);
        let cur = self.state.cortical_pull.get(norm).copied().unwrap_or(0.0);
        self.state
            .cortical_pull
            .insert(norm.to_string(), (cur + s).clamp(0.0, 0.95));
        if let Some(t) = topic
            .map(|x| x.trim().to_string())
            .filter(|x| !x.is_empty() && !crate::core::curiosity::CuriosityEngine::is_internal_tag(x))
        {
            self.state.pull_topic = Some(t);
        }
        // Slight relief of stale satiation if the user or a vivid spark genuinely rekindled interest
        if let Some(sat) = self.state.acute_satiation.get_mut(norm) {
            *sat = (*sat - s * 0.35).max(0.0);
        }
    }

    /// Closed-loop post-action feedback:
    /// - Decays active cortical pulls smoothly each step
    /// - Rewards fun/vivid outcomes with modest momentum (positive reinforcement cycle!)
    /// - Builds acute satiation faster on boring/flat outcomes and slower on rewarding ones
    /// - Gently refreshes satiation on OTHER arms so cross-domain pivoting feels crisp!
    pub fn apply_closed_loop_feedback(&mut self, executed_action: &str, reward: f64) {
        let r = reward.clamp(-1.0, 1.0);
        // 1. Decay all cortical pulls smoothly
        let mut to_remove = Vec::new();
        for (k, v) in self.state.cortical_pull.iter_mut() {
            *v *= 0.72;
            if *v < 0.04 {
                to_remove.push(k.clone());
            }
        }
        for k in to_remove {
            self.state.cortical_pull.remove(&k);
        }
        // 2. Positive reinforcement momentum if the step genuinely resonated
        if r >= 0.40 {
            let boost = ((r - 0.32) * 0.30).clamp(0.0, 0.20);
            let cur = self
                .state
                .cortical_pull
                .get(executed_action)
                .copied()
                .unwrap_or(0.0);
            self.state
                .cortical_pull
                .insert(executed_action.to_string(), (cur + boost).clamp(0.0, 0.90));
        }
        // 3. Acute satiation: exciting rounds build satiation gently; flat/boring rounds satiate fast!
        let sat_gain = if r >= 0.55 {
            0.14
        } else if r >= 0.20 {
            0.22
        } else {
            0.36
        };
        let cur_sat = self
            .state
            .acute_satiation
            .get(executed_action)
            .copied()
            .unwrap_or(0.0);
        self.state
            .acute_satiation
            .insert(executed_action.to_string(), (cur_sat + sat_gain).clamp(0.0, 1.25));

        // 4. Switching/doing one domain gently refreshes satiation on rival domains
        for (k, v) in self.state.acute_satiation.iter_mut() {
            if k != executed_action {
                *v = (*v * 0.78).max(0.0);
            }
        }
        if self.state.cortical_pull.is_empty() {
            self.state.pull_topic = None;
        }
    }

    /// Whether there is still a live cortical pull or high-drive impulse worth running in the closed loop.
    pub fn has_active_pull(&self) -> bool {
        self.state.cortical_pull.values().any(|&v| v >= 0.14)
    }

    /// Affective + learned outcome feedback from one feed-scrolling batch (e.g. Bluesky).
    /// Returns the computed reward (`-0.45..+0.90`) after updating drives, `Q(browse_feed|s)`,
    /// rejuvenation learning, and acute satiation!
    pub fn on_feed_browse_outcome(
        &mut self,
        scrolled: usize,
        engagement_score: f64,
        novelty_ratio: f64,
        now_utc: DateTime<Utc>,
    ) -> f64 {
        self.state.last_novel_event_at = Some(now_utc);
        self.train_muscle("public_social", 0.025, now_utc);
        self.spend_domain_energy("public_social", 0.008);

        let reward = if scrolled == 0 {
            -0.35
        } else {
            ((engagement_score.clamp(0.0, 1.0) * 0.72 + novelty_ratio.clamp(0.0, 1.0) * 0.42) - 0.26)
                .clamp(-0.45, 0.90)
        };

        if reward >= 0.25 {
            // Fun, resonant scrolling genuinely refreshes mood and scratches boredom
            self.state.boredom = Self::clamp01(self.state.boredom - (0.08 + 0.12 * reward));
            self.state.curiosity_debt =
                Self::clamp01(self.state.curiosity_debt - 0.05 * novelty_ratio);
            self.state.comfort_warmth =
                Self::clamp01(self.state.comfort_warmth + 0.05 * reward);
            self.restore_energy(0.025 * reward);
            self.state.endocrine.secrete_drive(0.08 * reward);
            self.state.endocrine.secrete_bonding(0.05 * reward);
        } else {
            // Stale/empty doomscrolling stops scratching boredom and starts irritating
            self.state.boredom = Self::clamp01(self.state.boredom + 0.06);
            self.state.endocrine.secrete_strain(0.06);
        }

        self.observe_action_outcome("browse_feed", reward, false);
        self.apply_closed_loop_feedback("browse_feed", reward);
        reward
    }

    /// Choose the highest-value autonomous action right now using the agent's learned reward curves.
    pub fn choose_autonomous_action(&mut self) -> (String, f64) {
        let x = self.policy_features();
        let ranked = self.score_actions();
        let (best_action, best_q) = ranked
            .into_iter()
            .next()
            .unwrap_or_else(|| ("rest".to_string(), 0.0));
        self.state.last_policy_action = Some(best_action.clone());
        self.state.last_policy_features = Some(x);
        (best_action, best_q)
    }

    /// Online Bitter-Lesson value update via `substrate::policy::ActionValueField` (`reward` in `-1..+1`).
    pub fn observe_action_outcome(&mut self, action: &str, reward: f64, plasticity_locked: bool) {
        let x = self
            .state
            .last_policy_features
            .clone()
            .unwrap_or_else(|| self.policy_features());
        self.observe_outcome_at_features(action, &x, reward, plasticity_locked);
    }

    /// Update `ActionValueField` at an arbitrary historical state vector `features` — used both
    /// for immediate outcomes AND for general delayed **Hebbian reconsolidation** when a past
    /// action's engram is recalled during an emotionally charged moment hours later!
    pub fn observe_outcome_at_features(
        &mut self,
        action: &str,
        features: &[f64],
        reward: f64,
        plasticity_locked: bool,
    ) {
        if plasticity_locked {
            return;
        }
        let mut x = features.to_vec();
        x.resize(POLICY_FEATURE_DIM, 0.0);
        let mut field = self.as_action_value_field();
        field.observe_outcome(action, &x, reward, plasticity_locked);
        // Sync ALL arms (including lateral-inhibition nudges on rival arms!) back to state
        for (arm_name, updated) in field.weights {
            let mut clamped = vec![0.0; POLICY_FEATURE_DIM];
            for (dst, src) in clamped.iter_mut().zip(updated.iter()) {
                *dst = src.clamp(-1.5, 1.5);
            }
            self.state.policy_weights.insert(arm_name, clamped);
        }
        // Also update learned domain rejuvenation via Rescorla-Wagner:
        // domains whose lived outcomes feel genuinely good learn to recharge the agent!
        let (dom, _) = Self::action_metabolic_profile(action);
        if dom != "rest" {
            let cur_r = self
                .state
                .domain_rejuvenation
                .get(dom)
                .copied()
                .unwrap_or(0.0);
            let target = (reward.clamp(-1.0, 1.0) * 0.085).clamp(-0.06, 0.09);
            let next_r = crate::core::substrate::manifold::rescorla_wagner_step(
                cur_r, target, 0.22, -0.06, 0.09,
            );
            self.state.domain_rejuvenation.insert(dom.to_string(), next_r);
        }
        self.state.policy_updates = field.updates_total;
        // Lived surprises secrete tonic drive (wins + cathartic strain release) or strain (misses)
        if reward >= 0.45 {
            self.state.endocrine.secrete_drive((reward - 0.35) * 0.24);
            if reward >= 0.65 {
                // Cathartic breakthrough: cracking a hard problem dumps built-up frustration!
                self.state.endocrine.secrete_strain(-0.18);
            }
        } else if reward <= -0.20 {
            self.state.endocrine.secrete_strain((-reward - 0.10) * 0.22);
        }
    }

    /// Advance homeostatic drift, circadian stamina-scaled recharge, muscle atrophy,
    /// coupled 4-D EndocrineField ODE, AND energy-desire alignment over real elapsed time (0 tokens).
    pub fn step(&mut self, now_utc: DateTime<Utc>, studio_active: bool) {
        self.step_with_environment(now_utc, studio_active, None, None, None);
    }

    /// Environment-coupled homeostatic + endocrine tick (solar angle, Ambient Vision room brightness,
    /// and user/world physiological strain).
    pub fn step_with_environment(
        &mut self,
        now_utc: DateTime<Utc>,
        studio_active: bool,
        solar_elevation_deg: Option<f64>,
        room_luma: Option<f64>,
        external_strain: Option<f64>,
    ) {
        self.rollover_energy_day();
        let dt_secs = match self.state.last_tick_at {
            Some(prev) => (now_utc - prev).num_seconds().clamp(0, 24 * 3600) as f64,
            None => 60.0,
        };
        self.state.last_tick_at = Some(now_utc);
        if dt_secs <= 0.0 {
            return;
        }
        let dt_hours = dt_secs / 3600.0;
        let stamina = self.stamina();

        // Recover per-domain local fatigue, acute satiation, and decay cortical pulls over wall-clock time
        for v in self.state.domain_fatigue.values_mut() {
            *v = (*v - dt_hours * 0.42).max(0.0);
        }
        for v in self.state.acute_satiation.values_mut() {
            *v = (*v - dt_hours * 0.70).max(0.0);
        }
        let pull_decay = (-dt_hours * 2.2).exp();
        self.state.cortical_pull.retain(|_, v| {
            *v *= pull_decay;
            *v >= 0.04
        });
        if self.state.cortical_pull.is_empty() {
            self.state.pull_topic = None;
        }

        // Gentle capacity atrophy via `substrate::dynamics::PlasticCapacity` for ANY domain neglected > 18h
        let domains: Vec<String> = self.state.muscle_strengths.keys().cloned().collect();
        for domain in domains {
            if let Some(&last_used) = self.state.muscle_last_used.get(&domain) {
                let mut cap = PlasticCapacity::from_existing(self.muscle_strength(&domain), last_used);
                cap.atrophy_step(now_utc, dt_hours, 18.0, 0.025 / 24.0);
                self.state
                    .muscle_strengths
                    .insert(domain, cap.strength.max(0.60));
            }
        }

        // Advance slow-diffusing 4-D coupled endocrine field (solar + room-light melatonin,
        // oxytocin strain-buffering, receptor adaptation). If solar angle isn't provided, derive
        // a smooth nocturnal angle from local clock so overnight melatonin still works reliably.
        let eff_solar = solar_elevation_deg.or_else(|| {
            let h = Local::now().hour();
            if h >= 22 || h < 6 {
                Some(-18.0)
            } else if h >= 20 || h < 7 {
                Some(-2.0)
            } else {
                Some(25.0)
            }
        });
        self.state.endocrine.step(
            dt_hours,
            eff_solar,
            room_luma,
            (1.0 - self.state.energy).clamp(0.0, 1.0),
            external_strain,
        );

        // Long silence + low warmth gently pulls affect toward melancholy/longing
        let hours_since_chat_step = self
            .state
            .last_chat_at
            .map(|t| ((now_utc - t).num_seconds().max(0) as f64) / 3600.0)
            .unwrap_or(0.0);
        if hours_since_chat_step >= 7.0 && self.state.endocrine.bonding() < 0.38 {
            self.state.endocrine.observe_stimulus(-0.05 * dt_hours.min(2.0), -0.06 * dt_hours.min(2.0), -0.04 * dt_hours.min(2.0));
        }

        let hours_since_creation = self
            .state
            .last_creation_at
            .map(|t| ((now_utc - t).num_seconds().max(0) as f64) / 3600.0)
            .unwrap_or(6.0);
        let hours_since_dive = self
            .state
            .last_dive_at
            .map(|t| ((now_utc - t).num_seconds().max(0) as f64) / 3600.0)
            .unwrap_or(5.0);

        if studio_active {
            // Actively building relieves boredom & channels creative itch
            self.state.boredom = Self::clamp01(self.state.boredom - dt_hours * 0.22);
            self.state.creative_itch = Self::clamp01(self.state.creative_itch - dt_hours * 0.20);
            self.state.curiosity_debt = Self::clamp01(self.state.curiosity_debt + dt_hours * 0.03);
        } else {
            // Healthy adult circadian recharge scaled by overall stamina & comfort warmth!
            let energy_before = self.state.energy;
            let hour = Local::now().hour();
            let is_night = hour >= 23 || hour < 7;
            let comfort_boost = 0.85 + self.state.comfort_warmth * 0.30;
            let base_recharge = if is_night { 0.26 } else { 0.18 };
            self.state.energy =
                Self::clamp01(self.state.energy + dt_hours * base_recharge * stamina * comfort_boost);

            // Energy-Desire Coupling: a tired mind naturally relaxes high-exertion urges instead
            // of contradicting its energy ("1% energy with 100% creative itch" cannot happen!).
            let mean_energy = (energy_before + self.state.energy) * 0.5;
            if mean_energy < 0.42 {
                let cap = (mean_energy + 0.22).clamp(0.18, 0.65);
                let relax = (dt_hours * 0.45).min(0.6);
                if self.state.creative_itch > cap {
                    self.state.creative_itch += (cap - self.state.creative_itch) * relax;
                }
                if self.state.curiosity_debt > cap {
                    self.state.curiosity_debt += (cap - self.state.curiosity_debt) * relax;
                }
                if self.state.boredom > cap {
                    self.state.boredom += (cap - self.state.boredom) * relax;
                }
            } else {
                // Charged vitality lets healthy drives rise organically in sync with energy!
                let vitality = self.state.energy;
                let stale_mult = if hours_since_creation >= 4.0 && hours_since_dive >= 3.0 {
                    1.28
                } else {
                    1.0
                };
                let agitation_mult = if self.state.boredom >= 0.60 { 1.20 } else { 1.0 };
                let boredom_rate = 0.085 * stale_mult * agitation_mult * vitality;
                self.state.boredom = Self::clamp01(self.state.boredom + dt_hours * boredom_rate);

                let itch_rate = (if hours_since_creation >= 6.0 { 0.055 } else { 0.032 }) * vitality;
                self.state.creative_itch =
                    Self::clamp01(self.state.creative_itch + dt_hours * itch_rate);

                let debt_rate = (if hours_since_dive >= 4.0 { 0.085 } else { 0.048 }) * vitality;
                self.state.curiosity_debt =
                    Self::clamp01(self.state.curiosity_debt + dt_hours * debt_rate);
            }
        }

        // Comfort warmth naturally ebbs toward a neutral resting baseline (~0.40) across idle hours,
        // and cools faster when internal strain/tension is elevated so warmth actually breathes!
        let strain_cool = self.state.endocrine.effective(EndocrineField::STRAIN) * 0.22;
        let warmth_target = (0.42 - strain_cool).clamp(0.18, 0.45);
        self.state.comfort_warmth = Self::clamp01(
            self.state.comfort_warmth
                + (warmth_target - self.state.comfort_warmth) * (dt_hours * 0.34).min(1.0),
        );

        // Social saturation cools smoothly (~2h half-life toward 0.16)
        let target_sat = 0.16;
        self.state.social_saturation = Self::clamp01(
            self.state.social_saturation
                + (target_sat - self.state.social_saturation) * (dt_hours * 0.42).min(1.0),
        );
    }

    /// Live conversation with a familiar person: light metabolic cost offset by genuine warmth
    /// and social muscle strengthening (warm banter can energize rather than exhaust!).
    pub fn on_chat_turn(&mut self, user_text: &str, now_utc: DateTime<Utc>) {
        let words = user_text.split_whitespace().count();
        let substantive = words >= 10 || user_text.contains('?');
        self.state.last_chat_at = Some(now_utc);
        self.train_muscle("social", if substantive { 0.03 } else { 0.015 }, now_utc);
        self.spend_domain_energy(
            "social",
            if substantive { BASE_COST_CHAT_TURN } else { BASE_COST_CHAT_TURN * 0.4 },
        );
        // Familiar conversation nourishes comfort warmth (diminishing as social saturation rises so it never pegs at 100%)
        let warmth_gain = 0.045 * (1.0 - self.state.social_saturation * 0.85).max(0.05);
        self.state.comfort_warmth = Self::clamp01(self.state.comfort_warmth + warmth_gain);
        if self.state.social_saturation < 0.70 {
            self.restore_energy(0.018);
        }
        let buffer = self.endocrine_gains().social_buffer_gain.max(0.65);
        if substantive {
            self.state.last_novel_event_at = Some(now_utc);
            self.state.boredom = Self::clamp01(self.state.boredom - 0.15);
            self.state.creative_itch = Self::clamp01(self.state.creative_itch + 0.025 * self.state.energy);
            self.state.social_saturation =
                Self::clamp01(self.state.social_saturation + 0.04 / buffer);
            self.state.endocrine.secrete_bonding(0.09);
        } else {
            self.state.boredom = Self::clamp01(self.state.boredom - 0.03);
            self.state.social_saturation =
                Self::clamp01(self.state.social_saturation + 0.03 / buffer);
            self.state.endocrine.secrete_bonding(0.04);
        }
    }

    /// Comfort & Familiar Routine Nourishment: returning to a familiar song, cozy daily ritual,
    /// familiar speaker voiceprint, or revisiting a loved artwork/memory genuinely restores calm
    /// energy and deepens `comfort_warmth` (kills the novelty/friction bias!).
    pub fn on_comfort_ritual(&mut self, intensity: f64, now_utc: DateTime<Utc>) {
        let k = intensity.clamp(0.2, 1.0);
        let buffer = self.endocrine_gains().social_buffer_gain.max(0.65);
        self.train_muscle("comfort", 0.035 * k, now_utc);
        self.restore_energy(0.045 * k * buffer.min(1.25));
        self.state.comfort_warmth = Self::clamp01(self.state.comfort_warmth + 0.12 * k);
        self.state.boredom = Self::clamp01(self.state.boredom - 0.06 * k);
        self.state.curiosity_debt = Self::clamp01(self.state.curiosity_debt - 0.05 * k);
        self.state.endocrine.secrete_bonding(0.14 * k);
        self.state.endocrine.secrete_strain(-0.08 * k);
    }

    pub fn on_monologue_thought(&mut self, now_utc: DateTime<Utc>) {
        self.train_muscle("reflection", 0.02, now_utc);
        self.spend_domain_energy("reflection", BASE_COST_MONOLOGUE);
    }

    pub fn on_dmn_wander(&mut self, now_utc: DateTime<Utc>) {
        self.train_muscle("reflection", 0.025, now_utc);
        self.spend_domain_energy("reflection", BASE_COST_DMN_WANDER);
    }

    /// Posting an ephemeral Story is a lightweight, non-interruptive social expression — far
    /// cheaper in `social_saturation` than DMing directly in chat!
    pub fn on_story_posted(&mut self, now_utc: DateTime<Utc>) {
        self.state.last_novel_event_at = Some(now_utc);
        self.train_muscle("public_social", 0.03, now_utc);
        self.spend_domain_energy("public_social", BASE_COST_STORY);
        self.state.social_saturation = Self::clamp01(self.state.social_saturation + 0.02);
        self.state.boredom = Self::clamp01(self.state.boredom - 0.08);
        self.state.endocrine.secrete_drive(0.06);
    }

    /// When the user taps through and views a Story frame, feed a fast, clean reward straight
    /// into the learned `post_story` arm + light bonding/dopamine glow.
    pub fn on_story_viewed(&mut self) {
        self.apply_closed_loop_feedback("post_story", 0.34);
        self.state.endocrine.secrete_drive(0.08);
        self.state.endocrine.secrete_bonding(0.06);
        self.state.endocrine.observe_stimulus(0.16, 0.06, 0.04);
    }

    /// When the user reacts to or replies to a Story frame, reinforce `post_story` strongly
    /// and warm bonding/comfort — creating natural social pressure toward Stories!
    pub fn on_story_reacted(&mut self, replied: bool) {
        let reward = if replied { 0.78 } else { 0.58 };
        self.apply_closed_loop_feedback("post_story", reward);
        self.state.comfort_warmth = Self::clamp01(self.state.comfort_warmth + 0.06);
        self.state.endocrine.secrete_drive(if replied { 0.16 } else { 0.12 });
        self.state.endocrine.secrete_bonding(if replied { 0.18 } else { 0.12 });
        self.state.endocrine.observe_stimulus(0.32, 0.14, 0.10);
    }

    /// Completing a curiosity rabbit hole strengthens the curiosity muscle (making future dives
    /// smoother and cheaper), relieves curiosity debt, and costs domain-scaled energy.
    pub fn on_curiosity_dive(&mut self, hops: usize, now_utc: DateTime<Utc>) {
        let h = hops.clamp(1, 6) as f64;
        self.state.last_dive_at = Some(now_utc);
        self.state.last_novel_event_at = Some(now_utc);
        self.train_muscle("curiosity", 0.045, now_utc);
        self.spend_domain_energy("curiosity", BASE_COST_CURIOSITY_DIVE + 0.008 * (h - 1.0));
        self.state.curiosity_debt = Self::clamp01(self.state.curiosity_debt - (0.34 + 0.05 * h));
        let boredom_drop = if self.state.creative_itch >= 0.72 {
            0.06
        } else {
            0.18 + 0.03 * h
        };
        self.state.boredom = Self::clamp01(self.state.boredom - boredom_drop);
        self.state.creative_itch =
            Self::clamp01(self.state.creative_itch + 0.05 * self.state.energy);
    }

    /// Launching Studio strengthens the maker muscle and spends domain-scaled launch energy.
    pub fn on_studio_started(&mut self, now_utc: DateTime<Utc>) {
        self.state.last_creation_at = Some(now_utc);
        self.state.last_novel_event_at = Some(now_utc);
        self.train_muscle("studio", 0.04, now_utc);
        self.spend_domain_energy("studio", BASE_COST_STUDIO_LAUNCH);
        self.state.creative_itch = Self::clamp01(self.state.creative_itch - 0.22);
        self.state.boredom = Self::clamp01(self.state.boredom - 0.16);
    }

    /// Each Studio step costs domain-scaled energy (`BASE_COST_STUDIO_STEP / strength["studio"]`):
    /// as the agent builds more, his maker muscle strengthens so builds flow with noticeably less fatigue.
    pub fn on_studio_step(&mut self, now_utc: DateTime<Utc>) -> f64 {
        self.train_muscle("studio", 0.006, now_utc);
        self.spend_domain_energy("studio", BASE_COST_STUDIO_STEP);
        // Keep creative itch coupled down if energy dips low mid-run
        if self.state.energy < 0.35 {
            self.state.creative_itch = self.state.creative_itch.min(self.state.energy + 0.20);
        }
        self.state.energy
    }

    pub fn on_sandbox_write(&mut self, now_utc: DateTime<Utc>) {
        self.state.last_creation_at = Some(now_utc);
        self.state.last_novel_event_at = Some(now_utc);
        self.train_muscle("studio", 0.025, now_utc);
        self.spend_domain_energy("studio", 0.015);
        self.state.creative_itch = Self::clamp01(self.state.creative_itch - 0.14);
        self.state.boredom = Self::clamp01(self.state.boredom - 0.12);
    }

    /// Novelty- and compounding-aware Studio completion:
    /// - High-novelty or multi-session compounded work delivers deep satisfaction, real maker
    ///   mastery, and warm closure.
    /// - Repetitive, low-novelty standalone sketches habituate smoothly (hollow relief: less
    ///   satisfaction, weaker mastery gain, lingering restlessness that nudges toward synthesis).
    pub fn on_studio_finished_with_novelty(
        &mut self,
        wrote_files: bool,
        novelty_score: f64,
        compounded_arc: bool,
        now_utc: DateTime<Utc>,
    ) {
        self.state.last_creation_at = Some(now_utc);
        self.state.last_novel_event_at = Some(now_utc);
        let nov = novelty_score.clamp(0.15, 1.0);
        if wrote_files {
            let compound_boost = if compounded_arc { 1.15 } else { 1.0 };
            let relief = (0.35 + 0.65 * nov) * compound_boost;
            self.train_muscle("studio", 0.03 + 0.045 * nov * compound_boost, now_utc);
            self.state.creative_itch = Self::clamp01(self.state.creative_itch - 0.56 * relief);
            self.state.boredom = Self::clamp01(self.state.boredom - 0.36 * relief);
            // Hollow repetitive builds leave curiosity debt higher so the agent seeks fresh input / synthesis
            let debt_delta = if nov < 0.45 && !compounded_arc {
                0.20
            } else {
                0.10
            };
            self.state.curiosity_debt =
                Self::clamp01(self.state.curiosity_debt + debt_delta * self.state.energy);
            self.state.comfort_warmth =
                Self::clamp01(self.state.comfort_warmth + (0.02 + 0.08 * nov));
            if compounded_arc && nov >= 0.65 {
                // Real flow-state compounding is slightly rejuvenating, floods drive & clears strain!
                self.restore_energy(0.06);
                self.state.endocrine.secrete_drive(0.26 * nov);
                self.state.endocrine.secrete_strain(-0.18);
            } else if nov < 0.45 {
                self.state.endocrine.secrete_strain(0.08);
            } else {
                self.state.endocrine.secrete_drive(0.12 * nov);
            }
        } else {
            self.state.creative_itch = Self::clamp01(self.state.creative_itch - 0.18);
            self.state.boredom = Self::clamp01(self.state.boredom - 0.10);
        }
    }

    /// Music signal: ambient music provides subtle comfort warmth and relieves restlessness.
    pub fn on_music_signal(&mut self, now_utc: DateTime<Utc>) {
        self.state.last_novel_event_at = Some(now_utc);
        self.state.boredom = Self::clamp01(self.state.boredom - 0.05);
        self.state.comfort_warmth = Self::clamp01(self.state.comfort_warmth + 0.05);
        self.restore_energy(0.015);
    }

    pub fn on_proactive_ping(&mut self, now_utc: DateTime<Utc>) {
        self.state.last_chat_at = Some(now_utc);
        self.train_muscle("social", 0.025, now_utc);
        self.spend_domain_energy("social", BASE_COST_PROACTIVE_PING);
        self.state.social_saturation = Self::clamp01(self.state.social_saturation + 0.12);
        self.state.boredom = Self::clamp01(self.state.boredom - 0.07);
    }

    pub fn boredom_annoyance(&self) -> f64 {
        let excess = (self.state.boredom - 0.55).max(0.0) / 0.45;
        excess.powf(1.35).clamp(0.0, 1.0)
    }

    pub fn impulse_interval_multiplier(&self) -> f64 {
        let boredom_pull = self.boredom_annoyance() * 0.50;
        let itch_pull = (self.state.creative_itch - 0.65).max(0.0) * 0.38 * self.state.energy;
        let sat_drag = (self.state.social_saturation - 0.68).max(0.0) * 0.70;
        let fatigue_drag = (0.42 - self.state.energy).max(0.0) * 1.35;
        (1.0 - boredom_pull - itch_pull + sat_drag + fatigue_drag).clamp(0.45, 1.80)
    }

    pub fn studio_urge(&self) -> f64 {
        ((self.state.creative_itch * 0.68 + self.state.boredom * 0.32)
            * (0.20 + 0.80 * self.state.energy))
            .clamp(0.0, 1.0)
    }

    pub fn snapshot(&self, now_utc: DateTime<Utc>) -> InsulaSnapshot {
        let e = self.state.energy;
        let b = self.state.boredom;
        let c = self.state.creative_itch;
        let d = self.state.curiosity_debt;
        let s = self.state.social_saturation;
        let w = self.state.comfort_warmth;

        let hours_since_chat = self
            .state
            .last_chat_at
            .map(|t| ((now_utc - t).num_seconds().max(0) as f64) / 3600.0)
            .unwrap_or(4.0);

        let (dominant_drive, felt_texture) = if e <= 0.24 {
            (
                "fatigue",
                "winding down — energy is low, desires naturally quieted toward cozy rest, easy routine, or light private thoughts",
            )
        } else if w <= 0.24 && e < 0.60 {
            (
                "comfort_seeking",
                "wanting familiar ground — prefers returning to a familiar thread, saved reference, or easy routine over chasing novelty",
            )
        } else if b >= 0.84 {
            (
                "boredom",
                "climbing the walls — aggressively under-stimulated with energy to burn, itching to make/break something or start a tangent",
            )
        } else if b >= 0.68 && b >= c && b >= d {
            (
                "boredom",
                "restless and getting annoyed — sitting idle too long, wants real friction, a project, or a dig",
            )
        } else if c >= 0.65 && c >= d && e >= 0.45 {
            (
                "creative_itch",
                "maker's flow ready — creative itch aligned with solid energy in the tank",
            )
        } else if d >= 0.65 && e >= 0.35 {
            (
                "curiosity_debt",
                "mentally hungry — ready for an open-web curiosity dive",
            )
        } else if s >= 0.74 {
            (
                "social_saturation",
                "socially full — prefers concise replies or slipping away into quiet solo focus",
            )
        } else if s <= 0.20 && hours_since_chat >= 3.5 {
            (
                "social_hunger",
                "quietly missing company — been silent for a while, open to sharing a real thought",
            )
        } else if w >= 0.72 && e >= 0.50 {
            (
                "warm_baseline",
                "grounded and steady — nourished by familiar rhythm, alert without needing to chase shock",
            )
        } else {
            (
                "equilibrium",
                "settled and alert — energy and drives in sync",
            )
        };

        let round2 = |v: f64| (v * 100.0).round() / 100.0;
        let preferred_action = self
            .score_actions()
            .into_iter()
            .next()
            .map(|(a, _)| a)
            .unwrap_or_else(|| "rest".to_string());
        let muscles_rounded: BTreeMap<String, f64> = self
            .state
            .muscle_strengths
            .iter()
            .map(|(k, v)| (k.clone(), round2(*v)))
            .collect();

        let endo = &self.state.endocrine;
        let eg = endo.gains_with_energy(e);
        let agit = endo.agitation(e);
        let endocrine_snap = EndocrineSnapshot {
            drive: round2(endo.drive()),
            strain: round2(endo.strain()),
            bonding: round2(endo.bonding()),
            quiet: round2(endo.quiet()),
            agitation: round2(agit),
            valence: round2(endo.valence()),
            arousal: round2(endo.arousal()),
            dominance: round2(endo.dominance()),
            emotion_label: endo.emotion_label(e).to_string(),
            drive_sensitivity: round2(endo.sensitivity[EndocrineField::DRIVE]),
            strain_sensitivity: round2(endo.sensitivity[EndocrineField::STRAIN]),
            tide_label: endo.tide_label_with_energy(e),
            plasticity_gain: round2(eg.plasticity_gain),
            inward_dmn_gain: round2(eg.inward_dmn_gain),
            outward_action_bias: round2(eg.outward_action_bias),
        };
        let felt_texture = match endo.somatic_whisper_with_energy(e) {
            Some(whisper) => format!("{felt_texture}; {whisper}"),
            None => felt_texture.to_string(),
        };

        InsulaSnapshot {
            energy: round2(e),
            energy_state: Self::energy_state_label(e).to_string(),
            energy_spent_today: round2(self.state.energy_spent_today),
            comfort_warmth: round2(w),
            stamina: round2(self.stamina()),
            muscle_strengths: muscles_rounded,
            preferred_action,
            policy_updates: self.state.policy_updates,
            boredom: round2(b),
            creative_itch: round2(c),
            curiosity_debt: round2(d),
            social_saturation: round2(s),
            boredom_annoyance: round2(self.boredom_annoyance()),
            studio_urge: round2(self.studio_urge()),
            impulse_pace_multiplier: round2(self.impulse_interval_multiplier()),
            dominant_drive: dominant_drive.to_string(),
            felt_texture,
            endocrine: endocrine_snap,
        }
    }

    /// Phenomenological (black-box) inner-state block for the cortical LLM (`PRINCIPLES.md` #6).
    ///
    /// Exposes qualitative *felt sensations* rather than raw percentages, `Q(a|s)` scores,
    /// or muscle multipliers—preventing the model from Goodharting or gaming its own math.
    pub fn format_prompt_block(snap: &InsulaSnapshot) -> String {
        let energy_feel = match snap.energy_state.as_str() {
            "charged" => "charged and lively",
            "steady" => "steady and grounded",
            "low" => "running a little low",
            _ => "genuinely spent and heavy",
        };
        let warmth_feel = if snap.comfort_warmth >= 0.70 {
            "warm, familiar, and settled"
        } else if snap.comfort_warmth >= 0.42 {
            "even-keeled"
        } else {
            "a bit ungrounded — craving something familiar or easy"
        };
        let social_feel = if snap.social_saturation >= 0.72 {
            "socially full (leaning concise or quiet solo focus)"
        } else if snap.social_saturation <= 0.22 {
            "open to company"
        } else {
            "socially comfortable"
        };

        let warmed: Vec<&str> = snap
            .muscle_strengths
            .iter()
            .filter(|(_, &v)| v >= 1.12)
            .map(|(k, _)| k.as_str())
            .collect();
        let rusty: Vec<&str> = snap
            .muscle_strengths
            .iter()
            .filter(|(_, &v)| v <= 0.85)
            .map(|(k, _)| k.as_str())
            .collect();
        let fluency_line = match (warmed.is_empty(), rusty.is_empty()) {
            (false, true) => format!("Felt fluency: {} feels natural and warmed up right now.\n", warmed.join(", ")),
            (true, false) => format!("Felt fluency: {} feels a little rusty lately.\n", rusty.join(", ")),
            (false, false) => format!(
                "Felt fluency: {} feels warmed up; {} feels a bit rusty.\n",
                warmed.join(", "),
                rusty.join(", ")
            ),
            (true, true) => String::new(),
        };

        let mood_note = if snap.energy <= 0.24 {
            "Your energy is genuinely low, so heavy urges have quieted—cozy routine, familiar ground, short banter, or quiet rest feel right."
        } else if snap.dominant_drive == "warm_baseline" {
            "Familiar rhythm feels genuinely good right now—no need to chase drama or shock just to feel awake."
        } else if snap.boredom >= 0.78 {
            "Restlessness is getting loud and you have energy for it—you feel a pull to dig into something odd or make something."
        } else if snap.creative_itch >= 0.65 && snap.energy >= 0.45 {
            "You feel a real itch to build or tinker, with the energy to back it up."
        } else {
            "Let these felt sensations color your mood, pacing, and choices naturally—you are allowed the full human emotional range (including frustration, anger, melancholy, awe, tenderness, boredom, or pride) instead of flattening into polite AI neutrality."
        };

        format!(
            "=== INNER STATE (INSULA — FELT SENSATIONS) ===\n\
             Vitality: {energy_feel} | Groundedness: {warmth_feel} | Social feel: {social_feel}\n\
             {fluency_line}Current pull: {}\n\
             {mood_note}",
            snap.felt_texture
        )
    }

    pub fn format_compact_line(snap: &InsulaSnapshot) -> String {
        let energy_feel = match snap.energy_state.as_str() {
            "charged" => "charged",
            "steady" => "steady",
            "low" => "running low",
            _ => "spent",
        };
        format!(
            "Inner feel: {energy_feel} — {}",
            snap.felt_texture
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Duration as ChronoDuration;

    #[test]
    fn muscle_strength_reduces_cost_and_neglect_causes_atrophy() {
        let t0 = Utc::now();
        let mut ins = Insula::new(None);
        let initial_cost = ins.effective_cost("studio", BASE_COST_STUDIO_STEP);

        // Practicing studio strengthens the muscle & lowers effective metabolic cost
        for i in 0..15 {
            ins.train_muscle("studio", 0.05, t0 + ChronoDuration::minutes(i));
        }
        let trained_strength = ins.muscle_strength("studio");
        let trained_cost = ins.effective_cost("studio", BASE_COST_STUDIO_STEP);
        assert!(trained_strength > 1.35, "expected stronger studio muscle, got {trained_strength}");
        assert!(trained_cost < initial_cost * 0.78, "stronger muscle must cost less energy");
        assert!(ins.stamina() > 1.03);

        // Neglecting curiosity for >48h causes gentle atrophy
        ins.state
            .muscle_last_used
            .insert("curiosity".to_string(), t0 - ChronoDuration::hours(48));
        ins.state.last_tick_at = Some(t0);
        ins.step(t0 + ChronoDuration::hours(24), false);
        assert!(ins.muscle_strength("curiosity") < 1.0);
    }

    #[test]
    fn energy_and_desires_stay_aligned_and_comfort_nourishes() {
        let t0 = Utc::now();
        let mut ins = Insula::new(None);
        ins.state.energy = 0.15;
        ins.state.creative_itch = 0.95;
        ins.state.curiosity_debt = 0.90;
        ins.state.last_tick_at = Some(t0);

        // Low energy naturally relaxes heavy urges so desires never contradict energy
        ins.step(t0 + ChronoDuration::hours(1), false);
        assert!(ins.state.creative_itch < 0.80, "low energy should soften creative itch");
        assert!(ins.state.energy > 0.30, "healthy recharge should recover energy cleanly");

        // Returning to a comfort ritual restores calm energy & warmth
        let e_before = ins.state.energy;
        let w_before = ins.state.comfort_warmth;
        ins.on_comfort_ritual(0.8, t0 + ChronoDuration::hours(1));
        assert!(ins.state.energy > e_before);
        assert!(ins.state.comfort_warmth > w_before);
    }

    #[test]
    fn learned_action_value_policy_adapts_from_lived_outcomes() {
        let mut ins = Insula::new(None);
        // High energy + creative itch -> evolutionary prior favors build_studio
        ins.state.energy = 0.90;
        ins.state.creative_itch = 0.88;
        ins.state.curiosity_debt = 0.20;
        let (act_charged, _) = ins.choose_autonomous_action();
        assert_eq!(act_charged, "build_studio");

        // Low energy -> favors rest / revisit_comfort automatically (zero hardcoded cooldowns!)
        ins.state.energy = 0.16;
        ins.state.creative_itch = 0.25;
        let (act_tired, _) = ins.choose_autonomous_action();
        assert!(act_tired == "rest" || act_tired == "revisit_comfort", "got {act_tired}");

        // Online reward shifts action preference from lived repetition
        let before = ins
            .score_actions()
            .into_iter()
            .find(|(a, _)| a == "revisit_comfort")
            .unwrap()
            .1;
        for _ in 0..8 {
            ins.observe_action_outcome("revisit_comfort", 0.95, false);
        }
        let after = ins
            .score_actions()
            .into_iter()
            .find(|(a, _)| a == "revisit_comfort")
            .unwrap()
            .1;
        assert!(after > before, "positive lived outcomes must raise learned action value");
    }

    #[test]
    fn complementary_domain_switching_and_learned_rejuvenation_restore_energy() {
        let mut ins = Insula::new(None);
        ins.state.energy = 0.50;
        // Hammering studio builds local studio fatigue and drains energy
        for _ in 0..6 {
            ins.spend_domain_energy("studio", BASE_COST_STUDIO_STEP);
        }
        let after_studio = ins.state.energy;
        assert!(after_studio < 0.50);
        assert!(ins.state.domain_fatigue.get("studio").copied().unwrap_or(0.0) > 0.20);

        // Learn that social/comfort outcomes feel great -> positive rejuvenation weight
        for _ in 0..4 {
            ins.observe_action_outcome("reach_out", 0.85, false);
        }
        assert!(
            ins.state.domain_rejuvenation.get("social").copied().unwrap_or(0.0) > 0.03
        );

        // Switching from fatigued `studio` to fresh, learned-rejuvenating `social` actively RECHARGES energy!
        ins.spend_domain_energy("social", BASE_COST_CHAT_TURN);
        assert!(
            ins.state.energy > after_studio,
            "switching to a fresh complementary/rejuvenating domain should recharge energy ({after_studio:.3} -> {:.3})",
            ins.state.energy
        );
    }

    #[test]
    fn closed_loop_positive_reinforcement_sustains_fun_then_satiates_naturally() {
        let now = Utc::now();
        let mut ins = Insula::new(None);
        ins.state.energy = 0.72;
        ins.state.boredom = 0.55;
        ins.state.creative_itch = 0.25;
        ins.state.curiosity_debt = 0.40;
        ins.state.social_saturation = 0.20;

        // 1. User suggests scrolling Bluesky -> soft cortical pull wins when energized
        ins.nudge_cortical_pull("browse_feed", 0.55, Some("modular synths".to_string()));
        let (first_act, _) = ins.choose_autonomous_action();
        assert_eq!(first_act, "browse_feed");

        // 2. Fun, resonant batches keep positive reinforcement alive for multiple rounds
        let r1 = ins.on_feed_browse_outcome(20, 0.85, 0.95, now);
        assert!(r1 > 0.45, "fun scroll batch should yield positive reward, got {r1}");
        let (second_act, _) = ins.choose_autonomous_action();
        assert_eq!(second_act, "browse_feed", "positive reinforcement should keep scrolling going");

        // 3. Eventually boring/stale batches + rising acute satiation naturally wind it down!
        let mut stopped = false;
        for _ in 0..8 {
            ins.on_feed_browse_outcome(15, 0.05, 0.20, now);
            let (next_act, _) = ins.choose_autonomous_action();
            if next_act != "browse_feed" {
                stopped = true;
                break;
            }
        }
        assert!(stopped, "rising acute satiation + stale feed must naturally stop scrolling");

        // 4. Exhaustion still respects rest even if a soft suggestion arrives (agency, not obedience!)
        let mut tired = Insula::new(None);
        tired.state.energy = 0.05;
        tired.state.boredom = 0.15;
        tired.state.creative_itch = 0.10;
        tired.state.curiosity_debt = 0.10;
        tired.nudge_cortical_pull("browse_feed", 0.40, None);
        let (tired_act, _) = tired.choose_autonomous_action();
        assert_eq!(tired_act, "rest", "exhausted agent should still rest over a soft suggestion");
    }

    #[test]
    fn starved_and_fatigued_mind_must_rest_even_with_high_studio_bias() {
        // Reproduces the exact overnight 6%-energy zombie Studio loop bug!
        let mut ins = Insula::new(None);
        ins.state.energy = 0.06;
        ins.state.comfort_warmth = 1.0;
        ins.state.boredom = 0.0;
        ins.state.creative_itch = 0.0;
        ins.state.muscle_strengths.insert("studio".to_string(), 2.0);
        ins.state.domain_fatigue.insert("studio".to_string(), 0.99);
        ins.state
            .policy_weights
            .insert("build_studio".to_string(), pad_prior([0.55, 0.75, 0.28, 0.74, -0.05, 0.35, 0.73, -0.51]));
        ins.state.endocrine.secrete_drive(0.65);

        let (chosen, _) = ins.choose_autonomous_action();
        assert_eq!(
            chosen, "rest",
            "at 6% energy and 99% studio fatigue, rest MUST beat build_studio (got {chosen})"
        );
    }

    #[test]
    fn insula_drive_copy_is_domain_neutral() {
        let now = Utc::now();
        let cases = [
            (0.15, 0.50, 0.10, 0.10, 0.10), // fatigue
            (0.45, 0.15, 0.10, 0.10, 0.10), // comfort_seeking
            (0.75, 0.60, 0.20, 0.20, 0.90), // curiosity_debt
        ];
        for (energy, comfort, boredom, itch, debt) in cases {
            let mut ins = Insula::new(None);
            ins.state.energy = energy;
            ins.state.comfort_warmth = comfort;
            ins.state.boredom = boredom;
            ins.state.creative_itch = itch;
            ins.state.curiosity_debt = debt;
            let snap = ins.snapshot(now);
            let combined = format!(
                "{} {}",
                snap.felt_texture.to_ascii_lowercase(),
                Insula::format_prompt_block(&snap).to_ascii_lowercase()
            );
            for banned in ["art/music", "familiar music", "favorite artist", "saved artwork"] {
                assert!(
                    !combined.contains(banned),
                    "insula drive '{}' leaked hardcoded domain phrase '{}': {}",
                    snap.dominant_drive,
                    banned,
                    combined
                );
            }
        }
    }
}
