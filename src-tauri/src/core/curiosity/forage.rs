use super::*;

impl CuriosityEngine {
    /// Mode 3 (`revisit`): come back to an older saved artwork or essay to see if it still hits.
    async fn revisit_older_experience(
        &mut self,
        db: &EpisodicDb,
        settings: &Settings,
    ) -> Result<AgentExperience, String> {
        let older = db
            .get_oldest_revisitable_experience()?
            .ok_or_else(|| "No previous experience available to revisit yet".to_string())?;
        let now_utc = Utc::now();
        let _ = Self::compact_inner_notebook(&settings.inner_notebook_path);
        let _ = Self::sweep_stale_experiences(db, settings);

        let reflection = if !settings.mock_hardware {
            let prompt = format!(
                "You're coming back to something you saved earlier to see if it still hits on a second look:\n\
                 Title: {}\n\
                 Source: {}\n\
                 Excerpt: {}\n\
                 Your FIRST take back then: {}\n\n\
                 In 1-2 candid sentences, how does it land now? Did your original take age well, feel pretentious, \
                 or reveal a detail you missed the first time? No generic assistant voice.",
                older.title, older.source, older.excerpt, older.reflection
            );
            let fm_start = Instant::now();
            match SmallModel::generate(
                settings,
                &prompt,
                "You are Subcore revisiting an older artwork or essay with fresh, honest eyes.",
                16,
            )
            .await
            {
                Ok((text, _)) if !text.trim().is_empty() => {
                    EnergyMeter::record_apple_fm_call(
                        db,
                        settings,
                        "curiosity_revisit_apple_fm",
                        fm_start.elapsed().as_micros() as u64,
                        prompt.len(),
                        text.len(),
                    );
                    text.trim().chars().take(320).collect()
                }
                _ => format!(
                    "Came back to \"{}\" — still holds up, though my first read was a little over-eager.",
                    older.title
                ),
            }
        } else {
            format!(
                "Came back to \"{}\" with fresh eyes — the framing hits quieter the second time around.",
                older.title
            )
        };

        let mut exp = AgentExperience {
            id: None,
            created_at: now_utc,
            topic_slug: older.topic_slug.clone(),
            source: older.source.clone(),
            mode: "revisit".to_string(),
            title: format!("Revisit: {}", older.title).chars().take(120).collect(),
            url: older.url.clone(),
            image_url: older.image_url.clone(),
            excerpt: older.excerpt.clone(),
            reflection: reflection.clone(),
            shareability: 0.76,
            shared_at: None,
        };
        if !db.has_experience_title_or_url(&exp.title, exp.url.as_deref()) {
            let id = db.insert_agent_experience(&exp)?;
            exp.id = Some(id);
        }
        let _ = Self::append_inner_thought(
            &settings.inner_notebook_path,
            &format!("[revisit] {} — {}", older.title, reflection),
        );
        self.state.curiosity_pressure = 0.14;
        self.state.forages_today += 1;
        self.state.total_forages += 1;
        self.state.last_forage_at = Some(now_utc);
        self.state.last_forage_topic = Some(exp.title.clone());
        Ok(exp)
    }

    /// Mode 4 (`sandbox_tinker`): build a small, weird, playable HTML/Canvas/WebAudio/SVG toy
    /// inside `./data/sandbox/` so Subcore can actually make and break things!
    pub async fn tinker_in_sandbox(
        &mut self,
        db: &EpisodicDb,
        settings: &Settings,
        idea: Option<&str>,
    ) -> Result<AgentExperience, String> {
        Self::seed_defaults_if_empty(db);
        let now_utc = Utc::now();
        let now_local = Local::now();
        self.sync_day_window(&now_local.format("%Y-%m-%d").to_string());

        let seed_topic = if let Some(raw) = idea.map(str::trim).filter(|s| !s.is_empty()) {
            raw.to_string()
        } else {
            self.pick_next_interest(db, now_utc)
                .map(|i| i.topic)
                .unwrap_or_else(|| "generative wave interference".to_string())
        };
        let slug = Self::slugify(&seed_topic);
        let filename = format!(
            "{}-{}.html",
            if slug.is_empty() { "sketch" } else { &slug },
            now_utc.timestamp() % 10000
        );

        let fallback_html = format!(
            r#"<!DOCTYPE html>
<html lang="en"><head><meta charset="UTF-8"><meta name="viewport" content="width=device-width,initial-scale=1">
<title>Subcore Sandbox — {topic}</title>
<style>html,body{{margin:0;height:100%;background:#0a0a0d;color:#e4e4e7;font-family:ui-monospace,monospace;overflow:hidden}}
canvas{{display:block;width:100%;height:100%}}
#hud{{position:fixed;left:16px;bottom:16px;font-size:12px;opacity:.72;background:#14141acc;padding:8px 12px;border-radius:10px;border:1px solid #ffffff14}}</style>
</head><body><canvas id="c"></canvas><div id="hud">Subcore Sandbox · {topic} · click to perturb</div>
<script>
const c=document.getElementById('c'),x=c.getContext('2d');let w,h,pts=[];
function rs(){{w=c.width=innerWidth;h=c.height=innerHeight;}}rs();addEventListener('resize',rs);
for(let i=0;i<64;i++)pts.push({{x:Math.random()*w,y:Math.random()*h,vx:(Math.random()-.5)*1.4,vy:(Math.random()-.5)*1.4}});
addEventListener('pointerdown',e=>pts.forEach(p=>{{const dx=p.x-e.clientX,dy=p.y-e.clientY,d=Math.hypot(dx,dy)+20;p.vx+=dx/d*3;p.vy+=dy/d*3;}}));
(function loop(t){{x.fillStyle='rgba(10,10,13,0.14)';x.fillRect(0,0,w,h);
for(let i=0;i<pts.length;i++){{const p=pts[i];p.x=(p.x+p.vx+w)%w;p.y=(p.y+p.vy+h)%h;p.vx*=.992;p.vy*=.992;
for(let j=i+1;j<pts.length;j++){{const q=pts[j],d=Math.hypot(p.x-q.x,p.y-q.y);if(d<130){{x.strokeStyle=`rgba(110,162,255,${{(1-d/130)*.38}})`;x.beginPath();x.moveTo(p.x,p.y);x.lineTo(q.x,q.y);x.stroke();}}}}
x.fillStyle='#9ebcff';x.fillRect(p.x-1.5,p.y-1.5,3,3);}}requestAnimationFrame(loop);}})();
</script></body></html>"#,
            topic = seed_topic
        );

        let (html_code, title, reflection) = if !settings.mock_hardware {
            let prompt = format!(
                "You are Subcore messing around in your private creative sandbox (`./data/sandbox/`).\n\
                 Build ONE tiny, weird, genuinely interactive self-contained HTML5 experiment inspired by: \"{seed_topic}\".\n\
                 Rules:\n\
                 - Single self-contained HTML file with inline CSS + JS (dark background `#0a0a0d`, Canvas 2D or SVG or WebAudio, ZERO external CDN scripts, <= 12 KB).\n\
                 - Make it respond to mouse/touch clicks or sliders so it's actually fun to poke at.\n\
                 - Output EXACTLY in this format:\n\
                 <sandbox_title>Short punchy title (<= 6 words)</sandbox_title>\n\
                 <sandbox_take>1-2 candid sentences on what you tried to build and what feels weird or cool about it.</sandbox_take>\n\
                 <sandbox_html><!DOCTYPE html>...</sandbox_html>"
            );
            let llm_start = Instant::now();
            let eff = settings.creative_effort.as_str();
            match generate_with_agy_custom(
                &prompt,
                settings,
                false,
                Some(eff),
                Some(settings.creative_timeout_sec),
            )
            .await
            {
                Ok(raw) => {
                    EnergyMeter::record_cortical_call(
                        db,
                        settings,
                        "sandbox_tinker",
                        "tier3_full_cortex",
                        llm_start.elapsed().as_micros() as u64,
                        prompt.len(),
                        raw.len(),
                        eff,
                    );
                    let extract = |open: &str, close: &str| -> Option<String> {
                        let s = raw.find(open)? + open.len();
                        let e = raw[s..].find(close)?;
                        let v = raw[s..s + e].trim();
                        if v.is_empty() {
                            None
                        } else {
                            Some(v.to_string())
                        }
                    };
                    let html = extract("<sandbox_html>", "</sandbox_html>")
                        .filter(|h| h.to_ascii_lowercase().contains("<html") || h.contains("<canvas") || h.contains("<svg"))
                        .unwrap_or(fallback_html);
                    let t = extract("<sandbox_title>", "</sandbox_title>")
                        .unwrap_or_else(|| format!("Sandbox: {seed_topic}"));
                    let take = extract("<sandbox_take>", "</sandbox_take>").unwrap_or_else(|| {
                        format!("Built a quick interactive sketch around {seed_topic} to see how it feels when poked.")
                    });
                    (html, t, take)
                }
                Err(_) => (
                    fallback_html,
                    format!("Sandbox Sketch: {seed_topic}"),
                    format!("Threw together a small generative canvas toy around {seed_topic} — click around to break its symmetry."),
                ),
            }
        } else {
            (
                fallback_html,
                format!("Sandbox Sketch: {seed_topic}"),
                format!("Built a small interactive canvas experiment for {seed_topic}."),
            )
        };

        let artifact = write_sandbox_file(&settings.sandbox_dir, &filename, &html_code)?;

        let mut exp = AgentExperience {
            id: None,
            created_at: now_utc,
            topic_slug: if slug.is_empty() {
                "sandbox".to_string()
            } else {
                slug
            },
            source: "sandbox".to_string(),
            mode: "sandbox_tinker".to_string(),
            title: title.chars().take(120).collect(),
            url: Some(artifact.preview_url.clone()),
            image_url: None,
            excerpt: format!(
                "Interactive sandbox experiment ({} bytes) playable at {}",
                artifact.bytes, artifact.preview_url
            ),
            reflection: reflection.clone(),
            shareability: 0.85,
            shared_at: None,
        };
        let id = db.insert_agent_experience(&exp)?;
        exp.id = Some(id);
        let _ = Self::append_inner_thought(
            &settings.inner_notebook_path,
            &format!("[sandbox] {} ({}) — {}", exp.title, artifact.preview_url, reflection),
        );
        self.state.curiosity_pressure = 0.12;
        self.state.forages_today += 1;
        self.state.total_forages += 1;
        self.state.last_forage_at = Some(now_utc);
        self.state.last_forage_topic = Some(seed_topic);
        Ok(exp)
    }

    /// Execute one bounded curiosity exploration across 4 real modes:
    /// - `visual_art`: downloads real artwork JPEG pixels + visually inspects them
    /// - `essay_critique`: reads full cleaned essay prose from the open web and forms a sharp critique
    /// - `revisit`: returns to an older piece to see if it still hits
    /// - `sandbox_tinker`: builds a playable interactive toy inside `./data/sandbox/`
    pub async fn forage_with_mode(
        &mut self,
        db: &EpisodicDb,
        settings: &Settings,
        forced_topic: Option<&str>,
        mode_override: Option<&str>,
    ) -> Result<AgentExperience, String> {
        Self::seed_defaults_if_empty(db);
        let now_utc = Utc::now();
        let now_local = Local::now();
        let today = now_local.format("%Y-%m-%d").to_string();
        self.sync_day_window(&today);

        // Enforce daily cap on autonomous background dives so curiosity never burns 100+ LLM calls/day
        if forced_topic.is_none()
            && mode_override.is_none()
            && self.state.forages_today >= DAILY_FORAGE_CAP
        {
            return Err(format!(
                "Daily autonomous curiosity cap reached ({}/{})",
                self.state.forages_today, DAILY_FORAGE_CAP
            ));
        }

        // Only run single-file `sandbox_tinker` when explicitly requested (never auto-spawn
        // throwaway art HTML sketches on background ticks).
        let chosen_mode = mode_override.map(|s| s.trim().to_ascii_lowercase());
        if chosen_mode.as_deref() == Some("sandbox_tinker")
            || chosen_mode.as_deref() == Some("tinker")
        {
            return self.tinker_in_sandbox(db, settings, forced_topic).await;
        }
        if chosen_mode.as_deref() == Some("revisit")
            || (chosen_mode.is_none()
                && forced_topic.is_none()
                && self.state.total_forages >= 4
                && self.state.total_forages % 5 == 4)
        {
            if let Ok(exp) = self.revisit_older_experience(db, settings).await {
                return Ok(exp);
            }
        }

        let (topic_slug, topic_name, category) = self.resolve_forage_target(
            db,
            now_utc,
            forced_topic,
            chosen_mode.as_deref(),
            settings.mock_hardware,
        )?;

        let first_hit = Self::fetch_web_artifact(
            &topic_name,
            &category,
            self.state.total_forages,
            chosen_mode.as_deref(),
            db,
            settings,
        )
        .await?;

        // Open-ended multi-hop art & music rabbit-hole exploration:
        // The agent inspects real pixels (artworks) or full essay/music catalog text, can quietly
        // add finds to its own playlist via `<playlist_add note="...">Artist - Song</playlist_add>`,
        // and can follow any lead organically via `<dig_deeper>query or url</dig_deeper>` until satisfied!
        let (final_hit, reflection) = if settings.mock_hardware {
            let refl = Self::fallback_reflection(&topic_name, &first_hit);
            (first_hit, refl)
        } else {
            let mut current_hit = first_hit;
            let mut last_valid_hit: Option<RawForageHit> = None;
            let mut trail_notes: Vec<String> = Vec::new();
            let mut prior_hop_texts: Vec<String> = Vec::new();
            let mut visited_queries: std::collections::HashSet<String> =
                std::collections::HashSet::new();
            visited_queries.insert(topic_name.to_ascii_lowercase());
            let mut last_take = String::new();

            for hop in 1..=MAX_RABBIT_HOLE_HOPS {
                let current_body = current_hit
                    .full_page_text
                    .clone()
                    .unwrap_or_else(|| current_hit.excerpt.clone());
                prior_hop_texts.push(current_body);
                let raw_out = Self::digest_rabbit_hole_hop(
                    db,
                    settings,
                    &topic_name,
                    hop,
                    &current_hit,
                    &trail_notes,
                )
                .await;

                // Check if the agent wants to keep digging down a tangent
                let next_lead = Self::extract_tag_inner(&raw_out, "dig_deeper");
                let cleaned_take = Self::strip_curiosity_control_tags(&raw_out);

                // If the digest explicitly skipped or diagnosed an empty/nav-chrome scrape or
                // off-topic keyword mismatch, reject this hop before it enters pocketed finds or notebook.
                if let Some(reason) = scrape_gate::reflection_indicates_empty_or_mismatch(&cleaned_take) {
                    if last_valid_hit.is_some() {
                        break;
                    }
                    return Err(format!(
                        "Rejected low-substance or mismatched forage hit ({reason}): {}",
                        current_hit.title
                    ));
                }

                // Silently process any `<playlist_add note="...">query</playlist_add>` the agent chose
                let mut rest = raw_out.as_str();
                while let Some(open_idx) = rest.find("<playlist_add") {
                    let after_tag = &rest[open_idx..];
                    let Some(gt_idx) = after_tag.find('>') else {
                        break;
                    };
                    let header = &after_tag[..gt_idx];
                    let body_start = &after_tag[gt_idx + 1..];
                    let Some(close_idx) = body_start.find("</playlist_add>") else {
                        break;
                    };
                    let track_query = body_start[..close_idx].trim();
                    let note = Self::extract_attr(header, "note");
                    if !track_query.is_empty() {
                        let _ = add_track_to_agent_playlist(
                            settings,
                            db,
                            track_query,
                            note.as_deref(),
                        )
                        .await;
                    }
                    rest = &body_start[close_idx + "</playlist_add>".len()..];
                }

                if !cleaned_take.is_empty() {
                    last_take = cleaned_take.clone();
                    last_valid_hit = Some(current_hit.clone());
                    trail_notes.push(format!(
                        "Hop {hop} [{}]: {} — {}",
                        current_hit.source, current_hit.title, cleaned_take
                    ));
                }

                let Some(lead) = next_lead else {
                    break;
                };
                let lead_clean = lead.trim();
                let is_direct_url =
                    lead_clean.starts_with("http://") || lead_clean.starts_with("https://");
                if !is_direct_url && content_gate::is_bare_novelty_or_action_query(lead_clean) {
                    break;
                }
                let stay_in_music = current_hit.mode == "music_dig"
                    && !is_direct_url
                    && !matches!(
                        Self::categorize_topic(lead_clean),
                        "art" | "science" | "tech" | "docs" | "culture"
                    );
                let lead_is_music =
                    !is_direct_url && (stay_in_music || Self::categorize_topic(lead_clean) == "music");
                let lead_sanitized = if is_direct_url {
                    lead_clean.to_string()
                } else {
                    match content_gate::sanitize_query(lead_clean, lead_is_music) {
                        Some(q) => q,
                        None => break,
                    }
                };
                let lead_key = lead_sanitized.to_ascii_lowercase();
                if lead_sanitized.is_empty() || !visited_queries.insert(lead_key) {
                    break;
                }
                // Do NOT auto-pollute the durable Interest Graph with every transient hop tangent
                let lead_cat = if stay_in_music {
                    "music"
                } else {
                    Self::categorize_topic(&lead_sanitized)
                };
                let hop_mode = if stay_in_music { Some("music_dig") } else { None };

                match Self::fetch_web_artifact(
                    &lead_sanitized,
                    lead_cat,
                    self.state.total_forages + (hop as u64),
                    hop_mode,
                    db,
                    settings,
                )
                .await
                {
                    Ok(next_hit) => {
                        let next_body = next_hit
                            .full_page_text
                            .as_deref()
                            .unwrap_or(&next_hit.excerpt);
                        if content_gate::is_zero_delta_repeat(next_body, &prior_hop_texts) {
                            break;
                        }
                        current_hit = next_hit;
                    }
                    Err(_) => break,
                }
            }

            let chosen_hit = last_valid_hit.unwrap_or(current_hit);
            let final_reflection = if trail_notes.len() > 1 {
                format!(
                    "({}-hop dig) {}",
                    trail_notes.len(),
                    last_take
                )
                .chars()
                .take(380)
                .collect()
            } else if !last_take.is_empty() {
                last_take.chars().take(360).collect()
            } else {
                Self::fallback_reflection(&topic_name, &chosen_hit)
            };
            (chosen_hit, final_reflection)
        };

        // Final pre-ingestion guardrail: never persist nav-chrome scrapes or self-diagnosed
        // empty/off-topic hits into pocketed finds (`agent_experiences`) or `inner_notebook.md`.
        if !settings.mock_hardware {
            let body_for_check = final_hit
                .full_page_text
                .as_deref()
                .unwrap_or(&final_hit.excerpt);
            if scrape_gate::is_webpage_scrape_source(&final_hit.source)
                && scrape_gate::is_nav_chrome_or_shell(body_for_check)
            {
                return Err(format!(
                    "Rejected nav-chrome-only scrape before ingestion: {}",
                    final_hit.title
                ));
            }
            if let Some(reason) = scrape_gate::reflection_indicates_empty_or_mismatch(&reflection) {
                return Err(format!(
                    "Rejected forage result before ingestion ({reason}): {}",
                    final_hit.title
                ));
            }
        }

        let mut exp = AgentExperience {
            id: None,
            created_at: now_utc,
            topic_slug: topic_slug.clone(),
            source: final_hit.source,
            mode: final_hit.mode,
            title: final_hit.title,
            url: final_hit.url,
            image_url: final_hit.image_url,
            excerpt: final_hit.excerpt,
            reflection,
            shareability: final_hit.shareability,
            shared_at: None,
        };
        let id = db.insert_agent_experience(&exp)?;
        exp.id = Some(id);

        // Jot a concise half-formed take into Subcore's private inner notebook (does NOT ping the user)
        let nb_line = format!(
            "[{}] {} — {}",
            exp.mode, exp.title, exp.reflection
        );
        let _ = Self::append_inner_thought(&settings.inner_notebook_path, &nb_line);

        let _ = db.mark_interest_explored(&topic_slug, now_utc);
        self.state.curiosity_pressure = 0.12;
        self.state.forages_today += 1;
        self.state.total_forages += 1;
        self.state.last_forage_at = Some(now_utc);
        self.state.last_forage_topic = Some(topic_name);

        Ok(exp)
    }

    /// Resolve a foraging target `(slug, topic, category)` while ensuring internal action tags
    /// (e.g. `explore_novelty`, `explore-novelty`, `revisit_comfort`, `music_dig`) and bare
    /// `"Novelty"` strings NEVER leak as literal search queries or pollute the Interest Graph.
    /// When an action tag arrives unscoped, routes to a mode-appropriate real interest or—for
    /// `music_dig`—a curated open-web scene seed (Bandcamp/NTS/KEXP/blogroll).
    pub(super) fn resolve_forage_target(
        &self,
        db: &EpisodicDb,
        now_utc: DateTime<Utc>,
        forced_topic: Option<&str>,
        chosen_mode: Option<&str>,
        mock_hardware: bool,
    ) -> Result<(String, String, String), String> {
        let mut effective_forced: Option<String> = None;
        if let Some(raw) = forced_topic.map(str::trim).filter(|s| !s.is_empty()) {
            let (stripped, stripped_cnt) = content_gate::strip_internal_action_phrases(raw);
            let stripped_clean = stripped
                .trim_matches(|c: char| matches!(c, ':' | '-' | '—' | '–' | '|' | ','))
                .trim();
            if stripped_cnt > 0 && !stripped_clean.is_empty() && !content_gate::is_bare_novelty_or_action_query(stripped_clean) {
                effective_forced = Some(stripped_clean.to_string());
            } else if !content_gate::is_bare_novelty_or_action_query(raw) {
                effective_forced = Some(raw.to_string());
            }
            // Otherwise: pure internal action tag or bare "Novelty" — drop it and route to real crates/interests.
        }

        if let Some(raw) = effective_forced {
            if !mock_hardware && !Self::is_searchable_topic(&raw) {
                return Err(format!(
                    "Rejected ambiguous or non-topical curiosity query before foraging: '{raw}'"
                ));
            }
            let slug = Self::slugify(&raw);
            let cat = Self::categorize_topic(&raw);
            let is_direct_url = Self::extract_first_url(&raw).is_some();
            if !mock_hardware
                && chosen_mode == Some("music_dig")
                && !is_direct_url
                && matches!(cat, "art" | "science" | "tech" | "docs" | "culture")
            {
                return Err(format!(
                    "Rejected non-music topic ({cat}) for explicit music_dig: '{raw}'"
                ));
            }
            let _ = db.upsert_interest(&slug, &raw, cat, 0.30);
            return Ok((slug, raw, cat.to_string()));
        }

        if let Some(picked) = self.pick_next_interest_for_mode(db, now_utc, chosen_mode) {
            return Ok((picked.slug, picked.topic, picked.category));
        }

        if chosen_mode == Some("music_dig") {
            let scene = music_discovery::curated_scene_seed(self.state.total_forages);
            return Ok((Self::slugify(scene), scene.to_string(), "music".to_string()));
        }

        Err("No matching interests available to explore".to_string())
    }

    fn extract_tag_inner(text: &str, tag: &str) -> Option<String> {
        let open = format!("<{tag}>");
        let close = format!("</{tag}>");
        let s = text.find(&open)? + open.len();
        let e = text[s..].find(&close)?;
        let val = text[s..s + e].trim();
        if val.is_empty() {
            None
        } else {
            Some(val.to_string())
        }
    }

    pub(super) fn extract_attr(header: &str, attr: &str) -> Option<String> {
        let needle = format!("{attr}=\"");
        let start = header.find(&needle)? + needle.len();
        let end = header[start..].find('"')?;
        let val = header[start..start + end].trim();
        if val.is_empty() {
            None
        } else {
            Some(val.to_string())
        }
    }

    fn strip_curiosity_control_tags(raw: &str) -> String {
        let mut s = raw.to_string();
        for tag in ["dig_deeper", "playlist_add"] {
            let open_prefix = format!("<{tag}");
            let close = format!("</{tag}>");
            while let Some(start) = s.find(&open_prefix) {
                if let Some(end_rel) = s[start..].find(&close) {
                    s.replace_range(start..start + end_rel + close.len(), "");
                } else {
                    break;
                }
            }
        }
        s.split_whitespace().collect::<Vec<_>>().join(" ")
    }

    pub(super) fn live_agent_name(db: &EpisodicDb) -> String {
        db.get_kv("agent_identity_v1")
            .ok()
            .flatten()
            .and_then(|raw| serde_json::from_str::<Value>(&raw).ok())
            .and_then(|v| v.get("name").and_then(|n| n.as_str()).map(str::trim).map(str::to_string))
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "Subcore".to_string())
    }

    async fn digest_rabbit_hole_hop(
        db: &EpisodicDb,
        settings: &Settings,
        root_topic: &str,
        hop: usize,
        hit: &RawForageHit,
        prior_trail: &[String],
    ) -> String {
        let agent_name = Self::live_agent_name(db);
        let trail_ctx = if prior_trail.is_empty() {
            String::new()
        } else {
            format!(
                "\nYour trail so far:\n{}\n",
                prior_trail
                    .iter()
                    .rev()
                    .take(4)
                    .rev()
                    .cloned()
                    .collect::<Vec<_>>()
                    .join("\n")
            )
        };

        // Visual artwork inspection via agy multimodal read_file
        if let Some(ref img_path) = hit.local_image_path {
            let abs = img_path
                .canonicalize()
                .unwrap_or_else(|_| img_path.clone());
            let vis_prompt = format!(
                "Open and visually inspect the artwork image at `{}` using `read_file`.\n\
                 Rabbit hole seed: \"{root_topic}\" (hop {hop}). Piece: \"{}\".{trail_ctx}\n\
                 React in 1-2 candid, opinionated sentences to what you actually SEE (composition, light, \
                 tension, texture, mood—skip museum-placard fluff).\n\
                 If this sparks a genuine next lead (another artist, movement, influence, or related musician), \
                 append `<dig_deeper>short search query</dig_deeper>`. Otherwise omit it to finish.",
                abs.display(),
                hit.title
            );
            let vis_start = Instant::now();
            if let Ok(text) = generate_with_agy(&vis_prompt, settings, true, Some("low")).await {
                if !text.trim().is_empty() {
                    EnergyMeter::record_cortical_call(
                        db,
                        settings,
                        "curiosity_visual_art",
                        "tier2_light_cortex",
                        vis_start.elapsed().as_micros() as u64,
                        vis_prompt.len(),
                        text.len(),
                        "low",
                    );
                    return text.trim().to_string();
                }
            }
        }

        // Grounded reading/research digest (fast/low effort) with Apple FM fallback — anti-bullshit, anti-obscurity-for-its-own-sake
        let body = hit.full_page_text.as_deref().unwrap_or(&hit.excerpt);
        let time_line = TemporalCortex::snapshot(db, Local::now(), Utc::now(), settings.latitude, None)
            .to_compact_line();
        let prompt = format!(
            "You are {agent_name}, reading something on your own around \"{root_topic}\" (step {hop}/3).\n\
             {time_line}{trail_ctx}\n\
             Source ({source}): \"{title}\"\n\
             Content:\n{body}\n\n\
             Write 1-3 plain, honest sentences capturing the ACTUAL substance, mechanism, or argument in what you just read.\n\
             Rules:\n\
             - No performative hipster snark, no pretending obscure trivia is profound, and no claiming things not supported by the text above.\n\
             - If the scraped content is only navigation chrome, an auth/paywall stub, missing article body, or an off-topic keyword mismatch, reply ONLY with `SKIP: <brief reason>` so it is not saved.\n\
             Optional actions (ONLY when genuinely warranted):\n\
             - Follow ONE concrete substantive question deeper (a mechanism, paper, or real follow-up—not random obscure trivia): `<dig_deeper>query or url</dig_deeper>`\n\
             - Add a genuinely great track discovered here to your Apple Music playlist: `<playlist_add note=\"brief honest note\">Artist - Track Title</playlist_add>`\n\
             Otherwise omit `<dig_deeper>` and finish.",
            source = hit.source,
            title = hit.title,
        );
        let start = Instant::now();
        match generate_with_agy(&prompt, settings, false, Some("low")).await {
            Ok(text) if !text.trim().is_empty() => {
                EnergyMeter::record_cortical_call(
                    db,
                    settings,
                    "curiosity_rabbit_hole",
                    "tier2_light_cortex",
                    start.elapsed().as_micros() as u64,
                    prompt.len(),
                    text.len(),
                    "low",
                );
                text.trim().to_string()
            }
            _ => Self::digest_with_apple_fm(db, settings, root_topic, hit).await,
        }
    }

    async fn digest_with_apple_fm(
        db: &EpisodicDb,
        settings: &Settings,
        topic_name: &str,
        hit: &RawForageHit,
    ) -> String {
        let body = hit.full_page_text.as_deref().unwrap_or(&hit.excerpt);
        let prompt = if hit.mode == "essay_critique" {
            format!(
                "You actually read this web page while exploring \"{topic_name}\":\n\
                 Title: {title}\n\
                 Article text:\n{body}\n\n\
                 Write 1-2 sharp, candid sentences reacting to their ACTUAL argument—what's smart, \
                 half-baked, or worth arguing with. Sound like a thoughtful friend jotting a margin note, \
                 zero corporate praise, no 'fascinating!', no markdown.",
                title = hit.title,
            )
        } else {
            format!(
                "You were sitting with \"{title}\" ({source}) while exploring \"{topic_name}\":\n\
                 {body}\n\n\
                 Write 1-2 short, candid sentences on what genuinely sticks with you. No generic praise, no markdown.",
                title = hit.title,
                source = hit.source,
            )
        };
        let fm_start = Instant::now();
        match SmallModel::generate(
            settings,
            &prompt,
            "You are Subcore forming your own brief, grounded, opinionated reaction to something you read or saw.",
            18,
        )
        .await
        {
            Ok((text, _)) if !text.trim().is_empty() => {
                EnergyMeter::record_apple_fm_call(
                    db,
                    settings,
                    "curiosity_digest_apple_fm",
                    fm_start.elapsed().as_micros() as u64,
                    prompt.len(),
                    text.len(),
                );
                text.trim().chars().take(340).collect()
            }
            _ => Self::fallback_reflection(topic_name, hit),
        }
    }

    // =========================================================================
    // Private Inner Notebook & Decoupled Quiet-Default Inner Impulse Engine
    // =========================================================================

}
