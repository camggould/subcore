pub mod bluesky;
pub mod focus_shortcut;
pub mod music;
pub mod push_apns;
pub mod push_ntfy;
pub mod totem;

use chrono::{DateTime, Local, Timelike, Utc};
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::actuators::focus_shortcut::trigger_focus_shortcut;
use crate::actuators::push_apns::try_send_apns_push;
use crate::actuators::push_ntfy::{send_ntfy_push, PushDeliveryResult};
use crate::actuators::totem::{execute_totem_action, is_sensitive_totem_action};
use crate::config::Settings;
use crate::db::EpisodicDb;
use crate::schemas::{ActuatorActionLog, IosSignalPayload, StateVector, ThalamusSnapshot};
use crate::sensors::wiz_udp::set_wiz_scene;

/// Graduated Autonomy Ladder governing every Subcore Motor Cortex action.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TrustTier {
    /// Reversible, $0 cost, zero external blast radius (e.g., WiZ lights, silent notes).
    Tier0SilentReflex,
    /// Personal device actuators with easy undo (e.g., iCloud-synced Focus/DND, push notify).
    Tier1PersonalDevice,
    /// Financial or external commitments — ALWAYS staged for 1-tap approval, never auto-executed.
    Tier2FinancialCommit,
}

impl TrustTier {
    pub fn as_str(&self) -> &'static str {
        match self {
            TrustTier::Tier0SilentReflex => "tier0_reflex",
            TrustTier::Tier1PersonalDevice => "tier1_device",
            TrustTier::Tier2FinancialCommit => "tier2_staged",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum ActuatorRequest {
    WizScene {
        brightness: i64,
        colortemp: i64,
        reason: String,
    },
    FocusMode {
        enabled: bool,
        reason: String,
    },
    PushNotify {
        title: String,
        body: String,
        priority: u8,
        tags: Vec<String>,
        reason: String,
    },
    /// Anomaly Totem smart-home action (on/off/toggle/set/scene/routine); security actions stage as Tier 2.
    TotemAction {
        action: String,
        target: String,
        setting: Option<String>,
        value: Option<String>,
        reason: String,
    },
    /// High-stakes proposal (e.g. budget-checked DoorDash order) — always staged safely.
    StagedProposal {
        category: String,
        title: String,
        summary: String,
        estimated_cost_usd: Option<f64>,
        reason: String,
    },
}

impl ActuatorRequest {
    pub fn trust_tier(&self) -> TrustTier {
        match self {
            ActuatorRequest::WizScene { .. } => TrustTier::Tier0SilentReflex,
            ActuatorRequest::TotemAction { action, .. } => {
                if is_sensitive_totem_action(action) {
                    TrustTier::Tier2FinancialCommit
                } else {
                    TrustTier::Tier0SilentReflex
                }
            }
            ActuatorRequest::FocusMode { .. } | ActuatorRequest::PushNotify { .. } => {
                TrustTier::Tier1PersonalDevice
            }
            ActuatorRequest::StagedProposal { .. } => TrustTier::Tier2FinancialCommit,
        }
    }

    pub fn is_disruptive_physical(&self) -> bool {
        matches!(
            self,
            ActuatorRequest::WizScene { .. } | ActuatorRequest::TotemAction { .. }
        )
    }
}

fn normalize_focus_mode(focus_mode: Option<&str>) -> Option<&'static str> {
    let raw = focus_mode?.trim().to_ascii_lowercase();
    match raw.as_str() {
        "sleep" => Some("sleep"),
        "dnd" | "do_not_disturb" | "do not disturb" => Some("dnd"),
        _ => None,
    }
}

/// Quiet-hours / sleep window check (`23:00..=07:59` local time, or active Sleep/DND Focus).
/// Guards disruptive physical/smart-home tool calls so autonomous or accidental agent actions
/// cannot disturb a sleeping household.
pub fn is_physical_quiet_hours(hour: u32, focus_mode: Option<&str>) -> bool {
    if !(8..=22).contains(&hour) {
        return true;
    }
    normalize_focus_mode(focus_mode).is_some()
}

/// Returns `Some(reason)` when a physical/smart-home actuator call must be blocked during
/// quiet/sleep hours. Explicit human-initiated requests (`explicit_user_request == true`)
/// are always allowed.
pub fn quiet_hours_block_reason(
    req: &ActuatorRequest,
    now_local: DateTime<Local>,
    focus_mode: Option<&str>,
    explicit_user_request: bool,
) -> Option<String> {
    if explicit_user_request || !req.is_disruptive_physical() {
        return None;
    }
    if !is_physical_quiet_hours(now_local.hour(), focus_mode) {
        return None;
    }
    let why = match normalize_focus_mode(focus_mode) {
        Some("sleep") => "Sleep Focus is active".to_string(),
        Some("dnd") => "Do Not Disturb Focus is active".to_string(),
        _ => format!(
            "quiet hours ({:02}:{:02} local; sleep window 23:00-08:00)",
            now_local.hour(),
            now_local.minute()
        ),
    };
    Some(format!(
        "Blocked disruptive smart-home/physical action during {why} (requires explicit user request)"
    ))
}

/// Returns true if either native iOS APNs (with at least one registered device) or `ntfy` is configured.
pub fn has_iphone_push_channel(settings: &Settings, db: &EpisodicDb) -> bool {
    let apns_ready = crate::actuators::push_apns::is_apns_configured(settings)
        && !crate::actuators::push_apns::load_apns_devices(db).is_empty();
    apns_ready || settings.ntfy_topic_url.is_some()
}

/// Primary iPhone push router: delivers via native iOS APNs when configured and a device token
/// is registered, falling back to `ntfy` otherwise.
pub async fn deliver_iphone_push(
    settings: &Settings,
    db: &EpisodicDb,
    title: &str,
    body: &str,
    priority: u8,
    tags: &[String],
) -> PushDeliveryResult {
    if let Some(apns_res) = try_send_apns_push(settings, db, title, body).await {
        return apns_res;
    }
    send_ntfy_push(settings, title, body, priority, tags).await
}

/// Motor Cortex dispatcher: enforces Trust Tier guardrails, executes Tier 0/1 actuators,
/// stages Tier 2 proposals safely, and writes every action to the persistent SQLite audit log.
pub struct MotorCortex;

impl MotorCortex {
    /// Execute an actuator request with quiet-hours protection for disruptive physical/smart-home
    /// actions (`WizScene`, `TotemAction`). When blocked, no hardware command is sent and a
    /// `blocked_quiet_hours` audit entry is persisted to SQLite.
    pub async fn execute_with_guard(
        req: ActuatorRequest,
        settings: &Settings,
        db: &EpisodicDb,
        now_local: DateTime<Local>,
        focus_mode: Option<&str>,
        explicit_user_request: bool,
    ) -> ActuatorActionLog {
        if let Some(blocked_reason) =
            quiet_hours_block_reason(&req, now_local, focus_mode, explicit_user_request)
        {
            let now = Utc::now();
            let tier = req.trust_tier();
            let mut log = match &req {
                ActuatorRequest::WizScene {
                    brightness,
                    colortemp,
                    reason,
                } => ActuatorActionLog {
                    id: None,
                    timestamp: now,
                    actuator: "wiz_lights".to_string(),
                    tier: tier.as_str().to_string(),
                    summary: format!(
                        "Quiet-hours guard blocked WiZ scene ({colortemp}K @ {:.0}%, {reason})",
                        (*brightness as f64 / 255.0) * 100.0
                    ),
                    status: "blocked_quiet_hours".to_string(),
                    payload_json: json!({
                        "brightness": brightness,
                        "colortemp": colortemp,
                        "reason": reason,
                        "blocked_reason": blocked_reason,
                    })
                    .to_string(),
                    reversible: true,
                },
                ActuatorRequest::TotemAction {
                    action,
                    target,
                    setting,
                    value,
                    reason,
                } => ActuatorActionLog {
                    id: None,
                    timestamp: now,
                    actuator: "totem_home".to_string(),
                    tier: tier.as_str().to_string(),
                    summary: format!(
                        "Quiet-hours guard blocked Totem {action} \"{target}\" ({reason})"
                    ),
                    status: "blocked_quiet_hours".to_string(),
                    payload_json: json!({
                        "action": action,
                        "target": target,
                        "setting": setting,
                        "value": value,
                        "reason": reason,
                        "blocked_reason": blocked_reason,
                    })
                    .to_string(),
                    reversible: true,
                },
                _ => unreachable!("quiet_hours_block_reason only blocks disruptive physical actions"),
            };
            tracing::info!("{}", log.summary);
            if let Ok(saved) = db.insert_actuator_action(&log) {
                log.id = saved.id;
            }
            return log;
        }
        Self::execute(req, settings, db).await
    }

    pub async fn execute(
        req: ActuatorRequest,
        settings: &Settings,
        db: &EpisodicDb,
    ) -> ActuatorActionLog {
        let now = Utc::now();
        let tier = req.trust_tier();

        let mut log = match req {
            ActuatorRequest::WizScene {
                brightness,
                colortemp,
                reason,
            } => {
                let res = set_wiz_scene(settings, brightness, colortemp).await;
                let status = if settings.mock_hardware {
                    "simulated".to_string()
                } else if res.status == "ok" {
                    "executed".to_string()
                } else if res.status == "skipped_no_bulbs" {
                    "skipped".to_string()
                } else {
                    "error".to_string()
                };
                ActuatorActionLog {
                    id: None,
                    timestamp: now,
                    actuator: "wiz_lights".to_string(),
                    tier: tier.as_str().to_string(),
                    summary: format!(
                        "Set WiZ lights to {}K @ {:.0}% ({reason})",
                        res.colortemp,
                        (res.brightness as f64 / 255.0) * 100.0
                    ),
                    status,
                    payload_json: json!({
                        "brightness": res.brightness,
                        "colortemp": res.colortemp,
                        "updated_bulbs": res.updated_bulbs,
                        "failed_bulbs": res.failed_bulbs,
                        "reason": reason,
                    })
                    .to_string(),
                    reversible: true,
                }
            }
            ActuatorRequest::FocusMode { enabled, reason } => {
                let res = trigger_focus_shortcut(settings, enabled).await;
                ActuatorActionLog {
                    id: None,
                    timestamp: now,
                    actuator: "ios_focus".to_string(),
                    tier: tier.as_str().to_string(),
                    summary: format!(
                        "{} iPhone Focus via \"{}\" ({reason})",
                        if enabled { "Enabled" } else { "Cleared" },
                        res.shortcut_name
                    ),
                    status: res.status,
                    payload_json: json!({
                        "enabled": enabled,
                        "shortcut_name": res.shortcut_name,
                        "detail": res.detail,
                        "reason": reason,
                    })
                    .to_string(),
                    reversible: true,
                }
            }
            ActuatorRequest::PushNotify {
                title,
                body,
                priority,
                tags,
                reason,
            } => {
                let res = deliver_iphone_push(settings, db, &title, &body, priority, &tags).await;
                ActuatorActionLog {
                    id: None,
                    timestamp: now,
                    actuator: "ios_push".to_string(),
                    tier: tier.as_str().to_string(),
                    summary: format!("Push: {title} ({reason})"),
                    status: res.status,
                    payload_json: json!({
                        "title": title,
                        "body": body,
                        "priority": priority,
                        "tags": tags,
                        "detail": res.detail,
                        "reason": reason,
                    })
                    .to_string(),
                    reversible: false,
                }
            }
            ActuatorRequest::TotemAction {
                action,
                target,
                setting,
                value,
                reason,
            } => {
                let res = execute_totem_action(
                    settings,
                    &action,
                    &target,
                    setting.as_deref(),
                    value.as_deref(),
                )
                .await;
                let detail_part = match (setting.as_deref(), value.as_deref()) {
                    (Some(s), Some(v)) => format!(" {s}={v}"),
                    _ => String::new(),
                };
                ActuatorActionLog {
                    id: None,
                    timestamp: now,
                    actuator: "totem_home".to_string(),
                    tier: tier.as_str().to_string(),
                    summary: format!("Totem {action} \"{target}\"{detail_part} ({reason})"),
                    status: res.status,
                    payload_json: json!({
                        "action": action,
                        "target": target,
                        "setting": setting,
                        "value": value,
                        "detail": res.detail,
                        "raw": res.raw_json,
                        "reason": reason,
                    })
                    .to_string(),
                    reversible: true,
                }
            }
            ActuatorRequest::StagedProposal {
                category,
                title,
                summary,
                estimated_cost_usd,
                reason,
            } => {
                // Hard safety invariant: Tier 2 financial/external actions NEVER auto-execute.
                let cost_label = estimated_cost_usd
                    .map(|c| format!(" (~${c:.2})"))
                    .unwrap_or_default();
                let push_body = format!("{summary}{cost_label} — open Subcore to approve or skip.");
                let _ = deliver_iphone_push(
                    settings,
                    db,
                    &format!("Subcore Proposal: {title}"),
                    &push_body,
                    3,
                    &["sparkles".to_string()],
                )
                .await;

                ActuatorActionLog {
                    id: None,
                    timestamp: now,
                    actuator: format!("proposal:{category}"),
                    tier: tier.as_str().to_string(),
                    summary: format!("Staged {title}{cost_label} for 1-tap approval ({reason})"),
                    status: "staged_pending_approval".to_string(),
                    payload_json: json!({
                        "category": category,
                        "title": title,
                        "summary": summary,
                        "estimated_cost_usd": estimated_cost_usd,
                        "reason": reason,
                    })
                    .to_string(),
                    reversible: true,
                }
            }
        };

        if let Ok(saved) = db.insert_actuator_action(&log) {
            log.id = saved.id;
        }
        log
    }

    /// Stage 1 Closed-Loop Reflex:
    /// When iPhone reports `arriving_home` or `arrived_home` during evening/dusk/night
    /// OR on a high-strain / low-energy day:
    /// - Tier 0: Set WiZ lights to cozy warm arrival scene (zero LLM tokens)
    /// - Tier 1: If strained (`energy < 0.52` or `friction > 0.58`), gently notify phone
    ///   (and on evening high-strain arrivals, enable Focus/DND so home stays calm).
    pub async fn evaluate_ios_reflexes(
        payload: &IosSignalPayload,
        state: &StateVector,
        thalamus: &ThalamusSnapshot,
        settings: &Settings,
        db: &EpisodicDb,
    ) -> Vec<ActuatorActionLog> {
        let mut fired = Vec::new();
        let ev = payload.event_type.as_str();
        let is_evening = matches!(
            thalamus.solar_phase.as_str(),
            "golden_hour" | "dusk" | "night"
        );
        let is_strained = state.energy < 0.55 || state.friction > 0.58 || thalamus.fused_strain > 0.55;

        let focus_mode = payload.focus_mode.as_deref().or_else(|| {
            thalamus
                .ios_state
                .as_ref()
                .and_then(|ios| ios.focus_mode.as_deref())
        });
        let now_local = Local::now();

        if matches!(ev, "arriving_home" | "arrived_home") && (is_evening || is_strained) {
            let reason = if is_strained {
                "high-strain arrival reflex".to_string()
            } else {
                format!("{} arrival reflex", thalamus.solar_phase)
            };

            // Tier 0: Anomaly Totem arrival scene (guarded during quiet/sleep hours)
            if let Some(scene) = settings.totem_arrival_scene.as_deref() {
                let totem_log = Self::execute_with_guard(
                    ActuatorRequest::TotemAction {
                        action: "scene".to_string(),
                        target: scene.to_string(),
                        setting: None,
                        value: None,
                        reason: reason.clone(),
                    },
                    settings,
                    db,
                    now_local,
                    focus_mode,
                    false,
                )
                .await;
                fired.push(totem_log);
            }

            // Tier 0: Warm WiZ arrival lights (0 tokens, guarded during quiet/sleep hours)
            if settings.mock_hardware || !settings.wiz_bulb_ips.is_empty() {
                let wiz_log = Self::execute_with_guard(
                    ActuatorRequest::WizScene {
                        brightness: settings.home_arrival_wiz_brightness,
                        colortemp: settings.home_arrival_wiz_temp,
                        reason: reason.clone(),
                    },
                    settings,
                    db,
                    now_local,
                    focus_mode,
                    false,
                )
                .await;
                fired.push(wiz_log);
            }

            // Tier 1: On high-strain evening arrival, protect peace with Focus/DND + gentle welcome push
            if is_strained && is_evening {
                let focus_log = Self::execute(
                    ActuatorRequest::FocusMode {
                        enabled: true,
                        reason: "protecting evening recovery after strained day".to_string(),
                    },
                    settings,
                    db,
                )
                .await;
                fired.push(focus_log);
            }

            if is_strained {
                let eta_str = payload
                    .eta_home_min
                    .filter(|&m| m > 0.0)
                    .map(|m| format!(" ({m:.0}m out)"))
                    .unwrap_or_default();
                let push_log = Self::execute(
                    ActuatorRequest::PushNotify {
                        title: "Home is ready".to_string(),
                        body: format!(
                            "Tough day logged{eta_str} — warmed up the lights so you can decompress as soon as you walk in."
                        ),
                        priority: 2,
                        tags: vec!["house".to_string()],
                        reason,
                    },
                    settings,
                    db,
                )
                .await;
                fired.push(push_log);
            }
        }

        // Bedtime charging reflex: dim/warm lights if still on in evening (guarded during quiet/sleep hours)
        if ev == "charging_night" && (settings.mock_hardware || !settings.wiz_bulb_ips.is_empty()) {
            let wiz_log = Self::execute_with_guard(
                ActuatorRequest::WizScene {
                    brightness: 26,
                    colortemp: 2200,
                    reason: "bedtime wind-down reflex".to_string(),
                },
                settings,
                db,
                now_local,
                focus_mode,
                false,
            )
            .await;
            fired.push(wiz_log);
        }

        fired
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn local_at(hour: u32, min: u32) -> DateTime<Local> {
        Local
            .with_ymd_and_hms(2026, 6, 15, hour, min, 0)
            .single()
            .expect("valid local timestamp")
    }

    #[test]
    fn quiet_hours_window_and_focus_modes_match_sleep_policy() {
        assert!(is_physical_quiet_hours(23, None));
        assert!(is_physical_quiet_hours(0, None));
        assert!(is_physical_quiet_hours(3, None));
        assert!(is_physical_quiet_hours(7, None));
        assert!(!is_physical_quiet_hours(8, None));
        assert!(!is_physical_quiet_hours(14, None));
        assert!(!is_physical_quiet_hours(22, None));
        assert!(is_physical_quiet_hours(14, Some("sleep")));
        assert!(is_physical_quiet_hours(14, Some("Sleep")));
        assert!(is_physical_quiet_hours(14, Some("dnd")));
        assert!(is_physical_quiet_hours(14, Some("Do Not Disturb")));
        assert!(!is_physical_quiet_hours(14, Some("work")));

        // Non-physical actuators (e.g. FocusMode) are never blocked by the physical quiet-hours guard
        let non_physical = ActuatorRequest::FocusMode {
            enabled: true,
            reason: "protect rest".to_string(),
        };
        assert!(quiet_hours_block_reason(&non_physical, local_at(2, 0), Some("sleep"), false).is_none());
    }

    #[tokio::test]
    async fn motor_cortex_guard_blocks_unrequested_physical_actions_during_quiet_hours() {
        let mut settings = Settings::for_test_ephemeral();
        settings.mock_hardware = true;
        let path = std::env::temp_dir().join(format!(
            "subcore_quiet_guard_{}.db",
            Utc::now().timestamp_nanos_opt().unwrap_or(0)
        ));
        let db = EpisodicDb::open(&path).expect("open temp db");

        let totem_req = ActuatorRequest::TotemAction {
            action: "on".to_string(),
            target: "Bedroom Lamp".to_string(),
            setting: None,
            value: None,
            reason: "autonomous chat".to_string(),
        };
        let blocked = MotorCortex::execute_with_guard(
            totem_req.clone(),
            &settings,
            &db,
            local_at(2, 15),
            None,
            false,
        )
        .await;
        assert_eq!(blocked.status, "blocked_quiet_hours");
        assert!(blocked.summary.contains("Quiet-hours guard blocked"));

        // Sleep Focus blocks even during daytime
        let wiz_req = ActuatorRequest::WizScene {
            brightness: 180,
            colortemp: 4000,
            reason: "autonomic reflex".to_string(),
        };
        let blocked_sleep = MotorCortex::execute_with_guard(
            wiz_req.clone(),
            &settings,
            &db,
            local_at(14, 0),
            Some("sleep"),
            false,
        )
        .await;
        assert_eq!(blocked_sleep.status, "blocked_quiet_hours");

        // Explicit user request is respected even during quiet hours
        let explicit_ok = MotorCortex::execute_with_guard(
            totem_req.clone(),
            &settings,
            &db,
            local_at(2, 15),
            Some("sleep"),
            true,
        )
        .await;
        assert_eq!(explicit_ok.status, "simulated");

        // Daytime without Sleep/DND Focus executes normally
        let daytime_ok = MotorCortex::execute_with_guard(
            wiz_req,
            &settings,
            &db,
            local_at(14, 0),
            None,
            false,
        )
        .await;
        assert_eq!(daytime_ok.status, "simulated");

        let _ = std::fs::remove_file(path);
    }
}
