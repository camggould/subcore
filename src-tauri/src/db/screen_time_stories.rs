use super::*;

impl EpisodicDb {
    /// Compute the agent's real 24-hour **Screen Time** dashboard across all lived activity tables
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
                    let cat = if sl.contains("music")
                        || sl.contains("itunes")
                        || sl.contains("bandcamp")
                        || sl.starts_with("nts_")
                        || sl.starts_with("kexp_")
                        || matches!(
                            sl.as_str(),
                            "aquarium_drunkard"
                                | "the_quietus"
                                | "a_closer_listen"
                                | "foxy_digitalis"
                                | "post_trash"
                        )
                    {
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

    fn get_story(&self, id: i64) -> Result<Option<crate::schemas::AgentStory>, String> {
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
