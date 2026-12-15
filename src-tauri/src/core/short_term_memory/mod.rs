//! Low-energy, pure-Rust Short-Term Memory & Rolling Thread/Spec Digest.
//!
//! Subcore runs Backchannel, 1-on-1 DM, and Peer DM turns as stateless cortex calls (zero
//! persistent LLM sessions, zero KV caches, ~0 W idle). This module deterministically derives
//! compact, token-bounded digests directly from existing logs and pinned task specs in < 1 ms
//! at 0 LLM tokens so specs, constraints, branches, and file paths survive across turns.

use std::collections::HashSet;

use crate::core::backchannel::BackchannelMessage;
use crate::core::peer_dms::PeerDmMessage;
use crate::schemas::ChatMessage;

pub const MAX_ACCEPTANCE_CRITERIA: usize = 6;
pub const MAX_CRITERION_CHARS: usize = 140;
pub const MAX_TASK_SPEC_CHARS: usize = 600;
pub const MAX_TASK_CONTEXT_REFS: usize = 8;
pub const MAX_ARCHIVED_DIGEST_ITEMS: usize = 6;
const LOOKBACK_WINDOW: usize = 64;
const MAX_THREAD_REFS: usize = 10;

#[derive(Debug, Clone)]
pub struct ThreadEntry {
    pub id: u64,
    pub sender: String,
    pub is_human: bool,
    pub content: String,
    pub reply_to: Option<u64>,
}

pub fn clip_single_line(raw: &str, max_chars: usize) -> String {
    let mut cleaned = String::with_capacity(raw.len());
    let mut rest = raw;
    while let Some(s) = rest.find("[[image:") {
        cleaned.push_str(&rest[..s]);
        rest = rest[s..].find("]]").map(|e| &rest[s + e + 2..]).unwrap_or("");
    }
    cleaned.push_str(rest);
    let clean = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
    if clean.chars().count() <= max_chars {
        clean
    } else if max_chars > 1 {
        format!("{}…", clean.chars().take(max_chars - 1).collect::<String>())
    } else {
        clean.chars().take(max_chars).collect()
    }
}

/// Parse semicolon, pipe, or newline-delimited acceptance criteria into a clean bounded list.
pub fn parse_criteria_list(raw: &str) -> Vec<String> {
    let (mut seen, mut out) = (HashSet::new(), Vec::new());
    for piece in raw.split([';', '|', '\n']) {
        let t = piece
            .trim()
            .trim_start_matches(['-', '*', '•', ' '])
            .trim_start_matches("[ ]")
            .trim_start_matches("[x]")
            .trim_start_matches("[X]")
            .trim();
        let b = t.as_bytes();
        let mut i = 0;
        while i < b.len() && b[i].is_ascii_digit() && i < 3 { i += 1; }
        let stripped = if i > 0 && i < b.len() && matches!(b[i], b'.' | b')') { t[i + 1..].trim_start() } else { t };
        let clean = clip_single_line(stripped, MAX_CRITERION_CHARS);
        if clean.chars().count() >= 3 && seen.insert(clean.to_ascii_lowercase()) {
            out.push(clean);
            if out.len() >= MAX_ACCEPTANCE_CRITERIA { break; }
        }
    }
    out
}

fn push_unique_ref(refs: &mut Vec<String>, seen: &mut HashSet<String>, candidate: String, max_refs: usize) {
    let c = candidate.trim().to_string();
    if c.len() >= 3 && c.chars().count() <= 96 && refs.len() < max_refs && seen.insert(c.to_ascii_lowercase()) {
        refs.push(c);
    }
}

/// Deterministically extract exact technical anchors (file paths, branch names, backticked
/// commands/symbols, PR/task refs, PR URLs) so stateless turns never drop or hallucinate them.
pub fn extract_technical_refs(text: &str, max_refs: usize) -> Vec<String> {
    if max_refs == 0 || text.trim().is_empty() { return Vec::new(); }
    let (mut seen, mut refs) = (HashSet::new(), Vec::new());

    // 1. Inline backticked spans (skipping fenced code blocks).
    let mut rest = text;
    while let Some(s) = rest.find('`') {
        let after = &rest[s + 1..];
        if after.starts_with("``") {
            match after[2..].find("```") {
                Some(close) => { rest = &after[2 + close + 3..]; continue; }
                None => break,
            }
        }
        let Some(e) = after.find('`') else { break };
        let span = after[..e].trim();
        if !span.is_empty() && !span.contains('\n') && span.chars().count() <= 96 && looks_like_technical_span(span) {
            push_unique_ref(&mut refs, &mut seen, span.to_string(), max_refs);
        }
        rest = &after[e + 1..];
    }

    // 2. Bare paths, branches, PR URLs, and explicit PR/task/issue numbers.
    let tokens: Vec<&str> = text.split_whitespace().collect();
    for (idx, raw_tok) in tokens.iter().enumerate() {
        if refs.len() >= max_refs { break; }
        let tok = raw_tok.trim_matches(|c: char| "()[]<>,;:\"'`".contains(c)).trim_end_matches('.');
        if tok.len() < 3 { continue; }
        let low = tok.to_ascii_lowercase();
        if (low.starts_with("https://") || low.starts_with("http://"))
            && (low.contains("/pull/") || low.contains("/issues/") || low.contains("/commit/"))
        {
            push_unique_ref(&mut refs, &mut seen, tok.chars().take(96).collect(), max_refs);
        } else if ["agent/", "origin/", "feat/", "fix/"].iter().any(|p| low.starts_with(p))
            && tok.len() > 6
            && tok.chars().all(|c| c.is_ascii_alphanumeric() || "/-_.".contains(c))
        {
            push_unique_ref(&mut refs, &mut seen, tok.to_string(), max_refs);
        } else if looks_like_repo_path(tok) {
            push_unique_ref(&mut refs, &mut seen, tok.to_string(), max_refs);
        } else if let Some(digits) = tok.strip_prefix('#') {
            if !digits.is_empty() && digits.len() <= 5 && digits.chars().all(|c| c.is_ascii_digit()) {
                let prev = idx.checked_sub(1).and_then(|p| tokens.get(p))
                    .map(|t| t.trim_matches(|c: char| !c.is_ascii_alphanumeric()).to_ascii_lowercase());
                if let Some(prefix) = match prev.as_deref() {
                    Some("pr") => Some("PR "),
                    Some("task") => Some("task "),
                    Some("issue") => Some("issue "),
                    _ => None,
                } {
                    push_unique_ref(&mut refs, &mut seen, format!("{prefix}#{digits}"), max_refs);
                }
            }
        }
    }
    refs
}

fn looks_like_technical_span(span: &str) -> bool {
    let low = span.to_ascii_lowercase();
    ["./", "cargo ", "node ", "git ", "gh ", "npm ", "agent/", "origin/"].iter().any(|p| low.starts_with(p))
        || looks_like_repo_path(span)
        || (span.len() >= 4 && !span.contains(' ') && (span.contains('_') || span.contains("::") || span.contains('/')))
}

fn looks_like_repo_path(tok: &str) -> bool {
    if tok.contains('@') || tok.starts_with("http://") || tok.starts_with("https://") { return false; }
    let low = tok.to_ascii_lowercase();
    const PREFIXES: &[&str] = &["src-tauri/", "src/", "web/", "ios/", "scripts/", "/workspace/", "./scripts/", "tests/", "docs/"];
    if PREFIXES.iter().any(|p| low.starts_with(p)) && tok.len() >= 6 {
        return tok.chars().all(|c| c.is_ascii_alphanumeric() || "/-_.:".contains(c));
    }
    const EXTS: &[&str] = &[".rs", ".js", ".mjs", ".ts", ".tsx", ".swift", ".css", ".html", ".sh", ".toml", ".json", ".md", ".py"];
    EXTS.iter().any(|ext| low.ends_with(ext))
        && tok.len() >= 5 && !tok.starts_with('.')
        && tok.chars().all(|c| c.is_ascii_alphanumeric() || "/-_.".contains(c))
}

fn is_low_signal_chatter(clean_lower: &str) -> bool {
    let t = clean_lower.trim_matches(|c: char| !c.is_ascii_alphanumeric() && c != ' ');
    matches!(
        t,
        "" | "ok" | "okay" | "k" | "kk" | "lol" | "lmao" | "haha" | "hahaha" | "nice" | "cool"
            | "bet" | "word" | "yep" | "yup" | "nope" | "nah" | "yeah" | "yes" | "no" | "true"
            | "fair" | "thanks" | "thank you" | "ty" | "got it" | "sounds good" | "makes sense"
            | "on it" | "quiet" | "pass" | "lgtm" | "ship it"
    )
}

fn norm_tokens(text: &str) -> HashSet<String> {
    text.split(|c: char| !c.is_ascii_alphanumeric())
        .map(|w| w.to_ascii_lowercase())
        .filter(|w| {
            w.len() >= 3 && !matches!(
                w.as_str(),
                "the" | "and" | "for" | "with" | "this" | "that" | "from" | "into"
                    | "have" | "just" | "about" | "your" | "you" | "are" | "was" | "will" | "can"
            )
        })
        .collect()
}

fn jaccard_overlap(a: &HashSet<String>, b: &HashSet<String>) -> f32 {
    if a.is_empty() || b.is_empty() { return 0.0; }
    let union = a.union(b).count() as f32;
    if union <= 0.0 { 0.0 } else { a.intersection(b).count() as f32 / union }
}

/// Pure-Rust salience score for retaining older messages that hold specs, constraints,
/// decisions, or technical anchors across stateless turns.
pub(crate) fn score_spec_salience(entry: &ThreadEntry, age_from_tail: usize) -> f32 {
    let clean = clip_single_line(&entry.content, 500);
    let char_len = clean.chars().count();
    let lower = clean.to_ascii_lowercase();
    if is_low_signal_chatter(&lower) { return 0.0; }
    let refs = extract_technical_refs(&entry.content, 4);
    if char_len < 18 && refs.is_empty() && !clean.contains('?') { return 0.0; }

    let mut score = if entry.is_human { 2.2 } else { 0.55 };
    const CONSTRAINTS: &[&str] = &[
        "must ", "never ", "don't ", "don’t ", "do not ", "avoid ", "without ",
        "no persistent", "no kv", "only ", "keep ", "make sure", "instead of", "cap ", "limit ",
    ];
    score += (CONSTRAINTS.iter().filter(|kw| lower.contains(*kw)).count() as f32 * 0.95).min(2.2);

    const SPEC_SIGNALS: &[&str] = &[
        "spec", "criteria", "acceptance", "requirement", "constraint", "goal", "scope", "plan",
        "decision", "agreed", "branch", "draft pr", "verify", "test", "gate", "regression",
        "implement", "investigate", "refactor", "design", "fix ", "schema", "endpoint", "task #", "pr #",
    ];
    score += (SPEC_SIGNALS.iter().filter(|kw| lower.contains(*kw)).count() as f32 * 0.70).min(2.4);

    if entry.content.contains("\n- ") || entry.content.contains("\n* ") || entry.content.contains("\n1.")
        || (char_len >= 60 && (clean.contains("1)") || clean.contains("2)")))
    {
        score += 1.0;
    }
    score += (refs.len().min(3) as f32) * 0.75;
    if entry.is_human && clean.contains('?') && char_len >= 24 { score += 0.85; }
    if char_len >= 90 { score += 0.35; }
    score / (1.0 + (age_from_tail as f32) * 0.032)
}

/// Fold high-salience spec/decision messages into `archived_digest` right before `RoomLog`
/// drains old messages past `MAX_ROOM_MESSAGES`, so founding specs survive ring-buffer rotation.
pub fn summarize_evicted_messages(evicted: &[BackchannelMessage], existing: &[String]) -> Vec<String> {
    let mut out = existing.to_vec();
    let mut seen_tokens: Vec<HashSet<String>> = out.iter().map(|s| norm_tokens(s)).collect();
    for msg in evicted {
        let entry = ThreadEntry {
            id: msg.id, sender: msg.sender_name.clone(), is_human: msg.sender_id == "user",
            content: msg.content.clone(), reply_to: msg.reply_to,
        };
        if score_spec_salience(&entry, 0) < 2.25 { continue; }
        let line = format!("[#{}] {}: {}", msg.id, msg.sender_name, clip_single_line(&msg.content, 170));
        let toks = norm_tokens(&line);
        if seen_tokens.iter().any(|prev| jaccard_overlap(prev, &toks) >= 0.55) { continue; }
        seen_tokens.push(toks);
        out.push(line);
        if out.len() > MAX_ARCHIVED_DIGEST_ITEMS { out.remove(0); seen_tokens.remove(0); }
    }
    out
}

/// Build a compact, deterministic rolling digest of thread context outside the verbatim tail:
/// dangling `reply_to` parents, salient earlier specs/decisions (chronological), archived
/// founding items, and deduplicated technical anchors within a strict `max_chars` budget.
pub fn build_rolling_thread_digest(
    entries: &[ThreadEntry], verbatim_tail_len: usize, archived_digest: &[String], max_chars: usize,
) -> Option<String> {
    if max_chars < 120 { return None; }
    let older_end = entries.len().saturating_sub(verbatim_tail_len);
    let (older, tail) = (&entries[..older_end], &entries[older_end..]);
    if older.is_empty() && archived_digest.is_empty() { return None; }

    // 1. Recover full parent messages for any dangling `reply_to` pointers in the verbatim tail.
    let (mut recovered_ids, mut recovered_parents) = (HashSet::new(), Vec::new());
    for msg in tail.iter().rev() {
        if let Some(pid) = msg.reply_to {
            if !recovered_ids.contains(&pid) {
                if let Some(parent) = older.iter().find(|e| e.id == pid) {
                    recovered_ids.insert(pid);
                    recovered_parents.push(parent);
                    if recovered_parents.len() >= 2 { break; }
                }
            }
        }
    }
    recovered_parents.reverse();

    // 2. Score salient earlier messages (bounded lookback) and pick top non-duplicate specs.
    let lookback = &older[older.len().saturating_sub(LOOKBACK_WINDOW)..];
    let mut scored: Vec<(usize, f32, &ThreadEntry)> = lookback
        .iter().enumerate()
        .filter(|(_, e)| !recovered_ids.contains(&e.id))
        .filter_map(|(i, e)| {
            let s = score_spec_salience(e, lookback.len().saturating_sub(i));
            (s >= 1.65).then_some((i, s, e))
        })
        .collect();
    scored.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal).then_with(|| b.0.cmp(&a.0)));

    let mut chosen: Vec<(usize, &ThreadEntry)> = Vec::new();
    let mut chosen_tokens: Vec<HashSet<String>> = recovered_parents.iter().map(|p| norm_tokens(&p.content)).collect();
    for (idx, _, entry) in scored {
        if chosen.len() >= 5 { break; }
        let toks = norm_tokens(&entry.content);
        if chosen_tokens.iter().any(|prev| jaccard_overlap(prev, &toks) >= 0.55) { continue; }
        chosen_tokens.push(toks);
        chosen.push((idx, entry));
    }
    chosen.sort_by_key(|(idx, _)| *idx);

    // 3. Collect deduplicated technical refs (newest first across lookback + tail).
    let (mut ref_seen, mut active_refs) = (HashSet::new(), Vec::new());
    let ref_start = entries.len().saturating_sub(LOOKBACK_WINDOW + verbatim_tail_len);
    for entry in entries[ref_start..].iter().rev() {
        for r in extract_technical_refs(&entry.content, 4) {
            if ref_seen.insert(r.to_ascii_lowercase()) {
                active_refs.push(r);
                if active_refs.len() >= MAX_THREAD_REFS { break; }
            }
        }
        if active_refs.len() >= MAX_THREAD_REFS { break; }
    }
    if recovered_parents.is_empty() && chosen.is_empty() && archived_digest.is_empty() && active_refs.is_empty() {
        return None;
    }

    // 4. Assemble strictly within `max_chars`.
    let mut out = String::new();
    let append_capped = |buf: &mut String, line: &str| -> bool {
        let needed = line.chars().count() + usize::from(!buf.is_empty());
        if buf.chars().count() + needed > max_chars { return false; }
        if !buf.is_empty() { buf.push('\n'); }
        buf.push_str(line);
        true
    };
    let fmt_entry = |e: &ThreadEntry, cap: usize| {
        let pfx = if e.id > 0 { format!("[#{}] ", e.id) } else { String::new() };
        format!("  - {pfx}{}: {}", e.sender, clip_single_line(&e.content, cap))
    };

    let append_section = |buf: &mut String, header: &str, items: &[String]| {
        let Some(first) = items.first() else { return };
        let header_and_first = header.chars().count()
            + first.chars().count()
            + 1
            + usize::from(!buf.is_empty());
        if buf.chars().count() + header_and_first > max_chars {
            return;
        }
        let _ = append_capped(buf, header);
        for item in items {
            if !append_capped(buf, item) {
                break;
            }
        }
    };

    if !recovered_parents.is_empty() {
        let lines: Vec<String> = recovered_parents.iter().map(|p| fmt_entry(p, 240)).collect();
        append_section(&mut out, "Referenced earlier message(s):", &lines);
    }
    for item in archived_digest.iter().rev().take(3).rev() {
        if !append_capped(&mut out, &format!("- [archived] {}", clip_single_line(item, 160))) { break; }
    }
    if !chosen.is_empty() {
        let lines: Vec<String> = chosen.iter().map(|(_, e)| fmt_entry(e, 190)).collect();
        append_section(&mut out, "Earlier thread specs & decisions (chronological):", &lines);
    }
    if !active_refs.is_empty() {
        let refs_line = format!("Active refs: {}", active_refs.join(" · "));
        let rem = max_chars.saturating_sub(out.chars().count() + usize::from(!out.is_empty())).min(260);
        if rem >= 20 { let _ = append_capped(&mut out, &clip_single_line(&refs_line, rem)); }
    }
    (!out.is_empty()).then_some(out)
}

pub fn format_room_digest_block(messages: &[BackchannelMessage], archived_digest: &[String], verbatim_tail_len: usize) -> Option<String> {
    let entries: Vec<ThreadEntry> = messages.iter().map(|m| ThreadEntry {
        id: m.id, sender: m.sender_name.clone(), is_human: m.sender_id == "user", content: m.content.clone(), reply_to: m.reply_to,
    }).collect();
    let body = build_rolling_thread_digest(&entries, verbatim_tail_len, archived_digest, 1100)?;
    Some(format!("ROLLING ROOM THREAD & SPEC DIGEST (OLDER CONTEXT):\n{body}"))
}

pub fn format_dm_digest_block(messages: &[ChatMessage], user_name: &str, verbatim_tail_len: usize) -> Option<String> {
    let entries: Vec<ThreadEntry> = messages.iter().map(|m| ThreadEntry {
        id: m.id.unwrap_or(0).max(0) as u64,
        sender: if m.role == "user" { user_name.to_string() } else { "You".to_string() },
        is_human: m.role == "user", content: m.content.clone(), reply_to: m.reply_to_id.and_then(|v| u64::try_from(v).ok()),
    }).collect();
    let body = build_rolling_thread_digest(&entries, verbatim_tail_len, &[], 900)?;
    Some(format!("=== ROLLING THREAD & SPEC DIGEST (EARLIER IN THIS CHAT) ===\n{body}"))
}

pub fn format_peer_dm_digest_block(messages: &[PeerDmMessage], verbatim_tail_len: usize) -> Option<String> {
    let entries: Vec<ThreadEntry> = messages.iter().map(|m| ThreadEntry {
        id: m.id, sender: m.from_name.clone(), is_human: false, content: m.content.clone(), reply_to: None,
    }).collect();
    let body = build_rolling_thread_digest(&entries, verbatim_tail_len, &[], 760)?;
    Some(format!("=== ROLLING PEER THREAD DIGEST ===\n{body}"))
}

#[cfg(test)]
mod tests;
