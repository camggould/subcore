mod chat_telemetry;
mod experiences;
mod memory_store;
mod mind_store;
mod screen_time_stories;

use std::fs;
use std::path::Path;
use std::sync::Mutex;

use chrono::{DateTime, Utc};
use rusqlite::{params, Connection, OptionalExtension};

use crate::core::amygdala::{Amygdala, MemoryTrace};
use crate::schemas::{
    ActuatorActionLog, AgentExperience, AgentPlaylistTrack, AssociativePrototype, BeliefRecord,
    ChatArchiveHit, ChatMessage, DmnThread, EnergySummary, EpisodicEvent, FtsHit,
    InterestRecord, IosSignalPayload, MemoryTopic, MonologueEntry, ScheduledCheckin,
    SensoryEngram, StateVector, TelemetryTick, VoiceAnchor,
};

pub struct EpisodicDb {
    pub(super) conn: Mutex<Connection>,
}


impl EpisodicDb {
    pub fn open(path: &Path) -> Result<Self, String> {
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent)
                    .map_err(|e| format!("failed to create db dir: {e}"))?;
            }
        }
        let conn = Connection::open(path).map_err(|e| format!("failed to open sqlite db: {e}"))?;
        let db = Self {
            conn: Mutex::new(conn),
        };
        db.init_schema()?;
        Ok(db)
    }

    /// Flush SQLite WAL frames cleanly before graceful app restart/rebuild.
    pub fn checkpoint_wal(&self) {
        if let Ok(conn) = self.conn.lock() {
            let _ = conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);");
        }
    }

    fn init_schema(&self) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        conn.execute_batch(
            "
            PRAGMA journal_mode=WAL;
            PRAGMA synchronous=NORMAL;
            PRAGMA busy_timeout=5000;
            CREATE TABLE IF NOT EXISTS telemetry_ticks (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                timestamp TEXT NOT NULL,
                source TEXT NOT NULL,
                hr_bpm REAL,
                hrv_ms REAL,
                hrv_7d_baseline_ms REAL,
                stress_score REAL,
                sleep_score REAL,
                sleep_hours REAL,
                recovery_pct REAL,
                training_load REAL,
                last_workout_id TEXT,
                last_workout_summary TEXT,
                wiz_power_on INTEGER,
                wiz_brightness INTEGER,
                wiz_color_temp INTEGER,
                mac_idle_sec REAL,
                mac_app_category TEXT,
                focus_streak_min REAL
            );
            CREATE TABLE IF NOT EXISTS state_snapshots (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                timestamp TEXT NOT NULL,
                familiarity REAL NOT NULL,
                energy REAL NOT NULL,
                surprise REAL NOT NULL,
                friction REAL NOT NULL,
                plasticity_locked INTEGER NOT NULL
            );
            CREATE TABLE IF NOT EXISTS episodic_events (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                timestamp TEXT NOT NULL,
                event_type TEXT NOT NULL,
                payload_json TEXT NOT NULL,
                processed_in_sleep INTEGER NOT NULL DEFAULT 0
            );
            CREATE TABLE IF NOT EXISTS chat_messages (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                timestamp TEXT NOT NULL,
                role TEXT NOT NULL,
                content TEXT NOT NULL,
                mode TEXT,
                proactive INTEGER NOT NULL DEFAULT 0
            );
            CREATE TABLE IF NOT EXISTS kv_store (
                key TEXT PRIMARY KEY,
                value_json TEXT NOT NULL,
                updated_at TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS scheduled_checkins (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                label TEXT NOT NULL,
                kind TEXT NOT NULL,
                trigger_key TEXT NOT NULL,
                prompt TEXT NOT NULL,
                cooldown_min INTEGER NOT NULL DEFAULT 120,
                enabled INTEGER NOT NULL DEFAULT 1,
                last_fired_at TEXT
            );
            CREATE TABLE IF NOT EXISTS ios_signals (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                timestamp TEXT NOT NULL,
                event_type TEXT NOT NULL,
                location_context TEXT,
                focus_mode TEXT,
                payload_json TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS actuator_actions (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                timestamp TEXT NOT NULL,
                actuator TEXT NOT NULL,
                tier TEXT NOT NULL,
                summary TEXT NOT NULL,
                status TEXT NOT NULL,
                payload_json TEXT NOT NULL,
                reversible INTEGER NOT NULL DEFAULT 1
            );
            CREATE TABLE IF NOT EXISTS memory_topics (
                slug TEXT PRIMARY KEY,
                title TEXT NOT NULL,
                summary_md TEXT NOT NULL,
                keywords_json TEXT NOT NULL,
                updated_at TEXT NOT NULL,
                access_count INTEGER NOT NULL DEFAULT 0
            );
            CREATE TABLE IF NOT EXISTS skills (
                slug TEXT PRIMARY KEY,
                title TEXT NOT NULL,
                trigger_kind TEXT NOT NULL,
                trigger_expr TEXT NOT NULL,
                trust_tier TEXT NOT NULL,
                instructions_md TEXT NOT NULL,
                success_count INTEGER NOT NULL DEFAULT 0,
                failure_count INTEGER NOT NULL DEFAULT 0,
                graduated_to_reflex INTEGER NOT NULL DEFAULT 0,
                updated_at TEXT NOT NULL
            );
            CREATE VIRTUAL TABLE IF NOT EXISTS memory_fts USING fts5(
                source_table,
                source_id UNINDEXED,
                content
            );
            CREATE TABLE IF NOT EXISTS energy_ledger (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                timestamp TEXT NOT NULL,
                component TEXT NOT NULL,
                tier TEXT NOT NULL,
                duration_us INTEGER NOT NULL,
                est_tokens INTEGER NOT NULL DEFAULT 0,
                local_joules REAL NOT NULL DEFAULT 0.0,
                cortical_est_joules REAL NOT NULL DEFAULT 0.0,
                saved_joules REAL NOT NULL DEFAULT 0.0,
                was_blocked_wakeup INTEGER NOT NULL DEFAULT 0
            );
            CREATE TABLE IF NOT EXISTS beliefs (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                topic_slug TEXT NOT NULL,
                text TEXT NOT NULL,
                confidence REAL NOT NULL DEFAULT 0.75,
                reinforcement_count INTEGER NOT NULL DEFAULT 1,
                created_at TEXT NOT NULL,
                updated_at TEXT NOT NULL,
                expires_at TEXT
            );
            CREATE TABLE IF NOT EXISTS interests (
                slug TEXT PRIMARY KEY,
                topic TEXT NOT NULL,
                category TEXT NOT NULL DEFAULT 'ideas',
                salience REAL NOT NULL DEFAULT 0.65,
                mentions INTEGER NOT NULL DEFAULT 1,
                last_mentioned_at TEXT NOT NULL,
                last_explored_at TEXT
            );
            CREATE TABLE IF NOT EXISTS agent_experiences (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                created_at TEXT NOT NULL,
                topic_slug TEXT NOT NULL,
                source TEXT NOT NULL,
                mode TEXT NOT NULL DEFAULT 'forage',
                title TEXT NOT NULL,
                url TEXT,
                image_url TEXT,
                excerpt TEXT NOT NULL,
                reflection TEXT NOT NULL,
                shareability REAL NOT NULL DEFAULT 0.70,
                shared_at TEXT
            );
            CREATE TABLE IF NOT EXISTS agent_playlist (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                track_id TEXT NOT NULL UNIQUE,
                title TEXT NOT NULL,
                artist TEXT NOT NULL,
                album TEXT,
                note TEXT,
                added_at TEXT NOT NULL,
                synced_to_ios INTEGER NOT NULL DEFAULT 0
            );
            CREATE TABLE IF NOT EXISTS memory_traces (
                source_table TEXT NOT NULL,
                source_id INTEGER NOT NULL,
                emotional_weight REAL NOT NULL DEFAULT 0.35,
                valence REAL NOT NULL DEFAULT 0.0,
                emotion_tag TEXT NOT NULL DEFAULT 'neutral',
                retention_strength REAL NOT NULL DEFAULT 1.0,
                recall_count INTEGER NOT NULL DEFAULT 0,
                created_at TEXT NOT NULL,
                last_recalled_at TEXT NOT NULL,
                recalled_mood_drift TEXT,
                PRIMARY KEY (source_table, source_id)
            );
            CREATE TABLE IF NOT EXISTS dmn_threads (
                slug TEXT PRIMARY KEY,
                thesis TEXT NOT NULL,
                status TEXT NOT NULL DEFAULT 'active',
                conviction REAL NOT NULL DEFAULT 0.60,
                emotional_charge REAL NOT NULL DEFAULT 0.50,
                revision_count INTEGER NOT NULL DEFAULT 1,
                stance_history_json TEXT NOT NULL DEFAULT '[]',
                created_at TEXT NOT NULL,
                updated_at TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS sensory_engrams (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                context_vec_json TEXT NOT NULL,
                summary TEXT NOT NULL,
                speaker_key TEXT,
                speaker_label TEXT,
                channel_kind TEXT,
                channel_id TEXT,
                channel_label TEXT,
                music_cue TEXT,
                time_cue TEXT NOT NULL,
                location_cue TEXT,
                valence REAL NOT NULL DEFAULT 0.0,
                arousal REAL NOT NULL DEFAULT 0.3,
                distinct_days_recalled INTEGER NOT NULL DEFAULT 0,
                last_recalled_day TEXT,
                graduated INTEGER NOT NULL DEFAULT 0,
                created_at TEXT NOT NULL,
                source_action TEXT,
                source_state_json TEXT
            );
            CREATE TABLE IF NOT EXISTS associative_prototypes (
                key TEXT PRIMARY KEY,
                kind TEXT NOT NULL,
                label TEXT NOT NULL,
                vector_json TEXT NOT NULL,
                familiarity_count INTEGER NOT NULL DEFAULT 1,
                valence REAL NOT NULL DEFAULT 0.0,
                arousal REAL NOT NULL DEFAULT 0.3,
                trust REAL NOT NULL DEFAULT 0.5,
                updated_at TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS inner_monologue (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                timestamp TEXT NOT NULL,
                kind TEXT NOT NULL,
                drive_context TEXT NOT NULL,
                content TEXT NOT NULL,
                impulse_action TEXT,
                acted_on INTEGER NOT NULL DEFAULT 0
            );
            CREATE TABLE IF NOT EXISTS agent_stories (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                created_at TEXT NOT NULL,
                expires_at TEXT NOT NULL,
                kind TEXT NOT NULL,
                caption TEXT NOT NULL,
                title TEXT,
                source TEXT,
                url TEXT,
                media_path TEXT,
                mood_color TEXT,
                viewed_at TEXT,
                reaction TEXT,
                replied INTEGER NOT NULL DEFAULT 0
            );
            CREATE INDEX IF NOT EXISTS idx_agent_stories_expires ON agent_stories(expires_at);
            CREATE INDEX IF NOT EXISTS idx_energy_ledger_timestamp ON energy_ledger(timestamp);
            CREATE INDEX IF NOT EXISTS idx_chat_messages_timestamp ON chat_messages(timestamp);
            CREATE INDEX IF NOT EXISTS idx_chat_messages_role_id ON chat_messages(role, id DESC);
            CREATE INDEX IF NOT EXISTS idx_episodic_events_processed ON episodic_events(processed_in_sleep, id);
            CREATE INDEX IF NOT EXISTS idx_episodic_events_timestamp ON episodic_events(timestamp);
            CREATE INDEX IF NOT EXISTS idx_agent_experiences_created_at ON agent_experiences(created_at);
            CREATE INDEX IF NOT EXISTS idx_agent_experiences_url ON agent_experiences(url);
            CREATE INDEX IF NOT EXISTS idx_actuator_actions_timestamp ON actuator_actions(timestamp);
            CREATE INDEX IF NOT EXISTS idx_inner_monologue_timestamp ON inner_monologue(timestamp);
            CREATE INDEX IF NOT EXISTS idx_ios_signals_event_type ON ios_signals(event_type, id DESC);
            CREATE INDEX IF NOT EXISTS idx_beliefs_topic_slug ON beliefs(topic_slug);
            ",
        )
        .map_err(|e| format!("schema init failed: {e}"))?;

        // Seed default check-in rules once if empty
        let count: i64 = conn
            .query_row("SELECT COUNT(*) FROM scheduled_checkins", [], |r| r.get(0))
            .unwrap_or(0);
        if count == 0 {
            let defaults = [
                ("HRV Dip Check-in", "anomaly", "hrv_deviation", "Check in warmly when HRV drops >15% below 7-day baseline.", 1440, 1),
                ("Workout Completed", "anomaly", "workout_completed", "Acknowledge a newly synced COROS workout naturally.", 60, 1),
                ("Deep Focus Strain", "anomaly", "focus_strain", "Gently nudge for a break after 60m+ continuous work under strain.", 120, 1),
                ("Routine Shift Wake", "anomaly", "routine_shift", "Curiously check in when current activity diverges from learned hourly rhythm.", 120, 1),
                ("Morning Check-in", "daily", "08:30", "Quick warm morning check-in based on last night's sleep and recovery.", 1440, 0),
                ("Evening Wind-Down", "daily", "21:30", "Calm evening wind-down check-in reflecting on the day.", 1440, 0),
            ];
            for (label, kind, key, prompt, cd, en) in defaults {
                let _ = conn.execute(
                    "INSERT INTO scheduled_checkins (label, kind, trigger_key, prompt, cooldown_min, enabled)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                    params![label, kind, key, prompt, cd, en],
                );
            }
        }

        // Safe additive column migrations for existing DBs
        for col_sql in [
            "ALTER TABLE telemetry_ticks ADD COLUMN hrv_7d_baseline_ms REAL",
            "ALTER TABLE telemetry_ticks ADD COLUMN sleep_hours REAL",
            "ALTER TABLE telemetry_ticks ADD COLUMN recovery_pct REAL",
            "ALTER TABLE telemetry_ticks ADD COLUMN training_load REAL",
            "ALTER TABLE telemetry_ticks ADD COLUMN focus_streak_min REAL",
            "ALTER TABLE chat_messages ADD COLUMN engagement_score REAL NOT NULL DEFAULT 0.0",
            "ALTER TABLE chat_messages ADD COLUMN reply_to_id INTEGER",
            "ALTER TABLE chat_messages ADD COLUMN reply_preview_json TEXT",
            "ALTER TABLE chat_messages ADD COLUMN reactions_json TEXT NOT NULL DEFAULT '[]'",
            "ALTER TABLE agent_experiences ADD COLUMN mode TEXT NOT NULL DEFAULT 'forage'",
            "ALTER TABLE agent_experiences ADD COLUMN image_url TEXT",
        ] {
            let _ = conn.execute(col_sql, []);
        }
        Ok(())
    }

    pub fn get_kv(&self, key: &str) -> Result<Option<String>, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        conn.query_row(
            "SELECT value_json FROM kv_store WHERE key = ?1",
            params![key],
            |row| row.get(0),
        )
        .optional()
        .map_err(|e| e.to_string())
    }

    pub fn set_kv(&self, key: &str, value_json: &str) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        conn.execute(
            "INSERT INTO kv_store (key, value_json, updated_at) VALUES (?1, ?2, ?3)
             ON CONFLICT(key) DO UPDATE SET value_json = excluded.value_json, updated_at = excluded.updated_at",
            params![key, value_json, Utc::now().to_rfc3339()],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    }

}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_chat_archive_recovers_paired_past_exchanges_and_excludes_recent() {
        let path = std::env::temp_dir().join(format!(
            "subcore_chat_archive_test_{}.db",
            Utc::now().timestamp_nanos_opt().unwrap_or(0)
        ));
        let db = EpisodicDb::open(&path).unwrap();
        let old_u = db
            .insert_chat_message("user", "we should try pour-over Ethiopian Guji beans next weekend", Some("Clear"), false)
            .unwrap();
        let _old_a = db
            .insert_chat_message("assistant", "locked in, light roast Guji with blueberry notes sounds awesome", Some("Clear"), false)
            .unwrap();
        let recent_u = db
            .insert_chat_message("user", "hey remember what beans we talked about earlier?", Some("Clear"), false)
            .unwrap();

        let hits = db
            .search_chat_archive(
                "remember what Ethiopian Guji beans we talked about earlier?",
                &[recent_u.id.unwrap()],
                3,
            )
            .unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].id, old_u.id.unwrap());
        assert!(hits[0].content.contains("Ethiopian Guji"));
        let pair = hits[0].context_pair.as_deref().unwrap_or("");
        assert!(pair.contains("blueberry notes"), "expected paired assistant reply, got {pair}");

        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn screen_time_merges_overlaps_and_never_exceeds_wall_clock_window() {
        let path = std::env::temp_dir().join(format!(
            "subcore_screen_time_test_{}.db",
            Utc::now().timestamp_nanos_opt().unwrap_or(0)
        ));
        let db = EpisodicDb::open(&path).unwrap();
        let now = Utc::now();

        // Insert 20 heavily overlapping 5-minute spans across studio, chat, and curiosity inside the last 10 minutes
        {
            let conn = db.conn.lock().unwrap();
            for i in 0..20 {
                let ts = (now - chrono::Duration::seconds(10 + i * 15)).to_rfc3339();
                conn.execute(
                    "INSERT INTO energy_ledger (timestamp, component, tier, duration_us) VALUES (?1, ?2, 'cortical', ?3)",
                    rusqlite::params![ts, "creative_studio", 300_000_000i64],
                )
                .unwrap();
                conn.execute(
                    "INSERT INTO energy_ledger (timestamp, component, tier, duration_us) VALUES (?1, ?2, 'cortical', ?3)",
                    rusqlite::params![ts, "user_chat", 180_000_000i64],
                )
                .unwrap();
                conn.execute(
                    "INSERT INTO energy_ledger (timestamp, component, tier, duration_us) VALUES (?1, ?2, 'cortical', ?3)",
                    rusqlite::params![ts, "curiosity_rabbit_hole", 120_000_000i64],
                )
                .unwrap();
            }
        }

        for (range, expected_buckets, max_bucket_mins) in [
            ("today", 24usize, 60.0_f64),
            ("24h", 24usize, 60.0_f64),
            ("7d", 7usize, 1440.0_f64),
            ("30d", 30usize, 1440.0_f64),
        ] {
            let snap = db.compute_screen_time(range).unwrap();
            assert_eq!(snap.buckets.len(), expected_buckets, "range={range}");
            assert!(
                snap.total_active_minutes <= 12.0,
                "expected merged wall-clock <= 12m, got {} for {range}",
                snap.total_active_minutes
            );
            assert!(snap.total_active_minutes > 4.0, "expected real merged time > 4m for {range}");
            for b in &snap.buckets {
                assert!(
                    b.minutes <= max_bucket_mins + 0.05,
                    "bucket {} exceeded capacity: {}",
                    b.label,
                    b.minutes
                );
            }
            let cat_sum: f64 = snap.categories.iter().map(|c| c.minutes).sum();
            assert!(
                (cat_sum - snap.total_active_minutes).abs() <= 0.3,
                "categories ({cat_sum}) should reconcile with total ({}) for {range}",
                snap.total_active_minutes
            );
        }

        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn hot_path_sqlite_indexes_eliminate_energy_ledger_table_scan() {
        let path = std::env::temp_dir().join(format!(
            "subcore_idx_test_{}.db",
            Utc::now().timestamp_nanos_opt().unwrap_or(0)
        ));
        let db = EpisodicDb::open(&path).unwrap();
        let conn = db.conn.lock().unwrap();
        let plan: String = conn
            .query_row(
                "EXPLAIN QUERY PLAN SELECT COALESCE(SUM(local_joules), 0.0) FROM energy_ledger WHERE timestamp >= '2026-01-01T00:00:00Z'",
                [],
                |row| row.get(3),
            )
            .unwrap();
        assert!(
            plan.contains("idx_energy_ledger_timestamp"),
            "expected index search on energy_ledger(timestamp), got: {plan}"
        );
        drop(conn);
        let _ = std::fs::remove_file(path);
    }
}
