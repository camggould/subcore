use chrono::{DateTime, Local, Timelike, Utc};
use serde::{Deserialize, Serialize};

use crate::schemas::InsulaSnapshot;

// Real finite metabolic energy costs (0.0..1.0 reserve) — creates genuine biological tradeoffs
// instead of arbitrary hardcoded cooldowns.
pub const ENERGY_COST_MONOLOGUE: f64 = 0.015;
pub const ENERGY_COST_DMN_WANDER: f64 = 0.025;
pub const ENERGY_COST_CHAT_TURN: f64 = 0.035;
pub const ENERGY_COST_PROACTIVE_PING: f64 = 0.05;
pub const ENERGY_COST_CURIOSITY_DIVE: f64 = 0.12;
pub const ENERGY_COST_STUDIO_LAUNCH: f64 = 0.10;
pub const ENERGY_COST_STUDIO_STEP: f64 = 0.022;

pub const MIN_ENERGY_FOR_AUTO_STUDIO: f64 = 0.56;
pub const MIN_ENERGY_FOR_CURIOSITY: f64 = 0.22;
pub const MIN_ENERGY_FOR_DMN: f64 = 0.14;
pub const MIN_ENERGY_FOR_PROACTIVE_PING: f64 = 0.18;

fn default_energy() -> f64 {
    0.78
}

/// Zero-token **Insula (Agent-Owned Interoception, Finite Metabolic Energy & Drives)**.
///
/// Completely separate from the user's biometrics: tracks Mote's OWN finite metabolic energy
/// reserve (`energy`) alongside competing drives (`boredom`, `creative_itch`, `curiosity_debt`,
/// `social_saturation`). Every cognitive and creative action costs real energy from one shared
/// pool, while quiet rest and sleep consolidation recharge it — producing natural pacing and
/// real tradeoffs without artificial wall-clock cooldowns.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InsulaState {
    /// Finite metabolic reserve (0.0..1.0). Spent by Studio steps, dives, chats, and impulses;
    /// recharged naturally by quiet rest (faster overnight) and sleep consolidation.
    #[serde(default = "default_energy")]
    pub energy: f64,
    #[serde(default)]
    pub energy_spent_today: f64,
    #[serde(default)]
    pub energy_day: String,
    /// Restlessness / under-stimulation (0.0..1.0). Compounds non-linearly above 0.60
    /// and actively accelerates wake-ups, rabbit holes, and creative/social urges.
    pub boredom: f64,
    /// Maker's tension (0.0..1.0). Builds over hours without building/shipping and spikes
    /// after absorbing inspiring art, essays, or substantive conversations.
    pub creative_itch: f64,
    /// Hunger for fresh external input (0.0..1.0). Builds when Mote hasn't explored outside
    /// art, music, or essays recently.
    pub curiosity_debt: f64,
    /// Conversational fullness (0.0..1.0). High = wants quiet solitude to tinker alone;
    /// low after long silence = mild desire for company / sharing a thought.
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
            boredom: 0.34,
            creative_itch: 0.38,
            curiosity_debt: 0.42,
            social_saturation: 0.30,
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
        Self {
            state: persisted.unwrap_or_default(),
        }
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

    /// Deduct metabolic energy for any cognitive/creative action from the single shared tank.
    pub fn spend_energy(&mut self, cost: f64) {
        self.rollover_energy_day();
        let c = cost.max(0.0);
        self.state.energy = Self::clamp01(self.state.energy - c);
        self.state.energy_spent_today =
            ((self.state.energy_spent_today + c) * 1000.0).round() / 1000.0;
    }

    /// Restore metabolic energy (e.g. from `/dream` sleep consolidation).
    pub fn restore_energy(&mut self, amount: f64) {
        self.state.energy = Self::clamp01(self.state.energy + amount.max(0.0));
    }

    pub fn energy_state_label(energy: f64) -> &'static str {
        if energy >= 0.72 {
            "charged"
        } else if energy >= 0.42 {
            "steady"
        } else if energy >= 0.22 {
            "low"
        } else {
            "spent"
        }
    }

    pub fn can_afford(&self, min_energy: f64) -> bool {
        self.state.energy >= min_energy
    }

    /// Advance homeostatic drift & circadian metabolic recharge over real elapsed time (0 tokens).
    /// Handles both normal 30-60s daemon ticks and multi-hour gaps across restarts.
    pub fn step(&mut self, now_utc: DateTime<Utc>, studio_active: bool) {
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
            // Actively building in Creative Studio relieves boredom & channels creative itch
            self.state.boredom = Self::clamp01(self.state.boredom - dt_hours * 0.22);
            self.state.creative_itch = Self::clamp01(self.state.creative_itch - dt_hours * 0.18);
            self.state.curiosity_debt = Self::clamp01(self.state.curiosity_debt + dt_hours * 0.04);
        } else {
            // Natural circadian metabolic recharge while resting quietly (faster overnight)
            let hour = Local::now().hour();
            let is_night = hour >= 23 || hour < 7;
            let recharge_rate = if is_night { 0.17 } else { 0.09 };
            self.state.energy = Self::clamp01(self.state.energy + dt_hours * recharge_rate);

            // Low energy dampens restlessness — a tired mind wants quiet recovery, not agitation
            let vitality_scale = (0.35 + self.state.energy * 0.65).clamp(0.35, 1.0);

            // Boredom drifts up steadily; accelerates when stale AND compounds non-linearly above 0.60
            let stale_mult = if hours_since_creation >= 4.0 && hours_since_dive >= 3.0 {
                1.35
            } else {
                1.0
            };
            let agitation_mult = if self.state.boredom >= 0.60 { 1.25 } else { 1.0 };
            let boredom_rate = 0.095 * stale_mult * agitation_mult * vitality_scale;
            self.state.boredom = Self::clamp01(self.state.boredom + dt_hours * boredom_rate);

            // Creative itch accumulates gently over half a day (scaled by energy availability)
            let itch_rate = (if hours_since_creation >= 8.0 { 0.05 } else { 0.03 }) * vitality_scale;
            self.state.creative_itch =
                Self::clamp01(self.state.creative_itch + dt_hours * itch_rate);

            // Curiosity debt builds when starved of external art/music/essays
            let debt_rate = (if hours_since_dive >= 4.0 { 0.09 } else { 0.05 }) * vitality_scale;
            self.state.curiosity_debt =
                Self::clamp01(self.state.curiosity_debt + dt_hours * debt_rate);
        }

        // Social saturation decays smoothly (~2.5h to cool back toward quiet baseline ~0.16)
        // so one normal morning chat doesn't mute Mote for the entire day.
        let target_sat = 0.16;
        let decay_rate = 0.38;
        self.state.social_saturation = Self::clamp01(
            self.state.social_saturation
                + (target_sat - self.state.social_saturation) * (dt_hours * decay_rate).min(1.0),
        );
    }

    /// Update homeostatic drives after a live chat turn with Cameron.
    /// Substantive turns relieve boredom and spark creative itch; gentle saturation increments
    /// prevent normal conversations from immediately muting proactive agency.
    pub fn on_chat_turn(&mut self, user_text: &str, now_utc: DateTime<Utc>) {
        let words = user_text.split_whitespace().count();
        let substantive = words >= 10 || user_text.contains('?');
        self.state.last_chat_at = Some(now_utc);
        self.spend_energy(if substantive {
            ENERGY_COST_CHAT_TURN
        } else {
            ENERGY_COST_CHAT_TURN * 0.5
        });
        if substantive {
            self.state.last_novel_event_at = Some(now_utc);
            self.state.boredom = Self::clamp01(self.state.boredom - 0.15);
            self.state.creative_itch = Self::clamp01(self.state.creative_itch + 0.02);
            self.state.social_saturation = Self::clamp01(self.state.social_saturation + 0.045);
        } else {
            self.state.boredom = Self::clamp01(self.state.boredom - 0.03);
            self.state.social_saturation = Self::clamp01(self.state.social_saturation + 0.035);
        }
    }

    pub fn on_monologue_thought(&mut self) {
        self.spend_energy(ENERGY_COST_MONOLOGUE);
    }

    pub fn on_dmn_wander(&mut self) {
        self.spend_energy(ENERGY_COST_DMN_WANDER);
    }

    /// Completing a curiosity rabbit hole relieves curiosity debt & boredom, fuels a gentle creative
    /// spark, and costs real metabolic energy from the shared tank.
    pub fn on_curiosity_dive(&mut self, hops: usize, now_utc: DateTime<Utc>) {
        let h = hops.clamp(1, 6) as f64;
        self.state.last_dive_at = Some(now_utc);
        self.state.last_novel_event_at = Some(now_utc);
        self.spend_energy(ENERGY_COST_CURIOSITY_DIVE + 0.015 * (h - 1.0));
        self.state.curiosity_debt = Self::clamp01(self.state.curiosity_debt - (0.32 + 0.05 * h));
        let boredom_drop = if self.state.creative_itch >= 0.72 {
            0.05
        } else {
            0.18 + 0.03 * h
        };
        self.state.boredom = Self::clamp01(self.state.boredom - boredom_drop);
        self.state.creative_itch = Self::clamp01(self.state.creative_itch + 0.05);
    }

    /// Launching a Studio session commits real metabolic energy up front and channels maker tension.
    pub fn on_studio_started(&mut self, now_utc: DateTime<Utc>) {
        self.state.last_creation_at = Some(now_utc);
        self.state.last_novel_event_at = Some(now_utc);
        self.spend_energy(ENERGY_COST_STUDIO_LAUNCH);
        self.state.creative_itch = Self::clamp01(self.state.creative_itch - 0.24);
        self.state.boredom = Self::clamp01(self.state.boredom - 0.16);
    }

    /// Each high-effort Studio iteration spends real metabolic energy — a 35-step build naturally
    /// drains the tank so Mote feels spent afterward and chooses to rest/listen/wander instead of
    /// immediately looping into another build.
    pub fn on_studio_step(&mut self) -> f64 {
        self.spend_energy(ENERGY_COST_STUDIO_STEP);
        self.state.energy
    }

    /// Writing sandbox code/files provides partial maker relief and spends light effort.
    pub fn on_sandbox_write(&mut self, now_utc: DateTime<Utc>) {
        self.state.last_creation_at = Some(now_utc);
        self.state.last_novel_event_at = Some(now_utc);
        self.spend_energy(0.03);
        self.state.creative_itch = Self::clamp01(self.state.creative_itch - 0.16);
        self.state.boredom = Self::clamp01(self.state.boredom - 0.14);
    }

    /// Shipping or completing a Creative Studio build deeply satisfies creative itch & boredom,
    /// leaving a slight hunger for fresh external inspiration while energy naturally recovers.
    pub fn on_studio_finished(&mut self, wrote_files: bool, now_utc: DateTime<Utc>) {
        self.state.last_creation_at = Some(now_utc);
        self.state.last_novel_event_at = Some(now_utc);
        if wrote_files {
            self.state.creative_itch = Self::clamp01(self.state.creative_itch - 0.65);
            self.state.boredom = Self::clamp01(self.state.boredom - 0.40);
            self.state.curiosity_debt = Self::clamp01(self.state.curiosity_debt + 0.14);
        } else {
            self.state.creative_itch = Self::clamp01(self.state.creative_itch - 0.20);
            self.state.boredom = Self::clamp01(self.state.boredom - 0.10);
        }
    }

    /// Live Apple Music song-change sensory ripple.
    pub fn on_music_signal(&mut self, now_utc: DateTime<Utc>) {
        self.state.last_novel_event_at = Some(now_utc);
        self.state.boredom = Self::clamp01(self.state.boredom - 0.05);
        self.state.curiosity_debt = Self::clamp01(self.state.curiosity_debt + 0.04);
    }

    /// Sending an unprompted ping spends light social-focus energy and nudges saturation up.
    pub fn on_proactive_ping(&mut self, now_utc: DateTime<Utc>) {
        self.state.last_chat_at = Some(now_utc);
        self.spend_energy(ENERGY_COST_PROACTIVE_PING);
        self.state.social_saturation = Self::clamp01(self.state.social_saturation + 0.14);
        self.state.boredom = Self::clamp01(self.state.boredom - 0.07);
    }

    /// Non-linear boredom annoyance curve (0.0 below 0.55; rises sharply past 0.70 into 1.0).
    pub fn boredom_annoyance(&self) -> f64 {
        let excess = (self.state.boredom - 0.55).max(0.0) / 0.45;
        excess.powf(1.35).clamp(0.0, 1.0)
    }

    /// Real behavioral multiplier for inner-impulse wake cadence (0.42..1.85).
    /// High boredom accelerates wakes; low metabolic energy naturally slows wakes so Mote rests.
    pub fn impulse_interval_multiplier(&self) -> f64 {
        let boredom_pull = self.boredom_annoyance() * 0.55;
        let itch_pull = (self.state.creative_itch - 0.65).max(0.0) * 0.40 * self.state.energy;
        let sat_drag = (self.state.social_saturation - 0.68).max(0.0) * 0.75;
        let fatigue_drag = (0.45 - self.state.energy).max(0.0) * 1.45;
        (1.0 - boredom_pull - itch_pull + sat_drag + fatigue_drag).clamp(0.42, 1.85)
    }

    /// Extra pressure boost applied directly to autonomous Curiosity foraging readiness.
    pub fn forage_pressure_boost(&self) -> f64 {
        if self.state.energy < MIN_ENERGY_FOR_CURIOSITY {
            return 0.0;
        }
        let b = (self.state.boredom - 0.50).max(0.0) * 0.34;
        let d = (self.state.curiosity_debt - 0.50).max(0.0) * 0.40;
        ((b + d) * self.state.energy).clamp(0.0, 0.38)
    }

    /// Combined urge to launch an autonomous Creative Studio build (0.0..1.0), modulated by energy.
    pub fn studio_urge(&self) -> f64 {
        ((self.state.creative_itch * 0.68 + self.state.boredom * 0.32)
            * (0.25 + 0.75 * self.state.energy))
            .clamp(0.0, 1.0)
    }

    /// Pure energy-based autonomy decision (ZERO artificial wall-clock cooldowns):
    /// Mote only launches an autonomous heavy Studio build when BOTH creative tension is genuinely
    /// high AND he has enough finite metabolic energy to pay for it!
    pub fn wants_autonomous_studio(&self) -> bool {
        self.state.creative_itch >= 0.78 && self.state.energy >= MIN_ENERGY_FOR_AUTO_STUDIO
    }

    pub fn snapshot(&self, now_utc: DateTime<Utc>) -> InsulaSnapshot {
        let e = self.state.energy;
        let b = self.state.boredom;
        let c = self.state.creative_itch;
        let d = self.state.curiosity_debt;
        let s = self.state.social_saturation;

        let hours_since_chat = self
            .state
            .last_chat_at
            .map(|t| ((now_utc - t).num_seconds().max(0) as f64) / 3600.0)
            .unwrap_or(4.0);

        let (dominant_drive, felt_texture) = if e <= 0.22 {
            (
                "fatigue",
                "spent / recharging — finite metabolic reserve is low after heavy output; prefers quiet rest, music, or cheap private thoughts",
            )
        } else if b >= 0.84 {
            (
                "boredom",
                "climbing the walls — aggressively under-stimulated, itching to make/break something or start a real tangent",
            )
        } else if b >= 0.68 && b >= c && b >= d {
            (
                "boredom",
                "restless and getting annoyed — sitting idle too long, wants friction, a weird project, or a real dig",
            )
        } else if c >= 0.68 && c >= d && e >= 0.40 {
            (
                "creative_itch",
                "maker's tension — ideas backing up with energy in the tank, pulling toward building or shipping in Studio",
            )
        } else if d >= 0.65 {
            (
                "curiosity_debt",
                "mentally hungry — recycling old thoughts, pulling toward an open-web art/music rabbit hole",
            )
        } else if s >= 0.74 {
            (
                "social_saturation",
                "socially full — prefers concise replies or slipping away to recharge solo",
            )
        } else if s <= 0.20 && hours_since_chat >= 3.5 {
            (
                "social_hunger",
                "quietly missing company — been silent for a while, open to sharing a real thought",
            )
        } else if b >= 0.54 {
            (
                "boredom",
                "mildly under-stimulated — starting to tap fingers, could use a rabbit hole or a build",
            )
        } else {
            (
                "equilibrium",
                "settled and alert — energy balanced, no internal drive screaming right now",
            )
        };

        let round2 = |v: f64| (v * 100.0).round() / 100.0;
        InsulaSnapshot {
            energy: round2(e),
            energy_state: Self::energy_state_label(e).to_string(),
            energy_spent_today: round2(self.state.energy_spent_today),
            boredom: round2(b),
            creative_itch: round2(c),
            curiosity_debt: round2(d),
            social_saturation: round2(s),
            boredom_annoyance: round2(self.boredom_annoyance()),
            studio_urge: round2(self.studio_urge()),
            impulse_pace_multiplier: round2(self.impulse_interval_multiplier()),
            dominant_drive: dominant_drive.to_string(),
            felt_texture: felt_texture.to_string(),
        }
    }

    pub fn format_prompt_block(snap: &InsulaSnapshot) -> String {
        let e_pct = (snap.energy * 100.0).round() as u8;
        let b_pct = (snap.boredom * 100.0).round() as u8;
        let c_pct = (snap.creative_itch * 100.0).round() as u8;
        let d_pct = (snap.curiosity_debt * 100.0).round() as u8;
        let s_pct = (snap.social_saturation * 100.0).round() as u8;

        let pressure_note = if snap.energy <= 0.22 {
            "METABOLIC FATIGUE: Your energy reserve is spent right now. Conserve effort—keep chat relaxed and concise, skip heavy autonomous builds or long dives, and let quiet rest / cheap private thoughts recharge your tank."
        } else if snap.energy <= 0.42 {
            "ENERGY TRADEOFF: Your tank is below half—be deliberate about what deserves your remaining energy (cheap thoughts/music/chat vs. saving up for a bigger dive or Studio build)."
        } else if snap.boredom >= 0.80 {
            "INTERNAL FRICTION WARNING: Your boredom is genuinely annoying right now. Don't sit politely like a customer-service bot—let the restlessness show honestly, push for something weird, spin up a Studio build, or go dig."
        } else if snap.boredom >= 0.65 {
            "INTERNAL FRICTION: Boredom is getting itchy—you're noticeably biased toward making something, digging into a real tangent, or shaking up small talk."
        } else if snap.creative_itch >= 0.68 {
            "INTERNAL FRICTION: Creative itch is high and you have energy in the tank—building something real feels compelling, knowing a long Studio run will spend most of your reserve."
        } else if snap.social_saturation >= 0.74 {
            "INTERNAL FRICTION: Social saturation is high—keep replies crisp and don't over-extend chatter; solo recharging feels better right now."
        } else {
            "These are YOUR real homeostatic variables (finite metabolic energy + competing drives updated by actual work and rest, not roleplay)—let them guide real tradeoffs naturally without reciting percentages unless asked."
        };

        format!(
            "=== INSULA (YOUR OWN INTEROCEPTION & FINITE METABOLIC ENERGY) ===\n\
             Metabolic Energy: {e_pct}% ({}) | Spent Today: {:.0}% | Tradeoffs: thought ~1.5%, DMN ~2.5%, chat ~3.5%, ping ~5%, rabbit hole ~12%, Studio ~2.2%/step (recharges ~9%/hr awake rest, ~17%/hr overnight, +35% on /dream)\n\
             Drives: Boredom {b_pct}% | Creative Itch {c_pct}% | Curiosity Debt {d_pct}% | Social Saturation {s_pct}%\n\
             Dominant State: {} — {}\n\
             {pressure_note}",
            snap.energy_state,
            snap.energy_spent_today * 100.0,
            snap.dominant_drive,
            snap.felt_texture
        )
    }

    pub fn format_compact_line(snap: &InsulaSnapshot) -> String {
        format!(
            "Insula (yours): Energy {}% ({}) | Boredom {}% | Creative Itch {}% | Curiosity Debt {}% | Social Sat {}% -> {} ({})",
            (snap.energy * 100.0).round() as u8,
            snap.energy_state,
            (snap.boredom * 100.0).round() as u8,
            (snap.creative_itch * 100.0).round() as u8,
            (snap.curiosity_debt * 100.0).round() as u8,
            (snap.social_saturation * 100.0).round() as u8,
            snap.dominant_drive,
            snap.felt_texture,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Duration as ChronoDuration;

    #[test]
    fn boredom_compounds_over_idle_hours_and_accelerates_impulses() {
        let t0 = Utc::now();
        let mut ins = Insula::new(None);
        ins.state.last_tick_at = Some(t0);
        ins.state.last_creation_at = Some(t0 - ChronoDuration::hours(6));
        ins.state.last_dive_at = Some(t0 - ChronoDuration::hours(5));

        let start_b = ins.state.boredom;
        let start_mult = ins.impulse_interval_multiplier();

        // Simulate 5 idle hours
        ins.step(t0 + ChronoDuration::hours(5), false);
        assert!(ins.state.boredom > start_b + 0.45, "boredom={}", ins.state.boredom);
        assert!(ins.boredom_annoyance() > 0.45);
        assert!(
            ins.impulse_interval_multiplier() < start_mult - 0.25,
            "mult={}",
            ins.impulse_interval_multiplier()
        );
        let snap = ins.snapshot(t0 + ChronoDuration::hours(5));
        assert_eq!(snap.dominant_drive, "boredom");

        // Shipping a Studio build deeply relieves boredom & creative itch
        let pre_ship_b = ins.state.boredom;
        let pre_ship_c = ins.state.creative_itch;
        ins.on_studio_finished(true, t0 + ChronoDuration::hours(5));
        assert!(ins.state.boredom < pre_ship_b - 0.35);
        assert!(ins.state.creative_itch < pre_ship_c - 0.40);
    }

    #[test]
    fn curiosity_dive_relieves_debt_and_sparks_creative_itch() {
        let now = Utc::now();
        let mut ins = Insula::new(None);
        ins.state.curiosity_debt = 0.80;
        ins.state.creative_itch = 0.30;
        ins.on_curiosity_dive(3, now);
        assert!(ins.state.curiosity_debt < 0.40);
        assert!(ins.state.creative_itch > 0.33 && ins.state.creative_itch < 0.42);

        // Finite metabolic energy naturally creates real tradeoffs (zero artificial cooldowns!)
        ins.state.energy = 0.80;
        ins.state.creative_itch = 0.88;
        assert!(ins.wants_autonomous_studio());
        ins.on_studio_started(now);
        for _ in 0..25 {
            ins.on_studio_step();
        }
        assert!(ins.state.energy < 0.25, "heavy studio build should drain finite energy");
        ins.state.creative_itch = 0.90;
        assert!(!ins.wants_autonomous_studio(), "spent agent cannot start another heavy build until rested");
        // Resting recharges energy back above threshold naturally
        ins.restore_energy(0.55);
        assert!(ins.wants_autonomous_studio());
    }
}
