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

pub(crate) async fn extract_and_apply_totem_actions(
    reply: &str,
    settings: &Settings,
    db: &EpisodicDb,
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
            let log = MotorCortex::execute(
                ActuatorRequest::TotemAction {
                    action: action.clone(),
                    target: target.clone(),
                    setting: setting.clone(),
                    value: value.clone(),
                    reason: "chat command".to_string(),
                },
                settings,
                db,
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
