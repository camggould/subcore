use super::*;

impl EpisodicDb {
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

}
