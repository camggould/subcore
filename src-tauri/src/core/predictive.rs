use std::collections::VecDeque;

use chrono::{Local, Timelike, Utc};
use serde::{Deserialize, Serialize};

use crate::schemas::{StateVector, TelemetryTick};

const DIM: usize = 12;

/// Persisted per-hour circadian rhythm cell learned online from your real COROS + Mac behavior.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HourProfile {
    pub samples: u64,
    pub mean_vec: [f64; DIM],
}

impl Default for HourProfile {
    fn default() -> Self {
        Self {
            samples: 0,
            mean_vec: [0.5; DIM],
        }
    }
}

/// Persisted state of the online Subcortical Pattern Learner.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LearnedPatternState {
    pub hourly: Vec<HourProfile>, // 24 slots (0..23)
    pub global_vec: [f64; DIM],
    pub global_samples: u64,
    pub ema_surprise: f64,
    pub rolling_hrv_mean: Option<f64>,
    #[serde(default)]
    pub hrv_alerted_today: Option<String>,
    #[serde(default)]
    pub last_routine_wake_at: Option<chrono::DateTime<Utc>>,
}

impl Default for LearnedPatternState {
    fn default() -> Self {
        Self {
            hourly: vec![HourProfile::default(); 24],
            global_vec: [0.5; DIM],
            global_samples: 0,
            ema_surprise: 0.25,
            rolling_hrv_mean: None,
            hrv_alerted_today: None,
            last_routine_wake_at: None,
        }
    }
}

#[derive(Debug, Clone)]
pub struct DetectedAnomaly {
    pub event_type: String,
    pub payload_json: String,
    pub proactive_prompt: Option<String>,
}

/// Online circadian + biometric pattern learner that actively tracks:
/// - 24-hour personal rhythm (what you normally do & how your body behaves at each hour)
/// - Continuous focus streaks & context-switching fragmentation
/// - Physiological strain (HRV vs 7d baseline, recovery %, sleep score, stress)
pub struct PredictiveCore {
    ema_alpha: f64,
    pub learned: LearnedPatternState,
    last_app_category: Option<String>,
    focus_streak_ticks: u64,
    recent_switches: VecDeque<chrono::DateTime<Utc>>,
    last_workout_id: Option<String>,
    high_surprise_streak: u32,
    strain_alerted_this_streak: bool,
}

impl PredictiveCore {
    pub fn new(ema_alpha: f64, persisted: Option<LearnedPatternState>) -> Self {
        let mut learned = persisted.unwrap_or_default();
        if learned.hourly.len() != 24 {
            learned.hourly = vec![HourProfile::default(); 24];
        }
        Self {
            ema_alpha: ema_alpha.clamp(0.01, 1.0),
            learned,
            last_app_category: None,
            focus_streak_ticks: 0,
            recent_switches: VecDeque::with_capacity(32),
            last_workout_id: None,
            high_surprise_streak: 0,
            strain_alerted_this_streak: false,
        }
    }

    pub fn set_last_workout_id(&mut self, id: Option<String>) {
        self.last_workout_id = id;
    }

    pub fn learned_hours_count(&self) -> usize {
        self.learned.hourly.iter().filter(|h| h.samples > 0).count()
    }

    pub fn context_switches_last_10m(&self) -> usize {
        self.recent_switches.len()
    }

    pub fn focus_streak_minutes(&self, tick_interval_sec: u64) -> f64 {
        ((self.focus_streak_ticks as f64) * (tick_interval_sec as f64) / 60.0 * 10.0).round() / 10.0
    }

    pub fn hrv_delta_pct(&self, tick: &TelemetryTick) -> Option<f64> {
        let cur = tick.hrv_ms?;
        let base = tick.hrv_7d_baseline_ms.or(self.learned.rolling_hrv_mean)?;
        if base <= 0.0 {
            return None;
        }
        Some((((cur - base) / base) * 1000.0).round() / 10.0)
    }

    pub fn encode_tick(tick: &TelemetryTick) -> [f64; DIM] {
        let hr = tick.hr_bpm.map(|v| ((v - 45.0) / 115.0).clamp(0.0, 1.0)).unwrap_or(0.35);
        let hrv = tick.hrv_ms.map(|v| (v / 120.0).clamp(0.0, 1.0)).unwrap_or(0.55);
        let stress = tick.stress_score.map(|v| (v / 100.0).clamp(0.0, 1.0)).unwrap_or(0.30);
        let sleep = tick.sleep_score.map(|v| (v / 100.0).clamp(0.0, 1.0)).unwrap_or(0.78);
        let recovery = tick.recovery_pct.map(|v| (v / 100.0).clamp(0.0, 1.0)).unwrap_or(0.75);
        let load = tick.training_load.map(|v| (v / 150.0).clamp(0.0, 1.0)).unwrap_or(0.40);
        let wiz_br = tick
            .wiz_brightness
            .map(|v| (v as f64 / 255.0).clamp(0.0, 1.0))
            .unwrap_or(0.50);
        let idle = tick
            .mac_idle_sec
            .map(|v| (v / 600.0).clamp(0.0, 1.0))
            .unwrap_or(0.05);

        let cat = tick.mac_app_category.as_deref().unwrap_or("other");
        let is_coding = if cat == "coding" { 1.0 } else { 0.0 };
        let is_comms = if cat == "comms" { 1.0 } else { 0.0 };
        let is_reading = if cat == "reading" { 1.0 } else { 0.0 };
        let is_media = if cat == "media" { 1.0 } else { 0.0 };

        [
            hr, hrv, stress, sleep, recovery, load, wiz_br, idle, is_coding, is_comms, is_reading,
            is_media,
        ]
    }

    pub fn step(
        &mut self,
        tick: &TelemetryTick,
        plasticity_locked: bool,
        tick_interval_sec: u64,
    ) -> (StateVector, Vec<DetectedAnomaly>) {
        let now = Utc::now();
        let hour = Local::now().hour() as usize;
        let obs = Self::encode_tick(tick);

        // 1. Track focus streak & context-switching fragmentation
        let cur_cat = tick.mac_app_category.clone().unwrap_or_else(|| "other".to_string());
        if let Some(prev_cat) = &self.last_app_category {
            if prev_cat != &cur_cat {
                self.recent_switches.push_back(now);
                if cur_cat == "idle" || prev_cat == "idle" {
                    self.focus_streak_ticks = 0;
                    self.strain_alerted_this_streak = false;
                }
            }
        }
        if cur_cat != "idle" {
            self.focus_streak_ticks += 1;
        } else {
            self.focus_streak_ticks = 0;
            self.strain_alerted_this_streak = false;
        }
        self.last_app_category = Some(cur_cat.clone());

        // Keep only switches within last 10 minutes
        while let Some(ts) = self.recent_switches.front() {
            if (now - *ts).num_seconds() > 600 {
                self.recent_switches.pop_front();
            } else {
                break;
            }
        }

        // 2. Compare against learned circadian hour profile (falling back to global profile)
        let expected = if self.learned.hourly[hour].samples >= 3 {
            self.learned.hourly[hour].mean_vec
        } else if self.learned.global_samples > 0 {
            self.learned.global_vec
        } else {
            obs
        };

        let mse: f64 = obs
            .iter()
            .zip(expected.iter())
            .map(|(a, b)| (a - b).powi(2))
            .sum::<f64>()
            / (DIM as f64);

        let circadian_surprise = (mse.sqrt() * 2.0).clamp(0.0, 1.0);

        // Add physiological deviation into surprise if HRV dropped sharply vs 7d baseline
        let hrv_delta = self.hrv_delta_pct(tick);
        let physio_surprise = hrv_delta
            .map(|d| (d.abs() / 35.0).clamp(0.0, 1.0))
            .unwrap_or(0.0);

        let raw_surprise = (0.65 * circadian_surprise + 0.35 * physio_surprise).clamp(0.0, 1.0);
        self.learned.ema_surprise =
            self.learned.ema_surprise * (1.0 - self.ema_alpha) + raw_surprise * self.ema_alpha;

        // 3. Online learning update (unless plasticity is frozen)
        if !plasticity_locked {
            let hp = &mut self.learned.hourly[hour];
            if hp.samples == 0 {
                hp.mean_vec = obs;
            } else {
                let lr = (1.0 / ((hp.samples + 1) as f64)).max(0.08);
                for i in 0..DIM {
                    hp.mean_vec[i] = hp.mean_vec[i] * (1.0 - lr) + obs[i] * lr;
                }
            }
            hp.samples += 1;

            if self.learned.global_samples == 0 {
                self.learned.global_vec = obs;
            } else {
                let glr = 0.05;
                for i in 0..DIM {
                    self.learned.global_vec[i] =
                        self.learned.global_vec[i] * (1.0 - glr) + obs[i] * glr;
                }
            }
            self.learned.global_samples += 1;

            if let Some(hrv) = tick.hrv_ms {
                self.learned.rolling_hrv_mean = Some(match self.learned.rolling_hrv_mean {
                    Some(prev) => prev * 0.90 + hrv * 0.10,
                    None => tick.hrv_7d_baseline_ms.unwrap_or(hrv),
                });
            }
        }

        // 4. Compute grounded physiological + behavioral StateVector
        let familiarity = (1.0 - self.learned.ema_surprise).clamp(0.0, 1.0);

        let sleep_norm = obs[3];
        let recovery_norm = obs[4];
        let hrv_factor = hrv_delta
            .map(|d| (0.70 + d / 60.0).clamp(0.15, 1.0))
            .unwrap_or(obs[1]);
        let stress_norm = obs[2];

        let energy = (0.35 * recovery_norm
            + 0.30 * sleep_norm
            + 0.20 * hrv_factor
            + 0.15 * (1.0 - stress_norm))
            .clamp(0.0, 1.0);

        let switch_pressure = (self.recent_switches.len() as f64 / 8.0).clamp(0.0, 1.0);
        let fatigue_pressure = (1.0 - recovery_norm).clamp(0.0, 1.0);
        let friction = (0.40 * stress_norm
            + 0.30 * switch_pressure
            + 0.20 * fatigue_pressure
            + 0.10 * self.learned.ema_surprise)
            .clamp(0.0, 1.0);

        let r4 = |v: f64| (v * 10_000.0).round() / 10_000.0;
        let state = StateVector {
            timestamp: now,
            familiarity: r4(familiarity),
            energy: r4(energy),
            surprise: r4(self.learned.ema_surprise),
            friction: r4(friction),
            plasticity_locked,
        };

        // 5. Emit real episodic anomalies & proactive triggers
        let mut anomalies: Vec<DetectedAnomaly> = Vec::new();
        let today_str = Local::now().format("%Y-%m-%d").to_string();

        // A. HRV drop > 15% below 7-day baseline (persisted once per day across restarts)
        if let Some(delta_pct) = hrv_delta {
            if delta_pct <= -15.0 && self.learned.hrv_alerted_today.as_deref() != Some(&today_str) {
                self.learned.hrv_alerted_today = Some(today_str.clone());
                let payload = serde_json::json!({
                    "hrv_ms": tick.hrv_ms,
                    "baseline_ms": tick.hrv_7d_baseline_ms.or(self.learned.rolling_hrv_mean),
                    "delta_pct": delta_pct,
                })
                .to_string();
                anomalies.push(DetectedAnomaly {
                    event_type: "hrv_deviation".to_string(),
                    payload_json: payload,
                    proactive_prompt: Some(format!(
                        "Give a calm, brief 2-sentence proactive check-in: the user's HRV dropped {:.1}% below their 7-day baseline (now {:.0} ms). Offer one grounded suggestion without being preachy.",
                        delta_pct.abs(),
                        tick.hrv_ms.unwrap_or(0.0)
                    )),
                });
            }
        }

        // B. New COROS workout completed
        if let Some(wid) = &tick.last_workout_id {
            if let Some(prev_wid) = &self.last_workout_id {
                if prev_wid != wid {
                    let summary = tick
                        .last_workout_summary
                        .clone()
                        .unwrap_or_else(|| "Completed workout".to_string());
                    let payload = serde_json::json!({
                        "workout_id": wid,
                        "summary": summary,
                    })
                    .to_string();
                    anomalies.push(DetectedAnomaly {
                        event_type: "workout_completed".to_string(),
                        payload_json: payload,
                        proactive_prompt: Some(format!(
                            "Give a concise 2-sentence proactive check-in acknowledging the user's newly synced COROS workout: \"{summary}\". Keep it grounded and supportive."
                        )),
                    });
                }
            }
            self.last_workout_id = Some(wid.clone());
        }

        // C. Deep focus strain (>60m continuous work while energy is low or friction high)
        let streak_min = self.focus_streak_minutes(tick_interval_sec);
        if streak_min >= 60.0
            && (energy < 0.55 || friction > 0.60)
            && !self.strain_alerted_this_streak
        {
            self.strain_alerted_this_streak = true;
            let payload = serde_json::json!({
                "focus_streak_min": streak_min,
                "category": cur_cat,
                "energy": state.energy,
                "friction": state.friction,
            })
            .to_string();
            anomalies.push(DetectedAnomaly {
                event_type: "focus_strain".to_string(),
                payload_json: payload,
                proactive_prompt: Some(format!(
                    "Give a gentle 1-2 sentence proactive nudge: the user has been continuously {} for {:.0} minutes while energy is {:.2} and friction is {:.2}. Suggest a brief reset.",
                    cur_cat, streak_min, state.energy, state.friction
                )),
            });
        }

        // D. Sustained routine shift — wake the agent to proactively inquire about the schedule deviation
        if state.surprise >= 0.62 && self.learned.hourly[hour].samples >= 3 {
            self.high_surprise_streak += 1;
            let cooled_down = self
                .learned
                .last_routine_wake_at
                .map(|t| (now - t).num_minutes() >= 120)
                .unwrap_or(true);
            if self.high_surprise_streak >= 3 && cooled_down {
                self.learned.last_routine_wake_at = Some(now);
                let expected_cat = {
                    let e = self.learned.hourly[hour].mean_vec;
                    let pairs = [
                        ("coding", e[8]),
                        ("comms", e[9]),
                        ("reading", e[10]),
                        ("media", e[11]),
                    ];
                    pairs
                        .into_iter()
                        .max_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal))
                        .filter(|(_, score)| *score > 0.25)
                        .map(|(name, _)| name)
                        .unwrap_or("idle/other")
                };
                let payload = serde_json::json!({
                    "hour": hour,
                    "surprise": state.surprise,
                    "expected_category": expected_cat,
                    "current_category": cur_cat,
                })
                .to_string();
                anomalies.push(DetectedAnomaly {
                    event_type: "routine_shift".to_string(),
                    payload_json: payload,
                    proactive_prompt: Some(format!(
                        "Wake up and proactively send a brief, natural 1-2 sentence check-in: \
                         the user's current pattern at {:02}:00 deviates significantly from their learned schedule \
                         (surprise {:.2}; typically {} at this hour, currently {}). \
                         Gently inquire what shifted in their day or schedule.",
                        hour, state.surprise, expected_cat, cur_cat
                    )),
                });
            }
        } else {
            self.high_surprise_streak = 0;
        }

        (state, anomalies)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_hrv_deviation_and_learns_circadian_hour() {
        let mut core = PredictiveCore::new(0.25, None);
        let mut tick = TelemetryTick::empty("composite");
        tick.hr_bpm = Some(62.0);
        tick.hrv_ms = Some(40.0);
        tick.hrv_7d_baseline_ms = Some(60.0); // -33.3% drop
        tick.stress_score = Some(55.0);
        tick.sleep_score = Some(70.0);
        tick.recovery_pct = Some(48.0);
        tick.mac_app_category = Some("coding".to_string());

        let (state, anomalies) = core.step(&tick, false, 30);
        assert!(state.energy < 0.65);
        assert_eq!(core.learned_hours_count(), 1);
        assert!(anomalies.iter().any(|a| a.event_type == "hrv_deviation"));
    }
}
