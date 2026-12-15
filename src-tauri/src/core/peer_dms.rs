use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard, OnceLock, RwLock};

use chrono::Utc;
use serde::{Deserialize, Serialize};

const MAX_PEER_DM_MESSAGES: usize = 200;
const ACTIVITY_STALE_MS: i64 = 5 * 60 * 1000;

static PEER_DM_IO_LOCK: OnceLock<Mutex<()>> = OnceLock::new();
static NEXT_ACTIVITY_RUN_ID: AtomicU64 = AtomicU64::new(1);
static PEER_DM_LIVE_ACTIVITY: OnceLock<RwLock<HashMap<(String, String), Vec<PeerDmLiveEntry>>>> = OnceLock::new();

fn lock_peer_dms() -> MutexGuard<'static, ()> {
    PEER_DM_IO_LOCK.get_or_init(|| Mutex::new(())).lock().unwrap_or_else(|e| e.into_inner())
}
fn live_activity_map() -> &'static RwLock<HashMap<(String, String), Vec<PeerDmLiveEntry>>> {
    PEER_DM_LIVE_ACTIVITY.get_or_init(|| RwLock::new(HashMap::new()))
}

#[derive(Debug, Clone)]
struct PeerDmLiveEntry { run_id: u64, activity: PeerDmActiveAgent }

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PeerDmActiveAgent {
    pub agent_id: String,
    pub name: String,
    pub accent: String,
    #[serde(default)] pub avatar_url: Option<String>,
    pub updated_at_ms: i64,
}

pub struct PeerDmActivityGuard { thread_id: String, agent_id: String, run_id: u64 }

impl Drop for PeerDmActivityGuard {
    fn drop(&mut self) {
        if let Ok(mut map) = live_activity_map().write() {
            let key = (self.thread_id.clone(), self.agent_id.clone());
            if let Some(entries) = map.get_mut(&key) {
                entries.retain(|e| e.run_id != self.run_id);
                if entries.is_empty() { map.remove(&key); }
            }
        }
    }
}

pub fn start_peer_dm_activity(
    thread_id: impl Into<String>, agent_id: impl Into<String>, name: impl Into<String>,
    accent: impl Into<String>, avatar_url: Option<String>,
) -> PeerDmActivityGuard {
    let (tid, aid) = (thread_id.into(), agent_id.into());
    let run_id = NEXT_ACTIVITY_RUN_ID.fetch_add(1, Ordering::Relaxed);
    let now_ms = Utc::now().timestamp_millis();
    if let Ok(mut map) = live_activity_map().write() {
        map.entry((tid.clone(), aid.clone())).or_default().push(PeerDmLiveEntry {
            run_id,
            activity: PeerDmActiveAgent {
                agent_id: aid.clone(), name: name.into(), accent: accent.into(),
                avatar_url, updated_at_ms: now_ms,
            },
        });
    }
    PeerDmActivityGuard { thread_id: tid, agent_id: aid, run_id }
}

pub fn clear_peer_dm_agent_active(agent_id: &str) {
    if let Ok(mut map) = live_activity_map().write() { map.retain(|(_, aid), _| aid != agent_id); }
}

pub fn snapshot_peer_dm_activity(thread_id: &str) -> Vec<PeerDmActiveAgent> {
    let now_ms = Utc::now().timestamp_millis();
    let mut items = Vec::new();
    if let Ok(mut map) = live_activity_map().write() {
        map.retain(|_, entries| {
            entries.retain(|e| now_ms - e.activity.updated_at_ms <= ACTIVITY_STALE_MS);
            !entries.is_empty()
        });
        for ((tid, _), entries) in map.iter() {
            if tid == thread_id {
                if let Some(latest) = entries.last() { items.push(latest.activity.clone()); }
            }
        }
    }
    items.sort_by(|a, b| a.agent_id.cmp(&b.agent_id));
    items
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PeerDmMessage {
    pub id: u64,
    pub thread_id: String,
    pub from_id: String,
    pub from_name: String,
    pub from_accent: String,
    #[serde(default)] pub from_avatar_url: Option<String>,
    pub to_id: String,
    pub to_name: String,
    pub content: String,
    #[serde(default)] pub hop: u8,
    pub timestamp: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PeerDmThreadMeta {
    pub id: String,
    pub agent_ids: [String; 2],
    pub created_at: String,
    pub updated_at: String,
    #[serde(default)] pub message_count: usize,
    #[serde(default)] pub last_message_id: Option<u64>,
    #[serde(default)] pub last_sender_id: Option<String>,
    #[serde(default)] pub last_sender_name: Option<String>,
    #[serde(default)] pub last_snippet: Option<String>,
    #[serde(default)] pub last_at: Option<String>,
    #[serde(default)] pub archived: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct PeerDmIndex { pub threads: Vec<PeerDmThreadMeta> }

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct PeerDmThreadLog { pub next_id: u64, pub messages: Vec<PeerDmMessage> }
impl Default for PeerDmThreadLog {
    fn default() -> Self { Self { next_id: 1, messages: Vec::new() } }
}

pub fn peer_dms_dir(root: &Path) -> PathBuf { root.join("peer_dms") }
pub fn peer_dms_index_path(root: &Path) -> PathBuf { peer_dms_dir(root).join("index.json") }

fn sanitize_part(raw: &str) -> String {
    let (mut out, mut prev_dash) = (String::new(), false);
    for ch in raw.trim().to_ascii_lowercase().chars() {
        if ch.is_ascii_alphanumeric() { out.push(ch); prev_dash = false; }
        else if !out.is_empty() && !prev_dash { out.push('-'); prev_dash = true; }
        if out.len() >= 48 { break; }
    }
    out.trim_matches('-').to_string()
}

/// Canonical order-independent pair ID for two distinct agents (`a__b` with `a < b`).
pub fn peer_thread_id(agent_a: &str, agent_b: &str) -> Result<(String, [String; 2]), String> {
    let (a, b) = (sanitize_part(agent_a), sanitize_part(agent_b));
    if a.is_empty() || b.is_empty() { return Err("Both agent IDs are required for a peer DM thread.".into()); }
    if a == b { return Err("An agent cannot open a peer DM thread with itself.".into()); }
    let pair = if a < b { [a, b] } else { [b, a] };
    Ok((format!("{}__{}", pair[0], pair[1]), pair))
}

fn sanitize_thread_id(raw: &str) -> String {
    raw.trim().to_ascii_lowercase().chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_').take(100).collect()
}

pub fn peer_thread_log_path(root: &Path, thread_id: &str) -> PathBuf {
    peer_dms_dir(root).join(format!("{}.json", sanitize_thread_id(thread_id)))
}

fn write_json_file<T: Serialize>(path: &Path, val: &T) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("failed to create peer_dms dir: {e}"))?;
    }
    let json = serde_json::to_string_pretty(val).map_err(|e| format!("serialize failed: {e}"))?;
    fs::write(path, json).map_err(|e| format!("failed to write {}: {e}", path.display()))
}

fn load_index_unlocked(root: &Path) -> PeerDmIndex {
    fs::read_to_string(peer_dms_index_path(root)).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
}
fn load_log_unlocked(root: &Path, thread_id: &str) -> PeerDmThreadLog {
    fs::read_to_string(peer_thread_log_path(root, thread_id)).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
}

fn make_snippet(raw: &str) -> String {
    let had_image = raw.contains("[[image:");
    let joined = raw.lines().map(str::trim)
        .filter(|l| !l.is_empty() && !(l.starts_with("[[image:") && l.ends_with("]]")))
        .collect::<Vec<_>>().join(" ");
    if joined.is_empty() { return if had_image { "Photo".into() } else { String::new() }; }
    if joined.chars().count() > 120 { format!("{}…", joined.chars().take(119).collect::<String>()) } else { joined }
}

#[allow(clippy::too_many_arguments)]
pub fn append_peer_dm_message(
    root: &Path, from_id: &str, from_name: &str, from_accent: &str,
    from_avatar_url: Option<String>, to_id: &str, to_name: &str, content: &str, hop: u8,
) -> Result<PeerDmMessage, String> {
    let clean = content.trim();
    if clean.is_empty() { return Err("Peer DM content cannot be empty.".into()); }
    let (thread_id, pair) = peer_thread_id(from_id, to_id)?;
    let now = Utc::now().to_rfc3339();
    let _g = lock_peer_dms();
    let mut index = load_index_unlocked(root);
    let mut log = load_log_unlocked(root, &thread_id);
    let id = log.next_id.max(1);
    log.next_id = id + 1;
    let msg = PeerDmMessage {
        id, thread_id: thread_id.clone(), from_id: from_id.into(), from_name: from_name.into(),
        from_accent: from_accent.into(), from_avatar_url, to_id: to_id.into(), to_name: to_name.into(),
        content: clean.chars().take(2400).collect(), hop, timestamp: now.clone(),
    };
    log.messages.push(msg.clone());
    if log.messages.len() > MAX_PEER_DM_MESSAGES {
        let drop_n = log.messages.len() - MAX_PEER_DM_MESSAGES;
        log.messages.drain(0..drop_n);
    }
    let (snippet, count) = (make_snippet(&msg.content), log.messages.len());
    if let Some(meta) = index.threads.iter_mut().find(|t| t.id == thread_id) {
        meta.updated_at = now.clone();
        meta.message_count = count;
        meta.last_message_id = Some(msg.id);
        meta.last_sender_id = Some(msg.from_id.clone());
        meta.last_sender_name = Some(msg.from_name.clone());
        meta.last_snippet = Some(snippet);
        meta.last_at = Some(now);
        meta.archived = false;
    } else {
        index.threads.push(PeerDmThreadMeta {
            id: thread_id.clone(), agent_ids: pair, created_at: now.clone(), updated_at: now.clone(),
            message_count: count, last_message_id: Some(msg.id), last_sender_id: Some(msg.from_id.clone()),
            last_sender_name: Some(msg.from_name.clone()), last_snippet: Some(snippet),
            last_at: Some(now), archived: false,
        });
    }
    write_json_file(&peer_thread_log_path(root, &thread_id), &log)?;
    write_json_file(&peer_dms_index_path(root), &index)?;
    Ok(msg)
}

pub fn list_peer_dm_threads(root: &Path) -> Vec<PeerDmThreadMeta> {
    let _g = lock_peer_dms();
    let mut threads: Vec<PeerDmThreadMeta> = load_index_unlocked(root).threads.into_iter().filter(|t| !t.archived).collect();
    threads.sort_by(|a, b| b.last_at.as_deref().cmp(&a.last_at.as_deref()).then_with(|| b.updated_at.cmp(&a.updated_at)).then_with(|| a.id.cmp(&b.id)));
    threads
}

pub fn get_peer_dm_thread(root: &Path, thread_id: &str) -> Option<(PeerDmThreadMeta, PeerDmThreadLog)> {
    let safe = sanitize_thread_id(thread_id);
    if safe.is_empty() { return None; }
    let _g = lock_peer_dms();
    let meta = load_index_unlocked(root).threads.into_iter().find(|t| t.id == safe && !t.archived)?;
    Some((meta.clone(), load_log_unlocked(root, &meta.id)))
}

pub fn load_peer_dm_recent(root: &Path, agent_a: &str, agent_b: &str, limit: usize) -> Vec<PeerDmMessage> {
    let Ok((thread_id, _)) = peer_thread_id(agent_a, agent_b) else { return Vec::new(); };
    let _g = lock_peer_dms();
    let log = load_log_unlocked(root, &thread_id);
    log.messages[log.messages.len().saturating_sub(limit)..].to_vec()
}

pub fn clear_peer_dm_thread(root: &Path, thread_id: &str) -> Result<(), String> {
    let safe = sanitize_thread_id(thread_id);
    let _g = lock_peer_dms();
    let mut index = load_index_unlocked(root);
    let Some(meta) = index.threads.iter_mut().find(|t| t.id == safe && !t.archived) else {
        return Err(format!("Peer DM thread '{thread_id}' not found."));
    };
    let mut log = load_log_unlocked(root, &safe);
    log.messages.clear();
    (meta.message_count, meta.last_message_id, meta.last_sender_id) = (0, None, None);
    (meta.last_sender_name, meta.last_snippet, meta.last_at) = (None, None, None);
    meta.updated_at = Utc::now().to_rfc3339();
    write_json_file(&peer_thread_log_path(root, &safe), &log)?;
    write_json_file(&peer_dms_index_path(root), &index)
}

pub fn archive_peer_dms_for_agent(root: &Path, agent_id: &str) -> Result<usize, String> {
    let target = sanitize_part(agent_id);
    if target.is_empty() { return Ok(0); }
    let _g = lock_peer_dms();
    if !peer_dms_index_path(root).exists() { return Ok(0); }
    let mut index = load_index_unlocked(root);
    let mut archived = 0usize;
    for thread in &mut index.threads {
        if !thread.archived && thread.agent_ids.iter().any(|id| id == &target) {
            thread.archived = true;
            archived += 1;
        }
    }
    if archived > 0 { write_json_file(&peer_dms_index_path(root), &index)?; }
    Ok(archived)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_dir(tag: &str) -> PathBuf {
        let nanos = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        std::env::temp_dir().join(format!("subcore_peer_dms_{tag}_{nanos}"))
    }

    #[test]
    fn canonical_thread_id_is_order_independent_and_rejects_self() {
        let (id1, pair1) = peer_thread_id("beta", "alpha").unwrap();
        let (id2, pair2) = peer_thread_id("alpha", "beta").unwrap();
        assert_eq!((id1.as_str(), id2.as_str(), pair1, pair2), ("alpha__beta", "alpha__beta", ["alpha".into(), "beta".into()], ["alpha".into(), "beta".into()]));
        assert!(peer_thread_id("alpha", "alpha").is_err() && peer_thread_id("", "beta").is_err());
    }

    #[test]
    fn append_list_clear_and_archive_peer_dm_threads() {
        let dir = temp_dir("lifecycle");
        let m1 = append_peer_dm_message(&dir, "alpha", "Alpha", "#38bdf8", None, "beta", "Beta", "Check the audio flag?", 0).unwrap();
        let m2 = append_peer_dm_message(&dir, "beta", "Beta", "#34d399", None, "alpha", "Alpha", "Already on it.", 1).unwrap();
        assert_eq!((m1.thread_id.as_str(), m1.id, m2.id), ("alpha__beta", 1, 2));

        let threads = list_peer_dm_threads(&dir);
        assert_eq!((threads.len(), threads[0].message_count, threads[0].last_sender_id.as_deref()), (1, 2, Some("beta")));
        assert_eq!(load_peer_dm_recent(&dir, "beta", "alpha", 1)[0].id, 2);

        clear_peer_dm_thread(&dir, "alpha__beta").unwrap();
        let (meta, log) = get_peer_dm_thread(&dir, "alpha__beta").unwrap();
        assert_eq!((meta.message_count, log.messages.len()), (0, 0));

        assert_eq!(archive_peer_dms_for_agent(&dir, "beta").unwrap(), 1);
        assert!(list_peer_dm_threads(&dir).is_empty());
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn live_activity_guard_tracks_and_clears_on_drop() {
        let tid = "alpha__gamma-test";
        {
            let _g = start_peer_dm_activity(tid, "gamma", "Gamma", "#a78bfa", None);
            assert_eq!(snapshot_peer_dm_activity(tid)[0].agent_id, "gamma");
        }
        assert!(snapshot_peer_dm_activity(tid).is_empty());
    }
}
