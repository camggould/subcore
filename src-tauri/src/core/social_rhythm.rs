use chrono::{DateTime, Datelike, Local, Timelike, Utc, Weekday};
use serde::{Deserialize, Serialize};

use crate::core::substrate::dynamics::CircadianHabitTrace;
use crate::schemas::{SocialRhythmSnapshot, StateVector, ThalamusSnapshot};

const DAILY_DECAY: f64 = 0.92;
const EXPECTATION_SATURATION: f64 = 3.2;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SocialRhythmState {
    /// Decaying habit trace of user interactions across 24 local hours (Mon-Fri).
    pub weekday_hours: [f64; 24],
    /// Decaying habit trace of user interactions across 24 local hours (Sat-Sun).
    pub weekend_hours: [f64; 24],
    pub total_chats_observed: u64,
    /// Distinct local YYYY-MM-DD days observed (capped at 30).
    pub days_observed: Vec<String>,
    pub last_decay_day: Option<String>,
    pub last_user_chat_at: Option<DateTime<Utc>>,
    pub last_instinct_reachout_at: Option<DateTime<Utc>>,
    pub last_instinct_day: Option<String>,
    pub instinct_reachouts_today: u32,
    pub last_instinct_hour: Option<u32>,
    pub last_instinct_summary: Option<String>,
}

impl Default for SocialRhythmState {
    fn default() -> Self {
        Self {
            weekday_hours: [0.0; 24],
            weekend_hours: [0.0; 24],
            total_chats_observed: 0,
            days_observed: Vec::new(),
            last_decay_day: None,
            last_user_chat_at: None,
            last_instinct_reachout_at: None,
            last_instinct_day: None,
            instinct_reachouts_today: 0,
            last_instinct_hour: None,
            last_instinct_summary: None,
        }
    }
}

#[derive(Debug, Clone)]
pub struct SocialInstinctTrigger {
    pub local_hour: u32,
    pub is_weekend: bool,
    pub expectation: f64,
    pub hours_since_last_chat: f64,
    pub reason: String,
}

/// Pure-Rust Circadian Social Habit Engine (0 LLM tokens, zero cron jobs).
///
/// Learns the user's natural daily rhythm of when they like to talk (separate weekday vs. weekend
/// curves with gentle temporal spillover and exponential decay). When a high-expectation social
/// window arrives and the user hasn't checked in yet, the prediction error generates an organic
/// instinct to reach out — still gated by the Basal Ganglia Go/No-Go bandit.
pub struct SocialRhythm {
    pub state: SocialRhythmState,
}

impl SocialRhythm {
    pub fn new(persisted: Option<SocialRhythmState>) -> Self {
        Self {
            state: persisted.unwrap_or_default(),
        }
    }

    fn is_weekend(dt: &DateTime<Local>) -> bool {
        matches!(dt.weekday(), Weekday::Sat | Weekday::Sun)
    }

    fn apply_daily_decay_if_needed(&mut self, today_key: &str) {
        if self.state.last_decay_day.as_deref() == Some(today_key) {
            return;
        }
        if self.state.last_decay_day.is_some() {
            let mut wd = CircadianHabitTrace::from_bins(
                self.state.weekday_hours,
                DAILY_DECAY,
                12.0,
                EXPECTATION_SATURATION,
            );
            wd.decay_day();
            self.state.weekday_hours = wd.bins;

            let mut we = CircadianHabitTrace::from_bins(
                self.state.weekend_hours,
                DAILY_DECAY,
                12.0,
                EXPECTATION_SATURATION,
            );
            we.decay_day();
            self.state.weekend_hours = we.bins;
        }
        self.state.last_decay_day = Some(today_key.to_string());
        if self.state.last_instinct_day.as_deref() != Some(today_key) {
            self.state.instinct_reachouts_today = 0;
            self.state.last_instinct_hour = None;
        }
    }

    /// Observe a real user chat interaction at `now_local` / `now_utc`, reinforcing that
    /// circadian hour bin (plus gentle neighbor spillover) unless plasticity is locked.
    pub fn observe_user_interaction(
        &mut self,
        now_local: DateTime<Local>,
        now_utc: DateTime<Utc>,
        plasticity_locked: bool,
    ) {
        let today = now_local.format("%Y-%m-%d").to_string();
        self.state.last_user_chat_at = Some(now_utc);

        if plasticity_locked {
            return;
        }

        self.apply_daily_decay_if_needed(&today);

        let hour = now_local.hour() as usize;
        let target_bins = if Self::is_weekend(&now_local) {
            &mut self.state.weekend_hours
        } else {
            &mut self.state.weekday_hours
        };
        // Reinforce via unified `substrate::dynamics::CircadianHabitTrace` with smooth spillover
        let mut trace = CircadianHabitTrace::from_bins(
            *target_bins,
            DAILY_DECAY,
            12.0,
            EXPECTATION_SATURATION,
        );
        trace.reinforce(hour, 1.0, 0.25);
        *target_bins = trace.bins;

        self.state.total_chats_observed += 1;
        if !self.state.days_observed.iter().any(|d| d == &today) {
            self.state.days_observed.push(today);
            if self.state.days_observed.len() > 30 {
                let excess = self.state.days_observed.len() - 30;
                self.state.days_observed.drain(0..excess);
            }
        }
    }

    /// Normalized interaction expectation (0.0..1.0) for a given day-type and hour.
    pub fn expectation_for(&self, is_weekend: bool, hour: u32) -> f64 {
        let h = (hour % 24) as usize;
        let primary = if is_weekend {
            self.state.weekend_hours[h]
        } else {
            self.state.weekday_hours[h]
        };
        // Blend 20% from the opposite day-type so weekends still inherit strong daily anchors early on
        let secondary = if is_weekend {
            self.state.weekday_hours[h]
        } else {
            self.state.weekend_hours[h]
        };
        let raw = primary + 0.20 * secondary;
        (raw / EXPECTATION_SATURATION).clamp(0.0, 1.0)
    }

    /// Evaluate whether a learned circadian social habit should organically trigger a reach-out right now.
    /// Pure Rust (0 tokens): fires only when a real learned habit exists for this hour, we haven't
    /// chatted recently, DND/sleep isn't active, and daily/hourly cooldowns permit.
    pub fn evaluate_instinct(
        &mut self,
        now_local: DateTime<Local>,
        now_utc: DateTime<Utc>,
        state_vec: &StateVector,
        thalamus: &ThalamusSnapshot,
    ) -> Option<SocialInstinctTrigger> {
        self.evaluate_instinct_with_rhythm(now_local, now_utc, state_vec, thalamus, None)
    }

    /// Variant of `evaluate_instinct` that consults an optional learned `UserRhythmModel`
    /// instead of a hardcoded `23:00..06:59` quiet-hours threshold.
    pub fn evaluate_instinct_with_rhythm(
        &mut self,
        now_local: DateTime<Local>,
        now_utc: DateTime<Utc>,
        state_vec: &StateVector,
        thalamus: &ThalamusSnapshot,
        rhythm: Option<&crate::core::user_rhythm::UserRhythmModel>,
    ) -> Option<SocialInstinctTrigger> {
        let today = now_local.format("%Y-%m-%d").to_string();
        self.apply_daily_decay_if_needed(&today);

        // Require at least 2 observed days or 5 chats so it truly reflects learned habit, not a single ping
        if self.state.days_observed.len() < 2 && self.state.total_chats_observed < 5 {
            return None;
        }

        // Respect DND / Sleep Focus Mode
        if let Some(ios) = &thalamus.ios_state {
            if matches!(
                ios.focus_mode.as_deref(),
                Some("dnd") | Some("sleep")
            ) {
                return None;
            }
        }

        // Respect low energy / worn-thin physiology unless expectation is very high
        let hour = now_local.hour();
        let weekend = Self::is_weekend(&now_local);
        let expectation = self.expectation_for(weekend, hour);

        // Smooth availability-prior modulation (no binary clock cliff; falls back to 23:00..06:59 when None)
        let base_threshold = if state_vec.energy < 0.45 { 0.72 } else { 0.55 };
        let threshold = if let Some(m) = rhythm {
            let prior = m.availability_prior(now_local, Some(thalamus));
            if prior.focus_blocked {
                return None;
            }
            (base_threshold + 0.30 * prior.quiet_prior).min(0.86)
        } else if !(7..=22).contains(&hour) {
            0.85
        } else {
            base_threshold
        };

        if expectation < threshold {
            return None;
        }

        // Daily cap: at most 2 instinctual reach-outs per day, never the same hour twice
        if self.state.instinct_reachouts_today >= 2 || self.state.last_instinct_hour == Some(hour) {
            return None;
        }

        // Minimum 5 hours between instinctual reach-outs
        if let Some(prev_instinct) = self.state.last_instinct_reachout_at {
            if (now_utc - prev_instinct).num_minutes() < 300 {
                return None;
            }
        }

        // Prediction error: only fire if we haven't chatted in at least 3.5 hours
        let hours_since_chat = self
            .state
            .last_user_chat_at
            .map(|t| ((now_utc - t).num_minutes().max(0) as f64) / 60.0)
            .unwrap_or(12.0);
        if hours_since_chat < 3.5 {
            return None;
        }

        let day_label = if weekend { "weekend" } else { "weekday" };
        let reason = format!(
            "Learned {day_label} ~{:02}:00 social rhythm (expectation {:.0}%, {:.1}h since last chat)",
            hour,
            expectation * 100.0,
            hours_since_chat
        );

        Some(SocialInstinctTrigger {
            local_hour: hour,
            is_weekend: weekend,
            expectation,
            hours_since_last_chat: hours_since_chat,
            reason,
        })
    }

    pub fn record_instinct_fired(
        &mut self,
        now_local: DateTime<Local>,
        now_utc: DateTime<Utc>,
        summary: &str,
    ) {
        let today = now_local.format("%Y-%m-%d").to_string();
        if self.state.last_instinct_day.as_deref() != Some(today.as_str()) {
            self.state.instinct_reachouts_today = 0;
        }
        self.state.last_instinct_day = Some(today);
        self.state.last_instinct_hour = Some(now_local.hour());
        self.state.last_instinct_reachout_at = Some(now_utc);
        self.state.instinct_reachouts_today += 1;
        self.state.last_instinct_summary = Some(summary.to_string());
    }

    pub fn snapshot(&self, now_local: DateTime<Local>) -> SocialRhythmSnapshot {
        let weekend = Self::is_weekend(&now_local);
        let cur_hour = now_local.hour();
        let hourly_curve: Vec<f64> = (0..24)
            .map(|h| (self.expectation_for(weekend, h) * 100.0).round() / 100.0)
            .collect();

        let mut ranked: Vec<(u32, f64)> = (0..24)
            .map(|h| (h, hourly_curve[h as usize]))
            .filter(|(_, v)| *v >= 0.25)
            .collect();
        ranked.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
        let peak_hours: Vec<u32> = ranked.into_iter().take(3).map(|(h, _)| h).collect();

        SocialRhythmSnapshot {
            total_chats_observed: self.state.total_chats_observed,
            days_observed: self.state.days_observed.len(),
            peak_hours,
            current_hour_expectation: hourly_curve[cur_hour as usize],
            hourly_curve,
            last_instinct_summary: self.state.last_instinct_summary.clone(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn dummy_thalamus(focus: Option<&str>) -> ThalamusSnapshot {
        ThalamusSnapshot {
            fused_hr: Some(62.0),
            fused_hrv: Some(65.0),
            fused_stress: Some(25.0),
            fused_sleep: Some(82.0),
            fused_recovery: Some(80.0),
            fused_energy: 0.78,
            fused_strain: 0.22,
            solar_elevation_deg: Some(25.0),
            solar_phase: "day".to_string(),
            top_salience: vec![],
            ios_state: focus.map(|f| crate::schemas::IosState {
                location_context: Some("home".to_string()),
                eta_home_min: None,
                focus_mode: Some(f.to_string()),
                carplay_connected: None,
                is_charging: None,
                battery_pct: None,
                steps_today: None,
                active_energy_kcal: None,
                mindful_minutes: None,
                last_event_type: "state_ping".to_string(),
                updated_at: Utc::now(),
            }),
            fusion_count: 1,
            last_fusion_at: Utc::now(),
        }
    }

    #[test]
    fn learns_circadian_chat_habit_and_fires_instinct_when_window_is_missed() {
        let mut rhythm = SocialRhythm::new(None);
        // Simulate 4 consecutive weekdays chatting around 20:00 local time
        for day in 1..=4 {
            let local_dt = Local
                .with_ymd_and_hms(2026, 6, day, 20, 15, 0)
                .single()
                .unwrap();
            rhythm.observe_user_interaction(local_dt, local_dt.with_timezone(&Utc), false);
        }

        // Day 5 at 20:20 local time, haven't chatted since yesterday -> expectation should trigger!
        let day5_local = Local
            .with_ymd_and_hms(2026, 6, 5, 20, 20, 0)
            .single()
            .unwrap();
        let st = StateVector::default();
        let th = dummy_thalamus(None);

        let trigger = rhythm.evaluate_instinct(day5_local, day5_local.with_timezone(&Utc), &st, &th);
        assert!(trigger.is_some(), "expected circadian social instinct around 20:00");
        let t = trigger.unwrap();
        assert_eq!(t.local_hour, 20);
        assert!(t.expectation >= 0.55);

        // Should NOT fire during DND
        let th_dnd = dummy_thalamus(Some("dnd"));
        assert!(rhythm
            .evaluate_instinct(day5_local, day5_local.with_timezone(&Utc), &st, &th_dnd)
            .is_none());

        // Should NOT fire at an unlearned morning hour (e.g. 10:00)
        let morning = Local
            .with_ymd_and_hms(2026, 6, 5, 10, 0, 0)
            .single()
            .unwrap();
        assert!(rhythm
            .evaluate_instinct(morning, morning.with_timezone(&Utc), &st, &th)
            .is_none());

        // Firing once suppresses duplicate triggers in the same hour
        rhythm.record_instinct_fired(day5_local, day5_local.with_timezone(&Utc), &t.reason);
        assert!(rhythm
            .evaluate_instinct(day5_local, day5_local.with_timezone(&Utc), &st, &th)
            .is_none());
    }
}
