use std::fs;
use std::path::Path;
use std::sync::Mutex;

use chrono::{DateTime, Utc};
use rusqlite::{params, Connection, OptionalExtension};

use crate::schemas::{
    ActuatorActionLog, ChatMessage, EpisodicEvent, IosSignalPayload, ScheduledCheckin, StateVector,
    TelemetryTick,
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
        Ok(ChatMessage {
            id: Some(conn.last_insert_rowid()),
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
        Ok(conn.last_insert_rowid())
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
        saved.id = Some(conn.last_insert_rowid());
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
}
