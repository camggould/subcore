use std::sync::Arc;

use chrono::Utc;
use tokio::sync::Mutex;

use crate::actuators::music::{
    add_track_to_agent_playlist, dispatch_music_takeover, remove_track_from_agent_playlist, set_playlist_meta,
};
use crate::config::Settings;
use crate::core::associative::AssociativeMemory;
use crate::core::curiosity::CuriosityEngine;
use crate::core::fabric::PatternFabric;
use crate::core::sandbox::exec_in_sandbox;
use crate::db::EpisodicDb;
use crate::schemas::{
    AgentIdentity, ScheduledCheckin,
};

use crate::AGENT_IDENTITY_KV_KEY;

use super::studio_tags::*;

mod media;
mod smart_home;
mod social;

pub use media::vision_latest_frame_path;
pub(crate) use media::{
    extract_and_apply_meme_tags, extract_and_apply_send_image_tags, mentions_camera_look,
};
pub(crate) use smart_home::{
    extract_and_apply_totem_actions, is_explicit_smart_home_user_request, mentions_smart_home,
};
pub(crate) use social::{detect_bluesky_scroll_tag, extract_and_apply_bluesky_tags};


pub(crate) fn extract_and_apply_speaker_tags(reply: &str, db: &EpisodicDb) -> String {
    let mut current = reply.to_string();
    for _ in 0..3 {
        let Some(start) = current.find("<name_speaker") else {
            break;
        };
        let Some(rel_gt) = current[start..].find('>') else {
            current = current[..start].trim_end().to_string();
            break;
        };
        let body_start = start + rel_gt + 1;
        let close_tag = "</name_speaker>";
        let Some(rel_end) = current[body_start..].find(close_tag) else {
            current = current[..start].trim_end().to_string();
            break;
        };
        let header = current[start..body_start].to_string();
        let new_name = current[body_start..body_start + rel_end].trim().to_string();
        let key = parse_tag_attr(&header, "key").unwrap_or_default();
        let after = body_start + rel_end + close_tag.len();
        current = format!(
            "{}{}",
            current[..start].trim_end(),
            current[after..].trim_start()
        )
        .trim()
        .to_string();
        if !key.is_empty() && !new_name.is_empty() {
            let _ = AssociativeMemory::rename_speaker_prototype(db, &key, &new_name, Utc::now());
        }
    }
    current
}

pub fn load_agent_identity(db: &EpisodicDb) -> AgentIdentity {
    db.get_kv(AGENT_IDENTITY_KV_KEY)
        .ok()
        .flatten()
        .and_then(|raw| serde_json::from_str::<AgentIdentity>(&raw).ok())
        .filter(|id| !id.name.trim().is_empty())
        .unwrap_or_default()
}

pub fn save_agent_identity(db: &EpisodicDb, id: &AgentIdentity) {
    if let Ok(json) = serde_json::to_string(id) {
        let _ = db.set_kv(AGENT_IDENTITY_KV_KEY, &json);
    }
}


pub(crate) fn format_action_card(
    kind: &str,
    title: &str,
    subtitle: Option<&str>,
    url: Option<&str>,
) -> String {
    let payload = serde_json::json!({
        "kind": kind,
        "title": title,
        "subtitle": subtitle,
        "url": url,
    });
    format!("[[action_card:{}]]", payload)
}

pub(crate) async fn extract_and_apply_playlist_tags(
    reply: &str,
    settings: &Settings,
    db: &EpisodicDb,
) -> String {
    let mut current = reply.to_string();
    let mut notes: Vec<String> = Vec::new();

    // 1. <playlist_rename>New Name</playlist_rename>
    if let Some(start) = current.find("<playlist_rename>") {
        let body_start = start + "<playlist_rename>".len();
        if let Some(rel_end) = current[body_start..].find("</playlist_rename>") {
            let new_name = current[body_start..body_start + rel_end].trim().to_string();
            let after = body_start + rel_end + "</playlist_rename>".len();
            current = format!(
                "{}{}",
                current[..start].trim_end(),
                current[after..].trim_start()
            )
            .trim()
            .to_string();
            if !new_name.is_empty() {
                if set_playlist_meta(db, &new_name, None).is_ok() {
                    notes.push(format_action_card(
                        "playlist_rename",
                        &format!("Renamed playlist to \"{new_name}\""),
                        Some("Apple Music"),
                        None,
                    ));
                }
            }
        }
    }

    // 2. <playlist_add note="...">Artist - Track</playlist_add>
    for _ in 0..6 {
        let Some(start) = current.find("<playlist_add") else {
            break;
        };
        let Some(rel_gt) = current[start..].find('>') else {
            current = current[..start].trim_end().to_string();
            break;
        };
        let body_start = start + rel_gt + 1;
        let close_tag = "</playlist_add>";
        let Some(rel_end) = current[body_start..].find(close_tag) else {
            current = current[..start].trim_end().to_string();
            break;
        };
        let header = current[start..body_start].to_string();
        let query = current[body_start..body_start + rel_end].trim().to_string();
        let note = parse_tag_attr(&header, "note");
        let after = body_start + rel_end + close_tag.len();
        current = format!(
            "{}{}",
            current[..start].trim_end(),
            current[after..].trim_start()
        )
        .trim()
        .to_string();
        if !query.is_empty() {
            match add_track_to_agent_playlist(settings, db, &query, note.as_deref()).await {
                Ok(t) => {
                    let sub = note
                        .as_deref()
                        .filter(|s| !s.is_empty())
                        .unwrap_or("Added to Apple Music playlist");
                    notes.push(format_action_card(
                        "playlist_add",
                        &format!("{} — {}", t.title, t.artist),
                        Some(sub),
                        None,
                    ));
                }
                Err(_) => {
                    notes.push(format_action_card(
                        "playlist_add",
                        &query,
                        Some("Queued for Apple Music playlist"),
                        None,
                    ));
                }
            }
        }
    }

    // 3. <playlist_remove>Song or Artist</playlist_remove>
    for _ in 0..4 {
        let Some(start) = current.find("<playlist_remove>") else {
            break;
        };
        let body_start = start + "<playlist_remove>".len();
        let close_tag = "</playlist_remove>";
        let Some(rel_end) = current[body_start..].find(close_tag) else {
            current = current[..start].trim_end().to_string();
            break;
        };
        let query = current[body_start..body_start + rel_end].trim().to_string();
        let after = body_start + rel_end + close_tag.len();
        current = format!(
            "{}{}",
            current[..start].trim_end(),
            current[after..].trim_start()
        )
        .trim()
        .to_string();
        if !query.is_empty() {
            if remove_track_from_agent_playlist(db, &query).unwrap_or(0) > 0 {
                notes.push(format_action_card(
                    "playlist_remove",
                    &query,
                    Some("Removed from playlist · Apple Music"),
                    None,
                ));
            }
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

pub(crate) async fn extract_and_apply_music_tags(
    reply: &str,
    settings: &Settings,
    db: &EpisodicDb,
    require_active_listening: bool,
) -> String {
    let mut current = reply.to_string();
    let mut notes: Vec<String> = Vec::new();

    for (open_prefix, close_tag, mode) in [
        ("<music_queue", "</music_queue>", "queue_next"),
        ("<music_play", "</music_play>", "play_now"),
    ] {
        for _ in 0..2 {
            let Some(start) = current.find(open_prefix) else {
                break;
            };
            let Some(rel_gt) = current[start..].find('>') else {
                break;
            };
            let body_start = start + rel_gt + 1;
            let Some(rel_end) = current[body_start..].find(close_tag) else {
                break;
            };
            let body_end = body_start + rel_end;
            let header = current[start..body_start].to_string();
            let query = current[body_start..body_end].trim().to_string();

            let note = header.find("note=\"").and_then(|i| {
                let rest = &header[i + 6..];
                rest.find('"').map(|j| rest[..j].trim().to_string())
            });

            current = format!(
                "{}{}",
                current[..start].trim_end(),
                current[body_end + close_tag.len()..].trim_start()
            )
            .trim()
            .to_string();

            if !query.is_empty() {
                let res = dispatch_music_takeover(
                    settings,
                    db,
                    &query,
                    mode,
                    note.as_deref(),
                    require_active_listening,
                )
                .await;
                let effective_is_play = res
                    .effective_mode
                    .as_deref()
                    .map(|m| m == "play_now")
                    .unwrap_or(mode == "play_now");
                let target_label = res
                    .target
                    .as_deref()
                    .map(|t| if t.eq_ignore_ascii_case("mac") { "Mac" } else { "Phone" })
                    .unwrap_or("Music");
                let card_kind = if effective_is_play {
                    "music_play"
                } else {
                    "music_queue"
                };

                if let Some(t) = res.track {
                    let verb = if effective_is_play {
                        "Now playing"
                    } else {
                        "Queued up next"
                    };
                    let sub = if res.status == "sent" {
                        format!("{verb} · {target_label}")
                    } else if !res.detail.trim().is_empty() {
                        format!("{verb} · {target_label} ({}: {})", res.status, res.detail.trim())
                    } else {
                        format!("{verb} · {target_label} ({})", res.status)
                    };
                    notes.push(format_action_card(
                        card_kind,
                        &format!("{} — {}", t.title, t.artist),
                        Some(&sub),
                        None,
                    ));
                } else if res.status == "skipped" || res.status == "error" {
                    let title = if res.status == "error" {
                        format!("Music failed: {query}")
                    } else {
                        format!("Music skipped · {target_label}")
                    };
                    let detail = if res.detail.trim().is_empty() {
                        res.status.clone()
                    } else {
                        res.detail.trim().to_string()
                    };
                    notes.push(format_action_card(
                        card_kind,
                        &title,
                        Some(&detail),
                        None,
                    ));
                }
            }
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


pub(crate) fn extract_and_apply_ping_later(reply: &str, db: &EpisodicDb) -> String {
    let mut current = reply.to_string();
    let mut notes = Vec::new();
    let open_prefix = "<ping_later";
    let close_tag = "</ping_later>";

    for _ in 0..2 {
        let Some(start) = current.find(open_prefix) else {
            break;
        };
        let Some(rel_gt) = current[start..].find('>') else {
            break;
        };
        let body_start = start + rel_gt + 1;
        let Some(rel_end) = current[body_start..].find(close_tag) else {
            break;
        };
        let body_end = body_start + rel_end;
        let header = current[start..body_start].to_string();
        let prompt_body = current[body_start..body_end].trim().to_string();

        let mins: i64 = header
            .find("in_minutes=\"")
            .and_then(|i| {
                let rest = &header[i + 12..];
                rest.find('"').and_then(|j| rest[..j].trim().parse::<i64>().ok())
            })
            .unwrap_or(45)
            .clamp(5, 1440);

        current = format!(
            "{}{}",
            current[..start].trim_end(),
            current[body_end + close_tag.len()..].trim_start()
        )
        .trim()
        .to_string();

        if !prompt_body.is_empty() {
            let fire_at = Utc::now() + chrono::Duration::minutes(mins);
            let item = ScheduledCheckin {
                id: None,
                label: format!("Follow-up ({mins}m)"),
                kind: "oneshot".to_string(),
                trigger_key: fire_at.to_rfc3339(),
                prompt: prompt_body,
                cooldown_min: 1,
                enabled: true,
                last_fired_at: None,
            };
            if db.upsert_checkin(&item).is_ok() {
                notes.push(format_action_card(
                    "schedule",
                    &format!("Scheduled follow-up in ~{mins}m"),
                    Some(&item.prompt.chars().take(80).collect::<String>()),
                    None,
                ));
            }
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

pub(crate) fn extract_and_apply_identity_tags(
    reply: &str,
    db: &EpisodicDb,
    gallery_dir: &std::path::Path,
) -> String {
    let mut current = reply.to_string();
    let mut identity = load_agent_identity(db);
    let mut changed = false;
    let mut notes = Vec::new();

    // 1. <set_avatar><svg ...>...</svg></set_avatar> -> saves to ./data/gallery/avatar-<ts>.svg
    if let Some(start) = current.find("<set_avatar>") {
        let body_start = start + "<set_avatar>".len();
        if let Some(rel_end) = current[body_start..].find("</set_avatar>") {
            let body_end = body_start + rel_end;
            let svg = current[body_start..body_end].trim().to_string();
            current = format!(
                "{}{}",
                current[..start].trim_end(),
                current[body_end + "</set_avatar>".len()..].trim_start()
            )
            .trim()
            .to_string();

            if svg.contains("<svg") && svg.len() <= 48 * 1024 {
                let _ = crate::core::sandbox::ensure_dir(gallery_dir);
                let fname = format!("avatar-{}.svg", Utc::now().timestamp());
                if std::fs::write(gallery_dir.join(&fname), &svg).is_ok() {
                    identity.avatar_url = Some(format!("/gallery/{fname}"));
                    identity.updated_at = Utc::now();
                    changed = true;
                    notes.push(format!("_Updated PFP: `/gallery/{fname}`_"));
                }
            }
        } else {
            current = current[..start].trim_end().to_string();
        }
    }

    // 2. <set_identity name="..." tagline="..." avatar="/sandbox/pfp.png" />
    if let Some(start) = current.find("<set_identity") {
        if let Some(rel_end) = current[start..].find("/>") {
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
            if let Some(new_name) = extract_attr("name") {
                let clean: String = new_name.chars().take(32).collect();
                if !clean.is_empty() {
                    identity.name = clean.clone();
                    changed = true;
                    notes.push(format!("_Identity name set to **{clean}**_"));
                }
            }
            if let Some(tag_bio) = extract_attr("tagline") {
                identity.tagline = Some(tag_bio.chars().take(120).collect());
                changed = true;
            }
            if let Some(av) = extract_attr("avatar") {
                if av.starts_with("/sandbox/") || av.starts_with("/gallery/") {
                    identity.avatar_url = Some(av.clone());
                    changed = true;
                    notes.push(format!("_Updated PFP: `{av}`_"));
                }
            }
            if changed {
                identity.updated_at = Utc::now();
            }
            current = format!(
                "{}{}",
                current[..start].trim_end(),
                current[tag_end..].trim_start()
            )
            .trim()
            .to_string();
        }
    }

    if changed {
        save_agent_identity(db, &identity);
    }
    if !notes.is_empty() {
        if !current.is_empty() {
            current.push_str("\n\n");
        }
        current.push_str(&notes.join("\n"));
    }
    current
}

pub(crate) fn extract_and_apply_scheduled_checkin(reply: &str, db: &EpisodicDb) -> String {
    let open_prefix = "<schedule_checkin";
    let close_tag = "</schedule_checkin>";
    let Some(start) = reply.find(open_prefix) else {
        return reply.to_string();
    };
    let Some(rel_gt) = reply[start..].find('>') else {
        return reply.to_string();
    };
    let tag_end = start + rel_gt + 1;
    let Some(rel_close) = reply[tag_end..].find(close_tag) else {
        return reply.to_string();
    };
    let close_start = tag_end + rel_close;
    let header = &reply[start..tag_end];
    let body_prompt = reply[tag_end..close_start].trim();

    let extract_attr = |attr: &str| -> Option<String> {
        let needle = format!("{attr}=\"");
        let i = header.find(&needle)? + needle.len();
        let j = header[i..].find('"')?;
        Some(header[i..i + j].trim().to_string())
    };

    let label = extract_attr("label").unwrap_or_else(|| "Scheduled Check-in".to_string());
    let time_str = extract_attr("time").unwrap_or_else(|| "20:00".to_string());

    let mut cleaned = format!(
        "{}{}",
        reply[..start].trim_end(),
        reply[close_start + close_tag.len()..].trim_start()
    )
    .trim()
    .to_string();

    if !body_prompt.is_empty() {
        let item = ScheduledCheckin {
            id: None,
            label: label.clone(),
            kind: "daily".to_string(),
            trigger_key: time_str.clone(),
            prompt: body_prompt.to_string(),
            cooldown_min: 1440,
            enabled: true,
            last_fired_at: None,
        };
        if db.upsert_checkin(&item).is_ok() {
            if !cleaned.is_empty() {
                cleaned.push_str("\n\n");
            }
            cleaned.push_str(&format!(
                "_Scheduled check-in: **{}** at `{}` (manage in Settings)_",
                label, time_str
            ));
        }
    }
    cleaned
}


pub(crate) fn extract_and_apply_private_notes(reply: &str, notebook_path: &std::path::Path) -> String {
    let mut current = reply.to_string();
    let open_tag = "<private_note>";
    let close_tag = "</private_note>";
    for _ in 0..3 {
        let Some(start) = current.find(open_tag) else {
            break;
        };
        let body_start = start + open_tag.len();
        let Some(rel_end) = current[body_start..].find(close_tag) else {
            break;
        };
        let body_end = body_start + rel_end;
        let note = current[body_start..body_end].trim().to_string();
        if !note.is_empty() {
            let _ = CuriosityEngine::append_inner_thought(notebook_path, &note);
        }
        current = format!(
            "{}{}",
            current[..start].trim_end(),
            current[body_end + close_tag.len()..].trim_start()
        )
        .trim()
        .to_string();
    }
    current
}

/// Extract `<focus_interest category="docs|science|tech|ideas|music|art">topic or URL</focus_interest>`
/// and `<drop_interest>topic</drop_interest>` so agents can update their curiosity objectives
/// directly from user conversation.
pub(crate) fn extract_and_apply_focus_interest_tags(reply: &str, db: &EpisodicDb) -> String {
    let mut current = reply.to_string();
    for _ in 0..5 {
        let Some(start) = current.find("<focus_interest") else {
            break;
        };
        let Some(rel_gt) = current[start..].find('>') else {
            break;
        };
        let body_start = start + rel_gt + 1;
        let close_tag = "</focus_interest>";
        let Some(rel_end) = current[body_start..].find(close_tag) else {
            break;
        };
        let header = current[start..body_start].to_string();
        let topic = current[body_start..body_start + rel_end].trim().to_string();
        let after = body_start + rel_end + close_tag.len();
        current = format!(
            "{}{}",
            current[..start].trim_end(),
            current[after..].trim_start()
        )
        .trim()
        .to_string();

        if !topic.is_empty() {
            let cat = parse_tag_attr(&header, "category")
                .map(|c| c.trim().to_ascii_lowercase())
                .filter(|c| !c.is_empty())
                .unwrap_or_else(|| {
                    if topic.starts_with("http://") || topic.starts_with("https://") {
                        "docs".to_string()
                    } else {
                        CuriosityEngine::categorize_topic(&topic).to_string()
                    }
                });
            let slug = CuriosityEngine::slugify(&topic);
            if !slug.is_empty() {
                let _ = db.upsert_interest(&slug, &topic, &cat, 0.90);
            }
        }
    }

    for _ in 0..5 {
        let Some(start) = current.find("<drop_interest>") else {
            break;
        };
        let body_start = start + "<drop_interest>".len();
        let close_tag = "</drop_interest>";
        let Some(rel_end) = current[body_start..].find(close_tag) else {
            break;
        };
        let target = current[body_start..body_start + rel_end].trim().to_string();
        let after = body_start + rel_end + close_tag.len();
        current = format!(
            "{}{}",
            current[..start].trim_end(),
            current[after..].trim_start()
        )
        .trim()
        .to_string();
        if !target.is_empty() {
            let slug = CuriosityEngine::slugify(&target);
            let _ = db.delete_interest(&target);
            if !slug.is_empty() {
                let _ = db.delete_interest(&slug);
            }
        }
    }
    current
}

/// Extract `<save_discovery title="..." url="..." source="..." topic="...">takeaway</save_discovery>`
/// so substantive research done during chat or studio lands directly in Discoveries.
pub(crate) fn extract_and_apply_save_discovery_tags(reply: &str, db: &EpisodicDb) -> String {
    let mut current = reply.to_string();
    for _ in 0..4 {
        let Some(start) = current.find("<save_discovery") else {
            break;
        };
        let Some(rel_gt) = current[start..].find('>') else {
            break;
        };
        let body_start = start + rel_gt + 1;
        let close_tag = "</save_discovery>";
        let Some(rel_end) = current[body_start..].find(close_tag) else {
            break;
        };
        let header = current[start..body_start].to_string();
        let summary = current[body_start..body_start + rel_end].trim().to_string();
        let after = body_start + rel_end + close_tag.len();
        current = format!(
            "{}{}",
            current[..start].trim_end(),
            current[after..].trim_start()
        )
        .trim()
        .to_string();

        let title = parse_tag_attr(&header, "title").unwrap_or_default().trim().to_string();
        let url = parse_tag_attr(&header, "url")
            .map(|u| u.trim().to_string())
            .filter(|u| !u.is_empty());
        let source = parse_tag_attr(&header, "source")
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "research".to_string());
        let topic = parse_tag_attr(&header, "topic")
            .map(|t| t.trim().to_string())
            .filter(|t| !t.is_empty())
            .unwrap_or_else(|| title.clone());

        if !title.is_empty()
            && !summary.is_empty()
            && !db.has_experience_title_or_url(&title, url.as_deref())
        {
            let slug = CuriosityEngine::slugify(&topic);
            let exp = crate::schemas::AgentExperience {
                id: None,
                created_at: Utc::now(),
                topic_slug: if slug.is_empty() { "research".to_string() } else { slug },
                source,
                mode: "essay_critique".to_string(),
                title: title.chars().take(120).collect(),
                url,
                image_url: None,
                excerpt: summary.chars().take(360).collect(),
                reflection: summary.chars().take(480).collect(),
                shareability: 0.85,
                shared_at: Some(Utc::now()),
            };
            let _ = db.insert_agent_experience(&exp);
        }
    }
    current
}

pub(crate) struct SandboxTagResult {
    pub(crate) cleaned_reply: String,
    pub(crate) execution_log: String,
    pub(crate) had_actions: bool,
    pub(crate) wrote_files: bool,
    pub(crate) ran_scripts: bool,
    pub(crate) executed_commands: Vec<String>,
    pub(crate) playable_urls: Vec<String>,
    pub(crate) captured_screenshots: Vec<std::path::PathBuf>,
}

/// Extract `<promote_skill name="slug" path="/workspace/tools/foo.py" desc="..." />` tags from Studio
/// so the agent can graduate verified scripts into fast 1-step myelinated skills inside `PatternFabric`.
pub(crate) fn extract_promote_skill_tags(reply: &str) -> (String, Vec<(String, String, String)>) {
    let mut current = reply.to_string();
    let mut out = Vec::new();
    for _ in 0..4 {
        let Some(start) = current.find("<promote_skill") else {
            break;
        };
        let Some(rel_gt) = current[start..].find('>') else {
            current = current[..start].trim_end().to_string();
            break;
        };
        let open_end = start + rel_gt + 1;
        let header = current[start..open_end].to_string();
        let name = parse_tag_attr(&header, "name")
            .or_else(|| parse_tag_attr(&header, "slug"))
            .unwrap_or_default();
        let path = parse_tag_attr(&header, "path").unwrap_or_default();
        let mut desc = parse_tag_attr(&header, "desc")
            .or_else(|| parse_tag_attr(&header, "description"))
            .unwrap_or_default();
        let after_idx = if header.ends_with("/>") {
            open_end
        } else if let Some(rel_close) = current[open_end..].find("</promote_skill>") {
            let body = current[open_end..open_end + rel_close].trim();
            if desc.is_empty() && !body.is_empty() {
                desc = body.to_string();
            }
            open_end + rel_close + "</promote_skill>".len()
        } else {
            open_end
        };
        let clean_slug = CuriosityEngine::slugify(&name);
        let clean_path = path.trim();
        if !clean_slug.is_empty()
            && clean_path.starts_with("/workspace/")
            && !clean_path.contains("..")
            && !clean_path.contains(';')
            && !clean_path.contains('|')
            && !clean_path.contains('&')
        {
            out.push((
                clean_slug,
                clean_path.to_string(),
                if desc.trim().is_empty() {
                    format!("Myelinated Studio tool at {clean_path}")
                } else {
                    desc.trim().to_string()
                },
            ));
        }
        current = format!(
            "{}{}",
            current[..start].trim_end(),
            current[after_idx..].trim_start()
        )
        .trim()
        .to_string();
    }
    (current, out)
}

/// Extract and execute `<run_skill name="slug" args="..." />` calls against the agent's myelinated
/// procedural tools inside the isolated Docker sandbox (zero host secrets, 1 fast step!).
pub(crate) async fn extract_and_run_skill_tags(
    reply: &str,
    fabric: &Arc<Mutex<PatternFabric>>,
    settings: &Settings,
    db: &EpisodicDb,
) -> (String, Vec<(String, bool, String)>) {
    let mut current = reply.to_string();
    let mut ran = Vec::new();
    for _ in 0..3 {
        let Some(start) = current.find("<run_skill") else {
            break;
        };
        let Some(rel_gt) = current[start..].find('>') else {
            current = current[..start].trim_end().to_string();
            break;
        };
        let open_end = start + rel_gt + 1;
        let header = current[start..open_end].to_string();
        let name = parse_tag_attr(&header, "name").unwrap_or_default();
        let args = parse_tag_attr(&header, "args").unwrap_or_default();
        let after_idx = if header.ends_with("/>") {
            open_end
        } else if let Some(rel_close) = current[open_end..].find("</run_skill>") {
            open_end + rel_close + "</run_skill>".len()
        } else {
            open_end
        };
        let slug = CuriosityEngine::slugify(&name);
        let skill_lookup = {
            let fab = fabric.lock().await;
            fab.state
                .cells
                .iter()
                .find(|c| c.key.as_deref() == Some(&format!("skill:{slug}")))
                .and_then(|c| c.motor.as_ref().map(|m| (c.id, m.payload.clone(), c.label.clone())))
        };
        let card = if let Some((cell_id, script_path, _lbl)) = skill_lookup {
            let safe_args = args.replace('\'', "'\\''");
            let runner = if script_path.ends_with(".py") {
                "python3"
            } else if script_path.ends_with(".js") || script_path.ends_with(".mjs") {
                "node"
            } else {
                "sh"
            };
            let cmd = if safe_args.trim().is_empty() {
                format!("{runner} '{script_path}'")
            } else {
                format!("{runner} '{script_path}' '{safe_args}'")
            };
            let exec_res = exec_in_sandbox(&settings.sandbox_dir, &cmd, &slug, "sh", 15).await;
            let (ok, out_snippet) = match exec_res {
                Ok(r) if r.exit_code == Some(0) => {
                    let s = r.stdout.trim();
                    (
                        true,
                        if s.is_empty() {
                            "Completed cleanly".to_string()
                        } else {
                            s.chars().take(160).collect()
                        },
                    )
                }
                Ok(r) => (
                    false,
                    format!(
                        "Exit {}: {}",
                        r.exit_code.unwrap_or(-1),
                        r.stderr.trim().chars().take(120).collect::<String>()
                    ),
                ),
                Err(e) => (false, e.chars().take(120).collect()),
            };
            {
                let mut fab = fabric.lock().await;
                if let Some(cell) = fab.state.cells.iter_mut().find(|c| c.id == cell_id) {
                    cell.fire_count = cell.fire_count.saturating_add(1);
                    cell.last_fired_at = Utc::now();
                    if ok {
                        cell.myelination = (cell.myelination + 0.08).clamp(0.0, 1.0);
                        cell.vitality = (cell.vitality + 0.06).clamp(0.0, 1.0);
                    } else {
                        cell.myelination = (cell.myelination - 0.06).clamp(0.0, 1.0);
                    }
                    if let Some(ref mut m) = cell.motor {
                        m.fires_count = m.fires_count.saturating_add(1);
                    }
                }
                fab.save(db);
            }
            ran.push((slug.clone(), ok, out_snippet.clone()));
            format_action_card(
                "skill",
                &format!("Skill: {slug}"),
                Some(&out_snippet),
                None,
            )
        } else {
            String::new()
        };
        current = format!(
            "{}{}{}",
            current[..start].trim_end(),
            if card.is_empty() {
                String::new()
            } else {
                format!("\n{card}\n")
            },
            current[after_idx..].trim_start()
        )
        .trim()
        .to_string();
    }
    (current, ran)
}

pub(crate) fn extract_open_tension_tags(reply: &str) -> (String, Vec<String>) {
    let mut current = reply.to_string();
    let mut out = Vec::new();
    for _ in 0..3 {
        let Some(start) = current.find("<open_tension") else {
            break;
        };
        let Some(rel_gt) = current[start..].find('>') else {
            current = current[..start].trim_end().to_string();
            break;
        };
        let open_end = start + rel_gt + 1;
        let (body, after_idx) = if current[start..open_end].ends_with("/>") {
            (
                parse_tag_attr(&current[start..open_end], "about").unwrap_or_default(),
                open_end,
            )
        } else if let Some(rel_close) = current[open_end..].find("</open_tension>") {
            (
                current[open_end..open_end + rel_close].trim().to_string(),
                open_end + rel_close + "</open_tension>".len(),
            )
        } else {
            (String::new(), open_end)
        };
        if body.len() >= 6 {
            out.push(body);
        }
        current = format!(
            "{}{}",
            current[..start].trim_end(),
            current[after_idx..].trim_start()
        )
        .trim()
        .to_string();
    }
    (current, out)
}

pub(crate) fn mentions_past_recall(text: &str) -> bool {
    let l = text.to_ascii_lowercase();
    [
        "remember when",
        "do you remember",
        "you remember",
        "what did we",
        "what did i",
        "did i tell you",
        "did we talk",
        "we talked about",
        "we agreed",
        "earlier we",
        "last night",
        "last week",
        "a few days ago",
        "search our chat",
        "check our chat",
        "back when we",
    ]
    .iter()
    .any(|p| l.contains(p))
}

pub(crate) fn extract_search_chat_tag(reply: &str) -> (String, Option<String>) {
    let Some(start) = reply.find("<search_chat") else {
        return (reply.to_string(), None);
    };
    let Some(rel_gt) = reply[start..].find('>') else {
        return (reply[..start].trim_end().to_string(), None);
    };
    let open_end = start + rel_gt + 1;
    let header = &reply[start..open_end];
    let mut query = parse_tag_attr(header, "query")
        .or_else(|| parse_tag_attr(header, "q"))
        .unwrap_or_default();
    let after_idx = if header.ends_with("/>") {
        open_end
    } else if let Some(rel_close) = reply[open_end..].find("</search_chat>") {
        let body = reply[open_end..open_end + rel_close].trim();
        if query.is_empty() && !body.is_empty() {
            query = body.to_string();
        }
        open_end + rel_close + "</search_chat>".len()
    } else {
        open_end
    };
    let cleaned = format!(
        "{}{}",
        reply[..start].trim_end(),
        reply[after_idx..].trim_start()
    )
    .trim()
    .to_string();
    let q = query.trim().to_string();
    (cleaned, if q.is_empty() { None } else { Some(q) })
}

#[derive(Debug, Clone)]
pub(crate) struct FollowPullCall {
    pub(crate) action: String,
    pub(crate) topic: Option<String>,
    pub(crate) intensity: f64,
}

/// Extract `<intend cue="..." target="optional">what to do when cue arrives</intend>` tags
/// so the agent can arm cue-triggered Prospective Memory intentions directly inside `PatternFabric`.
pub(crate) fn extract_intend_tags(reply: &str) -> (String, Vec<(String, String, String)>) {
    let mut current = reply.to_string();
    let mut out = Vec::new();
    for _ in 0..4 {
        let Some(start) = current.find("<intend") else {
            break;
        };
        let Some(rel_gt) = current[start..].find('>') else {
            current = current[..start].trim_end().to_string();
            break;
        };
        let open_end = start + rel_gt + 1;
        let header = current[start..open_end].to_string();
        let cue = parse_tag_attr(&header, "cue").unwrap_or_default();
        let target = parse_tag_attr(&header, "target").unwrap_or_else(|| "chat".to_string());
        let (payload, after_idx) = if header.ends_with("/>") {
            let p = parse_tag_attr(&header, "do")
                .or_else(|| parse_tag_attr(&header, "payload"))
                .unwrap_or_default();
            (p, open_end)
        } else if let Some(rel_close) = current[open_end..].find("</intend>") {
            let body = current[open_end..open_end + rel_close].trim().to_string();
            (body, open_end + rel_close + "</intend>".len())
        } else {
            (String::new(), open_end)
        };
        if !cue.trim().is_empty() && !payload.trim().is_empty() {
            out.push((cue.trim().to_string(), target.trim().to_string(), payload.trim().to_string()));
        }
        current = format!(
            "{}{}",
            current[..start].trim_end(),
            current[after_idx..].trim_start()
        )
        .trim()
        .to_string();
    }
    (current, out)
}

pub(crate) fn extract_follow_pull_tags(reply: &str) -> (String, Vec<FollowPullCall>) {
    let mut current = reply.to_string();
    let mut pulls = Vec::new();
    for _ in 0..4 {
        let Some(start) = current.find("<follow_pull") else {
            break;
        };
        let Some(rel_gt) = current[start..].find('>') else {
            current = current[..start].trim_end().to_string();
            break;
        };
        let end = start + rel_gt + 1;
        let header = current[start..end].to_string();
        let action = parse_tag_attr(&header, "action").unwrap_or_default();
        let topic = parse_tag_attr(&header, "topic");
        let intensity = parse_tag_attr(&header, "intensity")
            .and_then(|s| s.parse::<f64>().ok())
            .unwrap_or(0.55)
            .clamp(0.15, 0.90);
        if header.ends_with("/>") {
            current = format!(
                "{}{}",
                current[..start].trim_end(),
                current[end..].trim_start()
            )
            .trim()
            .to_string();
        } else if let Some(rel_close) = current[end..].find("</follow_pull>") {
            let after = end + rel_close + "</follow_pull>".len();
            current = format!(
                "{}{}",
                current[..start].trim_end(),
                current[after..].trim_start()
            )
            .trim()
            .to_string();
        } else {
            current = format!(
                "{}{}",
                current[..start].trim_end(),
                current[end..].trim_start()
            )
            .trim()
            .to_string();
        }
        if !action.trim().is_empty() {
            pulls.push(FollowPullCall {
                action,
                topic,
                intensity,
            });
        }
    }
    (current, pulls)
}


/// Extract `<react emoji="😂" />` or `<react to="123" emoji="🔥" />` tags so agents can drop
/// iMessage-style emoji reactions onto user or peer messages.
pub(crate) fn extract_react_tags(reply: &str) -> (String, Vec<(Option<i64>, String)>) {
    let mut current = reply.to_string();
    let mut reacts = Vec::new();
    for _ in 0..4 {
        let Some(start) = current.find("<react") else {
            break;
        };
        let next_ch = current[start + "<react".len()..].chars().next();
        if !matches!(next_ch, Some(' ' | '\t' | '\n' | '>' | '/')) {
            break;
        }
        let Some(tag_end) = find_xml_tag_end(&current, start) else {
            current = current[..start].trim_end().to_string();
            break;
        };
        let header = current[start..tag_end].to_string();
        let to_id = parse_tag_attr(&header, "to")
            .or_else(|| parse_tag_attr(&header, "id"))
            .and_then(|s| s.trim_start_matches('#').parse::<i64>().ok());
        let mut emoji = parse_tag_attr(&header, "emoji").unwrap_or_default();
        let after = if header.trim_end().ends_with("/>") {
            tag_end
        } else if let Some(rel_close) = current[tag_end..].find("</react>") {
            let body = current[tag_end..tag_end + rel_close].trim().to_string();
            if emoji.is_empty() && !body.is_empty() {
                emoji = body;
            }
            tag_end + rel_close + "</react>".len()
        } else {
            tag_end
        };
        current = format!(
            "{} {}",
            current[..start].trim_end(),
            current[after..].trim_start()
        )
        .trim()
        .to_string();
        let clean = emoji.trim().to_string();
        if !clean.is_empty() && clean.chars().count() <= 8 {
            reacts.push((to_id, clean));
        }
    }
    (current, reacts)
}


/// Extract `<rebuild_app reason="..." />` or `<rebuild_app>reason</rebuild_app>` so agents can
/// safely request a local rebuild from human-merged `origin/main` when permitted in Preferences.
pub(crate) fn extract_rebuild_app_tags(reply: &str) -> (String, Option<String>) {
    extract_reason_action_tag(
        reply,
        "rebuild_app",
        "Pulling latest merged main into running Subcore app",
    )
}

/// Extract `<deploy_ios reason="..." />` so agents can safely push human-merged `ios/` changes
/// onto the user's paired iPhone when permitted in Preferences.
pub(crate) fn extract_deploy_ios_tags(reply: &str) -> (String, Option<String>) {
    extract_reason_action_tag(
        reply,
        "deploy_ios",
        "Deploying latest merged main iOS build to paired iPhone",
    )
}

fn extract_reason_action_tag(
    reply: &str,
    tag_name: &str,
    default_reason: &str,
) -> (String, Option<String>) {
    let open_needle = format!("<{tag_name}");
    let close_needle = format!("</{tag_name}>");
    let mut current = reply.to_string();
    let mut found_reason: Option<String> = None;

    for _ in 0..2 {
        let Some(start) = current.find(&open_needle) else {
            break;
        };
        let next_ch = current[start + open_needle.len()..].chars().next();
        if !matches!(next_ch, Some(' ' | '\t' | '\n' | '>' | '/')) {
            break;
        }
        let rest = &current[start..];
        let Some(open_end_rel) = rest.find('>') else {
            break;
        };
        let open_tag = &rest[..=open_end_rel];
        let is_self_closing = open_tag.trim_end().ends_with("/>");
        let attr_reason = parse_tag_attr(open_tag, "reason");
        let (after, body_reason) = if is_self_closing {
            (start + open_end_rel + 1, None)
        } else {
            let after_open = start + open_end_rel + 1;
            if let Some(close_rel) = current[after_open..].find(&close_needle) {
                let body = current[after_open..after_open + close_rel].trim().to_string();
                (
                    after_open + close_rel + close_needle.len(),
                    if body.is_empty() { None } else { Some(body) },
                )
            } else {
                (after_open, None)
            }
        };

        if found_reason.is_none() {
            let r = attr_reason
                .or(body_reason)
                .unwrap_or_else(|| default_reason.to_string());
            found_reason = Some(r.chars().take(180).collect());
        }

        current = format!(
            "{} {}",
            current[..start].trim_end(),
            current[after..].trim_start()
        )
        .trim()
        .to_string();
    }

    (current, found_reason)
}
