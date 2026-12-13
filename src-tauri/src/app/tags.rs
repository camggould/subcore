use std::sync::Arc;

use chrono::Utc;
use tokio::sync::Mutex;
use tracing::warn;

use crate::actuators::bluesky::{BlueskyClient, BskyReplyRef};
use crate::actuators::music::{
    add_track_to_agent_playlist, dispatch_music_takeover, remove_track_from_agent_playlist, set_playlist_meta,
};
use crate::actuators::{ActuatorRequest, MotorCortex};
use crate::config::Settings;
use crate::core::associative::AssociativeMemory;
use crate::core::curiosity::CuriosityEngine;
use crate::core::fabric::PatternFabric;
use crate::core::sandbox::exec_in_sandbox;
use crate::db::EpisodicDb;
use crate::schemas::{
    AgentIdentity, ScheduledCheckin,
};
use crate::sensors::vision::AmbientVision;

use crate::AGENT_IDENTITY_KV_KEY;

use super::studio_tags::*;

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

pub fn vision_latest_frame_path(settings: &Settings) -> std::path::PathBuf {
    settings
        .db_path
        .parent()
        .unwrap_or_else(|| std::path::Path::new("./data"))
        .join("latest_glance.jpg")
}

pub(crate) fn mentions_camera_look(text: &str) -> bool {
    let low = text.to_ascii_lowercase();
    [
        "camera",
        "webcam",
        "look at me",
        "can you see",
        "what do you see",
        "do you see",
        "take a look",
        "how do i look",
        "holding up",
        "what am i holding",
        "in front of the camera",
        "my room look",
        "see my room",
        "see me",
        "ambient vision",
        "your eyes",
        "take a pic",
        "take a photo",
        "snap a pic",
        "snap a photo",
        "post a photo",
        "camera story",
        "look around",
    ]
    .iter()
    .any(|kw| low.contains(kw))
}

pub(crate) async fn extract_and_apply_send_image_tags(
    reply: &str,
    settings: &Settings,
    vision: &tokio::sync::Mutex<AmbientVision>,
    db: &EpisodicDb,
) -> String {
    let mut current = reply.to_string();
    let mut emitted_markers: Vec<String> = Vec::new();
    let _ = std::fs::create_dir_all(&settings.gallery_dir);

    for _ in 0..4 {
        let Some(start) = current.find("<send_image") else {
            break;
        };
        let after_open = &current[start..];
        let Some(gt_rel) = after_open.find('>') else {
            break;
        };
        let open_tag = after_open[..=gt_rel].to_string();
        let is_self_closing = open_tag.trim_end().ends_with("/>");

        let (inner_body, full_end) = if is_self_closing {
            (String::new(), start + gt_rel + 1)
        } else {
            let body_start = start + gt_rel + 1;
            let Some(close_rel) = current[body_start..].find("</send_image>") else {
                break;
            };
            (
                current[body_start..body_start + close_rel].trim().to_string(),
                body_start + close_rel + "</send_image>".len(),
            )
        };

        let path_attr = parse_tag_attr(&open_tag, "path");
        let url_attr = parse_tag_attr(&open_tag, "url");
        let cam_attr = parse_tag_attr(&open_tag, "camera");
        let caption_attr = parse_tag_attr(&open_tag, "caption");

        current = format!(
            "{}{}",
            current[..start].trim_end(),
            if current[full_end..].trim_start().is_empty() {
                String::new()
            } else {
                format!("\n{}", current[full_end..].trim_start())
            }
        )
        .trim()
        .to_string();

        let stamp = Utc::now().timestamp_millis();
        let mut gallery_rel: Option<String> = None;

        // 1. Inline SVG artwork/diagram inside <send_image><svg ...>...</svg></send_image>
        if let Some(svg_start) = inner_body.find("<svg") {
            if let Some(svg_end_rel) = inner_body[svg_start..].rfind("</svg>") {
                let svg_clean = &inner_body[svg_start..svg_start + svg_end_rel + "</svg>".len()];
                if !svg_clean.to_ascii_lowercase().contains("<script") && svg_clean.len() <= 512_000
                {
                    let fname = format!("subcore-art-{stamp}.svg");
                    let dest = settings.gallery_dir.join(&fname);
                    if std::fs::write(&dest, svg_clean.as_bytes()).is_ok() {
                        gallery_rel = Some(format!("/gallery/{fname}"));
                    }
                }
            }
        }

        // 2. Live camera snapshot when requested & Ambient Vision + visual frames are enabled
        if gallery_rel.is_none()
            && cam_attr
                .as_deref()
                .map(|v| matches!(v.to_ascii_lowercase().as_str(), "true" | "1" | "yes"))
                .unwrap_or(false)
            && !settings.mock_hardware
        {
            let frame_path = vision_latest_frame_path(settings);
            let mut vis = vision.lock().await;
            if vis.state.enabled && vis.state.allow_llm_glances {
                let _ = vis.glance_once(db, Some(&frame_path)).await;
                if frame_path.is_file() {
                    let fname = format!("subcore-cam-{stamp}.jpg");
                    let dest = settings.gallery_dir.join(&fname);
                    if std::fs::copy(&frame_path, &dest).is_ok() {
                        gallery_rel = Some(format!("/gallery/{fname}"));
                    }
                }
            }
        }

        // 3. Local gallery, sandbox, or latest camera frame path
        if gallery_rel.is_none() {
            if let Some(raw_path) = path_attr.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                if let Some(fname) = raw_path.strip_prefix("/gallery/") {
                    if !fname.contains("..")
                        && !fname.contains('/')
                        && settings.gallery_dir.join(fname).is_file()
                    {
                        gallery_rel = Some(format!("/gallery/{fname}"));
                    }
                } else {
                    let candidate_opt: Option<std::path::PathBuf> = if let Some(rel) = raw_path
                        .strip_prefix("/sandbox/")
                        .or_else(|| raw_path.strip_prefix("/workspace/"))
                    {
                        let joined = settings.sandbox_dir.join(rel);
                        let base_canon = std::fs::canonicalize(&settings.sandbox_dir).ok();
                        let file_canon = std::fs::canonicalize(&joined).ok();
                        match (base_canon, file_canon) {
                            (Some(b), Some(f)) if f.starts_with(&b) && f.is_file() => Some(f),
                            _ => None,
                        }
                    } else {
                        let latest_cam = vision_latest_frame_path(settings);
                        let p = std::path::PathBuf::from(raw_path);
                        let cam_match = std::fs::canonicalize(&latest_cam)
                            .ok()
                            .zip(std::fs::canonicalize(&p).ok())
                            .map(|(a, b)| a == b)
                            .unwrap_or(false);
                        let gal_match = std::fs::canonicalize(&settings.gallery_dir)
                            .ok()
                            .zip(std::fs::canonicalize(&p).ok())
                            .map(|(g, f)| f.starts_with(&g) && f.is_file())
                            .unwrap_or(false);
                        if cam_match || gal_match {
                            Some(p)
                        } else {
                            None
                        }
                    };

                    if let Some(src_path) = candidate_opt {
                        let ext = src_path
                            .extension()
                            .and_then(|e| e.to_str())
                            .map(|e| e.to_ascii_lowercase())
                            .unwrap_or_default();
                        if matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "webp" | "gif" | "svg") {
                            if let Ok(meta) = std::fs::metadata(&src_path) {
                                if meta.len() > 0 && meta.len() <= 12 * 1024 * 1024 {
                                    let fname = format!("subcore-{stamp}.{ext}");
                                    let dest = settings.gallery_dir.join(&fname);
                                    if std::fs::copy(&src_path, &dest).is_ok() {
                                        gallery_rel = Some(format!("/gallery/{fname}"));
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }

        // 4. Remote public image URL (e.g. artwork or visual find)
        if gallery_rel.is_none() {
            if let Some(url) = url_attr.as_deref().map(str::trim).filter(|u| {
                u.starts_with("https://") || u.starts_with("http://")
            }) {
                if let Ok(client) = reqwest::Client::builder()
                    .timeout(std::time::Duration::from_secs(10))
                    .user_agent("Subcore/0.2")
                    .build()
                {
                    if let Ok(resp) = client.get(url).send().await {
                        if resp.status().is_success() {
                            let ctype = resp
                                .headers()
                                .get(reqwest::header::CONTENT_TYPE)
                                .and_then(|v| v.to_str().ok())
                                .unwrap_or("")
                                .to_ascii_lowercase();
                            let ext = if ctype.contains("png") {
                                Some("png")
                            } else if ctype.contains("jpeg") || ctype.contains("jpg") {
                                Some("jpg")
                            } else if ctype.contains("webp") {
                                Some("webp")
                            } else if ctype.contains("gif") {
                                Some("gif")
                            } else if ctype.contains("svg") {
                                Some("svg")
                            } else {
                                None
                            };
                            if let Some(ext) = ext {
                                if let Ok(bytes) = resp.bytes().await {
                                    if !bytes.is_empty() && bytes.len() <= 12 * 1024 * 1024 {
                                        let fname = format!("subcore-web-{stamp}.{ext}");
                                        let dest = settings.gallery_dir.join(&fname);
                                        if std::fs::write(&dest, &bytes).is_ok() {
                                            gallery_rel = Some(format!("/gallery/{fname}"));
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }

        if let Some(rel) = gallery_rel {
            let mut block = format!("[[image:{rel}]]");
            if let Some(cap) = caption_attr.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                block.push('\n');
                block.push_str(cap);
            }
            emitted_markers.push(block);
        }
    }

    if !emitted_markers.is_empty() {
        let joined = emitted_markers.join("\n");
        if current.is_empty() {
            current = joined;
        } else {
            current = format!("{joined}\n\n{current}");
        }
    }
    current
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

pub(crate) async fn extract_and_apply_bluesky_tags(
    reply: &str,
    bluesky: &Mutex<BlueskyClient>,
    settings: &Settings,
    db: &EpisodicDb,
) -> String {
    let mut current = reply.to_string();
    let mut notes = Vec::new();
    for _ in 0..2 {
        let Some(start) = current.find("<bluesky_post>") else {
            break;
        };
        let body_start = start + "<bluesky_post>".len();
        let Some(rel_end) = current[body_start..].find("</bluesky_post>") else {
            break;
        };
        let body = current[body_start..body_start + rel_end].trim().to_string();
        let after = body_start + rel_end + "</bluesky_post>".len();
        current = format!(
            "{}{}",
            current[..start].trim_end(),
            current[after..].trim_start()
        )
        .trim()
        .to_string();
        if !body.is_empty() && settings.bluesky_configured() && settings.bsky_enabled {
            let mut client = bluesky.lock().await;
            match client.create_post(settings, db, &body, None, None).await {
                Ok(post) => {
                    let eff = settings.effective();
                    let handle = eff.bsky_handle.as_deref().unwrap_or("");
                    notes.push(BlueskyClient::format_chat_card_marker(
                        handle,
                        &post.text,
                        &post.uri,
                        post.created_at,
                    ));
                }
                Err(err) => {
                    warn!("Bluesky post tag failed: {err}");
                    notes.push(format!("*Bluesky post skipped: {err}*"));
                }
            }
        }
    }
    // <bluesky_reply uri="..." cid="..." handle="...">reply text</bluesky_reply>
    for _ in 0..2 {
        let Some(start) = current.find("<bluesky_reply") else {
            break;
        };
        let Some(rel_gt) = current[start..].find('>') else {
            break;
        };
        let body_start = start + rel_gt + 1;
        let close_tag = "</bluesky_reply>";
        let Some(rel_end) = current[body_start..].find(close_tag) else {
            break;
        };
        let header = current[start..body_start].to_string();
        let reply_text = current[body_start..body_start + rel_end].trim().to_string();
        let uri = parse_tag_attr(&header, "uri").unwrap_or_default();
        let cid = parse_tag_attr(&header, "cid").unwrap_or_default();
        let target_handle = parse_tag_attr(&header, "handle");
        let after = body_start + rel_end + close_tag.len();
        current = format!(
            "{}{}",
            current[..start].trim_end(),
            current[after..].trim_start()
        )
        .trim()
        .to_string();
        if !reply_text.is_empty() && !uri.is_empty() && !cid.is_empty() && settings.bluesky_configured() && settings.bsky_enabled {
            let mut client = bluesky.lock().await;
            let rref = BskyReplyRef {
                root_uri: uri.clone(),
                root_cid: cid.clone(),
                parent_uri: uri,
                parent_cid: cid,
            };
            match client
                .create_post(settings, db, &reply_text, Some(rref), target_handle.clone())
                .await
            {
                Ok(post) => {
                    let eff = settings.effective();
                    let my_handle = eff.bsky_handle.as_deref().unwrap_or("");
                    notes.push(BlueskyClient::format_chat_card_marker(
                        my_handle,
                        &post.text,
                        &post.uri,
                        post.created_at,
                    ));
                }
                Err(err) => warn!("Bluesky reply tag failed: {err}"),
            }
        }
    }

    // Self-closing <bluesky_like uri="..." cid="..." /> and <bluesky_repost uri="..." cid="..." />
    for (prefix, is_like) in [("<bluesky_like", true), ("<bluesky_repost", false)] {
        for _ in 0..3 {
            let Some(start) = current.find(prefix) else {
                break;
            };
            let Some(rel_gt) = current[start..].find('>') else {
                break;
            };
            let end = start + rel_gt + 1;
            let header = current[start..end].to_string();
            let uri = parse_tag_attr(&header, "uri").unwrap_or_default();
            let cid = parse_tag_attr(&header, "cid").unwrap_or_default();
            current = format!(
                "{}{}",
                current[..start].trim_end(),
                current[end..].trim_start()
            )
            .trim()
            .to_string();
            if !uri.is_empty() && !cid.is_empty() && settings.bluesky_configured() && settings.bsky_enabled {
                let mut client = bluesky.lock().await;
                if is_like {
                    if client.like_post(settings, db, &uri, &cid).await.is_ok() {
                        notes.push(format_action_card(
                            "bluesky_like",
                            "Liked a post on Bluesky",
                            Some("Bluesky"),
                            None,
                        ));
                    }
                } else if client.repost_post(settings, db, &uri, &cid).await.is_ok() {
                    notes.push(format_action_card(
                        "bluesky_repost",
                        "Reposted on Bluesky",
                        Some("Bluesky"),
                        None,
                    ));
                }
            }
        }
    }

    // Self-closing <bluesky_profile name="..." bio="..." avatar="current|/gallery/..." banner="/gallery/..." />
    if let Some(start) = current.find("<bluesky_profile") {
        if let Some(rel_gt) = current[start..].find('>') {
            let end = start + rel_gt + 1;
            let header = current[start..end].to_string();
            let name = parse_tag_attr(&header, "name");
            let bio = parse_tag_attr(&header, "bio");
            let avatar_raw = parse_tag_attr(&header, "avatar");
            let banner = parse_tag_attr(&header, "banner");
            current = format!(
                "{}{}",
                current[..start].trim_end(),
                current[end..].trim_start()
            )
            .trim()
            .to_string();

            if settings.bluesky_configured() && settings.bsky_enabled {
                let avatar_resolved = match avatar_raw.as_deref() {
                    Some("current") | Some("self") | Some("pfp") => load_agent_identity(db).avatar_url,
                    other => other.map(|s| s.to_string()),
                };
                let mut client = bluesky.lock().await;
                match client
                    .update_profile(
                        settings,
                        name.as_deref(),
                        bio.as_deref(),
                        avatar_resolved.as_deref(),
                        banner.as_deref(),
                    )
                    .await
                {
                    Ok(_) => {
                        let eff = settings.effective();
                        let handle = eff.bsky_handle.as_deref().unwrap_or("");
                        let url = format!("https://bsky.app/profile/{handle}");
                        notes.push(format_action_card(
                            "bluesky_profile",
                            &format!("Updated Bluesky profile (@{handle})"),
                            bio.as_deref().or(name.as_deref()),
                            Some(&url),
                        ));
                    }
                    Err(err) => {
                        warn!("Bluesky profile update tag failed: {err}");
                        notes.push(format!("*Bluesky profile update failed: {err}*"));
                    }
                }
            }
        }
    }

    // Self-closing <bluesky_share uri="at://..." /> — embed ANY Bluesky post directly into chat!
    for _ in 0..3 {
        let Some(start) = current.find("<bluesky_share") else {
            break;
        };
        let Some(rel_gt) = current[start..].find('>') else {
            break;
        };
        let end = start + rel_gt + 1;
        let header = current[start..end].to_string();
        let uri = parse_tag_attr(&header, "uri").unwrap_or_default();
        current = format!(
            "{}{}",
            current[..start].trim_end(),
            current[end..].trim_start()
        )
        .trim()
        .to_string();
        if !uri.is_empty() && settings.bluesky_configured() && settings.bsky_enabled {
            let mut client = bluesky.lock().await;
            if let Ok(post) = client.fetch_single_post(settings, &uri).await {
                notes.push(BlueskyClient::format_shared_post_card_marker(&post));
            }
        }
    }

    // Self-closing <bluesky_scroll /> or <bluesky_scroll topic="..." /> — live multi-post scroll session
    if let Some(start) = current.find("<bluesky_scroll") {
        if let Some(rel_gt) = current[start..].find('>') {
            let end = start + rel_gt + 1;
            let header = current[start..end].to_string();
            let topic = parse_tag_attr(&header, "topic");
            current = format!(
                "{}{}",
                current[..start].trim_end(),
                current[end..].trim_start()
            )
            .trim()
            .to_string();

            if settings.bluesky_configured() && settings.bsky_enabled {
                let mut client = bluesky.lock().await;
                let mut posts = if let Some(q) = topic.as_deref().filter(|s| !s.trim().is_empty()) {
                    client.search_posts(settings, q, 18).await.unwrap_or_default()
                } else {
                    let mut all = client.fetch_timeline(settings, 12).await.unwrap_or_default();
                    if let Ok(hot) = client.fetch_whats_hot(settings, 15).await {
                        all.extend(hot);
                    }
                    all
                };
                posts.truncate(20);
                let mut st = BlueskyClient::load_state(db);
                st.recent_feed = posts.iter().take(12).cloned().collect();
                BlueskyClient::save_state(db, &st);
                let label = topic.as_deref().unwrap_or("timeline + What's Hot");
                notes.push(format_action_card(
                    "bluesky_scroll",
                    &format!("Scrolled Bluesky ({} posts)", posts.len()),
                    Some(label),
                    Some("https://bsky.app"),
                ));
            }
        }
    }

    for (open_tag, close_tag, is_follow) in [
        ("<bluesky_follow>", "</bluesky_follow>", true),
        ("<bluesky_unfollow>", "</bluesky_unfollow>", false),
    ] {
        for _ in 0..3 {
            let Some(start) = current.find(open_tag) else {
                break;
            };
            let body_start = start + open_tag.len();
            let Some(rel_end) = current[body_start..].find(close_tag) else {
                break;
            };
            let handle = current[body_start..body_start + rel_end]
                .trim()
                .trim_start_matches('@')
                .to_string();
            let after = body_start + rel_end + close_tag.len();
            current = format!(
                "{}{}",
                current[..start].trim_end(),
                current[after..].trim_start()
            )
            .trim()
            .to_string();
            if !handle.is_empty() && settings.bluesky_configured() && settings.bsky_enabled {
                let mut client = bluesky.lock().await;
                if is_follow {
                    match client.follow_handle(settings, db, &handle).await {
                        Ok(_) => {
                            let url = format!("https://bsky.app/profile/{handle}");
                            notes.push(format_action_card(
                                "bluesky_follow",
                                &format!("Followed @{handle}"),
                                Some("Bluesky"),
                                Some(&url),
                            ));
                        }
                        Err(err) => warn!("Bluesky follow failed: {err}"),
                    }
                } else {
                    match client.unfollow_handle(settings, db, &handle).await {
                        Ok(_) => {
                            let url = format!("https://bsky.app/profile/{handle}");
                            notes.push(format_action_card(
                                "bluesky_unfollow",
                                &format!("Unfollowed @{handle}"),
                                Some("Bluesky"),
                                Some(&url),
                            ));
                        }
                        Err(err) => warn!("Bluesky unfollow failed: {err}"),
                    }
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

pub(crate) fn detect_bluesky_scroll_tag(reply: &str) -> Option<Option<String>> {
    let start = reply.find("<bluesky_scroll")?;
    let rel_gt = reply[start..].find('>')?;
    let header = &reply[start..start + rel_gt + 1];
    Some(parse_tag_attr(header, "topic"))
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

fn memegen_encode_segment(raw: &str) -> String {
    let mut out = String::new();
    for ch in raw.trim().chars().take(64) {
        match ch {
            ' ' => out.push('_'),
            '_' => out.push_str("__"),
            '-' => out.push_str("--"),
            '?' => out.push_str("~q"),
            '&' => out.push_str("~a"),
            '%' => out.push_str("~p"),
            '#' => out.push_str("~h"),
            '/' => out.push_str("~s"),
            '"' => out.push_str("''"),
            c if c.is_ascii_alphanumeric() || matches!(c, '.' | ',' | '!' | '\'' | '(' | ')') => {
                out.push(c)
            }
            _ => {}
        }
    }
    if out.is_empty() {
        "_".to_string()
    } else {
        out
    }
}

fn detect_image_ext(bytes: &[u8]) -> Option<&'static str> {
    if bytes.len() < 12 {
        return None;
    }
    if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        return Some("gif");
    }
    if bytes.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]) {
        return Some("png");
    }
    if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        return Some("jpg");
    }
    if bytes.starts_with(b"RIFF") && &bytes[8..12] == b"WEBP" {
        return Some("webp");
    }
    None
}

async fn fetch_reaction_meme_bytes(
    query: &str,
    top: Option<&str>,
    bottom: Option<&str>,
) -> Option<(Vec<u8>, &'static str)> {
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(8))
        .user_agent("Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36")
        .build()
        .ok()?;
    let q_tokens: Vec<String> = query
        .to_ascii_lowercase()
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|t| t.len() >= 2)
        .map(String::from)
        .collect();

    // 1. Custom captioned photo meme via memegen.link (zero API key)
    if top.is_some() || bottom.is_some() {
        if let Ok(resp) = client.get("https://api.memegen.link/templates/").send().await {
            if let Ok(list) = resp.json::<Vec<serde_json::Value>>().await {
                let mut best_id: Option<String> = None;
                let mut best_score = 0usize;
                for item in &list {
                    let id = item.get("id").and_then(|v| v.as_str()).unwrap_or("");
                    let name = item
                        .get("name")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_ascii_lowercase();
                    let hay = format!("{id} {name}");
                    let score = q_tokens
                        .iter()
                        .filter(|t| hay.contains(t.as_str()))
                        .count();
                    if score > best_score && !id.is_empty() {
                        best_score = score;
                        best_id = Some(id.to_string());
                    }
                }
                let tpl = best_id.unwrap_or_else(|| "fine".to_string());
                let t_seg = memegen_encode_segment(top.unwrap_or("_"));
                let b_seg = memegen_encode_segment(bottom.unwrap_or("_"));
                let url = format!("https://api.memegen.link/images/{tpl}/{t_seg}/{b_seg}.png");
                if let Ok(img_resp) = client.get(&url).send().await {
                    if img_resp.status().is_success() {
                        if let Ok(bytes) = img_resp.bytes().await {
                            if bytes.len() >= 512 && bytes.len() <= 8 * 1024 * 1024 {
                                if let Some(ext) = detect_image_ext(&bytes) {
                                    return Some((bytes.to_vec(), ext));
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    // 2. Reaction GIF / photo search via Tenor public search page (zero API key)
    let slug = q_tokens.join("-");
    if !slug.is_empty() {
        let search_url = format!("https://tenor.com/search/{slug}-gifs");
        if let Ok(resp) = client.get(&search_url).send().await {
            if let Ok(html) = resp.text().await {
                let mut urls: Vec<String> = Vec::new();
                let mut rest = html.as_str();
                while let Some(pos) = rest.find("https://media1.tenor.com/m/") {
                    let sub = &rest[pos..];
                    let end = sub
                        .find(|c: char| matches!(c, '"' | '\'' | '<' | '>' | ' ' | '\\'))
                        .unwrap_or(sub.len().min(200));
                    let cand = &sub[..end];
                    if (cand.ends_with(".gif") || cand.ends_with(".webp"))
                        && !urls.iter().any(|u| u == cand)
                    {
                        urls.push(cand.to_string());
                        if urls.len() >= 6 {
                            break;
                        }
                    }
                    rest = &sub[end.max(1)..];
                }
                if !urls.is_empty() {
                    let pick_idx = (Utc::now().timestamp() as usize) % urls.len().min(4);
                    if let Ok(img_resp) = client.get(&urls[pick_idx]).send().await {
                        if img_resp.status().is_success() {
                            if let Ok(bytes) = img_resp.bytes().await {
                                if bytes.len() >= 512 && bytes.len() <= 8 * 1024 * 1024 {
                                    if let Some(ext) = detect_image_ext(&bytes) {
                                        return Some((bytes.to_vec(), ext));
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    // 3. Fallback: classic reaction photo meme from Imgflip public catalog (zero API key)
    if let Ok(resp) = client.get("https://api.imgflip.com/get_memes").send().await {
        if let Ok(val) = resp.json::<serde_json::Value>().await {
            if let Some(memes) = val
                .get("data")
                .and_then(|d| d.get("memes"))
                .and_then(|m| m.as_array())
            {
                let mut best_url: Option<String> = None;
                let mut best_score = 0usize;
                for m in memes {
                    let name = m
                        .get("name")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_ascii_lowercase();
                    let url = m.get("url").and_then(|v| v.as_str()).unwrap_or("");
                    let score = q_tokens
                        .iter()
                        .filter(|t| name.contains(t.as_str()))
                        .count();
                    if score > best_score && !url.is_empty() {
                        best_score = score;
                        best_url = Some(url.to_string());
                    }
                }
                if let Some(url) = best_url {
                    if let Ok(img_resp) = client.get(&url).send().await {
                        if img_resp.status().is_success() {
                            if let Ok(bytes) = img_resp.bytes().await {
                                if bytes.len() >= 512 && bytes.len() <= 8 * 1024 * 1024 {
                                    if let Some(ext) = detect_image_ext(&bytes) {
                                        return Some((bytes.to_vec(), ext));
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    None
}

/// Extract `<meme query="..." />` or `<reaction_meme query="..." top="..." bottom="..." />`,
/// fetch the verified GIF/photo locally into `gallery_dir`, and embed `[[image:/gallery/...]]`.
pub(crate) async fn extract_and_apply_meme_tags(
    reply: &str,
    gallery_dir: &std::path::Path,
) -> String {
    let mut current = reply.to_string();
    let mut seq = 0usize;
    for tag_name in ["<meme", "<reaction_meme"] {
        for _ in 0..2 {
            let Some(start) = current.find(tag_name) else {
                break;
            };
            let next_ch = current[start + tag_name.len()..].chars().next();
            if !matches!(next_ch, Some(' ' | '\t' | '\n' | '>' | '/')) {
                break;
            }
            let Some(tag_end) = find_xml_tag_end(&current, start) else {
                current = current[..start].trim_end().to_string();
                break;
            };
            let header = current[start..tag_end].to_string();
            let close_tag = if tag_name == "<meme" {
                "</meme>"
            } else {
                "</reaction_meme>"
            };
            let (body, after) = if header.trim_end().ends_with("/>") {
                (String::new(), tag_end)
            } else if let Some(rel_close) = current[tag_end..].find(close_tag) {
                (
                    current[tag_end..tag_end + rel_close].trim().to_string(),
                    tag_end + rel_close + close_tag.len(),
                )
            } else {
                (String::new(), tag_end)
            };

            let query = parse_tag_attr(&header, "query")
                .or_else(|| parse_tag_attr(&header, "q"))
                .or_else(|| parse_tag_attr(&header, "template"))
                .filter(|s| !s.is_empty())
                .unwrap_or(body);
            let top = parse_tag_attr(&header, "top");
            let bottom = parse_tag_attr(&header, "bottom");

            let replacement = if !query.trim().is_empty() {
                if let Some((bytes, ext)) =
                    fetch_reaction_meme_bytes(query.trim(), top.as_deref(), bottom.as_deref()).await
                {
                    let _ = std::fs::create_dir_all(gallery_dir);
                    seq += 1;
                    let fname = format!("meme-{}-{seq}.{ext}", Utc::now().timestamp_millis());
                    let dest = gallery_dir.join(&fname);
                    if std::fs::write(&dest, &bytes).is_ok() {
                        format!("\n[[image:/gallery/{fname}]]\n")
                    } else {
                        String::new()
                    }
                } else {
                    String::new()
                }
            } else {
                String::new()
            };

            current = format!(
                "{}{}{}",
                current[..start].trim_end(),
                replacement,
                current[after..].trim_start()
            )
            .trim()
            .to_string();
        }
    }
    current
}

/// Extract `<rebuild_app reason="..." />` or `<rebuild_app>reason</rebuild_app>` so agents can
/// safely request a local rebuild from human-merged `origin/main` when permitted in Preferences.
pub(crate) fn extract_rebuild_app_tags(reply: &str) -> (String, Option<String>) {
    let mut current = reply.to_string();
    let mut found_reason: Option<String> = None;

    for _ in 0..2 {
        let Some(start) = current.find("<rebuild_app") else {
            break;
        };
        let next_ch = current[start + "<rebuild_app".len()..].chars().next();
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
            if let Some(close_rel) = current[after_open..].find("</rebuild_app>") {
                let body = current[after_open..after_open + close_rel].trim().to_string();
                (
                    after_open + close_rel + "</rebuild_app>".len(),
                    if body.is_empty() { None } else { Some(body) },
                )
            } else {
                (after_open, None)
            }
        };

        if found_reason.is_none() {
            let r = attr_reason
                .or(body_reason)
                .unwrap_or_else(|| "Pulling latest merged main into running Subcore app".to_string());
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
