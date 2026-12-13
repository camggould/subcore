use super::*;

impl EpisodicDb {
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
        self.insert_chat_message_with_reply(role, content, mode, proactive, None)
    }

    pub fn insert_chat_message_with_reply(
        &self,
        role: &str,
        content: &str,
        mode: Option<&str>,
        proactive: bool,
        reply_to_id: Option<i64>,
    ) -> Result<ChatMessage, String> {
        let now = Utc::now();
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let reply_preview: Option<crate::schemas::ReplyPreview> = reply_to_id.and_then(|rid| {
            conn.query_row(
                "SELECT id, role, content FROM chat_messages WHERE id = ?1",
                params![rid],
                |row| {
                    let id: i64 = row.get(0)?;
                    let r: String = row.get(1)?;
                    let c: String = row.get(2)?;
                    Ok((id, r, c))
                },
            )
            .ok()
            .map(|(id, r, c)| {
                let cleaned = c
                    .replace('\n', " ")
                    .trim()
                    .chars()
                    .take(110)
                    .collect::<String>();
                crate::schemas::ReplyPreview {
                    id,
                    sender: r,
                    snippet: if cleaned.is_empty() {
                        "Image".to_string()
                    } else {
                        cleaned
                    },
                }
            })
        });
        let reply_preview_json = reply_preview
            .as_ref()
            .and_then(|p| serde_json::to_string(p).ok());
        conn.execute(
            "INSERT INTO chat_messages (timestamp, role, content, mode, proactive, reply_to_id, reply_preview_json, reactions_json)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, '[]')",
            params![
                now.to_rfc3339(),
                role,
                content,
                mode,
                if proactive { 1i64 } else { 0i64 },
                reply_to_id,
                reply_preview_json,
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
            reply_to_id,
            reply_preview,
            reactions: Vec::new(),
        })
    }

    pub fn get_chat_message_by_id(&self, msg_id: i64) -> Result<Option<ChatMessage>, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        conn.query_row(
            "SELECT id, timestamp, role, content, mode, proactive, reply_to_id, reply_preview_json, reactions_json
             FROM chat_messages WHERE id = ?1",
            params![msg_id],
            Self::map_chat_row,
        )
        .optional()
        .map_err(|e| e.to_string())
    }

    pub fn toggle_chat_message_reaction(
        &self,
        msg_id: i64,
        emoji: &str,
        actor: &str,
    ) -> Result<Vec<crate::schemas::MessageReaction>, String> {
        let clean_emoji = emoji.trim();
        if clean_emoji.is_empty() || clean_emoji.chars().count() > 8 {
            return Err("Invalid reaction emoji.".to_string());
        }
        let clean_actor = actor.trim();
        if clean_actor.is_empty() {
            return Err("Invalid reaction actor.".to_string());
        }
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let raw_opt: Option<String> = conn
            .query_row(
                "SELECT reactions_json FROM chat_messages WHERE id = ?1",
                params![msg_id],
                |row| row.get(0),
            )
            .optional()
            .map_err(|e| e.to_string())?;
        let Some(raw) = raw_opt else {
            return Err(format!("Chat message #{msg_id} not found."));
        };
        let mut reactions: Vec<crate::schemas::MessageReaction> =
            serde_json::from_str(&raw).unwrap_or_default();
        if let Some(pos) = reactions.iter().position(|r| r.emoji == clean_emoji) {
            if let Some(apos) = reactions[pos].by.iter().position(|a| a == clean_actor) {
                reactions[pos].by.remove(apos);
                if reactions[pos].by.is_empty() {
                    reactions.remove(pos);
                }
            } else {
                reactions[pos].by.push(clean_actor.to_string());
            }
        } else {
            reactions.push(crate::schemas::MessageReaction {
                emoji: clean_emoji.to_string(),
                by: vec![clean_actor.to_string()],
            });
        }
        let next_json = serde_json::to_string(&reactions).map_err(|e| e.to_string())?;
        conn.execute(
            "UPDATE chat_messages SET reactions_json = ?1 WHERE id = ?2",
            params![next_json, msg_id],
        )
        .map_err(|e| e.to_string())?;
        Ok(reactions)
    }

    fn map_chat_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<ChatMessage> {
        let ts_str: String = row.get(1)?;
        let ts = DateTime::parse_from_rfc3339(&ts_str)
            .map(|dt| dt.with_timezone(&Utc))
            .unwrap_or_else(|_| Utc::now());
        let proactive: i64 = row.get(5)?;
        let reply_to_id: Option<i64> = row.get(6).ok().flatten();
        let reply_preview_json: Option<String> = row.get(7).ok().flatten();
        let reactions_json: Option<String> = row.get(8).ok().flatten();
        let reply_preview = reply_preview_json
            .as_deref()
            .and_then(|s| serde_json::from_str(s).ok());
        let reactions = reactions_json
            .as_deref()
            .and_then(|s| serde_json::from_str(s).ok())
            .unwrap_or_default();
        Ok(ChatMessage {
            id: Some(row.get(0)?),
            timestamp: ts,
            role: row.get(2)?,
            content: row.get(3)?,
            mode: row.get(4)?,
            proactive: proactive != 0,
            reply_to_id,
            reply_preview,
            reactions,
        })
    }

    pub fn get_recent_messages(&self, limit: usize) -> Result<Vec<ChatMessage>, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let mut stmt = conn
            .prepare(
                "SELECT id, timestamp, role, content, mode, proactive, reply_to_id, reply_preview_json, reactions_json
                 FROM chat_messages ORDER BY id DESC LIMIT ?1",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(params![limit as i64], Self::map_chat_row)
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
                "SELECT id, timestamp, role, content, mode, proactive, reply_to_id, reply_preview_json, reactions_json
                 FROM chat_messages WHERE id > ?1 ORDER BY id ASC LIMIT ?2",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(params![after_id, limit as i64], Self::map_chat_row)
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
        if let Some(bid) = before_id {
            let mut stmt = conn
                .prepare(
                    "SELECT id, timestamp, role, content, mode, proactive, reply_to_id, reply_preview_json, reactions_json
                     FROM chat_messages WHERE id < ?1 ORDER BY id DESC LIMIT ?2",
                )
                .map_err(|e| e.to_string())?;
            let rows = stmt
                .query_map(params![bid, fetch_n as i64], Self::map_chat_row)
                .map_err(|e| e.to_string())?;
            for item in rows {
                out.push(item.map_err(|e| e.to_string())?);
            }
        } else {
            let mut stmt = conn
                .prepare(
                    "SELECT id, timestamp, role, content, mode, proactive, reply_to_id, reply_preview_json, reactions_json
                     FROM chat_messages ORDER BY id DESC LIMIT ?1",
                )
                .map_err(|e| e.to_string())?;
            let rows = stmt
                .query_map(params![fetch_n as i64], Self::map_chat_row)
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
    /// (72h half-life) so the companion's voice keeps evolving instead of freezing on all-time winners.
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
            if content.contains("*Aux skipped:")
                || content.contains("Antigravity CLI is temporarily")
                || content.contains("Reasoning backend is temporarily unavailable")
            {
                continue;
            }
            let age_hours = DateTime::parse_from_rfc3339(&ts_raw)
                .map(|dt| ((now - dt.with_timezone(&Utc)).num_seconds().max(0) as f64) / 3600.0)
                .unwrap_or(24.0);
            // Smooth 72-hour half-life so recent chemistry continuously rotates the agent's voice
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

}
