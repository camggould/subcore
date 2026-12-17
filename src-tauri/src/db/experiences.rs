use super::*;

impl EpisodicDb {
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
        let is_url = lower_t.starts_with("http://") || lower_t.starts_with("https://");
        let max_len = if is_url { 240 } else { 96 };
        let looks_like_harness_junk = clean_topic.chars().count() > max_len
            || crate::core::curiosity::CuriosityEngine::is_internal_tag(clean_topic)
            || crate::core::curiosity::CuriosityEngine::is_internal_tag(clean_slug)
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

    pub fn delete_interest(&self, slug: &str) -> Result<bool, String> {
        let clean = slug.trim();
        if clean.is_empty() {
            return Ok(false);
        }
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let n = conn
            .execute("DELETE FROM interests WHERE slug = ?1 OR LOWER(topic) = LOWER(?1)", params![clean])
            .map_err(|e| e.to_string())?;
        Ok(n > 0)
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

    pub fn delete_agent_experiences(&self, ids: &[i64]) -> Result<usize, String> {
        if ids.is_empty() {
            return Ok(0);
        }
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let mut deleted = 0usize;
        for &id in ids {
            let n = conn
                .execute("DELETE FROM agent_experiences WHERE id = ?1", params![id])
                .map_err(|e| e.to_string())?;
            deleted += n;
        }
        Ok(deleted)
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

    /// Return recent user-authored chat timestamps (most recent first) for zero-token rhythm learning.
    pub fn get_user_interaction_timestamps(&self, limit: usize) -> Result<Vec<DateTime<Utc>>, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let mut stmt = conn
            .prepare("SELECT timestamp FROM chat_messages WHERE role = 'user' ORDER BY id DESC LIMIT ?1")
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(params![limit.max(1) as i64], |r| r.get::<_, String>(0))
            .map_err(|e| e.to_string())?;
        let mut out = Vec::new();
        for ts in rows.flatten() {
            if let Ok(dt) = DateTime::parse_from_rfc3339(&ts) {
                out.push(dt.with_timezone(&Utc));
            }
        }
        Ok(out)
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

    /// One-time zero-token backfill for pre-existing databases so the agent's lived history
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

}
