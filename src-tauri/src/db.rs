use std::fs;
use std::path::Path;
use std::sync::Mutex;

use chrono::{DateTime, Utc};
use rusqlite::{params, Connection, OptionalExtension};

use crate::core::amygdala::{Amygdala, MemoryTrace};
use crate::schemas::{
    ActuatorActionLog, AgentExperience, AgentPlaylistTrack, AssociativePrototype, BeliefRecord,
    ChatArchiveHit, ChatMessage, CompiledSkill, DmnThread, EnergySummary, EpisodicEvent, FtsHit,
    InterestRecord, IosSignalPayload, MemoryTopic, MonologueEntry, ScheduledCheckin,
    SensoryEngram, StateVector, TelemetryTick, VoiceAnchor,
};

pub struct EpisodicDb {
    conn: Mutex<Connection>,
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

    fn init_schema(&self) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        conn.execute_batch(
            "
            PRAGMA journal_mode=WAL;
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

    pub fn insert_telemetry_tick(&self, tick: &TelemetryTick) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        conn.execute(
            "INSERT INTO telemetry_ticks (
                timestamp, source, hr_bpm, hrv_ms, hrv_7d_baseline_ms, stress_score,
                sleep_score, sleep_hours, recovery_pct, training_load,
                last_workout_id, last_workout_summary, wiz_power_on, wiz_brightness,
                wiz_color_temp, mac_idle_sec, mac_app_category, focus_streak_min
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18)",
            params![
                tick.timestamp.to_rfc3339(),
                tick.source,
                tick.hr_bpm,
                tick.hrv_ms,
                tick.hrv_7d_baseline_ms,
                tick.stress_score,
                tick.sleep_score,
                tick.sleep_hours,
                tick.recovery_pct,
                tick.training_load,
                tick.last_workout_id,
                tick.last_workout_summary,
                tick.wiz_power_on.map(|b| if b { 1i64 } else { 0i64 }),
                tick.wiz_brightness,
                tick.wiz_color_temp,
                tick.mac_idle_sec,
                tick.mac_app_category,
                tick.focus_streak_min,
            ],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn get_latest_telemetry_tick(&self) -> Result<Option<TelemetryTick>, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        conn.query_row(
            "SELECT timestamp, source, hr_bpm, hrv_ms, hrv_7d_baseline_ms, stress_score,
                    sleep_score, sleep_hours, recovery_pct, training_load,
                    last_workout_id, last_workout_summary, wiz_power_on, wiz_brightness,
                    wiz_color_temp, mac_idle_sec, mac_app_category, focus_streak_min
             FROM telemetry_ticks ORDER BY id DESC LIMIT 1",
            [],
            |row| {
                let ts_str: String = row.get(0)?;
                let ts = DateTime::parse_from_rfc3339(&ts_str)
                    .map(|dt| dt.with_timezone(&Utc))
                    .unwrap_or_else(|_| Utc::now());
                let wiz_on: Option<i64> = row.get(12)?;
                Ok(TelemetryTick {
                    timestamp: ts,
                    source: row.get(1)?,
                    hr_bpm: row.get(2)?,
                    hrv_ms: row.get(3)?,
                    hrv_7d_baseline_ms: row.get(4)?,
                    stress_score: row.get(5)?,
                    sleep_score: row.get(6)?,
                    sleep_hours: row.get(7)?,
                    recovery_pct: row.get(8)?,
                    training_load: row.get(9)?,
                    last_workout_id: row.get(10)?,
                    last_workout_summary: row.get(11)?,
                    wiz_power_on: wiz_on.map(|v| v != 0),
                    wiz_brightness: row.get(13)?,
                    wiz_color_temp: row.get(14)?,
                    mac_idle_sec: row.get(15)?,
                    mac_app_category: row.get(16)?,
                    focus_streak_min: row.get(17)?,
                })
            },
        )
        .optional()
        .map_err(|e| e.to_string())
    }

    pub fn get_last_known_workout_id(&self) -> Result<Option<String>, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        conn.query_row(
            "SELECT last_workout_id FROM telemetry_ticks
             WHERE last_workout_id IS NOT NULL AND last_workout_id != ''
             ORDER BY id DESC LIMIT 1",
            [],
            |row| row.get(0),
        )
        .optional()
        .map_err(|e| e.to_string())
    }

    pub fn insert_state_snapshot(&self, state: &StateVector) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        conn.execute(
            "INSERT INTO state_snapshots (
                timestamp, familiarity, energy, surprise, friction, plasticity_locked
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                state.timestamp.to_rfc3339(),
                state.familiarity,
                state.energy,
                state.surprise,
                state.friction,
                if state.plasticity_locked { 1i64 } else { 0i64 },
            ],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn get_latest_state(&self) -> Result<Option<StateVector>, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        conn.query_row(
            "SELECT timestamp, familiarity, energy, surprise, friction, plasticity_locked
             FROM state_snapshots ORDER BY id DESC LIMIT 1",
            [],
            |row| {
                let ts_str: String = row.get(0)?;
                let ts = DateTime::parse_from_rfc3339(&ts_str)
                    .map(|dt| dt.with_timezone(&Utc))
                    .unwrap_or_else(|_| Utc::now());
                let locked: i64 = row.get(5)?;
                Ok(StateVector {
                    timestamp: ts,
                    familiarity: row.get(1)?,
                    energy: row.get(2)?,
                    surprise: row.get(3)?,
                    friction: row.get(4)?,
                    plasticity_locked: locked != 0,
                })
            },
        )
        .optional()
        .map_err(|e| e.to_string())
    }

    pub fn insert_episodic_event(
        &self,
        event_type: &str,
        payload_json: &str,
    ) -> Result<EpisodicEvent, String> {
        let now = Utc::now();
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        conn.execute(
            "INSERT INTO episodic_events (timestamp, event_type, payload_json, processed_in_sleep)
             VALUES (?1, ?2, ?3, 0)",
            params![now.to_rfc3339(), event_type, payload_json],
        )
        .map_err(|e| e.to_string())?;
        let id = conn.last_insert_rowid();
        let fts_body = format!("{event_type} {payload_json}");
        let _ = conn.execute(
            "INSERT INTO memory_fts (source_table, source_id, content) VALUES ('episodic_events', ?1, ?2)",
            params![id, fts_body],
        );
        let (ew, val, tag) = Amygdala::score_emotion(&fts_body, None);
        let _ = conn.execute(
            "INSERT OR IGNORE INTO memory_traces
             (source_table, source_id, emotional_weight, valence, emotion_tag, retention_strength, recall_count, created_at, last_recalled_at)
             VALUES ('episodic_events', ?1, ?2, ?3, ?4, 1.0, 0, ?5, ?5)",
            params![id, ew, val, tag, now.to_rfc3339()],
        );
        Ok(EpisodicEvent {
            id: Some(id),
            timestamp: now,
            event_type: event_type.to_string(),
            payload_json: payload_json.to_string(),
            processed_in_sleep: false,
        })
    }

    pub fn get_recent_events(&self, limit: usize) -> Result<Vec<EpisodicEvent>, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let mut stmt = conn
            .prepare(
                "SELECT id, timestamp, event_type, payload_json, processed_in_sleep
                 FROM episodic_events ORDER BY id DESC LIMIT ?1",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(params![limit as i64], |row| {
                let ts_str: String = row.get(1)?;
                let ts = DateTime::parse_from_rfc3339(&ts_str)
                    .map(|dt| dt.with_timezone(&Utc))
                    .unwrap_or_else(|_| Utc::now());
                let processed: i64 = row.get(4)?;
                Ok(EpisodicEvent {
                    id: Some(row.get(0)?),
                    timestamp: ts,
                    event_type: row.get(2)?,
                    payload_json: row.get(3)?,
                    processed_in_sleep: processed != 0,
                })
            })
            .map_err(|e| e.to_string())?;
        let mut out = Vec::new();
        for item in rows {
            out.push(item.map_err(|e| e.to_string())?);
        }
        Ok(out)
    }

    pub fn get_unprocessed_events(&self) -> Result<Vec<EpisodicEvent>, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let mut stmt = conn
            .prepare(
                "SELECT id, timestamp, event_type, payload_json, processed_in_sleep
                 FROM episodic_events WHERE processed_in_sleep = 0 ORDER BY id ASC",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |row| {
                let ts_str: String = row.get(1)?;
                let ts = DateTime::parse_from_rfc3339(&ts_str)
                    .map(|dt| dt.with_timezone(&Utc))
                    .unwrap_or_else(|_| Utc::now());
                let processed: i64 = row.get(4)?;
                Ok(EpisodicEvent {
                    id: Some(row.get(0)?),
                    timestamp: ts,
                    event_type: row.get(2)?,
                    payload_json: row.get(3)?,
                    processed_in_sleep: processed != 0,
                })
            })
            .map_err(|e| e.to_string())?;
        let mut out = Vec::new();
        for item in rows {
            out.push(item.map_err(|e| e.to_string())?);
        }
        Ok(out)
    }

    pub fn mark_events_processed(&self, ids: &[i64]) -> Result<usize, String> {
        if ids.is_empty() {
            return Ok(0);
        }
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let mut count = 0usize;
        for id in ids {
            count += conn
                .execute(
                    "UPDATE episodic_events SET processed_in_sleep = 1 WHERE id = ?1",
                    params![id],
                )
                .map_err(|e| e.to_string())?;
        }
        Ok(count)
    }

    pub fn insert_chat_message(
        &self,
        role: &str,
        content: &str,
        mode: Option<&str>,
        proactive: bool,
    ) -> Result<ChatMessage, String> {
        let now = Utc::now();
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        conn.execute(
            "INSERT INTO chat_messages (timestamp, role, content, mode, proactive)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![
                now.to_rfc3339(),
                role,
                content,
                mode,
                if proactive { 1i64 } else { 0i64 }
            ],
        )
        .map_err(|e| e.to_string())?;
        let id = conn.last_insert_rowid();
        let _ = conn.execute(
            "INSERT INTO memory_fts (source_table, source_id, content) VALUES ('chat_messages', ?1, ?2)",
            params![id, format!("{role}: {content}")],
        );
        let (ew, val, tag) = Amygdala::score_emotion(content, None);
        let _ = conn.execute(
            "INSERT OR IGNORE INTO memory_traces
             (source_table, source_id, emotional_weight, valence, emotion_tag, retention_strength, recall_count, created_at, last_recalled_at)
             VALUES ('chat_messages', ?1, ?2, ?3, ?4, 1.0, 0, ?5, ?5)",
            params![id, ew, val, tag, now.to_rfc3339()],
        );
        Ok(ChatMessage {
            id: Some(id),
            timestamp: now,
            role: role.to_string(),
            content: content.to_string(),
            mode: mode.map(|s| s.to_string()),
            proactive,
        })
    }

    pub fn get_recent_messages(&self, limit: usize) -> Result<Vec<ChatMessage>, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let mut stmt = conn
            .prepare(
                "SELECT id, timestamp, role, content, mode, proactive
                 FROM chat_messages ORDER BY id DESC LIMIT ?1",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(params![limit as i64], |row| {
                let ts_str: String = row.get(1)?;
                let ts = DateTime::parse_from_rfc3339(&ts_str)
                    .map(|dt| dt.with_timezone(&Utc))
                    .unwrap_or_else(|_| Utc::now());
                let proactive: i64 = row.get(5)?;
                Ok(ChatMessage {
                    id: Some(row.get(0)?),
                    timestamp: ts,
                    role: row.get(2)?,
                    content: row.get(3)?,
                    mode: row.get(4)?,
                    proactive: proactive != 0,
                })
            })
            .map_err(|e| e.to_string())?;
        let mut out = Vec::new();
        for item in rows {
            out.push(item.map_err(|e| e.to_string())?);
        }
        out.reverse();
        Ok(out)
    }

    pub fn get_chat_messages_after(
        &self,
        after_id: i64,
        limit: usize,
    ) -> Result<Vec<ChatMessage>, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let mut stmt = conn
            .prepare(
                "SELECT id, timestamp, role, content, mode, proactive
                 FROM chat_messages WHERE id > ?1 ORDER BY id ASC LIMIT ?2",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(params![after_id, limit as i64], |row| {
                let ts_str: String = row.get(1)?;
                let ts = DateTime::parse_from_rfc3339(&ts_str)
                    .map(|dt| dt.with_timezone(&Utc))
                    .unwrap_or_else(|_| Utc::now());
                let proactive: i64 = row.get(5)?;
                Ok(ChatMessage {
                    id: Some(row.get(0)?),
                    timestamp: ts,
                    role: row.get(2)?,
                    content: row.get(3)?,
                    mode: row.get(4)?,
                    proactive: proactive != 0,
                })
            })
            .map_err(|e| e.to_string())?;
        let mut out = Vec::new();
        for item in rows {
            out.push(item.map_err(|e| e.to_string())?);
        }
        Ok(out)
    }

    pub fn get_messages_before(
        &self,
        before_id: Option<i64>,
        limit: usize,
    ) -> Result<(Vec<ChatMessage>, bool), String> {
        let fetch_n = limit.clamp(1, 100) + 1;
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let mut out = Vec::new();
        let map_row = |row: &rusqlite::Row<'_>| -> rusqlite::Result<ChatMessage> {
            let ts_str: String = row.get(1)?;
            let ts = DateTime::parse_from_rfc3339(&ts_str)
                .map(|dt| dt.with_timezone(&Utc))
                .unwrap_or_else(|_| Utc::now());
            let proactive: i64 = row.get(5)?;
            Ok(ChatMessage {
                id: Some(row.get(0)?),
                timestamp: ts,
                role: row.get(2)?,
                content: row.get(3)?,
                mode: row.get(4)?,
                proactive: proactive != 0,
            })
        };
        if let Some(bid) = before_id {
            let mut stmt = conn
                .prepare(
                    "SELECT id, timestamp, role, content, mode, proactive
                     FROM chat_messages WHERE id < ?1 ORDER BY id DESC LIMIT ?2",
                )
                .map_err(|e| e.to_string())?;
            let rows = stmt
                .query_map(params![bid, fetch_n as i64], map_row)
                .map_err(|e| e.to_string())?;
            for item in rows {
                out.push(item.map_err(|e| e.to_string())?);
            }
        } else {
            let mut stmt = conn
                .prepare(
                    "SELECT id, timestamp, role, content, mode, proactive
                     FROM chat_messages ORDER BY id DESC LIMIT ?1",
                )
                .map_err(|e| e.to_string())?;
            let rows = stmt
                .query_map(params![fetch_n as i64], map_row)
                .map_err(|e| e.to_string())?;
            for item in rows {
                out.push(item.map_err(|e| e.to_string())?);
            }
        }
        let has_more = out.len() > limit;
        if has_more {
            out.truncate(limit);
        }
        out.reverse();
        Ok((out, has_more))
    }

    pub fn get_monologue_before(
        &self,
        before_id: Option<i64>,
        limit: usize,
    ) -> Result<(Vec<crate::schemas::MonologueEntry>, bool), String> {
        let fetch_n = limit.clamp(1, 50) + 1;
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let mut out = Vec::new();
        let map_row = |row: &rusqlite::Row<'_>| -> rusqlite::Result<crate::schemas::MonologueEntry> {
            let ts_str: String = row.get(1)?;
            let ts = DateTime::parse_from_rfc3339(&ts_str)
                .map(|dt| dt.with_timezone(&Utc))
                .unwrap_or_else(|_| Utc::now());
            let acted: i64 = row.get(6)?;
            Ok(crate::schemas::MonologueEntry {
                id: Some(row.get(0)?),
                timestamp: ts,
                kind: row.get(2)?,
                drive_context: row.get(3)?,
                content: row.get(4)?,
                impulse_action: row.get(5)?,
                acted_on: acted != 0,
            })
        };
        if let Some(bid) = before_id {
            let mut stmt = conn
                .prepare(
                    "SELECT id, timestamp, kind, drive_context, content, impulse_action, acted_on
                     FROM inner_monologue WHERE id < ?1 ORDER BY id DESC LIMIT ?2",
                )
                .map_err(|e| e.to_string())?;
            let rows = stmt
                .query_map(params![bid, fetch_n as i64], map_row)
                .map_err(|e| e.to_string())?;
            for item in rows {
                out.push(item.map_err(|e| e.to_string())?);
            }
        } else {
            let mut stmt = conn
                .prepare(
                    "SELECT id, timestamp, kind, drive_context, content, impulse_action, acted_on
                     FROM inner_monologue ORDER BY id DESC LIMIT ?1",
                )
                .map_err(|e| e.to_string())?;
            let rows = stmt
                .query_map(params![fetch_n as i64], map_row)
                .map_err(|e| e.to_string())?;
            for item in rows {
                out.push(item.map_err(|e| e.to_string())?);
            }
        }
        let has_more = out.len() > limit;
        if has_more {
            out.truncate(limit);
        }
        Ok((out, has_more))
    }

    pub fn get_actuator_actions_before(
        &self,
        before_id: Option<i64>,
        limit: usize,
    ) -> Result<(Vec<ActuatorActionLog>, bool), String> {
        let fetch_n = limit.clamp(1, 50) + 1;
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let mut out = Vec::new();
        let map_row = |row: &rusqlite::Row<'_>| -> rusqlite::Result<ActuatorActionLog> {
            let ts_str: String = row.get(1)?;
            let ts = DateTime::parse_from_rfc3339(&ts_str)
                .map(|dt| dt.with_timezone(&Utc))
                .unwrap_or_else(|_| Utc::now());
            let rev: i64 = row.get(7)?;
            Ok(ActuatorActionLog {
                id: Some(row.get(0)?),
                timestamp: ts,
                actuator: row.get(2)?,
                tier: row.get(3)?,
                summary: row.get(4)?,
                status: row.get(5)?,
                payload_json: row.get(6)?,
                reversible: rev != 0,
            })
        };
        if let Some(bid) = before_id {
            let mut stmt = conn
                .prepare(
                    "SELECT id, timestamp, actuator, tier, summary, status, payload_json, reversible
                     FROM actuator_actions
                     WHERE id < ?1 AND actuator != 'ios_push'
                     ORDER BY id DESC LIMIT ?2",
                )
                .map_err(|e| e.to_string())?;
            let rows = stmt
                .query_map(params![bid, fetch_n as i64], map_row)
                .map_err(|e| e.to_string())?;
            for item in rows {
                out.push(item.map_err(|e| e.to_string())?);
            }
        } else {
            let mut stmt = conn
                .prepare(
                    "SELECT id, timestamp, actuator, tier, summary, status, payload_json, reversible
                     FROM actuator_actions
                     WHERE actuator != 'ios_push'
                     ORDER BY id DESC LIMIT ?1",
                )
                .map_err(|e| e.to_string())?;
            let rows = stmt
                .query_map(params![fetch_n as i64], map_row)
                .map_err(|e| e.to_string())?;
            for item in rows {
                out.push(item.map_err(|e| e.to_string())?);
            }
        }
        let has_more = out.len() > limit;
        if has_more {
            out.truncate(limit);
        }
        Ok((out, has_more))
    }

    pub fn get_experiences_page(
        &self,
        category: Option<&str>,
        offset: usize,
        limit: usize,
    ) -> Result<(Vec<crate::schemas::AgentExperience>, bool), String> {
        let fetch_n = limit.clamp(1, 50) + 1;
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let where_clause = match category.unwrap_or("all") {
            "building" => "WHERE mode = 'sandbox_tinker' OR source LIKE '%sandbox%'",
            "music" => "WHERE mode = 'music_dig' OR source LIKE '%music%' OR source LIKE '%itunes%' OR source LIKE '%bandcamp%'",
            "news" | "discoveries" => "WHERE mode != 'sandbox_tinker' AND mode != 'music_dig' AND source NOT LIKE '%sandbox%' AND source NOT LIKE '%music%' AND source NOT LIKE '%itunes%'",
            _ => "",
        };
        let sql = format!(
            "SELECT id, created_at, topic_slug, source, mode, title, url, image_url, excerpt, reflection, shareability, shared_at
             FROM agent_experiences {where_clause} ORDER BY id DESC LIMIT ?1 OFFSET ?2"
        );
        let mut stmt = conn.prepare(&sql).map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(params![fetch_n as i64, offset as i64], |row| {
                let ts_str: String = row.get(1)?;
                let created_at = DateTime::parse_from_rfc3339(&ts_str)
                    .map(|dt| dt.with_timezone(&Utc))
                    .unwrap_or_else(|_| Utc::now());
                let shared_str: Option<String> = row.get(11)?;
                let shared_at = shared_str.and_then(|s| {
                    DateTime::parse_from_rfc3339(&s)
                        .ok()
                        .map(|dt| dt.with_timezone(&Utc))
                });
                Ok(crate::schemas::AgentExperience {
                    id: Some(row.get(0)?),
                    created_at,
                    topic_slug: row.get(2)?,
                    source: row.get(3)?,
                    mode: row.get(4)?,
                    title: row.get(5)?,
                    url: row.get(6)?,
                    image_url: row.get(7)?,
                    excerpt: row.get(8)?,
                    reflection: row.get(9)?,
                    shareability: row.get(10)?,
                    shared_at,
                })
            })
            .map_err(|e| e.to_string())?;
        let mut out = Vec::new();
        for item in rows {
            out.push(item.map_err(|e| e.to_string())?);
        }
        let has_more = out.len() > limit;
        if has_more {
            out.truncate(limit);
        }
        Ok((out, has_more))
    }

    pub fn adjust_latest_assistant_engagement(&self, delta: f64) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        conn.execute(
            "UPDATE chat_messages
             SET engagement_score = MAX(-3.0, MIN(5.0, engagement_score + ?1))
             WHERE id = (SELECT id FROM chat_messages WHERE role = 'assistant' ORDER BY id DESC LIMIT 1)",
            params![delta],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    }

    /// Retrieves real past (User -> Subcore) pairs weighted by engagement AND recency decay
    /// (72h half-life) so Mote's voice keeps evolving instead of freezing on all-time winners.
    pub fn get_top_voice_anchors(&self, limit: usize) -> Result<Vec<VoiceAnchor>, String> {
        self.get_decayed_voice_anchors(limit, false)
    }

    pub fn get_decayed_voice_anchors(
        &self,
        limit: usize,
        prefer_deep_work: bool,
    ) -> Result<Vec<VoiceAnchor>, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let mut stmt = conn
            .prepare(
                "SELECT
                    (SELECT content FROM chat_messages u
                     WHERE u.role = 'user' AND u.id < a.id
                     ORDER BY u.id DESC LIMIT 1) AS user_text,
                    a.content,
                    a.mode,
                    a.engagement_score,
                    a.timestamp
                 FROM chat_messages a
                 WHERE a.role = 'assistant'
                   AND a.engagement_score >= 0.4
                   AND length(a.content) BETWEEN 12 AND 780
                 ORDER BY a.id DESC
                 LIMIT 48",
            )
            .map_err(|e| e.to_string())?;
        let now = Utc::now();
        let rows = stmt
            .query_map([], |row| {
                let user_opt: Option<String> = row.get(0)?;
                let content: String = row.get(1).unwrap_or_default();
                let mode: Option<String> = row.get(2).ok();
                let eng: f64 = row.get(3).unwrap_or(0.0);
                let ts_raw: String = row.get(4).unwrap_or_default();
                Ok((user_opt, content, mode, eng, ts_raw))
            })
            .map_err(|e| e.to_string())?;

        let mut scored: Vec<(f64, VoiceAnchor)> = Vec::new();
        for item in rows {
            let (user_opt, content, mode, eng, ts_raw) = item.map_err(|e| e.to_string())?;
            let Some(user_text) = user_opt else {
                continue;
            };
            // Skip robotic actuator-only echoes or sandbox error lines
            if content.contains("*Aux skipped:") || content.contains("Antigravity CLI is temporarily") {
                continue;
            }
            let age_hours = DateTime::parse_from_rfc3339(&ts_raw)
                .map(|dt| ((now - dt.with_timezone(&Utc)).num_seconds().max(0) as f64) / 3600.0)
                .unwrap_or(24.0);
            // Smooth 72-hour half-life so recent chemistry continuously rotates Mote's voice
            let recency = 0.5_f64.powf(age_hours / 72.0).max(0.18);
            let words = content.split_whitespace().count();
            let register_fit = if prefer_deep_work {
                if words >= 28 { 1.35 } else { 0.85 }
            } else if words <= 45 {
                1.15
            } else {
                0.90
            };
            let rank = eng * recency * register_fit;
            scored.push((
                rank,
                VoiceAnchor {
                    user_text,
                    assistant_text: content,
                    mode,
                    engagement_score: eng,
                },
            ));
        }
        scored.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
        Ok(scored.into_iter().take(limit).map(|(_, a)| a).collect())
    }

    pub fn get_recent_assistant_messages(&self, limit: usize) -> Vec<String> {
        let Ok(conn) = self.conn.lock() else {
            return Vec::new();
        };
        let Ok(mut stmt) = conn.prepare(
            "SELECT content FROM chat_messages
             WHERE role = 'assistant' AND length(content) >= 10
             ORDER BY id DESC LIMIT ?1",
        ) else {
            return Vec::new();
        };
        let Ok(rows) = stmt.query_map(params![limit as i64], |r| r.get::<_, String>(0)) else {
            return Vec::new();
        };
        rows.flatten().collect()
    }

    pub fn list_checkins(&self) -> Result<Vec<ScheduledCheckin>, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let mut stmt = conn
            .prepare(
                "SELECT id, label, kind, trigger_key, prompt, cooldown_min, enabled, last_fired_at
                 FROM scheduled_checkins ORDER BY kind ASC, id ASC",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |row| {
                let en: i64 = row.get(6)?;
                Ok(ScheduledCheckin {
                    id: Some(row.get(0)?),
                    label: row.get(1)?,
                    kind: row.get(2)?,
                    trigger_key: row.get(3)?,
                    prompt: row.get(4)?,
                    cooldown_min: row.get(5)?,
                    enabled: en != 0,
                    last_fired_at: row.get(7)?,
                })
            })
            .map_err(|e| e.to_string())?;
        let mut out = Vec::new();
        for item in rows {
            out.push(item.map_err(|e| e.to_string())?);
        }
        Ok(out)
    }

    pub fn upsert_checkin(&self, item: &ScheduledCheckin) -> Result<ScheduledCheckin, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let enabled_int = if item.enabled { 1i64 } else { 0i64 };
        if let Some(id) = item.id {
            conn.execute(
                "UPDATE scheduled_checkins
                 SET label = ?1, kind = ?2, trigger_key = ?3, prompt = ?4, cooldown_min = ?5, enabled = ?6
                 WHERE id = ?7",
                params![
                    item.label,
                    item.kind,
                    item.trigger_key,
                    item.prompt,
                    item.cooldown_min,
                    enabled_int,
                    id
                ],
            )
            .map_err(|e| e.to_string())?;
            Ok(item.clone())
        } else {
            conn.execute(
                "INSERT INTO scheduled_checkins (label, kind, trigger_key, prompt, cooldown_min, enabled)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![
                    item.label,
                    item.kind,
                    item.trigger_key,
                    item.prompt,
                    item.cooldown_min,
                    enabled_int
                ],
            )
            .map_err(|e| e.to_string())?;
            let mut created = item.clone();
            created.id = Some(conn.last_insert_rowid());
            Ok(created)
        }
    }

    pub fn delete_checkin(&self, id: i64) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        conn.execute("DELETE FROM scheduled_checkins WHERE id = ?1", params![id])
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn mark_checkin_fired(&self, id: i64, when_iso: &str) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        conn.execute(
            "UPDATE scheduled_checkins SET last_fired_at = ?1 WHERE id = ?2",
            params![when_iso, id],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn insert_ios_signal(&self, payload: &IosSignalPayload) -> Result<i64, String> {
        let now = payload.timestamp.unwrap_or_else(Utc::now);
        let raw_json = serde_json::to_string(payload).map_err(|e| e.to_string())?;
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        conn.execute(
            "INSERT INTO ios_signals (timestamp, event_type, location_context, focus_mode, payload_json)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![
                now.to_rfc3339(),
                payload.event_type,
                payload.location_context,
                payload.focus_mode,
                raw_json
            ],
        )
        .map_err(|e| e.to_string())?;
        let id = conn.last_insert_rowid();
        let _ = conn.execute(
            "INSERT INTO memory_fts (source_table, source_id, content) VALUES ('ios_signals', ?1, ?2)",
            params![id, format!("{} {}", payload.event_type, raw_json)],
        );
        Ok(id)
    }

    pub fn insert_actuator_action(
        &self,
        action: &ActuatorActionLog,
    ) -> Result<ActuatorActionLog, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        conn.execute(
            "INSERT INTO actuator_actions (timestamp, actuator, tier, summary, status, payload_json, reversible)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                action.timestamp.to_rfc3339(),
                action.actuator,
                action.tier,
                action.summary,
                action.status,
                action.payload_json,
                if action.reversible { 1i64 } else { 0i64 }
            ],
        )
        .map_err(|e| e.to_string())?;
        let mut saved = action.clone();
        let id = conn.last_insert_rowid();
        saved.id = Some(id);
        let _ = conn.execute(
            "INSERT INTO memory_fts (source_table, source_id, content) VALUES ('actuator_actions', ?1, ?2)",
            params![id, format!("{} {} {}", action.actuator, action.status, action.summary)],
        );
        Ok(saved)
    }

    pub fn get_recent_actuator_actions(
        &self,
        limit: usize,
    ) -> Result<Vec<ActuatorActionLog>, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let mut stmt = conn
            .prepare(
                "SELECT id, timestamp, actuator, tier, summary, status, payload_json, reversible
                 FROM actuator_actions ORDER BY id DESC LIMIT ?1",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(params![limit as i64], |row| {
                let ts_str: String = row.get(1)?;
                let ts = DateTime::parse_from_rfc3339(&ts_str)
                    .map(|dt| dt.with_timezone(&Utc))
                    .unwrap_or_else(|_| Utc::now());
                let rev: i64 = row.get(7)?;
                Ok(ActuatorActionLog {
                    id: Some(row.get(0)?),
                    timestamp: ts,
                    actuator: row.get(2)?,
                    tier: row.get(3)?,
                    summary: row.get(4)?,
                    status: row.get(5)?,
                    payload_json: row.get(6)?,
                    reversible: rev != 0,
                })
            })
            .map_err(|e| e.to_string())?;
        let mut out = Vec::new();
        for item in rows {
            out.push(item.map_err(|e| e.to_string())?);
        }
        Ok(out)
    }

    // --- Non-Note Memory: SQLite FTS5 Search, Topic Dossiers, and Compiled Skills ---

    pub fn search_past_experience(&self, query: &str, limit: usize) -> Result<Vec<FtsHit>, String> {
        let terms: Vec<String> = query
            .split(|c: char| !c.is_alphanumeric())
            .map(|w| w.trim().to_ascii_lowercase())
            .filter(|w| w.len() >= 3)
            .take(6)
            .collect();
        if terms.is_empty() {
            return Ok(Vec::new());
        }
        let fts_query = terms.join(" OR ");
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let mut stmt = conn
            .prepare(
                "SELECT source_table, source_id, substr(content, 1, 220)
                 FROM memory_fts
                 WHERE memory_fts MATCH ?1
                 ORDER BY rank
                 LIMIT ?2",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(params![fts_query, limit as i64], |row| {
                Ok(FtsHit {
                    source_table: row.get(0)?,
                    source_id: row.get(1)?,
                    snippet: row.get(2)?,
                })
            })
            .map_err(|e| e.to_string())?;
        let mut out = Vec::new();
        for item in rows {
            out.push(item.map_err(|e| e.to_string())?);
        }
        Ok(out)
    }

    /// Last-ditch exact chat-history search over SQLite FTS5 (`chat_messages` only), returning
    /// matching past exchanges with their adjacent partner turn and clean relative timestamps.
    pub fn search_chat_archive(
        &self,
        query: &str,
        exclude_ids: &[i64],
        limit: usize,
    ) -> Result<Vec<ChatArchiveHit>, String> {
        const STOP: &[&str] = &[
            "the", "and", "for", "with", "that", "this", "from", "into", "your", "have",
            "what", "when", "were", "where", "about", "remember", "earlier", "before", "said",
            "told", "talked", "talking", "last", "night", "week", "yesterday", "ago", "did",
            "you", "can", "could", "would", "just", "like", "know", "think", "really", "very",
            "some", "more", "then", "than", "them", "they", "been", "here", "there", "thing",
        ];
        let mut terms: Vec<String> = Vec::new();
        for tok in query
            .split(|c: char| !c.is_alphanumeric())
            .map(|w| w.trim().to_ascii_lowercase())
            .filter(|w| w.len() >= 3 && !STOP.contains(&w.as_str()))
        {
            if !terms.contains(&tok) {
                terms.push(tok);
                if terms.len() >= 6 {
                    break;
                }
            }
        }
        if terms.is_empty() {
            return Ok(Vec::new());
        }
        let fts_query = terms.join(" OR ");
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let fetch_limit = ((limit + exclude_ids.len()) * 2).max(12) as i64;
        let mut stmt = conn
            .prepare(
                "SELECT c.id, c.role, c.content, c.timestamp
                 FROM memory_fts f
                 JOIN chat_messages c ON c.id = f.source_id
                 WHERE f.source_table = 'chat_messages'
                   AND memory_fts MATCH ?1
                 ORDER BY f.rank
                 LIMIT ?2",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(params![fts_query, fetch_limit], |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                ))
            })
            .map_err(|e| e.to_string())?;

        let strip_cards = |raw: &str| -> String {
            let mut out = String::with_capacity(raw.len());
            let mut rest = raw;
            while let Some(s) = rest.find("[[") {
                out.push_str(&rest[..s]);
                if let Some(e) = rest[s..].find("]]") {
                    rest = &rest[s + e + 2..];
                } else {
                    break;
                }
            }
            out.push_str(rest);
            out.split_whitespace().collect::<Vec<_>>().join(" ")
        };

        let mut hits = Vec::new();
        let mut seen_ids = std::collections::HashSet::<i64>::new();
        for item in rows {
            let (id, role, content, ts_raw) = item.map_err(|e| e.to_string())?;
            if exclude_ids.contains(&id) || !seen_ids.insert(id) {
                continue;
            }
            let clean = strip_cards(&content);
            if clean.len() < 8 {
                continue;
            }
            let ts = DateTime::parse_from_rfc3339(&ts_raw)
                .map(|dt| dt.with_timezone(&Utc))
                .unwrap_or_else(|_| Utc::now());

            // Fetch paired neighbor turn (reply after a user hit, or prompt before an assistant hit)
            // and mark it seen so we never duplicate both halves of the same exchange!
            let pair_id = if role == "user" { id + 1 } else { id - 1 };
            let context_pair: Option<String> = conn
                .query_row(
                    "SELECT role, content FROM chat_messages WHERE id = ?1",
                    params![pair_id],
                    |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
                )
                .ok()
                .and_then(|(pr, pc)| {
                    if pr == role {
                        return None;
                    }
                    let c = strip_cards(&pc);
                    if c.is_empty() {
                        None
                    } else {
                        seen_ids.insert(pair_id);
                        let user_name = crate::config::current_user_name();
                        let who = if pr == "user" {
                            user_name.as_str()
                        } else {
                            "You"
                        };
                        Some(format!("{who}: {}", c.chars().take(180).collect::<String>()))
                    }
                });

            hits.push(ChatArchiveHit {
                id,
                role,
                content: clean.chars().take(240).collect(),
                timestamp: ts,
                context_pair,
            });
            if hits.len() >= limit {
                break;
            }
        }
        Ok(hits)
    }

    pub fn list_memory_topics(&self) -> Result<Vec<MemoryTopic>, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let mut stmt = conn
            .prepare(
                "SELECT slug, title, summary_md, keywords_json, updated_at, access_count
                 FROM memory_topics ORDER BY access_count DESC, slug ASC",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |row| {
                let kw_raw: String = row.get(3)?;
                let keywords: Vec<String> = serde_json::from_str(&kw_raw).unwrap_or_default();
                let ts_str: String = row.get(4)?;
                let updated_at = DateTime::parse_from_rfc3339(&ts_str)
                    .map(|dt| dt.with_timezone(&Utc))
                    .unwrap_or_else(|_| Utc::now());
                Ok(MemoryTopic {
                    slug: row.get(0)?,
                    title: row.get(1)?,
                    summary_md: row.get(2)?,
                    keywords,
                    updated_at,
                    access_count: row.get(5)?,
                })
            })
            .map_err(|e| e.to_string())?;
        let mut out = Vec::new();
        for item in rows {
            out.push(item.map_err(|e| e.to_string())?);
        }
        Ok(out)
    }

    pub fn upsert_memory_topic(&self, topic: &MemoryTopic) -> Result<(), String> {
        let kw_json = serde_json::to_string(&topic.keywords).map_err(|e| e.to_string())?;
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        conn.execute(
            "INSERT INTO memory_topics (slug, title, summary_md, keywords_json, updated_at, access_count)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT(slug) DO UPDATE SET
               title = excluded.title,
               summary_md = excluded.summary_md,
               keywords_json = excluded.keywords_json,
               updated_at = excluded.updated_at",
            params![
                topic.slug,
                topic.title,
                topic.summary_md,
                kw_json,
                topic.updated_at.to_rfc3339(),
                topic.access_count
            ],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn bump_topic_access(&self, slug: &str) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        conn.execute(
            "UPDATE memory_topics SET access_count = access_count + 1 WHERE slug = ?1",
            params![slug],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn list_skills(&self) -> Result<Vec<CompiledSkill>, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let mut stmt = conn
            .prepare(
                "SELECT slug, title, trigger_kind, trigger_expr, trust_tier, instructions_md,
                        success_count, failure_count, graduated_to_reflex, updated_at
                 FROM skills ORDER BY graduated_to_reflex DESC, success_count DESC, slug ASC",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |row| {
                let grad: i64 = row.get(8)?;
                let ts_str: String = row.get(9)?;
                let updated_at = DateTime::parse_from_rfc3339(&ts_str)
                    .map(|dt| dt.with_timezone(&Utc))
                    .unwrap_or_else(|_| Utc::now());
                Ok(CompiledSkill {
                    slug: row.get(0)?,
                    title: row.get(1)?,
                    trigger_kind: row.get(2)?,
                    trigger_expr: row.get(3)?,
                    trust_tier: row.get(4)?,
                    instructions_md: row.get(5)?,
                    success_count: row.get(6)?,
                    failure_count: row.get(7)?,
                    graduated_to_reflex: grad != 0,
                    updated_at,
                })
            })
            .map_err(|e| e.to_string())?;
        let mut out = Vec::new();
        for item in rows {
            out.push(item.map_err(|e| e.to_string())?);
        }
        Ok(out)
    }

    pub fn upsert_skill(&self, skill: &CompiledSkill) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        conn.execute(
            "INSERT INTO skills (
                slug, title, trigger_kind, trigger_expr, trust_tier, instructions_md,
                success_count, failure_count, graduated_to_reflex, updated_at
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
             ON CONFLICT(slug) DO UPDATE SET
                title = excluded.title,
                trigger_kind = excluded.trigger_kind,
                trigger_expr = excluded.trigger_expr,
                trust_tier = excluded.trust_tier,
                instructions_md = excluded.instructions_md,
                graduated_to_reflex = CASE
                    WHEN skills.success_count >= 5 AND skills.failure_count = 0 THEN 1
                    ELSE excluded.graduated_to_reflex
                END,
                updated_at = excluded.updated_at",
            params![
                skill.slug,
                skill.title,
                skill.trigger_kind,
                skill.trigger_expr,
                skill.trust_tier,
                skill.instructions_md,
                skill.success_count,
                skill.failure_count,
                if skill.graduated_to_reflex { 1i64 } else { 0i64 },
                skill.updated_at.to_rfc3339()
            ],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn record_skill_outcome(&self, slug: &str, positive: bool) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        if positive {
            conn.execute(
                "UPDATE skills
                 SET success_count = success_count + 1,
                     graduated_to_reflex = CASE WHEN (success_count + 1) >= 5 AND failure_count = 0 THEN 1 ELSE graduated_to_reflex END,
                     updated_at = ?2
                 WHERE slug = ?1",
                params![slug, Utc::now().to_rfc3339()],
            )
            .map_err(|e| e.to_string())?;
        } else {
            conn.execute(
                "UPDATE skills
                 SET failure_count = failure_count + 1,
                     graduated_to_reflex = 0,
                     updated_at = ?2
                 WHERE slug = ?1",
                params![slug, Utc::now().to_rfc3339()],
            )
            .map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    // --- Energy Metering Ledger ---

    #[allow(clippy::too_many_arguments)]
    pub fn insert_energy_sample(
        &self,
        component: &str,
        tier: &str,
        duration_us: u64,
        est_tokens: u64,
        local_joules: f64,
        cortical_est_joules: f64,
        saved_joules: f64,
        was_blocked_wakeup: bool,
    ) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        conn.execute(
            "INSERT INTO energy_ledger (
                timestamp, component, tier, duration_us, est_tokens,
                local_joules, cortical_est_joules, saved_joules, was_blocked_wakeup
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![
                Utc::now().to_rfc3339(),
                component,
                tier,
                duration_us as i64,
                est_tokens as i64,
                local_joules,
                cortical_est_joules,
                saved_joules,
                if was_blocked_wakeup { 1i64 } else { 0i64 }
            ],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn summarize_energy_24h(
        &self,
        battery_system_watts: Option<f64>,
    ) -> Result<EnergySummary, String> {
        let cutoff = (Utc::now() - chrono::Duration::hours(24)).to_rfc3339();
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let (
            local_j,
            cortical_j,
            saved_j,
            sub_ops,
            cort_calls,
            blocked_wakes,
            earliest_ts,
        ): (f64, f64, f64, i64, i64, i64, Option<String>) = conn
            .query_row(
                "SELECT
                    COALESCE(SUM(local_joules), 0.0),
                    COALESCE(SUM(cortical_est_joules), 0.0),
                    COALESCE(SUM(saved_joules), 0.0),
                    COALESCE(SUM(CASE WHEN tier IN ('tier0_reflex', 'tier1_subcortical') THEN 1 ELSE 0 END), 0),
                    COALESCE(SUM(CASE WHEN tier IN ('tier2_light_cortex', 'tier3_full_cortex') THEN 1 ELSE 0 END), 0),
                    COALESCE(SUM(was_blocked_wakeup), 0),
                    MIN(timestamp)
                 FROM energy_ledger
                 WHERE timestamp >= ?1",
                params![cutoff],
                |row| {
                    Ok((
                        row.get(0)?,
                        row.get(1)?,
                        row.get(2)?,
                        row.get(3)?,
                        row.get(4)?,
                        row.get(5)?,
                        row.get(6)?,
                    ))
                },
            )
            .map_err(|e| e.to_string())?;

        // Compute observed window span (at least 60s so freshly booted average watts aren't spiky)
        let elapsed_sec = earliest_ts
            .and_then(|s| DateTime::parse_from_rfc3339(&s).ok())
            .map(|dt| (Utc::now() - dt.with_timezone(&Utc)).num_seconds().max(60) as f64)
            .unwrap_or(60.0)
            .min(86_400.0);

        let total_j = local_j + cortical_j;
        let avg_local_mw = (local_j / elapsed_sec) * 1000.0;
        let avg_total_mw = (total_j / elapsed_sec) * 1000.0;
        let human_brain_power_pct = (avg_total_mw / 20_000.0) * 100.0;

        let total_ops = (sub_ops + cort_calls).max(1) as f64;
        let offload_ratio_pct = ((sub_ops as f64) / total_ops) * 100.0;

        let r2 = |v: f64| (v * 100.0).round() / 100.0;
        let r3 = |v: f64| (v * 1000.0).round() / 1000.0;

        Ok(EnergySummary {
            window_hours: r2(elapsed_sec / 3600.0),
            local_joules_24h: r3(local_j),
            cortical_est_joules_24h: r2(cortical_j),
            total_joules_24h: r2(total_j),
            est_joules_saved_24h: r2(saved_j),
            avg_local_mw: r2(avg_local_mw),
            avg_total_mw: r2(avg_total_mw),
            human_brain_power_pct: r3(human_brain_power_pct),
            subcortical_ops_24h: sub_ops.max(0) as u64,
            cortical_calls_24h: cort_calls.max(0) as u64,
            wakeups_saved_24h: blocked_wakes.max(0) as u64,
            offload_ratio_pct: r2(offload_ratio_pct),
            battery_system_watts,
        })
    }

    // --- Structured Beliefs & 0-Token Synaptic Homeostasis ---

    pub fn upsert_belief(
        &self,
        topic_slug: &str,
        text: &str,
        confidence: f64,
        ttl_days: Option<i64>,
    ) -> Result<i64, String> {
        let now = Utc::now();
        let trimmed = text.trim();
        if trimmed.is_empty() {
            return Err("Empty belief text".to_string());
        }
        let expires_iso = ttl_days
            .filter(|&d| d > 0)
            .map(|d| (now + chrono::Duration::days(d)).to_rfc3339());
        let conn = self.conn.lock().map_err(|e| e.to_string())?;

        // Deduplicate case-insensitively on same topic + text -> reinforce confidence
        let existing: Option<(i64, f64)> = conn
            .query_row(
                "SELECT id, confidence FROM beliefs WHERE topic_slug = ?1 AND lower(text) = lower(?2) LIMIT 1",
                params![topic_slug, trimmed],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .map_err(|e| e.to_string())?;

        if let Some((id, prev_conf)) = existing {
            let boosted = (prev_conf + 0.15).clamp(0.1, 1.0);
            conn.execute(
                "UPDATE beliefs
                 SET confidence = ?1, reinforcement_count = reinforcement_count + 1,
                     updated_at = ?2, expires_at = COALESCE(?3, expires_at)
                 WHERE id = ?4",
                params![boosted, now.to_rfc3339(), expires_iso, id],
            )
            .map_err(|e| e.to_string())?;
            return Ok(id);
        }

        conn.execute(
            "INSERT INTO beliefs (topic_slug, text, confidence, reinforcement_count, created_at, updated_at, expires_at)
             VALUES (?1, ?2, ?3, 1, ?4, ?5, ?6)",
            params![
                topic_slug,
                trimmed,
                confidence.clamp(0.1, 1.0),
                now.to_rfc3339(),
                now.to_rfc3339(),
                expires_iso
            ],
        )
        .map_err(|e| e.to_string())?;
        Ok(conn.last_insert_rowid())
    }

    pub fn list_active_beliefs(&self, min_confidence: f64) -> Result<Vec<BeliefRecord>, String> {
        let now_iso = Utc::now().to_rfc3339();
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let mut stmt = conn
            .prepare(
                "SELECT id, topic_slug, text, confidence, reinforcement_count, created_at, updated_at, expires_at
                 FROM beliefs
                 WHERE confidence >= ?1 AND (expires_at IS NULL OR expires_at > ?2)
                 ORDER BY confidence DESC, reinforcement_count DESC, id DESC",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(params![min_confidence, now_iso], |row| {
                let parse_ts = |s: String| {
                    DateTime::parse_from_rfc3339(&s)
                        .map(|dt| dt.with_timezone(&Utc))
                        .unwrap_or_else(|_| Utc::now())
                };
                let exp_opt: Option<String> = row.get(7)?;
                Ok(BeliefRecord {
                    id: Some(row.get(0)?),
                    topic_slug: row.get(1)?,
                    text: row.get(2)?,
                    confidence: row.get(3)?,
                    reinforcement_count: row.get(4)?,
                    created_at: parse_ts(row.get(5)?),
                    updated_at: parse_ts(row.get(6)?),
                    expires_at: exp_opt.map(parse_ts),
                })
            })
            .map_err(|e| e.to_string())?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r.map_err(|e| e.to_string())?);
        }
        Ok(out)
    }

    /// Global Synaptic Homeostasis (0 LLM tokens):
    /// Downscales every belief's confidence by `decay_factor` (e.g. 0.90) and prunes
    /// expired beliefs or beliefs decayed below `prune_threshold` (e.g. 0.25).
    pub fn decay_and_prune_beliefs(
        &self,
        decay_factor: f64,
        prune_threshold: f64,
    ) -> Result<(usize, usize), String> {
        let now_iso = Utc::now().to_rfc3339();
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let decayed = conn
            .execute(
                "UPDATE beliefs SET confidence = confidence * ?1",
                params![decay_factor.clamp(0.5, 0.99)],
            )
            .map_err(|e| e.to_string())?;
        let pruned = conn
            .execute(
                "DELETE FROM beliefs WHERE confidence < ?1 OR (expires_at IS NOT NULL AND expires_at <= ?2)",
                params![prune_threshold, now_iso],
            )
            .map_err(|e| e.to_string())?;
        Ok((decayed, pruned))
    }

    /// Queries numeric COROS/telemetry tuples for 0-token Hebbian correlation mining.
    pub fn get_sleep_hrv_pairs(&self, limit: usize) -> Result<Vec<(f64, f64, Option<f64>)>, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let mut stmt = conn
            .prepare(
                "SELECT sleep_hours, hrv_ms, recovery_pct
                 FROM telemetry_ticks
                 WHERE sleep_hours IS NOT NULL AND hrv_ms IS NOT NULL
                 ORDER BY id DESC LIMIT ?1",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(params![limit as i64], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .map_err(|e| e.to_string())?;
        let mut out = Vec::new();
        for item in rows {
            out.push(item.map_err(|e| e.to_string())?);
        }
        Ok(out)
    }

    /// Queries timestamps of `arriving_home` / `arrived_home` iOS transitions for commute pattern mining.
    pub fn get_home_arrival_timestamps(&self, limit: usize) -> Result<Vec<DateTime<Utc>>, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let mut stmt = conn
            .prepare(
                "SELECT timestamp FROM ios_signals
                 WHERE event_type IN ('arriving_home', 'arrived_home')
                 ORDER BY id DESC LIMIT ?1",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(params![limit as i64], |r| {
                let s: String = r.get(0)?;
                Ok(DateTime::parse_from_rfc3339(&s)
                    .map(|dt| dt.with_timezone(&Utc))
                    .unwrap_or_else(|_| Utc::now()))
            })
            .map_err(|e| e.to_string())?;
        let mut out = Vec::new();
        for item in rows {
            out.push(item.map_err(|e| e.to_string())?);
        }
        Ok(out)
    }

    // =========================================================================
    // Companion Core: Agent-Owned Interest Graph & Independent Experiences
    // =========================================================================

    pub fn upsert_interest(
        &self,
        slug: &str,
        topic: &str,
        category: &str,
        salience_boost: f64,
    ) -> Result<(), String> {
        let clean_slug = slug.trim();
        let clean_topic = topic.trim();
        let lower_t = clean_topic.to_ascii_lowercase();
        let looks_like_harness_junk = clean_topic.chars().count() > 48
            || lower_t.contains("build_studio")
            || lower_t.contains("explore_novelty")
            || lower_t.contains("state.json")
            || lower_t.contains("server-side")
            || clean_topic.contains('<')
            || clean_topic.contains('>');
        if clean_slug.is_empty() || clean_topic.is_empty() || looks_like_harness_junk {
            return Ok(());
        }
        let now_iso = Utc::now().to_rfc3339();
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let existing: Option<(f64, i64)> = conn
            .query_row(
                "SELECT salience, mentions FROM interests WHERE slug = ?1",
                params![clean_slug],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .map_err(|e| e.to_string())?;

        if let Some((sal, mentions)) = existing {
            let next_sal = (sal + salience_boost).clamp(0.15, 1.0);
            conn.execute(
                "UPDATE interests
                 SET salience = ?1, mentions = ?2, last_mentioned_at = ?3
                 WHERE slug = ?4",
                params![next_sal, mentions + 1, now_iso, clean_slug],
            )
            .map_err(|e| e.to_string())?;
        } else {
            conn.execute(
                "INSERT INTO interests (slug, topic, category, salience, mentions, last_mentioned_at)
                 VALUES (?1, ?2, ?3, ?4, 1, ?5)",
                params![
                    clean_slug,
                    clean_topic,
                    category,
                    salience_boost.clamp(0.35, 0.95),
                    now_iso
                ],
            )
            .map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    pub fn list_interests(&self, limit: usize) -> Result<Vec<InterestRecord>, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let mut stmt = conn
            .prepare(
                "SELECT slug, topic, category, salience, mentions, last_mentioned_at, last_explored_at
                 FROM interests
                 ORDER BY salience DESC, last_mentioned_at DESC
                 LIMIT ?1",
            )
            .map_err(|e| e.to_string())?;
        let parse_ts = |s: String| {
            DateTime::parse_from_rfc3339(&s)
                .map(|dt| dt.with_timezone(&Utc))
                .unwrap_or_else(|_| Utc::now())
        };
        let rows = stmt
            .query_map(params![limit as i64], |r| {
                let last_mentioned: String = r.get(5)?;
                let last_explored: Option<String> = r.get(6)?;
                Ok(InterestRecord {
                    slug: r.get(0)?,
                    topic: r.get(1)?,
                    category: r.get(2)?,
                    salience: r.get(3)?,
                    mentions: r.get(4)?,
                    last_mentioned_at: parse_ts(last_mentioned),
                    last_explored_at: last_explored.map(parse_ts),
                })
            })
            .map_err(|e| e.to_string())?;
        let mut out = Vec::new();
        for item in rows {
            out.push(item.map_err(|e| e.to_string())?);
        }
        Ok(out)
    }

    pub fn mark_interest_explored(&self, slug: &str, now: DateTime<Utc>) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        // Gently decay salience after exploring so curiosity naturally rotates to fresh seeds
        conn.execute(
            "UPDATE interests
             SET last_explored_at = ?1, salience = MAX(0.20, salience * 0.72)
             WHERE slug = ?2",
            params![now.to_rfc3339(), slug],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn has_experience_title_or_url(&self, title: &str, url: Option<&str>) -> bool {
        let Ok(conn) = self.conn.lock() else {
            return false;
        };
        if let Some(u) = url {
            if !u.trim().is_empty() {
                let hit: i64 = conn
                    .query_row(
                        "SELECT COUNT(*) FROM agent_experiences WHERE url = ?1",
                        params![u.trim()],
                        |r| r.get(0),
                    )
                    .unwrap_or(0);
                if hit > 0 {
                    return true;
                }
            }
        }
        let hit: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM agent_experiences WHERE LOWER(title) = LOWER(?1)",
                params![title.trim()],
                |r| r.get(0),
            )
            .unwrap_or(0);
        hit > 0
    }

    pub fn insert_agent_experience(&self, exp: &AgentExperience) -> Result<i64, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        conn.execute(
            "INSERT INTO agent_experiences
             (created_at, topic_slug, source, mode, title, url, image_url, excerpt, reflection, shareability, shared_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
            params![
                exp.created_at.to_rfc3339(),
                exp.topic_slug,
                exp.source,
                exp.mode,
                exp.title,
                exp.url,
                exp.image_url,
                exp.excerpt,
                exp.reflection,
                exp.shareability.clamp(0.0, 1.0),
                exp.shared_at.map(|t| t.to_rfc3339()),
            ],
        )
        .map_err(|e| e.to_string())?;
        let id = conn.last_insert_rowid();
        let fts_text = format!("{} {} {}", exp.title, exp.topic_slug, exp.reflection);
        let _ = conn.execute(
            "INSERT INTO memory_fts (source_table, source_id, content) VALUES ('agent_experiences', ?1, ?2)",
            params![id, fts_text],
        );
        let (ew, val, tag) = Amygdala::score_emotion(&fts_text, None);
        let _ = conn.execute(
            "INSERT OR IGNORE INTO memory_traces
             (source_table, source_id, emotional_weight, valence, emotion_tag, retention_strength, recall_count, created_at, last_recalled_at)
             VALUES ('agent_experiences', ?1, ?2, ?3, ?4, 1.0, 0, ?5, ?5)",
            params![id, ew.max(0.45), val, tag, exp.created_at.to_rfc3339()],
        );
        Ok(id)
    }

    fn row_to_experience(r: &rusqlite::Row<'_>) -> rusqlite::Result<AgentExperience> {
        let parse_ts = |s: String| {
            DateTime::parse_from_rfc3339(&s)
                .map(|dt| dt.with_timezone(&Utc))
                .unwrap_or_else(|_| Utc::now())
        };
        let created_raw: String = r.get(1)?;
        let shared_raw: Option<String> = r.get(11)?;
        Ok(AgentExperience {
            id: Some(r.get(0)?),
            created_at: parse_ts(created_raw),
            topic_slug: r.get(2)?,
            source: r.get(3)?,
            mode: r.get(4)?,
            title: r.get(5)?,
            url: r.get(6)?,
            image_url: r.get(7)?,
            excerpt: r.get(8)?,
            reflection: r.get(9)?,
            shareability: r.get(10)?,
            shared_at: shared_raw.map(parse_ts),
        })
    }

    pub fn list_agent_experiences(&self, limit: usize) -> Result<Vec<AgentExperience>, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let mut stmt = conn
            .prepare(
                "SELECT id, created_at, topic_slug, source, mode, title, url, image_url, excerpt, reflection, shareability, shared_at
                 FROM agent_experiences
                 ORDER BY id DESC
                 LIMIT ?1",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(params![limit as i64], Self::row_to_experience)
            .map_err(|e| e.to_string())?;
        let mut out = Vec::new();
        for item in rows {
            out.push(item.map_err(|e| e.to_string())?);
        }
        Ok(out)
    }

    pub fn count_unshared_experiences(&self) -> usize {
        let Ok(conn) = self.conn.lock() else {
            return 0;
        };
        conn.query_row(
            "SELECT COUNT(*) FROM agent_experiences WHERE shared_at IS NULL",
            [],
            |r| r.get::<_, i64>(0),
        )
        .unwrap_or(0)
        .max(0) as usize
    }

    pub fn get_best_unshared_experience(
        &self,
        min_shareability: f64,
    ) -> Result<Option<AgentExperience>, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        conn.query_row(
            "SELECT id, created_at, topic_slug, source, mode, title, url, image_url, excerpt, reflection, shareability, shared_at
             FROM agent_experiences
             WHERE shared_at IS NULL AND shareability >= ?1
             ORDER BY shareability DESC, id DESC
             LIMIT 1",
            params![min_shareability],
            Self::row_to_experience,
        )
        .optional()
        .map_err(|e| e.to_string())
    }

    /// Pick an older artwork/essay experience to revisit with fresh eyes.
    pub fn get_oldest_revisitable_experience(&self) -> Result<Option<AgentExperience>, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        conn.query_row(
            "SELECT id, created_at, topic_slug, source, mode, title, url, image_url, excerpt, reflection, shareability, shared_at
             FROM agent_experiences
             WHERE mode != 'revisit'
             ORDER BY id ASC
             LIMIT 1",
            [],
            Self::row_to_experience,
        )
        .optional()
        .map_err(|e| e.to_string())
    }

    /// Zero-token lexical match for an unshared agent find relevant to the current conversation.
    pub fn find_relevant_unshared_experience(
        &self,
        query_text: &str,
    ) -> Result<Option<AgentExperience>, String> {
        let lower = query_text.to_ascii_lowercase();
        let q_words: Vec<&str> = lower
            .split(|c: char| !c.is_ascii_alphanumeric())
            .filter(|w| w.len() >= 4)
            .collect();
        if q_words.is_empty() {
            return Ok(None);
        }
        let unshared = self.list_agent_experiences(16)?;
        let mut best: Option<(usize, AgentExperience)> = None;
        for exp in unshared.into_iter().filter(|e| e.shared_at.is_none()) {
            let hay = format!(
                "{} {} {} {}",
                exp.topic_slug, exp.title, exp.excerpt, exp.reflection
            )
            .to_ascii_lowercase();
            let hits = q_words.iter().filter(|w| hay.contains(**w)).count();
            if hits >= 1 {
                if best.as_ref().map(|(h, _)| hits > *h).unwrap_or(true) {
                    best = Some((hits, exp));
                }
            }
        }
        Ok(best.map(|(_, e)| e))
    }

    pub fn mark_experience_shared(&self, id: i64) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        conn.execute(
            "UPDATE agent_experiences SET shared_at = ?1 WHERE id = ?2",
            params![Utc::now().to_rfc3339(), id],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn list_playlist_tracks(&self, limit: usize) -> Result<Vec<AgentPlaylistTrack>, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let mut stmt = conn
            .prepare(
                "SELECT id, track_id, title, artist, album, note, added_at, synced_to_ios
                 FROM agent_playlist
                 ORDER BY added_at DESC
                 LIMIT ?1",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(params![limit as i64], |r| {
                let ts_str: String = r.get(6)?;
                let added_at = DateTime::parse_from_rfc3339(&ts_str)
                    .map(|dt| dt.with_timezone(&Utc))
                    .unwrap_or_else(|_| Utc::now());
                let synced: i64 = r.get(7)?;
                Ok(AgentPlaylistTrack {
                    id: Some(r.get(0)?),
                    track_id: r.get(1)?,
                    title: r.get(2)?,
                    artist: r.get(3)?,
                    album: r.get(4)?,
                    note: r.get(5)?,
                    added_at,
                    synced_to_ios: synced != 0,
                })
            })
            .map_err(|e| e.to_string())?;
        let mut out = Vec::new();
        for row in rows.flatten() {
            out.push(row);
        }
        Ok(out)
    }

    pub fn upsert_playlist_track(
        &self,
        track_id: &str,
        title: &str,
        artist: &str,
        album: Option<&str>,
        note: Option<&str>,
    ) -> Result<AgentPlaylistTrack, String> {
        let now = Utc::now();
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        conn.execute(
            "INSERT INTO agent_playlist (track_id, title, artist, album, note, added_at, synced_to_ios)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, 0)
             ON CONFLICT(track_id) DO UPDATE SET
               title = excluded.title,
               artist = excluded.artist,
               album = COALESCE(excluded.album, agent_playlist.album),
               note = COALESCE(excluded.note, agent_playlist.note),
               added_at = excluded.added_at",
            params![track_id, title, artist, album, note, now.to_rfc3339()],
        )
        .map_err(|e| e.to_string())?;
        let id = conn.last_insert_rowid();
        Ok(AgentPlaylistTrack {
            id: Some(id),
            track_id: track_id.to_string(),
            title: title.to_string(),
            artist: artist.to_string(),
            album: album.map(|s| s.to_string()),
            note: note.map(|s| s.to_string()),
            added_at: now,
            synced_to_ios: false,
        })
    }

    pub fn remove_playlist_track_matching(&self, query: &str) -> Result<usize, String> {
        let needle = format!("%{}%", query.trim().to_ascii_lowercase());
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let changed = conn
            .execute(
                "DELETE FROM agent_playlist
                 WHERE lower(title) LIKE ?1 OR lower(artist) LIKE ?1 OR track_id = ?2",
                params![needle, query.trim()],
            )
            .map_err(|e| e.to_string())?;
        Ok(changed)
    }

    pub fn mark_playlist_tracks_synced(&self, track_ids: &[String]) -> Result<usize, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let mut total = 0usize;
        for tid in track_ids {
            let n = conn
                .execute(
                    "UPDATE agent_playlist SET synced_to_ios = 1 WHERE track_id = ?1",
                    params![tid],
                )
                .map_err(|e| e.to_string())?;
            total += n;
        }
        Ok(total)
    }

    pub fn get_earliest_memory_timestamp(&self) -> Option<DateTime<Utc>> {
        let conn = self.conn.lock().ok()?;
        let mut earliest: Option<DateTime<Utc>> = None;
        for sql in [
            "SELECT MIN(timestamp) FROM chat_messages",
            "SELECT MIN(timestamp) FROM episodic_events",
            "SELECT MIN(created_at) FROM agent_experiences",
        ] {
            let raw: Option<String> = conn.query_row(sql, [], |r| r.get(0)).ok().flatten();
            if let Some(ts_str) = raw {
                if let Ok(dt) = DateTime::parse_from_rfc3339(&ts_str) {
                    let utc = dt.with_timezone(&Utc);
                    if earliest.map(|e| utc < e).unwrap_or(true) {
                        earliest = Some(utc);
                    }
                }
            }
        }
        earliest
    }

    pub fn get_last_message_timestamp_by_role(&self, role: &str) -> Option<DateTime<Utc>> {
        let conn = self.conn.lock().ok()?;
        let raw: Option<String> = conn
            .query_row(
                "SELECT timestamp FROM chat_messages WHERE role = ?1 ORDER BY id DESC LIMIT 1",
                params![role],
                |r| r.get(0),
            )
            .ok();
        raw.and_then(|s| DateTime::parse_from_rfc3339(&s).ok())
            .map(|d| d.with_timezone(&Utc))
    }

    pub fn count_total_chat_messages(&self) -> u64 {
        let Ok(conn) = self.conn.lock() else {
            return 0;
        };
        conn.query_row("SELECT COUNT(*) FROM chat_messages", [], |r| r.get::<_, i64>(0))
            .ok()
            .unwrap_or(0)
            .max(0) as u64
    }

    pub fn get_latest_experience_timestamp(&self) -> Option<DateTime<Utc>> {
        let conn = self.conn.lock().ok()?;
        let raw: Option<String> = conn
            .query_row(
                "SELECT created_at FROM agent_experiences ORDER BY id DESC LIMIT 1",
                [],
                |r| r.get(0),
            )
            .ok();
        raw.and_then(|s| DateTime::parse_from_rfc3339(&s).ok())
            .map(|d| d.with_timezone(&Utc))
    }

    // =========================================================================
    // Amygdala Memory Traces (Salience, Forgetting, Reconsolidation)
    // =========================================================================

    pub fn get_memory_trace(&self, source_table: &str, source_id: i64) -> Option<MemoryTrace> {
        let conn = self.conn.lock().ok()?;
        conn.query_row(
            "SELECT source_table, source_id, emotional_weight, valence, emotion_tag,
                    retention_strength, recall_count, created_at, last_recalled_at, recalled_mood_drift
             FROM memory_traces
             WHERE source_table = ?1 AND source_id = ?2",
            params![source_table, source_id],
            Self::row_to_memory_trace,
        )
        .optional()
        .ok()
        .flatten()
    }

    pub fn upsert_memory_trace(&self, trace: &MemoryTrace) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        conn.execute(
            "INSERT INTO memory_traces
             (source_table, source_id, emotional_weight, valence, emotion_tag,
              retention_strength, recall_count, created_at, last_recalled_at, recalled_mood_drift)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
             ON CONFLICT(source_table, source_id) DO UPDATE SET
              emotional_weight = excluded.emotional_weight,
              valence = excluded.valence,
              emotion_tag = excluded.emotion_tag,
              retention_strength = excluded.retention_strength,
              recall_count = excluded.recall_count,
              last_recalled_at = excluded.last_recalled_at,
              recalled_mood_drift = excluded.recalled_mood_drift",
            params![
                trace.source_table,
                trace.source_id,
                trace.emotional_weight.clamp(0.0, 1.0),
                trace.valence.clamp(-1.0, 1.0),
                trace.emotion_tag,
                trace.retention_strength.clamp(0.0, 1.0),
                trace.recall_count as i64,
                trace.created_at.to_rfc3339(),
                trace.last_recalled_at.to_rfc3339(),
                trace.recalled_mood_drift,
            ],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn update_memory_trace_retention(
        &self,
        source_table: &str,
        source_id: i64,
        retention_strength: f64,
    ) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        conn.execute(
            "UPDATE memory_traces SET retention_strength = ?3 WHERE source_table = ?1 AND source_id = ?2",
            params![source_table, source_id, retention_strength.clamp(0.0, 1.0)],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    }

    /// One-time zero-token backfill for pre-existing databases so Mote's lived history
    /// immediately has emotional salience and real chronological age in `memory_traces`.
    pub fn backfill_memory_traces_if_empty(&self) -> usize {
        let Ok(conn) = self.conn.lock() else {
            return 0;
        };
        let existing: i64 = conn
            .query_row("SELECT COUNT(*) FROM memory_traces", [], |r| r.get(0))
            .unwrap_or(0);
        if existing > 0 {
            return 0;
        }
        let mut inserted = 0usize;

        // Backfill recent 300 chat messages
        if let Ok(mut stmt) = conn.prepare(
            "SELECT id, timestamp, content FROM chat_messages ORDER BY id DESC LIMIT 300",
        ) {
            if let Ok(rows) = stmt.query_map([], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                ))
            }) {
                let items: Vec<(i64, String, String)> = rows.flatten().collect();
                for (id, ts, content) in items {
                    let (ew, val, tag) = Amygdala::score_emotion(&content, None);
                    if conn
                        .execute(
                            "INSERT OR IGNORE INTO memory_traces
                             (source_table, source_id, emotional_weight, valence, emotion_tag, retention_strength, recall_count, created_at, last_recalled_at)
                             VALUES ('chat_messages', ?1, ?2, ?3, ?4, 1.0, 0, ?5, ?5)",
                            params![id, ew, val, tag, ts],
                        )
                        .is_ok()
                    {
                        inserted += 1;
                    }
                }
            }
        }

        // Backfill agent experiences
        if let Ok(mut stmt) = conn.prepare(
            "SELECT id, created_at, title, reflection FROM agent_experiences ORDER BY id DESC LIMIT 120",
        ) {
            if let Ok(rows) = stmt.query_map([], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                ))
            }) {
                let items: Vec<(i64, String, String, String)> = rows.flatten().collect();
                for (id, ts, title, refl) in items {
                    let combined = format!("{title} {refl}");
                    let (ew, val, tag) = Amygdala::score_emotion(&combined, None);
                    if conn
                        .execute(
                            "INSERT OR IGNORE INTO memory_traces
                             (source_table, source_id, emotional_weight, valence, emotion_tag, retention_strength, recall_count, created_at, last_recalled_at)
                             VALUES ('agent_experiences', ?1, ?2, ?3, ?4, 1.0, 0, ?5, ?5)",
                            params![id, ew.max(0.45), val, tag, ts],
                        )
                        .is_ok()
                    {
                        inserted += 1;
                    }
                }
            }
        }

        inserted
    }

    pub fn memory_vitality_counts(&self) -> Result<(usize, usize, usize, usize, f64, u64), String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        conn.query_row(
            "SELECT
                COUNT(*),
                COALESCE(SUM(CASE WHEN retention_strength >= 0.42 THEN 1 ELSE 0 END), 0),
                COALESCE(SUM(CASE WHEN retention_strength >= 0.14 AND retention_strength < 0.42 THEN 1 ELSE 0 END), 0),
                COALESCE(SUM(CASE WHEN retention_strength < 0.14 THEN 1 ELSE 0 END), 0),
                COALESCE(AVG(emotional_weight), 0.0),
                COALESCE(SUM(recall_count), 0)
             FROM memory_traces",
            [],
            |row| {
                Ok((
                    row.get::<_, i64>(0)?.max(0) as usize,
                    row.get::<_, i64>(1)?.max(0) as usize,
                    row.get::<_, i64>(2)?.max(0) as usize,
                    row.get::<_, i64>(3)?.max(0) as usize,
                    row.get::<_, f64>(4)?,
                    row.get::<_, i64>(5)?.max(0) as u64,
                ))
            },
        )
        .map_err(|e| e.to_string())
    }

    pub fn list_memory_traces(&self, limit: usize) -> Result<Vec<MemoryTrace>, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let mut stmt = conn
            .prepare(
                "SELECT source_table, source_id, emotional_weight, valence, emotion_tag,
                        retention_strength, recall_count, created_at, last_recalled_at, recalled_mood_drift
                 FROM memory_traces
                 ORDER BY last_recalled_at DESC
                 LIMIT ?1",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(params![limit as i64], Self::row_to_memory_trace)
            .map_err(|e| e.to_string())?;
        let mut out = Vec::new();
        for item in rows {
            out.push(item.map_err(|e| e.to_string())?);
        }
        Ok(out)
    }

    fn row_to_memory_trace(r: &rusqlite::Row<'_>) -> rusqlite::Result<MemoryTrace> {
        let parse_ts = |s: String| {
            DateTime::parse_from_rfc3339(&s)
                .map(|dt| dt.with_timezone(&Utc))
                .unwrap_or_else(|_| Utc::now())
        };
        let created_raw: String = r.get(7)?;
        let recalled_raw: String = r.get(8)?;
        Ok(MemoryTrace {
            source_table: r.get(0)?,
            source_id: r.get(1)?,
            emotional_weight: r.get(2)?,
            valence: r.get(3)?,
            emotion_tag: r.get(4)?,
            retention_strength: r.get(5)?,
            recall_count: r.get::<_, i64>(6)?.max(0) as u64,
            created_at: parse_ts(created_raw),
            last_recalled_at: parse_ts(recalled_raw),
            recalled_mood_drift: r.get(9)?,
        })
    }

    /// Sample older emotionally-charged or distant memories for the Default Mode Network
    /// to stitch across time into evolving obsessions or changed minds.
    /// Uses `rotation` so consecutive DMN wanders explore distinct slices instead of repeating the same 5 rows.
    pub fn sample_distant_memories_for_dmn(
        &self,
        limit: usize,
        rotation: u64,
    ) -> Vec<(String, String, DateTime<Utc>, String)> {
        let Ok(conn) = self.conn.lock() else {
            return Vec::new();
        };
        let mut out: Vec<(String, String, DateTime<Utc>, String)> = Vec::new();
        let exp_offset = ((rotation as usize) * 2) % 12;
        let chat_offset = ((rotation as usize) * 3) % 30;

        // 1. Pull rotating slices of emotionally-charged experiences & reflections
        if let Ok(mut stmt) = conn.prepare(
            "SELECT e.created_at, e.title, e.reflection, COALESCE(t.emotion_tag, 'curiosity')
             FROM agent_experiences e
             LEFT JOIN memory_traces t ON t.source_table = 'agent_experiences' AND t.source_id = e.id
             WHERE COALESCE(t.retention_strength, 0.7) >= 0.16
             ORDER BY COALESCE(t.emotional_weight, 0.5) DESC, e.id DESC
             LIMIT ?1 OFFSET ?2",
        ) {
            if let Ok(rows) = stmt.query_map(
                params![(limit / 2).max(2) as i64, exp_offset as i64],
                |r| {
                    let ts_s: String = r.get(0)?;
                    let title: String = r.get(1)?;
                    let refl: String = r.get(2)?;
                    let tag: String = r.get(3)?;
                    let ts = DateTime::parse_from_rfc3339(&ts_s)
                        .map(|d| d.with_timezone(&Utc))
                        .unwrap_or_else(|_| Utc::now());
                    Ok((format!("experience ({tag})"), format!("{title} — {refl}"), ts, tag))
                },
            ) {
                for r in rows.flatten() {
                    out.push(r);
                }
            }
        }

        // 2. Pull rotating slices of emotionally salient past chat turns
        if let Ok(mut stmt) = conn.prepare(
            "SELECT m.timestamp, m.role, m.content, COALESCE(t.emotion_tag, 'neutral')
             FROM chat_messages m
             LEFT JOIN memory_traces t ON t.source_table = 'chat_messages' AND t.source_id = m.id
             WHERE length(m.content) >= 24 AND COALESCE(t.retention_strength, 0.6) >= 0.16
             ORDER BY COALESCE(t.emotional_weight, 0.3) DESC, m.id DESC
             LIMIT ?1 OFFSET ?2",
        ) {
            if let Ok(rows) = stmt.query_map(
                params![limit.max(3) as i64, chat_offset as i64],
                |r| {
                    let ts_s: String = r.get(0)?;
                    let role: String = r.get(1)?;
                    let content: String = r.get(2)?;
                    let tag: String = r.get(3)?;
                    let ts = DateTime::parse_from_rfc3339(&ts_s)
                        .map(|d| d.with_timezone(&Utc))
                        .unwrap_or_else(|_| Utc::now());
                    let who = if role == "user" { "User" } else { "Agent" };
                    let snippet: String = content.chars().take(180).collect();
                    Ok((format!("chat/{who} ({tag})"), snippet, ts, tag))
                },
            ) {
                for r in rows.flatten() {
                    out.push(r);
                }
            }
        }

        // Fallback to offset 0 if rotation exceeded row count on small DBs
        if out.is_empty() && rotation > 0 {
            drop(conn);
            return self.sample_distant_memories_for_dmn(limit, 0);
        }

        out.truncate(limit);
        out
    }

    // =========================================================================
    // Default Mode Network (Evolving Stances, Mind-Changes & Long-Arc Obsessions)
    // =========================================================================

    pub fn list_dmn_threads(&self, limit: usize) -> Result<Vec<DmnThread>, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let mut stmt = conn
            .prepare(
                "SELECT slug, thesis, status, conviction, emotional_charge, revision_count,
                        stance_history_json, created_at, updated_at
                 FROM dmn_threads
                 ORDER BY CASE status WHEN 'active' THEN 0 WHEN 'evolved' THEN 1 ELSE 2 END,
                          conviction DESC, updated_at DESC
                 LIMIT ?1",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(params![limit as i64], |r| {
                let parse_ts = |s: String| {
                    DateTime::parse_from_rfc3339(&s)
                        .map(|dt| dt.with_timezone(&Utc))
                        .unwrap_or_else(|_| Utc::now())
                };
                let hist_raw: String = r.get(6)?;
                let stance_history: Vec<String> =
                    serde_json::from_str(&hist_raw).unwrap_or_default();
                let created_raw: String = r.get(7)?;
                let updated_raw: String = r.get(8)?;
                Ok(DmnThread {
                    slug: r.get(0)?,
                    thesis: r.get(1)?,
                    status: r.get(2)?,
                    conviction: r.get(3)?,
                    emotional_charge: r.get(4)?,
                    revision_count: r.get::<_, i64>(5)?.max(0) as u64,
                    stance_history,
                    created_at: parse_ts(created_raw),
                    updated_at: parse_ts(updated_raw),
                })
            })
            .map_err(|e| e.to_string())?;
        let mut out = Vec::new();
        for item in rows {
            out.push(item.map_err(|e| e.to_string())?);
        }
        Ok(out)
    }

    pub fn upsert_dmn_thread(&self, thread: &DmnThread) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let hist_json = serde_json::to_string(&thread.stance_history).unwrap_or_else(|_| "[]".to_string());
        conn.execute(
            "INSERT INTO dmn_threads
             (slug, thesis, status, conviction, emotional_charge, revision_count,
              stance_history_json, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
             ON CONFLICT(slug) DO UPDATE SET
              thesis = excluded.thesis,
              status = excluded.status,
              conviction = excluded.conviction,
              emotional_charge = excluded.emotional_charge,
              revision_count = excluded.revision_count,
              stance_history_json = excluded.stance_history_json,
              updated_at = excluded.updated_at",
            params![
                thread.slug,
                thread.thesis,
                thread.status,
                thread.conviction.clamp(0.0, 1.0),
                thread.emotional_charge.clamp(0.0, 1.0),
                thread.revision_count as i64,
                hist_json,
                thread.created_at.to_rfc3339(),
                thread.updated_at.to_rfc3339(),
            ],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    }

    // =========================================================================
    // Sensory-Context Associative Memory (Engrams & Prototypes)
    // =========================================================================

    pub fn insert_sensory_engram(&self, eng: &SensoryEngram) -> Result<i64, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let _ = conn.execute("ALTER TABLE sensory_engrams ADD COLUMN source_action TEXT", []);
        let _ = conn.execute("ALTER TABLE sensory_engrams ADD COLUMN source_state_json TEXT", []);
        let vec_json = serde_json::to_string(&eng.context_vec).unwrap_or_else(|_| "[]".to_string());
        let state_json = eng
            .source_state
            .as_ref()
            .and_then(|v| serde_json::to_string(v).ok());
        conn.execute(
            "INSERT INTO sensory_engrams (
                context_vec_json, summary, speaker_key, music_cue, time_cue, location_cue,
                valence, arousal, distinct_days_recalled, last_recalled_day, graduated, created_at,
                source_action, source_state_json
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)",
            params![
                vec_json,
                eng.summary,
                eng.speaker_key,
                eng.music_cue,
                eng.time_cue,
                eng.location_cue,
                eng.valence,
                eng.arousal,
                eng.distinct_days_recalled as i64,
                eng.last_recalled_day,
                if eng.graduated { 1i64 } else { 0i64 },
                eng.created_at.to_rfc3339(),
                eng.source_action,
                state_json,
            ],
        )
        .map_err(|e| e.to_string())?;
        Ok(conn.last_insert_rowid())
    }

    pub fn list_sensory_engrams(&self, limit: usize) -> Result<Vec<SensoryEngram>, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let _ = conn.execute("ALTER TABLE sensory_engrams ADD COLUMN source_action TEXT", []);
        let _ = conn.execute("ALTER TABLE sensory_engrams ADD COLUMN source_state_json TEXT", []);
        let mut stmt = conn
            .prepare(
                "SELECT id, context_vec_json, summary, speaker_key, music_cue, time_cue,
                        location_cue, valence, arousal, distinct_days_recalled,
                        last_recalled_day, graduated, created_at, source_action, source_state_json
                 FROM sensory_engrams
                 ORDER BY id DESC
                 LIMIT ?1",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(params![limit as i64], |r| {
                let vec_raw: String = r.get(1)?;
                let context_vec: Vec<f32> = serde_json::from_str(&vec_raw).unwrap_or_default();
                let ts_raw: String = r.get(12)?;
                let created_at = DateTime::parse_from_rfc3339(&ts_raw)
                    .map(|dt| dt.with_timezone(&Utc))
                    .unwrap_or_else(|_| Utc::now());
                let state_raw: Option<String> = r.get(14)?;
                let source_state = state_raw
                    .as_deref()
                    .and_then(|s| serde_json::from_str::<Vec<f64>>(s).ok());
                Ok(SensoryEngram {
                    id: Some(r.get(0)?),
                    context_vec,
                    summary: r.get(2)?,
                    speaker_key: r.get(3)?,
                    music_cue: r.get(4)?,
                    time_cue: r.get(5)?,
                    location_cue: r.get(6)?,
                    valence: r.get(7)?,
                    arousal: r.get(8)?,
                    distinct_days_recalled: r.get::<_, i64>(9)?.max(0) as u64,
                    last_recalled_day: r.get(10)?,
                    graduated: r.get::<_, i64>(11)? != 0,
                    created_at,
                    source_action: r.get(13)?,
                    source_state,
                })
            })
            .map_err(|e| e.to_string())?;
        let mut out = Vec::new();
        for item in rows {
            out.push(item.map_err(|e| e.to_string())?);
        }
        Ok(out)
    }

    pub fn update_sensory_engram_valence(&self, id: i64, valence: f64) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        conn.execute(
            "UPDATE sensory_engrams SET valence = ?2 WHERE id = ?1",
            params![id, valence.clamp(-1.0, 1.0)],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn update_sensory_engram_recall(
        &self,
        id: i64,
        distinct_days_recalled: u64,
        last_recalled_day: &str,
        graduated: bool,
    ) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        conn.execute(
            "UPDATE sensory_engrams
             SET distinct_days_recalled = ?2, last_recalled_day = ?3, graduated = ?4
             WHERE id = ?1",
            params![
                id,
                distinct_days_recalled as i64,
                last_recalled_day,
                if graduated { 1i64 } else { 0i64 },
            ],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn count_sensory_engrams(&self) -> (usize, usize) {
        let Ok(conn) = self.conn.lock() else {
            return (0, 0);
        };
        let total: i64 = conn
            .query_row("SELECT COUNT(*) FROM sensory_engrams", [], |r| r.get(0))
            .unwrap_or(0);
        let grad: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM sensory_engrams WHERE graduated != 0",
                [],
                |r| r.get(0),
            )
            .unwrap_or(0);
        (total.max(0) as usize, grad.max(0) as usize)
    }

    pub fn get_associative_prototype(&self, key: &str) -> Option<AssociativePrototype> {
        let conn = self.conn.lock().ok()?;
        conn.query_row(
            "SELECT key, kind, label, vector_json, familiarity_count, valence, arousal, trust, updated_at
             FROM associative_prototypes WHERE key = ?1 LIMIT 1",
            params![key],
            |r| {
                let vec_raw: String = r.get(3)?;
                let vector: Vec<f32> = serde_json::from_str(&vec_raw).unwrap_or_default();
                let ts_raw: String = r.get(8)?;
                let updated_at = DateTime::parse_from_rfc3339(&ts_raw)
                    .map(|dt| dt.with_timezone(&Utc))
                    .unwrap_or_else(|_| Utc::now());
                Ok(AssociativePrototype {
                    key: r.get(0)?,
                    kind: r.get(1)?,
                    label: r.get(2)?,
                    vector,
                    familiarity_count: r.get::<_, i64>(4)?.max(0) as u64,
                    valence: r.get(5)?,
                    arousal: r.get(6)?,
                    trust: r.get(7)?,
                    updated_at,
                })
            },
        )
        .optional()
        .ok()
        .flatten()
    }

    pub fn list_associative_prototypes(
        &self,
        kind: Option<&str>,
        limit: usize,
    ) -> Result<Vec<AssociativePrototype>, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let mut out = Vec::new();
        let map_row = |r: &rusqlite::Row<'_>| -> rusqlite::Result<AssociativePrototype> {
            let vec_raw: String = r.get(3)?;
            let vector: Vec<f32> = serde_json::from_str(&vec_raw).unwrap_or_default();
            let ts_raw: String = r.get(8)?;
            let updated_at = DateTime::parse_from_rfc3339(&ts_raw)
                .map(|dt| dt.with_timezone(&Utc))
                .unwrap_or_else(|_| Utc::now());
            Ok(AssociativePrototype {
                key: r.get(0)?,
                kind: r.get(1)?,
                label: r.get(2)?,
                vector,
                familiarity_count: r.get::<_, i64>(4)?.max(0) as u64,
                valence: r.get(5)?,
                arousal: r.get(6)?,
                trust: r.get(7)?,
                updated_at,
            })
        };
        if let Some(k) = kind {
            let mut stmt = conn
                .prepare(
                    "SELECT key, kind, label, vector_json, familiarity_count, valence, arousal, trust, updated_at
                     FROM associative_prototypes
                     WHERE kind = ?1
                     ORDER BY familiarity_count DESC, updated_at DESC
                     LIMIT ?2",
                )
                .map_err(|e| e.to_string())?;
            let rows = stmt
                .query_map(params![k, limit as i64], map_row)
                .map_err(|e| e.to_string())?;
            for item in rows {
                out.push(item.map_err(|e| e.to_string())?);
            }
        } else {
            let mut stmt = conn
                .prepare(
                    "SELECT key, kind, label, vector_json, familiarity_count, valence, arousal, trust, updated_at
                     FROM associative_prototypes
                     ORDER BY kind ASC, familiarity_count DESC, updated_at DESC
                     LIMIT ?1",
                )
                .map_err(|e| e.to_string())?;
            let rows = stmt
                .query_map(params![limit as i64], map_row)
                .map_err(|e| e.to_string())?;
            for item in rows {
                out.push(item.map_err(|e| e.to_string())?);
            }
        }
        Ok(out)
    }

    pub fn upsert_associative_prototype(&self, proto: &AssociativePrototype) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let vec_json = serde_json::to_string(&proto.vector).unwrap_or_else(|_| "[]".to_string());
        conn.execute(
            "INSERT INTO associative_prototypes (
                key, kind, label, vector_json, familiarity_count, valence, arousal, trust, updated_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
             ON CONFLICT(key) DO UPDATE SET
                kind = excluded.kind,
                label = excluded.label,
                vector_json = excluded.vector_json,
                familiarity_count = excluded.familiarity_count,
                valence = excluded.valence,
                arousal = excluded.arousal,
                trust = excluded.trust,
                updated_at = excluded.updated_at",
            params![
                proto.key,
                proto.kind,
                proto.label,
                vec_json,
                proto.familiarity_count as i64,
                proto.valence.clamp(-1.0, 1.0),
                proto.arousal.clamp(0.0, 1.0),
                proto.trust.clamp(0.05, 0.98),
                proto.updated_at.to_rfc3339(),
            ],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    }

    // =========================================================================
    // Private Internal Monologue & Impulses Stream
    // =========================================================================

    pub fn insert_monologue_entry(&self, entry: &MonologueEntry) -> Result<i64, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        conn.execute(
            "INSERT INTO inner_monologue (
                timestamp, kind, drive_context, content, impulse_action, acted_on
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                entry.timestamp.to_rfc3339(),
                entry.kind,
                entry.drive_context,
                entry.content,
                entry.impulse_action,
                if entry.acted_on { 1i64 } else { 0i64 },
            ],
        )
        .map_err(|e| e.to_string())?;
        Ok(conn.last_insert_rowid())
    }

    pub fn list_monologue_entries(&self, limit: usize) -> Result<Vec<MonologueEntry>, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let mut stmt = conn
            .prepare(
                "SELECT id, timestamp, kind, drive_context, content, impulse_action, acted_on
                 FROM inner_monologue
                 ORDER BY id DESC
                 LIMIT ?1",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(params![limit as i64], |r| {
                let ts_raw: String = r.get(1)?;
                let timestamp = DateTime::parse_from_rfc3339(&ts_raw)
                    .map(|dt| dt.with_timezone(&Utc))
                    .unwrap_or_else(|_| Utc::now());
                Ok(MonologueEntry {
                    id: Some(r.get(0)?),
                    timestamp,
                    kind: r.get(2)?,
                    drive_context: r.get(3)?,
                    content: r.get(4)?,
                    impulse_action: r.get(5)?,
                    acted_on: r.get::<_, i64>(6)? != 0,
                })
            })
            .map_err(|e| e.to_string())?;
        let mut out = Vec::new();
        for item in rows {
            out.push(item.map_err(|e| e.to_string())?);
        }
        Ok(out)
    }

    pub fn count_monologue_entries(&self) -> u64 {
        let Ok(conn) = self.conn.lock() else {
            return 0;
        };
        conn.query_row("SELECT COUNT(*) FROM inner_monologue", [], |r| r.get::<_, i64>(0))
            .unwrap_or(0)
            .max(0) as u64
    }

    /// Exports Mote's highest-engagement surviving conversational exchanges in clean ChatML JSONL
    /// format, ready to fold into a local MLX LoRA adapter (`mlx_lm.lora`) whenever desired.
    pub fn export_lora_jsonl(&self, agent_name: &str, limit: usize) -> Result<String, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let mut stmt = conn
            .prepare(
                "SELECT
                    (SELECT content FROM chat_messages u
                     WHERE u.role = 'user' AND u.id < a.id
                     ORDER BY u.id DESC LIMIT 1) AS user_text,
                    a.content,
                    a.mode,
                    a.engagement_score
                 FROM chat_messages a
                 WHERE a.role = 'assistant'
                   AND a.engagement_score >= 0.35
                   AND length(a.content) >= 14
                 ORDER BY a.id DESC
                 LIMIT ?1",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(params![limit as i64], |r| {
                Ok((
                    r.get::<_, Option<String>>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, Option<String>>(2)?,
                    r.get::<_, f64>(3)?,
                ))
            })
            .map_err(|e| e.to_string())?;

        let mut lines = Vec::new();
        for item in rows {
            let (user_opt, assistant_text, mode_opt, score) = item.map_err(|e| e.to_string())?;
            let Some(user_text) = user_opt else {
                continue;
            };
            if assistant_text.contains("Antigravity CLI is temporarily")
                || assistant_text.contains("*Aux skipped:")
            {
                continue;
            }
            let sys = format!(
                "You are {agent_name}, a warm, sharp, autonomous companion (vibe: {}, score: {:.2}).",
                mode_opt.as_deref().unwrap_or("Clear"),
                score
            );
            let record = serde_json::json!({
                "messages": [
                    { "role": "system", "content": sys },
                    { "role": "user", "content": user_text },
                    { "role": "assistant", "content": assistant_text }
                ]
            });
            if let Ok(line) = serde_json::to_string(&record) {
                lines.push(line);
            }
        }
        Ok(lines.join("\n"))
    }

    /// Compute Mote's real 24-hour **Screen Time** dashboard across all lived activity tables
    /// (`energy_ledger` wall-clock compute + `chat_messages`, `agent_experiences`, `inner_monologue`,
    /// Compute the agent's real wall-clock **Screen Time** dashboard for a requested range
    /// (`"today"`, `"24h"`, `"7d"`, or `"30d"`).
    ///
    /// Uses an exact sweep-line interval union per bucket so:
    /// 1. Overlapping / concurrent activity across tables NEVER double-counts wall-clock time.
    /// 2. No hour can ever exceed 60 minutes (or elapsed minutes so far in the current hour),
    ///    and no window can ever exceed its actual elapsed wall-clock span.
    /// 3. Category totals, bucket totals, and headline totals always reconcile exactly.
    pub fn compute_screen_time(
        &self,
        range_key: &str,
    ) -> Result<crate::schemas::ScreenTimeSnapshot, String> {
        use chrono::{DateTime, Duration, Local, TimeZone, Timelike, Utc};

        const CATALOG: &[(&str, &str, &str)] = &[
            ("bluesky", "Social & Stories", "#0085FF"),
            ("studio", "Creative Studio", "#38BDF8"),
            ("curiosity", "Curiosity & Web", "#A78BFA"),
            ("chat", "Chat & Voice", "#34D399"),
            ("music", "Music & Playlist", "#FA2D48"),
            ("inner_life", "Inner Life & DMN", "#F59E0B"),
            ("home", "Room & Autonomic", "#FB923C"),
        ];

        fn cat_index(id: &str) -> usize {
            CATALOG.iter().position(|(k, _, _)| *k == id).unwrap_or(5)
        }

        fn fmt_12h_short(hour: u32) -> String {
            match hour % 24 {
                0 => "12a".to_string(),
                1..=11 => format!("{}a", hour % 24),
                12 => "12p".to_string(),
                h => format!("{}p", h - 12),
            }
        }

        fn fmt_12h_full(hour: u32) -> String {
            match hour % 24 {
                0 => "12 AM".to_string(),
                1..=11 => format!("{} AM", hour % 24),
                12 => "12 PM".to_string(),
                h => format!("{} PM", h - 12),
            }
        }

        fn local_midnight(date: chrono::NaiveDate) -> DateTime<Utc> {
            let naive = date.and_hms_opt(0, 0, 0).unwrap();
            Local
                .from_local_datetime(&naive)
                .earliest()
                .or_else(|| Local.from_local_datetime(&naive).latest())
                .map(|dt| dt.with_timezone(&Utc))
                .unwrap_or_else(|| Utc.from_utc_datetime(&naive))
        }

        fn sweep_union(intervals: &[(f64, f64, usize)], start: f64, end: f64) -> (f64, [f64; 7]) {
            if end <= start {
                return (0.0, [0.0; 7]);
            }
            let mut events: Vec<(f64, i32, usize)> = Vec::new();
            for &(s, e, cat) in intervals {
                let cs = s.max(start);
                let ce = e.min(end);
                if ce > cs {
                    events.push((cs, 1, cat));
                    events.push((ce, -1, cat));
                }
            }
            if events.is_empty() {
                return (0.0, [0.0; 7]);
            }
            events.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));

            let mut active = [0i32; 7];
            let mut total_secs = 0.0_f64;
            let mut cat_secs = [0.0_f64; 7];
            let mut idx = 0usize;
            let mut prev_t = events[0].0;

            while idx < events.len() {
                let curr_t = events[idx].0;
                let dt = (curr_t - prev_t).max(0.0);
                if dt > 0.0 {
                    let active_cats = active.iter().filter(|&&c| c > 0).count();
                    if active_cats > 0 {
                        total_secs += dt;
                        let share = dt / (active_cats as f64);
                        for (ci, &cnt) in active.iter().enumerate() {
                            if cnt > 0 {
                                cat_secs[ci] += share;
                            }
                        }
                    }
                }
                while idx < events.len() && (events[idx].0 - curr_t).abs() < 1e-9 {
                    let (_, delta, ci) = events[idx];
                    active[ci] = (active[ci] + delta).max(0);
                    idx += 1;
                }
                prev_t = curr_t;
            }
            (total_secs, cat_secs)
        }

        let norm_range = match range_key.trim().to_ascii_lowercase().as_str() {
            "24h" | "last24h" | "last_24h" => "24h",
            "7d" | "week" | "last7d" | "last_7d" => "7d",
            "30d" | "month" | "last30d" | "last_30d" => "30d",
            _ => "today",
        };

        let now_utc = Utc::now();
        let now_local = now_utc.with_timezone(&Local);
        let today_date = now_local.date_naive();

        // Build exact chronological bucket definitions: (start_utc, end_utc, label, short_label, hour_hint, is_future)
        let (range_label, bucket_unit, window_hours, window_start, prev_start, prev_end, bucket_specs, axis_labels): (
            String,
            String,
            u32,
            DateTime<Utc>,
            DateTime<Utc>,
            DateTime<Utc>,
            Vec<(DateTime<Utc>, DateTime<Utc>, String, String, u32, bool)>,
            Vec<String>,
        ) = match norm_range {
            "24h" => {
                let w_start = now_utc - Duration::hours(24);
                let prev_s = w_start - Duration::hours(24);
                let prev_e = w_start;
                // Align 24 chronological hourly slots ending with the current local hour
                let cur_hour_local = now_local
                    .with_minute(0)
                    .and_then(|d| d.with_second(0))
                    .and_then(|d| d.with_nanosecond(0))
                    .unwrap_or(now_local);
                let cur_hour_utc = cur_hour_local.with_timezone(&Utc);
                let mut specs = Vec::with_capacity(24);
                for i in 0..24 {
                    let offset_h = 23 - (i as i64);
                    let b_start = (cur_hour_utc - Duration::hours(offset_h)).max(w_start);
                    let b_end = (cur_hour_utc - Duration::hours(offset_h - 1)).min(now_utc);
                    let local_h = b_start.with_timezone(&Local).hour();
                    let label = if i == 23 {
                        format!("{} (Now)", fmt_12h_full(local_h))
                    } else {
                        fmt_12h_full(local_h)
                    };
                    let short = if i == 23 {
                        "Now".to_string()
                    } else {
                        fmt_12h_short(local_h)
                    };
                    specs.push((b_start, b_end, label, short, local_h, false));
                }
                let axis = vec![
                    specs[0].3.clone(),
                    specs[6].3.clone(),
                    specs[12].3.clone(),
                    specs[18].3.clone(),
                    "Now".to_string(),
                ];
                (
                    "Last 24 hours".to_string(),
                    "hour".to_string(),
                    24,
                    w_start,
                    prev_s,
                    prev_e,
                    specs,
                    axis,
                )
            }
            "7d" => {
                let start_date = today_date - Duration::days(6);
                let w_start = local_midnight(start_date);
                let prev_s = local_midnight(start_date - Duration::days(7));
                let prev_e = w_start;
                let mut specs = Vec::with_capacity(7);
                let mut axis = Vec::with_capacity(7);
                for i in 0..7 {
                    let d = start_date + Duration::days(i);
                    let b_start = local_midnight(d);
                    let b_end = local_midnight(d + Duration::days(1)).min(now_utc);
                    let short = if d == today_date {
                        "Today".to_string()
                    } else {
                        d.format("%a").to_string()
                    };
                    let label = if d == today_date {
                        "Today".to_string()
                    } else {
                        d.format("%a, %b %-d").to_string()
                    };
                    axis.push(short.clone());
                    specs.push((b_start, b_end, label, short, i as u32, false));
                }
                (
                    "Last 7 days".to_string(),
                    "day".to_string(),
                    168,
                    w_start,
                    prev_s,
                    prev_e,
                    specs,
                    axis,
                )
            }
            "30d" => {
                let start_date = today_date - Duration::days(29);
                let w_start = local_midnight(start_date);
                let prev_s = local_midnight(start_date - Duration::days(30));
                let prev_e = w_start;
                let mut specs = Vec::with_capacity(30);
                for i in 0..30 {
                    let d = start_date + Duration::days(i);
                    let b_start = local_midnight(d);
                    let b_end = local_midnight(d + Duration::days(1)).min(now_utc);
                    let short = if d == today_date {
                        "Today".to_string()
                    } else {
                        d.format("%b %-d").to_string()
                    };
                    let label = if d == today_date {
                        "Today".to_string()
                    } else {
                        d.format("%a, %b %-d").to_string()
                    };
                    specs.push((b_start, b_end, label, short, i as u32, false));
                }
                let axis = vec![
                    specs[0].3.clone(),
                    specs[7].3.clone(),
                    specs[15].3.clone(),
                    specs[22].3.clone(),
                    "Today".to_string(),
                ];
                (
                    "Last 30 days".to_string(),
                    "day".to_string(),
                    720,
                    w_start,
                    prev_s,
                    prev_e,
                    specs,
                    axis,
                )
            }
            _ => {
                // "today": Local midnight to now, 24 hourly slots (future slots dimmed)
                let w_start = local_midnight(today_date);
                let elapsed_today = (now_utc - w_start).max(Duration::seconds(0));
                let yest_start = local_midnight(today_date - Duration::days(1));
                let prev_e = yest_start + elapsed_today;
                let mut specs = Vec::with_capacity(24);
                for h in 0..24u32 {
                    let b_start = w_start + Duration::hours(h as i64);
                    let b_end_full = w_start + Duration::hours((h + 1) as i64);
                    let is_future = b_start > now_utc;
                    let b_end = if is_future {
                        b_start
                    } else {
                        b_end_full.min(now_utc)
                    };
                    let local_h = b_start.with_timezone(&Local).hour();
                    specs.push((
                        b_start,
                        b_end,
                        fmt_12h_full(local_h),
                        fmt_12h_short(local_h),
                        local_h,
                        is_future,
                    ));
                }
                let axis = vec![
                    "12a".to_string(),
                    "6a".to_string(),
                    "12p".to_string(),
                    "6p".to_string(),
                    "11p".to_string(),
                ];
                (
                    "Today".to_string(),
                    "hour".to_string(),
                    24,
                    w_start,
                    yest_start,
                    prev_e,
                    specs,
                    axis,
                )
            }
        };

        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        // Fetch both current & comparison windows in a single pass (+10m padding for spans crossing boundary)
        let fetch_cutoff = (prev_start - Duration::minutes(10)).to_rfc3339();
        let win_start_f = window_start.timestamp_micros() as f64 / 1_000_000.0;
        let win_end_f = now_utc.timestamp_micros() as f64 / 1_000_000.0;
        let prev_start_f = prev_start.timestamp_micros() as f64 / 1_000_000.0;
        let prev_end_f = prev_end.timestamp_micros() as f64 / 1_000_000.0;

        let mut intervals: Vec<(f64, f64, usize)> = Vec::new();
        let mut cat_acts = [0u64; 7];
        let mut bucket_events = vec![0u64; bucket_specs.len()];
        let mut recent: Vec<(String, String, String)> = Vec::new();
        let mut earliest_in_window: Option<f64> = None;

        let bucket_bounds: Vec<(f64, f64)> = bucket_specs
            .iter()
            .map(|(s, e, _, _, _, _)| {
                (
                    s.timestamp_micros() as f64 / 1_000_000.0,
                    e.timestamp_micros() as f64 / 1_000_000.0,
                )
            })
            .collect();

        let mut record_event = |ts_str: &str, cat: &'static str, dur_secs: f64, count_action: bool, label: Option<String>| {
            let Ok(dt) = DateTime::parse_from_rfc3339(ts_str) else {
                return;
            };
            let end_s = dt.timestamp_micros() as f64 / 1_000_000.0;
            let start_s = end_s - dur_secs.max(0.5);
            let ci = cat_index(cat);

            if end_s >= prev_start_f && start_s <= win_end_f {
                intervals.push((start_s, end_s, ci));
            }
            // Only count actions and recent items inside the active selected window
            if end_s >= win_start_f && end_s <= win_end_f {
                earliest_in_window = Some(match earliest_in_window {
                    Some(prev) => prev.min(end_s),
                    None => end_s,
                });
                if count_action {
                    cat_acts[ci] += 1;
                    for (bi, &(bs, be)) in bucket_bounds.iter().enumerate() {
                        if end_s >= bs && end_s <= be {
                            bucket_events[bi] += 1;
                            break;
                        }
                    }
                }
                if let Some(lbl) = label {
                    recent.push((ts_str.to_string(), cat.to_string(), lbl));
                }
            }
        };

        // 1. Real wall-clock compute time from `energy_ledger` (measured duration_us)
        if let Ok(mut stmt) = conn.prepare(
            "SELECT timestamp, component, duration_us FROM energy_ledger WHERE timestamp >= ?1",
        ) {
            if let Ok(rows) = stmt.query_map([&fetch_cutoff], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, i64>(2)?,
                ))
            }) {
                for (ts, comp, dur_us) in rows.flatten() {
                    if dur_us <= 0 {
                        continue;
                    }
                    let cl = comp.to_ascii_lowercase();
                    if cl.contains("stayed_quiet")
                        || cl.contains("subcortical_tick")
                        || cl.contains("selective_memory")
                        || cl.contains("closure_gate")
                    {
                        continue;
                    }
                    let cat = if cl.contains("studio") || cl.contains("sandbox") || cl == "creative_chat" {
                        "studio"
                    } else if cl.contains("dmn")
                        || cl.contains("monologue")
                        || cl.contains("reframe")
                        || cl.contains("broca")
                        || cl.contains("inner_impulse")
                    {
                        "inner_life"
                    } else if cl.contains("forage") || cl.contains("curiosity") {
                        "curiosity"
                    } else if cl.contains("music") {
                        "music"
                    } else if cl.contains("bluesky") || cl.contains("bsky") || cl.contains("story") {
                        "bluesky"
                    } else if cl.contains("chat") || cl.contains("voice") || cl.contains("checkin") {
                        "chat"
                    } else {
                        continue;
                    };
                    let dur_secs = ((dur_us as f64) / 1_000_000.0).clamp(0.5, 600.0);
                    record_event(&ts, cat, dur_secs, true, None);
                }
            }
        }

        // 2. Chat messages (conversation & Bluesky posts dropped to chat)
        if let Ok(mut stmt) = conn.prepare(
            "SELECT timestamp, role, mode, content FROM chat_messages WHERE timestamp >= ?1",
        ) {
            if let Ok(rows) = stmt.query_map([&fetch_cutoff], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, Option<String>>(2)?,
                    r.get::<_, String>(3)?,
                ))
            }) {
                for (ts, role, mode, content) in rows.flatten() {
                    if role != "assistant" {
                        continue;
                    }
                    if mode.as_deref() == Some("Bluesky") || content.contains("[[bsky_post:") {
                        record_event(
                            &ts,
                            "bluesky",
                            25.0,
                            true,
                            Some("Posted or replied on Bluesky".to_string()),
                        );
                    } else {
                        // Merges cleanly with `user_chat` energy_ledger span when simultaneous
                        record_event(&ts, "chat", 18.0, false, None);
                    }
                }
            }
        }

        // 3. Curiosity & Art/Music Exploration
        if let Ok(mut stmt) = conn.prepare(
            "SELECT created_at, source, title FROM agent_experiences WHERE created_at >= ?1",
        ) {
            if let Ok(rows) = stmt.query_map([&fetch_cutoff], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                ))
            }) {
                for (ts, src, title) in rows.flatten() {
                    let sl = src.to_ascii_lowercase();
                    let cat = if sl.contains("music") || sl.contains("itunes") || sl.contains("bandcamp") {
                        "music"
                    } else {
                        "curiosity"
                    };
                    record_event(
                        &ts,
                        cat,
                        45.0,
                        true,
                        Some(format!("Explored: {}", title.chars().take(60).collect::<String>())),
                    );
                }
            }
        }

        // 4. Inner Monologue thoughts & impulses
        if let Ok(mut stmt) = conn.prepare(
            "SELECT timestamp, kind, content FROM inner_monologue WHERE timestamp >= ?1",
        ) {
            if let Ok(rows) = stmt.query_map([&fetch_cutoff], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                ))
            }) {
                for (ts, kind, content) in rows.flatten() {
                    let cat = if content.to_ascii_lowercase().contains("studio") {
                        "studio"
                    } else {
                        "inner_life"
                    };
                    let lbl = if kind == "impulse" {
                        Some(format!("Impulse: {}", content.chars().take(55).collect::<String>()))
                    } else {
                        None
                    };
                    record_event(&ts, cat, 12.0, true, lbl);
                }
            }
        }

        // 5. Playlist additions
        if let Ok(mut stmt) = conn.prepare(
            "SELECT added_at, title, artist FROM agent_playlist WHERE added_at >= ?1",
        ) {
            if let Ok(rows) = stmt.query_map([&fetch_cutoff], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                ))
            }) {
                for (ts, title, artist) in rows.flatten() {
                    record_event(
                        &ts,
                        "music",
                        25.0,
                        true,
                        Some(format!("Curated: {title} — {artist}")),
                    );
                }
            }
        }

        // 6. Bluesky incoming signals & music shifts
        if let Ok(mut stmt) = conn.prepare(
            "SELECT timestamp, event_type, payload_json FROM episodic_events WHERE timestamp >= ?1 AND event_type IN ('bluesky_signal', 'music_change')",
        ) {
            if let Ok(rows) = stmt.query_map([&fetch_cutoff], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                ))
            }) {
                for (ts, etype, payload) in rows.flatten() {
                    if etype == "bluesky_signal" {
                        let parsed = serde_json::from_str::<serde_json::Value>(&payload).ok();
                        let reason = parsed.as_ref().and_then(|v| v.get("reason")).and_then(|v| v.as_str()).unwrap_or("signal");
                        let author = parsed.as_ref().and_then(|v| v.get("author")).and_then(|v| v.as_str()).unwrap_or("someone");
                        record_event(
                            &ts,
                            "bluesky",
                            18.0,
                            true,
                            Some(format!("Bluesky {reason} @{author}")),
                        );
                    } else {
                        record_event(&ts, "music", 12.0, true, None);
                    }
                }
            }
        }

        // 7. Ephemeral Agent Stories
        if let Ok(mut stmt) = conn.prepare(
            "SELECT created_at, kind, caption FROM agent_stories WHERE created_at >= ?1",
        ) {
            if let Ok(rows) = stmt.query_map([&fetch_cutoff], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                ))
            }) {
                for (ts, _kind, caption) in rows.flatten() {
                    record_event(
                        &ts,
                        "bluesky",
                        25.0,
                        true,
                        Some(format!("Story: {}", caption.chars().take(55).collect::<String>())),
                    );
                }
            }
        }

        // 8. Smart Home & Autonomic actuators
        if let Ok(mut stmt) = conn.prepare(
            "SELECT timestamp, actuator, summary FROM actuator_actions WHERE timestamp >= ?1",
        ) {
            if let Ok(rows) = stmt.query_map([&fetch_cutoff], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                ))
            }) {
                for (ts, act, summary) in rows.flatten() {
                    let cat = if act.contains("music") {
                        "music"
                    } else if act.contains("push") {
                        "chat"
                    } else {
                        "home"
                    };
                    record_event(&ts, cat, 10.0, true, Some(summary.chars().take(60).collect()));
                }
            }
        }

        // Compute exact wall-clock union per bucket & accumulate reconciled category totals
        let mut total_cat_secs = [0.0_f64; 7];
        let mut total_wall_secs = 0.0_f64;
        let mut buckets: Vec<crate::schemas::ScreenTimeBucket> = Vec::with_capacity(bucket_specs.len());
        let mut hourly: Vec<crate::schemas::ScreenTimeHourBucket> = Vec::with_capacity(bucket_specs.len());

        for (bi, (b_start, b_end, label, short_label, hour_hint, is_future)) in
            bucket_specs.iter().enumerate()
        {
            let bs = b_start.timestamp_micros() as f64 / 1_000_000.0;
            let be = b_end.timestamp_micros() as f64 / 1_000_000.0;
            let capacity_minutes = if bucket_unit == "hour" { 60.0 } else { 1440.0 };

            let (b_secs, b_cat_secs) = if *is_future || be <= bs {
                (0.0, [0.0; 7])
            } else {
                sweep_union(&intervals, bs, be)
            };

            total_wall_secs += b_secs;
            for ci in 0..7 {
                total_cat_secs[ci] += b_cat_secs[ci];
            }

            let mut slices: Vec<crate::schemas::ScreenTimeBucketSlice> = (0..7)
                .filter_map(|ci| {
                    let mins = b_cat_secs[ci] / 60.0;
                    if mins > 0.01 {
                        Some(crate::schemas::ScreenTimeBucketSlice {
                            category: CATALOG[ci].0.to_string(),
                            minutes: (mins * 100.0).round() / 100.0,
                            color: CATALOG[ci].2.to_string(),
                        })
                    } else {
                        None
                    }
                })
                .collect();
            slices.sort_by(|a, b| b.minutes.partial_cmp(&a.minutes).unwrap_or(std::cmp::Ordering::Equal));

            let top_cat = slices
                .first()
                .map(|s| s.category.clone())
                .unwrap_or_else(|| "idle".to_string());
            let b_mins = ((b_secs / 60.0) * 10.0).round() / 10.0;

            buckets.push(crate::schemas::ScreenTimeBucket {
                index: bi as u32,
                label: label.clone(),
                short_label: short_label.clone(),
                minutes: b_mins,
                capacity_minutes,
                events: bucket_events[bi],
                top_category: top_cat.clone(),
                is_future: *is_future,
                slices,
            });
            hourly.push(crate::schemas::ScreenTimeHourBucket {
                hour: *hour_hint,
                minutes: b_mins,
                events: bucket_events[bi],
                top_category: top_cat,
            });
        }

        // Previous period comparison (same exact sweep-line math!)
        let (prev_secs, _) = sweep_union(&intervals, prev_start_f, prev_end_f);
        let prev_mins = (prev_secs / 60.0 * 10.0).round() / 10.0;
        let total_mins = (total_wall_secs / 60.0 * 10.0).round() / 10.0;
        let (previous_period_minutes, delta_pct) = if prev_mins >= 1.0 {
            let pct = ((total_mins - prev_mins) / prev_mins) * 100.0;
            (Some(prev_mins), Some(pct.round()))
        } else {
            (None, None)
        };

        let daily_average_minutes = if bucket_unit == "day" {
            let max_days = bucket_specs.len() as f64;
            let active_span_days = earliest_in_window
                .map(|first_s| ((win_end_f - first_s) / 86_400.0).ceil().clamp(1.0, max_days))
                .unwrap_or(1.0);
            ((total_wall_secs / 60.0 / active_span_days) * 10.0).round() / 10.0
        } else {
            total_mins
        };

        let total_acts: u64 = cat_acts.iter().sum();

        let mut categories: Vec<crate::schemas::ScreenTimeCategory> = CATALOG
            .iter()
            .enumerate()
            .map(|(ci, &(id, label, color))| {
                let m = total_cat_secs[ci] / 60.0;
                let a = cat_acts[ci];
                let share = if total_wall_secs > 0.5 {
                    (total_cat_secs[ci] / total_wall_secs) * 100.0
                } else {
                    0.0
                };
                crate::schemas::ScreenTimeCategory {
                    id: id.to_string(),
                    label: label.to_string(),
                    minutes: (m * 10.0).round() / 10.0,
                    actions: a,
                    share_pct: (share * 10.0).round() / 10.0,
                    color: color.to_string(),
                }
            })
            .filter(|c| c.actions > 0 || c.minutes > 0.0)
            .collect();
        categories.sort_by(|a, b| b.minutes.partial_cmp(&a.minutes).unwrap_or(std::cmp::Ordering::Equal));

        let top_category = categories
            .first()
            .map(|c| c.label.clone())
            .unwrap_or_else(|| "Quiet".to_string());

        recent.sort_by(|a, b| b.0.cmp(&a.0));
        let recent_activity = recent
            .into_iter()
            .take(15)
            .map(|(timestamp, category, label)| crate::schemas::ScreenTimeRecentItem {
                timestamp,
                category,
                label,
            })
            .collect();

        Ok(crate::schemas::ScreenTimeSnapshot {
            range: norm_range.to_string(),
            range_label,
            bucket_unit,
            window_hours,
            total_active_minutes: total_mins,
            daily_average_minutes,
            previous_period_minutes,
            delta_pct,
            total_actions: total_acts,
            top_category,
            axis_labels,
            categories,
            buckets,
            hourly,
            recent_activity,
        })
    }

    // -------------------------------------------------------------------------
    // Ephemeral Agent Stories (24h Instagram/Snapchat-style ambient expression)
    // -------------------------------------------------------------------------

    #[allow(clippy::too_many_arguments)]
    pub fn insert_story(
        &self,
        kind: &str,
        caption: &str,
        title: Option<&str>,
        source: Option<&str>,
        url: Option<&str>,
        media_path: Option<&str>,
        mood_color: Option<&str>,
        now_utc: DateTime<Utc>,
    ) -> Result<crate::schemas::AgentStory, String> {
        let expires_at = now_utc + chrono::Duration::hours(24);
        let clean_caption: String = caption.trim().chars().take(420).collect();
        let conn = self.conn.lock().map_err(|e| format!("db lock: {e}"))?;
        conn.execute(
            "INSERT INTO agent_stories (created_at, expires_at, kind, caption, title, source, url, media_path, mood_color)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![
                now_utc.to_rfc3339(),
                expires_at.to_rfc3339(),
                kind,
                clean_caption,
                title,
                source,
                url,
                media_path,
                mood_color,
            ],
        )
        .map_err(|e| format!("insert_story failed: {e}"))?;
        let id = conn.last_insert_rowid();
        Ok(crate::schemas::AgentStory {
            id,
            created_at: now_utc,
            expires_at,
            kind: kind.to_string(),
            caption: clean_caption,
            title: title.map(str::to_string),
            source: source.map(str::to_string),
            url: url.map(str::to_string),
            media_path: media_path.map(str::to_string),
            mood_color: mood_color.map(str::to_string),
            viewed_at: None,
            reaction: None,
            replied: false,
        })
    }

    fn map_story_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<crate::schemas::AgentStory> {
        let created_s: String = r.get(1)?;
        let expires_s: String = r.get(2)?;
        let viewed_s: Option<String> = r.get(10)?;
        let created_at = DateTime::parse_from_rfc3339(&created_s)
            .map(|d| d.with_timezone(&Utc))
            .unwrap_or_else(|_| Utc::now());
        let expires_at = DateTime::parse_from_rfc3339(&expires_s)
            .map(|d| d.with_timezone(&Utc))
            .unwrap_or_else(|_| created_at + chrono::Duration::hours(24));
        let viewed_at = viewed_s
            .and_then(|s| DateTime::parse_from_rfc3339(&s).ok())
            .map(|d| d.with_timezone(&Utc));
        let replied_i: i64 = r.get(12)?;
        Ok(crate::schemas::AgentStory {
            id: r.get(0)?,
            created_at,
            expires_at,
            kind: r.get(3)?,
            caption: r.get(4)?,
            title: r.get(5)?,
            source: r.get(6)?,
            url: r.get(7)?,
            media_path: r.get(8)?,
            mood_color: r.get(9)?,
            viewed_at,
            reaction: r.get(11)?,
            replied: replied_i != 0,
        })
    }

    pub fn get_story(&self, id: i64) -> Result<Option<crate::schemas::AgentStory>, String> {
        let conn = self.conn.lock().map_err(|e| format!("db lock: {e}"))?;
        let mut stmt = conn
            .prepare(
                "SELECT id, created_at, expires_at, kind, caption, title, source, url, media_path, mood_color, viewed_at, reaction, replied
                 FROM agent_stories WHERE id = ?1",
            )
            .map_err(|e| format!("prepare get_story: {e}"))?;
        let mut rows = stmt
            .query_map(params![id], Self::map_story_row)
            .map_err(|e| format!("query get_story: {e}"))?;
        Ok(rows.next().transpose().map_err(|e| format!("row: {e}"))?)
    }

    pub fn list_active_stories(&self, now_utc: DateTime<Utc>) -> Vec<crate::schemas::AgentStory> {
        let Ok(conn) = self.conn.lock() else {
            return Vec::new();
        };
        let Ok(mut stmt) = conn.prepare(
            "SELECT id, created_at, expires_at, kind, caption, title, source, url, media_path, mood_color, viewed_at, reaction, replied
             FROM agent_stories
             WHERE expires_at > ?1
             ORDER BY created_at ASC, id ASC
             LIMIT 24",
        ) else {
            return Vec::new();
        };
        let Ok(rows) = stmt.query_map(params![now_utc.to_rfc3339()], Self::map_story_row) else {
            return Vec::new();
        };
        rows.filter_map(|r| r.ok()).collect()
    }

    pub fn mark_story_viewed(
        &self,
        id: i64,
        now_utc: DateTime<Utc>,
    ) -> Result<(bool, Option<crate::schemas::AgentStory>), String> {
        let conn = self.conn.lock().map_err(|e| format!("db lock: {e}"))?;
        let changed = conn
            .execute(
                "UPDATE agent_stories SET viewed_at = ?1 WHERE id = ?2 AND viewed_at IS NULL",
                params![now_utc.to_rfc3339(), id],
            )
            .map_err(|e| format!("mark_story_viewed: {e}"))?;
        drop(conn);
        let story = self.get_story(id)?;
        Ok((changed > 0, story))
    }

    pub fn set_story_reaction(
        &self,
        id: i64,
        reaction: &str,
        now_utc: DateTime<Utc>,
    ) -> Result<Option<crate::schemas::AgentStory>, String> {
        let clean: String = reaction.trim().chars().take(16).collect();
        let conn = self.conn.lock().map_err(|e| format!("db lock: {e}"))?;
        conn.execute(
            "UPDATE agent_stories
             SET reaction = ?1, viewed_at = COALESCE(viewed_at, ?2)
             WHERE id = ?3",
            params![clean, now_utc.to_rfc3339(), id],
        )
        .map_err(|e| format!("set_story_reaction: {e}"))?;
        drop(conn);
        self.get_story(id)
    }

    pub fn mark_story_replied(
        &self,
        id: i64,
        now_utc: DateTime<Utc>,
    ) -> Result<Option<crate::schemas::AgentStory>, String> {
        let conn = self.conn.lock().map_err(|e| format!("db lock: {e}"))?;
        conn.execute(
            "UPDATE agent_stories
             SET replied = 1, viewed_at = COALESCE(viewed_at, ?1)
             WHERE id = ?2",
            params![now_utc.to_rfc3339(), id],
        )
        .map_err(|e| format!("mark_story_replied: {e}"))?;
        drop(conn);
        self.get_story(id)
    }

    pub fn stories_snapshot(&self, now_utc: DateTime<Utc>) -> crate::schemas::StoriesSnapshot {
        let active_stories = self.list_active_stories(now_utc);
        let unseen_count = active_stories
            .iter()
            .filter(|s| s.viewed_at.is_none())
            .count();
        let total_posted: u64 = self
            .conn
            .lock()
            .ok()
            .and_then(|c| {
                c.query_row("SELECT COUNT(*) FROM agent_stories", [], |r| {
                    r.get::<_, i64>(0)
                })
                .ok()
            })
            .unwrap_or(0)
            .max(0) as u64;
        crate::schemas::StoriesSnapshot {
            active_stories,
            unseen_count,
            total_posted,
        }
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
}
