use chrono::{DateTime, Datelike, Local, Timelike, Utc};
use serde::{Deserialize, Serialize};

use crate::schemas::{
    IosSignalPayload, IosState, SalienceDelta, StateVector, TelemetryTick, ThalamusSnapshot,
};

/// Continuous-time scalar Kalman filter for an irregular multi-rate sensory channel.
///
/// Between observations separated by `dt_sec`, process uncertainty grows as `P += q_per_sec * dt_sec`.
/// When a new measurement `y` arrives, the standardized innovation (z-score)
/// `(y - x_hat) / sqrt(P + r_obs)` provides an immediate, principled salience signal.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScalarKalmanChannel {
    pub estimate: Option<f64>,
    /// Slow adaptive baseline (frozen when `plasticity_locked = true`).
    pub baseline: Option<f64>,
    pub variance: f64,
    pub q_per_sec: f64,
    pub r_obs: f64,
    pub last_updated: Option<DateTime<Utc>>,
    pub last_z_score: f64,
    pub samples: u64,
}

impl ScalarKalmanChannel {
    pub fn new(initial_variance: f64, q_per_sec: f64, r_obs: f64) -> Self {
        Self {
            estimate: None,
            baseline: None,
            variance: initial_variance,
            q_per_sec,
            r_obs,
            last_updated: None,
            last_z_score: 0.0,
            samples: 0,
        }
    }

    /// Observe a measurement at `now`. Returns the standardized innovation `z_score`
    /// (compared against prior state & baseline).
    pub fn observe(&mut self, value: f64, now: DateTime<Utc>, plasticity_locked: bool) -> f64 {
        let Some(prev_est) = self.estimate else {
            self.estimate = Some(value);
            self.baseline = Some(value);
            self.variance = self.r_obs;
            self.last_updated = Some(now);
            self.last_z_score = 0.0;
            self.samples = 1;
            return 0.0;
        };

        let dt_sec = self
            .last_updated
            .map(|t| (now - t).num_seconds().max(1) as f64)
            .unwrap_or(30.0)
            .min(86_400.0);

        // 1. Predict step: uncertainty expands with elapsed time since last observation
        let p_pred = (self.variance + self.q_per_sec * dt_sec).min(self.r_obs * 25.0);
        let s = (p_pred + self.r_obs).max(1e-6);

        // 2. Standardized innovation against both short-term filter and long-term baseline
        let innovation_short = value - prev_est;
        let z_short = innovation_short / s.sqrt();

        let z_base = self
            .baseline
            .map(|b| (value - b) / (self.r_obs * 1.5).sqrt().max(1e-6))
            .unwrap_or(z_short);

        // Blend short-term jump and baseline drift so sustained shifts stay salient
        let z = (0.55 * z_short + 0.45 * z_base).clamp(-6.0, 6.0);

        // 3. Kalman update step
        let k = p_pred / s;
        let next_est = prev_est + k * innovation_short;
        let next_var = ((1.0 - k) * p_pred).max(self.r_obs * 0.05);

        self.estimate = Some(next_est);
        self.variance = next_var;
        self.last_updated = Some(now);
        self.last_z_score = (z * 100.0).round() / 100.0;
        self.samples += 1;

        // 4. Slow baseline adaptation (frozen when Plasticity Gate is locked)
        if !plasticity_locked {
            let lr = 0.04;
            self.baseline = Some(match self.baseline {
                Some(b) => b * (1.0 - lr) + value * lr,
                None => value,
            });
        }

        self.last_z_score
    }
}

/// Pure-math NOAA-style solar elevation angle (degrees above horizon) for circadian anchoring.
/// Zero external network calls required.
pub fn compute_solar_elevation_deg(lat_deg: f64, lon_deg: f64, now: DateTime<Utc>) -> f64 {
    let day_of_year = now.ordinal() as f64;
    let utc_hours =
        (now.hour() as f64) + (now.minute() as f64) / 60.0 + (now.second() as f64) / 3600.0;

    let gamma =
        2.0 * std::f64::consts::PI / 365.0 * (day_of_year - 1.0 + (utc_hours - 12.0) / 24.0);

    // Equation of time (minutes)
    let eqtime = 229.18
        * (0.000075 + 0.001868 * gamma.cos()
            - 0.032077 * gamma.sin()
            - 0.014615 * (2.0 * gamma).cos()
            - 0.040849 * (2.0 * gamma).sin());

    // Solar declination (radians)
    let decl = 0.006918 - 0.399912 * gamma.cos() + 0.070257 * gamma.sin()
        - 0.006758 * (2.0 * gamma).cos()
        + 0.000907 * (2.0 * gamma).sin()
        - 0.002697 * (3.0 * gamma).cos()
        + 0.00148 * (3.0 * gamma).sin();

    // True solar time (minutes)
    let true_solar_min = (utc_hours * 60.0 + eqtime + 4.0 * lon_deg).rem_euclid(1440.0);
    let hour_angle_deg = true_solar_min / 4.0 - 180.0;
    let hour_angle = hour_angle_deg.to_radians();
    let lat = lat_deg.to_radians();

    let sin_elev = (lat.sin() * decl.sin() + lat.cos() * decl.cos() * hour_angle.cos())
        .clamp(-1.0, 1.0);
    (sin_elev.asin().to_degrees() * 10.0).round() / 10.0
}

pub fn classify_solar_phase(elevation_deg: Option<f64>, local_hour: u32) -> String {
    if let Some(el) = elevation_deg {
        let is_morning = local_hour < 12;
        if el < -6.0 {
            "night".to_string()
        } else if el < 0.0 {
            if is_morning {
                "dawn".to_string()
            } else {
                "dusk".to_string()
            }
        } else if el < 10.0 {
            if is_morning {
                "sunrise".to_string()
            } else {
                "golden_hour".to_string()
            }
        } else if el < 35.0 {
            if is_morning {
                "morning".to_string()
            } else {
                "afternoon".to_string()
            }
        } else {
            "midday".to_string()
        }
    } else {
        match local_hour {
            0..=4 | 21..=23 => "night".to_string(),
            5..=6 => "dawn".to_string(),
            7..=11 => "morning".to_string(),
            12..=15 => "midday".to_string(),
            16..=18 => "afternoon".to_string(),
            _ => "dusk".to_string(),
        }
    }
}

/// Persisted state of the Thalamus sensory fusion & salience router.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ThalamusState {
    pub hr: ScalarKalmanChannel,
    pub hrv: ScalarKalmanChannel,
    pub stress: ScalarKalmanChannel,
    pub sleep: ScalarKalmanChannel,
    pub recovery: ScalarKalmanChannel,
    pub energy: ScalarKalmanChannel,
    pub strain: ScalarKalmanChannel,
    pub ios_state: Option<IosState>,
    pub recent_ios_salience: Option<SalienceDelta>,
    pub fusion_count: u64,
    pub last_fusion_at: DateTime<Utc>,
}

impl Default for ThalamusState {
    fn default() -> Self {
        Self {
            // (init_var, q_per_sec, r_obs) tuned to physiological timescales
            hr: ScalarKalmanChannel::new(64.0, 0.02, 25.0),
            hrv: ScalarKalmanChannel::new(81.0, 0.005, 36.0),
            stress: ScalarKalmanChannel::new(144.0, 0.02, 64.0),
            sleep: ScalarKalmanChannel::new(100.0, 0.001, 49.0),
            recovery: ScalarKalmanChannel::new(144.0, 0.002, 64.0),
            energy: ScalarKalmanChannel::new(0.04, 0.00008, 0.015),
            strain: ScalarKalmanChannel::new(0.04, 0.00012, 0.018),
            ios_state: None,
            recent_ios_salience: None,
            fusion_count: 0,
            last_fusion_at: Utc::now(),
        }
    }
}

/// Stage 1 Brain Unit: Thalamus
///
/// Fuses irregular multi-rate sensory channels (COROS, macOS, WiZ, iPhone Shortcuts, Solar)
/// via continuous-time Kalman filters and emits only the top-K prediction errors (`SalienceDelta`)
/// so the Cortex focuses on what actually changed rather than raw metric walls.
pub struct Thalamus {
    pub state: ThalamusState,
    lat: Option<f64>,
    lon: Option<f64>,
}

impl Thalamus {
    pub fn new(persisted: Option<ThalamusState>, lat: Option<f64>, lon: Option<f64>) -> Self {
        Self {
            state: persisted.unwrap_or_default(),
            lat,
            lon,
        }
    }

    pub fn fuse_tick(
        &mut self,
        tick: &TelemetryTick,
        core_state: &StateVector,
        plasticity_locked: bool,
    ) -> ThalamusSnapshot {
        let now = tick.timestamp;
        if let Some(hr) = tick.hr_bpm {
            self.state.hr.observe(hr, now, plasticity_locked);
        }
        if let Some(hrv) = tick.hrv_ms {
            // Seed baseline from COROS 7d baseline if our filter is brand new
            if self.state.hrv.baseline.is_none() {
                self.state.hrv.baseline = tick.hrv_7d_baseline_ms;
            }
            self.state.hrv.observe(hrv, now, plasticity_locked);
        }
        if let Some(stress) = tick.stress_score {
            self.state.stress.observe(stress, now, plasticity_locked);
        }
        if let Some(sleep) = tick.sleep_score {
            self.state.sleep.observe(sleep, now, plasticity_locked);
        }
        if let Some(rec) = tick.recovery_pct {
            self.state.recovery.observe(rec, now, plasticity_locked);
        }

        self.state
            .energy
            .observe(core_state.energy, now, plasticity_locked);
        let obs_strain = (0.55 * core_state.friction + 0.45 * (1.0 - core_state.energy)).clamp(0.0, 1.0);
        self.state
            .strain
            .observe(obs_strain, now, plasticity_locked);

        self.state.fusion_count += 1;
        self.state.last_fusion_at = now;
        self.snapshot(now)
    }

    /// Ingest an asynchronous iPhone Shortcut event into the Thalamus, updating fused phone
    /// context and emitting a high-priority salience delta when transitions occur.
    pub fn ingest_ios(&mut self, payload: &IosSignalPayload) -> ThalamusSnapshot {
        let now = payload.timestamp.unwrap_or_else(Utc::now);
        let prev = self.state.ios_state.clone();

        let location_context = payload
            .location_context
            .clone()
            .or_else(|| match payload.event_type.as_str() {
                "arrived_home" | "charging_night" => Some("home".to_string()),
                "arriving_home" | "commute_start" => Some("commuting".to_string()),
                "left_home" => Some("away".to_string()),
                _ => prev.as_ref().and_then(|p| p.location_context.clone()),
            });

        let focus_mode = payload
            .focus_mode
            .clone()
            .or_else(|| prev.as_ref().and_then(|p| p.focus_mode.clone()));

        let next_ios = IosState {
            location_context: location_context.clone(),
            eta_home_min: payload.eta_home_min.or_else(|| match payload.event_type.as_str() {
                "arrived_home" => Some(0.0),
                "left_home" | "wake_up" | "charging_night" => None,
                _ => prev.as_ref().and_then(|p| p.eta_home_min),
            }),
            focus_mode: focus_mode.clone(),
            carplay_connected: payload
                .carplay_connected
                .or_else(|| prev.as_ref().and_then(|p| p.carplay_connected)),
            is_charging: payload
                .is_charging
                .or_else(|| prev.as_ref().and_then(|p| p.is_charging)),
            battery_pct: payload
                .battery_pct
                .or_else(|| prev.as_ref().and_then(|p| p.battery_pct)),
            steps_today: payload
                .steps_today
                .or_else(|| prev.as_ref().and_then(|p| p.steps_today)),
            active_energy_kcal: payload
                .active_energy_kcal
                .or_else(|| prev.as_ref().and_then(|p| p.active_energy_kcal)),
            mindful_minutes: payload
                .mindful_minutes
                .or_else(|| prev.as_ref().and_then(|p| p.mindful_minutes)),
            last_event_type: payload.event_type.clone(),
            updated_at: now,
        };

        // Translate meaningful iPhone transitions into a salience delta
        let delta = match payload.event_type.as_str() {
            "arriving_home" => {
                let eta = payload
                    .eta_home_min
                    .map(|m| format!(" (~{m:.0}m ETA)"))
                    .unwrap_or_default();
                Some(SalienceDelta {
                    channel: "ios_location".to_string(),
                    label: "Approaching home".to_string(),
                    z_score: 2.2,
                    direction: "shift".to_string(),
                    detail: format!("iPhone commute nearing home{eta}"),
                })
            }
            "arrived_home" => Some(SalienceDelta {
                channel: "ios_location".to_string(),
                label: "Arrived home".to_string(),
                z_score: 1.9,
                direction: "shift".to_string(),
                detail: "Transitioned to home environment".to_string(),
            }),
            "commute_start" => Some(SalienceDelta {
                channel: "ios_location".to_string(),
                label: "Commute started".to_string(),
                z_score: 1.8,
                direction: "shift".to_string(),
                detail: "Left work / started heading home".to_string(),
            }),
            "charging_night" => Some(SalienceDelta {
                channel: "ios_sleep".to_string(),
                label: "Bedtime charging".to_string(),
                z_score: 2.0,
                direction: "down".to_string(),
                detail: "iPhone plugged in for the night".to_string(),
            }),
            "wake_up" => Some(SalienceDelta {
                channel: "ios_sleep".to_string(),
                label: "Morning wake".to_string(),
                z_score: 1.7,
                direction: "up".to_string(),
                detail: "iPhone alarm dismissed / day started".to_string(),
            }),
            "focus_change" => focus_mode.as_ref().map(|fm| SalienceDelta {
                channel: "ios_focus".to_string(),
                label: format!("Focus: {fm}"),
                z_score: 1.4,
                direction: "shift".to_string(),
                detail: format!("iPhone Focus switched to {fm}"),
            }),
            "manual_mood" => payload.mood_note.as_ref().map(|note| SalienceDelta {
                channel: "ios_mood".to_string(),
                label: "Phone check-in note".to_string(),
                z_score: 2.4,
                direction: "shift".to_string(),
                detail: note.clone(),
            }),
            _ => {
                if location_context.as_deref() == Some("travel") {
                    Some(SalienceDelta {
                        channel: "ios_location".to_string(),
                        label: "Travel detected".to_string(),
                        z_score: 2.8,
                        direction: "shift".to_string(),
                        detail: "Away from home baseline — plasticity frozen".to_string(),
                    })
                } else {
                    None
                }
            }
        };

        self.state.ios_state = Some(next_ios);
        if delta.is_some() {
            self.state.recent_ios_salience = delta;
        }
        self.state.fusion_count += 1;
        self.state.last_fusion_at = now;
        self.snapshot(now)
    }

    pub fn snapshot(&self, now: DateTime<Utc>) -> ThalamusSnapshot {
        let local_hour = Local::now().hour();
        let solar_elevation_deg = match (self.lat, self.lon) {
            (Some(lat), Some(lon)) => Some(compute_solar_elevation_deg(lat, lon, now)),
            _ => None,
        };
        let solar_phase = classify_solar_phase(solar_elevation_deg, local_hour);

        let mut candidates: Vec<SalienceDelta> = Vec::new();

        let push_chan = |list: &mut Vec<SalienceDelta>,
                         channel: &str,
                         label: &str,
                         unit: &str,
                         ch: &ScalarKalmanChannel| {
            if ch.samples >= 2 && ch.last_z_score.abs() >= 0.75 {
                let est = ch.estimate.unwrap_or(0.0);
                let dir = if ch.last_z_score >= 0.0 { "up" } else { "down" };
                let base_str = ch
                    .baseline
                    .map(|b| format!(" vs {b:.0}{unit} baseline"))
                    .unwrap_or_default();
                list.push(SalienceDelta {
                    channel: channel.to_string(),
                    label: label.to_string(),
                    z_score: ch.last_z_score,
                    direction: dir.to_string(),
                    detail: format!(
                        "{est:.0}{unit}{base_str} ({:+.1}σ)",
                        ch.last_z_score
                    ),
                });
            }
        };

        push_chan(&mut candidates, "hrv", "HRV", " ms", &self.state.hrv);
        push_chan(&mut candidates, "hr", "Heart rate", " bpm", &self.state.hr);
        push_chan(&mut candidates, "stress", "Stress", "", &self.state.stress);
        push_chan(
            &mut candidates,
            "recovery",
            "Recovery",
            "%",
            &self.state.recovery,
        );
        push_chan(&mut candidates, "sleep", "Sleep", "", &self.state.sleep);

        if self.state.strain.samples >= 2 && self.state.strain.last_z_score >= 0.9 {
            let s = self.state.strain.estimate.unwrap_or(0.35);
            candidates.push(SalienceDelta {
                channel: "strain".to_string(),
                label: "Elevated strain".to_string(),
                z_score: self.state.strain.last_z_score,
                direction: "up".to_string(),
                detail: format!(
                    "Fused strain {:.0}% ({:+.1}σ)",
                    s * 100.0,
                    self.state.strain.last_z_score
                ),
            });
        }

        // Keep recent iPhone transition salience active for 45 minutes
        if let (Some(ios), Some(ios_delta)) = (&self.state.ios_state, &self.state.recent_ios_salience)
        {
            if (now - ios.updated_at).num_minutes().abs() <= 45 {
                candidates.push(ios_delta.clone());
            }
        }

        candidates.sort_by(|a, b| {
            b.z_score
                .abs()
                .partial_cmp(&a.z_score.abs())
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        candidates.truncate(3);

        let r2 = |v: f64| (v * 100.0).round() / 100.0;
        let r1 = |v: Option<f64>| v.map(|x| (x * 10.0).round() / 10.0);

        ThalamusSnapshot {
            fused_hr: r1(self.state.hr.estimate),
            fused_hrv: r1(self.state.hrv.estimate),
            fused_stress: r1(self.state.stress.estimate),
            fused_sleep: r1(self.state.sleep.estimate),
            fused_recovery: r1(self.state.recovery.estimate),
            fused_energy: r2(self.state.energy.estimate.unwrap_or(0.75).clamp(0.0, 1.0)),
            fused_strain: r2(self.state.strain.estimate.unwrap_or(0.25).clamp(0.0, 1.0)),
            solar_elevation_deg,
            solar_phase,
            top_salience: candidates,
            ios_state: self.state.ios_state.clone(),
            fusion_count: self.state.fusion_count,
            last_fusion_at: self.state.last_fusion_at,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Duration;

    #[test]
    fn kalman_channel_tracks_irregular_dt_and_surfaces_salience() {
        let mut th = Thalamus::new(None, Some(30.2672), Some(-97.7431));
        let t0 = Utc::now();

        let mut tick1 = TelemetryTick::empty("composite");
        tick1.timestamp = t0;
        tick1.hr_bpm = Some(58.0);
        tick1.hrv_ms = Some(72.0);
        tick1.hrv_7d_baseline_ms = Some(72.0);
        tick1.stress_score = Some(25.0);
        let st1 = StateVector::default();
        let snap1 = th.fuse_tick(&tick1, &st1, false);
        assert_eq!(snap1.fused_hrv, Some(72.0));
        assert!(snap1.solar_elevation_deg.is_some());

        // 20 minutes later, sharp HRV drop + stress spike
        let mut tick2 = TelemetryTick::empty("composite");
        tick2.timestamp = t0 + Duration::minutes(20);
        tick2.hr_bpm = Some(78.0);
        tick2.hrv_ms = Some(46.0);
        tick2.stress_score = Some(72.0);
        let mut st2 = StateVector::default();
        st2.energy = 0.35;
        st2.friction = 0.78;

        let snap2 = th.fuse_tick(&tick2, &st2, false);
        assert!(snap2.fused_hrv.unwrap() < 72.0);
        assert!(!snap2.top_salience.is_empty());
        assert!(snap2.top_salience.len() <= 3);
        assert!(snap2.top_salience.iter().any(|d| d.channel == "hrv" || d.channel == "stress"));
    }

    #[test]
    fn plasticity_lock_freezes_baseline_drift() {
        let mut ch = ScalarKalmanChannel::new(64.0, 0.01, 25.0);
        let t0 = Utc::now();
        ch.observe(70.0, t0, false);
        let base_before = ch.baseline;
        ch.observe(40.0, t0 + Duration::minutes(15), true);
        assert_eq!(ch.baseline, base_before);
        // Live estimate still tracks the drop even when baseline is frozen
        assert!(ch.estimate.unwrap() < 70.0);
    }

    #[test]
    fn ios_ingest_updates_state_and_emits_salience() {
        let mut th = Thalamus::new(None, None, None);
        let payload = IosSignalPayload {
            event_type: "arriving_home".to_string(),
            location_context: Some("commuting".to_string()),
            eta_home_min: Some(8.0),
            focus_mode: Some("none".to_string()),
            carplay_connected: Some(true),
            ..Default::default()
        };
        let snap = th.ingest_ios(&payload);
        assert_eq!(
            snap.ios_state.as_ref().and_then(|s| s.eta_home_min),
            Some(8.0)
        );
        assert!(snap
            .top_salience
            .iter()
            .any(|d| d.channel == "ios_location" && d.label == "Approaching home"));
    }

    #[test]
    fn solar_elevation_is_high_at_local_solar_noon() {
        // June 21 18:30 UTC in Austin, TX (~30.27N, -97.74W) is right near solar noon
        let noon_utc = DateTime::parse_from_rfc3339("2026-06-21T18:30:00Z")
            .unwrap()
            .with_timezone(&Utc);
        let elev = compute_solar_elevation_deg(30.27, -97.74, noon_utc);
        assert!(elev > 70.0, "expected high summer noon elevation, got {elev}");

        let midnight_utc = DateTime::parse_from_rfc3339("2026-06-21T06:30:00Z")
            .unwrap()
            .with_timezone(&Utc);
        let night_elev = compute_solar_elevation_deg(30.27, -97.74, midnight_utc);
        assert!(night_elev < -20.0, "expected negative night elevation, got {night_elev}");
    }
}
