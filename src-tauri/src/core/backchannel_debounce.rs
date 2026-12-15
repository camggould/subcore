use std::collections::{HashSet, VecDeque};

use crate::core::backchannel::{BackchannelAddressMode, BackchannelMessage};
use crate::core::rooms::RoomEvent;

/// Trailing burst-coalesce debounce window for human room messages (ms).
pub const RELAY_USER_DEBOUNCE_MS: u64 = 650;
/// Trailing burst-coalesce debounce window for peer/agent room messages (ms).
pub const RELAY_PEER_DEBOUNCE_MS: u64 = 1400;
/// Base staggered delay before consulting a secondary OpenRoom/Bystander candidate
/// once a peer has already answered the same trigger (ms).
pub const STAGGER_BASE_AFTER_REPLY_MS: u64 = 1600;
/// Additional per-slot stagger increment for subsequent candidates (ms).
pub const STAGGER_STEP_MS: u64 = 700;
/// Maximum bounded deterministic jitter added to break lockstep timing (ms).
pub const STAGGER_JITTER_MAX_MS: u64 = 800;
/// Brief fallback stagger when an earlier candidate declined QUIET (ms).
pub const STAGGER_FALLBACK_BASE_MS: u64 = 250;
pub const STAGGER_FALLBACK_JITTER_MAX_MS: u64 = 350;

/// Decision returned after reloading the room log before consulting an OpenRoom/Bystander agent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DebounceDecision {
    /// Proceed with consulting this candidate using the freshly loaded room log.
    Proceed { prior_peer_replies: usize },
    /// Abort remaining candidates because a newer human message arrived or the reply cap was met.
    SkipStaleOrSatisfied,
}

/// Decision returned right before appending a generated reply to the room log.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReplyAcceptDecision {
    Accept,
    SkipStaleOrCapped,
    SkipRedundant,
}

/// Coalesce an incoming room event into `current` (if same room) or merge it into `deferred`
/// (if for another room), preserving human-message priority over concurrent peer replies.
pub fn coalesce_queued_room_event(
    current: &mut RoomEvent,
    incoming: RoomEvent,
    deferred: &mut VecDeque<RoomEvent>,
) {
    if incoming.room_id != current.room_id {
        if let Some(existing) = deferred.iter_mut().find(|ev| ev.room_id == incoming.room_id) {
            if !(existing.message.sender_id == "user" && incoming.message.sender_id != "user") {
                *existing = incoming;
            }
        } else {
            deferred.push_back(incoming);
        }
        return;
    }
    if current.message.sender_id == "user" && incoming.message.sender_id != "user" {
        return;
    }
    *current = incoming;
}

/// Determine how many queued candidates should run in the next dispatch wave.
/// Explicitly `Addressed` candidates run concurrently (up to remaining reply slots),
/// while `OpenRoom` and `Bystander` candidates are staggered one at a time so each peer
/// sees earlier replies before deciding whether to speak.
pub fn next_dispatch_wave_len(
    modes: &[BackchannelAddressMode],
    remaining_slots: usize,
) -> usize {
    if remaining_slots == 0 || modes.is_empty() {
        return 0;
    }
    if modes[0] == BackchannelAddressMode::Addressed {
        modes
            .iter()
            .take(remaining_slots)
            .take_while(|m| **m == BackchannelAddressMode::Addressed)
            .count()
    } else {
        1
    }
}

/// Deterministic FNV-1a jitter in `0..=max_ms` keyed on `(trigger_id, agent_id, slot_index)`.
fn deterministic_jitter_ms(trigger_id: u64, agent_id: &str, slot_index: usize, max_ms: u64) -> u64 {
    if max_ms == 0 {
        return 0;
    }
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for b in trigger_id.to_le_bytes() {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    for b in agent_id.as_bytes() {
        hash ^= u64::from(*b);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    for b in (slot_index as u64).to_le_bytes() {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    hash % (max_ms + 1)
}

/// Compute the staggered debounce delay (ms) before consulting a room candidate.
///
/// - Explicitly `Addressed` candidates and the first `OpenRoom` candidate (with 0 prior peer
///   replies) start immediately (`0ms`).
/// - When an earlier candidate declined `QUIET` (`prior_peer_replies == 0`), the fallback
///   candidate waits only a brief stagger (`250..=600ms`).
/// - Once at least one peer has replied, subsequent `OpenRoom` / `Bystander` candidates wait
///   a staggered debounce window (`1600..=4500ms`) so overlapping replies naturally yield.
pub fn staggered_reply_delay_ms(
    mode: BackchannelAddressMode,
    slot_index: usize,
    prior_peer_replies: usize,
    trigger_id: u64,
    agent_id: &str,
) -> u64 {
    match mode {
        BackchannelAddressMode::Addressed | BackchannelAddressMode::AutonomousImpulse => 0,
        BackchannelAddressMode::OpenRoom if slot_index == 0 && prior_peer_replies == 0 => 0,
        BackchannelAddressMode::OpenRoom | BackchannelAddressMode::Bystander => {
            if prior_peer_replies == 0 {
                STAGGER_FALLBACK_BASE_MS
                    + deterministic_jitter_ms(
                        trigger_id,
                        agent_id,
                        slot_index,
                        STAGGER_FALLBACK_JITTER_MAX_MS,
                    )
            } else {
                let extra_slots = slot_index.saturating_sub(1) as u64;
                let step = extra_slots.saturating_mul(STAGGER_STEP_MS).min(2100);
                let jitter =
                    deterministic_jitter_ms(trigger_id, agent_id, slot_index, STAGGER_JITTER_MAX_MS);
                STAGGER_BASE_AFTER_REPLY_MS + step + jitter
            }
        }
    }
}

/// Inspect the latest room log against `trigger` to decide whether another OpenRoom/Bystander
/// candidate should still be consulted.
pub fn evaluate_open_room_debounce(
    room_messages: &[BackchannelMessage],
    trigger: &BackchannelMessage,
    max_responders: usize,
) -> DebounceDecision {
    let mut prior_peer_replies = 0usize;
    for msg in room_messages.iter().filter(|m| m.id > trigger.id) {
        if msg.sender_id == "user" {
            return DebounceDecision::SkipStaleOrSatisfied;
        }
        if msg.sender_id != trigger.sender_id {
            prior_peer_replies += 1;
        }
    }
    if prior_peer_replies >= max_responders {
        DebounceDecision::SkipStaleOrSatisfied
    } else {
        DebounceDecision::Proceed { prior_peer_replies }
    }
}

/// Prevent a redundant second OpenRoom wave when an agent just posted an unaddressed reply
/// to a human message: sibling agents already had a debounced turn on that human trigger
/// with visibility into this reply.
pub fn should_skip_unaddressed_user_reply_cascade(
    room_messages: &[BackchannelMessage],
    trigger: &BackchannelMessage,
    addressed_ids: &[String],
) -> bool {
    if trigger.sender_id == "user" || !addressed_ids.is_empty() {
        return false;
    }
    let Some(parent_id) = trigger.reply_to else {
        return false;
    };
    room_messages
        .iter()
        .find(|m| m.id == parent_id)
        .is_some_and(|parent| parent.sender_id == "user")
}

/// Return the sender name if the latest room message is already a peer reply to a human message,
/// so secondary OpenRoom candidates know a peer has already answered.
pub fn latest_peer_reply_sender(room_messages: &[BackchannelMessage]) -> Option<&str> {
    let last = room_messages.last()?;
    if last.sender_id == "user" {
        return None;
    }
    let parent_id = last.reply_to?;
    let parent = room_messages.iter().find(|m| m.id == parent_id)?;
    if parent.sender_id == "user" {
        Some(last.sender_name.as_str())
    } else {
        None
    }
}

/// Collect sibling agent reply bodies already posted after `trigger.id` (excluding the trigger
/// sender and `candidate_agent_id`) for overlap deduplication.
pub fn prior_peer_reply_texts<'a>(
    room_messages: &'a [BackchannelMessage],
    trigger: &BackchannelMessage,
    candidate_agent_id: &str,
) -> Vec<&'a str> {
    room_messages
        .iter()
        .filter(|m| {
            m.id > trigger.id
                && m.sender_id != "user"
                && m.sender_id != trigger.sender_id
                && m.sender_id != candidate_agent_id
        })
        .map(|m| m.content.as_str())
        .collect()
}

fn normalize_words(text: &str) -> Vec<String> {
    text.to_ascii_lowercase()
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(String::from)
        .collect()
}

fn is_stop_word(w: &str) -> bool {
    matches!(
        w,
        "the" | "and" | "for" | "that" | "this" | "with" | "from" | "you" | "your" | "are" | "was"
            | "were" | "just" | "too" | "also" | "can" | "will" | "not" | "but" | "its" | "into"
            | "onto" | "about" | "here" | "there" | "some" | "more" | "very" | "all" | "any"
            | "has" | "have" | "had" | "been" | "being" | "would" | "could" | "should" | "out"
            | "now" | "then" | "than" | "them" | "they" | "their" | "our" | "his" | "her" | "she"
            | "him" | "who" | "what" | "when" | "where" | "how" | "why" | "yeah" | "yep" | "hey"
    )
}

fn content_token_set(words: &[String]) -> HashSet<&str> {
    words
        .iter()
        .map(String::as_str)
        .filter(|w| {
            let has_digit = w.chars().any(|c| c.is_ascii_digit());
            (has_digit || w.len() >= 3) && !is_stop_word(w)
        })
        .collect()
}

fn is_brief_acknowledgment(words: &[String]) -> bool {
    if words.is_empty() || words.len() > 6 {
        return false;
    }
    words.iter().all(|w| {
        matches!(
            w.as_str(),
            "ok" | "okay" | "yep" | "yeah" | "yup" | "yes" | "sure" | "nice" | "cool" | "agreed"
                | "same" | "here" | "word" | "bet" | "done" | "got" | "it" | "on" | "im" | "i"
                | "m" | "sounds" | "good" | "looks" | "great" | "clean" | "makes" | "sense"
                | "will" | "do" | "fair" | "true" | "totally" | "definitely" | "absolutely"
                | "thanks" | "thank" | "you" | "gotcha" | "roger" | "copy" | "to" | "me" | "too"
                | "count" | "in" | "all" | "set" | "sgtm" | "lgtm"
        )
    })
}

fn extract_media_and_urls(text: &str) -> HashSet<String> {
    let mut out = HashSet::new();
    let mut rest = text;
    while let Some(s) = rest.find("[[image:") {
        let sub = &rest[s..];
        if let Some(e) = sub.find("]]") {
            out.insert(sub[..e + 2].to_ascii_lowercase());
            rest = &sub[e + 2..];
        } else {
            break;
        }
    }
    for tok in text.split_whitespace() {
        let trimmed = tok.trim_matches(|c: char| matches!(c, '(' | ')' | '[' | ']' | '<' | '>' | '"' | '\'' | ',' | '.'));
        if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
            out.insert(trimmed.to_ascii_lowercase());
        }
    }
    out
}

fn numeric_token_set(words: &[String]) -> HashSet<&str> {
    words
        .iter()
        .map(String::as_str)
        .filter(|w| w.chars().any(|c| c.is_ascii_digit()))
        .collect()
}

/// Return true when `candidate` substantially overlaps with or duplicates an earlier sibling
/// agent's reply on the same open-room trigger.
pub fn is_redundant_peer_reply(candidate: &str, prior_replies: &[&str]) -> bool {
    let cand_words = normalize_words(candidate);
    if cand_words.is_empty() || prior_replies.is_empty() {
        return false;
    }
    let cand_media = extract_media_and_urls(candidate);
    let cand_tokens = content_token_set(&cand_words);
    let cand_nums = numeric_token_set(&cand_words);
    let cand_is_ack = is_brief_acknowledgment(&cand_words);

    for prior in prior_replies {
        let prior_words = normalize_words(prior);
        if prior_words.is_empty() {
            continue;
        }
        // New image or URL evidence not present in the prior reply is distinct signal.
        if !cand_media.is_empty() {
            let prior_media = extract_media_and_urls(prior);
            if cand_media.iter().any(|m| !prior_media.contains(m)) {
                continue;
            }
        }
        // Distinct numeric identifiers (e.g. task/PR/port numbers) are separate commitments.
        if !cand_nums.is_empty() {
            let prior_nums = numeric_token_set(&prior_words);
            if !prior_nums.is_empty() && cand_nums.iter().any(|n| !prior_nums.contains(n)) {
                continue;
            }
        }
        if cand_words == prior_words {
            return true;
        }
        if cand_is_ack && is_brief_acknowledgment(&prior_words) {
            return true;
        }

        let prior_tokens = content_token_set(&prior_words);
        if cand_tokens.is_empty() || prior_tokens.is_empty() {
            continue;
        }
        let shared = cand_tokens.intersection(&prior_tokens).count();
        if shared == 0 {
            continue;
        }
        let union = cand_tokens.len() + prior_tokens.len() - shared;
        let jaccard = shared as f32 / union as f32;
        let coverage = shared as f32 / cand_tokens.len() as f32;

        if cand_tokens.len() <= 2 {
            if coverage >= 0.85 {
                return true;
            }
        } else if jaccard >= 0.52 || (shared >= 3 && coverage >= 0.72) {
            return true;
        }
    }
    false
}

/// Final freshness and redundancy gate right before appending a generated room reply.
pub fn evaluate_generated_reply(
    mode: BackchannelAddressMode,
    room_messages: &[BackchannelMessage],
    trigger: &BackchannelMessage,
    candidate_agent_id: &str,
    reply_text: &str,
    max_responders: usize,
) -> ReplyAcceptDecision {
    if mode == BackchannelAddressMode::Addressed {
        return ReplyAcceptDecision::Accept;
    }
    let prior_texts = prior_peer_reply_texts(room_messages, trigger, candidate_agent_id);
    if prior_texts.len() >= max_responders {
        return ReplyAcceptDecision::SkipStaleOrCapped;
    }
    if !prior_texts.is_empty()
        && matches!(
            evaluate_open_room_debounce(room_messages, trigger, max_responders),
            DebounceDecision::SkipStaleOrSatisfied
        )
    {
        return ReplyAcceptDecision::SkipStaleOrCapped;
    }
    if is_redundant_peer_reply(reply_text, &prior_texts) {
        return ReplyAcceptDecision::SkipRedundant;
    }
    ReplyAcceptDecision::Accept
}

#[cfg(test)]
mod tests {
    use super::*;

    fn msg(id: u64, sender_id: &str, sender_name: &str, content: &str, reply_to: Option<u64>) -> BackchannelMessage {
        BackchannelMessage {
            id,
            sender_id: sender_id.to_string(),
            sender_name: sender_name.to_string(),
            sender_accent: "#38bdf8".to_string(),
            sender_avatar_url: None,
            content: content.to_string(),
            reply_to,
            reply_preview: None,
            reactions: Vec::new(),
            timestamp: "2026-01-01T00:00:00Z".to_string(),
        }
    }

    #[test]
    fn wave_len_parallelizes_addressed_and_staggers_open_room_and_bystanders() {
        use BackchannelAddressMode::*;
        assert_eq!(next_dispatch_wave_len(&[Addressed, Addressed, Bystander], 3), 2);
        assert_eq!(next_dispatch_wave_len(&[Addressed, Addressed], 1), 1);
        assert_eq!(next_dispatch_wave_len(&[OpenRoom, OpenRoom, OpenRoom], 2), 1);
        assert_eq!(next_dispatch_wave_len(&[Bystander, OpenRoom], 2), 1);
        assert_eq!(next_dispatch_wave_len(&[], 2), 0);
    }

    #[test]
    fn staggered_delay_keeps_first_responder_fast_and_staggers_secondary_peers() {
        use BackchannelAddressMode::*;
        assert_eq!(staggered_reply_delay_ms(Addressed, 0, 0, 10, "alpha"), 0);
        assert_eq!(staggered_reply_delay_ms(Addressed, 1, 1, 10, "beta"), 0);
        assert_eq!(staggered_reply_delay_ms(OpenRoom, 0, 0, 10, "alpha"), 0);

        // Fallback after QUIET stays brief
        let fallback = staggered_reply_delay_ms(OpenRoom, 1, 0, 10, "beta");
        assert!((STAGGER_FALLBACK_BASE_MS..=STAGGER_FALLBACK_BASE_MS + STAGGER_FALLBACK_JITTER_MAX_MS).contains(&fallback));

        // Secondary peer after a prior reply waits the full staggered debounce window
        let after_reply_1 = staggered_reply_delay_ms(OpenRoom, 1, 1, 10, "beta");
        let after_reply_2 = staggered_reply_delay_ms(OpenRoom, 2, 1, 10, "gamma");
        assert!((STAGGER_BASE_AFTER_REPLY_MS..=STAGGER_BASE_AFTER_REPLY_MS + STAGGER_JITTER_MAX_MS).contains(&after_reply_1));
        assert!(after_reply_2 >= STAGGER_BASE_AFTER_REPLY_MS + STAGGER_STEP_MS);

        // Deterministic for identical inputs
        assert_eq!(after_reply_1, staggered_reply_delay_ms(OpenRoom, 1, 1, 10, "beta"));
    }

    #[test]
    fn evaluate_debounce_aborts_on_newer_user_message_or_satisfied_cap() {
        let trigger = msg(10, "user", "Human", "anyone checking the build?", None);
        let peer_reply = msg(11, "alpha", "Alpha", "checking now", Some(10));
        let peer_reply_2 = msg(12, "beta", "Beta", "running ios tests too", Some(10));
        let newer_user = msg(12, "user", "Human", "actually hold off", None);

        assert_eq!(
            evaluate_open_room_debounce(&[trigger.clone()], &trigger, 2),
            DebounceDecision::Proceed { prior_peer_replies: 0 }
        );
        assert_eq!(
            evaluate_open_room_debounce(&[trigger.clone(), peer_reply.clone()], &trigger, 2),
            DebounceDecision::Proceed { prior_peer_replies: 1 }
        );
        assert_eq!(
            evaluate_open_room_debounce(&[trigger.clone(), peer_reply.clone(), peer_reply_2], &trigger, 2),
            DebounceDecision::SkipStaleOrSatisfied
        );
        assert_eq!(
            evaluate_open_room_debounce(&[trigger.clone(), peer_reply, newer_user], &trigger, 2),
            DebounceDecision::SkipStaleOrSatisfied
        );
    }

    #[test]
    fn cascade_guard_skips_only_unaddressed_agent_replies_to_user_messages() {
        let user_msg = msg(10, "user", "Human", "how's the PR looking?", None);
        let agent_reply_to_user = msg(11, "alpha", "Alpha", "tests are green", Some(10));
        let agent_unprompted = msg(12, "alpha", "Alpha", "found a neat paper", None);
        let agent_reply_to_agent = msg(13, "beta", "Beta", "link it", Some(12));
        let log = vec![
            user_msg.clone(),
            agent_reply_to_user.clone(),
            agent_unprompted.clone(),
            agent_reply_to_agent.clone(),
        ];

        assert!(should_skip_unaddressed_user_reply_cascade(&log, &agent_reply_to_user, &[]));
        assert!(!should_skip_unaddressed_user_reply_cascade(
            &log,
            &agent_reply_to_user,
            &["beta".to_string()]
        ));
        assert!(!should_skip_unaddressed_user_reply_cascade(&log, &user_msg, &[]));
        assert!(!should_skip_unaddressed_user_reply_cascade(&log, &agent_unprompted, &[]));
        assert!(!should_skip_unaddressed_user_reply_cascade(&log, &agent_reply_to_agent, &[]));

        assert_eq!(
            latest_peer_reply_sender(&[user_msg.clone(), agent_reply_to_user]),
            Some("Alpha")
        );
        assert_eq!(latest_peer_reply_sender(&[user_msg]), None);
    }

    #[test]
    fn redundancy_detector_drops_overlapping_echoes_and_keeps_distinct_replies() {
        let prior = [
            "On it, checking the Backchannel relay in hub.rs now.",
            "The light mode contrast on modal borders looks off in theme-light.css.",
        ];
        // Overlapping paraphrases -> dropped
        assert!(is_redundant_peer_reply(
            "I'm on it too, checking hub.rs for the Backchannel relay.",
            &prior
        ));
        assert!(is_redundant_peer_reply(
            "Yeah the modal borders in theme-light.css need darker contrast in light mode.",
            &prior
        ));
        // Distinct follow-up -> kept
        assert!(!is_redundant_peer_reply(
            "I'll run the iOS simulator suite after you push.",
            &prior
        ));
        // Different numeric task IDs -> kept even with high surrounding text overlap
        assert!(!is_redundant_peer_reply(
            "I'll grab task 15 in the backend queue",
            &["I'll grab task 14 in the backend queue"]
        ));
        assert!(is_redundant_peer_reply("I can grab task 14", &["I'll grab task 14"]));
        // Duplicate brief acknowledgments -> dropped; substantive follow-up -> kept
        assert!(is_redundant_peer_reply("Got it, sounds good!", &["Sounds good, on it!"]));
        assert!(!is_redundant_peer_reply(
            "Got it, I'll inspect the SwiftUI composer scroll behavior.",
            &["Sounds good, on it!"]
        ));
        // New media attachment -> kept even with brief text
        assert!(!is_redundant_peer_reply(
            "Checking hub.rs [[image:/gallery/capture-1.png]]",
            &prior
        ));
    }

    #[test]
    fn coalesce_preserves_human_priority_and_defers_other_rooms() {
        let mut current = RoomEvent {
            room_id: "general".into(),
            message: msg(10, "user", "Human", "first line", None),
        };
        let mut deferred = VecDeque::new();

        // Peer reply does not overwrite pending human trigger
        coalesce_queued_room_event(
            &mut current,
            RoomEvent {
                room_id: "general".into(),
                message: msg(11, "alpha", "Alpha", "reply", Some(10)),
            },
            &mut deferred,
        );
        assert_eq!(current.message.id, 10);

        // Newer human message in same room coalesces
        coalesce_queued_room_event(
            &mut current,
            RoomEvent {
                room_id: "general".into(),
                message: msg(12, "user", "Human", "second line", None),
            },
            &mut deferred,
        );
        assert_eq!(current.message.id, 12);

        // Different room is deferred and burst-coalesced without losing human priority
        coalesce_queued_room_event(
            &mut current,
            RoomEvent {
                room_id: "design".into(),
                message: msg(1, "user", "Human", "check header", None),
            },
            &mut deferred,
        );
        coalesce_queued_room_event(
            &mut current,
            RoomEvent {
                room_id: "design".into(),
                message: msg(2, "alpha", "Alpha", "checking", Some(1)),
            },
            &mut deferred,
        );
        assert_eq!(current.message.id, 12);
        assert_eq!(deferred.len(), 1);
        assert_eq!(deferred[0].room_id, "design");
        assert_eq!(deferred[0].message.id, 1);
        coalesce_queued_room_event(
            &mut current,
            RoomEvent {
                room_id: "design".into(),
                message: msg(3, "user", "Human", "also check sidebar", None),
            },
            &mut deferred,
        );
        assert_eq!(deferred.len(), 1);
        assert_eq!(deferred[0].message.id, 3);
    }

    #[test]
    fn evaluate_generated_reply_deduplicates_open_room_but_allows_addressed_and_distinct() {
        use BackchannelAddressMode::*;
        let trigger = msg(10, "user", "Human", "anyone free to check hub.rs?", None);
        let peer_a = msg(11, "alpha", "Alpha", "On it, checking hub.rs relay logic now.", Some(10));
        let newer_user = msg(12, "user", "Human", "wait also check rooms.rs", None);

        // First responder still posts even if human followed up while it was generating
        assert_eq!(
            evaluate_generated_reply(OpenRoom, &[trigger.clone(), newer_user.clone()], &trigger, "alpha", "Checking hub.rs now.", 2),
            ReplyAcceptDecision::Accept
        );
        // Secondary responder with overlapping reply is rejected as redundant
        assert_eq!(
            evaluate_generated_reply(OpenRoom, &[trigger.clone(), peer_a.clone()], &trigger, "beta", "I'm on it too, checking hub.rs relay logic.", 2),
            ReplyAcceptDecision::SkipRedundant
        );
        // Secondary responder with distinct follow-up is accepted
        assert_eq!(
            evaluate_generated_reply(OpenRoom, &[trigger.clone(), peer_a.clone()], &trigger, "beta", "I'll add unit tests for the debounce wave.", 2),
            ReplyAcceptDecision::Accept
        );
        // Secondary responder yields if a newer human message landed after peer_a already replied
        assert_eq!(
            evaluate_generated_reply(OpenRoom, &[trigger.clone(), peer_a.clone(), newer_user], &trigger, "beta", "I'll add unit tests.", 2),
            ReplyAcceptDecision::SkipStaleOrCapped
        );
        // Explicitly addressed peer is never deduplicated against another peer
        assert_eq!(
            evaluate_generated_reply(Addressed, &[trigger.clone(), peer_a], &trigger, "beta", "On it, checking hub.rs relay logic now.", 2),
            ReplyAcceptDecision::Accept
        );
    }
}
