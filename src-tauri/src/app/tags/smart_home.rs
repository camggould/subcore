use chrono::{DateTime, Local};

use crate::actuators::{ActuatorRequest, MotorCortex};
use crate::config::Settings;
use crate::db::EpisodicDb;

use super::format_action_card;

pub(crate) fn mentions_smart_home(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    [
        "light", "lights", "lamp", "bulb", "dim", "bright", "scene", "totem", "thermostat",
        "temp", "fan", "blind", "shade", "speaker", "sonos", "tv", "apple tv", "room",
        "turn on", "turn off", "switch on", "switch off", "smart home", "living room",
        "bedroom", "office", "kitchen",
    ]
    .iter()
    .any(|kw| lower.contains(kw))
}

/// Returns true only when the current turn was directly initiated by a human who explicitly
/// asked about a smart-home/physical device or room control. Autonomous impulses, peer-agent
/// chatter, and unrelated human messages never bypass the quiet-hours guard.
pub(crate) fn is_explicit_smart_home_user_request(
    trigger_is_human: bool,
    trigger_text: &str,
) -> bool {
    trigger_is_human && mentions_smart_home(trigger_text)
}

pub(crate) async fn extract_and_apply_totem_actions(
    reply: &str,
    settings: &Settings,
    db: &EpisodicDb,
    focus_mode: Option<&str>,
    explicit_user_request: bool,
) -> String {
    extract_and_apply_totem_actions_at(
        reply,
        settings,
        db,
        Local::now(),
        focus_mode,
        explicit_user_request,
    )
    .await
}

async fn extract_and_apply_totem_actions_at(
    reply: &str,
    settings: &Settings,
    db: &EpisodicDb,
    now_local: DateTime<Local>,
    focus_mode: Option<&str>,
    explicit_user_request: bool,
) -> String {
    let mut current = reply.to_string();
    let mut notes: Vec<String> = Vec::new();
    let open_prefix = "<totem_action";

    // Parse up to 12 self-closing <totem_action ... /> tags per reply (e.g. on + brightness + color across 4 bulbs)
    for _ in 0..12 {
        let Some(start) = current.find(open_prefix) else {
            break;
        };
        let Some(rel_end) = current[start..].find("/>") else {
            break;
        };
        let tag_end = start + rel_end + 2;
        let tag = current[start..tag_end].to_string();

        let extract_attr = |attr: &str| -> Option<String> {
            let needle = format!("{attr}=\"");
            let i = tag.find(&needle)? + needle.len();
            let j = tag[i..].find('"')?;
            let v = tag[i..i + j].trim();
            if v.is_empty() {
                None
            } else {
                Some(v.to_string())
            }
        };

        let action = extract_attr("action").unwrap_or_default();
        let target = extract_attr("target").unwrap_or_default();
        let setting = extract_attr("setting");
        let value = extract_attr("value");

        current = format!(
            "{}{}",
            current[..start].trim_end(),
            current[tag_end..].trim_start()
        )
        .trim()
        .to_string();

        if !action.is_empty() && !target.is_empty() {
            let aliases = crate::actuators::totem::load_totem_aliases(db);
            let display_target = aliases
                .get(&target)
                .cloned()
                .unwrap_or_else(|| target.clone());
            let log = MotorCortex::execute_with_guard(
                ActuatorRequest::TotemAction {
                    action: action.clone(),
                    target: target.clone(),
                    setting: setting.clone(),
                    value: value.clone(),
                    reason: "chat command".to_string(),
                },
                settings,
                db,
                now_local,
                focus_mode,
                explicit_user_request,
            )
            .await;
            let (card_title, card_subtitle) = crate::actuators::totem::format_totem_card_copy(
                &action,
                &display_target,
                setting.as_deref(),
                value.as_deref(),
                &log.status,
            );
            notes.push(format_action_card(
                "totem_home",
                &card_title,
                Some(&card_subtitle),
                None,
            ));
        }
    }

    if !notes.is_empty() {
        if !current.is_empty() {
            current.push_str("\n\n");
        }
        current.push_str(&notes.join("\n"));
    }
    current
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{TimeZone, Utc};

    fn local_at(hour: u32, min: u32) -> DateTime<Local> {
        Local
            .with_ymd_and_hms(2026, 6, 15, hour, min, 0)
            .single()
            .expect("valid local timestamp")
    }

    #[test]
    fn explicit_smart_home_request_requires_human_and_smart_home_intent() {
        assert!(is_explicit_smart_home_user_request(
            true,
            "please dim the bedroom lamp"
        ));
        assert!(!is_explicit_smart_home_user_request(
            false,
            "please dim the bedroom lamp"
        ));
        assert!(!is_explicit_smart_home_user_request(
            true,
            "how is the build looking?"
        ));
    }

    #[tokio::test]
    async fn totem_tag_pipeline_blocks_unrequested_calls_during_quiet_hours() {
        let mut settings = Settings::for_test_ephemeral();
        settings.mock_hardware = true;
        let path = std::env::temp_dir().join(format!(
            "subcore_smart_home_quiet_{}.db",
            Utc::now().timestamp_nanos_opt().unwrap_or(0)
        ));
        let db = EpisodicDb::open(&path).expect("open temp db");
        let reply = r#"Checking in <totem_action action="on" target="Bedroom Lamp" />"#;

        let blocked = extract_and_apply_totem_actions_at(
            reply,
            &settings,
            &db,
            local_at(2, 0),
            None,
            false,
        )
        .await;
        assert!(blocked.contains("Held Bedroom Lamp (quiet hours)"));
        assert!(blocked.contains("Smart Home — Quiet Hours"));

        let allowed = extract_and_apply_totem_actions_at(
            reply,
            &settings,
            &db,
            local_at(2, 0),
            Some("sleep"),
            true,
        )
        .await;
        assert!(allowed.contains("Turned on Bedroom Lamp"));
        assert!(!allowed.contains("Quiet Hours"));

        let _ = std::fs::remove_file(path);
    }
}
