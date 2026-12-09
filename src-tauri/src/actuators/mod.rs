pub mod bluesky;
pub mod focus_shortcut;
pub mod music;
pub mod push_apns;
pub mod push_ntfy;
pub mod totem;

use chrono::Utc;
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

        if matches!(ev, "arriving_home" | "arrived_home") && (is_evening || is_strained) {
            let reason = if is_strained {
                "high-strain arrival reflex".to_string()
            } else {
                format!("{} arrival reflex", thalamus.solar_phase)
            };

            // Tier 0: Anomaly Totem arrival scene (if configured)
            if let Some(scene) = settings.totem_arrival_scene.as_deref() {
                let totem_log = Self::execute(
                    ActuatorRequest::TotemAction {
                        action: "scene".to_string(),
                        target: scene.to_string(),
                        setting: None,
                        value: None,
                        reason: reason.clone(),
                    },
                    settings,
                    db,
                )
                .await;
                fired.push(totem_log);
            }

            // Tier 0: Warm WiZ arrival lights (0 tokens)
            if settings.mock_hardware || !settings.wiz_bulb_ips.is_empty() {
                let wiz_log = Self::execute(
                    ActuatorRequest::WizScene {
                        brightness: settings.home_arrival_wiz_brightness,
                        colortemp: settings.home_arrival_wiz_temp,
                        reason: reason.clone(),
                    },
                    settings,
                    db,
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

        // Bedtime charging reflex: dim/warm lights if still on in evening
        if ev == "charging_night" && (settings.mock_hardware || !settings.wiz_bulb_ips.is_empty()) {
            let wiz_log = Self::execute(
                ActuatorRequest::WizScene {
                    brightness: 26,
                    colortemp: 2200,
                    reason: "bedtime wind-down reflex".to_string(),
                },
                settings,
                db,
            )
            .await;
            fired.push(wiz_log);
        }

        fired
    }
}
