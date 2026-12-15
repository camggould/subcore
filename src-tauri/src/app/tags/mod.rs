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


pub(crate) fn append_notes(mut text: String, notes: &[String]) -> String {
    if !notes.is_empty() {
        if !text.is_empty() {
            text.push_str("\n\n");
        }
        text.push_str(&notes.join("\n"));
    }
    text
}

pub(crate) fn extract_and_apply_speaker_tags(reply: &str, db: &EpisodicDb) -> String {
    let mut current = reply.to_string();
    for tag in extract_xml_tags(&mut current, "name_speaker", 3, false, UnclosedTag::Truncate, "") {
        let key = tag.attr("key").unwrap_or_default();
        if !key.is_empty() && !tag.body.is_empty() {
            let _ = AssociativeMemory::rename_speaker_prototype(db, &key, &tag.body, Utc::now());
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
    for tag in extract_xml_tags(&mut current, "playlist_rename", 1, false, UnclosedTag::Break, "") {
        if !tag.body.is_empty() && set_playlist_meta(db, &tag.body, None).is_ok() {
            notes.push(format_action_card(
                "playlist_rename",
                &format!("Renamed playlist to \"{}\"", tag.body),
                Some("Apple Music"),
                None,
            ));
        }
    }

    // 2. <playlist_add note="...">Artist - Track</playlist_add>
    for tag in extract_xml_tags(&mut current, "playlist_add", 6, false, UnclosedTag::Truncate, "") {
        let note = tag.attr("note");
        if !tag.body.is_empty() {
            match add_track_to_agent_playlist(settings, db, &tag.body, note.as_deref()).await {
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
                        &tag.body,
                        Some("Queued for Apple Music playlist"),
                        None,
                    ));
                }
            }
        }
    }

    // 3. <playlist_remove>Song or Artist</playlist_remove>
    for tag in extract_xml_tags(&mut current, "playlist_remove", 4, false, UnclosedTag::Truncate, "") {
        if !tag.body.is_empty() && remove_track_from_agent_playlist(db, &tag.body).unwrap_or(0) > 0 {
            notes.push(format_action_card(
                "playlist_remove",
                &tag.body,
                Some("Removed from playlist · Apple Music"),
                None,
            ));
        }
    }

    append_notes(current, &notes)
}

pub(crate) async fn extract_and_apply_music_tags(
    reply: &str,
    settings: &Settings,
    db: &EpisodicDb,
    require_active_listening: bool,
) -> String {
    let mut current = reply.to_string();
    let mut notes: Vec<String> = Vec::new();

    for (tag_name, mode) in [("music_queue", "queue_next"), ("music_play", "play_now")] {
        for tag in extract_xml_tags(&mut current, tag_name, 2, false, UnclosedTag::Break, "") {
            let note = tag.attr("note");
            let query = tag.body;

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

    append_notes(current, &notes)
}


pub(crate) fn extract_and_apply_ping_later(reply: &str, db: &EpisodicDb) -> String {
    let mut current = reply.to_string();
    let mut notes = Vec::new();

    for tag in extract_xml_tags(&mut current, "ping_later", 2, false, UnclosedTag::Break, "") {
        let mins = tag
            .attr("in_minutes")
            .and_then(|s| s.parse::<i64>().ok())
            .unwrap_or(45)
            .clamp(5, 1440);
        if !tag.body.is_empty() {
            let fire_at = Utc::now() + chrono::Duration::minutes(mins);
            let item = ScheduledCheckin {
                id: None,
                label: format!("Follow-up ({mins}m)"),
                kind: "oneshot".to_string(),
                trigger_key: fire_at.to_rfc3339(),
                prompt: tag.body,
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

    append_notes(current, &notes)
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
    if let Some(tag) = extract_xml_tag_once(&mut current, "set_avatar", false, UnclosedTag::Truncate, "") {
        if tag.body.contains("<svg") && tag.body.len() <= 48 * 1024 {
            let _ = crate::core::sandbox::ensure_dir(gallery_dir);
            let fname = format!("avatar-{}.svg", Utc::now().timestamp());
            if std::fs::write(gallery_dir.join(&fname), &tag.body).is_ok() {
                identity.avatar_url = Some(format!("/gallery/{fname}"));
                identity.updated_at = Utc::now();
                changed = true;
                notes.push(format!("_Updated PFP: `/gallery/{fname}`_"));
            }
        }
    }

    // 2. <set_identity name="..." tagline="..." avatar="/sandbox/pfp.png" />
    if let Some(tag) = extract_xml_tag_once(&mut current, "set_identity", false, UnclosedTag::Break, "") {
        if let Some(new_name) = tag.attr("name") {
            let clean: String = new_name.chars().take(32).collect();
            if !clean.is_empty() {
                identity.name = clean.clone();
                changed = true;
                notes.push(format!("_Identity name set to **{clean}**_"));
            }
        }
        if let Some(tag_bio) = tag.attr("tagline") {
            identity.tagline = Some(tag_bio.chars().take(120).collect());
            changed = true;
        }
        if let Some(av) = tag.attr("avatar") {
            if av.starts_with("/sandbox/") || av.starts_with("/gallery/") {
                identity.avatar_url = Some(av.clone());
                changed = true;
                notes.push(format!("_Updated PFP: `{av}`_"));
            }
        }
        if changed {
            identity.updated_at = Utc::now();
        }
    }

    if changed {
        save_agent_identity(db, &identity);
    }
    append_notes(current, &notes)
}

pub(crate) fn extract_and_apply_scheduled_checkin(reply: &str, db: &EpisodicDb) -> String {
    let mut cleaned = reply.to_string();
    let Some(tag) = extract_xml_tag_once(&mut cleaned, "schedule_checkin", false, UnclosedTag::Break, "") else {
        return cleaned;
    };
    let label = tag.attr("label").unwrap_or_else(|| "Scheduled Check-in".to_string());
    let time_str = tag.attr("time").unwrap_or_else(|| "20:00".to_string());
    if !tag.body.is_empty() {
        let item = ScheduledCheckin {
            id: None,
            label: label.clone(),
            kind: "daily".to_string(),
            trigger_key: time_str.clone(),
            prompt: tag.body,
            cooldown_min: 1440,
            enabled: true,
            last_fired_at: None,
        };
        if db.upsert_checkin(&item).is_ok() {
            return append_notes(
                cleaned,
                &[format!("_Scheduled check-in: **{}** at `{}` (manage in Settings)_", label, time_str)],
            );
        }
    }
    cleaned
}


pub(crate) fn extract_and_apply_private_notes(reply: &str, notebook_path: &std::path::Path) -> String {
    let mut current = reply.to_string();
    for tag in extract_xml_tags(&mut current, "private_note", 3, false, UnclosedTag::Break, "") {
        if !tag.body.is_empty() {
            let _ = CuriosityEngine::append_inner_thought(notebook_path, &tag.body);
        }
    }
    current
}

/// Extract `<focus_interest category="docs|science|tech|ideas|music|art">topic or URL</focus_interest>`
/// and `<drop_interest>topic</drop_interest>` so agents can update their curiosity objectives
/// directly from user conversation.
pub(crate) fn extract_and_apply_focus_interest_tags(reply: &str, db: &EpisodicDb) -> String {
    let mut current = reply.to_string();
    for tag in extract_xml_tags(&mut current, "focus_interest", 5, false, UnclosedTag::Break, "") {
        if !tag.body.is_empty() {
            let cat = tag
                .attr("category")
                .map(|c| c.to_ascii_lowercase())
                .filter(|c| !c.is_empty())
                .unwrap_or_else(|| {
                    if tag.body.starts_with("http://") || tag.body.starts_with("https://") {
                        "docs".to_string()
                    } else {
                        CuriosityEngine::categorize_topic(&tag.body).to_string()
                    }
                });
            let slug = CuriosityEngine::slugify(&tag.body);
            if !slug.is_empty() {
                let _ = db.upsert_interest(&slug, &tag.body, &cat, 0.90);
            }
        }
    }

    for tag in extract_xml_tags(&mut current, "drop_interest", 5, false, UnclosedTag::Break, "") {
        if !tag.body.is_empty() {
            let slug = CuriosityEngine::slugify(&tag.body);
            let _ = db.delete_interest(&tag.body);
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
    for tag in extract_xml_tags(&mut current, "save_discovery", 4, false, UnclosedTag::Break, "") {
        let title = tag.attr("title").unwrap_or_default();
        let url = tag.attr("url");
        let source = tag.attr("source").unwrap_or_else(|| "research".to_string());
        let topic = tag.attr("topic").unwrap_or_else(|| title.clone());
        let summary = tag.body;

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
    for tag in extract_xml_tags(&mut current, "promote_skill", 4, false, UnclosedTag::OpenTagOnly, "") {
        let name = tag.attr("name").or_else(|| tag.attr("slug")).unwrap_or_default();
        let path = tag.attr("path").unwrap_or_default();
        let desc = tag
            .attr("desc")
            .or_else(|| tag.attr("description"))
            .unwrap_or(tag.body);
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
        let Some(tag) = take_next_xml_tag(&mut current, "run_skill", false, UnclosedTag::OpenTagOnly) else {
            break;
        };
        let name = tag.attr("name").unwrap_or_default();
        let args = tag.attr("args").unwrap_or_default();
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
            format!(
                "\n{}\n",
                format_action_card("skill", &format!("Skill: {slug}"), Some(&out_snippet), None)
            )
        } else {
            String::new()
        };
        current = replace_span(&current, tag.start, tag.after, &card);
    }
    (current, ran)
}

pub(crate) fn extract_open_tension_tags(reply: &str) -> (String, Vec<String>) {
    let mut current = reply.to_string();
    let out = extract_xml_tags(&mut current, "open_tension", 3, false, UnclosedTag::OpenTagOnly, "")
        .into_iter()
        .map(|tag| if tag.body.is_empty() { tag.attr("about").unwrap_or_default() } else { tag.body })
        .filter(|body| body.len() >= 6)
        .collect();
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
    let mut current = reply.to_string();
    let q = extract_xml_tag_once(&mut current, "search_chat", false, UnclosedTag::OpenTagOnly, "")
        .and_then(|tag| {
            tag.attr("query")
                .or_else(|| tag.attr("q"))
                .or_else(|| (!tag.body.is_empty()).then_some(tag.body))
        });
    (current, q)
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
    let out = extract_xml_tags(&mut current, "intend", 4, false, UnclosedTag::OpenTagOnly, "")
        .into_iter()
        .filter_map(|tag| {
            let cue = tag.attr("cue")?;
            let target = tag.attr("target").unwrap_or_else(|| "chat".to_string());
            let payload = if tag.body.is_empty() {
                tag.attr("do").or_else(|| tag.attr("payload"))?
            } else {
                tag.body
            };
            Some((cue, target, payload))
        })
        .collect();
    (current, out)
}

pub(crate) fn extract_follow_pull_tags(reply: &str) -> (String, Vec<FollowPullCall>) {
    let mut current = reply.to_string();
    let pulls = extract_xml_tags(&mut current, "follow_pull", 4, false, UnclosedTag::OpenTagOnly, "")
        .into_iter()
        .filter_map(|tag| {
            let action = tag.attr("action")?;
            let topic = tag.attr("topic");
            let intensity = tag
                .attr("intensity")
                .and_then(|s| s.parse::<f64>().ok())
                .unwrap_or(0.55)
                .clamp(0.15, 0.90);
            Some(FollowPullCall { action, topic, intensity })
        })
        .collect();
    (current, pulls)
}


/// Extract `<react emoji="😂" />` or `<react to="123" emoji="🔥" />` tags so agents can drop
/// iMessage-style emoji reactions onto user or peer messages.
pub(crate) fn extract_react_tags(reply: &str) -> (String, Vec<(Option<i64>, String)>) {
    let mut current = reply.to_string();
    let reacts = extract_xml_tags(&mut current, "react", 4, false, UnclosedTag::OpenTagOnly, " ")
        .into_iter()
        .filter_map(|tag| {
            let to_id = tag
                .attr("to")
                .or_else(|| tag.attr("id"))
                .and_then(|s| s.trim_start_matches('#').parse::<i64>().ok());
            let emoji = tag.attr("emoji").unwrap_or(tag.body);
            (!emoji.is_empty() && emoji.chars().count() <= 8).then_some((to_id, emoji))
        })
        .collect();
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
    let mut current = reply.to_string();
    let found_reason = extract_xml_tags(&mut current, tag_name, 2, false, UnclosedTag::OpenTagOnly, " ")
        .into_iter()
        .next()
        .map(|tag| {
            tag.attr("reason")
                .or_else(|| (!tag.body.is_empty()).then_some(tag.body))
                .unwrap_or_else(|| default_reason.to_string())
                .chars()
                .take(180)
                .collect()
        });
    (current, found_reason)
}
