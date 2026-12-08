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

    /// Zero-token Conversational Closure Gate:
    /// Detects natural terminal acknowledgments / sign-offs right after an assistant reply
    /// (e.g. "lol you're funny! Of course I will", "sounds good", "got it thanks", "night!")
    /// so Subcore lets the user have the last word instead of forcing a robotic reply.
    pub fn is_terminal_closure(text: &str, had_recent_assistant_reply: bool) -> bool {
        if !had_recent_assistant_reply {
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

        // Never swallow requests, questions, or substantive new topics
        let needs_reply_cues = [
            "what ", "how ", "why ", "when ", "where ", "who ", "which ",
            "can you", "could you", "would you", "should i", "do you",
            "tell me", "remind", "schedule", "check ", "help", "fix",
            "find ", "show ", "think ", "plan", "order", "set ", "turn ",
            "actually", "wait", "but ", "though", "also ", "btw",
            "tired", "exhausted", "stressed", "hurt", "sore", "sick",
        ];
        if needs_reply_cues.iter().any(|c| lower.contains(c)) {
            return false;
        }

        let closure_phrases = [
            "of course i will",
            "will do",
            "sounds good",
            "sounds great",
            "got it",
            "gotcha",
            "makes sense",
            "fair enough",
            "for sure",
            "all good",
            "no worries",
            "appreciate it",
            "thanks",
            "thank you",
            "thx",
            "ty",
            "goodnight",
            "good night",
            "night!",
            "ttyl",
            "talk later",
            "see ya",
            "catch you later",
            "haha yeah",
            "lol yeah",
            "you're funny",
            "youre funny",
            "bet",
            "word",
            "cool",
            "nice",
            "awesome",
            "sweet",
            "ok",
            "okay",
            "k",
            "yup",
            "yep",
            "alright",
            "aight",
            "bye",
        ];

        // Exact short ack or contains a clear closing phrase
        if closure_phrases.iter().any(|p| lower == *p || lower.contains(p)) {
            return true;
        }
        false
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
        let word_count = user_text.split_whitespace().count().max(1) as f64;
        let casual = Self::detect_casual_score(user_text);
        let brushoff = Self::is_curt_brushoff(user_text);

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
            // 1. Update global cadence & casualness EMAs
            self.state.user_avg_words =
                (self.state.user_avg_words * 0.82 + word_count * 0.18).clamp(5.0, 90.0);
            self.state.casual_register =
                (self.state.casual_register * 0.85 + casual * 0.15).clamp(0.10, 1.0);
            self.state.turns_observed += 1;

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

            // Reply budget tracks ~1.5x the user's own message length (clamped 16..75 words)
            let mirrored_target = (word_count * 1.55).clamp(16.0, 75.0);
            entry.target_words = (entry.target_words * 0.85 + mirrored_target * 0.15).clamp(14.0, 80.0);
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

    /// Compute the live continuous StylePolicySnapshot for the current state + active vibe.
    pub fn compute_policy(&self, active_vibe: &str, state_vec: &StateVector) -> StylePolicySnapshot {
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
        let directness = (dials.directness + physio_shift).clamp(-1.0, 1.0);

        // Deterministic low-frequency question gate based on learned question_rate
        let bucket = ((self.state.turns_observed % 10) as f64) / 10.0;
        let allow_question = bucket < dials.question_rate;

        let r2 = |v: f64| (v * 100.0).round() / 100.0;
        StylePolicySnapshot {
            target_words: dials.target_words.round() as usize,
            directness: r2(directness),
            casual_register: r2(self.state.casual_register),
            question_rate: r2(dials.question_rate),
            allow_question,
            turns_observed: self.state.turns_observed,
        }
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
        // Must NOT swallow without a recent assistant turn
        assert!(!StyleLearner::is_terminal_closure("sounds good", false));
        // Must NOT swallow questions, requests, or new context
        assert!(!StyleLearner::is_terminal_closure("thanks, can you remind me at 8?", true));
        assert!(!StyleLearner::is_terminal_closure("cool, how's my recovery?", true));
        assert!(!StyleLearner::is_terminal_closure("yeah I'm exhausted today", true));
    }
}
