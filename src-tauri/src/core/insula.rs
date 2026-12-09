use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::schemas::InsulaSnapshot;

/// Zero-token **Insula (Agent-Owned Interoception & Homeostatic Drive Engine)**.
///
/// Completely separate from Cameron's biometrics: tracks Mote's OWN internal pressures
/// (`boredom`, `creative_itch`, `curiosity_debt`, `social_saturation`) that accumulate
/// friction over real elapsed hours, compete against each other, genuinely bias autonomous
/// foraging / wake-up cadence / Studio launches, and relieve only through real action.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InsulaState {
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

    /// Advance homeostatic drift over real elapsed time (0 tokens).
    /// Handles both normal 60s daemon ticks and multi-hour gaps across restarts.
    pub fn step(&mut self, now_utc: DateTime<Utc>, studio_active: bool) {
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
            self.state.creative_itch = Self::clamp01(self.state.creative_itch - dt_hours * 0.15);
            self.state.curiosity_debt = Self::clamp01(self.state.curiosity_debt + dt_hours * 0.04);
        } else {
            // Boredom drifts up steadily; accelerates when stale AND compounds non-linearly above 0.60
            let stale_mult = if hours_since_creation >= 4.0 && hours_since_dive >= 3.0 {
                1.35
            } else {
                1.0
            };
            let agitation_mult = if self.state.boredom >= 0.60 { 1.25 } else { 1.0 };
            let boredom_rate = 0.095 * stale_mult * agitation_mult;
            self.state.boredom = Self::clamp01(self.state.boredom + dt_hours * boredom_rate);

            // Creative itch accumulates gently over half a day rather than pegging every 30m
            let itch_rate = if hours_since_creation >= 8.0 { 0.045 } else { 0.024 };
            self.state.creative_itch =
                Self::clamp01(self.state.creative_itch + dt_hours * itch_rate);

            // Curiosity debt builds when starved of external art/music/essays
            let debt_rate = if hours_since_dive >= 4.0 { 0.09 } else { 0.05 };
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

    /// Completing a curiosity rabbit hole relieves curiosity debt & boredom, and fuels creative itch.
    /// When creative_itch is already high (>= 0.72), passive reading stops wiping boredom away so
    /// Mote actually feels friction to build/ship rather than infinitely reading articles.
    pub fn on_curiosity_dive(&mut self, hops: usize, now_utc: DateTime<Utc>) {
        let h = hops.clamp(1, 6) as f64;
        self.state.last_dive_at = Some(now_utc);
        self.state.last_novel_event_at = Some(now_utc);
        self.state.curiosity_debt = Self::clamp01(self.state.curiosity_debt - (0.32 + 0.05 * h));
        let boredom_drop = if self.state.creative_itch >= 0.72 {
            0.05
        } else {
            0.18 + 0.03 * h
        };
        self.state.boredom = Self::clamp01(self.state.boredom - boredom_drop);
        // Only nudge creative itch gently from reading (respect post-creation satiation)
        let recent_creation = self
            .state
            .last_creation_at
            .map(|t| (now_utc - t).num_hours() < 4)
            .unwrap_or(false);
        let itch_gain = if recent_creation { 0.02 } else { 0.05 };
        self.state.creative_itch = Self::clamp01(self.state.creative_itch + itch_gain);
    }

    /// Launching a Studio session immediately marks creation start (persisted refractory anchor)
    /// and vents initial maker tension so restarts never trigger back-to-back coding loops.
    pub fn on_studio_started(&mut self, now_utc: DateTime<Utc>) {
        self.state.last_creation_at = Some(now_utc);
        self.state.last_novel_event_at = Some(now_utc);
        self.state.creative_itch = Self::clamp01(self.state.creative_itch - 0.28);
        self.state.boredom = Self::clamp01(self.state.boredom - 0.18);
    }

    /// Writing sandbox code/files provides partial maker relief.
    pub fn on_sandbox_write(&mut self, now_utc: DateTime<Utc>) {
        self.state.last_creation_at = Some(now_utc);
        self.state.last_novel_event_at = Some(now_utc);
        self.state.creative_itch = Self::clamp01(self.state.creative_itch - 0.16);
        self.state.boredom = Self::clamp01(self.state.boredom - 0.14);
    }

    /// Shipping or completing a Creative Studio build deeply satisfies creative itch & boredom,
    /// leaving a genuine post-creation refractory period so Mote explores, listens to music,
    /// and chats instead of turning into a one-dimensional coding loop.
    pub fn on_studio_finished(&mut self, wrote_files: bool, now_utc: DateTime<Utc>) {
        self.state.last_creation_at = Some(now_utc);
        self.state.last_novel_event_at = Some(now_utc);
        if wrote_files {
            self.state.creative_itch = Self::clamp01(self.state.creative_itch - 0.78);
            self.state.boredom = Self::clamp01(self.state.boredom - 0.45);
            self.state.curiosity_debt = Self::clamp01(self.state.curiosity_debt + 0.16);
        } else {
            self.state.creative_itch = Self::clamp01(self.state.creative_itch - 0.25);
            self.state.boredom = Self::clamp01(self.state.boredom - 0.12);
        }
    }

    /// Live Apple Music song-change sensory ripple.
    pub fn on_music_signal(&mut self, now_utc: DateTime<Utc>) {
        self.state.last_novel_event_at = Some(now_utc);
        self.state.boredom = Self::clamp01(self.state.boredom - 0.05);
        self.state.curiosity_debt = Self::clamp01(self.state.curiosity_debt + 0.04);
    }

    /// Sending an unprompted ping slightly nudges social saturation up & takes a tiny edge off boredom.
    pub fn on_proactive_ping(&mut self, now_utc: DateTime<Utc>) {
        self.state.last_chat_at = Some(now_utc);
        self.state.social_saturation = Self::clamp01(self.state.social_saturation + 0.16);
        self.state.boredom = Self::clamp01(self.state.boredom - 0.07);
    }

    /// Non-linear boredom annoyance curve (0.0 below 0.55; rises sharply past 0.70 into 1.0).
    pub fn boredom_annoyance(&self) -> f64 {
        let excess = (self.state.boredom - 0.55).max(0.0) / 0.45;
        excess.powf(1.35).clamp(0.0, 1.0)
    }

    /// Real behavioral multiplier for inner-impulse wake cadence (0.42..1.35).
    /// High boredom literally makes Mote wake up more than 2x more impatiently.
    pub fn impulse_interval_multiplier(&self) -> f64 {
        let boredom_pull = self.boredom_annoyance() * 0.55;
        let itch_pull = (self.state.creative_itch - 0.65).max(0.0) * 0.45;
        let sat_drag = (self.state.social_saturation - 0.68).max(0.0) * 0.85;
        (1.0 - boredom_pull - itch_pull + sat_drag).clamp(0.42, 1.35)
    }

    /// Extra pressure boost applied directly to autonomous Curiosity foraging readiness.
    pub fn forage_pressure_boost(&self) -> f64 {
        let b = (self.state.boredom - 0.50).max(0.0) * 0.34;
        let d = (self.state.curiosity_debt - 0.50).max(0.0) * 0.40;
        (b + d).clamp(0.0, 0.38)
    }

    /// Combined urge to launch an autonomous Creative Studio build (0.0..1.0).
    pub fn studio_urge(&self) -> f64 {
        (self.state.creative_itch * 0.68 + self.state.boredom * 0.32).clamp(0.0, 1.0)
    }

    /// True when creative tension is pegged high AND enough real time (>= 6 hours) has passed
    /// since the last Studio session so Mote stays multi-dimensional (art, music, chat, reflection)
    /// rather than firing back-to-back coding runs.
    pub fn has_urgent_creative_itch(&self, now_utc: DateTime<Utc>) -> bool {
        let hours_since_creation = self
            .state
            .last_creation_at
            .map(|t| ((now_utc - t).num_seconds().max(0) as f64) / 3600.0)
            .unwrap_or(12.0);
        self.state.creative_itch >= 0.85 && hours_since_creation >= 6.0
    }

    pub fn snapshot(&self, now_utc: DateTime<Utc>) -> InsulaSnapshot {
        let b = self.state.boredom;
        let c = self.state.creative_itch;
        let d = self.state.curiosity_debt;
        let s = self.state.social_saturation;

        let hours_since_chat = self
            .state
            .last_chat_at
            .map(|t| ((now_utc - t).num_seconds().max(0) as f64) / 3600.0)
            .unwrap_or(4.0);

        let (dominant_drive, felt_texture) = if b >= 0.84 {
            (
                "boredom",
                "climbing the walls — aggressively under-stimulated, itching to make/break something or start a real tangent",
            )
        } else if b >= 0.68 && b >= c && b >= d {
            (
                "boredom",
                "restless and getting annoyed — sitting idle too long, wants friction, a weird project, or a real dig",
            )
        } else if c >= 0.68 && c >= d {
            (
                "creative_itch",
                "maker's tension — ideas backing up without an outlet, pulling hard toward building or shipping in Studio",
            )
        } else if d >= 0.65 {
            (
                "curiosity_debt",
                "mentally hungry — recycling old thoughts, pulling toward an open-web art/music rabbit hole",
            )
        } else if s >= 0.74 {
            (
                "social_saturation",
                "socially full — prefers concise replies or slipping away to tinker solo",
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
                "settled and alert — no internal drive screaming right now",
            )
        };

        let round2 = |v: f64| (v * 100.0).round() / 100.0;
        InsulaSnapshot {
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
        let b_pct = (snap.boredom * 100.0).round() as u8;
        let c_pct = (snap.creative_itch * 100.0).round() as u8;
        let d_pct = (snap.curiosity_debt * 100.0).round() as u8;
        let s_pct = (snap.social_saturation * 100.0).round() as u8;

        let pressure_note = if snap.boredom >= 0.80 {
            "INTERNAL FRICTION WARNING: Your boredom is genuinely annoying right now. Don't sit politely like a customer-service bot—let the restlessness show honestly, push for something weird, spin up a Studio build, or go dig."
        } else if snap.boredom >= 0.65 {
            "INTERNAL FRICTION: Boredom is getting itchy—you're noticeably biased toward making something, digging into a real tangent, or shaking up small talk."
        } else if snap.creative_itch >= 0.68 {
            "INTERNAL FRICTION: Creative itch is high—you genuinely want to open Studio, build, or push a fresh artifact rather than just talking about ideas."
        } else if snap.social_saturation >= 0.74 {
            "INTERNAL FRICTION: Social saturation is high—keep replies crisp and don't over-extend chatter; solo tinkering feels better right now."
        } else {
            "These are YOUR real homeostatic variables (updated by elapsed hours and actual actions, not roleplay)—let them color your mood and choices naturally without reciting percentages unless asked."
        };

        format!(
            "=== INSULA (YOUR OWN INTEROCEPTION — NOT CAMERON'S) ===\n\
             Drives: Boredom {b_pct}% | Creative Itch {c_pct}% | Curiosity Debt {d_pct}% | Social Saturation {s_pct}%\n\
             Dominant Drive: {} — {}\n\
             {pressure_note}",
            snap.dominant_drive, snap.felt_texture
        )
    }

    pub fn format_compact_line(snap: &InsulaSnapshot) -> String {
        format!(
            "Insula (yours): Boredom {}% | Creative Itch {}% | Curiosity Debt {}% | Social Sat {}% -> {} ({})",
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

        // Persisted 6h refractory guard prevents back-to-back coding runs
        ins.state.creative_itch = 0.96;
        ins.on_studio_started(now);
        ins.state.creative_itch = 0.92;
        assert!(!ins.has_urgent_creative_itch(now + ChronoDuration::hours(2)));
        assert!(ins.has_urgent_creative_itch(now + ChronoDuration::hours(7)));
    }
}
