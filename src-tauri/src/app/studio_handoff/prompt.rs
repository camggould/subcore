use std::path::{Path, PathBuf};

use crate::config::{read_agent_registry, Settings};
use crate::core::backchannel::resolve_root_data_dir;
use crate::core::peer_dms::load_peer_dm_recent;
use crate::core::rooms::{get_room_meta, load_room_log, RoomMeta, DEFAULT_ROOM_ID};
use crate::core::studio_origin::StudioOrigin;
use crate::db::EpisodicDb;
use crate::schemas::{InsulaSnapshot, StylePolicySnapshot, VoiceAnchor};

#[derive(Debug, Clone)]
pub(crate) enum ChannelPromptContext {
    Dm {
        transcript: String,
    },
    Backchannel {
        room_name: Option<String>,
        peers: String,
        transcript: String,
    },
    PeerDm {
        peer_name: String,
        transcript: String,
    },
}

#[derive(Debug, Clone)]
pub(crate) struct StudioHandoffInput {
    pub finished_title: String,
    pub goal: String,
    pub finished_steps: usize,
    pub halted_by_user: bool,
    pub checkpointed_cleanly: bool,
    pub completed_cleanly: bool,
    pub fatigue_aborted: bool,
    pub wrote_any_files: bool,
    pub studio_sub: String,
    pub raw_final_message: Option<String>,
    pub primary_artifact: Option<String>,
    pub artifacts: Vec<String>,
    pub captured_screenshots: Vec<PathBuf>,
    pub recent_step_lines: Vec<String>,
    pub last_touched_dir: Option<String>,
    pub insula_snapshot: InsulaSnapshot,
    pub origin: StudioOrigin,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct StudioHandoffVisual {
    pub attach_path: String,
    pub label: String,
}

#[derive(Debug, Clone)]
pub(crate) struct StudioHandoffOutcome {
    pub body: Option<String>,
    pub used_llm: bool,
    pub fallback_reason: Option<String>,
    pub attached_images: usize,
}

fn is_image_ext(path: &str) -> bool {
    let ext = path
        .split('?')
        .next()
        .unwrap_or(path)
        .rsplit('.')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "webp" | "gif" | "svg")
}

/// Collect attachable `/gallery/...` or `/sandbox/...` visuals from the Studio session so the
/// handoff pass can embed them inline via `<send_image path="..." />`.
pub(crate) fn collect_handoff_visuals(
    input: &StudioHandoffInput,
    settings: &Settings,
) -> Vec<StudioHandoffVisual> {
    let mut visuals: Vec<StudioHandoffVisual> = Vec::new();
    let mut push_unique = |attach_path: String, label: String| {
        if visuals.len() < 6 && !visuals.iter().any(|v| v.attach_path == attach_path) {
            visuals.push(StudioHandoffVisual { attach_path, label });
        }
    };

    let gallery_canon = std::fs::canonicalize(&settings.gallery_dir).ok();
    let sandbox_canon = std::fs::canonicalize(&settings.sandbox_dir).ok();
    let mut registered_roots: Vec<(String, PathBuf)> = Vec::new();
    for sb in &settings.effective().sandboxes {
        if let Ok(canon) = std::fs::canonicalize(sb.resolve_dir(&settings.sandbox_dir)) {
            registered_roots.push((sb.id.clone(), canon));
        }
        if sb.is_contribution_mode() {
            let wt = crate::core::contrib_worktree::resolve_agent_contrib_dir(
                sb,
                &settings.sandbox_dir,
                &settings.agent_id,
            );
            if let Ok(canon) = std::fs::canonicalize(wt) {
                if !registered_roots.iter().any(|(_, existing)| existing == &canon) {
                    registered_roots.push((sb.id.clone(), canon));
                }
            }
        }
    }

    for shot in &input.captured_screenshots {
        if !shot.is_file() {
            continue;
        }
        let shot_canon = std::fs::canonicalize(shot).unwrap_or_else(|_| shot.clone());
        let fname = shot_canon
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("screenshot.png");
        if gallery_canon.as_ref().is_some_and(|g| shot_canon.starts_with(g)) {
            push_unique(format!("/gallery/{fname}"), format!("captured screenshot ({fname})"));
            continue;
        }
        if let Some(ref sb) = sandbox_canon {
            if let Ok(rel) = shot_canon.strip_prefix(sb) {
                let rel_str = rel.to_string_lossy().replace('\\', "/");
                push_unique(format!("/sandbox/{rel_str}"), format!("sandbox visual ({fname})"));
                continue;
            }
        }
        for (sb_id, root) in &registered_roots {
            if let Ok(rel) = shot_canon.strip_prefix(root) {
                let rel_str = rel.to_string_lossy().replace('\\', "/");
                push_unique(
                    format!("/sandbox/{sb_id}/{rel_str}"),
                    format!("sandbox visual ({fname})"),
                );
                break;
            }
        }
    }

    for art in &input.artifacts {
        let trimmed = art.trim();
        if (trimmed.starts_with("/gallery/") || trimmed.starts_with("/sandbox/"))
            && is_image_ext(trimmed)
        {
            push_unique(trimmed.to_string(), "studio artifact".to_string());
        }
    }

    if let Some(ref raw) = input.raw_final_message {
        let mut rest = raw.as_str();
        while let Some(pos) = rest.find("[[image:") {
            let sub = &rest[pos + "[[image:".len()..];
            let Some(end) = sub.find("]]") else { break };
            let path = sub[..end].trim();
            if path.starts_with("/gallery/") || path.starts_with("/sandbox/") {
                push_unique(path.to_string(), "referenced in studio summary".to_string());
            }
            rest = &sub[end + 2..];
        }
    }
    visuals
}

pub(crate) fn should_run_handoff_llm(input: &StudioHandoffInput) -> bool {
    let has_raw_msg = input
        .raw_final_message
        .as_deref()
        .map(str::trim)
        .is_some_and(|s| !s.is_empty());
    !(input.origin.is_dm()
        && !has_raw_msg
        && (input.halted_by_user || input.checkpointed_cleanly))
}

fn outcome_status_label(input: &StudioHandoffInput) -> &'static str {
    if input.halted_by_user {
        "halted_by_user"
    } else if input.fatigue_aborted {
        "paused_low_energy"
    } else if input.checkpointed_cleanly {
        "checkpointed"
    } else if input.completed_cleanly {
        "completed"
    } else {
        "paused"
    }
}

/// Split `[[image:...]]` marker lines out so local voice rewrites (Broca) never drop attachments.
pub(crate) fn split_image_markers(text: &str) -> (Vec<String>, String) {
    let mut markers = Vec::new();
    let mut prose = Vec::new();
    for line in text.lines() {
        let t = line.trim();
        if t.starts_with("[[image:") && t.ends_with("]]") {
            markers.push(t.to_string());
        } else {
            prose.push(line);
        }
    }
    (markers, prose.join("\n").trim().to_string())
}

pub(crate) fn rejoin_image_markers(markers: &[String], prose: &str) -> String {
    let clean_prose = prose.trim();
    if markers.is_empty() {
        clean_prose.to_string()
    } else if clean_prose.is_empty() {
        markers.join("\n")
    } else {
        format!("{}\n\n{clean_prose}", markers.join("\n"))
    }
}

pub(crate) fn count_image_markers(text: &str) -> usize {
    text.matches("[[image:").count()
}

/// Strip `[[image:...]]` markers when building a concise push-notification preview.
pub(crate) fn format_push_preview(text: &str) -> String {
    let (_, prose) = split_image_markers(text);
    let base = if prose.is_empty() {
        if count_image_markers(text) > 0 {
            "Shared an image from Studio".to_string()
        } else {
            "Studio session finished.".to_string()
        }
    } else {
        prose
    };
    if base.chars().count() > 220 {
        format!("{}…", base.chars().take(219).collect::<String>())
    } else {
        base
    }
}

pub(crate) fn strip_speaker_prefix<'a>(text: &'a str, agent_name: &str) -> &'a str {
    let trimmed = text.trim().trim_matches('"').trim();
    trimmed
        .strip_prefix(&format!("[{agent_name}]"))
        .or_else(|| trimmed.strip_prefix(&format!("{agent_name}:")))
        .unwrap_or(trimmed)
        .trim()
}

pub(crate) fn is_silent_token(text: &str) -> bool {
    let t = text.trim();
    t.is_empty()
        || t.eq_ignore_ascii_case("quiet")
        || t.eq_ignore_ascii_case("pass")
        || t.eq_ignore_ascii_case("silence")
}

/// Extract GitHub PR URLs so the handoff pass never accidentally drops a verified PR link.
pub(crate) fn extract_pr_urls(text: &str) -> Vec<String> {
    let mut urls = Vec::new();
    for token in text.split_whitespace() {
        let clean = token.trim_matches(|c: char| "()[]<>,.\"'`".contains(c));
        if (clean.starts_with("https://") || clean.starts_with("http://"))
            && clean.contains("/pull/")
            && !urls.iter().any(|u| u == clean)
        {
            urls.push(clean.to_string());
        }
    }
    urls
}

fn extract_external_urls(text: &str) -> Vec<String> {
    let mut urls = Vec::new();
    for token in text.split_whitespace() {
        let clean = token.trim_matches(|c: char| "()[]<>,.\"'`".contains(c));
        if (clean.starts_with("https://") || clean.starts_with("http://"))
            && clean.len() > 10
            && !urls.iter().any(|u| u == clean)
        {
            urls.push(clean.to_string());
        }
    }
    urls
}

fn clean_step_detail_line(raw: &str) -> Option<String> {
    let mut s = raw.trim().trim_start_matches('-').trim();
    if let Some(idx) = s.rfind(" [").filter(|_| s.ends_with(']')) {
        s = s[..idx].trim();
    }
    let mut chars = s.chars();
    let first = chars.next()?;
    Some(format!("{}{}", first.to_uppercase(), chars.as_str()))
}

/// Build a generic rich `studio_complete` / `studio_halt` action card with named artifact links
/// and collapsed-by-default step details.
pub(crate) fn build_studio_completion_card(
    input: &StudioHandoffInput,
    handoff_body: Option<&str>,
) -> String {
    use super::super::tags::{format_rich_action_card, infer_artifact_link_label, ActionCardLink};

    let kind = if input.halted_by_user { "studio_halt" } else { "studio_complete" };
    let body_text = handoff_body.unwrap_or("");
    let mut links: Vec<ActionCardLink> = Vec::new();
    let mut push_link = |raw_url: &str| {
        let url = raw_url.trim();
        let valid = url.starts_with("https://")
            || url.starts_with("http://")
            || (url.starts_with('/') && !url.starts_with("//"));
        if !valid || links.len() >= 4 || links.iter().any(|l| l.url == url) {
            return;
        }
        if url.starts_with("/gallery/") && body_text.contains(&format!("[[image:{url}]]")) {
            return;
        }
        links.push(ActionCardLink {
            label: infer_artifact_link_label(url),
            url: url.to_string(),
            primary: links.is_empty(),
        });
    };

    let sources = [Some(body_text), input.raw_final_message.as_deref()];
    for src in sources.into_iter().flatten() {
        for pr in extract_pr_urls(src) { push_link(&pr); }
    }
    if let Some(ref primary_art) = input.primary_artifact { push_link(primary_art); }
    for art in &input.artifacts { push_link(art); }
    for src in sources.into_iter().flatten() {
        for ext in extract_external_urls(src) { push_link(&ext); }
    }

    let details: Vec<String> = input.recent_step_lines.iter().rev().take(6).rev()
        .filter_map(|line| clean_step_detail_line(line))
        .collect();
    let fallback_url = links.first().map(|l| l.url.as_str()).or(input.primary_artifact.as_deref());

    format_rich_action_card(kind, &input.finished_title, Some(&input.studio_sub), fallback_url, &links, &details)
}

/// Append captured screenshot paths to a bounded, deduplicated session list.
pub(crate) fn record_session_screenshots(
    session_screenshots: &mut Vec<PathBuf>,
    newly_captured: &[PathBuf],
) {
    for p in newly_captured {
        if !session_screenshots.iter().any(|existing| existing == p) {
            session_screenshots.push(p.clone());
        }
    }
    if session_screenshots.len() > 6 {
        let excess = session_screenshots.len() - 6;
        session_screenshots.drain(0..excess);
    }
}

pub(crate) fn resolve_studio_subtitle(
    final_summary: Option<String>,
    halted_by_user: bool,
    checkpointed_cleanly: bool,
    completed_cleanly: bool,
    finished_steps: usize,
) -> String {
    final_summary
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| {
            if halted_by_user {
                format!("Halted at step {finished_steps}")
            } else if checkpointed_cleanly {
                format!("Checkpointed at step {finished_steps} — ready to resume")
            } else if completed_cleanly {
                format!("Completed in {finished_steps} steps")
            } else {
                format!("Paused after {finished_steps} steps")
            }
        })
}

pub(crate) fn resolve_effective_backchannel_room(
    root_data_dir: &Path,
    requested_room_id: &str,
) -> (String, Option<RoomMeta>) {
    let trimmed = requested_room_id.trim();
    if !trimmed.is_empty() {
        if let Some(meta) = get_room_meta(root_data_dir, trimmed) {
            return (meta.id.clone(), Some(meta));
        }
    }
    let fallback = get_room_meta(root_data_dir, DEFAULT_ROOM_ID);
    (DEFAULT_ROOM_ID.to_string(), fallback)
}

pub(crate) fn load_recent_channel_context(
    input: &StudioHandoffInput,
    settings: &Settings,
    db: &EpisodicDb,
    _agent_name: &str,
    _agent_tagline: Option<&str>,
) -> (ChannelPromptContext, Vec<String>) {
    let mut recent_self_msgs = db.get_recent_assistant_messages(10);
    match &input.origin {
        StudioOrigin::Backchannel { room_id } => {
            let root_data_dir = resolve_root_data_dir(&settings.config_path);
            let (effective_room_id, room_meta) =
                resolve_effective_backchannel_room(&root_data_dir, room_id);
            let room_log = load_room_log(&root_data_dir, &effective_room_id);
            recent_self_msgs.extend(
                room_log
                    .messages
                    .iter()
                    .filter(|m| m.sender_id == settings.agent_id)
                    .rev()
                    .take(5)
                    .map(|m| m.content.clone()),
            );
            let reg = read_agent_registry(&root_data_dir);
            let peers: Vec<String> = reg
                .agents
                .iter()
                .filter(|a| {
                    !a.id.eq_ignore_ascii_case(&settings.agent_id)
                        && room_meta.as_ref().is_none_or(|rm| rm.includes_agent(&a.id))
                })
                .map(|a| a.name.clone())
                .collect();
            let peers_line = if peers.is_empty() { "none".to_string() } else { peers.join(", ") };
            let transcript = if room_log.messages.is_empty() {
                "(Backchannel is quiet.)".to_string()
            } else {
                let tail = room_log
                    .messages
                    .iter()
                    .rev()
                    .take(8)
                    .collect::<Vec<_>>()
                    .into_iter()
                    .rev()
                    .map(|m| {
                        let body: String = m.content.replace('\n', " ").chars().take(240).collect();
                        let sender = if m.sender_id == "user" {
                            m.sender_name.as_str()
                        } else {
                            reg.agents
                                .iter()
                                .find(|a| a.id.eq_ignore_ascii_case(&m.sender_id))
                                .map(|a| a.name.as_str())
                                .filter(|n| !n.trim().is_empty())
                                .unwrap_or(m.sender_name.as_str())
                        };
                        format!("[{sender}] {body}")
                    })
                    .collect::<Vec<_>>()
                    .join("\n");
                match crate::core::short_term_memory::format_room_digest_block(
                    &room_log.messages,
                    &room_log.archived_digest,
                    8,
                ) {
                    Some(digest) => format!("{digest}\n\n{tail}"),
                    None => tail,
                }
            };
            let room_name = room_meta
                .filter(|m| m.id != DEFAULT_ROOM_ID)
                .map(|m| m.name);
            (
                ChannelPromptContext::Backchannel {
                    room_name,
                    peers: peers_line,
                    transcript,
                },
                recent_self_msgs,
            )
        }
        StudioOrigin::PeerDm { peer_id, peer_name, .. } => {
            let root_data_dir = resolve_root_data_dir(&settings.config_path);
            let reg = read_agent_registry(&root_data_dir);
            let resolved_peer_name = reg
                .agents
                .iter()
                .find(|a| a.id.eq_ignore_ascii_case(peer_id))
                .map(|a| a.name.clone())
                .filter(|n| !n.trim().is_empty())
                .unwrap_or_else(|| peer_name.clone());
            let recent_all = load_peer_dm_recent(&root_data_dir, &settings.agent_id, peer_id, 24);
            let recent_tail = &recent_all[recent_all.len().saturating_sub(8)..];
            recent_self_msgs.extend(
                recent_tail
                    .iter()
                    .filter(|m| m.from_id == settings.agent_id)
                    .rev()
                    .take(5)
                    .map(|m| m.content.clone()),
            );
            let transcript = if recent_tail.is_empty() {
                "(No prior peer DM messages.)".to_string()
            } else {
                let tail = recent_tail
                    .iter()
                    .map(|m| {
                        let body: String = m.content.replace('\n', " ").chars().take(240).collect();
                        let sender = reg
                            .agents
                            .iter()
                            .find(|a| a.id.eq_ignore_ascii_case(&m.from_id))
                            .map(|a| a.name.as_str())
                            .filter(|n| !n.trim().is_empty())
                            .unwrap_or(m.from_name.as_str());
                        format!("[{sender}] {body}")
                    })
                    .collect::<Vec<_>>()
                    .join("\n");
                match crate::core::short_term_memory::format_peer_dm_digest_block(&recent_all, 8) {
                    Some(digest) => format!("{digest}\n\n{tail}"),
                    None => tail,
                }
            };
            (
                ChannelPromptContext::PeerDm {
                    peer_name: resolved_peer_name,
                    transcript,
                },
                recent_self_msgs,
            )
        }
        StudioOrigin::Dm => {
            let uname = settings.effective_user_name();
            let recent_all = db.get_recent_messages(24).unwrap_or_default();
            let recent_tail = &recent_all[recent_all.len().saturating_sub(8)..];
            let transcript = if recent_tail.is_empty() {
                "(No recent messages.)".to_string()
            } else {
                let tail = recent_tail
                    .iter()
                    .map(|m| {
                        let who = if m.role == "user" { uname.as_str() } else { "You" };
                        let body: String = m.content.replace('\n', " ").chars().take(240).collect();
                        format!("- {who}: {body}")
                    })
                    .collect::<Vec<_>>()
                    .join("\n");
                match crate::core::short_term_memory::format_dm_digest_block(&recent_all, &uname, 8) {
                    Some(digest) => format!("{digest}\n\n{tail}"),
                    None => tail,
                }
            };
            (ChannelPromptContext::Dm { transcript }, recent_self_msgs)
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn build_studio_handoff_prompt(
    agent_name: &str,
    agent_tagline: &str,
    user_name: &str,
    input: &StudioHandoffInput,
    visuals: &[StudioHandoffVisual],
    style_policy: &StylePolicySnapshot,
    broca_block: &str,
    fabric_mind_block: &str,
    voice_anchors: &[VoiceAnchor],
    recent_own_lines: &[String],
    channel_ctx: &ChannelPromptContext,
) -> String {
    let mut cadence_cues = Vec::new();
    if style_policy.lowercase_ratio >= 0.55 {
        cadence_cues.push("relaxed lowercase texting fits naturally");
    }
    if style_policy.punctuation_loose_ratio >= 0.55 {
        cadence_cues.push("dropping trailing periods on short lines is normal");
    }
    if style_policy.humor_slang_ratio >= 0.30 {
        cadence_cues.push("dry humor and casual phrasing fit naturally");
    }
    let cadence = if cadence_cues.is_empty() {
        "clean, natural everyday texting".to_string()
    } else {
        cadence_cues.join("; ")
    };

    let voice_anchors_block = if voice_anchors.is_empty() {
        String::new()
    } else {
        let body = voice_anchors
            .iter()
            .take(2)
            .map(|a| format!("User: {}\nYou: {}", a.user_text.trim(), a.assistant_text.trim()))
            .collect::<Vec<_>>()
            .join("\n---\n");
        format!("\n\n=== VOICE ANCHORS ===\n{body}")
    };
    let recent_lines_block = if recent_own_lines.is_empty() {
        String::new()
    } else {
        let body = recent_own_lines.iter().map(|s| format!("- \"{s}\"")).collect::<Vec<_>>().join("\n");
        format!("\n\n=== YOUR RECENT REPLIES ===\n{body}")
    };
    let mind_block = if fabric_mind_block.trim().is_empty() {
        String::new()
    } else {
        format!("\n\n=== LIVING MIND STATE ===\n{fabric_mind_block}")
    };
    let steps_block = if input.recent_step_lines.is_empty() {
        "(none recorded)".to_string()
    } else {
        input.recent_step_lines.iter().rev().take(6).rev().cloned().collect::<Vec<_>>().join("\n")
    };
    let artifact_line = input.primary_artifact.as_deref().map(|a| format!("\nPrimary artifact: {a}")).unwrap_or_default();
    let dir_line = input.last_touched_dir.as_deref().map(|d| format!("\nWorkspace dir: {d}")).unwrap_or_default();
    let visuals_block = if visuals.is_empty() {
        "Visual attachments: none captured automatically (you may still emit `<send_image path=\"/gallery/...\" />`, `<send_image path=\"/sandbox/...\" />`, or `<send_image><svg ...>...</svg></send_image>` if you built a visual worth showing).".to_string()
    } else {
        let items = visuals.iter().map(|v| format!("  - `{}` ({})", v.attach_path, v.label)).collect::<Vec<_>>().join("\n");
        format!(
            "AVAILABLE VISUALS / SCREENSHOTS FROM THIS SESSION:\n{items}\n\
             Include `<send_image path=\"...\" />` (optional `caption=\"...\"`) to attach any visual that genuinely adds clarity."
        )
    };
    let raw_summary = input
        .raw_final_message
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(&input.studio_sub);
    let channel_section = match channel_ctx {
        ChannelPromptContext::Backchannel { room_name, peers, transcript } => {
            let header = match room_name.as_deref() {
                Some(name) => format!("=== TARGET CHANNEL: SHARED BACKCHANNEL GROUP CHAT ({name}) ==="),
                None => "=== TARGET CHANNEL: SHARED BACKCHANNEL GROUP CHAT ===".to_string(),
            };
            format!(
                "{header}\nHuman in room: {user_name}. Other agents: {peers}.\nRecent room transcript:\n{transcript}"
            )
        }
        ChannelPromptContext::PeerDm { peer_name, transcript } => format!(
            "=== TARGET CHANNEL: DIRECT PEER DM WITH {peer_name} ===\n\
             Human observer: {user_name}. Sibling agent: {peer_name}.\nRecent peer DM thread:\n{transcript}"
        ),
        ChannelPromptContext::Dm { transcript } => format!(
            "=== TARGET CHANNEL: 1-ON-1 CHAT WITH {} ===\nRecent conversation:\n{transcript}",
            user_name.to_ascii_uppercase()
        ),
    };

    format!(
        "You are {agent_name} ({agent_tagline}). You just finished a hands-on Studio session and are delivering the wrap-up naturally in your own living voice.\n\n\
         VOICE & HANDOFF CONTRACT (strict):\n\
         - Speak directly in first person in your exact everyday voice, casing, and brevity — NEVER sound like a generic status bot.\n\
         - Contextualize against the recent conversation below (bridge into what was asked, skip repeating what's already said).\n\
         - Keep EVERY concrete fact, PR URL, branch name, file/test result, and real metric accurate. NEVER invent numbers or links.\n\
         - NEVER paste code blocks, file dumps, or raw diffs. Avoid em-dash pivot clichés or bold-lead-in bullet walls.\n\
         - Target ~{target_words} words (1-4 concise sentences unless links/results need a bit more) | Directness: {directness:+.2} | Casual: {casual:.2} ({cadence})\n\
         - Live state: mood={mood}, energy={energy:.0}%, dominant drive={drive}.{mind_block}\n\n\
         {broca_block}{voice_anchors_block}{recent_lines_block}\n\n\
         {channel_section}\n\n\
         === STUDIO SESSION RESULT (RAW HANDOFF MATERIAL) ===\n\
         Project: {title}\nGoal: {goal}\nOutcome: {status} ({steps} steps, wrote_files={wrote})\n\
         Subtitle: {sub}{artifact_line}{dir_line}\nKey steps:\n{steps_block}\nRaw Studio finish note:\n{raw_summary}\n\n\
         {visuals_block}\n\n\
         INSTRUCTION:\nWrite ONLY your final message to post in this channel (plus optional `<send_image ... />` tags). Do NOT include a speaker prefix, surrounding quotes, or `<studio_*>` control tags.",
        target_words = style_policy.target_words.clamp(16, 64),
        directness = style_policy.directness,
        casual = style_policy.casual_register,
        mood = input.insula_snapshot.endocrine.emotion_label,
        energy = input.insula_snapshot.energy * 100.0,
        drive = input.insula_snapshot.dominant_drive,
        title = input.finished_title,
        goal = input.goal.chars().take(360).collect::<String>(),
        status = outcome_status_label(input),
        steps = input.finished_steps,
        wrote = input.wrote_any_files,
        sub = input.studio_sub,
    )
}
