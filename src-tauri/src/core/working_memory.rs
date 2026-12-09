use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::schemas::{WorkingMemorySnapshot, WorkingThread};

const MAX_WORKING_THREADS: usize = 5;

/// Zero-token **Prefrontal Working Memory Scratchpad**.
///
/// Lives outside any LLM context window / KV cache so switching between local models,
/// Voice Mode, Creative Studio, and heavy cloud reasoning preserves seamless continuity.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorkingMemoryState {
    pub active_topic: Option<String>,
    pub active_speakers: Vec<String>,
    pub open_threads: Vec<WorkingThread>,
    pub last_user_gist: Option<String>,
    pub last_agent_gist: Option<String>,
    pub emotional_climate: String,
    pub turn_count_in_session: u64,
    pub updated_at: DateTime<Utc>,
}

impl Default for WorkingMemoryState {
    fn default() -> Self {
        Self {
            active_topic: None,
            active_speakers: Vec::new(),
            open_threads: Vec::new(),
            last_user_gist: None,
            last_agent_gist: None,
            emotional_climate: "calm".to_string(),
            turn_count_in_session: 0,
            updated_at: Utc::now(),
        }
    }
}

pub struct WorkingMemory {
    pub state: WorkingMemoryState,
}

impl WorkingMemory {
    pub fn new(persisted: Option<WorkingMemoryState>) -> Self {
        Self {
            state: persisted.unwrap_or_default(),
        }
    }

    fn compact_gist(text: &str, max_chars: usize) -> String {
        let single = text
            .replace('\n', " ")
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        if single.chars().count() <= max_chars {
            single
        } else {
            format!("{}…", single.chars().take(max_chars.saturating_sub(1)).collect::<String>())
        }
    }

    fn extract_topic_hint(text: &str) -> Option<String> {
        let stop = [
            "this", "that", "with", "from", "have", "just", "like", "what", "when", "where",
            "about", "would", "could", "should", "there", "their", "they", "them", "your",
            "really", "think", "going", "thing", "things", "something", "actually", "maybe",
            "pretty", "kind", "sort", "want", "need", "make", "know", "here", "been",
        ];
        let keywords: Vec<String> = text
            .split(|c: char| !c.is_alphanumeric() && c != '-' && c != '\'')
            .map(|w| w.trim_matches('\'').to_ascii_lowercase())
            .filter(|w| w.len() >= 4 && !stop.contains(&w.as_str()))
            .take(4)
            .collect();
        if keywords.is_empty() {
            None
        } else {
            Some(keywords.join(" · "))
        }
    }

    pub fn prune_stale(&mut self, now_utc: DateTime<Utc>) {
        self.state.open_threads.retain(|t| {
            let age_h = ((now_utc - t.updated_at).num_seconds().max(0) as f64) / 3600.0;
            age_h < 18.0 || t.salience >= 0.78
        });
        if self.state.open_threads.len() > MAX_WORKING_THREADS {
            self.state
                .open_threads
                .sort_by(|a, b| b.salience.partial_cmp(&a.salience).unwrap_or(std::cmp::Ordering::Equal));
            self.state.open_threads.truncate(MAX_WORKING_THREADS);
        }
    }

    pub fn observe_speaker_turn(
        &mut self,
        speaker_label: &str,
        text: &str,
        channel: &str,
        valence: f64,
        now_utc: DateTime<Utc>,
    ) {
        self.prune_stale(now_utc);
        // Reset session counter after >2h silence
        if (now_utc - self.state.updated_at).num_minutes() > 120 {
            self.state.turn_count_in_session = 0;
            self.state.active_speakers.clear();
        }
        let clean_speaker = speaker_label.trim();
        if !clean_speaker.is_empty()
            && !self
                .state
                .active_speakers
                .iter()
                .any(|s| s.eq_ignore_ascii_case(clean_speaker))
        {
            self.state.active_speakers.push(clean_speaker.to_string());
            if self.state.active_speakers.len() > 4 {
                self.state.active_speakers.remove(0);
            }
        }

        let gist = Self::compact_gist(text, 140);
        if !gist.is_empty() {
            self.state.last_user_gist = Some(format!("[{clean_speaker}/{channel}] {gist}"));
        }
        if let Some(topic) = Self::extract_topic_hint(text) {
            self.state.active_topic = Some(topic);
        }

        // Track open threads when a message carries real depth or a question
        let words = text.split_whitespace().count();
        if words >= 8 || text.contains('?') {
            let salience = (0.45 + (words.min(40) as f64) * 0.01 + valence.abs() * 0.15).clamp(0.4, 0.95);
            self.push_thread(channel, &gist, salience, now_utc);
        }

        self.state.emotional_climate = if valence >= 0.45 {
            "warm / energized".to_string()
        } else if valence <= -0.40 {
            "tense / reflective".to_string()
        } else if text.contains('?') {
            "curious / exploratory".to_string()
        } else {
            "steady".to_string()
        };
        self.state.turn_count_in_session += 1;
        self.state.updated_at = now_utc;
    }

    pub fn observe_agent_reply(&mut self, reply: &str, now_utc: DateTime<Utc>) {
        let gist = Self::compact_gist(reply, 140);
        if !gist.is_empty() {
            self.state.last_agent_gist = Some(gist);
        }
        self.state.updated_at = now_utc;
    }

    pub fn push_thread(&mut self, source: &str, gist: &str, salience: f64, now_utc: DateTime<Utc>) {
        let clean = Self::compact_gist(gist, 120);
        if clean.is_empty() {
            return;
        }
        // Avoid near-duplicate entries
        let lower = clean.to_ascii_lowercase();
        if let Some(existing) = self
            .state
            .open_threads
            .iter_mut()
            .find(|t| t.gist.to_ascii_lowercase() == lower)
        {
            existing.salience = existing.salience.max(salience);
            existing.updated_at = now_utc;
            return;
        }
        self.state.open_threads.push(WorkingThread {
            source: source.to_string(),
            gist: clean,
            salience: salience.clamp(0.0, 1.0),
            updated_at: now_utc,
        });
        self.prune_stale(now_utc);
    }

    pub fn snapshot(&self) -> WorkingMemorySnapshot {
        WorkingMemorySnapshot {
            active_topic: self.state.active_topic.clone(),
            active_speakers: self.state.active_speakers.clone(),
            open_threads: self.state.open_threads.clone(),
            last_user_gist: self.state.last_user_gist.clone(),
            last_agent_gist: self.state.last_agent_gist.clone(),
            emotional_climate: self.state.emotional_climate.clone(),
            turn_count_in_session: self.state.turn_count_in_session,
            updated_at: self.state.updated_at,
        }
    }

    pub fn format_prompt_block(snap: &WorkingMemorySnapshot) -> String {
        let speakers = if snap.active_speakers.is_empty() {
            "user".to_string()
        } else {
            snap.active_speakers.join(", ")
        };
        let topic = snap.active_topic.as_deref().unwrap_or("(open / wandering)");
        let threads = if snap.open_threads.is_empty() {
            "  (none yet)".to_string()
        } else {
            snap.open_threads
                .iter()
                .rev()
                .take(4)
                .map(|t| format!("  - [{}] {}", t.source, t.gist))
                .collect::<Vec<_>>()
                .join("\n")
        };
        format!(
            "=== PREFRONTAL WORKING MEMORY (MODEL-INDEPENDENT ACTIVE SCRATCHPAD) ===\n\
             Active Topic: {topic} | Present: {speakers} | Climate: {} | Session Turns: {}\n\
             Open Threads:\n{threads}",
            snap.emotional_climate, snap.turn_count_in_session
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tracks_multi_speaker_working_memory_across_channels() {
        let mut wm = WorkingMemory::new(None);
        let now = Utc::now();
        wm.observe_speaker_turn(
            "Primary",
            "Thinking about building an associative memory layer that recalls via sensory context.",
            "voice",
            0.55,
            now,
        );
        wm.observe_speaker_turn(
            "Guest",
            "Oh like smelling strawberries during a test to remember what you studied?",
            "voice",
            0.70,
            now,
        );
        let snap = wm.snapshot();
        assert_eq!(snap.active_speakers.len(), 2);
        assert!(snap.active_topic.is_some());
        assert_eq!(snap.open_threads.len(), 2);
        let block = WorkingMemory::format_prompt_block(&snap);
        assert!(block.contains("Primary, Guest"));
        assert!(block.contains("PREFRONTAL WORKING MEMORY"));
    }
}
