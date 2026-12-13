use tokio::sync::Mutex;
use tracing::warn;

use crate::actuators::bluesky::{BlueskyClient, BskyReplyRef};
use crate::config::Settings;
use crate::db::EpisodicDb;

use super::super::studio_tags::parse_tag_attr;
use super::{format_action_card, load_agent_identity};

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

pub(crate) fn detect_bluesky_scroll_tag(reply: &str) -> Option<Option<String>> {
    let start = reply.find("<bluesky_scroll")?;
    let rel_gt = reply[start..].find('>')?;
    let header = &reply[start..start + rel_gt + 1];
    Some(parse_tag_attr(header, "topic"))
}
