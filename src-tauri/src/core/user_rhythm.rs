use std::collections::{HashMap, HashSet};

use chrono::{DateTime, Datelike, Local, NaiveDate, Timelike, Utc, Weekday};
use serde::{Deserialize, Serialize};

use crate::db::EpisodicDb;
use crate::schemas::ThalamusSnapshot;

/// Default fallback quiet window before enough local user timestamps are observed (23:00..08:00).
pub const DEFAULT_QUIET_START_HOUR: u32 = 23;
pub const DEFAULT_QUIET_END_HOUR: u32 = 8;

/// Soft advisory threshold below which ambient non-bandit hints treat the hour as a quiet trough.
pub const SOFT_QUIET_AVAILABILITY_THRESHOLD: f64 = 0.30;

const MIN_SAMPLES_FOR_LEARNED: usize = 8;
const MIN_DAYS_FOR_LEARNED: usize = 3;
const RECENCY_HALF_LIFE_DAYS: f64 = 14.0;
const MAX_LOOKBACK_DAYS: f64 = 90.0;
const DEFAULT_DB_TIMESTAMP_LIMIT: usize = 400;
const MIN_QUIET_RUN_HOURS: u32 = 4;
const FALLBACK_TROUGH_HOURS: usize = 6;
const QUIET_RELATIVE_THRESHOLD: f64 = 0.22;
const DAY_TYPE_SHRINKAGE_PRIOR: f64 = 3.5;
const LIVE_PRESENCE_DECAY_MINS: f64 = 45.0;
const LEARNED_AVAILABILITY_FLOOR: f64 = 0.06;

/// A single local interaction observation `(date, hour, is_weekend)` with age in days.
#[derive(Debug, Clone, Copy)]
pub struct LocalHourSample {
    pub local_date: NaiveDate,
    pub hour: u32,
    pub is_weekend: bool,
    pub age_days: f64,
}

/// Contiguous circular local-clock quiet window `[start_hour, end_hour_exclusive)` mod 24.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuietWindow {
    pub start_hour: u32,
    pub end_hour_exclusive: u32,
    pub duration_hours: u32,
    pub learned: bool,
}

impl QuietWindow {
    pub fn default_fallback() -> Self {
        Self {
            start_hour: DEFAULT_QUIET_START_HOUR,
            end_hour_exclusive: DEFAULT_QUIET_END_HOUR,
            duration_hours: (24 - DEFAULT_QUIET_START_HOUR) + DEFAULT_QUIET_END_HOUR,
            learned: false,
        }
    }

    pub fn none_learned() -> Self {
        Self { start_hour: 0, end_hour_exclusive: 0, duration_hours: 0, learned: true }
    }

    pub fn contains(&self, hour: u32) -> bool {
        if self.duration_hours == 0 {
            return false;
        }
        if self.duration_hours >= 24 {
            return true;
        }
        let (h, s, e) = (hour % 24, self.start_hour % 24, self.end_hour_exclusive % 24);
        if s < e { h >= s && h < e } else { h >= s || h < e }
    }
}

/// Smooth continuous availability prior for contextual bandits (`LinUcbArm` routers & Basal Ganglia).
///
/// Never hard-gates circadian hours: explicit OS Focus (`dnd` / `sleep`) is surfaced via
/// `focus_blocked`, while historical circadian rhythm + live-session recency flow into continuous
/// `[0.0, 1.0]` priors so online bandits can learn late-night responsiveness instead of getting
/// muzzle-locked by a static clock.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct AvailabilityPrior {
    /// Smooth availability probability in `0.0..=1.0` (`0.0` only when `focus_blocked`).
    pub availability: f64,
    /// Smooth quiet/suppression feature `1.0 - availability` in `0.0..=1.0`.
    /// Drop-in continuous replacement for binary `quiet_hours_or_dnd` bandit features.
    pub quiet_prior: f64,
    /// Historical circadian availability prior (`0.0..=1.0`) before live-session recency boost.
    pub circadian_prior: f64,
    /// Exponentially decaying live-session presence pulse (`0.0..=1.0`) from recent user messages.
    pub live_presence: f64,
    /// Signed continuous score prior bias (`-0.36..=+0.15`, or `-0.85` when `focus_blocked`).
    pub score_bias: f64,
    /// True ONLY when explicit OS Focus (`dnd` or `sleep`) is active.
    pub focus_blocked: bool,
    /// Confidence in the learned historical schedule (`0.0..=1.0`).
    pub confidence: f64,
}

impl AvailabilityPrior {
    /// Continuous `[0.0, 1.0]` suppression feature for `LinUcbArm` slots expecting quiet/DND signal.
    pub fn as_bandit_quiet_feature(&self) -> f64 {
        self.quiet_prior
    }
}

/// Point-in-time receptivity assessment and smooth bandit prior for proactive nudges and check-ins.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReceptivityAssessment {
    pub local_hour: u32,
    pub is_weekend: bool,
    /// Continuous availability estimate in `0.0..=1.0` (`0.0` when blocked by Focus/DND).
    pub receptivity: f64,
    /// Smooth bandit-ready prior bundle (circadian + live-session presence + signed score bias).
    pub prior: AvailabilityPrior,
    /// Advisory quiet-window indicator (true if Focus-blocked, or inside quiet trough without live activity).
    pub in_quiet_window: bool,
    /// True specifically when explicit OS Focus (`dnd` or `sleep`) is suppressing outreach.
    pub focus_blocked: bool,
    /// Hard-gate flag for unsolicited nudges: `false` ONLY on explicit OS Focus (`dnd`/`sleep`),
    /// never hard-gated by circadian clock hours so bandits can learn late-night responsiveness.
    pub allow_proactive_nudge: bool,
    /// Gate for user-explicit or urgent check-ins (`daily`, `oneshot`, `hrv_deviation`).
    pub allow_urgent_checkin: bool,
    /// Confidence in the learned schedule (`0.0..=1.0`).
    pub confidence: f64,
    /// Active circadian quiet window for this day type (`weekday` or `weekend`).
    pub quiet_window: QuietWindow,
    /// Next local hour expected to be receptive when currently quiet (`None` if already open).
    pub next_receptive_hour: Option<u32>,
    /// Concise human-readable reason for logging/diagnostics.
    pub reason: String,
}

/// Zero-token, pure-Rust learner of user active and quiet hour patterns from local timestamps.
///
/// Deduplicates rapid bursts within each `(local_date, hour)` slot (max 1.0 recency-weighted
/// presence per day-hour), applies exponential recency decay (14-day half-life), models
/// separate weekday/weekend curves with shrinkage blending, tracks live-session recency so
/// late-night sessions smoothly raise availability, and falls back smoothly to a periodic
/// circadian prior until enough history is observed.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UserRhythmModel {
    pub weekday_raw: [f64; 24],
    pub weekend_raw: [f64; 24],
    pub weekday_slots: usize,
    pub weekend_slots: usize,
    pub distinct_days: usize,
    pub total_timestamps: usize,
    /// Age in minutes of the most recent observed user timestamp (`None` if no timestamps).
    pub most_recent_age_mins: Option<f64>,
}

impl Default for UserRhythmModel {
    fn default() -> Self {
        Self {
            weekday_raw: [0.0; 24],
            weekend_raw: [0.0; 24],
            weekday_slots: 0,
            weekend_slots: 0,
            distinct_days: 0,
            total_timestamps: 0,
            most_recent_age_mins: None,
        }
    }
}

/// Smooth periodic cold-start availability prior (`0.10` at 03:00 -> `0.72` at 15:00, zero cliffs).
pub fn smooth_cold_start_prior(local_hour: u32) -> f64 {
    let h = (local_hour % 24) as f64;
    let angle = (h - 15.0) * std::f64::consts::TAU / 24.0;
    let wave = (0.5 * (1.0 + angle.cos())).clamp(0.0, 1.0);
    (0.10 + 0.62 * wave.powf(0.85)).clamp(LEARNED_AVAILABILITY_FLOOR, 0.95)
}

fn live_presence_from_age(age_mins: Option<f64>) -> f64 {
    match age_mins {
        Some(m) if m.is_finite() && m >= 0.0 => (-m / LIVE_PRESENCE_DECAY_MINS).exp().clamp(0.0, 1.0),
        _ => 0.0,
    }
}

fn round3(v: f64) -> f64 {
    (v * 1000.0).round() / 1000.0
}

impl UserRhythmModel {
    /// Load recent local user chat timestamps from SQLite and fit the rhythm model (0 tokens).
    pub fn from_db(db: &EpisodicDb, now_local: DateTime<Local>) -> Self {
        let timestamps = db
            .get_user_interaction_timestamps(DEFAULT_DB_TIMESTAMP_LIMIT)
            .unwrap_or_default();
        Self::from_utc_timestamps(&timestamps, now_local)
    }

    /// Fit from UTC interaction timestamps converted into the local timezone.
    pub fn from_utc_timestamps(timestamps: &[DateTime<Utc>], now_local: DateTime<Local>) -> Self {
        let local_ts: Vec<DateTime<Local>> = timestamps.iter().map(|t| t.with_timezone(&Local)).collect();
        Self::from_local_timestamps(&local_ts, now_local)
    }

    /// Fit from local interaction timestamps relative to `now_local`.
    pub fn from_local_timestamps(timestamps: &[DateTime<Local>], now_local: DateTime<Local>) -> Self {
        let samples: Vec<LocalHourSample> = timestamps
            .iter()
            .filter_map(|ts| {
                let age_days = ((now_local.timestamp() - ts.timestamp()).max(0) as f64) / 86_400.0;
                (age_days <= MAX_LOOKBACK_DAYS).then(|| LocalHourSample {
                    local_date: ts.date_naive(),
                    hour: ts.hour(),
                    is_weekend: matches!(ts.weekday(), Weekday::Sat | Weekday::Sun),
                    age_days,
                })
            })
            .collect();
        Self::from_hour_samples(&samples)
    }

    /// Fit directly from timezone-agnostic `LocalHourSample` entries.
    pub fn from_hour_samples(samples: &[LocalHourSample]) -> Self {
        let mut model = Self { total_timestamps: samples.len(), ..Self::default() };
        let mut slot_weights: HashMap<(NaiveDate, u32, bool), f64> = HashMap::new();
        let mut days: HashSet<NaiveDate> = HashSet::new();
        let mut min_age_days: Option<f64> = None;

        for s in samples {
            if !s.age_days.is_finite() || s.age_days < 0.0 || s.age_days > MAX_LOOKBACK_DAYS {
                continue;
            }
            min_age_days = Some(min_age_days.map_or(s.age_days, |cur| cur.min(s.age_days)));
            let h = s.hour % 24;
            let weight = 0.5_f64.powf(s.age_days / RECENCY_HALF_LIFE_DAYS);
            days.insert(s.local_date);
            let entry = slot_weights.entry((s.local_date, h, s.is_weekend)).or_insert(0.0);
            if weight > *entry {
                *entry = weight;
            }
        }

        for ((_, hour, is_weekend), weight) in slot_weights {
            let idx = (hour % 24) as usize;
            if is_weekend {
                model.weekend_raw[idx] += weight;
                model.weekend_slots += 1;
            } else {
                model.weekday_raw[idx] += weight;
                model.weekday_slots += 1;
            }
        }
        model.distinct_days = days.len();
        model.most_recent_age_mins = min_age_days.map(|d| d * 1440.0);
        model
    }

    pub fn total_slots(&self) -> usize {
        self.weekday_slots + self.weekend_slots
    }

    /// True once enough distinct day-hour presence exists to trust learned active/quiet patterns.
    pub fn is_learned(&self) -> bool {
        self.total_slots() >= MIN_SAMPLES_FOR_LEARNED && self.distinct_days >= MIN_DAYS_FOR_LEARNED
    }

    /// Confidence scalar (`0.0..=1.0`) based on slot volume and distinct calendar days.
    pub fn confidence(&self) -> f64 {
        let slot_ratio = (self.total_slots() as f64 / MIN_SAMPLES_FOR_LEARNED as f64).min(1.0);
        let day_ratio = (self.distinct_days as f64 / MIN_DAYS_FOR_LEARNED as f64).min(1.0);
        (slot_ratio * day_ratio).clamp(0.0, 1.0)
    }

    /// Blended, circularly smoothed hourly activity curve (`0.0..=1.0`) for `is_weekend`.
    pub fn smoothed_activity_curve(&self, is_weekend: bool) -> [f64; 24] {
        let (primary, p_slots, secondary, s_slots) = if is_weekend {
            (&self.weekend_raw, self.weekend_slots as f64, &self.weekday_raw, self.weekday_slots as f64)
        } else {
            (&self.weekday_raw, self.weekday_slots as f64, &self.weekend_raw, self.weekend_slots as f64)
        };
        let (p_norm, s_norm) = (normalize_dist(primary), normalize_dist(secondary));
        let p_weight = if p_slots <= 0.0 {
            0.0
        } else if s_slots <= 0.0 {
            1.0
        } else {
            p_slots / (p_slots + DAY_TYPE_SHRINKAGE_PRIOR)
        };
        let s_weight = 1.0 - p_weight;

        let mut blended = [0.0; 24];
        for h in 0..24 {
            blended[h] = p_weight * p_norm[h] + s_weight * s_norm[h];
        }

        // Circular 3-tap smoothing `[0.20, 0.60, 0.20]` across midnight wrap-around.
        let mut smoothed = [0.0; 24];
        let mut peak = 0.0_f64;
        for h in 0..24 {
            let v = 0.20 * blended[(h + 23) % 24] + 0.60 * blended[h] + 0.20 * blended[(h + 1) % 24];
            smoothed[h] = v;
            peak = peak.max(v);
        }
        if peak > 1e-9 {
            for v in &mut smoothed {
                *v = (*v / peak).clamp(0.0, 1.0);
            }
        }
        smoothed
    }

    /// Derive the primary advisory quiet window for `is_weekend` (or cold-start fallback if unlearned).
    pub fn quiet_window(&self, is_weekend: bool) -> QuietWindow {
        if !self.is_learned() {
            return QuietWindow::default_fallback();
        }
        extract_quiet_window(&self.smoothed_activity_curve(is_weekend))
    }

    /// Smooth continuous historical circadian prior (`0.06..=1.0`) for `(is_weekend, local_hour)`.
    /// Smoothly blends the periodic cold-start prior into the learned curve as confidence grows.
    pub fn hourly_receptivity(&self, is_weekend: bool, local_hour: u32) -> f64 {
        let h = (local_hour % 24) as usize;
        let cold = smooth_cold_start_prior(local_hour);
        if self.total_slots() == 0 {
            return cold;
        }
        let curve = self.smoothed_activity_curve(is_weekend);
        let learned_val = (LEARNED_AVAILABILITY_FLOOR + (1.0 - LEARNED_AVAILABILITY_FLOOR) * curve[h])
            .clamp(LEARNED_AVAILABILITY_FLOOR, 1.0);
        let w = self.confidence().clamp(0.0, 1.0);
        (cold * (1.0 - w) + learned_val * w).clamp(LEARNED_AVAILABILITY_FLOOR, 1.0)
    }

    /// Compute the smooth bandit-ready `AvailabilityPrior` using `now_local` and optional `thalamus`.
    pub fn availability_prior(&self, now_local: DateTime<Local>, thalamus: Option<&ThalamusSnapshot>) -> AvailabilityPrior {
        let is_weekend = matches!(now_local.weekday(), Weekday::Sat | Weekday::Sun);
        let focus_mode = thalamus
            .and_then(|t| t.ios_state.as_ref())
            .and_then(|ios| ios.focus_mode.as_deref());
        self.availability_prior_at(now_local.hour(), is_weekend, focus_mode, self.most_recent_age_mins)
    }

    /// Deterministic smooth `AvailabilityPrior` for `(local_hour, is_weekend, focus_mode, recent_activity_mins)`.
    pub fn availability_prior_at(
        &self,
        local_hour: u32,
        is_weekend: bool,
        focus_mode: Option<&str>,
        recent_activity_mins: Option<f64>,
    ) -> AvailabilityPrior {
        let focus_norm = focus_mode.map(|s| s.trim().to_ascii_lowercase());
        let focus_blocked = matches!(focus_norm.as_deref(), Some("dnd") | Some("sleep"));
        let work_focus = matches!(focus_norm.as_deref(), Some("work"));

        let confidence = self.confidence();
        let circadian_prior = self.hourly_receptivity(is_weekend, local_hour);
        let live_presence = live_presence_from_age(recent_activity_mins);

        // Noisy-OR blend: live late-night activity smoothly lifts availability without distorting history.
        let mut availability = (1.0 - (1.0 - circadian_prior) * (1.0 - 0.85 * live_presence))
            .clamp(LEARNED_AVAILABILITY_FLOOR, 1.0);
        if focus_blocked {
            availability = 0.0;
        } else if work_focus {
            availability = (availability * 0.55).clamp(LEARNED_AVAILABILITY_FLOOR, 1.0);
        }

        let quiet_prior = (1.0 - availability).clamp(0.0, 1.0);
        let score_bias = if focus_blocked {
            -0.85
        } else {
            let centered = availability - 0.50;
            let raw_bias = if centered < 0.0 { centered * 0.72 } else { centered * 0.30 };
            let strength = (0.60 + 0.40 * confidence).max(live_presence);
            (raw_bias * strength).clamp(-0.36, 0.15)
        };

        AvailabilityPrior {
            availability: round3(availability),
            quiet_prior: round3(quiet_prior),
            circadian_prior: round3(circadian_prior),
            live_presence: round3(live_presence),
            score_bias: round3(score_bias),
            focus_blocked,
            confidence: round3(confidence),
        }
    }

    /// Assess current receptivity and smooth prior using `now_local` and optional `thalamus`.
    pub fn assess(&self, now_local: DateTime<Local>, thalamus: Option<&ThalamusSnapshot>) -> ReceptivityAssessment {
        let is_weekend = matches!(now_local.weekday(), Weekday::Sat | Weekday::Sun);
        let focus_mode = thalamus
            .and_then(|t| t.ios_state.as_ref())
            .and_then(|ios| ios.focus_mode.as_deref());
        self.assess_at_with_recency(now_local.hour(), is_weekend, focus_mode, self.most_recent_age_mins)
    }

    /// Deterministic timezone-pure assessment helper for `(local_hour, is_weekend, focus_mode)`.
    pub fn assess_at(&self, local_hour: u32, is_weekend: bool, focus_mode: Option<&str>) -> ReceptivityAssessment {
        self.assess_at_with_recency(local_hour, is_weekend, focus_mode, self.most_recent_age_mins)
    }

    /// Deterministic assessment with explicit `recent_activity_mins` override (e.g. live late-night tests).
    pub fn assess_at_with_recency(
        &self,
        local_hour: u32,
        is_weekend: bool,
        focus_mode: Option<&str>,
        recent_activity_mins: Option<f64>,
    ) -> ReceptivityAssessment {
        let h = local_hour % 24;
        let focus_norm = focus_mode.map(|s| s.trim().to_ascii_lowercase());
        let work_focus = matches!(focus_norm.as_deref(), Some("work"));
        let prior = self.availability_prior_at(h, is_weekend, focus_mode, recent_activity_mins);

        let quiet_window = self.quiet_window(is_weekend);
        let circadian_quiet = quiet_window.contains(h) && prior.availability < SOFT_QUIET_AVAILABILITY_THRESHOLD;
        let in_quiet_window = prior.focus_blocked || circadian_quiet;
        // Zero circadian hard gates: only explicit OS Focus (`dnd`/`sleep`) hard-blocks proactive nudges.
        let allow_proactive_nudge = !prior.focus_blocked;
        let allow_urgent_checkin = !matches!(focus_norm.as_deref(), Some("sleep"));
        let next_receptive_hour = if in_quiet_window && !prior.focus_blocked {
            self.find_next_receptive_hour(h, is_weekend, &quiet_window)
        } else {
            None
        };

        let day_label = if is_weekend { "weekend" } else { "weekday" };
        let reason = if prior.focus_blocked {
            format!("Suppressed: iOS Focus '{}' active", focus_norm.as_deref().unwrap_or("dnd"))
        } else if circadian_quiet {
            let src = if quiet_window.learned { "learned" } else { "prior" };
            format!(
                "Soft quiet prior ({src} {day_label} {:02}:00..{:02}:00, avail {:.0}%, bias {:+.2})",
                quiet_window.start_hour, quiet_window.end_hour_exclusive, prior.availability * 100.0, prior.score_bias
            )
        } else if prior.live_presence >= 0.35 && quiet_window.contains(h) {
            format!(
                "Active late-night session ({day_label} {:02}:00, avail {:.0}%, live {:.0}%)",
                h, prior.availability * 100.0, prior.live_presence * 100.0
            )
        } else if work_focus {
            format!("Open with work-focus dampening ({day_label} {:02}:00, avail {:.0}%)", h, prior.availability * 100.0)
        } else {
            format!(
                "Receptive ({day_label} {:02}:00, avail {:.0}%, confidence {:.0}%)",
                h, prior.availability * 100.0, prior.confidence * 100.0
            )
        };

        ReceptivityAssessment {
            local_hour: h,
            is_weekend,
            receptivity: prior.availability,
            prior,
            in_quiet_window,
            focus_blocked: prior.focus_blocked,
            allow_proactive_nudge,
            allow_urgent_checkin,
            confidence: prior.confidence,
            quiet_window,
            next_receptive_hour,
            reason,
        }
    }

    /// Evaluate hard-suppression eligibility for a proactive trigger kind.
    ///
    /// Only explicit OS Focus modes hard-block (`sleep` blocks all; `dnd` blocks non-urgent).
    /// Circadian quiet hours are never hard-gated here—they flow as smooth `AvailabilityPrior`
    /// features/biases into contextual bandits (`BasalGanglia` / `ChannelInstinctPolicy`).
    pub fn allows_trigger(&self, trigger_kind: &str, assessment: &ReceptivityAssessment) -> bool {
        match trigger_kind {
            "daily" | "oneshot" | "hrv_deviation" => assessment.allow_urgent_checkin,
            _ => assessment.allow_proactive_nudge,
        }
    }

    fn find_next_receptive_hour(&self, from_hour: u32, is_weekend: bool, quiet_window: &QuietWindow) -> Option<u32> {
        for offset in 1..=24 {
            let candidate = (from_hour + offset) % 24;
            if !quiet_window.contains(candidate)
                && self.hourly_receptivity(is_weekend, candidate) >= SOFT_QUIET_AVAILABILITY_THRESHOLD
            {
                return Some(candidate);
            }
        }
        (quiet_window.duration_hours > 0 && quiet_window.duration_hours < 24)
            .then_some(quiet_window.end_hour_exclusive % 24)
    }
}

fn normalize_dist(raw: &[f64; 24]) -> [f64; 24] {
    let sum: f64 = raw.iter().copied().filter(|v| v.is_finite() && *v > 0.0).sum();
    if sum <= 1e-9 {
        return [0.0; 24];
    }
    std::array::from_fn(|i| raw[i].max(0.0) / sum)
}

/// Find the longest circular contiguous quiet run in a peak-normalized `[0.0..=1.0]` curve.
fn extract_quiet_window(curve: &[f64; 24]) -> QuietWindow {
    let is_quiet: [bool; 24] = std::array::from_fn(|h| curve[h] < QUIET_RELATIVE_THRESHOLD);
    if is_quiet.iter().all(|&q| q) {
        return QuietWindow::default_fallback();
    }

    let anchor = is_quiet.iter().position(|&q| !q).unwrap_or(0);
    let (mut best_start, mut best_len, mut cur_start, mut cur_len) = (0usize, 0usize, 0usize, 0usize);
    for step in 0..24 {
        let h = (anchor + step) % 24;
        if is_quiet[h] {
            if cur_len == 0 {
                cur_start = h;
            }
            cur_len += 1;
            if cur_len > best_len {
                best_len = cur_len;
                best_start = cur_start;
            }
        } else {
            cur_len = 0;
        }
    }

    if best_len as u32 >= MIN_QUIET_RUN_HOURS {
        return QuietWindow {
            start_hour: best_start as u32,
            end_hour_exclusive: ((best_start + best_len) % 24) as u32,
            duration_hours: best_len as u32,
            learned: true,
        };
    }

    // Fallback trough when activity spans most hours but a distinct low-activity block exists.
    let mut min_avg = f64::MAX;
    let mut min_start = 0usize;
    for start in 0..24 {
        let avg = (0..FALLBACK_TROUGH_HOURS).map(|k| curve[(start + k) % 24]).sum::<f64>()
            / FALLBACK_TROUGH_HOURS as f64;
        if avg < min_avg {
            min_avg = avg;
            min_start = start;
        }
    }
    if min_avg < 0.25 {
        QuietWindow {
            start_hour: min_start as u32,
            end_hour_exclusive: ((min_start + FALLBACK_TROUGH_HOURS) % 24) as u32,
            duration_hours: FALLBACK_TROUGH_HOURS as u32,
            learned: true,
        }
    } else {
        QuietWindow::none_learned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::curiosity::CuriosityEngine;
    use chrono::{Duration, TimeZone};

    fn sample(day_offset: i64, hour: u32, is_weekend: bool, age_days: f64) -> LocalHourSample {
        let base = NaiveDate::from_ymd_opt(2026, 12, 1).unwrap();
        LocalHourSample { local_date: base + Duration::days(day_offset), hour, is_weekend, age_days }
    }

    fn build_schedule(days: std::ops::Range<i64>, hours: &[u32], is_weekend: bool, base_age: f64) -> Vec<LocalHourSample> {
        let mut out = Vec::new();
        for d in days {
            for &h in hours {
                out.push(sample(d, h, is_weekend, base_age));
            }
        }
        out
    }

    #[test]
    fn cold_start_exposes_smooth_prior_without_hard_gating_3am() {
        let model = UserRhythmModel::default();
        assert!(!model.is_learned());
        assert_eq!(model.confidence(), 0.0);

        let late = model.assess_at(3, false, None);
        assert!(late.in_quiet_window && !late.focus_blocked && !late.quiet_window.learned);
        assert!(late.allow_proactive_nudge, "3am must not be hard-gated on top of bandits");
        assert!(late.prior.availability > 0.05 && late.prior.availability < 0.20);
        assert!(late.prior.quiet_prior > 0.80 && late.prior.quiet_prior < 0.95);
        assert!(late.prior.score_bias < 0.0 && late.prior.score_bias > -0.25);
        assert_eq!(late.next_receptive_hour, Some(8));

        let day = model.assess_at(15, false, None);
        assert!(!day.in_quiet_window && day.allow_proactive_nudge && day.next_receptive_hour.is_none());
        assert!(day.prior.availability > 0.65 && day.prior.score_bias > 0.0);

        // Cold-start prior must be smooth (no abrupt cliff across 22->23 or 07->08).
        for h in 0..24 {
            let delta = (smooth_cold_start_prior(h) - smooth_cold_start_prior((h + 1) % 24)).abs();
            assert!(delta < 0.12, "cold-start prior cliff at {h}:00 (delta={delta:.3})");
        }
    }

    #[test]
    fn live_late_night_activity_smoothly_lifts_3am_availability_prior() {
        let model = UserRhythmModel::from_hour_samples(&build_schedule(0..6, &[9, 12, 15, 18, 21], false, 2.0));
        let asleep = model.assess_at_with_recency(3, false, None, Some(300.0));
        let late_night = model.assess_at_with_recency(3, false, None, Some(10.0));

        assert!(asleep.in_quiet_window && asleep.prior.availability < 0.15 && asleep.prior.quiet_prior > 0.85);
        assert!(!late_night.in_quiet_window, "recent 3am activity should clear advisory quiet window");
        assert!(late_night.prior.live_presence > 0.70);
        assert!(late_night.prior.availability > 0.65, "expected high 3am availability: {:?}", late_night.prior);
        assert!(late_night.prior.as_bandit_quiet_feature() < 0.35);
        assert!(late_night.prior.score_bias > 0.0);
    }

    #[test]
    fn learns_night_owl_schedule_and_shifts_quiet_window_to_morning() {
        let samples = build_schedule(0..5, &[14, 17, 20, 22, 23, 0, 1], false, 2.0);
        let model = UserRhythmModel::from_hour_samples(&samples);
        assert!(model.is_learned());

        let midnight = model.assess_at(0, false, None);
        assert!(!midnight.in_quiet_window && midnight.receptivity > 0.5);

        let morning = model.assess_at(8, false, None);
        assert!(morning.in_quiet_window && morning.allow_proactive_nudge && morning.quiet_window.learned);
        assert!(morning.prior.score_bias < -0.20);
        assert!(matches!(morning.next_receptive_hour, Some(12..=14)));
    }

    #[test]
    fn learns_early_bird_schedule_and_softly_quiets_late_evening() {
        let samples = build_schedule(0..5, &[5, 7, 10, 13, 16, 18], false, 2.0);
        let model = UserRhythmModel::from_hour_samples(&samples);
        assert!(model.is_learned());
        assert!(!model.assess_at(6, false, None).in_quiet_window);

        let late_eve = model.assess_at(22, false, None);
        assert!(late_eve.in_quiet_window && late_eve.allow_proactive_nudge);
        assert!(late_eve.prior.quiet_prior > 0.80);
        assert!(matches!(late_eve.next_receptive_hour, Some(4..=6)));
    }

    #[test]
    fn single_past_night_burst_does_not_shatter_learned_quiet_window() {
        let mut samples = build_schedule(0..6, &[9, 11, 14, 17, 19, 21], false, 2.0);
        for _ in 0..30 {
            samples.push(sample(5, 3, false, 0.25)); // 6 hours ago
        }
        let model = UserRhythmModel::from_hour_samples(&samples);
        let three_am = model.assess_at(3, false, None);
        assert!(three_am.in_quiet_window, "stale single-night burst should stay quiet: {three_am:?}");
    }

    #[test]
    fn separates_weekday_and_weekend_schedules_with_shrinkage() {
        let mut samples = build_schedule(0..6, &[7, 9, 12, 16, 19], false, 2.0);
        samples.extend(build_schedule(10..14, &[12, 15, 19, 22, 0, 1], true, 1.0));
        let model = UserRhythmModel::from_hour_samples(&samples);

        assert!(!model.assess_at(8, false, None).in_quiet_window);
        assert!(model.assess_at(8, true, None).in_quiet_window);
        assert!(!model.assess_at(0, true, None).in_quiet_window);
    }

    #[test]
    fn recency_decay_adapts_when_user_schedule_shifts() {
        let mut samples = build_schedule(0..5, &[6, 9, 12, 15, 18], false, 60.0);
        samples.extend(build_schedule(60..65, &[14, 17, 20, 23, 0, 1], false, 1.0));
        let model = UserRhythmModel::from_hour_samples(&samples);

        assert!(!model.assess_at(0, false, None).in_quiet_window);
        assert!(model.assess_at(7, false, None).in_quiet_window);
    }

    #[test]
    fn explicit_focus_hard_blocks_while_circadian_trough_remains_soft_prior() {
        let model = UserRhythmModel::from_hour_samples(&build_schedule(0..5, &[9, 12, 15, 18, 21], false, 1.0));

        let dnd = model.assess_at(15, false, Some("dnd"));
        assert!(dnd.focus_blocked && dnd.in_quiet_window && dnd.receptivity == 0.0);
        assert_eq!(dnd.prior.quiet_prior, 1.0);
        assert!(!model.allows_trigger("social_rhythm", &dnd));
        assert!(model.allows_trigger("hrv_deviation", &dnd));

        let sleep = model.assess_at(15, false, Some("sleep"));
        assert!(!model.allows_trigger("daily", &sleep) && !model.allows_trigger("hrv_deviation", &sleep));

        let quiet_night = model.assess_at(3, false, None);
        assert!(quiet_night.in_quiet_window && !quiet_night.focus_blocked);
        assert!(model.allows_trigger("curiosity_excitement", &quiet_night), "no hard circadian gate");
        assert!(model.allows_trigger("social_rhythm", &quiet_night), "no hard circadian gate");
        assert!(model.allows_trigger("daily", &quiet_night));
    }

    #[test]
    fn uniform_24h_activity_returns_no_forced_quiet_window() {
        let hours: Vec<u32> = (0..24).collect();
        let model = UserRhythmModel::from_hour_samples(&build_schedule(0..4, &hours, false, 1.0));
        let qw = model.quiet_window(false);
        assert_eq!(qw.duration_hours, 0);
        assert!(!qw.contains(3) && !model.assess_at(3, false, None).in_quiet_window);
    }

    #[test]
    fn loads_user_timestamps_from_sqlite_and_ignores_assistant_rows() {
        let nanos = Utc::now().timestamp_nanos_opt().unwrap_or(0);
        let db_path = std::env::temp_dir().join(format!("subcore_rhythm_{}_{}.db", std::process::id(), nanos));
        let db = EpisodicDb::open(&db_path).unwrap();
        for i in 0..10 {
            db.insert_chat_message("user", &format!("ping {i}"), None, false).unwrap();
            db.insert_chat_message("assistant", &format!("reply {i}"), None, true).unwrap();
        }
        let model = UserRhythmModel::from_db(&db, Local::now());
        assert_eq!(model.total_timestamps, 10);
        assert_eq!(model.distinct_days, 1);
        assert!(!model.is_learned());
        assert!(model.most_recent_age_mins.is_some_and(|m| m < 5.0));
        let _ = std::fs::remove_file(&db_path);
    }

    #[test]
    fn curiosity_quiet_helper_uses_smooth_rhythm_and_live_late_night_presence() {
        let night_owl = UserRhythmModel::from_hour_samples(&build_schedule(0..5, &[14, 17, 20, 22, 23, 0, 1], false, 2.0));
        let day_worker = UserRhythmModel::from_hour_samples(&build_schedule(0..5, &[9, 12, 15, 18, 21], false, 2.0));
        let mut day_worker_late = day_worker.clone();
        day_worker_late.most_recent_age_mins = Some(8.0);

        let th = ThalamusSnapshot {
            fused_hr: Some(62.0), fused_hrv: Some(65.0), fused_stress: Some(25.0),
            fused_sleep: Some(82.0), fused_recovery: Some(80.0), fused_energy: 0.78, fused_strain: 0.22,
            solar_elevation_deg: Some(-10.0), solar_phase: "night".to_string(),
            top_salience: vec![], ios_state: None, fusion_count: 1, last_fusion_at: Utc::now(),
        };
        let midnight = Local.with_ymd_and_hms(2026, 6, 3, 0, 15, 0).single().unwrap();
        let three_am = Local.with_ymd_and_hms(2026, 6, 3, 3, 15, 0).single().unwrap();
        let morning = Local.with_ymd_and_hms(2026, 6, 3, 8, 15, 0).single().unwrap();

        assert!(CuriosityEngine::is_quiet_hours_or_dnd(midnight, &th));
        assert!(!CuriosityEngine::is_quiet_hours_or_dnd(morning, &th));
        assert!(!CuriosityEngine::is_quiet_hours_or_dnd_with_rhythm(midnight, &th, Some(&night_owl)));
        assert!(CuriosityEngine::is_quiet_hours_or_dnd_with_rhythm(morning, &th, Some(&night_owl)));
        assert!(CuriosityEngine::is_quiet_hours_or_dnd_with_rhythm(three_am, &th, Some(&day_worker)));
        assert!(!CuriosityEngine::is_quiet_hours_or_dnd_with_rhythm(three_am, &th, Some(&day_worker_late)));
    }
}
