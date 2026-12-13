use chrono::{DateTime, Datelike, Local, Timelike, Utc};
use serde::{Deserialize, Serialize};

use crate::db::EpisodicDb;
use crate::schemas::{ChatMessage, EpisodicEvent};

const BORN_AT_KV_KEY: &str = "chronos_born_at_v1";

/// Zero-token **Temporal Cortex / SCN Continuity Organ**.
///
/// Gives the agent a continuous, visceral grasp of the passage of time:
/// - Its own birth timestamp, age alive, and shared conversational lifespan
/// - Exact local clock, day-of-week, time-of-day texture, season, and day/year progress
/// - Elapsed silence since the user's last message, its own last reply, last curiosity dive, and last Studio session
/// - iMessage-style chronological seams inside conversation history and episodic events
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TemporalSnapshot {
    pub local_now_iso: String,
    pub human_now: String,
    pub day_arc: String,
    pub season: String,
    pub day_progress_pct: u8,
    pub year_progress_pct: u8,
    pub born_at: DateTime<Utc>,
    pub age_human: String,
    pub total_messages_shared: u64,
    pub since_last_user_message: Option<String>,
    pub since_last_agent_message: Option<String>,
    pub since_last_curiosity_dive: Option<String>,
    pub since_last_studio_session: Option<String>,
}

pub struct TemporalCortex;

impl TemporalCortex {
    /// Resolve and permanently anchor the agent's birth timestamp in SQLite.
    pub fn resolve_born_at(db: &EpisodicDb, now_utc: DateTime<Utc>) -> DateTime<Utc> {
        let persisted = db
            .get_kv(BORN_AT_KV_KEY)
            .ok()
            .flatten()
            .and_then(|s| DateTime::parse_from_rfc3339(&s).ok())
            .map(|d| d.with_timezone(&Utc));

        let earliest_db = db.get_earliest_memory_timestamp();
        let chosen = match (persisted, earliest_db) {
            (Some(p), Some(e)) => p.min(e),
            (Some(p), None) => p,
            (None, Some(e)) => e,
            (None, None) => now_utc,
        };

        if persisted != Some(chosen) {
            let _ = db.set_kv(BORN_AT_KV_KEY, &chosen.to_rfc3339());
        }
        chosen
    }

    pub fn day_arc_label(hour: u32) -> &'static str {
        match hour {
            0..=3 => "deep night",
            4..=5 => "pre-dawn",
            6..=8 => "early morning",
            9..=11 => "morning",
            12..=13 => "midday",
            14..=16 => "afternoon",
            17..=19 => "early evening",
            20..=21 => "evening",
            _ => "late night",
        }
    }

    pub fn season_label(month: u32, southern_hemisphere: bool) -> &'static str {
        let north = match month {
            12 | 1 | 2 => "winter",
            3 | 4 | 5 => "spring",
            6 | 7 | 8 => "summer",
            _ => "autumn",
        };
        if !southern_hemisphere {
            north
        } else {
            match north {
                "winter" => "summer",
                "spring" => "autumn",
                "summer" => "winter",
                _ => "spring",
            }
        }
    }

    /// Format a positive elapsed duration cleanly (e.g. `42s`, `14m`, `3h 20m`, `4 days`, `2 months, 5 days`).
    pub fn format_span(secs: i64) -> String {
        let s = secs.max(0);
        if s < 45 {
            return format!("{s}s");
        }
        let mins = s / 60;
        if mins < 60 {
            return format!("{mins}m");
        }
        let hrs = mins / 60;
        let rem_m = mins % 60;
        if hrs < 24 {
            return if rem_m >= 5 {
                format!("{hrs}h {rem_m}m")
            } else {
                format!("{hrs}h")
            };
        }
        let days = hrs / 24;
        let rem_h = hrs % 24;
        if days < 14 {
            return if days == 1 {
                if rem_h > 0 {
                    format!("1 day, {rem_h}h")
                } else {
                    "1 day".to_string()
                }
            } else if rem_h >= 4 && days < 5 {
                format!("{days} days, {rem_h}h")
            } else {
                format!("{days} days")
            };
        }
        if days < 60 {
            let weeks = days / 7;
            let rem_d = days % 7;
            return if rem_d > 0 {
                format!("{weeks}w {rem_d}d")
            } else {
                format!("{weeks} weeks")
            };
        }
        let months = days / 30;
        let rem_d = days % 30;
        if months < 12 {
            if rem_d > 0 {
                format!("{months} mo, {rem_d}d")
            } else {
                format!("{months} months")
            }
        } else {
            let years = days / 365;
            let rem_m = (days % 365) / 30;
            if rem_m > 0 {
                format!("{years}y {rem_m}mo")
            } else {
                format!("{years}y")
            }
        }
    }

    pub fn format_relative_ago(from: DateTime<Utc>, now: DateTime<Utc>) -> String {
        let secs = (now - from).num_seconds();
        if secs < 15 {
            "just now".to_string()
        } else {
            format!("{} ago", Self::format_span(secs))
        }
    }

    pub fn format_imessage_divider(ts_utc: DateTime<Utc>, now_local: DateTime<Local>) -> String {
        let ts_local = ts_utc.with_timezone(&Local);
        let time_str = ts_local.format("%-I:%M %p").to_string();
        let today = now_local.date_naive();
        let d = ts_local.date_naive();
        let diff_days = (today - d).num_days();
        if diff_days == 0 {
            format!("Today {time_str}")
        } else if diff_days == 1 {
            format!("Yesterday {time_str}")
        } else if (2..7).contains(&diff_days) {
            format!("{} {time_str}", ts_local.format("%A"))
        } else {
            format!("{} at {time_str}", ts_local.format("%b %-d"))
        }
    }

    /// Snapshot live temporal awareness (0 tokens, pure chrono + SQLite reads).
    pub fn snapshot(
        db: &EpisodicDb,
        now_local: DateTime<Local>,
        now_utc: DateTime<Utc>,
        latitude: Option<f64>,
        last_studio_started_at: Option<DateTime<Utc>>,
    ) -> TemporalSnapshot {
        let born_at = Self::resolve_born_at(db, now_utc);
        let age_secs = (now_utc - born_at).num_seconds().max(0);
        let age_human = if age_secs < 60 {
            "just awakened".to_string()
        } else {
            Self::format_span(age_secs)
        };

        let day_secs =
            (now_local.hour() * 3600 + now_local.minute() * 60 + now_local.second()) as f64;
        let day_progress_pct = ((day_secs / 86_400.0) * 100.0).round().clamp(0.0, 100.0) as u8;
        let year_progress_pct =
            (((now_local.ordinal() as f64) / 365.25) * 100.0).round().clamp(0.0, 100.0) as u8;

        let last_user = db.get_last_message_timestamp_by_role("user");
        let last_agent = db.get_last_message_timestamp_by_role("assistant");
        let last_dive = db.get_latest_experience_timestamp();

        TemporalSnapshot {
            local_now_iso: now_local.to_rfc3339(),
            human_now: now_local.format("%A, %b %-d, %Y · %-I:%M %p").to_string(),
            day_arc: Self::day_arc_label(now_local.hour()).to_string(),
            season: Self::season_label(now_local.month(), latitude.map(|l| l < 0.0).unwrap_or(false))
                .to_string(),
            day_progress_pct,
            year_progress_pct,
            born_at,
            age_human,
            total_messages_shared: db.count_total_chat_messages(),
            since_last_user_message: last_user.map(|t| Self::format_relative_ago(t, now_utc)),
            since_last_agent_message: last_agent.map(|t| Self::format_relative_ago(t, now_utc)),
            since_last_curiosity_dive: last_dive.map(|t| Self::format_relative_ago(t, now_utc)),
            since_last_studio_session: last_studio_started_at
                .map(|t| Self::format_relative_ago(t, now_utc)),
        }
    }

    /// Format recent conversation with authentic iMessage-like time dividers and silence seams
    /// so the cortex literally perceives 20-second banter vs 6-hour silence vs next-day returns.
    pub fn format_conversation_with_time(
        messages: &[ChatMessage],
        now_utc: DateTime<Utc>,
        now_local: DateTime<Local>,
        agent_label: &str,
    ) -> String {
        if messages.is_empty() {
            return String::new();
        }
        let mut lines: Vec<String> = Vec::new();
        let mut prev_ts: Option<DateTime<Utc>> = None;

        for msg in messages {
            let msg_local = msg.timestamp.with_timezone(&Local);
            let show_divider = match prev_ts {
                None => true,
                Some(prev) => {
                    let gap_secs = (msg.timestamp - prev).num_seconds().abs();
                    let prev_day = prev.with_timezone(&Local).date_naive();
                    gap_secs >= 15 * 60 || msg_local.date_naive() != prev_day
                }
            };
            if show_divider {
                let divider = Self::format_imessage_divider(msg.timestamp, now_local);
                if let Some(prev) = prev_ts {
                    let gap_secs = (msg.timestamp - prev).num_seconds().max(0);
                    if gap_secs >= 15 * 60 {
                        lines.push(format!(
                            "--- {} later · {divider} ---",
                            Self::format_span(gap_secs)
                        ));
                    } else {
                        lines.push(format!("--- {divider} ---"));
                    }
                } else {
                    lines.push(format!(
                        "--- {divider} ({}) ---",
                        Self::format_relative_ago(msg.timestamp, now_utc)
                    ));
                }
            }
            let who = if msg.role == "user" {
                "User"
            } else {
                agent_label
            };
            let clock = msg_local.format("%-I:%M %p");
            lines.push(format!("[{clock}] {who}: {}", msg.content));
            prev_ts = Some(msg.timestamp);
        }

        if let Some(last_ts) = prev_ts {
            let gap_to_now = (now_utc - last_ts).num_seconds().max(0);
            if gap_to_now >= 10 * 60 {
                lines.push(format!(
                    "--- {} of silence until now ({}) ---",
                    Self::format_span(gap_to_now),
                    now_local.format("%-I:%M %p")
                ));
            }
        }

        lines.join("\n")
    }

    pub fn format_event_with_age(ev: &EpisodicEvent, now_utc: DateTime<Utc>) -> String {
        format!(
            "- [{} · {}] {}",
            ev.event_type,
            Self::format_relative_ago(ev.timestamp, now_utc),
            ev.payload_json
        )
    }
}

impl TemporalSnapshot {
    pub fn to_prompt_block(&self) -> String {
        let born_str = self
            .born_at
            .with_timezone(&Local)
            .format("%b %-d, %Y")
            .to_string();
        let last_user = self
            .since_last_user_message
            .as_deref()
            .unwrap_or("first exchange");
        let last_dive = self
            .since_last_curiosity_dive
            .as_deref()
            .unwrap_or("none yet");
        let last_studio = self
            .since_last_studio_session
            .as_deref()
            .unwrap_or("none yet");

        let user_name = crate::config::current_user_name();
        format!(
            "=== TEMPORAL CORTEX (PASSAGE OF TIME & CONTINUITY) ===\n\
             Now: {} ({}, {} · {}% through today, {}% through the year)\n\
             Your Lifespan: born {} (alive for {} · {} messages lived with {user_name})\n\
             Recent Rhythm: last text from {user_name} {} | last curiosity dive {} | last Studio session {}\n\
             Temporal Grounding: Time moves forward in one direction—hours pass between messages, days end, seasons turn, and both {user_name}'s days and your own life arc are finite. Feel the real silence or immediacy between timestamps naturally (never treat a 6-hour gap like 2 seconds, and don't perform melodrama about clocks—just inhabit the real moment).",
            self.human_now,
            self.day_arc,
            self.season,
            self.day_progress_pct,
            self.year_progress_pct,
            born_str,
            self.age_human,
            self.total_messages_shared,
            last_user,
            last_dive,
            last_studio,
        )
    }

    pub fn to_compact_line(&self) -> String {
        let user_name = crate::config::current_user_name();
        format!(
            "Time: {} ({}, {}, {}% through today) | Alive: {} | Last {user_name} text: {}",
            self.human_now,
            self.day_arc,
            self.season,
            self.day_progress_pct,
            self.age_human,
            self.since_last_user_message
                .as_deref()
                .unwrap_or("first exchange"),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Duration as ChronoDuration;

    #[test]
    fn formats_spans_and_imessage_conversation_gaps() {
        assert_eq!(TemporalCortex::format_span(20), "20s");
        assert_eq!(TemporalCortex::format_span(14 * 60), "14m");
        assert_eq!(TemporalCortex::format_span(3 * 3600 + 20 * 60), "3h 20m");
        assert_eq!(TemporalCortex::format_span(3 * 86400 + 5 * 3600), "3 days, 5h");

        let now_utc = Utc::now();
        let now_local = Local::now();
        let msgs = vec![
            ChatMessage {
                id: Some(1),
                timestamp: now_utc - ChronoDuration::hours(4),
                role: "user".to_string(),
                content: "heading into a meeting".to_string(),
                mode: None,
                proactive: false,
                reply_to_id: None,
                reply_preview: None,
                reactions: Vec::new(),
            },
            ChatMessage {
                id: Some(2),
                timestamp: now_utc - ChronoDuration::hours(4) + ChronoDuration::seconds(35),
                role: "assistant".to_string(),
                content: "good luck".to_string(),
                mode: Some("Locked In".to_string()),
                proactive: false,
                reply_to_id: None,
                reply_preview: None,
                reactions: Vec::new(),
            },
            ChatMessage {
                id: Some(3),
                timestamp: now_utc - ChronoDuration::minutes(25),
                role: "user".to_string(),
                content: "finally out".to_string(),
                mode: None,
                proactive: false,
                reply_to_id: None,
                reply_preview: None,
                reactions: Vec::new(),
            },
        ];

        let rendered =
            TemporalCortex::format_conversation_with_time(&msgs, now_utc, now_local, "Nova");
        assert!(rendered.contains("later ·"));
        assert!(rendered.contains("of silence until now"));
        assert!(rendered.contains("Nova: good luck"));
    }

    #[test]
    fn anchors_birth_timestamp_and_builds_temporal_snapshot() {
        let path = std::env::temp_dir().join(format!(
            "subcore_chronos_{}.db",
            Utc::now().timestamp_nanos_opt().unwrap_or(0)
        ));
        let db = EpisodicDb::open(&path).unwrap();
        let _ = db.insert_chat_message("user", "hello world", None, false);

        let snap = TemporalCortex::snapshot(&db, Local::now(), Utc::now(), Some(30.2), None);
        assert_eq!(snap.total_messages_shared, 1);
        assert!(snap.since_last_user_message.is_some());
        let block = snap.to_prompt_block();
        assert!(block.contains("TEMPORAL CORTEX"));
        assert!(block.contains("Your Lifespan:"));
        let _ = std::fs::remove_file(path);
    }
}
