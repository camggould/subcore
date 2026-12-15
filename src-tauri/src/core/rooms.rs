use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, OnceLock};

use chrono::Utc;
use serde::{Deserialize, Serialize};
use tokio::sync::broadcast;

use crate::core::backchannel::{
    backchannel_bus, backchannel_path, BackchannelMessage, BackchannelState,
};
use crate::schemas::{MessageReaction, ReplyPreview};

pub const DEFAULT_ROOM_ID: &str = "general";
const MAX_ROOM_MESSAGES: usize = 200;

static ROOM_TX: OnceLock<broadcast::Sender<RoomEvent>> = OnceLock::new();
static ROOM_IO_LOCK: OnceLock<Mutex<()>> = OnceLock::new();

fn lock_rooms() -> MutexGuard<'static, ()> {
    ROOM_IO_LOCK.get_or_init(|| Mutex::new(())).lock().unwrap_or_else(|e| e.into_inner())
}
fn default_auto_reply() -> bool { true }

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct RoomMeta {
    pub id: String,
    pub name: String,
    /// Empty means all registered agents are members (default for `"general"`).
    #[serde(default)] pub member_ids: Vec<String>,
    #[serde(default = "default_auto_reply")] pub auto_reply: bool,
    pub created_at: String,
    #[serde(default)] pub archived: bool,
}

impl RoomMeta {
    pub fn includes_agent(&self, agent_id: &str) -> bool {
        self.member_ids.is_empty() || self.member_ids.iter().any(|m| m == agent_id)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct RoomIndex { pub rooms: Vec<RoomMeta> }

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct RoomLog {
    pub next_id: u64,
    pub messages: Vec<BackchannelMessage>,
}

impl Default for RoomLog {
    fn default() -> Self { Self { next_id: 1, messages: Vec::new() } }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RoomEvent {
    pub room_id: String,
    pub message: BackchannelMessage,
}

#[derive(Debug, Clone, Default)]
pub struct RoomPatch {
    pub name: Option<String>,
    pub member_ids: Option<Vec<String>>,
    pub auto_reply: Option<bool>,
    pub archived: Option<bool>,
}

pub fn room_bus() -> &'static broadcast::Sender<RoomEvent> {
    ROOM_TX.get_or_init(|| broadcast::channel(128).0)
}
pub fn rooms_dir(root_data_dir: &Path) -> PathBuf { root_data_dir.join("rooms") }
pub fn rooms_index_path(root_data_dir: &Path) -> PathBuf { rooms_dir(root_data_dir).join("index.json") }

pub fn sanitize_room_id(raw: &str) -> String {
    let mut out = String::new();
    let mut prev_dash = false;
    for ch in raw.trim().to_ascii_lowercase().chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch);
            prev_dash = false;
        } else if !out.is_empty() && !prev_dash {
            out.push('-');
            prev_dash = true;
        }
        if out.len() >= 48 { break; }
    }
    out.trim_matches('-').to_string()
}

pub fn room_log_path(root_data_dir: &Path, room_id: &str) -> PathBuf {
    let safe = sanitize_room_id(room_id);
    let file = if safe.is_empty() { DEFAULT_ROOM_ID } else { safe.as_str() };
    rooms_dir(root_data_dir).join(format!("{file}.json"))
}

fn default_general_meta(auto_reply: bool) -> RoomMeta {
    RoomMeta {
        id: DEFAULT_ROOM_ID.to_string(),
        name: "General".to_string(),
        member_ids: Vec::new(),
        auto_reply,
        created_at: Utc::now().to_rfc3339(),
        archived: false,
    }
}

fn normalize_member_ids(raw: Vec<String>) -> Vec<String> {
    let mut seen = HashSet::new();
    raw.into_iter()
        .filter_map(|id| {
            let t = id.trim().to_string();
            (!t.is_empty() && seen.insert(t.clone())).then_some(t)
        })
        .collect()
}

fn write_json_file<T: Serialize>(path: &Path, val: &T) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("failed to create rooms dir: {e}"))?;
    }
    let json = serde_json::to_string_pretty(val).map_err(|e| format!("serialize failed: {e}"))?;
    fs::write(path, json).map_err(|e| format!("failed to write {}: {e}", path.display()))
}

fn load_log_unlocked(root: &Path, room_id: &str) -> RoomLog {
    fs::read_to_string(room_log_path(root, room_id))
        .ok()
        .and_then(|raw| serde_json::from_str::<RoomLog>(&raw).ok())
        .unwrap_or_default()
}

fn ensure_active_room(index: &RoomIndex, room_id: &str) -> Result<(), String> {
    if index.rooms.iter().any(|r| r.id == room_id && !r.archived) {
        Ok(())
    } else {
        Err(format!("Room '{room_id}' not found."))
    }
}

/// First-boot migration: seed `"general"` (`member_ids: []`) from `backchannel.json` when
/// `rooms/index.json` does not exist yet.
fn ensure_index_unlocked(root: &Path) -> RoomIndex {
    let index_path = rooms_index_path(root);
    if index_path.exists() {
        let mut idx = fs::read_to_string(&index_path)
            .ok()
            .and_then(|raw| serde_json::from_str::<RoomIndex>(&raw).ok())
            .unwrap_or_default();
        if !idx.rooms.iter().any(|r| r.id == DEFAULT_ROOM_ID) {
            idx.rooms.insert(0, default_general_meta(true));
        }
        return idx;
    }

    let legacy_path = backchannel_path(root);
    if legacy_path.exists() {
        let legacy = fs::read_to_string(&legacy_path)
            .ok()
            .and_then(|raw| serde_json::from_str::<BackchannelState>(&raw).ok())
            .unwrap_or_default();
        let idx = RoomIndex { rooms: vec![default_general_meta(legacy.auto_reply)] };
        let log = RoomLog { next_id: legacy.next_id.max(1), messages: legacy.messages };
        let _ = write_json_file(&index_path, &idx);
        let _ = write_json_file(&room_log_path(root, DEFAULT_ROOM_ID), &log);
        return idx;
    }

    RoomIndex { rooms: vec![default_general_meta(true)] }
}

pub fn list_rooms(root: &Path) -> Vec<RoomMeta> {
    let _g = lock_rooms();
    ensure_index_unlocked(root).rooms.into_iter().filter(|r| !r.archived).collect()
}

pub fn get_room_meta(root: &Path, room_id: &str) -> Option<RoomMeta> {
    let _g = lock_rooms();
    let target = room_id.trim();
    ensure_index_unlocked(root).rooms.into_iter().find(|r| r.id == target && !r.archived)
}

pub fn load_room_log(root: &Path, room_id: &str) -> RoomLog {
    let _g = lock_rooms();
    let _ = ensure_index_unlocked(root);
    load_log_unlocked(root, room_id)
}

pub fn create_room(root: &Path, name: &str, member_ids: Vec<String>) -> Result<RoomMeta, String> {
    let clean_name: String = name.trim().chars().take(64).collect();
    if clean_name.is_empty() { return Err("Room name cannot be empty.".to_string()); }
    let _g = lock_rooms();
    let mut index = ensure_index_unlocked(root);

    let slug = sanitize_room_id(&clean_name);
    let base = if slug.is_empty() || slug == DEFAULT_ROOM_ID {
        format!("room-{}", Utc::now().timestamp() % 100_000)
    } else {
        slug
    };
    let (mut id, mut suffix) = (base.clone(), 2u32);
    while index.rooms.iter().any(|r| r.id == id) {
        id = format!("{base}-{suffix}");
        suffix += 1;
    }

    let meta = RoomMeta {
        id: id.clone(),
        name: clean_name,
        member_ids: normalize_member_ids(member_ids),
        auto_reply: true,
        created_at: Utc::now().to_rfc3339(),
        archived: false,
    };
    index.rooms.push(meta.clone());
    write_json_file(&rooms_index_path(root), &index)?;
    write_json_file(&room_log_path(root, &id), &RoomLog::default())?;
    Ok(meta)
}

pub fn update_room(root: &Path, room_id: &str, patch: RoomPatch) -> Result<RoomMeta, String> {
    let _g = lock_rooms();
    let mut index = ensure_index_unlocked(root);
    let Some(room) = index.rooms.iter_mut().find(|r| r.id == room_id) else {
        return Err(format!("Room '{room_id}' not found."));
    };
    if let Some(raw_name) = patch.name {
        let clean: String = raw_name.trim().chars().take(64).collect();
        if clean.is_empty() { return Err("Room name cannot be empty.".to_string()); }
        room.name = clean;
    }
    if let Some(members) = patch.member_ids { room.member_ids = normalize_member_ids(members); }
    if let Some(auto_reply) = patch.auto_reply { room.auto_reply = auto_reply; }
    if let Some(archived) = patch.archived {
        if archived && room.id == DEFAULT_ROOM_ID {
            return Err("Cannot archive the default General room.".to_string());
        }
        room.archived = archived;
    }
    let updated = room.clone();
    write_json_file(&rooms_index_path(root), &index)?;
    Ok(updated)
}

pub fn delete_room(root: &Path, room_id: &str) -> Result<(), String> {
    if room_id == DEFAULT_ROOM_ID {
        return Err("Cannot delete the default General room.".to_string());
    }
    let _g = lock_rooms();
    let mut index = ensure_index_unlocked(root);
    let before = index.rooms.len();
    index.rooms.retain(|r| r.id != room_id);
    if index.rooms.len() == before { return Err(format!("Room '{room_id}' not found.")); }
    write_json_file(&rooms_index_path(root), &index)?;
    let _ = fs::remove_file(room_log_path(root, room_id));
    Ok(())
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RoomAgentCleanup {
    pub rooms_updated: usize,
    pub rooms_archived: usize,
}

/// Remove a deleted agent from every custom room's explicit `member_ids`.
/// If a non-default room had the deleted agent as its sole explicit member, archive it
/// rather than letting an empty `member_ids` silently turn it into an all-agents room.
pub fn remove_agent_from_rooms(root: &Path, agent_id: &str) -> Result<RoomAgentCleanup, String> {
    let target = agent_id.trim();
    if target.is_empty() {
        return Ok(RoomAgentCleanup::default());
    }
    let _g = lock_rooms();
    if !rooms_index_path(root).exists() {
        return Ok(RoomAgentCleanup::default());
    }
    let mut index = ensure_index_unlocked(root);
    let mut report = RoomAgentCleanup::default();
    for room in &mut index.rooms {
        if room.archived || room.member_ids.is_empty() {
            continue;
        }
        let before = room.member_ids.len();
        room.member_ids.retain(|id| id != target);
        if room.member_ids.len() != before {
            report.rooms_updated += 1;
            if room.id != DEFAULT_ROOM_ID && room.member_ids.is_empty() {
                room.archived = true;
                report.rooms_archived += 1;
            }
        }
    }
    if report.rooms_updated > 0 {
        write_json_file(&rooms_index_path(root), &index)?;
    }
    Ok(report)
}

pub fn clear_room_messages(root: &Path, room_id: &str) -> Result<(), String> {
    let _g = lock_rooms();
    let index = ensure_index_unlocked(root);
    ensure_active_room(&index, room_id)?;
    let mut log = load_log_unlocked(root, room_id);
    log.messages.clear();
    write_json_file(&room_log_path(root, room_id), &log)
}

#[allow(clippy::too_many_arguments)]
pub fn append_room_message(
    root: &Path, room_id: &str, sender_id: &str, sender_name: &str,
    sender_accent: &str, sender_avatar_url: Option<String>, content: &str, reply_to: Option<u64>,
) -> Result<BackchannelMessage, String> {
    let clean = content.trim();
    if clean.is_empty() { return Err("Message content cannot be empty.".to_string()); }
    let msg = {
        let _g = lock_rooms();
        let index = ensure_index_unlocked(root);
        ensure_active_room(&index, room_id)?;
        if !rooms_index_path(root).exists() {
            write_json_file(&rooms_index_path(root), &index)?;
        }
        let mut log = load_log_unlocked(root, room_id);
        let reply_preview = reply_to.and_then(|rid| {
            log.messages.iter().find(|m| m.id == rid).map(|t| {
                let s: String = t.content.replace('\n', " ").trim().chars().take(110).collect();
                ReplyPreview {
                    id: t.id as i64,
                    sender: t.sender_name.clone(),
                    snippet: if s.is_empty() { "Image".to_string() } else { s },
                }
            })
        });
        let id = log.next_id.max(1);
        log.next_id = id + 1;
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
        log.messages.push(msg.clone());
        if log.messages.len() > MAX_ROOM_MESSAGES {
            let drop_n = log.messages.len() - MAX_ROOM_MESSAGES;
            log.messages.drain(0..drop_n);
        }
        write_json_file(&room_log_path(root, room_id), &log)?;
        msg
    };

    let _ = room_bus().send(RoomEvent { room_id: room_id.to_string(), message: msg.clone() });
    if room_id == DEFAULT_ROOM_ID { let _ = backchannel_bus().send(msg.clone()); }
    Ok(msg)
}

pub fn toggle_room_reaction(
    root: &Path, room_id: &str, msg_id: u64, emoji: &str, actor: &str,
) -> Result<Vec<MessageReaction>, String> {
    let (clean_emoji, clean_actor) = (emoji.trim(), actor.trim());
    if clean_emoji.is_empty() || clean_emoji.chars().count() > 8 {
        return Err("Invalid reaction emoji.".to_string());
    }
    if clean_actor.is_empty() { return Err("Invalid reaction actor.".to_string()); }
    let _g = lock_rooms();
    let index = ensure_index_unlocked(root);
    ensure_active_room(&index, room_id)?;
    let mut log = load_log_unlocked(root, room_id);
    let Some(msg) = log.messages.iter_mut().find(|m| m.id == msg_id) else {
        return Err(format!("Message #{msg_id} not found in room '{room_id}'."));
    };
    if let Some(pos) = msg.reactions.iter().position(|r| r.emoji == clean_emoji) {
        if let Some(apos) = msg.reactions[pos].by.iter().position(|a| a == clean_actor) {
            msg.reactions[pos].by.remove(apos);
            if msg.reactions[pos].by.is_empty() { msg.reactions.remove(pos); }
        } else {
            msg.reactions[pos].by.push(clean_actor.to_string());
        }
    } else {
        msg.reactions.push(MessageReaction {
            emoji: clean_emoji.to_string(),
            by: vec![clean_actor.to_string()],
        });
    }
    let out = msg.reactions.clone();
    write_json_file(&room_log_path(root, room_id), &log)?;
    Ok(out)
}

pub fn filter_room_candidate_ids(
    room: &RoomMeta, ordered_agent_ids: &[String], exclude_sender_id: &str,
) -> Vec<String> {
    ordered_agent_ids
        .iter()
        .filter(|id| id.as_str() != exclude_sender_id && room.includes_agent(id))
        .cloned()
        .collect()
}

pub(crate) fn load_general_backchannel_state(root: &Path) -> BackchannelState {
    let _g = lock_rooms();
    let auto_reply = ensure_index_unlocked(root)
        .rooms.iter().find(|r| r.id == DEFAULT_ROOM_ID).map(|r| r.auto_reply).unwrap_or(true);
    let log = load_log_unlocked(root, DEFAULT_ROOM_ID);
    BackchannelState { next_id: log.next_id, auto_reply, messages: log.messages }
}

pub(crate) fn save_general_backchannel_state(root: &Path, state: &BackchannelState) -> Result<(), String> {
    let _g = lock_rooms();
    let mut index = ensure_index_unlocked(root);
    if let Some(g) = index.rooms.iter_mut().find(|r| r.id == DEFAULT_ROOM_ID) {
        g.auto_reply = state.auto_reply;
    } else {
        index.rooms.insert(0, default_general_meta(state.auto_reply));
    }
    write_json_file(&rooms_index_path(root), &index)?;
    write_json_file(
        &room_log_path(root, DEFAULT_ROOM_ID),
        &RoomLog { next_id: state.next_id, messages: state.messages.clone() },
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_dir(tag: &str) -> PathBuf {
        let nanos = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        std::env::temp_dir().join(format!("subcore_rooms_{tag}_{nanos}"))
    }

    #[test]
    fn migrates_legacy_backchannel_json_into_general_room() {
        let dir = temp_dir("migrate");
        fs::create_dir_all(&dir).unwrap();
        let legacy = BackchannelState {
            next_id: 4, auto_reply: false,
            messages: vec![BackchannelMessage {
                id: 3, sender_id: "user".into(), sender_name: "Human".into(),
                sender_accent: "#e4e4e7".into(), sender_avatar_url: None,
                content: "legacy message".into(), reply_to: None, reply_preview: None,
                reactions: vec![], timestamp: "2026-01-01T00:00:00Z".into(),
            }],
        };
        fs::write(backchannel_path(&dir), serde_json::to_string_pretty(&legacy).unwrap()).unwrap();

        let rooms = list_rooms(&dir);
        assert_eq!((rooms.len(), rooms[0].id.as_str(), rooms[0].auto_reply), (1, DEFAULT_ROOM_ID, false));
        assert!(rooms[0].member_ids.is_empty() && rooms_index_path(&dir).exists());

        let log = load_room_log(&dir, DEFAULT_ROOM_ID);
        assert_eq!((log.next_id, log.messages.len(), log.messages[0].content.as_str()), (4, 1, "legacy message"));

        let next = append_room_message(&dir, DEFAULT_ROOM_ID, "alpha", "Alpha", "#38bdf8", None, "post", Some(3)).unwrap();
        assert_eq!((next.id, next.reply_preview.as_ref().map(|p| p.sender.as_str())), (4, Some("Human")));
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn room_crud_isolates_logs_filters_members_and_routes_bus() {
        let dir = temp_dir("crud");
        let r1 = create_room(&dir, "Design Critique", vec!["alpha".into(), "beta".into(), "alpha".into()]).unwrap();
        assert_eq!((r1.id.as_str(), r1.member_ids.as_slice()), ("design-critique", &["alpha".to_string(), "beta".to_string()][..]));

        let all = vec!["alpha".into(), "beta".into(), "gamma".into()];
        assert_eq!(filter_room_candidate_ids(&r1, &all, "user"), vec!["alpha", "beta"]);
        assert_eq!(filter_room_candidate_ids(&r1, &all, "alpha"), vec!["beta"]);
        let general = get_room_meta(&dir, DEFAULT_ROOM_ID).unwrap();
        assert_eq!(filter_room_candidate_ids(&general, &all, "beta"), vec!["alpha", "gamma"]);

        let mut rx = room_bus().subscribe();
        let msg = append_room_message(&dir, &r1.id, "user", "Human", "#e4e4e7", None, "check spacing", None).unwrap();
        assert_eq!(load_room_log(&dir, &r1.id).messages.len(), 1);
        assert!(load_room_log(&dir, DEFAULT_ROOM_ID).messages.is_empty());

        let ev = rx.try_recv().expect("room bus event");
        assert_eq!((ev.room_id.as_str(), ev.message.id), (r1.id.as_str(), msg.id));

        let updated = update_room(&dir, &r1.id, RoomPatch { name: Some("UI Critique".into()), auto_reply: Some(false), ..Default::default() }).unwrap();
        assert_eq!((updated.name.as_str(), updated.auto_reply), ("UI Critique", false));
        assert!(delete_room(&dir, DEFAULT_ROOM_ID).is_err());
        delete_room(&dir, &r1.id).unwrap();
        assert!(get_room_meta(&dir, &r1.id).is_none());
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn remove_agent_from_rooms_prunes_membership_and_archives_solo_rooms() {
        let dir = temp_dir("remove-agent");
        let shared = create_room(&dir, "Pair Room", vec!["alpha".into(), "beta".into()]).unwrap();
        let solo = create_room(&dir, "Solo Room", vec!["alpha".into()]).unwrap();

        let report = remove_agent_from_rooms(&dir, "alpha").unwrap();
        assert_eq!(report, RoomAgentCleanup { rooms_updated: 2, rooms_archived: 1 });

        let shared_after = get_room_meta(&dir, &shared.id).unwrap();
        assert_eq!(shared_after.member_ids, vec!["beta".to_string()]);
        assert!(!shared_after.archived);

        // Solo room is archived instead of mutating into an all-agents broadcast room.
        assert!(get_room_meta(&dir, &solo.id).is_none());
        // Default general room stays active and untouched.
        assert!(get_room_meta(&dir, DEFAULT_ROOM_ID).is_some());

        let _ = fs::remove_dir_all(dir);
    }
}
