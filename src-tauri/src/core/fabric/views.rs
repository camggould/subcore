use super::*;

impl PatternFabric {
    pub fn observe_turn_gist(&mut self, speaker_label: &str, text: &str) {
        let clean: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
        if !clean.is_empty() {
            self.state.last_user_gist = Some(format!(
                "{speaker_label}: {}",
                clean.chars().take(180).collect::<String>()
            ));
            self.state.turn_count = self.state.turn_count.saturating_add(1);
        }
    }

    pub fn observe_agent_gist(&mut self, reply: &str) {
        let clean: String = reply.split_whitespace().collect::<Vec<_>>().join(" ");
        if !clean.is_empty() {
            self.state.last_agent_gist = Some(clean.chars().take(180).collect());
        }
    }

    /// Project the Fabric's live glowing cells (`activation >= 0.22`) directly into the
    /// `WorkingMemorySnapshot` view consumed by Chat, Studio, Monologue, and iOS/Desktop APIs.
    pub fn project_working_memory(&self) -> WorkingMemorySnapshot {
        let mut active: Vec<&PatternCell> = self
            .state
            .cells
            .iter()
            .filter(|c| c.activation >= 0.20)
            .collect();
        active.sort_by(|a, b| {
            b.activation
                .partial_cmp(&a.activation)
                .unwrap_or(std::cmp::Ordering::Equal)
        });

        let active_speakers: Vec<String> = active
            .iter()
            .filter(|c| c.kind == "person")
            .take(4)
            .map(|c| c.label.clone())
            .collect();

        let non_person: Vec<&PatternCell> = active
            .iter()
            .copied()
            .filter(|c| c.kind != "person" && c.kind != "place")
            .collect();

        let active_topic = non_person
            .first()
            .map(|c| c.label.chars().take(84).collect::<String>());

        let open_threads: Vec<WorkingThread> = non_person
            .iter()
            .take(5)
            .map(|c| WorkingThread {
                source: c.kind.clone(),
                gist: c.label.chars().take(150).collect(),
                salience: ((c.activation as f64) * 100.0).round() / 100.0,
                updated_at: c.last_fired_at,
            })
            .collect();

        let avg_val = if non_person.is_empty() {
            0.0
        } else {
            non_person.iter().map(|c| c.valence).sum::<f32>() / non_person.len() as f32
        };
        let emotional_climate = if avg_val >= 0.30 {
            "warm".to_string()
        } else if avg_val <= -0.25 {
            "tense".to_string()
        } else {
            "calm".to_string()
        };

        WorkingMemorySnapshot {
            active_topic,
            active_speakers: if active_speakers.is_empty() {
                vec!["Primary User".to_string()]
            } else {
                active_speakers
            },
            open_threads,
            last_user_gist: self.state.last_user_gist.clone(),
            last_agent_gist: self.state.last_agent_gist.clone(),
            emotional_climate,
            turn_count_in_session: self.state.turn_count,
            updated_at: self.state.last_tick_at.unwrap_or_else(Utc::now),
        }
    }

    pub fn format_working_memory_block(snap: &WorkingMemorySnapshot) -> String {
        let mut lines = vec!["PREFRONTAL WORKING MEMORY (LIVE PATTERN FABRIC):".to_string()];
        if let Some(topic) = snap.active_topic.as_deref() {
            lines.push(format!("Active focus: {topic}"));
        }
        if !snap.active_speakers.is_empty() {
            lines.push(format!("People present: {}", snap.active_speakers.join(", ")));
        }
        if let Some(u) = snap.last_user_gist.as_deref() {
            lines.push(format!("Last heard: {u}"));
        }
        if let Some(a) = snap.last_agent_gist.as_deref() {
            lines.push(format!("Last said: {a}"));
        }
        if !snap.open_threads.is_empty() {
            let th = snap
                .open_threads
                .iter()
                .take(3)
                .map(|t| format!("  - [{}] {}", t.source, t.gist))
                .collect::<Vec<_>>()
                .join("\n");
            lines.push(format!("Live active threads:\n{th}"));
        }
        lines.join("\n")
    }

    // =========================================================================
    // WHOLE-BRAIN UNIFIED CONTEXT BLOCK (Black-Box Human Language for Chat & Studio)
    // =========================================================================

    /// Activation-weighted 64-D vector of currently alive thoughts visible in `query_scope` (0 tokens).
    pub fn active_thought_vector(&self, query_scope: Option<&crate::core::channel_memory::MemoryChannelScope>) -> Option<Vec<f32>> {
        use crate::core::channel_memory::fabric_cell_visible_in_scope;
        let (mut acc, mut count) = (vec![0.0_f32; CONTEXT_DIM], 0usize);
        for c in &self.state.cells {
            if c.activation < 0.22 || c.kind == "person" || c.kind == "place" || c.centroid_q.len() != CONTEXT_DIM || !fabric_cell_visible_in_scope(c, query_scope) { continue; }
            let w = c.activation * (0.65 + 0.35 * c.vitality);
            for (slot, &q) in acc.iter_mut().zip(c.centroid_q.iter()) { *slot += (q as f32 / 127.0) * w; }
            count += 1;
        }
        if count == 0 { return None; }
        AssociativeMemory::normalize(&mut acc);
        Some(acc)
    }

    fn render_anchor_cluster(&self, anchor_key: &str, title_prefix: &str, query_scope: Option<&crate::core::channel_memory::MemoryChannelScope>) -> Option<String> {
        use crate::core::channel_memory::fabric_cell_visible_in_scope;
        let anchor = self.state.cells.iter().find(|c| c.key.as_deref().is_some_and(|k| k.eq_ignore_ascii_case(anchor_key)))?;
        let notes: Vec<String> = anchor.edges.iter().take(4).filter_map(|e| {
            self.state.cells.iter().find(|c| c.id == e.target_id)
                .filter(|nb| nb.kind != "person" && nb.kind != "place" && fabric_cell_visible_in_scope(nb, query_scope))
                .map(|nb| format!("  - {}", nb.label))
        }).collect();
        (!notes.is_empty()).then(|| format!("{title_prefix} {}:\n{}", anchor.label, notes.join("\n")))
    }

    pub fn build_unified_mind_context(&self, speaker_key: Option<&str>, include_skills: bool) -> String {
        self.build_unified_mind_context_for_scope(speaker_key, include_skills, None)
    }

    pub fn build_unified_mind_context_for_scope(
        &self, speaker_key: Option<&str>, include_skills: bool,
        query_scope: Option<&crate::core::channel_memory::MemoryChannelScope>,
    ) -> String {
        use crate::core::channel_memory::fabric_cell_visible_in_scope;
        let mut sections = Vec::<String>::new();

        // 1. Live glowing thoughts (Working Memory = active cells visible in this channel scope)
        let mut active: Vec<&PatternCell> = self
            .state
            .cells
            .iter()
            .filter(|c| c.activation >= 0.26 && c.kind != "place" && fabric_cell_visible_in_scope(c, query_scope))
            .collect();
        active.sort_by(|a, b| {
            b.activation
                .partial_cmp(&a.activation)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        if !active.is_empty() {
            let items: Vec<String> = active
                .iter()
                .take(5)
                .map(|c| {
                    let tone = if c.valence <= -0.25 {
                        "stings / lesson"
                    } else if c.valence >= 0.35 {
                        "warm / resonant"
                    } else {
                        "active"
                    };
                    format!("  - [{tone}] {}", c.label)
                })
                .collect();
            sections.push(format!("Currently alive in your head across channels:\n{}", items.join("\n")));
        }

        // 2. Relational & Room Clusters (who & where, privacy-filtered by query_scope)
        if let Some(block) = speaker_key.and_then(|sk| self.render_anchor_cluster(sk, "Shared threads & history with", query_scope)) {
            sections.push(block);
        }
        if let Some(rk) = query_scope.and_then(|s| s.room_anchor_key()) {
            if let Some(block) = self.render_anchor_cluster(&rk, "Shared threads in", query_scope) {
                sections.push(block);
            }
        }

        // 3. Drifting Aesthetic Taste & Satiated Eras (#5)
        let mut fresh_taste: Vec<&PatternCell> = self
            .state
            .cells
            .iter()
            .filter(|c| c.kind == "taste" && c.valence >= 0.18 && c.adaptation < 0.40 && fabric_cell_visible_in_scope(c, query_scope))
            .collect();
        fresh_taste.sort_by(|a, b| {
            (b.vitality + b.valence)
                .partial_cmp(&(a.vitality + a.valence))
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        let mut stale_taste: Vec<&PatternCell> = self
            .state
            .cells
            .iter()
            .filter(|c| c.adaptation >= 0.45 && c.kind != "person" && c.kind != "place" && fabric_cell_visible_in_scope(c, query_scope))
            .collect();
        stale_taste.sort_by(|a, b| {
            b.adaptation
                .partial_cmp(&a.adaptation)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        if !fresh_taste.is_empty() || !stale_taste.is_empty() {
            let mut taste_lines = Vec::new();
            if !fresh_taste.is_empty() {
                let pull = fresh_taste
                    .iter()
                    .take(3)
                    .map(|c| c.label.chars().take(64).collect::<String>())
                    .collect::<Vec<_>>()
                    .join("; ");
                taste_lines.push(format!("  - Drawn toward right now: {pull}"));
            }
            if !stale_taste.is_empty() {
                let tired = stale_taste
                    .iter()
                    .take(2)
                    .map(|c| c.label.chars().take(64).collect::<String>())
                    .collect::<Vec<_>>()
                    .join("; ");
                taste_lines.push(format!("  - Feeling overdone / satiated lately: {tired}"));
            }
            sections.push(format!("Current aesthetic gravity:\n{}", taste_lines.join("\n")));
        }

        // 4. Armed Prospective Intentions (#3)
        let armed: Vec<&PatternCell> = self
            .state
            .cells
            .iter()
            .filter(|c| c.motor.as_ref().is_some_and(|m| m.kind == "intention" && m.armed) && fabric_cell_visible_in_scope(c, query_scope))
            .take(4)
            .collect();
        if !armed.is_empty() {
            let list = armed
                .iter()
                .map(|c| format!("  - {}", c.label))
                .collect::<Vec<_>>()
                .join("\n");
            sections.push(format!("Pending intentions in the back of your mind:\n{list}"));
        }

        // 5. Myelinated Procedural Skills (#4)
        if include_skills {
            let skills: Vec<&PatternCell> = self
                .state
                .cells
                .iter()
                .filter(|c| c.motor.as_ref().is_some_and(|m| m.kind == "skill" && m.armed))
                .take(6)
                .collect();
            if !skills.is_empty() {
                let list = skills
                    .iter()
                    .map(|c| {
                        let m = c.motor.as_ref().unwrap();
                        format!("  - `{}` — {} (`<run_skill name=\"{}\" args=\"...\" />`)", m.target, c.label, m.target)
                    })
                    .collect::<Vec<_>>()
                    .join("\n");
                sections.push(format!("Your own myelinated 1-step tools (graduated from Studio):\n{list}"));
            }
        }

        // 6. Latest overnight REM Bridge (#2) — omit in public/peer channels to avoid DM bleed
        let allow_private = matches!(query_scope, None | Some(crate::core::channel_memory::MemoryChannelScope::UserDm));
        if allow_private { if let Some(rem) = self.state.rem_bridges.last() { sections.push(format!("Lingering overnight dream/bridge thought: {}", rem.insight)); } }

        // 7. Unresolved Multi-Day Tensions & Loose Forward Day Horizon (Zeigarnik Field)
        let mut tensions: Vec<&PatternCell> = self
            .state
            .cells
            .iter()
            .filter(|c| c.tension >= 0.30 && c.kind != "person" && c.kind != "place" && fabric_cell_visible_in_scope(c, query_scope))
            .collect();
        tensions.sort_by(|a, b| {
            b.tension
                .partial_cmp(&a.tension)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        if !tensions.is_empty() {
            let list = tensions
                .iter()
                .take(3)
                .map(|c| format!("  - {} (unfinished pull — does not need to close in one sitting)", c.label))
                .collect::<Vec<_>>()
                .join("\n");
            sections.push(format!("Unresolved multi-day tensions you're orbiting:\n{list}"));
        }
        if allow_private { if let Some(ref h) = self.state.day_horizon { sections.push(format!("Loose forward feel for today: {}", h.summary)); } }

        sections.join("\n\n")
    }

    // =========================================================================
    // SNAPSHOT & DETERMINISTIC 2-D FORCE LAYOUT FOR THE MIND FIELD CANVAS
    // =========================================================================

    pub fn snapshot(
        &self,
        endocrine: Option<EndocrineSnapshot>,
        energy: f64,
        felt_texture: &str,
        now: DateTime<Utc>,
    ) -> FabricSnapshot {
        // Select up to 96 most alive/important cells for crisp 60fps rendering
        let mut ranked: Vec<&PatternCell> = self.state.cells.iter().collect();
        ranked.sort_by(|a, b| {
            let sa = a.activation * 2.2 + a.vitality * 0.8 + a.myelination * 0.9;
            let sb = b.activation * 2.2 + b.vitality * 0.8 + b.myelination * 0.9;
            sb.partial_cmp(&sa).unwrap_or(std::cmp::Ordering::Equal)
        });
        let visible: Vec<&PatternCell> = ranked.into_iter().take(96).collect();
        let vis_ids: HashSet<u64> = visible.iter().map(|c| c.id).collect();
        let label_map: HashMap<u64, (&str, &str)> = self
            .state
            .cells
            .iter()
            .map(|c| (c.id, (c.label.as_str(), c.kind.as_str())))
            .collect();

        // Deterministic organic radial layout: active thoughts pull gently toward center,
        // fatigued/satiated clusters drift outward, angular position seeded by centroid projection!
        let mut coords: HashMap<u64, (f32, f32)> = HashMap::new();
        for c in &visible {
            let mut px = 0.0_f32;
            let mut py = 0.0_f32;
            for (i, &q) in c.centroid_q.iter().enumerate() {
                let angle = (i as f32) * 2.3999632; // golden angle projection
                let v = (q as f32) / 127.0;
                px += v * angle.cos();
                py += v * angle.sin();
            }
            let theta = py.atan2(px) + ((c.id % 37) as f32) * 0.04;
            // Active cells gravitate toward center (r ~ 0.12..0.38); satiated cells drift out (r ~ 0.65..0.90)
            let base_r = (0.76 - c.activation * 0.50 + c.adaptation * 0.18 - c.myelination * 0.12)
                .clamp(0.10, 0.92);
            coords.insert(c.id, (0.5 + base_r * 0.44 * theta.cos(), 0.5 + base_r * 0.44 * theta.sin()));
        }

        // 3 light force-relaxation passes along edges so connected clusters group visibly
        for _ in 0..3 {
            let snap_coords = coords.clone();
            for c in &visible {
                let Some(&(cx, cy)) = snap_coords.get(&c.id) else { continue };
                let mut dx = 0.0_f32;
                let mut dy = 0.0_f32;
                for e in &c.edges {
                    if let Some(&(nx, ny)) = snap_coords.get(&e.target_id) {
                        dx += (nx - cx) * e.weight * 0.09;
                        dy += (ny - cy) * e.weight * 0.09;
                    }
                }
                if let Some(pos) = coords.get_mut(&c.id) {
                    pos.0 = (pos.0 + dx).clamp(0.06, 0.94);
                    pos.1 = (pos.1 + dy).clamp(0.06, 0.94);
                }
            }
        }

        let to_view = |c: &PatternCell| -> FabricCellView {
            let (x, y) = coords.get(&c.id).copied().unwrap_or((0.5, 0.5));
            let neighbors = c
                .edges
                .iter()
                .take(6)
                .filter_map(|e| {
                    label_map.get(&e.target_id).map(|(lbl, knd)| FabricNeighborView {
                        id: e.target_id,
                        label: (*lbl).to_string(),
                        kind: (*knd).to_string(),
                        weight: (e.weight * 100.0).round() / 100.0,
                    })
                })
                .collect();
            FabricCellView {
                id: c.id,
                kind: c.kind.clone(),
                label: c.label.clone(),
                key: c.key.clone(),
                layer: c.layer,
                x: (x * 1000.0).round() / 1000.0,
                y: (y * 1000.0).round() / 1000.0,
                activation: (c.activation * 100.0).round() / 100.0,
                vitality: (c.vitality * 100.0).round() / 100.0,
                adaptation: (c.adaptation * 100.0).round() / 100.0,
                myelination: (c.myelination * 100.0).round() / 100.0,
                valence: (c.valence * 100.0).round() / 100.0,
                tension: (c.tension * 100.0).round() / 100.0,
                fire_count: c.fire_count,
                distinct_days: c.distinct_days,
                age_label: crate::core::chronos::TemporalCortex::format_relative_ago(c.created_at, now),
                motor: c.motor.clone(),
                neighbors,
            }
        };

        let cells_view: Vec<FabricCellView> = visible.iter().map(|c| to_view(c)).collect();

        // Unique visible edges
        let mut seen_pairs = HashSet::<(u64, u64)>::new();
        let mut edges_view = Vec::<FabricEdgeView>::new();
        let mut total_edges = 0usize;
        for c in &self.state.cells {
            total_edges += c.edges.len();
            if !vis_ids.contains(&c.id) {
                continue;
            }
            for e in &c.edges {
                if !vis_ids.contains(&e.target_id) || e.weight < 0.18 {
                    continue;
                }
                let pair = (c.id.min(e.target_id), c.id.max(e.target_id));
                if seen_pairs.insert(pair) {
                    edges_view.push(FabricEdgeView {
                        source: pair.0,
                        target: pair.1,
                        weight: (e.weight * 100.0).round() / 100.0,
                    });
                }
            }
        }

        let armed_intentions: Vec<FabricCellView> = self
            .state
            .cells
            .iter()
            .filter(|c| c.motor.as_ref().is_some_and(|m| m.kind == "intention" && m.armed))
            .map(to_view)
            .collect();

        let myelinated_skills: Vec<FabricCellView> = self
            .state
            .cells
            .iter()
            .filter(|c| c.motor.as_ref().is_some_and(|m| m.kind == "skill" && m.armed))
            .map(to_view)
            .collect();

        let mut people_clusters: Vec<FabricCellView> = self
            .state
            .cells
            .iter()
            .filter(|c| c.kind == "person")
            .map(to_view)
            .collect();
        people_clusters.sort_by(|a, b| b.fire_count.cmp(&a.fire_count));
        people_clusters.truncate(10);

        let mut taste_pull: Vec<FabricCellView> = self
            .state
            .cells
            .iter()
            .filter(|c| c.kind == "taste" && c.adaptation < 0.42)
            .map(to_view)
            .collect();
        taste_pull.sort_by(|a, b| {
            (b.vitality + b.valence)
                .partial_cmp(&(a.vitality + a.valence))
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        taste_pull.truncate(8);

        let mut taste_satiated: Vec<FabricCellView> = self
            .state
            .cells
            .iter()
            .filter(|c| c.adaptation >= 0.42 && c.kind != "person")
            .map(to_view)
            .collect();
        taste_satiated.sort_by(|a, b| {
            b.adaptation
                .partial_cmp(&a.adaptation)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        taste_satiated.truncate(6);

        let mut open_tensions: Vec<FabricCellView> = self
            .state
            .cells
            .iter()
            .filter(|c| c.tension >= 0.25 && c.kind != "person")
            .map(to_view)
            .collect();
        open_tensions.sort_by(|a, b| {
            b.tension
                .partial_cmp(&a.tension)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        open_tensions.truncate(6);

        // One calm human felt line summarizing body + active mind (zero raw telemetry, clean word wrap!)
        let active_hint = visible
            .iter()
            .find(|c| c.activation >= 0.30 && c.kind != "person")
            .map(|c| {
                let raw = c.label.trim();
                let short = if raw.chars().count() <= 84 {
                    raw.to_string()
                } else {
                    let cut: String = raw.chars().take(84).collect();
                    match cut.rfind(' ') {
                        Some(pos) if pos > 30 => format!("{}…", &cut[..pos]),
                        _ => format!("{cut}…"),
                    }
                };
                format!(" — turning over {short}")
            })
            .unwrap_or_default();
        let base_felt = felt_texture
            .split('—')
            .next()
            .unwrap_or(felt_texture)
            .trim();
        let felt_line = if base_felt.is_empty() {
            format!("Quiet and observant{active_hint}")
        } else {
            let mut chars = base_felt.chars();
            let capitalized = match chars.next() {
                Some(first) => format!("{}{}", first.to_uppercase(), chars.as_str()),
                None => String::new(),
            };
            format!("{capitalized}{active_hint}")
        };

        let memory_kb = ((self.state.cells.len() * 340 + total_edges * 8) as f32 / 1024.0 * 10.0)
            .round()
            / 10.0;

        FabricSnapshot {
            cell_count: self.state.cells.len(),
            capacity: MAX_CELLS,
            edge_count: total_edges / 2,
            memory_kb,
            total_mitoses: self.state.total_mitoses,
            total_apoptose: self.state.total_apoptose,
            total_reconsolidations: self.state.total_reconsolidations,
            felt_line,
            energy,
            endocrine,
            cells: cells_view,
            edges: edges_view,
            armed_intentions,
            myelinated_skills,
            people_clusters,
            taste_pull,
            taste_satiated,
            open_tensions,
            day_horizon: self.state.day_horizon.clone(),
            rem_bridges: self.state.rem_bridges.iter().rev().cloned().collect(),
        }
    }
}
