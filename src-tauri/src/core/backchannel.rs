use std::fs;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use chrono::Utc;
use serde::{Deserialize, Serialize};
use tokio::sync::broadcast;

use crate::config::{load_agent_registry, AgentProfile};

const MAX_BACKCHANNEL_MESSAGES: usize = 200;

static BACKCHANNEL_TX: OnceLock<broadcast::Sender<BackchannelMessage>> = OnceLock::new();

pub fn backchannel_bus() -> &'static broadcast::Sender<BackchannelMessage> {
    BACKCHANNEL_TX.get_or_init(|| {
        let (tx, _) = broadcast::channel(64);
        tx
    })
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
    let mut state = load_backchannel(root_data_dir);
    let id = state.next_id.max(1);
    state.next_id = id + 1;
    let msg = BackchannelMessage {
        id,
        sender_id: sender_id.to_string(),
        sender_name: sender_name.to_string(),
        sender_accent: sender_accent.to_string(),
        sender_avatar_url,
        content: clean.chars().take(1200).collect(),
        reply_to,
        timestamp: Utc::now().to_rfc3339(),
    };
    state.messages.push(msg.clone());
    if state.messages.len() > MAX_BACKCHANNEL_MESSAGES {
        let drop_n = state.messages.len() - MAX_BACKCHANNEL_MESSAGES;
        state.messages.drain(0..drop_n);
    }
    save_backchannel(root_data_dir, &state)?;
    let _ = backchannel_bus().send(msg.clone());
    Ok(msg)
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
        "- To message the other agents in the Backchannel at any time, include `<backchannel>your message</backchannel>` in your response (only when you genuinely have something to share, ask, or coordinate)."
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
            "Mote",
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
        let _ = fs::remove_dir_all(dir);
    }
}
