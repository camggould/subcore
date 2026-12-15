use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use chrono::Utc;

use super::*;
use crate::core::peer_dms::{append_peer_dm_message, load_peer_dm_recent};
use crate::core::rooms::{append_room_message, create_room, load_room_log};

fn temp_dir(tag: &str) -> PathBuf {
    let nanos = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
    std::env::temp_dir().join(format!("subcore_stm_{tag}_{nanos}"))
}

fn bc_msg(id: u64, sender_id: &str, sender_name: &str, content: &str, reply_to: Option<u64>) -> BackchannelMessage {
    BackchannelMessage {
        id,
        sender_id: sender_id.into(),
        sender_name: sender_name.into(),
        sender_accent: "#38bdf8".into(),
        sender_avatar_url: None,
        content: content.into(),
        reply_to,
        reply_preview: None,
        reactions: Vec::new(),
        timestamp: Utc::now().to_rfc3339(),
    }
}

#[test]
fn extracts_technical_refs_and_parses_acceptance_criteria() {
    let text = "Branch off `origin/main` as agent/alpha/short-term-mem, inspect src-tauri/src/app/peer_chat.rs and `cargo test --lib`, check PR #85 and task #12, never touch foo@example.com.";
    let refs = extract_technical_refs(text, 10);
    for expected in ["origin/main", "agent/alpha/short-term-mem", "src-tauri/src/app/peer_chat.rs", "cargo test --lib", "PR #85", "task #12"] {
        assert!(refs.iter().any(|r| r == expected), "missing ref {expected} in {refs:?}");
    }
    assert!(!refs.iter().any(|r| r.contains("example.com")));

    let criteria = parse_criteria_list("1. Zero persistent LLM sessions; - Pure Rust digest < 1ms | [ ] Pass ./scripts/verify_agent_pr.sh ; pure rust digest < 1ms");
    assert_eq!(criteria, vec!["Zero persistent LLM sessions", "Pure Rust digest < 1ms", "Pass ./scripts/verify_agent_pr.sh"]);
}

#[test]
fn rolling_room_digest_retains_spec_across_chatter_and_recovers_dangling_reply_parent() {
    let mut msgs = vec![
        bc_msg(1, "user", "Human", "Spec: fix context amnesia in src-tauri/src/app/peer_chat.rs. Must use pure Rust with no persistent LLM sessions and pass ./scripts/verify_agent_pr.sh on branch agent/alpha/mem-fix.", None),
        bc_msg(2, "user", "Human", "Also keep the rolling digest under 1100 chars so prompt latency stays flat.", None),
    ];
    for i in 3..=17 {
        let (sid, sname, body) = match i % 4 {
            0 => ("alpha", "Alpha", "lol"),
            1 => ("beta", "Beta", "sounds good"),
            2 => ("user", "Human", "nice"),
            _ => ("alpha", "Alpha", "got it, checking now"),
        };
        msgs.push(bc_msg(i, sid, sname, body, None));
    }
    msgs.push(bc_msg(18, "user", "Human", "Wait, did we keep that cap?", Some(2)));

    let digest = format_room_digest_block(&msgs, &[], 12).expect("digest should be present");
    assert!(digest.contains("Referenced earlier message(s):"));
    assert!(digest.contains("[#2] Human: Also keep the rolling digest under 1100 chars"));
    assert!(digest.contains("[#1] Human: Spec: fix context amnesia"));
    assert!(digest.contains("src-tauri/src/app/peer_chat.rs"));
    assert!(digest.contains("agent/alpha/mem-fix"));
    assert!(!digest.contains("sounds good") && !digest.contains(": lol"));
    assert!(digest.chars().count() <= 1200);
}

#[test]
fn digest_preserves_chronological_order_deduplicates_and_respects_budget() {
    let entries = vec![
        ThreadEntry { id: 1, sender: "Human".into(), is_human: true, content: "Goal: implement pure Rust digest in src-tauri/src/core/short_term_memory/mod.rs with acceptance criteria.".into(), reply_to: None },
        ThreadEntry { id: 2, sender: "Alpha".into(), is_human: false, content: "Goal: implement pure Rust digest in src-tauri/src/core/short_term_memory/mod.rs with acceptance criteria!".into(), reply_to: None },
        ThreadEntry { id: 3, sender: "Human".into(), is_human: true, content: "Decision override: instead of adding a new JSON file, keep archived digest directly on RoomLog in src-tauri/src/core/rooms.rs.".into(), reply_to: None },
        ThreadEntry { id: 4, sender: "Alpha".into(), is_human: false, content: "tail msg 1".into(), reply_to: None },
        ThreadEntry { id: 5, sender: "Beta".into(), is_human: false, content: "tail msg 2".into(), reply_to: None },
    ];

    let digest = build_rolling_thread_digest(&entries, 2, &[], 420).expect("digest");
    assert!(digest.chars().count() <= 420);
    assert!(digest.find("[#1]").unwrap() < digest.find("[#3]").unwrap(), "must preserve chronological order");
    assert!(!digest.contains("[#2]"), "near-duplicate should be suppressed");
}

#[test]
fn eviction_folds_high_salience_specs_and_skips_banter() {
    let evicted = vec![
        bc_msg(1, "user", "Human", "lol", None),
        bc_msg(2, "user", "Human", "Requirement: never use persistent KV caches; verify with ./scripts/verify_agent_pr.sh.", None),
        bc_msg(3, "alpha", "Alpha", "nice", None),
    ];
    let archived = summarize_evicted_messages(&evicted, &[]);
    assert_eq!(archived.len(), 1);
    assert!(archived[0].contains("[#2] Human: Requirement: never use persistent KV caches"));
}

#[test]
fn room_eviction_and_peer_dm_digest_preserve_founding_specs() {
    let dir = temp_dir("evict_and_peer");
    let room = create_room(&dir, "Memory Lab", vec!["alpha".into(), "beta".into()]).unwrap();
    append_room_message(
        &dir,
        &room.id,
        "user",
        "Human",
        "#e4e4e7",
        None,
        "Spec: build stateless thread digest in src-tauri/src/core/short_term_memory/mod.rs; must pass ./scripts/verify_agent_pr.sh.",
        None,
    )
    .unwrap();
    for idx in 0..205 {
        let body = if idx % 2 == 0 { "nice" } else { "got it" };
        append_room_message(&dir, &room.id, "beta", "Beta", "#34d399", None, body, None).unwrap();
    }
    let log = load_room_log(&dir, &room.id);
    assert_eq!(log.messages.len(), 200);
    assert!(
        log.archived_digest
            .iter()
            .any(|line| line.contains("stateless thread digest")),
        "founding spec should survive ring-buffer eviction: {:?}",
        log.archived_digest
    );
    let room_digest =
        format_room_digest_block(&log.messages, &log.archived_digest, 12).expect("archived digest");
    assert!(room_digest.contains("[archived]"));
    assert!(room_digest.contains("stateless thread digest"));

    append_peer_dm_message(
        &dir,
        "beta",
        "Beta",
        "#34d399",
        None,
        "alpha",
        "Alpha",
        "Requirement: keep `peer_chat.rs` under +100 net lines and verify PR #86 compatibility.",
        0,
    )
    .unwrap();
    for idx in 0..10 {
        let body = if idx % 2 == 0 { "sounds good" } else { "cool" };
        append_peer_dm_message(&dir, "alpha", "Alpha", "#38bdf8", None, "beta", "Beta", body, 1)
            .unwrap();
    }
    let thread = load_peer_dm_recent(&dir, "alpha", "beta", 40);
    let peer_digest =
        format_peer_dm_digest_block(&thread, 8).expect("peer digest should retain founding spec");
    assert!(peer_digest.contains("ROLLING PEER THREAD DIGEST"));
    assert!(peer_digest.contains("peer_chat.rs"));
    assert!(peer_digest.contains("PR #86"));

    let _ = fs::remove_dir_all(dir);
}

#[test]
fn dm_digest_surfaces_earlier_spec_beyond_verbatim_tail() {
    let mut msgs = vec![ChatMessage {
        id: Some(1),
        role: "user".into(),
        content: "Requirement: keep DM memory pure Rust in src-tauri/src/app/chat.rs and never add persistent sessions.".into(),
        mode: None,
        proactive: false,
        reply_to_id: None,
        reply_preview: None,
        reactions: Vec::new(),
        timestamp: Utc::now(),
    }];
    for i in 2..=12 {
        msgs.push(ChatMessage {
            id: Some(i),
            role: if i % 2 == 0 { "assistant" } else { "user" }.into(),
            content: if i % 2 == 0 { "got it".into() } else { "cool".into() },
            mode: None,
            proactive: false,
            reply_to_id: None,
            reply_preview: None,
            reactions: Vec::new(),
            timestamp: Utc::now(),
        });
    }
    let digest = format_dm_digest_block(&msgs, "Human", 8).expect("DM digest should capture msg 1");
    assert!(digest.contains("ROLLING THREAD & SPEC DIGEST"));
    assert!(digest.contains("src-tauri/src/app/chat.rs") && digest.contains("never add persistent sessions"));
}

#[test]
fn tight_budget_never_emits_dangling_section_header() {
    let entries = vec![
        ThreadEntry {
            id: 1,
            sender: "Human".into(),
            is_human: true,
            content: "Spec: keep memory pure Rust in src-tauri/src/core/short_term_memory/mod.rs with bounded budgets and zero persistent sessions across stateless turns.".into(),
            reply_to: None,
        },
        ThreadEntry {
            id: 2,
            sender: "Human".into(),
            is_human: true,
            content: "Constraint: avoid duplicating studio context logic in src-tauri/src/app/studio.rs and preserve exact branch names.".into(),
            reply_to: None,
        },
        ThreadEntry {
            id: 3,
            sender: "Human".into(),
            is_human: true,
            content: "Checking in on the parent spec?".into(),
            reply_to: Some(1),
        },
    ];
    let digest = build_rolling_thread_digest(&entries, 1, &[], 260).expect("digest");
    assert!(digest.chars().count() <= 260);
    assert!(digest.contains("Referenced earlier message(s):"));
    assert!(
        !digest.ends_with("Earlier thread specs & decisions (chronological):"),
        "must not emit a dangling section header when no bullet fits: {digest}"
    );
}
