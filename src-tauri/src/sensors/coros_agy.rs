use chrono::Utc;
use serde::Deserialize;
use tracing::warn;

use crate::config::Settings;
use crate::cortex::agy::generate_with_agy;
use crate::schemas::TelemetryTick;

#[derive(Debug, Deserialize)]
struct CorosJsonPayload {
    hr_bpm: Option<f64>,
    hrv_ms: Option<f64>,
    hrv_7d_baseline_ms: Option<f64>,
    stress_score: Option<f64>,
    sleep_score: Option<f64>,
    sleep_hours: Option<f64>,
    recovery_pct: Option<f64>,
    training_load: Option<f64>,
    last_workout_id: Option<String>,
    last_workout_summary: Option<String>,
    #[serde(default)]
    recent_workouts: Vec<String>,
}

pub struct CorosPollResult {
    pub tick: TelemetryTick,
    pub recent_workouts: Vec<String>,
}

fn extract_json_object(raw: &str) -> Option<&str> {
    let start = raw.find('{')?;
    let end = raw.rfind('}')?;
    if end > start {
        Some(&raw[start..=end])
    } else {
        None
    }
}

pub async fn poll_coros_via_agy(settings: &Settings) -> Result<CorosPollResult, String> {
    if settings.mock_hardware {
        let mut tick = TelemetryTick::empty("coros");
        tick.hr_bpm = Some(58.0);
        tick.hrv_ms = Some(68.0);
        tick.hrv_7d_baseline_ms = Some(70.0);
        tick.stress_score = Some(26.0);
        tick.sleep_score = Some(84.0);
        tick.sleep_hours = Some(7.6);
        tick.recovery_pct = Some(88.0);
        tick.training_load = Some(65.0);
        tick.last_workout_id = Some("coros-mock-001".to_string());
        tick.last_workout_summary = Some("Simulated Easy Run: 6.0 km".to_string());
        return Ok(CorosPollResult {
            tick,
            recent_workouts: vec!["Simulated Easy Run: 6.0 km".to_string()],
        });
    }

    let prompt = "Use the coros MCP tools (querySleepHrv for the last 7 days, queryRecoveryStatus, \
        queryTrainingLoadAssessment, querySleepOverview, queryRestingHeartRate, queryStressLevel, \
        and queryDailyHealthData for the last 14 days) to fetch my latest physiological state, \
        7-day HRV average, and recent workouts from the last 14 days. \
        Reply ONLY with a raw JSON object (no markdown fences, no commentary) with keys: \
        hr_bpm (number or null), hrv_ms (number or null), hrv_7d_baseline_ms (number or null, 7-day mean HRV), \
        stress_score (number or null), sleep_score (number or null), sleep_hours (number or null), \
        recovery_pct (number or null, 0-100), training_load (number or null), \
        last_workout_id (string or null), last_workout_summary (string or null), \
        recent_workouts (array of concise strings summarizing up to 7 recent workouts with date, type, duration, distance/HR).";

    let raw = generate_with_agy(prompt, settings, true, None).await?;
    let json_str = extract_json_object(&raw)
        .ok_or_else(|| format!("COROS MCP response did not contain JSON: {raw}"))?;

    let parsed: CorosJsonPayload = serde_json::from_str(json_str).map_err(|e| {
        warn!("Failed to parse COROS JSON payload: {e} (raw={json_str})");
        format!("Failed to parse COROS JSON: {e}")
    })?;

    Ok(CorosPollResult {
        tick: TelemetryTick {
            timestamp: Utc::now(),
            source: "coros".to_string(),
            hr_bpm: parsed.hr_bpm,
            hrv_ms: parsed.hrv_ms,
            hrv_7d_baseline_ms: parsed.hrv_7d_baseline_ms,
            stress_score: parsed.stress_score,
            sleep_score: parsed.sleep_score,
            sleep_hours: parsed.sleep_hours,
            recovery_pct: parsed.recovery_pct,
            training_load: parsed.training_load,
            last_workout_id: parsed.last_workout_id,
            last_workout_summary: parsed.last_workout_summary,
            wiz_power_on: None,
            wiz_brightness: None,
            wiz_color_temp: None,
            mac_idle_sec: None,
            mac_app_category: None,
            focus_streak_min: None,
        },
        recent_workouts: parsed.recent_workouts,
    })
}
