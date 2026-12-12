use std::collections::HashMap;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::schemas::{StateVector, StylePolicySnapshot};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VibeStyleDials {
    /// Target reply length in words (continuously adapted to user cadence + feedback).
    pub target_words: f64,
    /// -1.0 (soft/protective) .. +1.0 (blunt/challenging, zero fluff).
    pub directness: f64,
    /// Probability [0.0..0.6] of ending with a question (starts low to kill bland therapist tics).
    pub question_rate: f64,
    pub samples: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StyleLearnerState {
    pub user_avg_words: f64,
    /// 0.0 (formal) .. 1.0 (casual texting register, learned from user messages).
    pub casual_register: f64,
    pub per_vibe: HashMap<String, VibeStyleDials>,
    pub turns_observed: u64,
    pub last_assistant_had_question: bool,
    pub last_assistant_at: Option<DateTime<Utc>>,
    pub last_assistant_vibe: Option<String>,
    /// Learned ratio of messages where the user starts lowercase (group-chat feel).
    #[serde(default = "default_mid_ratio")]
    pub lowercase_ratio: f64,
    /// Learned ratio of messages where the user omits trailing periods.
    #[serde(default = "default_mid_ratio")]
    pub punctuation_loose_ratio: f64,
    /// Learned ratio of messages containing casual laugh/slang markers.
    #[serde(default = "default_low_ratio")]
    pub humor_slang_ratio: f64,
    /// Rolling window of recent representative user messages (<= 4) for live cadence mirroring.
    #[serde(default)]
    pub recent_user_samples: Vec<String>,
}

fn default_mid_ratio() -> f64 {
    0.45
}

fn default_low_ratio() -> f64 {
    0.25
}

impl Default for StyleLearnerState {
    fn default() -> Self {
        let mut per_vibe = HashMap::new();
        per_vibe.insert(
            "Worn Thin".to_string(),
            VibeStyleDials {
                target_words: 28.0,
                directness: -0.45,
                question_rate: 0.10,
                samples: 0,
            },
        );
        per_vibe.insert(
            "Locked In".to_string(),
            VibeStyleDials {
                target_words: 26.0,
                directness: 0.65,
                question_rate: 0.12,
                samples: 0,
            },
        );
        per_vibe.insert(
            "Scattered".to_string(),
            VibeStyleDials {
                target_words: 22.0,
                directness: 0.35,
                question_rate: 0.08,
                samples: 0,
            },
        );
        per_vibe.insert(
            "Off-Beat".to_string(),
            VibeStyleDials {
                target_words: 30.0,
                directness: 0.25,
                question_rate: 0.30,
                samples: 0,
            },
        );
        per_vibe.insert(
            "Clear".to_string(),
            VibeStyleDials {
                target_words: 30.0,
                directness: 0.30,
                question_rate: 0.18,
                samples: 0,
            },
        );

        Self {
            user_avg_words: 16.0,
            casual_register: 0.65,
            per_vibe,
            turns_observed: 0,
            last_assistant_had_question: false,
            last_assistant_at: None,
            last_assistant_vibe: None,
            lowercase_ratio: 0.45,
            punctuation_loose_ratio: 0.55,
            humor_slang_ratio: 0.25,
            recent_user_samples: Vec::new(),
        }
    }
}

/// Pure-Rust Continuous Style & Cadence Learner (0 LLM tokens).
///
/// Mirrors the user's real texting cadence, adapts directness & brevity per state from
/// implicit reply engagement and explicit feedback, and eliminates hardcoded AI persona scripts.
pub struct StyleLearner {
    pub state: StyleLearnerState,
}

impl StyleLearner {
    pub fn new(persisted: Option<StyleLearnerState>) -> Self {
        Self {
            state: persisted.unwrap_or_default(),
        }
    }

    fn detect_casual_score(text: &str) -> f64 {
        let trimmed = text.trim();
        if trimmed.is_empty() {
            return 0.5;
        }
        let lower = trimmed.to_ascii_lowercase();
        let mut score = 0.45_f64;

        // Lowercase sentence start or missing terminal period = casual texting register
        if trimmed
            .chars()
            .next()
            .map(|c| c.is_ascii_lowercase())
            .unwrap_or(false)
        {
            score += 0.20;
        }
        if !trimmed.ends_with('.') && !trimmed.ends_with('?') && !trimmed.ends_with('!') {
            score += 0.15;
        }
        let slang_hits = [
            "yeah", "nah", "lol", "lmao", "tbh", "idk", "imo", "lit", "sick", "bro", "man",
            "gonna", "wanna", "kinda", "eh ", "hmmm", "hmm", "don't", "can't", "i'm", "it's",
        ]
        .iter()
        .filter(|kw| lower.contains(*kw))
        .count();
        score += (slang_hits as f64 * 0.12).min(0.35);

        score.clamp(0.10, 1.0)
    }

    fn is_curt_brushoff(text: &str) -> bool {
        let lower = text.trim().to_ascii_lowercase();
        let words = lower.split_whitespace().count();
        if words <= 2 {
            return matches!(
                lower.as_str(),
                "k" | "ok" | "okay" | "cool" | "fine" | "nah" | "nope" | "whatever" | "sure"
                    | "got it"
                    | "stop"
                    | "less"
            );
        }
        false
    }

    /// Explicit user signal that no reply is needed (always honored even after an assistant question).
    pub fn is_explicit_no_reply(text: &str) -> bool {
        let trimmed = text.trim();
        if trimmed.is_empty() || trimmed.contains('?') || trimmed.split_whitespace().count() > 10 {
            return false;
        }
        let norm = trimmed
            .to_ascii_lowercase()
            .replace('’', "'")
            .chars()
            .map(|c| if c.is_alphanumeric() || c == '\'' || c.is_whitespace() { c } else { ' ' })
            .collect::<String>();
        let joined = format!(
            " {} ",
            norm.split_whitespace().collect::<Vec<_>>().join(" ")
        );
        [
            " you don't have to reply ",
            " you dont have to reply ",
            " you do not have to reply ",
            " you don't need to reply ",
            " you dont need to reply ",
            " you do not need to reply ",
            " no need to reply ",
            " no need to respond ",
            " don't reply ",
            " dont reply ",
            " do not reply ",
            " no reply needed ",
            " don't bother replying ",
            " dont bother replying ",
        ]
        .iter()
        .any(|p| joined.contains(p))
    }

    fn has_needs_reply_cue(lower: &str) -> bool {
        let needs_reply_cues = [
            "what ", "how ", "why ", "when ", "where ", "who ", "which ",
            "can you", "could you", "would you", "should i", "do you",
            "tell me", "remind", "schedule", "check ", "help", "fix",
            "find ", "show ", "think ", "plan", "order", "set ", "turn ",
            "actually", "wait", "but ", "though", "also ", "btw",
            "tired", "exhausted", "stressed", "hurt", "sore", "sick",
            "http://", "https://", "[[image:",
        ];
        needs_reply_cues.iter().any(|c| lower.contains(c))
    }

    /// True when a short non-question user turn right after a non-question assistant message
    /// didn't hit a hard 0-token rule but may still be a conversational closer/backchannel
    /// worth checking with the fast on-device SmallModel (~150 ms, 0 cloud tokens).
    pub fn is_ambiguous_short_closure_candidate(text: &str) -> bool {
        let trimmed = text.trim();
        if trimmed.is_empty() || trimmed.starts_with('/') || trimmed.contains('?') {
            return false;
        }
        let words = trimmed.split_whitespace().count();
        if words == 0 || words > 8 {
            return false;
        }
        let lower = trimmed.to_ascii_lowercase().replace('’', "'");
        !Self::has_needs_reply_cue(&lower)
    }

    /// Zero-token Conversational Closure Gate (backwards-compatible wrapper assuming no open question).
    pub fn is_terminal_closure(text: &str, had_recent_assistant_reply: bool) -> bool {
        Self::is_terminal_closure_with_context(text, had_recent_assistant_reply, false)
    }

    /// Context-aware Zero-token Conversational Closure Gate:
    /// Detects natural terminal acknowledgments, emoji reactions, and sign-offs right after an
    /// assistant statement (never swallowing answers when the assistant just asked a question,
    /// unless the user explicitly said no reply is needed).
    pub fn is_terminal_closure_with_context(
        text: &str,
        had_recent_assistant_reply: bool,
        assistant_asked_question: bool,
    ) -> bool {
        if Self::is_explicit_no_reply(text) {
            return true;
        }
        if !had_recent_assistant_reply || assistant_asked_question {
            return false;
        }
        let trimmed = text.trim();
        if trimmed.is_empty() || trimmed.starts_with('/') || trimmed.contains('?') {
            return false;
        }
        let words: Vec<&str> = trimmed.split_whitespace().collect();
        if words.is_empty() || words.len() > 10 {
            return false;
        }
        let lower = trimmed
            .to_ascii_lowercase()
            .replace('’', "'");

        if Self::has_needs_reply_cue(&lower) {
            return false;
        }

        let norm_words: Vec<String> = words
            .iter()
            .map(|w| {
                w.trim_matches(|c: char| !c.is_alphanumeric() && c != '\'')
                    .to_ascii_lowercase()
            })
            .filter(|w| !w.is_empty())
            .collect();

        // Pure emoji / reaction-only messages (e.g. "🤣", "👍", "😂😂", "❤️") right after a statement.
        if norm_words.is_empty() && trimmed.chars().any(|c| !c.is_ascii() && !c.is_whitespace()) {
            return true;
        }

        let multi_word_closures = [
            "of course i will",
            "will do",
            "sounds good",
            "sounds great",
            "good call",
            "good point",
            "fair point",
            "good stuff",
            "got it",
            "makes sense",
            "fair enough",
            "for sure",
            "all good",
            "all set",
            "no worries",
            "no problem",
            "my bad",
            "i'm good",
            "im good",
            "love it",
            "love that",
            "uh huh",
            "appreciate it",
            "thank you",
            "good night",
            "talk later",
            "see ya",
            "catch you later",
            "haha yeah",
            "lol yeah",
            "you're funny",
            "youre funny",
        ];
        let short_exact_acks = [
            "yeah", "yea", "ya", "yup", "yep", "mhm", "mmhm", "uh", "huh",
            "gotcha", "thanks", "thx", "ty", "goodnight", "night", "ttyl",
            "bet", "word", "cool", "nice", "awesome", "sweet", "ok", "okay",
            "k", "kk", "alright", "aight", "bye", "haha", "hahaha", "lol",
            "lmao", "lmfao", "hehe", "fair", "true", "same", "facts",
            "valid", "noted", "rip", "mood", "np", "dope", "sick", "rad",
        ];

        // Short 1-3 word pure acks (never substring-matching "k" in "like" or "word" in "words"!).
        if !norm_words.is_empty()
            && norm_words.len() <= 3
            && norm_words
                .iter()
                .all(|w| short_exact_acks.contains(&w.as_str()))
        {
            return true;
        }

        // Multi-word closing phrases require word-boundary containment (padded spaces)
        let norm_joined = format!(" {} ", norm_words.join(" "));
        if multi_word_closures
            .iter()
            .any(|p| norm_joined.contains(&format!(" {p} ")))
        {
            return true;
        }
        false
    }

    /// Splits a model reply into 1..=4 natural texting bubbles when `<next/>` (or `<next />`)
    /// separators are emitted. Never splits inside fenced code blocks, and falls back cleanly
    /// to a single trimmed bubble when no separator is present.
    pub fn split_chat_bubbles(raw: &str) -> Vec<String> {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return Vec::new();
        }
        // Normalize `<next />` or `<NEXT/>` to `<next/>`, but avoid splitting inside ``` code blocks
        if trimmed.contains("```") {
            return vec![trimmed.to_string()];
        }
        let normalized = trimmed
            .replace("<next />", "<next/>")
            .replace("<NEXT/>", "<next/>")
            .replace("<NEXT />", "<next/>")
            .replace("<next>", "<next/>");

        let mut parts: Vec<String> = normalized
            .split("<next/>")
            .map(|p| p.trim().to_string())
            .filter(|p| !p.is_empty())
            .collect();

        if parts.len() > 4 {
            // Merge any overflow into the 4th bubble rather than dropping content
            let tail = parts.split_off(3).join("\n\n");
            parts.push(tail);
        }
        parts
    }

    fn has_humor_or_slang(lower: &str) -> bool {
        [
            "lol", "lmao", "haha", "hehe", "tbh", "ngl", "idk", "imo", "lit", "sick", "bro",
            "man", "bet", "yo ", "yo!", "fr", "wild", "vibe", "lowkey", "highkey", "gonna",
            "wanna", "kinda",
        ]
        .iter()
        .any(|kw| lower.contains(*kw))
    }

    /// Zero-token turn-level register classifier: lets Subcore shift gears instantaneously
    /// between group-chat banter ("yo" -> 8 words) and deep work ("walk me through..." -> 160 words)
    /// regardless of the slow-moving biometric Vibe state.
    pub fn classify_turn_register(user_text: &str) -> &'static str {
        let trimmed = user_text.trim();
        let lower = trimmed.to_ascii_lowercase().replace('’', "'");
        let words = trimmed.split_whitespace().count();

        let deep_cues = [
            "explain",
            "walk me through",
            "break down",
            "architecture",
            "how does",
            "why does",
            "why do",
            "compare",
            "tradeoff",
            "trade-off",
            "design",
            "implement",
            "debug",
            "refactor",
            "what do you think about",
            "help me plan",
            "deep dive",
            "analyze",
            "pros and cons",
            "step by step",
        ];
        let has_deep_cue = deep_cues.iter().any(|c| lower.contains(c));
        let question_marks = trimmed.matches('?').count();

        if words >= 32 || (has_deep_cue && words >= 7) || (question_marks >= 2 && words >= 16) {
            return "deep_work";
        }

        let vent_cues = [
            "exhausted",
            "burnt out",
            "burned out",
            "frustrated",
            "annoyed",
            "overwhelmed",
            "stressed",
            "drained",
            "anxious",
            "rough day",
            "hard day",
            "can't focus",
            "cant focus",
            "so tired",
            "fried",
            "ugh",
        ];
        if vent_cues.iter().any(|c| lower.contains(c)) && !has_deep_cue {
            return "vent";
        }

        if words <= 9 && !has_deep_cue {
            return "banter";
        }

        "riff"
    }

    /// Observe a user message, update continuous cadence/register dials, and return an
    /// implicit engagement score (`-1.0 .. +1.0`) for the immediately preceding assistant turn.
    pub fn observe_user_turn(
        &mut self,
        user_text: &str,
        active_vibe: &str,
        now: DateTime<Utc>,
        plasticity_locked: bool,
    ) -> f64 {
        let trimmed = user_text.trim();
        let lower = trimmed.to_ascii_lowercase();
        let word_count = trimmed.split_whitespace().count().max(1) as f64;
        let casual = Self::detect_casual_score(trimmed);
        let brushoff = Self::is_curt_brushoff(trimmed);
        let starts_lower = trimmed
            .chars()
            .next()
            .map(|c| if c.is_ascii_lowercase() { 1.0 } else { 0.0 })
            .unwrap_or(0.5);
        let loose_punct =
            if !trimmed.ends_with('.') && !trimmed.ends_with('?') && !trimmed.ends_with('!') {
                1.0
            } else {
                0.0
            };
        let humor_slang = if Self::has_humor_or_slang(&lower) {
            1.0
        } else {
            0.0
        };

        // Compute implicit engagement with the previous assistant turn
        let engagement = if let Some(prev_at) = self.state.last_assistant_at {
            let mins = (now - prev_at).num_minutes().max(0);
            if brushoff {
                -0.8
            } else if mins <= 12 && word_count >= 6.0 {
                0.9
            } else if mins <= 30 && word_count >= 3.0 {
                0.4
            } else {
                0.0
            }
        } else {
            0.0
        };

        if !plasticity_locked {
            // 1. Update global cadence & lexical fingerprint EMAs (high perpetual plasticity so voice stays malleable)
            self.state.user_avg_words =
                (self.state.user_avg_words * 0.78 + word_count * 0.22).clamp(5.0, 90.0);
            self.state.casual_register =
                (self.state.casual_register * 0.78 + casual * 0.22).clamp(0.10, 1.0);
            self.state.lowercase_ratio =
                (self.state.lowercase_ratio * 0.78 + starts_lower * 0.22).clamp(0.0, 1.0);
            self.state.punctuation_loose_ratio =
                (self.state.punctuation_loose_ratio * 0.78 + loose_punct * 0.22).clamp(0.0, 1.0);
            self.state.humor_slang_ratio =
                (self.state.humor_slang_ratio * 0.78 + humor_slang * 0.22).clamp(0.0, 1.0);
            self.state.turns_observed += 1;

            // Keep rolling sample of representative user messages (4..36 words, non-command)
            if !trimmed.starts_with('/') && (4.0..=36.0).contains(&word_count) {
                let sample: String = trimmed.chars().take(140).collect();
                if !self.state.recent_user_samples.iter().any(|s| s == &sample) {
                    self.state.recent_user_samples.push(sample);
                    if self.state.recent_user_samples.len() > 4 {
                        let excess = self.state.recent_user_samples.len() - 4;
                        self.state.recent_user_samples.drain(0..excess);
                    }
                }
            }

            // 2. Mirror user's length smoothly inside the active vibe bucket
            let vibe_key = self
                .state
                .last_assistant_vibe
                .clone()
                .unwrap_or_else(|| active_vibe.to_string());
            let entry = self
                .state
                .per_vibe
                .entry(vibe_key)
                .or_insert(VibeStyleDials {
                    target_words: 28.0,
                    directness: 0.25,
                    question_rate: 0.15,
                    samples: 0,
                });

            // Reply budget tracks ~1.5x the user's own message length (clamped 16..75 words, perpetual plasticity)
            let mirrored_target = (word_count * 1.55).clamp(16.0, 75.0);
            entry.target_words = (entry.target_words * 0.78 + mirrored_target * 0.22).clamp(14.0, 80.0);
            if brushoff {
                // User gave a curt brush-off -> trim verbosity and drop trailing questions
                entry.target_words = (entry.target_words - 4.0).max(14.0);
                if self.state.last_assistant_had_question {
                    entry.question_rate = (entry.question_rate - 0.08).max(0.0);
                }
            } else if engagement > 0.5 && self.state.last_assistant_had_question {
                entry.question_rate = (entry.question_rate + 0.04).min(0.45);
            }
            entry.samples += 1;
        }

        engagement
    }

    /// Record metadata about the assistant turn we just generated.
    pub fn observe_assistant_turn(&mut self, reply_text: &str, active_vibe: &str, now: DateTime<Utc>) {
        self.state.last_assistant_had_question = reply_text.trim_end().ends_with('?');
        self.state.last_assistant_at = Some(now);
        self.state.last_assistant_vibe = Some(active_vibe.to_string());
    }

    /// Update style dials from explicit feedback (`Helpful` vs `Too much`).
    pub fn observe_feedback(&mut self, positive: bool, active_vibe: &str, plasticity_locked: bool) {
        if plasticity_locked {
            return;
        }
        let key = self
            .state
            .last_assistant_vibe
            .clone()
            .unwrap_or_else(|| active_vibe.to_string());
        if let Some(dials) = self.state.per_vibe.get_mut(&key) {
            if positive {
                // Slight reinforcement toward current cadence
                dials.samples += 1;
            } else {
                // Negative feedback ("Too much"): make replies tighter, calmer, and stop asking questions
                dials.target_words = (dials.target_words - 6.0).max(14.0);
                dials.question_rate = (dials.question_rate - 0.10).max(0.0);
                dials.directness = (dials.directness * 0.85).clamp(-1.0, 1.0);
            }
        }
    }

    /// Compute the baseline continuous StylePolicySnapshot for the current state + active vibe.
    pub fn compute_policy(&self, active_vibe: &str, state_vec: &StateVector) -> StylePolicySnapshot {
        self.compute_turn_policy("", active_vibe, state_vec)
    }

    /// Compute a turn-aware StylePolicySnapshot that dynamically shifts gears between
    /// group-chat banter, conversational riffing, low-pressure venting, and deep work.
    pub fn compute_turn_policy(
        &self,
        user_text: &str,
        active_vibe: &str,
        state_vec: &StateVector,
    ) -> StylePolicySnapshot {
        let dials = self
            .state
            .per_vibe
            .get(active_vibe)
            .cloned()
            .unwrap_or(VibeStyleDials {
                target_words: 28.0,
                directness: 0.25,
                question_rate: 0.15,
                samples: 0,
            });

        // Continuous physiology modulation: high readiness nudges toward directness/challenge,
        // low energy nudges toward protection — zero hardcoded essay strings!
        let physio_shift = ((state_vec.energy - 0.55) * 0.50).clamp(-0.35, 0.35);
        let mut directness = (dials.directness + physio_shift).clamp(-1.0, 1.0);

        let turn_register = if user_text.trim().is_empty() {
            "riff"
        } else {
            Self::classify_turn_register(user_text)
        };

        let user_words = user_text.split_whitespace().count();
        let mut target_words = dials.target_words.round() as usize;
        let bucket = ((self.state.turns_observed % 10) as f64) / 10.0;
        let mut allow_question = bucket < dials.question_rate;

        if !user_text.trim().is_empty() {
            match turn_register {
                "banter" => {
                    // Group-chat text-message mode: tight, punchy, 1 line
                    let cap = (user_words.saturating_mul(2).max(8)).min(22);
                    target_words = target_words.min(cap).max(6);
                    allow_question = allow_question && !user_text.contains('?');
                }
                "deep_work" => {
                    // Drop artificial brevity cap when the user wants real thought/explanation
                    target_words = (user_words.saturating_mul(3)).clamp(110, 220);
                    allow_question = false;
                }
                "vent" => {
                    // Grounded, calm friend — lower directness slightly, avoid clinical questioning
                    target_words = target_words.clamp(22, 52);
                    directness = (directness - 0.25).clamp(-1.0, 1.0);
                    allow_question = false;
                }
                _ => {
                    // "riff": natural peer back-and-forth scaled smoothly to message weight
                    let desired = ((user_words as f64) * 1.45).round() as usize;
                    target_words = ((target_words + desired) / 2).clamp(18, 70);
                }
            }
        }

        let r2 = |v: f64| (v * 100.0).round() / 100.0;
        StylePolicySnapshot {
            target_words,
            directness: r2(directness),
            casual_register: r2(self.state.casual_register),
            question_rate: r2(dials.question_rate),
            allow_question,
            turns_observed: self.state.turns_observed,
            turn_register: turn_register.to_string(),
            lowercase_ratio: r2(self.state.lowercase_ratio),
            punctuation_loose_ratio: r2(self.state.punctuation_loose_ratio),
            humor_slang_ratio: r2(self.state.humor_slang_ratio),
            cadence_samples: self.state.recent_user_samples.clone(),
        }
    }

    /// Pull the agent's last N real conversational chat lines (excluding action-card-only rows)
    /// so every proactive share, check-in, or reaction matches the agent's real evolving voice
    /// and never drifts into generic template intros.
    pub fn recent_assistant_messages(db: &crate::db::EpisodicDb, limit: usize) -> Vec<String> {
        db.get_recent_messages(24)
            .unwrap_or_default()
            .into_iter()
            .rev()
            .filter(|m| m.role == "assistant")
            .filter_map(|m| {
                let cleaned = crate::core::voice::strip_internal_tool_tags(&m.content);
                let trimmed = cleaned.trim();
                if trimmed.len() >= 8 {
                    Some(trimmed.chars().take(180).collect::<String>())
                } else {
                    None
                }
            })
            .take(limit)
            .collect()
    }

    /// Compact live voice mirror injected into outbound proactive prompts so the agent stays in
    /// its own natural casing, rhythm, and fluid voice rather than snapping to rigid templates.
    pub fn live_voice_anchor(db: &crate::db::EpisodicDb) -> String {
        let samples = Self::recent_assistant_messages(db, 5);
        if samples.is_empty() {
            return String::new();
        }
        let lines = samples
            .iter()
            .map(|s| format!("  - \"{s}\""))
            .collect::<Vec<_>>()
            .join("\n");
        format!(
            "Your actual recent texting voice (match this exact casing, looseness, and rhythm — \
             do NOT reuse any of these opening words or fall into canned intros):\n{lines}"
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Duration;

    #[test]
    fn mirrors_short_casual_messages_and_cuts_questions_on_brushoff() {
        let mut learner = StyleLearner::new(None);
        let t0 = Utc::now();

        for i in 0..8 {
            learner.observe_assistant_turn("How does that feel for you?", "Locked In", t0 + Duration::minutes(i * 2));
            let eng = learner.observe_user_turn("ok", "Locked In", t0 + Duration::minutes(i * 2 + 1), false);
            assert!(eng < 0.0);
        }

        let st = StateVector::default();
        let pol = learner.compute_policy("Locked In", &st);
        assert!(pol.target_words <= 20, "expected concise mirrored target_words, got {}", pol.target_words);
        assert!(pol.question_rate <= 0.05, "brushoffs after questions should drop question_rate to ~0");
        assert!(pol.casual_register >= 0.60);
    }

    #[test]
    fn high_engagement_reply_returns_positive_score() {
        let mut learner = StyleLearner::new(None);
        let t0 = Utc::now();
        learner.observe_assistant_turn("Skip the track work, protect your calf.", "Worn Thin", t0);
        let eng = learner.observe_user_turn(
            "yeah honestly that makes way more sense, pushing intervals to Thursday instead",
            "Worn Thin",
            t0 + Duration::minutes(2),
            false,
        );
        assert!(eng > 0.5);
    }

    #[test]
    fn conversational_closure_gate_handles_terminal_acks_without_swallowing_requests() {
        assert!(StyleLearner::is_terminal_closure(
            "lol you’re funny! Of course I will",
            true
        ));
        assert!(StyleLearner::is_terminal_closure("sounds good, thanks!", true));
        assert!(StyleLearner::is_terminal_closure("gotcha", true));
        assert!(StyleLearner::is_terminal_closure("Yeah", true));
        assert!(StyleLearner::is_terminal_closure("Mhm", true));
        assert!(StyleLearner::is_terminal_closure("Good call", true));
        assert!(StyleLearner::is_terminal_closure("🤣", true));
        assert!(StyleLearner::is_terminal_closure("You do not have to reply", true));
        // Must NOT swallow "Yeah" / "Good call" / "👍" when assistant just asked a question
        assert!(!StyleLearner::is_terminal_closure_with_context("Yeah", true, true));
        assert!(!StyleLearner::is_terminal_closure_with_context("Good call", true, true));
        assert!(!StyleLearner::is_terminal_closure_with_context("👍", true, true));
        // Explicit no-reply ALWAYS closes, even after a question
        assert!(StyleLearner::is_terminal_closure_with_context("You do not have to reply", true, true));
        // Must NOT swallow without a recent assistant turn
        assert!(!StyleLearner::is_terminal_closure("sounds good", false));
        // Must NOT swallow questions, requests, or normal sentences containing 'k'/'word'/'ok'
        assert!(!StyleLearner::is_terminal_closure("thanks, can you remind me at 8?", true));
        assert!(!StyleLearner::is_terminal_closure("cool, how's my recovery?", true));
        assert!(!StyleLearner::is_terminal_closure("yeah I'm exhausted today", true));
        assert!(!StyleLearner::is_terminal_closure("Ok are we just on r/DecreasinglyVerbose or what", true));
        assert!(!StyleLearner::is_terminal_closure("Like you can use your words", true));
        assert!(!StyleLearner::is_terminal_closure("Are you fucking stupid", true));
    }

    #[test]
    fn turn_level_register_shifts_between_banter_and_deep_work() {
        let mut learner = StyleLearner::new(None);
        let t0 = Utc::now();
        for i in 0..5 {
            learner.observe_user_turn(
                "yo lol that track was wild ngl",
                "Clear",
                t0 + Duration::minutes(i),
                false,
            );
        }
        let st = StateVector::default();

        // Short casual message -> banter mode even in Clear
        let banter = learner.compute_turn_policy("yo what's good", "Clear", &st);
        assert_eq!(banter.turn_register, "banter");
        assert!(
            banter.target_words <= 18,
            "banter should stay punchy, got {}",
            banter.target_words
        );
        assert!(banter.lowercase_ratio > 0.55);
        assert!(banter.humor_slang_ratio > 0.45);
        assert!(!banter.cadence_samples.is_empty());

        // Deep architectural question -> expands budget even in Locked In!
        let deep = learner.compute_turn_policy(
            "can you explain the architecture tradeoff between local LoRA post-training and in-context voice anchors for a personal companion?",
            "Locked In",
            &st,
        );
        assert_eq!(deep.turn_register, "deep_work");
        assert!(
            deep.target_words >= 100,
            "deep_work should lift brevity cap, got {}",
            deep.target_words
        );

        // Venting -> lowers directness, drops clinical questioning
        let vent = learner.compute_turn_policy("ugh i'm honestly so burnt out today", "Locked In", &st);
        assert_eq!(vent.turn_register, "vent");
        assert!(!vent.allow_question);
    }

    #[test]
    fn splits_multi_bubble_bursts_and_protects_code_blocks() {
        let bubbles = StyleLearner::split_chat_bubbles(
            "hot take incoming\n<next/>\nmost productivity apps are just procrastination with gradients\n<next />\nwait nvm that's harsh lol",
        );
        assert_eq!(bubbles.len(), 3);
        assert_eq!(bubbles[0], "hot take incoming");
        assert_eq!(bubbles[2], "wait nvm that's harsh lol");

        // Hard cap at 4 bubbles (merges overflow cleanly)
        let capped = StyleLearner::split_chat_bubbles("a<next/>b<next/>c<next/>d<next/>e");
        assert_eq!(capped.len(), 4);
        assert!(capped[3].contains("e"));

        // Never splits inside fenced code blocks
        let code = StyleLearner::split_chat_bubbles("```html\n<next/>\n```");
        assert_eq!(code.len(), 1);
    }
}
