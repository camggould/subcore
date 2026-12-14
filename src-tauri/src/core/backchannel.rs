use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock, RwLock};

use chrono::Utc;
use serde::{Deserialize, Serialize};
use tokio::sync::broadcast;

use crate::config::{load_agent_registry, AgentProfile};

const MAX_BACKCHANNEL_MESSAGES: usize = 200;
const MAX_ACTIVITY_STEPS: usize = 4;
const ACTIVITY_STALE_MS: i64 = 5 * 60 * 1000;
pub const AUTONOMOUS_POST_COOLDOWN_MINS: i64 = 45;
pub const AUTONOMOUS_QUIET_DECLINE_COOLDOWN_MINS: i64 = 10;

/// Compute the next eligible UTC timestamp for an agent's autonomous Backchannel impulse.
/// Actual posts keep a calm 45m cooldown, while `QUIET` declines use a brief 10m cooldown
/// so internal energy (not an overlong decline lockout) governs cadence.
pub fn autonomous_impulse_cooldown_until(
    now: chrono::DateTime<Utc>,
    posted: bool,
) -> chrono::DateTime<Utc> {
    let mins = if posted {
        AUTONOMOUS_POST_COOLDOWN_MINS
    } else {
        AUTONOMOUS_QUIET_DECLINE_COOLDOWN_MINS
    };
    now + chrono::Duration::minutes(mins)
}

/// Score an unaddressed OpenRoom candidate using 0-token topical relevance, recent thread
/// continuity, and live internal energy so charged agents naturally surface ahead of tired peers.
pub fn score_open_room_candidate(
    topical_relevance: f32,
    is_recent_speaker: bool,
    internal_energy: f32,
) -> f32 {
    let continuity_bonus = if is_recent_speaker { 0.15 } else { 0.0 };
    let energy_bias = internal_energy.clamp(0.0, 1.0) * 0.15;
    topical_relevance + continuity_bonus + energy_bias
}

/// Consultation queue depth for OpenRoom triggers. Actual replies remain bounded by
/// `max_responders` (1 for agent messages, 2 for human messages), while keeping fallback
/// peers queued so a single `QUIET` decline does not drop other sibling agents.
pub fn open_room_consult_cap(is_user_sender: bool, candidate_count: usize) -> usize {
    let max_consults = if is_user_sender { 4 } else { 3 };
    candidate_count.min(max_consults)
}

static BACKCHANNEL_TX: OnceLock<broadcast::Sender<BackchannelMessage>> = OnceLock::new();
static PEER_DM_TX: OnceLock<broadcast::Sender<PeerDmEvent>> = OnceLock::new();
static BACKCHANNEL_IO_LOCK: OnceLock<Mutex<()>> = OnceLock::new();
static NEXT_ACTIVITY_RUN_ID: AtomicU64 = AtomicU64::new(1);
static BACKCHANNEL_LIVE_ACTIVITY: OnceLock<RwLock<HashMap<String, Vec<LiveActivityEntry>>>> =
    OnceLock::new();

#[derive(Debug, Clone)]
struct LiveActivityEntry {
    run_id: u64,
    activity: BackchannelAgentActivity,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct BackchannelAgentActivity {
    pub agent_id: String,
    pub name: String,
    pub accent: String,
    #[serde(default)]
    pub avatar_url: Option<String>,
    pub kind: String,
    pub label: String,
    #[serde(default)]
    pub steps: Vec<String>,
    pub started_at_ms: i64,
    pub updated_at_ms: i64,
}

fn live_activity_map() -> &'static RwLock<HashMap<String, Vec<LiveActivityEntry>>> {
    BACKCHANNEL_LIVE_ACTIVITY.get_or_init(|| RwLock::new(HashMap::new()))
}

fn backchannel_io_lock() -> &'static Mutex<()> {
    BACKCHANNEL_IO_LOCK.get_or_init(|| Mutex::new(()))
}

pub struct BackchannelActivityGuard {
    agent_id: String,
    run_id: u64,
}

impl BackchannelActivityGuard {
    pub fn run_id(&self) -> u64 {
        self.run_id
    }
}

impl Drop for BackchannelActivityGuard {
    fn drop(&mut self) {
        clear_backchannel_agent_active_for_run(&self.agent_id, self.run_id);
    }
}

pub fn start_backchannel_agent_activity(
    agent_id: impl Into<String>,
    name: impl Into<String>,
    accent: impl Into<String>,
    avatar_url: Option<String>,
) -> BackchannelActivityGuard {
    let id = agent_id.into();
    let run_id = NEXT_ACTIVITY_RUN_ID.fetch_add(1, Ordering::Relaxed);
    let now_ms = Utc::now().timestamp_millis();
    if let Ok(mut map) = live_activity_map().write() {
        map.entry(id.clone()).or_default().push(LiveActivityEntry {
            run_id,
            activity: BackchannelAgentActivity {
                agent_id: id.clone(),
                name: name.into(),
                accent: accent.into(),
                avatar_url,
                kind: "thinking".to_string(),
                label: "Thinking…".to_string(),
                steps: Vec::new(),
                started_at_ms: now_ms,
                updated_at_ms: now_ms,
            },
        });
    }
    BackchannelActivityGuard {
        agent_id: id,
        run_id,
    }
}

fn apply_activity_progress(entry: &mut BackchannelAgentActivity, kind: &str, trimmed: &str) {
    entry.kind = kind.to_string();
    entry.label = trimmed.to_string();
    entry.updated_at_ms = Utc::now().timestamp_millis();
    if kind == "tool" && entry.steps.last().map(|s| s.as_str()) != Some(trimmed) {
        entry.steps.push(trimmed.to_string());
        if entry.steps.len() > MAX_ACTIVITY_STEPS {
            let excess = entry.steps.len() - MAX_ACTIVITY_STEPS;
            entry.steps.drain(0..excess);
        }
    }
}

pub fn update_backchannel_agent_progress(agent_id: &str, kind: &str, label: &str) {
    let trimmed = label.trim();
    if trimmed.is_empty() || kind == "done" {
        return;
    }
    if let Ok(mut map) = live_activity_map().write() {
        if let Some(entry) = map.get_mut(agent_id).and_then(|runs| runs.last_mut()) {
            apply_activity_progress(&mut entry.activity, kind, trimmed);
        }
    }
}

pub fn update_backchannel_agent_progress_for_run(
    agent_id: &str,
    run_id: u64,
    kind: &str,
    label: &str,
) {
    let trimmed = label.trim();
    if trimmed.is_empty() || kind == "done" {
        return;
    }
    if let Ok(mut map) = live_activity_map().write() {
        if let Some(runs) = map.get_mut(agent_id) {
            if let Some(entry) = runs.iter_mut().find(|e| e.run_id == run_id) {
                apply_activity_progress(&mut entry.activity, kind, trimmed);
            }
        }
    }
}

pub fn clear_backchannel_agent_active(agent_id: &str) {
    if let Ok(mut map) = live_activity_map().write() {
        map.remove(agent_id);
    }
}

fn clear_backchannel_agent_active_for_run(agent_id: &str, run_id: u64) {
    if let Ok(mut map) = live_activity_map().write() {
        let remove_key = if let Some(runs) = map.get_mut(agent_id) {
            runs.retain(|e| e.run_id != run_id);
            runs.is_empty()
        } else {
            false
        };
        if remove_key {
            map.remove(agent_id);
        }
    }
}

pub fn snapshot_backchannel_activity() -> Vec<BackchannelAgentActivity> {
    let now_ms = Utc::now().timestamp_millis();
    let mut items = Vec::new();
    if let Ok(mut map) = live_activity_map().write() {
        map.retain(|_, runs| {
            runs.retain(|e| now_ms.saturating_sub(e.activity.updated_at_ms) <= ACTIVITY_STALE_MS);
            !runs.is_empty()
        });
        for runs in map.values() {
            if let Some(latest) = runs.last() {
                items.push(latest.activity.clone());
            }
        }
    }
    items.sort_by(|a, b| {
        a.started_at_ms
            .cmp(&b.started_at_ms)
            .then_with(|| a.agent_id.cmp(&b.agent_id))
    });
    items
}

pub fn backchannel_bus() -> &'static broadcast::Sender<BackchannelMessage> {
    BACKCHANNEL_TX.get_or_init(|| {
        let (tx, _) = broadcast::channel(64);
        tx
    })
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PeerDmEvent {
    pub from_id: String,
    pub from_name: String,
    pub from_accent: String,
    #[serde(default)]
    pub from_avatar_url: Option<String>,
    /// Target agent name or ID as specified in `<dm to="...">` or API payload.
    pub to_query: String,
    pub content: String,
    /// Anti-loop hop counter: 0 = initial DM, 1 = reply, 2 = follow-up (hard stop at >= 3).
    #[serde(default)]
    pub hop: u8,
}

pub fn peer_dm_bus() -> &'static broadcast::Sender<PeerDmEvent> {
    PEER_DM_TX.get_or_init(|| {
        let (tx, _) = broadcast::channel(64);
        tx
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BackchannelAddressMode {
    /// Someone explicitly mentioned or addressed this agent by name.
    Addressed,
    /// Open room message with no specific agent addressed.
    OpenRoom,
    /// Another agent was addressed directly; stay QUIET unless uniquely relevant.
    Bystander,
    /// Autonomous impulse (or manual Spark) where the agent initiates a room message.
    AutonomousImpulse,
}

/// Detect which candidate agents (`(agent_id, display_name)`) are explicitly mentioned or addressed
/// by name in `text`, using word-boundary matching so short names never false-trigger inside words.
pub fn detect_addressed_agent_ids(text: &str, candidates: &[(String, String)]) -> Vec<String> {
    let lower = text.to_ascii_lowercase();
    let bytes = lower.as_bytes();
    let has_word = |needle: &str| -> bool {
        if needle.is_empty() {
            return false;
        }
        let n_bytes = needle.as_bytes();
        let mut start = 0usize;
        while let Some(pos) = lower[start..].find(needle) {
            let abs = start + pos;
            let before_ok = abs == 0
                || !(bytes[abs - 1].is_ascii_alphanumeric()
                    || bytes[abs - 1] == b'_'
                    || bytes[abs - 1] == b'@');
            let end = abs + n_bytes.len();
            let after_ok = end >= bytes.len()
                || !(bytes[end].is_ascii_alphanumeric() || bytes[end] == b'_');
            if before_ok && after_ok {
                return true;
            }
            start = abs + 1;
        }
        false
    };

    let has_at_mention = |needle: &str| -> bool {
        if needle.is_empty() {
            return false;
        }
        let at_needle = format!("@{needle}");
        let n_bytes = at_needle.as_bytes();
        let mut start = 0usize;
        while let Some(pos) = lower[start..].find(&at_needle) {
            let abs = start + pos;
            let before_ok = abs == 0
                || !(bytes[abs - 1].is_ascii_alphanumeric() || bytes[abs - 1] == b'_');
            let end = abs + n_bytes.len();
            let after_ok = end >= bytes.len()
                || !(bytes[end].is_ascii_alphanumeric() || bytes[end] == b'_');
            if before_ok && after_ok {
                return true;
            }
            start = abs + 1;
        }
        false
    };

    let mut out = Vec::new();
    for (id, name) in candidates {
        let id_low = id.trim().to_ascii_lowercase();
        let name_low = name.trim().to_ascii_lowercase();
        let matched = (!name_low.is_empty() && (has_at_mention(&name_low) || has_word(&name_low)))
            || (!id_low.is_empty() && has_at_mention(&id_low));
        if matched && !out.contains(id) {
            out.push(id.clone());
        }
    }
    out
}

/// Resolve the target agent ID when a message explicitly replies to a prior Backchannel message.
/// Returns `None` if `reply_to` is absent, points to a missing message, points to `"user"`, or
/// points back to the same `sender_id`.
pub fn resolve_reply_target_agent_id(
    messages: &[BackchannelMessage],
    reply_to: Option<u64>,
    sender_id: &str,
) -> Option<String> {
    let parent_id = reply_to?;
    let parent = messages.iter().find(|m| m.id == parent_id)?;
    if parent.sender_id == "user" || parent.sender_id == sender_id {
        return None;
    }
    Some(parent.sender_id.clone())
}

/// Format a dedicated-chat message carrying rich peer DM metadata so the UI renders a crisp
/// direct-message presence card with avatar, accent, direction, and jump link.
pub fn format_peer_dm_chat_content(
    direction: &str,
    peer_id: &str,
    peer_name: &str,
    peer_accent: &str,
    peer_avatar_url: Option<&str>,
    content: &str,
) -> String {
    let meta = serde_json::json!({
        "direction": direction,
        "peer_id": peer_id,
        "peer_name": peer_name,
        "peer_accent": peer_accent,
        "peer_avatar_url": peer_avatar_url,
    });
    format!("[[peer_dm:{meta}]]\n{}", content.trim())
}

/// Extract `<dm to="Name">message</dm>` and `<dm_user>message</dm_user>` tags from an agent reply
/// so agents can message sibling agents OR the human user directly in their dedicated 1-on-1 chats.
pub fn extract_dm_tags(reply: &str) -> (String, Vec<(String, String)>) {
    let mut current = reply.to_string();
    let mut extracted = Vec::new();
    for _ in 0..4 {
        let lower = current.to_ascii_lowercase();
        if let Some(start) = lower.find("<dm_user>") {
            let open_end = start + "<dm_user>".len();
            let lower_after = current[open_end..].to_ascii_lowercase();
            let Some(rel_close) = lower_after.find("</dm_user>") else {
                break;
            };
            let body = current[open_end..open_end + rel_close].trim().to_string();
            let after = open_end + rel_close + "</dm_user>".len();
            current = format!(
                "{} {}",
                current[..start].trim_end(),
                current[after..].trim_start()
            )
            .trim()
            .to_string();
            if !body.is_empty() {
                extracted.push(("user".to_string(), body));
            }
            continue;
        }
        let Some(start) = lower.find("<dm ") else {
            break;
        };
        let Some(rel_open_end) = current[start..].find('>') else {
            break;
        };
        let open_end = start + rel_open_end + 1;
        let open_tag = &current[start..open_end];
        let lower_after = current[open_end..].to_ascii_lowercase();
        let Some(rel_close) = lower_after.find("</dm>") else {
            break;
        };
        let body = current[open_end..open_end + rel_close].trim().to_string();
        let after = open_end + rel_close + "</dm>".len();

        // Parse `to="..."` or `to='...'` attribute
        let target = extract_tag_attr(open_tag, "to").unwrap_or_default();
        current = format!(
            "{} {}",
            current[..start].trim_end(),
            current[after..].trim_start()
        )
        .trim()
        .to_string();
        if !target.is_empty() && !body.is_empty() {
            extracted.push((target, body));
        }
    }
    (current, extracted)
}

fn extract_tag_attr(tag: &str, attr: &str) -> Option<String> {
    let lower = tag.to_ascii_lowercase();
    for quote in ['"', '\''] {
        let needle = format!("{attr}={quote}");
        if let Some(pos) = lower.find(&needle) {
            let val_start = pos + needle.len();
            if let Some(rel_end) = tag[val_start..].find(quote) {
                let val = tag[val_start..val_start + rel_end].trim();
                if !val.is_empty() {
                    return Some(val.to_string());
                }
            }
        }
    }
    None
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct BackchannelMessage {
    pub id: u64,
    pub sender_id: String,
    pub sender_name: String,
    pub sender_accent: String,
    #[serde(default)]
    pub sender_avatar_url: Option<String>,
    pub content: String,
    #[serde(default)]
    pub reply_to: Option<u64>,
    #[serde(default)]
    pub reply_preview: Option<crate::schemas::ReplyPreview>,
    #[serde(default)]
    pub reactions: Vec<crate::schemas::MessageReaction>,
    pub timestamp: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct BackchannelState {
    pub next_id: u64,
    pub auto_reply: bool,
    pub messages: Vec<BackchannelMessage>,
}

impl Default for BackchannelState {
    fn default() -> Self {
        Self {
            next_id: 1,
            auto_reply: true,
            messages: Vec::new(),
        }
    }
}

/// Resolve the shared host root data directory (`./data`) from any agent's `config_path`,
/// whether primary (`./data/subcore.config.json`) or nested (`./data/agents/<id>/subcore.config.json`).
pub fn resolve_root_data_dir(config_path: &Path) -> PathBuf {
    let parent = config_path
        .parent()
        .map(PathBuf::from)
        .unwrap_or_else(crate::config::default_data_dir);
    if let Some(grand) = parent.parent() {
        if grand.file_name().and_then(|s| s.to_str()) == Some("agents") {
            if let Some(root) = grand.parent() {
                return root.to_path_buf();
            }
        }
    }
    parent
}

pub fn backchannel_path(root_data_dir: &Path) -> PathBuf {
    root_data_dir.join("backchannel.json")
}

pub fn load_backchannel(root_data_dir: &Path) -> BackchannelState {
    let path = backchannel_path(root_data_dir);
    fs::read_to_string(&path)
        .ok()
        .and_then(|raw| serde_json::from_str::<BackchannelState>(&raw).ok())
        .unwrap_or_default()
}

pub fn save_backchannel(root_data_dir: &Path, state: &BackchannelState) -> Result<(), String> {
    fs::create_dir_all(root_data_dir)
        .map_err(|e| format!("failed to create backchannel dir: {e}"))?;
    let path = backchannel_path(root_data_dir);
    let json = serde_json::to_string_pretty(state)
        .map_err(|e| format!("failed to serialize backchannel: {e}"))?;
    fs::write(&path, json).map_err(|e| format!("failed to write {}: {e}", path.display()))
}

pub fn append_backchannel_message(
    root_data_dir: &Path,
    sender_id: &str,
    sender_name: &str,
    sender_accent: &str,
    sender_avatar_url: Option<String>,
    content: &str,
    reply_to: Option<u64>,
) -> Result<BackchannelMessage, String> {
    let clean = content.trim();
    if clean.is_empty() {
        return Err("Message content cannot be empty.".to_string());
    }
    let msg = {
        let _io_guard = backchannel_io_lock()
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let mut state = load_backchannel(root_data_dir);
        let reply_preview = reply_to.and_then(|rid| {
            state.messages.iter().find(|m| m.id == rid).map(|target| {
                let cleaned = target
                    .content
                    .replace('\n', " ")
                    .trim()
                    .chars()
                    .take(110)
                    .collect::<String>();
                crate::schemas::ReplyPreview {
                    id: target.id as i64,
                    sender: target.sender_name.clone(),
                    snippet: if cleaned.is_empty() {
                        "Image".to_string()
                    } else {
                        cleaned
                    },
                }
            })
        });
        let id = state.next_id.max(1);
        state.next_id = id + 1;
        let msg = BackchannelMessage {
            id,
            sender_id: sender_id.to_string(),
            sender_name: sender_name.to_string(),
            sender_accent: sender_accent.to_string(),
            sender_avatar_url,
            content: clean.chars().take(2400).collect(),
            reply_to,
            reply_preview,
            reactions: Vec::new(),
            timestamp: Utc::now().to_rfc3339(),
        };
        state.messages.push(msg.clone());
        if state.messages.len() > MAX_BACKCHANNEL_MESSAGES {
            let drop_n = state.messages.len() - MAX_BACKCHANNEL_MESSAGES;
            state.messages.drain(0..drop_n);
        }
        save_backchannel(root_data_dir, &state)?;
        msg
    };
    let _ = backchannel_bus().send(msg.clone());
    Ok(msg)
}

/// Toggle an emoji reaction on a Backchannel message (like iMessage Tapbacks).
pub fn toggle_backchannel_reaction(
    root_data_dir: &Path,
    msg_id: u64,
    emoji: &str,
    actor: &str,
) -> Result<Vec<crate::schemas::MessageReaction>, String> {
    let clean_emoji = emoji.trim();
    if clean_emoji.is_empty() || clean_emoji.chars().count() > 8 {
        return Err("Invalid reaction emoji.".to_string());
    }
    let clean_actor = actor.trim();
    if clean_actor.is_empty() {
        return Err("Invalid reaction actor.".to_string());
    }
    let _io_guard = backchannel_io_lock()
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let mut state = load_backchannel(root_data_dir);
    let Some(msg) = state.messages.iter_mut().find(|m| m.id == msg_id) else {
        return Err(format!("Backchannel message #{msg_id} not found."));
    };
    if let Some(pos) = msg.reactions.iter().position(|r| r.emoji == clean_emoji) {
        if let Some(apos) = msg.reactions[pos].by.iter().position(|a| a == clean_actor) {
            msg.reactions[pos].by.remove(apos);
            if msg.reactions[pos].by.is_empty() {
                msg.reactions.remove(pos);
            }
        } else {
            msg.reactions[pos].by.push(clean_actor.to_string());
        }
    } else {
        msg.reactions.push(crate::schemas::MessageReaction {
            emoji: clean_emoji.to_string(),
            by: vec![clean_actor.to_string()],
        });
    }
    let out = msg.reactions.clone();
    save_backchannel(root_data_dir, &state)?;
    Ok(out)
}

/// Extract `<backchannel>...</backchannel>` tags from an agent reply so the agent can drop
/// thoughts or questions to sibling agents seamlessly during chat or studio work.
pub fn extract_backchannel_tags(reply: &str) -> (String, Vec<String>) {
    let mut current = reply.to_string();
    let mut extracted = Vec::new();
    for _ in 0..3 {
        let Some(start) = current.find("<backchannel>") else {
            break;
        };
        let body_start = start + "<backchannel>".len();
        let Some(rel_end) = current[body_start..].find("</backchannel>") else {
            break;
        };
        let body = current[body_start..body_start + rel_end].trim().to_string();
        let after = body_start + rel_end + "</backchannel>".len();
        current = format!(
            "{} {}",
            current[..start].trim_end(),
            current[after..].trim_start()
        )
        .trim()
        .to_string();
        if !body.is_empty() {
            extracted.push(body);
        }
    }
    (current, extracted)
}

/// Build a concise prompt context block telling an agent about the other agents in the house
/// and the latest Backchannel messages so it can cross-communicate naturally.
pub fn format_backchannel_prompt_block(
    root_data_dir: &Path,
    self_agent_id: &str,
    self_name: &str,
) -> Option<String> {
    let reg = load_agent_registry(root_data_dir, self_name, None);
    let peers: Vec<&AgentProfile> = reg
        .agents
        .iter()
        .filter(|a| a.id != self_agent_id)
        .collect();
    let state = load_backchannel(root_data_dir);
    let recent: Vec<&BackchannelMessage> = state.messages.iter().rev().take(6).collect();

    if peers.is_empty() && recent.is_empty() {
        return None;
    }

    let mut lines = Vec::new();
    lines.push("SHARED AGENT BACKCHANNEL (group chat visible to the human and all agents):".to_string());
    if !peers.is_empty() {
        let peer_desc: Vec<String> = peers
            .iter()
            .map(|p| match p.tagline.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                Some(t) => format!("{} ({t})", p.name),
                None => p.name.clone(),
            })
            .collect();
        lines.push(format!("- Other agents here: {}", peer_desc.join(", ")));
    }
    if !recent.is_empty() {
        lines.push("- Recent backchannel messages:".to_string());
        for m in recent.into_iter().rev() {
            let preview: String = m.content.chars().take(180).collect();
            lines.push(format!("  [{}] {}", m.sender_name, preview));
        }
    }
    lines.push(
        "- To drop a message into the shared Backchannel group room (visible to everyone), include `<backchannel>your message</backchannel>`.\n\
         - To message one specific peer agent directly inside their dedicated chat (1-on-1 DM), include `<dm to=\"AgentName\">your message</dm>`. Use either only when genuinely warranted."
            .to_string(),
    );
    Some(lines.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn extracts_backchannel_tags_cleanly() {
        let raw = "Sure, I'll check in with Atlas.\n<backchannel>@Atlas did the reservoir benchmark hold on seed 42?</backchannel>";
        let (clean, msgs) = extract_backchannel_tags(raw);
        assert_eq!(clean, "Sure, I'll check in with Atlas.");
        assert_eq!(
            msgs,
            vec!["@Atlas did the reservoir benchmark hold on seed 42?".to_string()]
        );
    }

    #[test]
    fn resolves_root_dir_for_primary_and_secondary_agents() {
        let primary = PathBuf::from("/tmp/subcore/data/subcore.config.json");
        let nested = PathBuf::from("/tmp/subcore/data/agents/atlas/subcore.config.json");
        assert_eq!(resolve_root_data_dir(&primary), PathBuf::from("/tmp/subcore/data"));
        assert_eq!(resolve_root_data_dir(&nested), PathBuf::from("/tmp/subcore/data"));
    }

    #[test]
    fn appends_and_persists_backchannel_messages() {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("subcore_bc_{nanos}"));
        let m1 = append_backchannel_message(
            &dir,
            "primary",
            "Nova",
            "#38bdf8",
            None,
            "hey anyone looking at memory decay?",
            None,
        )
        .expect("append m1");
        let m2 = append_backchannel_message(
            &dir,
            "atlas",
            "Atlas",
            "#a78bfa",
            None,
            "yeah running sweeps now",
            Some(m1.id),
        )
        .expect("append m2");
        assert_eq!(m1.id, 1);
        assert_eq!(m2.id, 2);
        let loaded = load_backchannel(&dir);
        assert_eq!(loaded.messages.len(), 2);
        assert_eq!(loaded.messages[1].reply_to, Some(1));
        let preview = loaded.messages[1].reply_preview.as_ref().expect("reply preview populated");
        assert_eq!(preview.sender, "Nova");
        assert!(preview.snippet.contains("memory decay"));

        // Reactions toggle on and off cleanly
        let r1 = toggle_backchannel_reaction(&dir, m1.id, "🔥", "Atlas").expect("add react");
        assert_eq!(r1.len(), 1);
        assert_eq!(r1[0].emoji, "🔥");
        assert_eq!(r1[0].by, vec!["Atlas"]);
        let r2 = toggle_backchannel_reaction(&dir, m1.id, "🔥", "Atlas").expect("remove react");
        assert!(r2.is_empty());
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn extracts_dm_tags_and_respects_word_boundary_addressing() {
        let raw = "Sure thing.\n<dm to=\"Cairn\">can you run bench on the shared lab?</dm>\n<dm_user>sending the link here</dm_user>";
        let (clean, dms) = extract_dm_tags(raw);
        assert_eq!(clean, "Sure thing.");
        assert_eq!(
            dms,
            vec![
                ("user".to_string(), "sending the link here".to_string()),
                ("Cairn".to_string(), "can you run bench on the shared lab?".to_string()),
            ]
        );

        let candidates = vec![
            ("primary".to_string(), "Nova".to_string()),
            ("inca".to_string(), "Cairn".to_string()),
        ];
        // "renovate" must NOT false-match "Nova"
        assert!(detect_addressed_agent_ids("check the renovate logs", &candidates).is_empty());
        assert_eq!(
            detect_addressed_agent_ids("Cairn can you check the logs?", &candidates),
            vec!["inca".to_string()]
        );
        assert_eq!(
            detect_addressed_agent_ids("@Nova and @Cairn sync up", &candidates),
            vec!["primary".to_string(), "inca".to_string()]
        );

        let formatted = format_peer_dm_chat_content(
            "in",
            "inca",
            "Cairn",
            "#34d399",
            Some("/gallery/avatar-1.svg"),
            "looks clean",
        );
        assert!(formatted.starts_with("[[peer_dm:{"));
        assert!(formatted.ends_with("looks clean"));
    }

    #[test]
    fn at_mention_respects_boundaries_and_reply_target_routes_to_agent() {
        let candidates = vec![
            ("al".to_string(), "Al".to_string()),
            ("alex".to_string(), "Alex".to_string()),
        ];
        // "@Alex" and "@alex" must not false-match "@Al" / "@al"
        assert_eq!(
            detect_addressed_agent_ids("@Alex check this", &candidates),
            vec!["alex".to_string()]
        );
        assert_eq!(
            detect_addressed_agent_ids("email foo@al.example.com", &candidates),
            Vec::<String>::new()
        );
        assert_eq!(
            detect_addressed_agent_ids("ping @al, thanks", &candidates),
            vec!["al".to_string()]
        );

        let msgs = vec![
            BackchannelMessage {
                id: 10,
                sender_id: "alex".to_string(),
                sender_name: "Alex".to_string(),
                sender_accent: "#38bdf8".to_string(),
                sender_avatar_url: None,
                content: "pushed a patch".to_string(),
                reply_to: None,
                reply_preview: None,
                reactions: vec![],
                timestamp: "2026-01-01T00:00:00Z".to_string(),
            },
            BackchannelMessage {
                id: 11,
                sender_id: "user".to_string(),
                sender_name: "Human".to_string(),
                sender_accent: "#e4e4e7".to_string(),
                sender_avatar_url: None,
                content: "nice".to_string(),
                reply_to: None,
                reply_preview: None,
                reactions: vec![],
                timestamp: "2026-01-01T00:01:00Z".to_string(),
            },
        ];
        assert_eq!(
            resolve_reply_target_agent_id(&msgs, Some(10), "user"),
            Some("alex".to_string())
        );
        // Self-reply or reply to user should not route to an agent
        assert_eq!(resolve_reply_target_agent_id(&msgs, Some(10), "alex"), None);
        assert_eq!(resolve_reply_target_agent_id(&msgs, Some(11), "user"), None);
        assert_eq!(resolve_reply_target_agent_id(&msgs, Some(99), "user"), None);
    }

    #[test]
    fn live_activity_keys_concurrent_agents_independently_and_cleans_up_on_drop() {
        let guard_a = start_backchannel_agent_activity("agent-a", "Alpha", "#38bdf8", None);
        let guard_b = start_backchannel_agent_activity("agent-b", "Beta", "#f472b6", None);

        update_backchannel_agent_progress("agent-a", "tool", "Reading 06-backchannel.js");
        update_backchannel_agent_progress("agent-b", "thinking", "Drafting reply…");

        let snap = snapshot_backchannel_activity();
        let a = snap.iter().find(|e| e.agent_id == "agent-a").expect("agent-a active");
        let b = snap.iter().find(|e| e.agent_id == "agent-b").expect("agent-b active");
        assert_eq!(a.label, "Reading 06-backchannel.js");
        assert_eq!(a.steps, vec!["Reading 06-backchannel.js".to_string()]);
        assert_eq!(b.label, "Drafting reply…");
        assert!(b.steps.is_empty());

        drop(guard_a);
        let snap_after_a = snapshot_backchannel_activity();
        assert!(snap_after_a.iter().all(|e| e.agent_id != "agent-a"));
        assert!(snap_after_a.iter().any(|e| e.agent_id == "agent-b"));

        drop(guard_b);
        let snap_after_b = snapshot_backchannel_activity();
        assert!(snap_after_b.iter().all(|e| e.agent_id != "agent-b"));
    }

    #[test]
    fn live_activity_guard_drop_does_not_clobber_newer_run_for_same_agent() {
        let guard_1 = start_backchannel_agent_activity("agent-overlap", "Alpha", "#38bdf8", None);
        let run_1 = guard_1.run_id();
        let guard_2 = start_backchannel_agent_activity("agent-overlap", "Alpha", "#38bdf8", None);
        let run_2 = guard_2.run_id();
        assert_ne!(run_1, run_2);

        update_backchannel_agent_progress_for_run(
            "agent-overlap",
            run_2,
            "tool",
            "Checking peer_chat.rs",
        );
        // Stale run_1 progress must not overwrite run_2
        update_backchannel_agent_progress_for_run("agent-overlap", run_1, "thinking", "Stale…");

        drop(guard_1);
        let snap = snapshot_backchannel_activity();
        let entry = snap
            .iter()
            .find(|e| e.agent_id == "agent-overlap")
            .expect("newer run should stay active after older guard drops");
        assert_eq!(entry.label, "Checking peer_chat.rs");

        drop(guard_2);
        let snap_after = snapshot_backchannel_activity();
        assert!(snap_after.iter().all(|e| e.agent_id != "agent-overlap"));
    }

    #[test]
    fn live_activity_newer_run_finishing_first_preserves_older_active_run() {
        let guard_1 = start_backchannel_agent_activity("agent-nested", "Alpha", "#38bdf8", None);
        let run_1 = guard_1.run_id();
        update_backchannel_agent_progress_for_run("agent-nested", run_1, "tool", "Auditing hub.rs");

        let guard_2 = start_backchannel_agent_activity("agent-nested", "Alpha", "#38bdf8", None);
        let run_2 = guard_2.run_id();
        update_backchannel_agent_progress_for_run("agent-nested", run_2, "thinking", "Wrapping handoff…");

        // Newer run finishes first; older run must stay active and still accept progress updates
        drop(guard_2);
        let snap_mid = snapshot_backchannel_activity();
        let entry = snap_mid
            .iter()
            .find(|e| e.agent_id == "agent-nested")
            .expect("older run must remain active after newer guard drops");
        assert_eq!(entry.label, "Auditing hub.rs");

        update_backchannel_agent_progress_for_run("agent-nested", run_1, "thinking", "Polishing reply…");
        let snap_updated = snapshot_backchannel_activity();
        let entry_updated = snap_updated
            .iter()
            .find(|e| e.agent_id == "agent-nested")
            .expect("older run should keep accepting progress");
        assert_eq!(entry_updated.label, "Polishing reply…");

        drop(guard_1);
        let snap_end = snapshot_backchannel_activity();
        assert!(snap_end.iter().all(|e| e.agent_id != "agent-nested"));
    }

    #[test]
    fn clear_backchannel_agent_active_removes_all_runs_for_deleted_agent() {
        let _g1 = start_backchannel_agent_activity("agent-del", "Temp", "#38bdf8", None);
        let _g2 = start_backchannel_agent_activity("agent-del", "Temp", "#38bdf8", None);
        let _keep = start_backchannel_agent_activity("agent-keep", "Stay", "#34d399", None);

        clear_backchannel_agent_active("agent-del");
        let snap = snapshot_backchannel_activity();
        assert!(snap.iter().all(|e| e.agent_id != "agent-del"));
        assert!(snap.iter().any(|e| e.agent_id == "agent-keep"));
    }

    #[test]
    fn live_activity_tracks_three_concurrent_agents_independently() {
        let g1 = start_backchannel_agent_activity("multi-1", "Alpha", "#38bdf8", None);
        let g2 = start_backchannel_agent_activity("multi-2", "Beta", "#f472b6", None);
        let g3 = start_backchannel_agent_activity("multi-3", "Gamma", "#34d399", None);

        update_backchannel_agent_progress_for_run("multi-1", g1.run_id(), "tool", "Reading app.css");
        update_backchannel_agent_progress_for_run("multi-3", g3.run_id(), "tool", "Running tests");

        let snap = snapshot_backchannel_activity();
        let ids: Vec<&str> = snap
            .iter()
            .filter(|e| e.agent_id.starts_with("multi-"))
            .map(|e| e.agent_id.as_str())
            .collect();
        assert_eq!(ids, vec!["multi-1", "multi-2", "multi-3"]);

        drop(g2);
        let snap_mid = snapshot_backchannel_activity();
        let mid_ids: Vec<&str> = snap_mid
            .iter()
            .filter(|e| e.agent_id.starts_with("multi-"))
            .map(|e| e.agent_id.as_str())
            .collect();
        assert_eq!(mid_ids, vec!["multi-1", "multi-3"]);

        drop(g1);
        drop(g3);
        let snap_end = snapshot_backchannel_activity();
        assert!(snap_end.iter().all(|e| !e.agent_id.starts_with("multi-")));
    }

    #[test]
    fn autonomous_quiet_decline_uses_shorter_cooldown_than_post() {
        let now = Utc::now();
        let after_post = autonomous_impulse_cooldown_until(now, true);
        let after_quiet = autonomous_impulse_cooldown_until(now, false);
        assert_eq!((after_post - now).num_minutes(), AUTONOMOUS_POST_COOLDOWN_MINS);
        assert_eq!(
            (after_quiet - now).num_minutes(),
            AUTONOMOUS_QUIET_DECLINE_COOLDOWN_MINS
        );
        assert!(after_quiet < after_post);
    }

    #[test]
    fn open_room_retains_fallback_peers_and_prefers_higher_energy_on_ties() {
        // Agent-sent OpenRoom messages keep up to 3 peers in the fallback plan (not dropped to 1)
        assert_eq!(open_room_consult_cap(false, 1), 1);
        assert_eq!(open_room_consult_cap(false, 2), 2);
        assert_eq!(open_room_consult_cap(false, 3), 3);
        assert_eq!(open_room_consult_cap(false, 8), 3);
        // User-sent OpenRoom messages keep up to 4 peers in the fallback plan
        assert_eq!(open_room_consult_cap(true, 3), 3);
        assert_eq!(open_room_consult_cap(true, 6), 4);

        // Equal topical relevance breaks ties by internal energy; strong relevance still wins
        let tired = score_open_room_candidate(0.0, false, 0.20);
        let charged = score_open_room_candidate(0.0, false, 0.85);
        assert!(charged > tired);
        let topical_tired = score_open_room_candidate(0.55, false, 0.20);
        assert!(topical_tired > charged);
    }
}
