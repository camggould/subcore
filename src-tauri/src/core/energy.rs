use std::time::Duration;

use tokio::process::Command;
use tokio::time::timeout;

use crate::config::Settings;
use crate::db::EpisodicDb;

/// Estimated inference Joules per token on Apple Silicon's on-device ~3B Neural Engine Foundation Model
/// (~2.5 W ANE burst at ~60 tok/s ≈ 0.04 J/tok — roughly 10-25x lower than cloud frontier calls).
pub const APPLE_FM_JOULES_PER_TOKEN: f64 = 0.04;

/// Estimated cloud output-token inference Joules per token by cortical effort tier.
/// (Prefill/cached input tokens cost ~15-30x less energy per token than autoregressive decode.)
fn output_joules_per_token_for_effort(effort: &str) -> f64 {
    match effort.trim().to_ascii_lowercase().as_str() {
        "high" => 0.85,
        "medium" => 0.45,
        _ => 0.18, // "low"
    }
}

const PREFILL_JOULES_PER_TOKEN: f64 = 0.015;

/// Typical estimated energy cost (Joules) of a speculative proactive LLM wakeup (~650 tokens @ low effort).
pub const SPECULATIVE_WAKEUP_SAVED_JOULES: f64 = 230.0;

pub struct EnergyMeter;

impl EnergyMeter {
    /// Record a subcortical pure-Rust operation (Tier 0 Reflex or Tier 1 Subcortical).
    /// Zero LLM tokens; tracks exact microsecond wall time -> measured local Joules.
    pub fn record_subcortical_op(
        db: &EpisodicDb,
        settings: &Settings,
        component: &str,
        tier: &str,
        duration_us: u64,
    ) {
        let sec = (duration_us as f64) / 1_000_000.0;
        let local_j = sec * settings.local_cpu_watts;
        let _ = db.insert_energy_sample(
            component,
            tier,
            duration_us,
            0,
            local_j,
            0.0,
            0.0,
            false,
        );
    }

    /// Record an on-device Apple Neural Engine (`FoundationModels`) call (~0.04 J/token, zero cloud!).
    pub fn record_apple_fm_call(
        db: &EpisodicDb,
        settings: &Settings,
        component: &str,
        duration_us: u64,
        prompt_chars: usize,
        reply_chars: usize,
    ) {
        let sec = (duration_us as f64) / 1_000_000.0;
        let est_tokens = (((prompt_chars + reply_chars) as f64) / 4.0).ceil() as u64;
        // Count ANE burst inside local_joules (zero cloud cortical_est_joules!)
        let local_j = sec * settings.local_cpu_watts + (est_tokens as f64) * APPLE_FM_JOULES_PER_TOKEN;
        // Log saved cloud energy relative to a frontier low-effort call
        let saved_vs_cloud = ((est_tokens as f64) * (0.35 - APPLE_FM_JOULES_PER_TOKEN)).max(0.0);
        let _ = db.insert_energy_sample(
            component,
            "tier1_subcortical",
            duration_us,
            est_tokens,
            local_j,
            0.0,
            saved_vs_cloud,
            false,
        );
    }

    /// Record a cortical (`agy` LLM) invocation, logging both local client CPU Joules
    /// and estimated LLM inference Joules based on character/token volume and effort tier.
    #[allow(clippy::too_many_arguments)]
    pub fn record_cortical_call(
        db: &EpisodicDb,
        settings: &Settings,
        component: &str,
        tier: &str,
        duration_us: u64,
        prompt_chars: usize,
        reply_chars: usize,
        effort: &str,
    ) {
        let sec = (duration_us as f64) / 1_000_000.0;
        let local_j = sec * settings.local_cpu_watts;
        let input_tokens = ((prompt_chars as f64) / 4.0).ceil() as u64;
        let output_tokens = ((reply_chars as f64) / 4.0).ceil() as u64;
        let est_tokens = input_tokens + output_tokens;
        let cortical_j = (input_tokens as f64) * PREFILL_JOULES_PER_TOKEN
            + (output_tokens as f64) * output_joules_per_token_for_effort(effort);
        let _ = db.insert_energy_sample(
            component,
            tier,
            duration_us,
            est_tokens,
            local_j,
            cortical_j,
            0.0,
            false,
        );
    }

    /// Record a cortical wakeup prevented by Basal Ganglia / Locus Coeruleus / Graduated Reflex!
    pub fn record_blocked_wakeup(
        db: &EpisodicDb,
        settings: &Settings,
        component: &str,
        duration_us: u64,
    ) {
        let sec = (duration_us as f64) / 1_000_000.0;
        let local_j = sec * settings.local_cpu_watts;
        let _ = db.insert_energy_sample(
            component,
            "tier1_subcortical",
            duration_us,
            0,
            local_j,
            0.0,
            SPECULATIVE_WAKEUP_SAVED_JOULES,
            true,
        );
    }

    /// Reads real-time MacBook system pack power (Watts) via `ioreg -rn AppleSmartBattery`
    /// with ZERO `sudo` required (`Voltage` mV × `InstantAmperage` mA / 1e6).
    /// Returns `None` on desktop Macs, AC-idle 0mA, or when `mock_hardware = true`.
    pub async fn sample_mac_battery_watts(mock_hardware: bool) -> Option<f64> {
        if mock_hardware {
            return Some(6.4);
        }
        let fut = Command::new("ioreg")
            .args(["-rn", "AppleSmartBattery"])
            .output();
        let out = timeout(Duration::from_secs(2), fut).await.ok()?.ok()?;
        if !out.status.success() {
            return None;
        }
        let text = String::from_utf8_lossy(&out.stdout);
        parse_apple_smart_battery_watts(&text)
    }
}

pub fn parse_apple_smart_battery_watts(ioreg_output: &str) -> Option<f64> {
    let mut system_load_mw: Option<f64> = None;
    let mut voltage_mv: Option<f64> = None;
    let mut amp_ma: Option<f64> = None;

    for line in ioreg_output.lines() {
        // `ioreg -rn AppleSmartBattery` prefixes lines with tree glyphs like `  |   "Voltage" = ...`
        let trimmed = line.trim().trim_start_matches('|').trim();
        if trimmed.starts_with("\"PowerTelemetryData\"") {
            if let Some(load) = extract_inline_dict_i64(trimmed, "\"SystemLoad\"=") {
                if load > 100 && load < 200_000 {
                    system_load_mw = Some(load as f64);
                }
            }
        } else if trimmed.starts_with("\"Voltage\"") && !trimmed.contains("Cell") {
            if let Some(val) = extract_trailing_i64(trimmed) {
                voltage_mv = Some(val as f64);
            }
        } else if trimmed.starts_with("\"InstantAmperage\"") {
            if let Some(val) = extract_trailing_i64(trimmed) {
                // On Apple Silicon macOS, InstantAmperage is signed 64-bit two's complement
                // (negative when discharging, positive when charging).
                amp_ma = Some(val.unsigned_abs() as f64);
            }
        }
    }

    // Prefer Apple Silicon's direct `PowerTelemetryData.SystemLoad` (mW -> W) since it reports
    // true real-time Mac system load on BOTH AC charger and battery!
    if let Some(mw) = system_load_mw {
        let watts = mw / 1000.0;
        if watts > 0.2 && watts < 200.0 {
            return Some((watts * 100.0).round() / 100.0);
        }
    }

    let v = voltage_mv?;
    let a = amp_ma?;
    if v <= 0.0 || a <= 0.0 {
        return None;
    }
    let watts = (v * a) / 1_000_000.0;
    if watts > 0.1 && watts < 200.0 {
        Some((watts * 100.0).round() / 100.0)
    } else {
        None
    }
}

fn extract_inline_dict_i64(line: &str, needle: &str) -> Option<i64> {
    let start = line.find(needle)? + needle.len();
    let rest = &line[start..];
    let num: String = rest
        .chars()
        .take_while(|c| c.is_ascii_digit() || *c == '-')
        .collect();
    if let Ok(u) = num.parse::<u64>() {
        return Some(u as i64);
    }
    num.parse::<i64>().ok()
}

fn extract_trailing_i64(line: &str) -> Option<i64> {
    let rhs = line.split('=').nth(1)?.trim();
    // Parse as u64 first in case macOS prints unsigned 64-bit representation of negative mA
    if let Ok(u) = rhs.parse::<u64>() {
        return Some(u as i64);
    }
    rhs.parse::<i64>().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_apple_smart_battery_watts_signed_and_unsigned() {
        // 12,100 mV * -550 mA (represented as u64 two's complement) = 6.655 W -> 6.66 W
        let neg_550_u64 = (-550i64) as u64;
        let sample = format!(
            "  \"Voltage\" = 12100\n  \"InstantAmperage\" = {neg_550_u64}\n"
        );
        let w = parse_apple_smart_battery_watts(&sample).unwrap();
        assert!((w - 6.66).abs() < 0.02, "expected ~6.66W, got {w}");

        // Real `ioreg -rn AppleSmartBattery` lines include `  |   ` prefixes + PowerTelemetryData.SystemLoad
        let real_sample = "  |   \"Voltage\" = 13279\n  |   \"PowerTelemetryData\" = {\"SystemLoad\"=8348,\"SystemPowerIn\"=33257}\n  |   \"InstantAmperage\" = 1879\n";
        let w2 = parse_apple_smart_battery_watts(real_sample).unwrap();
        assert!((w2 - 8.35).abs() < 0.02, "expected ~8.35W from SystemLoad, got {w2}");
    }
}
