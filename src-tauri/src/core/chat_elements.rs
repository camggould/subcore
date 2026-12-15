//! Unified rich chat element descriptor & parser for message rendering and reply previews.
//!
//! Every structured inline chat element (`[[action_card:...]]`, fenced `action_card`,
//! `[[bsky_post:...]]`, `[[story_reply:...]]`, `[[image:...]]`, markdown media, inline `<svg>`,
//! `[[peer_dm:...]]`, and generic `[[tag:...]]`) resolves to one `ChatElementDescriptor`
//! (`kind`, `icon`, `title`, `blurb`) so reply previews and thread snippets pull from a single contract.

use crate::schemas::ReplyPreview;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatElementDescriptor {
    pub kind: String,
    pub icon: String,
    pub title: String,
    pub blurb: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedChatElements {
    pub prose: String,
    pub elements: Vec<ChatElementDescriptor>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MessagePreviewSummary {
    pub kind: Option<String>,
    pub icon: Option<String>,
    pub title: Option<String>,
    pub blurb: Option<String>,
    pub snippet: String,
}

fn kind_meta(kind: &str) -> (&'static str, &'static str) {
    match kind.trim() {
        "device_deploy" => ("deploy", "Device deploy"),
        "device_deploy_error" => ("warning", "Deploy paused"),
        "studio_complete" => ("check", "Studio update"),
        "studio_halt" => ("pause", "Studio paused"),
        "music_play" => ("music_play", "Music"),
        "music_queue" | "playlist_add" | "playlist_remove" | "playlist_rename" => ("music", "Music"),
        "totem_home" => ("lightbulb", "Home action"),
        "camera_glance" => ("camera", "Camera glance"),
        "schedule" => ("schedule", "Schedule"),
        "bluesky_like" => ("heart", "Bluesky"),
        "bluesky_repost" => ("repost", "Bluesky"),
        "bluesky_follow" => ("user_plus", "Bluesky"),
        "bluesky_unfollow" => ("user_minus", "Bluesky"),
        "bluesky_post" => ("bluesky", "Bluesky post"),
        "bluesky_profile" | "bluesky_scroll" => ("bluesky", "Bluesky"),
        "story_reply" => ("story", "Story reply"),
        "image" => ("photo", "Photo"),
        "graphic" => ("graphic", "Graphic"),
        "peer_dm" => ("peer_dm", "Peer DM"),
        _ => ("action", "Action card"),
    }
}

pub fn icon_for_kind(kind: &str) -> &'static str { kind_meta(kind).0 }
pub fn fallback_title_for_kind(kind: &str) -> &'static str { kind_meta(kind).1 }

fn make_descriptor(kind: String, explicit_icon: Option<String>, title: String, blurb: String) -> ChatElementDescriptor {
    let icon = explicit_icon.filter(|s| !s.is_empty()).unwrap_or_else(|| icon_for_kind(&kind).into());
    ChatElementDescriptor { kind, icon, title: collapse_ws(&title), blurb: collapse_ws(&blurb) }
}

pub fn parse_chat_elements(raw: &str) -> ParsedChatElements {
    let mut text = raw.trim().to_string();
    if text.is_empty() { return ParsedChatElements { prose: String::new(), elements: Vec::new() }; }

    let (mut peer_dm, mut story, mut action, mut bsky, mut generic) = (None, None, None, None, None);
    let (mut had_image, mut had_svg) = (false, false);

    if text.starts_with("[[peer_dm:") {
        if let Some((payload, next)) = consume_tag(&text, 0, "[[peer_dm:") {
            peer_dm = Some(describe_peer_dm(&payload));
            text = text[next..].trim_start().to_string();
        }
    }
    text = peel_fenced_action_cards(&text, |p| { if action.is_none() { action = describe_action_card(p); } });
    text = peel_bracket_tags(&text, |tag, payload| match tag {
        "action_card" if action.is_none() => action = describe_action_card(payload),
        "bsky_post" if bsky.is_none() => bsky = describe_bsky(payload),
        "story_reply" if story.is_none() => story = describe_story(payload),
        "image" => had_image = true,
        "action_card" | "bsky_post" | "story_reply" => {}
        other if generic.is_none() => generic = Some(describe_generic_tag(other, payload)),
        _ => {}
    });
    if let Some((legacy, rest)) = strip_legacy_story_prefix(&text) {
        if story.is_none() { story = Some(legacy); }
        text = rest;
    }
    text = strip_markdown_media(&text, &mut had_image);
    text = strip_inline_svgs(&text, &mut had_svg);

    if let Some(pos) = text.find("[[") {
        let tail = &text[pos..];
        let low = tail.to_ascii_lowercase();
        if action.is_none() && low.starts_with("[[action_card:") {
            let kind = salvage_json_str(tail, "kind").unwrap_or_else(|| "action".into());
            let title = salvage_json_str(tail, "title").unwrap_or_else(|| fallback_title_for_kind(&kind).into());
            action = Some(make_descriptor(kind, salvage_json_str(tail, "icon"), title, salvage_json_str(tail, "subtitle").unwrap_or_default()));
        } else if bsky.is_none() && low.starts_with("[[bsky_post:") {
            let title = salvage_json_str(tail, "handle").map(|h| format!("@{}", h.trim_start_matches('@'))).unwrap_or_else(|| "Bluesky post".into());
            bsky = Some(make_descriptor("bluesky_post".into(), None, title, salvage_json_str(tail, "text").unwrap_or_default()));
        } else if story.is_none() && low.starts_with("[[story_reply:") {
            story = Some(make_descriptor("story_reply".into(), None, salvage_json_str(tail, "title").unwrap_or_else(|| "Story reply".into()), salvage_json_str(tail, "caption").unwrap_or_default()));
        } else if generic.is_none() {
            if let Some(colon) = tail[2..].find(':') {
                let tag = &tail[2..2 + colon];
                if !tag.is_empty() && tag.len() <= 32 && tag.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
                    generic = Some(make_descriptor("card".into(), salvage_json_str(tail, "icon"), salvage_json_str(tail, "title").unwrap_or_else(|| humanize_tag(tag)), salvage_json_str(tail, "subtitle").unwrap_or_default()));
                }
            }
        }
        text.truncate(pos);
    }

    let mut elements: Vec<_> = [action, bsky, story, peer_dm, generic].into_iter().flatten().collect();
    if had_image { elements.push(make_descriptor("image".into(), None, "Photo".into(), String::new())); }
    else if had_svg { elements.push(make_descriptor("graphic".into(), None, "Graphic".into(), String::new())); }
    ParsedChatElements { prose: collapse_ws(&text), elements }
}

pub fn summarize_message_for_preview(raw: &str, max_len: usize) -> MessagePreviewSummary {
    let parsed = parse_chat_elements(raw);
    if !parsed.prose.is_empty() {
        let media = parsed.elements.iter().find(|e| e.kind == "image" || e.kind == "graphic");
        let snippet = truncate_chars(&parsed.prose, max_len);
        return MessagePreviewSummary {
            kind: media.map(|m| m.kind.clone()), icon: media.map(|m| m.icon.clone()),
            title: None, blurb: media.map(|_| snippet.clone()), snippet,
        };
    }
    if let Some(d) = parsed.elements.first() {
        let combined = combine_title_blurb(&d.title, &d.blurb);
        return MessagePreviewSummary {
            kind: Some(d.kind.clone()), icon: Some(d.icon.clone()),
            title: (!d.title.is_empty()).then(|| d.title.clone()),
            blurb: (!d.blurb.is_empty()).then(|| truncate_chars(&d.blurb, max_len)),
            snippet: truncate_chars(&combined, max_len),
        };
    }
    MessagePreviewSummary { kind: None, icon: None, title: None, blurb: None, snippet: String::new() }
}

pub fn build_reply_preview(id: i64, sender: impl Into<String>, raw_content: &str) -> ReplyPreview {
    let s = summarize_message_for_preview(raw_content, 110);
    let snippet = if s.snippet.is_empty() { s.title.clone().unwrap_or_else(|| "Message".into()) } else { s.snippet };
    ReplyPreview { id, sender: sender.into(), snippet, kind: s.kind, icon: s.icon, title: s.title, blurb: s.blurb }
}

fn find_balanced_object_end(s: &str, open_idx: usize) -> Option<usize> {
    let bytes = s.as_bytes();
    if *bytes.get(open_idx)? != b'{' { return None; }
    let (mut depth, mut in_str, mut esc) = (0usize, false, false);
    for (i, &b) in bytes.iter().enumerate().skip(open_idx) {
        if in_str {
            if esc { esc = false; } else if b == b'\\' { esc = true; } else if b == b'"' { in_str = false; }
            continue;
        }
        match b { b'"' => in_str = true, b'{' => depth += 1, b'}' => { depth = depth.saturating_sub(1); if depth == 0 { return Some(i); } } _ => {} }
    }
    None
}

fn consume_tag(s: &str, start: usize, prefix: &str) -> Option<(String, usize)> {
    let body = start + prefix.len();
    let trimmed = s[body..].find(|c: char| !c.is_whitespace()).map(|o| body + o)?;
    if s.as_bytes().get(trimmed) == Some(&b'{') {
        let end = find_balanced_object_end(s, trimmed)?;
        let ws = s[end + 1..].find(|c: char| !c.is_whitespace()).unwrap_or(0);
        return s[end + 1 + ws..].starts_with("]]").then(|| (s[trimmed..=end].to_string(), end + 1 + ws + 2));
    }
    let rel = s[body..].find("]]")?;
    Some((s[body..body + rel].trim().to_string(), body + rel + 2))
}

fn peel_bracket_tags<F: FnMut(&str, &str)>(input: &str, mut on_tag: F) -> String {
    let (mut out, mut cursor) = (String::with_capacity(input.len()), 0);
    while let Some(rel) = input[cursor..].find("[[") {
        let start = cursor + rel;
        out.push_str(&input[cursor..start]);
        let after = &input[start + 2..];
        if let Some(colon) = after.find(':') {
            let tag = &after[..colon];
            if !tag.is_empty() && tag.len() <= 32 && tag.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
                if let Some((payload, next)) = consume_tag(input, start, &format!("[[{tag}:")) {
                    on_tag(&tag.to_ascii_lowercase(), &payload);
                    cursor = next;
                    continue;
                }
            }
        }
        out.push_str("[[");
        cursor = start + 2;
    }
    out.push_str(&input[cursor..]);
    out
}

fn peel_fenced_action_cards<F: FnMut(&str)>(input: &str, mut on_payload: F) -> String {
    let (mut out, mut cursor) = (String::with_capacity(input.len()), 0);
    while let Some(rel) = input[cursor..].find("```") {
        let start = cursor + rel;
        let Some(nl) = input[start + 3..].find('\n') else { break; };
        if input[start + 3..start + 3 + nl].trim().eq_ignore_ascii_case("action_card") {
            let body_start = start + 4 + nl;
            if let Some(end_rel) = input[body_start..].find("```") {
                out.push_str(&input[cursor..start]);
                on_payload(input[body_start..body_start + end_rel].trim());
                cursor = body_start + end_rel + 3;
                continue;
            }
        }
        out.push_str(&input[cursor..start + 3]);
        cursor = start + 3;
    }
    out.push_str(&input[cursor..]);
    out
}

fn strip_legacy_story_prefix(input: &str) -> Option<(ChatElementDescriptor, String)> {
    let needle = "(replying to your story:";
    if !input.to_ascii_lowercase().starts_with(needle) { return None; }
    let after = &input[needle.len()..];
    let q1 = after.find('"')?;
    let after_q1 = &after[q1 + 1..];
    let q2 = after_q1.find('"')?;
    let close = after_q1[q2 + 1..].find(')')?;
    Some((
        make_descriptor("story_reply".into(), None, "Story reply".into(), after_q1[..q2].trim().into()),
        after_q1[q2 + 1 + close + 1..].trim_start().into(),
    ))
}

fn strip_markdown_media(input: &str, had_image: &mut bool) -> String {
    let (mut out, mut cursor) = (String::with_capacity(input.len()), 0);
    while let Some(rel) = input[cursor..].find("![") {
        let start = cursor + rel;
        if let Some(alt_end) = input[start + 2..].find("](") {
            let url_start = start + 4 + alt_end;
            if let Some(url_end) = input[url_start..].find(')') {
                let url = &input[url_start..url_start + url_end];
                if url.starts_with("/gallery/") || url.starts_with("/sandbox/") {
                    *had_image = true;
                    out.push_str(&input[cursor..start]);
                    cursor = url_start + url_end + 1;
                    continue;
                }
            }
        }
        out.push_str(&input[cursor..start + 2]);
        cursor = start + 2;
    }
    out.push_str(&input[cursor..]);
    out
}

fn strip_inline_svgs(input: &str, had_svg: &mut bool) -> String {
    let (mut out, mut cursor, lower) = (String::with_capacity(input.len()), 0, input.to_ascii_lowercase());
    while let Some(rel) = lower[cursor..].find("<svg") {
        let start = cursor + rel;
        let Some(end_rel) = lower[start..].find("</svg>") else { break; };
        *had_svg = true;
        out.push_str(&input[cursor..start]);
        cursor = start + end_rel + 6;
    }
    out.push_str(&input[cursor..]);
    out
}

fn json_str<'a>(obj: &'a serde_json::Map<String, serde_json::Value>, key: &str) -> Option<&'a str> {
    obj.get(key).and_then(|v| v.as_str()).map(str::trim).filter(|s| !s.is_empty())
}

fn describe_action_card(raw: &str) -> Option<ChatElementDescriptor> {
    let v: serde_json::Value = serde_json::from_str(raw).ok()?;
    let obj = v.as_object()?;
    let kind = json_str(obj, "kind").unwrap_or("action").to_string();
    let title = json_str(obj, "title").map(str::to_string).unwrap_or_else(|| fallback_title_for_kind(&kind).into());
    let blurb = json_str(obj, "subtitle").map(|s| s.replace(" · ", " — "))
        .or_else(|| obj.get("details")?.as_array()?.iter().find_map(|x| x.as_str().map(str::trim).filter(|s| !s.is_empty())).map(str::to_string))
        .or_else(|| obj.get("links")?.as_array()?.iter().find_map(|x| x.get("label")?.as_str().map(str::trim).filter(|s| !s.is_empty())).map(str::to_string))
        .unwrap_or_default();
    Some(make_descriptor(kind, json_str(obj, "icon").map(str::to_string), title, blurb))
}

fn describe_bsky(raw: &str) -> Option<ChatElementDescriptor> {
    let v: serde_json::Value = serde_json::from_str(raw).ok()?;
    let obj = v.as_object()?;
    let title = json_str(obj, "handle").map(|h| format!("@{}", h.trim_start_matches('@')))
        .or_else(|| json_str(obj, "author_name").map(str::to_string)).unwrap_or_else(|| "Bluesky post".into());
    Some(make_descriptor("bluesky_post".into(), None, title, json_str(obj, "text").unwrap_or_default().into()))
}

fn describe_story(raw: &str) -> Option<ChatElementDescriptor> {
    let v: serde_json::Value = serde_json::from_str(raw).ok()?;
    let obj = v.as_object()?;
    Some(make_descriptor("story_reply".into(), None, json_str(obj, "title").unwrap_or("Story reply").into(), json_str(obj, "caption").unwrap_or_default().into()))
}

fn describe_peer_dm(raw: &str) -> ChatElementDescriptor {
    let title = serde_json::from_str::<serde_json::Value>(raw).ok().and_then(|v| {
        let obj = v.as_object()?;
        json_str(obj, "peer_name").or_else(|| json_str(obj, "peer_id")).map(|n| format!("DM with {n}"))
    }).unwrap_or_else(|| "Peer DM".into());
    make_descriptor("peer_dm".into(), None, title, String::new())
}

fn describe_generic_tag(tag: &str, payload: &str) -> ChatElementDescriptor {
    if let Ok(serde_json::Value::Object(obj)) = serde_json::from_str::<serde_json::Value>(payload) {
        let title = ["title", "label", "name"].iter().find_map(|k| json_str(&obj, k)).map(str::to_string).unwrap_or_else(|| humanize_tag(tag));
        let blurb = ["subtitle", "text", "summary", "caption"].iter().find_map(|k| json_str(&obj, k)).unwrap_or_default().into();
        return make_descriptor("card".into(), json_str(&obj, "icon").map(str::to_string), title, blurb);
    }
    make_descriptor("card".into(), None, humanize_tag(tag), String::new())
}

fn salvage_json_str(raw: &str, key: &str) -> Option<String> {
    let needle = format!("\"{key}\"");
    let after = &raw[raw.find(&needle)? + needle.len()..];
    let after_colon = after[after.find(':')? + 1..].trim_start();
    if !after_colon.starts_with('"') { return None; }
    let (bytes, mut esc) = (after_colon.as_bytes(), false);
    for i in 1..bytes.len() {
        if esc { esc = false; continue; }
        if bytes[i] == b'\\' { esc = true; } else if bytes[i] == b'"' {
            let val: String = serde_json::from_str(&after_colon[..=i]).ok()?;
            let t = val.trim();
            return (!t.is_empty()).then(|| t.to_string());
        }
    }
    None
}

fn humanize_tag(tag: &str) -> String {
    let joined = tag.split('_').filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ");
    let mut chars = joined.chars();
    chars.next().map(|c| format!("{}{}", c.to_uppercase(), chars.as_str())).unwrap_or_else(|| "Card".into())
}

fn combine_title_blurb(title: &str, blurb: &str) -> String {
    if blurb.is_empty() || blurb.eq_ignore_ascii_case(title) { title.into() }
    else if title.is_empty() { blurb.into() } else { format!("{title} — {blurb}") }
}

fn collapse_ws(s: &str) -> String { s.split_whitespace().collect::<Vec<_>>().join(" ") }

fn truncate_chars(s: &str, max_len: usize) -> String {
    if max_len == 0 || s.chars().count() <= max_len { return s.into(); }
    format!("{}…", s.chars().take(max_len.saturating_sub(1)).collect::<String>().trim_end())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_shared_descriptor_for_cards_embeds_media_custom_tags_and_truncation() {
        let raw = r#"[[action_card:{"details":["Step 1: Audited"],"kind":"studio_complete","links":[{"label":"PR #77","primary":true,"url":"https://github.com/org/repo/pull/77"}],"subtitle":"All checks green","title":"Rich Reply Previews"}]]"#;
        let p = build_reply_preview(42, "assistant", raw);
        assert_eq!((p.kind.as_deref(), p.icon.as_deref(), p.title.as_deref(), p.blurb.as_deref(), p.snippet.as_str()), (Some("studio_complete"), Some("check"), Some("Rich Reply Previews"), Some("All checks green"), "Rich Reply Previews — All checks green"));

        let b = build_reply_preview(1, "assistant", r#"[[bsky_post:{"handle":"artist.bsky.social","text":"Testing a new synth patch"}]]"#);
        assert_eq!((b.kind.as_deref(), b.icon.as_deref(), b.title.as_deref(), b.blurb.as_deref()), (Some("bluesky_post"), Some("bluesky"), Some("@artist.bsky.social"), Some("Testing a new synth patch")));

        let st = build_reply_preview(2, "user", r#"[[story_reply:{"title":"Morning Run","caption":"5k in the rain"}]]"#);
        assert_eq!((st.kind.as_deref(), st.icon.as_deref(), st.title.as_deref()), (Some("story_reply"), Some("story"), Some("Morning Run")));

        let img = build_reply_preview(3, "user", "[[image:/gallery/shot-1.png]]");
        assert_eq!((img.kind.as_deref(), img.icon.as_deref(), img.snippet.as_str()), (Some("image"), Some("photo"), "Photo"));

        let cap = build_reply_preview(4, "user", "[[image:/gallery/shot-1.png]]\nCheck this frame");
        assert_eq!((cap.kind.as_deref(), cap.icon.as_deref(), cap.title, cap.blurb.as_deref()), (Some("image"), Some("photo"), None, Some("Check this frame")));

        let cw = build_reply_preview(5, "assistant", r#"[[custom_widget:{"icon":"schedule","title":"Deploy Queue","subtitle":"2 pending"}]]"#);
        assert_eq!((cw.kind.as_deref(), cw.icon.as_deref(), cw.snippet.as_str()), (Some("card"), Some("schedule"), "Deploy Queue — 2 pending"));

        let prose = build_reply_preview(10, "assistant", "Shipped the fix.\n\n[[action_card:{\"kind\":\"studio_complete\",\"title\":\"Done\"}]]");
        assert_eq!((prose.kind, prose.icon, prose.title, prose.snippet.as_str()), (None, None, None, "Shipped the fix."));

        let trunc = build_reply_preview(11, "assistant", r#"[[action_card:{"details":["Step 1: Audited reply previews","Step 2: Verif"#);
        assert_eq!((trunc.kind.as_deref(), trunc.icon.as_deref(), trunc.title.as_deref()), (Some("action"), Some("action"), Some("Action card")));
    }
}
