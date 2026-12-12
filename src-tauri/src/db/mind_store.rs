use super::*;

impl EpisodicDb {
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

}
