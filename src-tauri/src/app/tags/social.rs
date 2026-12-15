use tokio::sync::Mutex;
use tracing::warn;

use crate::actuators::bluesky::{BlueskyClient, BskyReplyRef};
use crate::config::Settings;
use crate::db::EpisodicDb;

use super::super::studio_tags::{extract_xml_tags, parse_tag_attr, UnclosedTag};
use super::{append_notes, format_action_card, load_agent_identity};

pub(crate) async fn extract_and_apply_bluesky_tags(
    reply: &str,
    bluesky: &Mutex<BlueskyClient>,
    settings: &Settings,
    db: &EpisodicDb,
) -> String {
    let mut current = reply.to_string();
    let mut notes = Vec::new();
    let bsky_ok = settings.bluesky_configured() && settings.bsky_enabled;

    for tag in extract_xml_tags(&mut current, "bluesky_post", 2, false, UnclosedTag::Break, "") {
        if !tag.body.is_empty() && bsky_ok {
            let mut client = bluesky.lock().await;
            match client.create_post(settings, db, &tag.body, None, None).await {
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
    for tag in extract_xml_tags(&mut current, "bluesky_reply", 2, false, UnclosedTag::Break, "") {
        let uri = tag.attr("uri").unwrap_or_default();
        let cid = tag.attr("cid").unwrap_or_default();
        let target_handle = tag.attr("handle");
        if !tag.body.is_empty() && !uri.is_empty() && !cid.is_empty() && bsky_ok {
            let mut client = bluesky.lock().await;
            let rref = BskyReplyRef {
                root_uri: uri.clone(),
                root_cid: cid.clone(),
                parent_uri: uri,
                parent_cid: cid,
            };
            match client
                .create_post(settings, db, &tag.body, Some(rref), target_handle)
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
    for (tag_name, is_like) in [("bluesky_like", true), ("bluesky_repost", false)] {
        for tag in extract_xml_tags(&mut current, tag_name, 3, false, UnclosedTag::OpenTagOnly, "") {
            let uri = tag.attr("uri").unwrap_or_default();
            let cid = tag.attr("cid").unwrap_or_default();
            if !uri.is_empty() && !cid.is_empty() && bsky_ok {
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
    if let Some(tag) = extract_xml_tags(&mut current, "bluesky_profile", 1, false, UnclosedTag::OpenTagOnly, "")
        .into_iter()
        .next()
    {
        if bsky_ok {
            let name = tag.attr("name");
            let bio = tag.attr("bio");
            let avatar_raw = tag.attr("avatar");
            let banner = tag.attr("banner");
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

    // Self-closing <bluesky_share uri="at://..." />
    for tag in extract_xml_tags(&mut current, "bluesky_share", 3, false, UnclosedTag::OpenTagOnly, "") {
        let uri = tag.attr("uri").unwrap_or_default();
        if !uri.is_empty() && bsky_ok {
            let mut client = bluesky.lock().await;
            if let Ok(post) = client.fetch_single_post(settings, &uri).await {
                notes.push(BlueskyClient::format_shared_post_card_marker(&post));
            }
        }
    }

    // Self-closing <bluesky_scroll /> or <bluesky_scroll topic="..." />
    if let Some(tag) = extract_xml_tags(&mut current, "bluesky_scroll", 1, false, UnclosedTag::OpenTagOnly, "")
        .into_iter()
        .next()
    {
        if bsky_ok {
            let topic = tag.attr("topic");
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

    for (tag_name, is_follow) in [("bluesky_follow", true), ("bluesky_unfollow", false)] {
        for tag in extract_xml_tags(&mut current, tag_name, 3, false, UnclosedTag::Break, "") {
            let handle = tag.body.trim_start_matches('@').to_string();
            if !handle.is_empty() && bsky_ok {
                let mut client = bluesky.lock().await;
                let (kind, verb, res) = if is_follow {
                    ("bluesky_follow", "Followed", client.follow_handle(settings, db, &handle).await.map(|_| ()))
                } else {
                    ("bluesky_unfollow", "Unfollowed", client.unfollow_handle(settings, db, &handle).await)
                };
                match res {
                    Ok(_) => {
                        let url = format!("https://bsky.app/profile/{handle}");
                        notes.push(format_action_card(
                            kind,
                            &format!("{verb} @{handle}"),
                            Some("Bluesky"),
                            Some(&url),
                        ));
                    }
                    Err(err) => warn!("Bluesky {kind} failed: {err}"),
                }
            }
        }
    }
    append_notes(current, &notes)
}

pub(crate) fn detect_bluesky_scroll_tag(reply: &str) -> Option<Option<String>> {
    let start = reply.find("<bluesky_scroll")?;
    let rel_gt = reply[start..].find('>')?;
    let header = &reply[start..start + rel_gt + 1];
    Some(parse_tag_attr(header, "topic"))
}
