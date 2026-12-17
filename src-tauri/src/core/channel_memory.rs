//! Channel-scoped associative memory provenance ("who said what and where")
//! and strict DM-to-public-room privacy isolation.

use chrono::{DateTime, Local, Utc};

use crate::core::associative::{AssociativeMemory, SensoryContextInput};
use crate::core::fabric::PatternCell;
use crate::core::rooms::DEFAULT_ROOM_ID;
use crate::db::EpisodicDb;
use crate::schemas::{InsulaSnapshot, SensoryEngram};

/// Canonical channel provenance & visibility scope for associative memories and PatternFabric cells.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MemoryChannelScope {
    UserDm,
    GroupRoom { room_id: String, room_name: String },
    PeerDm { thread_id: String, peer_id: String, peer_label: String },
}

impl MemoryChannelScope {
    pub fn user_dm() -> Self { Self::UserDm }

    pub fn group_room(room_id: impl Into<String>, room_name: impl Into<String>) -> Self {
        let raw_id = room_id.into();
        let rid = if raw_id.trim().is_empty() { DEFAULT_ROOM_ID.to_string() } else { raw_id.trim().to_string() };
        let clean = room_name.into().trim().trim_start_matches('#').to_string();
        Self::GroupRoom { room_name: if clean.is_empty() { rid.clone() } else { clean }, room_id: rid }
    }

    pub fn peer_dm(thread_id: impl Into<String>, peer_id: impl Into<String>, peer_label: impl Into<String>) -> Self {
        let pid = peer_id.into().trim().to_string();
        let clean = peer_label.into().trim().to_string();
        Self::PeerDm {
            thread_id: thread_id.into().trim().to_string(),
            peer_label: if clean.is_empty() { pid.clone() } else { clean },
            peer_id: pid,
        }
    }

    pub fn channel_kind(&self) -> &str {
        match self { Self::UserDm => "user_dm", Self::GroupRoom { .. } => "room", Self::PeerDm { .. } => "peer_dm" }
    }

    pub fn channel_id(&self) -> &str {
        match self { Self::UserDm => "user_dm", Self::GroupRoom { room_id, .. } => room_id, Self::PeerDm { thread_id, .. } => thread_id }
    }

    pub fn channel_label(&self) -> String {
        match self {
            Self::UserDm => "1-on-1 DM".to_string(),
            Self::GroupRoom { room_name, .. } => format!("#{room_name}"),
            Self::PeerDm { peer_label, .. } => format!("DM with {peer_label}"),
        }
    }

    pub fn fabric_scope_key(&self) -> String {
        match self {
            Self::UserDm => "user_dm".to_string(),
            Self::GroupRoom { room_id, .. } => format!("room:{room_id}"),
            Self::PeerDm { thread_id, .. } => format!("peer_dm:{thread_id}"),
        }
    }

    pub fn place_cue(&self) -> String {
        match self {
            Self::UserDm => "user_dm direct".to_string(),
            Self::GroupRoom { room_id, room_name } => format!("room {room_id} {room_name}"),
            Self::PeerDm { thread_id, peer_id, peer_label } => format!("peer_dm {thread_id} {peer_id} {peer_label}"),
        }
    }
}

fn is_legacy_non_dm_engram(eng: &SensoryEngram) -> bool {
    eng.source_action.is_some()
        || eng.location_cue.as_deref().is_some_and(|loc| {
            let low = loc.trim().to_ascii_lowercase();
            ["curiosity", "bluesky", "studio", "backchannel", "room ", "room:"].iter().any(|p| low.starts_with(p))
        })
}

/// Hard privacy gate: `user_dm` & `peer_dm` never leak into group rooms or unrelated peer DMs;
/// custom rooms stay scoped to themselves (`#general` stays shared); `UserDm` recalls across all channels.
pub fn engram_visible_in_scope(eng: &SensoryEngram, query_scope: Option<&MemoryChannelScope>) -> bool {
    let Some(scope) = query_scope else { return true; };
    match scope {
        MemoryChannelScope::UserDm => true,
        MemoryChannelScope::GroupRoom { room_id, .. } => match eng.channel_kind.as_deref() {
            Some("user_dm") | Some("peer_dm") => false,
            Some("room") => eng.channel_id.as_deref().is_some_and(|c| c.eq_ignore_ascii_case(room_id) || c.eq_ignore_ascii_case(DEFAULT_ROOM_ID)),
            Some(_) => true,
            None => is_legacy_non_dm_engram(eng),
        },
        MemoryChannelScope::PeerDm { thread_id, .. } => match eng.channel_kind.as_deref() {
            Some("user_dm") => false,
            Some("peer_dm") => eng.channel_id.as_deref().is_some_and(|c| c.eq_ignore_ascii_case(thread_id)),
            Some("room") => eng.channel_id.as_deref().is_some_and(|c| c.eq_ignore_ascii_case(DEFAULT_ROOM_ID)),
            Some(_) => true,
            None => is_legacy_non_dm_engram(eng),
        },
    }
}

/// Hard privacy gate for `PatternFabric` cells so private DM snippets never bleed into public rooms.
pub fn fabric_cell_visible_in_scope(cell: &PatternCell, query_scope: Option<&MemoryChannelScope>) -> bool {
    let Some(scope) = query_scope else { return true; };
    if matches!(scope, MemoryChannelScope::UserDm) { return true; }
    match cell.channel_scope.as_deref() {
        Some("user_dm") => false,
        Some(raw) if raw.starts_with("peer_dm:") => matches!(scope, MemoryChannelScope::PeerDm { thread_id, .. } if raw[8..].eq_ignore_ascii_case(thread_id)),
        Some(raw) if raw.starts_with("room:") => {
            let r = &raw[5..];
            match scope {
                MemoryChannelScope::GroupRoom { room_id, .. } => r.eq_ignore_ascii_case(room_id) || r.eq_ignore_ascii_case(DEFAULT_ROOM_ID),
                MemoryChannelScope::PeerDm { .. } => r.eq_ignore_ascii_case(DEFAULT_ROOM_ID),
                MemoryChannelScope::UserDm => true,
            }
        }
        Some(_) => true,
        None => !(cell.kind == "sensory" && cell.label.starts_with("Primary User:")),
    }
}

pub fn format_who_what_where(speaker_label: &str, utterance: &str, scope: &MemoryChannelScope) -> String {
    let who = if speaker_label.trim().is_empty() { "Someone" } else { speaker_label.trim() };
    let clean: String = utterance.split_whitespace().collect::<Vec<_>>().join(" ");
    format!("{who} ({}): {}", scope.channel_label(), clean.chars().take(165).collect::<String>())
}

#[allow(clippy::too_many_arguments)]
pub fn record_utterance_engram(
    db: &EpisodicDb, speaker_key: &str, speaker_label: &str, utterance: &str,
    scope: &MemoryChannelScope, vibe_mode: &str, insula: Option<InsulaSnapshot>,
    valence: f64, arousal: f64, now_local: DateTime<Local>, now_utc: DateTime<Utc>, plasticity_locked: bool,
) -> Option<i64> {
    let clean = utterance.trim();
    if plasticity_locked || clean.split_whitespace().count() < 4 { return None; }
    let summary = format_who_what_where(speaker_label, clean, scope);
    let norm = summary.to_ascii_lowercase();
    if let Ok(recent) = db.list_sensory_engrams(16) {
        if recent.iter().any(|e| {
            (now_utc - e.created_at).num_seconds().abs() <= 300
                && e.channel_kind.as_deref() == Some(scope.channel_kind())
                && e.channel_id.as_deref() == Some(scope.channel_id())
                && e.speaker_key.as_deref().is_some_and(|k| k.eq_ignore_ascii_case(speaker_key))
                && e.summary.to_ascii_lowercase() == norm
        }) { return None; }
    }
    let input = SensoryContextInput {
        text: clean.to_string(), speaker_key: Some(speaker_key.to_string()),
        speaker_label: Some(speaker_label.to_string()), music_cue: None,
        location_vibe: Some(format!("{} {vibe_mode}", scope.place_cue())), insula, valence, arousal,
    };
    AssociativeMemory::record_action_engram_in_scope(db, &input, Some(scope), &summary, None, None, now_local, now_utc).ok()
}

/// Pure-Rust 0-token associative memory pull (`0.0..=1.0`) for a candidate instinct channel.
pub fn score_channel_memory_affinity(
    db: &EpisodicDb, scope: &MemoryChannelScope, peer_speaker_key: Option<&str>, now_utc: DateTime<Utc>,
) -> f64 {
    let (mut best, mut hits) = (0.0_f64, 0usize);
    for eng in db.list_sensory_engrams(80).unwrap_or_default() {
        if !engram_visible_in_scope(&eng, Some(scope)) { continue; }
        let age_h = ((now_utc - eng.created_at).num_minutes().max(0) as f64) / 60.0;
        if age_h > 96.0 { continue; }
        let same_ch = eng.channel_kind.as_deref() == Some(scope.channel_kind())
            && eng.channel_id.as_deref().is_some_and(|c| c.eq_ignore_ascii_case(scope.channel_id()));
        let same_peer = peer_speaker_key.is_some_and(|pk| eng.speaker_key.as_deref().is_some_and(|ek| ek.eq_ignore_ascii_case(pk)));
        if same_ch || same_peer {
            hits += 1;
            let charge = 0.45 + eng.arousal.clamp(0.0, 1.0) * 0.35 + eng.valence.abs().clamp(0.0, 1.0) * 0.20;
            best = best.max((-age_h / 36.0).exp() * charge * if same_ch { 0.80 } else { 0.58 });
        }
    }
    (best + ((hits.min(4) as f64) / 4.0) * 0.20).clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Duration as ChronoDuration;

    fn mk(kind: Option<&str>, cid: Option<&str>, loc: Option<&str>, act: Option<&str>) -> SensoryEngram {
        SensoryEngram {
            id: Some(1), context_vec: vec![0.0; 64], summary: "test".into(),
            speaker_key: None, speaker_label: None, channel_kind: kind.map(String::from),
            channel_id: cid.map(String::from), channel_label: None, music_cue: None,
            time_cue: "evening winter".into(), location_cue: loc.map(String::from),
            valence: 0.2, arousal: 0.6, distinct_days_recalled: 0, last_recalled_day: None,
            graduated: false, created_at: Utc::now() - ChronoDuration::minutes(20),
            source_action: act.map(String::from), source_state: None,
        }
    }

    #[test]
    fn dm_and_custom_room_privacy_boundaries_hold() {
        let (udm, pdm) = (mk(Some("user_dm"), Some("user_dm"), None, None), mk(Some("peer_dm"), Some("alpha__beta"), None, None));
        let (leg_dm, leg_cur) = (mk(None, None, Some("home Focused"), None), mk(None, None, Some("curiosity"), Some("explore")));
        let (gen_e, aud_e) = (mk(Some("room"), Some("general"), None, None), mk(Some("room"), Some("audio-lab"), None, None));
        let (gen, aud, des) = (MemoryChannelScope::group_room("general", "General"), MemoryChannelScope::group_room("audio-lab", "Audio Lab"), MemoryChannelScope::group_room("design", "Design"));
        let (pb, pg) = (MemoryChannelScope::peer_dm("alpha__beta", "beta", "Beta"), MemoryChannelScope::peer_dm("alpha__gamma", "gamma", "Gamma"));
        assert!(!engram_visible_in_scope(&udm, Some(&gen)) && !engram_visible_in_scope(&udm, Some(&pb)));
        assert!(!engram_visible_in_scope(&pdm, Some(&gen)) && !engram_visible_in_scope(&pdm, Some(&pg)) && engram_visible_in_scope(&pdm, Some(&pb)));
        assert!(!engram_visible_in_scope(&leg_dm, Some(&gen)) && engram_visible_in_scope(&leg_cur, Some(&gen)));
        assert!(engram_visible_in_scope(&gen_e, Some(&aud)) && engram_visible_in_scope(&aud_e, Some(&aud)) && !engram_visible_in_scope(&aud_e, Some(&des)));
        assert!(engram_visible_in_scope(&udm, Some(&MemoryChannelScope::UserDm)) && engram_visible_in_scope(&pdm, Some(&MemoryChannelScope::UserDm)));
    }

    #[test]
    fn record_recall_and_fabric_preserve_who_what_where_with_dm_isolation() {
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let db_path = std::env::temp_dir().join(format!("subcore_ch_mem_{nanos}.db"));
        let db = EpisodicDb::open(&db_path).expect("temp db");
        let (now_local, past) = (Local::now(), Utc::now() - ChronoDuration::minutes(10));
        let (dm, room, peer) = (MemoryChannelScope::user_dm(), MemoryChannelScope::group_room("audio-lab", "Audio Lab"), MemoryChannelScope::peer_dm("alpha__beta", "beta", "Beta"));
        assert!(record_utterance_engram(&db, "source:primary_user", "Owner", "My private budget number for the studio synth is 4200 dollars", &dm, "Calm", None, 0.3, 0.6, now_local, past, false).is_some());
        assert!(record_utterance_engram(&db, "peer:beta", "Beta", "Let us tune the granular synth filter decay in the audio lab", &room, "Calm", None, 0.4, 0.65, now_local, past, false).is_some());
        assert!(record_utterance_engram(&db, "peer:beta", "Beta", "Let us tune the granular synth filter decay in the audio lab", &room, "Calm", None, 0.4, 0.65, now_local, past + ChronoDuration::seconds(30), false).is_none());

        let cue = SensoryContextInput {
            text: "synth budget and filter decay".into(), speaker_key: Some("peer:beta".into()), speaker_label: Some("Beta".into()),
            music_cue: None, location_vibe: Some(room.place_cue()), insula: None, valence: 0.2, arousal: 0.5,
        };
        let room_hits = AssociativeMemory::pattern_complete_in_scope(&db, &cue, Some(&room), 4, now_local, Utc::now());
        assert_eq!(room_hits.len(), 1);
        assert_eq!(room_hits[0].speaker_label.as_deref(), Some("Beta"));
        assert_eq!(room_hits[0].channel_label.as_deref(), Some("#Audio Lab"));
        assert!(!room_hits[0].summary.contains("4200"));
        assert!(AssociativeMemory::pattern_complete_in_scope(&db, &cue, Some(&peer), 4, now_local, Utc::now()).iter().all(|h| !h.summary.contains("4200")));
        assert!(AssociativeMemory::pattern_complete_in_scope(&db, &cue, Some(&dm), 4, now_local, Utc::now()).iter().any(|h| h.summary.contains("4200")));
        assert!(score_channel_memory_affinity(&db, &room, None, Utc::now()) > score_channel_memory_affinity(&db, &MemoryChannelScope::group_room("other", "Other"), None, Utc::now()));

        let mut fab = crate::core::fabric::PatternFabric::new(None);
        let (mut va, mut vb) = (vec![0.0_f32; 64], vec![0.0_f32; 64]);
        (va[0], vb[1]) = (1.0, 1.0);
        let (dm_id, _) = fab.mitosis_or_fold(&va, "Owner (1-on-1 DM): private appointment", "sensory", None, 0.2, 0.6, None, None, None, Utc::now(), false);
        fab.set_cell_channel_scope(dm_id, dm.fabric_scope_key());
        let (rm_id, _) = fab.mitosis_or_fold(&vb, "Beta (#Audio Lab): new reverb kernel", "backchannel", None, 0.4, 0.6, None, None, None, Utc::now(), false);
        fab.set_cell_channel_scope(rm_id, room.fabric_scope_key());
        let rctx = fab.build_unified_mind_context_for_scope(None, false, Some(&room));
        assert!(rctx.contains("reverb kernel") && !rctx.contains("private appointment"));
        assert!(fab.build_unified_mind_context_for_scope(None, false, Some(&dm)).contains("private appointment"));
        let _ = std::fs::remove_file(&db_path);
    }
}
