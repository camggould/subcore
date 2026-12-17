use super::*;

impl PatternFabric {
    pub fn decay_and_recover(&mut self, now: DateTime<Utc>) {
        let dt_mins = self
            .state
            .last_tick_at
            .map(|prev| ((now - prev).num_seconds().max(0) as f32) / 60.0)
            .unwrap_or(1.0)
            .min(180.0);
        self.state.last_tick_at = Some(now);
        if dt_mins <= 0.01 {
            return;
        }
        // Working memory activation decays smoothly (half-life ~20m, longer when myelinated).
        // Local receptor adaptation (taste fatigue) recovers slowly (half-life ~14h) so aesthetic eras span days.
        for cell in &mut self.state.cells {
            let wm_hl = 20.0 + cell.myelination * 25.0;
            cell.activation *= (-dt_mins * std::f32::consts::LN_2 / wm_hl).exp();
            if cell.activation < 0.015 {
                cell.activation = 0.0;
            }
            let adapt_hl = 840.0; // 14 hours
            cell.adaptation *= (-dt_mins * std::f32::consts::LN_2 / adapt_hl).exp();
            if cell.adaptation < 0.01 {
                cell.adaptation = 0.0;
            }
            // Gentle metabolic vitality attrition for dormant, unmyelinated, flat-valence cells
            let age_hours = (now - cell.last_fired_at).num_seconds().max(0) as f32 / 3600.0;
            if age_hours > 24.0 && cell.activation < 0.05 {
                let protection = (cell.myelination * 0.72 + cell.valence.abs() * 0.25).clamp(0.0, 0.94);
                let decay = (dt_mins / 1440.0) * 0.035 * (1.0 - protection);
                cell.vitality = (cell.vitality - decay).clamp(0.02, 1.0);
            }
        }
    }

    pub fn resonate_and_spread(
        &mut self,
        cue_vec: &[f32],
        speaker_key: Option<&str>,
        cue_valence: f32,
        cue_arousal: f32,
        now_local: DateTime<Local>,
        now_utc: DateTime<Utc>,
        plasticity_locked: bool,
    ) -> FabricResonance {
        self.decay_and_recover(now_utc);
        let today_key = now_local.format("%Y-%m-%d").to_string();

        // 1. Compute resonance across all living cells (holistic OR semantic slice, discounted by adaptation)
        let mut scored: Vec<(usize, f32, f32)> = Vec::new();
        let mut best_raw_sim = 0.0_f32;
        for (idx, cell) in self.state.cells.iter().enumerate() {
            let key_boost = match (speaker_key, cell.key.as_deref()) {
                (Some(a), Some(b)) if a.eq_ignore_ascii_case(b) => 0.45_f32,
                _ => 0.0,
            };
            let full_sim = Self::cosine_f32_i8(cue_vec, &cell.centroid_q);
            let sem_sim = Self::cosine_f32_i8(
                &cue_vec[..32.min(cue_vec.len())],
                &cell.centroid_q[..32.min(cell.centroid_q.len())],
            );
            let raw_sim = (full_sim.max(sem_sim * 0.86) + key_boost).clamp(0.0, 1.0);
            if raw_sim > best_raw_sim {
                best_raw_sim = raw_sim;
            }
            // Adaptation/satiation smoothly mutes over-consumed clusters (never blocking armed intentions, speakers, or places)
            let fatigue_damp = if cell.kind == "intention" || cell.kind == "person" || cell.kind == "place" {
                1.0
            } else {
                1.0 - 0.52 * cell.adaptation
            };
            let eff_sim = raw_sim * fatigue_damp;
            if eff_sim >= 0.34 {
                scored.push((idx, eff_sim, raw_sim));
            }
        }
        scored.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));

        let mut res = FabricResonance {
            prediction_error: (1.0 - best_raw_sim).clamp(0.0, 1.0),
            ..Default::default()
        };

        let mut direct_fired: Vec<(u64, f32)> = Vec::new();
        let mut person_fired_ids: Vec<u64> = Vec::new();

        for (idx, eff_sim, _raw_sim) in scored.into_iter().take(6) {
            let cell = &mut self.state.cells[idx];
            cell.activation = (cell.activation * 0.35 + eff_sim).clamp(0.0, 1.0);
            cell.vitality = (cell.vitality + 0.06 + cue_arousal * 0.05).clamp(0.0, 1.0);
            cell.fire_count = cell.fire_count.saturating_add(1);
            cell.last_fired_at = now_utc;

            if cell.last_fired_day.as_deref() != Some(today_key.as_str()) {
                cell.distinct_days = cell.distinct_days.saturating_add(1);
                cell.last_fired_day = Some(today_key.clone());
                // Real selection pressure: myelinate only pathways with genuine valence/meaning
                // (preserving both strong taste AND vivid grudges — never autopilot flat slop!)
                if !plasticity_locked
                    && (cell.valence >= 0.20 || (cell.distinct_days >= 2 && cell.valence.abs() >= 0.35))
                    && cell.adaptation < 0.50
                {
                    cell.myelination = (cell.myelination + 0.12).clamp(0.0, 1.0);
                }
            }

            // Local receptor adaptation (drives aesthetic eras & starves repetitive autopilot junk!)
            if !plasticity_locked && cell.kind != "person" && cell.kind != "place" && cell.kind != "intention" {
                cell.adaptation = (cell.adaptation + 0.11 * eff_sim).clamp(0.0, 0.95);
                if cell.adaptation >= 0.45 && cell.valence.abs() < 0.25 {
                    // Autopilot flat repetition actively demyelinates, loses vitality, & drains false tension!
                    cell.myelination = (cell.myelination - 0.05).clamp(0.0, 1.0);
                    cell.vitality = (cell.vitality - 0.04).clamp(0.05, 1.0);
                    cell.tension = (cell.tension * 0.80).clamp(0.0, 1.0);
                } else if cell.myelination >= 0.42 && cell.valence.abs() >= 0.35 && cell.kind != "person" {
                    // Deeply cared-about myelinated themes naturally accumulate multi-day open tension
                    cell.tension = (cell.tension + 0.07 * eff_sim).clamp(0.0, 0.95);
                }
            }

            // General Hebbian Reconsolidation + Active LTD:
            // Emotionally charged recall rewrites stored valence, propagates back to ActionValueField,
            // and when strongly negative applies Long-Term Depression (LTD) to outgoing motor/habit
            // pathways while keeping the grudge/warning memory itself vivid (and spiking creative tension)!
            if !plasticity_locked
                && cue_valence.abs() >= 0.22
                && (now_utc - cell.created_at).num_seconds() >= 45
            {
                let next_val = (cell.valence + 0.36 * (cue_valence - cell.valence)).clamp(-1.0, 1.0);
                if (next_val - cell.valence).abs() >= 0.04 {
                    cell.valence = next_val;
                    self.state.total_reconsolidations =
                        self.state.total_reconsolidations.saturating_add(1);
                    if cue_valence <= -0.28 {
                        // Active LTD: weaken habit edges & shave autopilot myelination, while keeping
                        // vitality & creative tension sharp so the lesson/grudge fuels better work!
                        for e in &mut cell.edges {
                            e.weight = (e.weight * 0.74).clamp(0.04, 1.0);
                        }
                        cell.edges.retain(|e| e.weight >= 0.10);
                        if cell.source_action.is_some() || cell.kind == "motor" {
                            cell.myelination = (cell.myelination * 0.75).clamp(0.0, 1.0);
                        }
                        cell.vitality = (cell.vitality + 0.10).clamp(0.0, 1.0);
                        if cell.myelination >= 0.25 || cell.kind == "taste" || cell.kind == "bridge" {
                            cell.tension = (cell.tension + 0.22).clamp(0.0, 0.95);
                        }
                    }
                    if let (Some(act), Some(st)) =
                        (cell.source_action.clone(), cell.source_state.clone())
                    {
                        res.reconsolidated_actions
                            .push((act, st, next_val as f64, cell.label.clone()));
                    }
                }
            }

            direct_fired.push((cell.id, cell.activation));
            if cell.kind == "person" {
                person_fired_ids.push(cell.id);
            }
            res.active_cell_ids.push(cell.id);
            res.top_labels.push(cell.label.clone());
        }

        // 2. One-hop Spreading Activation along sparse Hebbian edges (ToM + Associative + Prospective!)
        let mut spread_inputs: HashMap<u64, f32> = HashMap::new();
        let person_set: HashSet<u64> = person_fired_ids.iter().copied().collect();
        let mut person_neighbor_ids: HashSet<u64> = HashSet::new();

        for (src_id, src_act) in &direct_fired {
            if let Some(src) = self.state.cells.iter().find(|c| c.id == *src_id) {
                for edge in &src.edges {
                    let boost = src_act * edge.weight * (0.46 + 0.16 * src.myelination);
                    *spread_inputs.entry(edge.target_id).or_insert(0.0) += boost;
                    if person_set.contains(src_id) {
                        person_neighbor_ids.insert(edge.target_id);
                    }
                }
            }
        }

        for (target_id, boost) in spread_inputs {
            if let Some(cell) = self.state.cells.iter_mut().find(|c| c.id == target_id) {
                let damp = if cell.kind == "intention" || cell.kind == "person" || cell.kind == "place" {
                    1.0
                } else {
                    1.0 - 0.42 * cell.adaptation
                };
                cell.activation = (cell.activation + boost * damp).clamp(0.0, 1.0);
                if cell.activation >= 0.30 && !res.active_cell_ids.contains(&cell.id) {
                    res.active_cell_ids.push(cell.id);
                }
                if person_neighbor_ids.contains(&cell.id) && cell.kind != "person" {
                    res.relational_hits.push(cell.label.clone());
                }
            }
        }

        // 3. Check armed Prospective Memory cells (cue-triggered future intentions!)
        for cell in &mut self.state.cells {
            if let Some(ref mut m) = cell.motor {
                if m.kind == "intention" && m.armed && cell.activation >= 0.48 {
                    m.fires_count = m.fires_count.saturating_add(1);
                    m.armed = false; // Fires once cleanly; re-armable if repeated
                    cell.vitality = (cell.vitality + 0.15).clamp(0.0, 1.0);
                    res.triggered_intentions.push(cell.clone());
                }
            }
        }

        // 4. Hebbian co-firing wire-up among active cells
        if !plasticity_locked && res.active_cell_ids.len() >= 2 {
            let active_slice: Vec<u64> = res.active_cell_ids.iter().copied().take(6).collect();
            self.hebbian_wire_group(&active_slice, now_utc);
        }

        res
    }

    // =========================================================================
    // LAW 2: MITOSIS & PROTOTYPE FOLDING (The Hardware Factory!)
    // =========================================================================

    #[allow(clippy::too_many_arguments)]
    pub fn mitosis_or_fold(
        &mut self, cue_vec: &[f32], label: &str, kind: &str, key: Option<&str>,
        valence: f32, arousal: f32, source_action: Option<String>, source_state: Option<Vec<f64>>,
        motor: Option<MotorBinding>, now: DateTime<Utc>, plasticity_locked: bool,
    ) -> (u64, bool) {
        self.mitosis_or_fold_scoped(cue_vec, label, kind, key, None, valence, arousal, source_action, source_state, motor, now, plasticity_locked)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn mitosis_or_fold_scoped(
        &mut self, cue_vec: &[f32], label: &str, kind: &str, key: Option<&str>, channel_scope: Option<&str>,
        valence: f32, arousal: f32, source_action: Option<String>, source_state: Option<Vec<f64>>,
        motor: Option<MotorBinding>, now: DateTime<Utc>, plasticity_locked: bool,
    ) -> (u64, bool) {
        let clean_label: String = label.trim().chars().take(160).collect();
        let effective_label = if clean_label.is_empty() { kind.to_string() } else { clean_label };

        // Check canonical key match first, then high-resonance prototype folding within the same privacy scope
        let match_idx = if let Some(k) = key {
            self.state.cells.iter().position(|c| c.key.as_deref().is_some_and(|ck| ck.eq_ignore_ascii_case(k)))
        } else {
            self.state.cells.iter().enumerate()
                .filter(|(_, c)| c.kind == kind && c.key.is_none() && c.motor.is_none() == motor.is_none() && c.channel_scope.as_deref() == channel_scope)
                .map(|(i, c)| (i, Self::cosine_f32_i8(cue_vec, &c.centroid_q)))
                .filter(|(_, sim)| *sim >= 0.74)
                .max_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal))
                .map(|(i, _)| i)
        };

        if let Some(idx) = match_idx {
            let cell = &mut self.state.cells[idx];
            if !plasticity_locked {
                cell.centroid_q = Self::blend_centroid_q(&cell.centroid_q, cue_vec, 0.16);
                cell.valence = (cell.valence * 0.78 + valence * 0.22).clamp(-1.0, 1.0);
                cell.arousal = (cell.arousal * 0.78 + arousal * 0.22).clamp(0.0, 1.0);
                // Valence-gated myelination: genuine positive/meaningful resonance strengthens,
                // while satiated flat autopilot actually demyelinates!
                if cell.adaptation < 0.45 && (valence >= 0.20 || valence.abs() >= 0.42) {
                    cell.myelination = (cell.myelination + 0.05).clamp(0.0, 1.0);
                } else if cell.adaptation >= 0.45 && valence.abs() < 0.25 {
                    cell.myelination = (cell.myelination - 0.04).clamp(0.0, 1.0);
                }
                if motor.is_some() {
                    cell.motor = motor;
                }
                if source_action.is_some() {
                    cell.source_action = source_action;
                    cell.source_state = source_state;
                }
            }
            cell.activation = (cell.activation + 0.55).clamp(0.0, 1.0);
            cell.vitality = (cell.vitality + 0.10).clamp(0.0, 1.0);
            cell.fire_count = cell.fire_count.saturating_add(1);
            cell.last_fired_at = now;
            return (cell.id, false);
        }

        // Novel pattern → MITOSIS: birth a new cell in the Fabric!
        let id = self.state.next_id;
        self.state.next_id = self.state.next_id.saturating_add(1);
        let layer = match kind {
            "bridge" => 1,
            "skill" => 2,
            _ => 0,
        };
        let cell = PatternCell {
            id,
            kind: kind.to_string(),
            label: effective_label,
            key: key.map(|s| s.to_string()),
            centroid_q: Self::quantize_vec(cue_vec),
            layer,
            activation: if kind == "intention" { 0.0 } else { 0.82 },
            vitality: (0.58 + arousal * 0.28 + valence.abs() * 0.14).clamp(0.45, 1.0),
            adaptation: 0.0,
            myelination: if kind == "skill" || kind == "person" || kind == "place" { 0.35 } else { 0.08 },
            valence: valence.clamp(-1.0, 1.0),
            arousal: arousal.clamp(0.0, 1.0),
            tension: if kind == "bridge" { 0.62 } else { 0.0 },
            source_action,
            source_state,
            channel_scope: channel_scope.map(|s| s.to_string()),
            motor,
            edges: Vec::new(),
            distinct_days: 1,
            last_fired_day: Some(Local::now().format("%Y-%m-%d").to_string()),
            fire_count: 1,
            created_at: now,
            last_fired_at: now,
        };
        self.state.cells.push(cell);
        self.state.total_mitoses = self.state.total_mitoses.saturating_add(1);

        // Wire newly born cell to genuinely co-occurring cells (fired within ~20 min of `now`)
        let coactive: Vec<u64> = self
            .state
            .cells
            .iter()
            .filter(|c| {
                c.id != id
                    && c.activation >= 0.32
                    && (now - c.last_fired_at).num_minutes().abs() <= 20
            })
            .take(5)
            .map(|c| c.id)
            .collect();
        for other_id in coactive {
            self.strengthen_edge(id, other_id, 0.28);
        }

        // Enforce O(1) carrying capacity via competitive Apoptosis
        self.enforce_carrying_capacity();

        (id, true)
    }

    // =========================================================================
    // LAW 3: HEBBIAN PLASTICITY & SPARSE TOP-K SYNAPSES + CONJUNCTIVE META-BIRTH
    // =========================================================================

    pub fn strengthen_edge(&mut self, a: u64, b: u64, delta: f32) {
        if a == b || delta <= 0.0 {
            return;
        }
        for (src, dst) in [(a, b), (b, a)] {
            if let Some(cell) = self.state.cells.iter_mut().find(|c| c.id == src) {
                if let Some(edge) = cell.edges.iter_mut().find(|e| e.target_id == dst) {
                    edge.weight = (edge.weight + delta * (1.0 - edge.weight * 0.45)).clamp(0.05, 1.0);
                    edge.cofires = edge.cofires.saturating_add(1);
                } else {
                    cell.edges.push(FabricEdge {
                        target_id: dst,
                        weight: delta.clamp(0.08, 0.95),
                        cofires: 1,
                    });
                }
                cell.edges.sort_by(|x, y| {
                    y.weight
                        .partial_cmp(&x.weight)
                        .unwrap_or(std::cmp::Ordering::Equal)
                });
                if cell.edges.len() > MAX_EDGES_PER_CELL {
                    cell.edges.truncate(MAX_EDGES_PER_CELL);
                }
            }
        }
    }

    fn hebbian_wire_group(&mut self, active_ids: &[u64], now: DateTime<Utc>) {
        let mut conjunctive_candidate: Option<(u64, u64)> = None;
        for i in 0..active_ids.len() {
            for j in (i + 1)..active_ids.len() {
                let a = active_ids[i];
                let b = active_ids[j];
                self.strengthen_edge(a, b, 0.14);
                if conjunctive_candidate.is_none() {
                    if let Some(ca) = self.state.cells.iter().find(|c| c.id == a) {
                        if let Some(e) = ca.edges.iter().find(|e| e.target_id == b) {
                            if e.weight >= 0.68 && e.cofires >= 4 {
                                conjunctive_candidate = Some((a, b));
                            }
                        }
                    }
                }
            }
        }
        // Emergent Hierarchical Meta-Cell Mitosis: two strongly co-firing primary cells spawn a
        // Layer-1 conjunctive meta-cell combining both patterns!
        if let Some((a, b)) = conjunctive_candidate {
            let meta_key = format!("conj:{}:{}", a.min(b), a.max(b));
            let exists = self
                .state
                .cells
                .iter()
                .any(|c| c.key.as_deref() == Some(meta_key.as_str()));
            if !exists {
                let pair = (
                    self.state.cells.iter().find(|c| c.id == a).cloned(),
                    self.state.cells.iter().find(|c| c.id == b).cloned(),
                );
                if let (Some(ca), Some(cb)) = pair {
                    if ca.layer == 0 && cb.layer == 0 {
                        let va = Self::dequantize_vec(&ca.centroid_q);
                        let vb = Self::dequantize_vec(&cb.centroid_q);
                        let mut mid: Vec<f32> = va.iter().zip(vb.iter()).map(|(x, y)| x + y).collect();
                        AssociativeMemory::normalize(&mut mid);
                        let label = format!(
                            "{} × {}",
                            ca.label.chars().take(48).collect::<String>(),
                            cb.label.chars().take(48).collect::<String>()
                        );
                        let (meta_id, _) = self.mitosis_or_fold(
                            &mid,
                            &label,
                            "bridge",
                            Some(&meta_key),
                            (ca.valence + cb.valence) * 0.5,
                            (ca.arousal + cb.arousal) * 0.5,
                            None,
                            None,
                            None,
                            now,
                            false,
                        );
                        self.strengthen_edge(meta_id, a, 0.62);
                        self.strengthen_edge(meta_id, b, 0.62);
                    }
                }
            }
        }
    }

    // =========================================================================
    // LAW 4: APOPTOSIS (Competitive Carrying Capacity) & QUIET-STATE REM REPLAY
    // =========================================================================

    pub fn enforce_carrying_capacity(&mut self) {
        while self.state.cells.len() > MAX_CELLS {
            let victim_idx = self
                .state
                .cells
                .iter()
                .enumerate()
                .filter(|(_, c)| {
                    c.activation < 0.20
                        && !c.motor.as_ref().is_some_and(|m| m.armed || m.kind == "skill")
                        && c.key.as_deref() != Some("source:primary_user")
                })
                .min_by(|(_, a), (_, b)| {
                    let sa = a.vitality * 0.38 + a.myelination * 0.30 + a.valence.abs() * 0.16 + a.tension * 0.26;
                    let sb = b.vitality * 0.38 + b.myelination * 0.30 + b.valence.abs() * 0.16 + b.tension * 0.26;
                    sa.partial_cmp(&sb).unwrap_or(std::cmp::Ordering::Equal)
                })
                .map(|(i, _)| i);

            let Some(idx) = victim_idx else {
                break;
            };
            let dead_id = self.state.cells.swap_remove(idx).id;
            self.state.total_apoptose = self.state.total_apoptose.saturating_add(1);
            for cell in &mut self.state.cells {
                cell.edges.retain(|e| e.target_id != dead_id);
            }
        }
    }

    /// Quiet-State REM Counterfactual Replay (runs naturally when melatonin `quiet` is high):
    /// spontaneously co-fires 1 vivid recent cell with 1 distant memory cell to birth a
    /// cross-domain `bridge` cell without any hardcoded dream script!
    pub fn quiet_rem_replay(
        &mut self,
        quiet_level: f64,
        now: DateTime<Utc>,
    ) -> Option<(PatternCell, PatternCell, PatternCell)> {
        if quiet_level < 0.48 || self.state.cells.len() < 4 {
            return None;
        }
        if let Some(last) = self.state.last_rem_at {
            if (now - last) < ChronoDuration::minutes(90) {
                return None;
            }
        }

        // Pick 1 recent vivid cell (last 36h, highest emotional salience or arousal)
        let recent_a = self
            .state
            .cells
            .iter()
            .filter(|c| c.kind != "person" && (now - c.last_fired_at) <= ChronoDuration::hours(36))
            .max_by(|a, b| {
                let sa = a.valence.abs() * 0.6 + a.arousal * 0.4;
                let sb = b.valence.abs() * 0.6 + b.arousal * 0.4;
                sa.partial_cmp(&sb).unwrap_or(std::cmp::Ordering::Equal)
            })?
            .clone();

        // Pick 1 distant cell not already strongly wired (`weight >= 0.35`) to `recent_a`, preferring
        // moderate resonance (sweet spot for creative counterfactual bridges: not identical, not pure noise)
        let strongly_wired: HashSet<u64> = recent_a
            .edges
            .iter()
            .filter(|e| e.weight >= 0.35)
            .map(|e| e.target_id)
            .collect();
        let distant_b = self
            .state
            .cells
            .iter()
            .filter(|c| {
                c.id != recent_a.id
                    && c.kind != "person"
                    && !strongly_wired.contains(&c.id)
                    && (now - c.created_at) >= ChronoDuration::hours(6)
            })
            .max_by(|a, b| {
                let sim_a = Self::cosine_i8(&recent_a.centroid_q, &a.centroid_q);
                let sim_b = Self::cosine_i8(&recent_a.centroid_q, &b.centroid_q);
                // Peak score near similarity ~0.35 (unexpected yet meaningful bridge!)
                let score_a = 1.0 - (sim_a - 0.35).abs() + a.myelination * 0.25;
                let score_b = 1.0 - (sim_b - 0.35).abs() + b.myelination * 0.25;
                score_a
                    .partial_cmp(&score_b)
                    .unwrap_or(std::cmp::Ordering::Equal)
            })?
            .clone();

        let va = Self::dequantize_vec(&recent_a.centroid_q);
        let vb = Self::dequantize_vec(&distant_b.centroid_q);
        let mut mid: Vec<f32> = va.iter().zip(vb.iter()).map(|(x, y)| x + y).collect();
        AssociativeMemory::normalize(&mut mid);

        let bridge_key = format!("rem:{}:{}", recent_a.id.min(distant_b.id), recent_a.id.max(distant_b.id));
        let bridge_label = format!(
            "Bridge: {} ↔ {}",
            recent_a.label.chars().take(54).collect::<String>(),
            distant_b.label.chars().take(54).collect::<String>()
        );
        let (bridge_id, _) = self.mitosis_or_fold(
            &mid,
            &bridge_label,
            "bridge",
            Some(&bridge_key),
            ((recent_a.valence + distant_b.valence) * 0.5).clamp(-1.0, 1.0),
            0.55,
            None,
            None,
            None,
            now,
            false,
        );
        self.strengthen_edge(bridge_id, recent_a.id, 0.55);
        self.strengthen_edge(bridge_id, distant_b.id, 0.55);
        self.strengthen_edge(recent_a.id, distant_b.id, 0.34);
        self.state.last_rem_at = Some(now);

        // Synaptic Homeostasis (SHY) during sleep: gentle global synaptic downscaling so junk
        // unreinforced pathways starve & prune overnight, while genuine taste and vivid grudges
        // (high |valence| or myelination) endure!
        for cell in &mut self.state.cells {
            let scale = 0.93 + 0.05 * cell.myelination;
            for e in &mut cell.edges {
                e.weight *= scale;
            }
            cell.edges.retain(|e| e.weight >= 0.10);
            if cell.valence.abs() < 0.20 && cell.myelination < 0.30 && cell.activation < 0.15 {
                cell.vitality = (cell.vitality - 0.08).clamp(0.02, 1.0);
            }
            // Universal "use it or lose it" myelination atrophy: even strong tastes, habits,
            // and principles gradually soften across untouched sleep cycles unless lived
            // experience keeps renewing them.
            let dormant_hours = (now - cell.last_fired_at).num_seconds().max(0) as f32 / 3600.0;
            if dormant_hours >= 36.0 && cell.myelination > 0.04 {
                let atrophy = (0.03 * (dormant_hours / 48.0).clamp(0.5, 2.5)).min(0.12);
                cell.myelination = (cell.myelination * (1.0 - atrophy)).clamp(0.0, 1.0);
            }
        }
        self.enforce_carrying_capacity();

        // Give REM bridge cells genuine unresolved tension (multi-day creative pull surviving sleep!)
        if let Some(bc) = self.state.cells.iter_mut().find(|c| c.id == bridge_id) {
            bc.tension = (0.58 + (recent_a.valence.abs() + distant_b.valence.abs()) * 0.16).clamp(0.55, 0.90);
        }

        let bridge_cell = self.state.cells.iter().find(|c| c.id == bridge_id)?.clone();
        Some((recent_a, distant_b, bridge_cell))
    }

    pub fn record_rem_insight(
        &mut self,
        bridge_cell_id: u64,
        parent_a: &str,
        parent_b: &str,
        insight: &str,
        now: DateTime<Utc>,
    ) {
        let clean: String = insight.trim().chars().take(240).collect();
        if clean.is_empty() {
            return;
        }
        if let Some(cell) = self.state.cells.iter_mut().find(|c| c.id == bridge_cell_id) {
            cell.label = clean.chars().take(160).collect();
        }
        self.state.rem_bridges.push(RemBridgeRecord {
            cell_id: bridge_cell_id,
            parent_a_label: parent_a.chars().take(90).collect(),
            parent_b_label: parent_b.chars().take(90).collect(),
            insight: clean,
            created_at: now,
        });
        if self.state.rem_bridges.len() > 16 {
            let drop_n = self.state.rem_bridges.len() - 16;
            self.state.rem_bridges.drain(0..drop_n);
        }
    }

    // =========================================================================
    // PROSPECTIVE INTENTIONS (#3), MYELINATED SKILLS (#4) & DISARMING
    // =========================================================================

    pub fn arm_intention(
        &mut self,
        cue_text: &str,
        target: &str,
        payload: &str,
        now_local: DateTime<Local>,
        now_utc: DateTime<Utc>,
    ) -> u64 {
        // Encode ONLY the triggering sensory cue (not the payload!) so the real-world cue fires it cleanly
        let ctx = SensoryContextInput {
            text: cue_text.to_string(),
            valence: 0.25,
            arousal: 0.55,
            ..Default::default()
        };
        let vec = AssociativeMemory::encode_sensory_context(&ctx, now_local);
        let label = format!("When {cue_text} → {payload}");
        let key = format!(
            "intend:{}",
            crate::core::curiosity::CuriosityEngine::slugify(cue_text)
        );
        self.mitosis_or_fold(
            &vec,
            &label,
            "intention",
            Some(&key),
            0.25,
            0.55,
            None,
            None,
            Some(MotorBinding {
                kind: "intention".to_string(),
                target: target.to_string(),
                payload: payload.trim().chars().take(220).collect(),
                armed: true,
                fires_count: 0,
            }),
            now_utc,
            false,
        )
        .0
    }

    pub fn register_myelinated_skill(
        &mut self,
        slug: &str,
        description: &str,
        exec_path: &str,
        now_local: DateTime<Local>,
        now_utc: DateTime<Utc>,
    ) -> u64 {
        let ctx = SensoryContextInput {
            text: format!("{slug} {description}"),
            location_vibe: Some("studio".to_string()),
            valence: 0.55,
            arousal: 0.50,
            ..Default::default()
        };
        let vec = AssociativeMemory::encode_sensory_context(&ctx, now_local);
        let key = format!("skill:{slug}");
        let id = self
            .mitosis_or_fold(
                &vec,
                &format!("{slug}: {description}"),
                "skill",
                Some(&key),
                0.55,
                0.50,
                Some("build_studio".to_string()),
                None,
                Some(MotorBinding {
                    kind: "skill".to_string(),
                    target: slug.to_string(),
                    payload: exec_path.to_string(),
                    armed: true,
                    fires_count: 0,
                }),
                now_utc,
                false,
            )
            .0;
        if let Some(cell) = self.state.cells.iter_mut().find(|c| c.id == id) {
            cell.layer = 2;
            cell.myelination = (cell.myelination + 0.25).clamp(0.45, 1.0);
            cell.vitality = 0.92;
        }
        id
    }

    pub fn forget_cell(&mut self, cell_id: u64) -> bool {
        let before = self.state.cells.len();
        self.state.cells.retain(|c| c.id != cell_id);
        if self.state.cells.len() == before {
            return false;
        }
        for cell in &mut self.state.cells {
            cell.edges.retain(|e| e.target_id != cell_id);
        }
        self.state.rem_bridges.retain(|b| b.cell_id != cell_id);
        if self
            .state
            .day_horizon
            .as_ref()
            .is_some_and(|h| h.anchor_cell_id == Some(cell_id))
        {
            self.state.day_horizon = None;
        }
        true
    }

    // =========================================================================
    // ZEIGARNIK TENSION & MULTI-STEP FORWARD DAY-HORIZON SIMULATION (<1ms, 0 tokens)
    // =========================================================================

    /// Open or deepen a multi-day unresolved creative tension inside the Fabric (survives sleep cycles).
    pub fn open_tension(
        &mut self,
        label: &str,
        initial_tension: f32,
        now_local: DateTime<Local>,
        now_utc: DateTime<Utc>,
    ) -> u64 {
        let ctx = SensoryContextInput {
            text: label.to_string(),
            valence: 0.35,
            arousal: 0.65,
            ..Default::default()
        };
        let vec = AssociativeMemory::encode_sensory_context(&ctx, now_local);
        let (id, _) = self.mitosis_or_fold(
            &vec,
            label,
            "taste",
            None,
            0.35,
            0.65,
            None,
            None,
            None,
            now_utc,
            false,
        );
        if let Some(cell) = self.state.cells.iter_mut().find(|c| c.id == id) {
            cell.tension = cell.tension.max(initial_tension.clamp(0.35, 0.95));
            cell.vitality = cell.vitality.max(0.82);
            cell.myelination = cell.myelination.max(0.40);
        }
        id
    }

    /// Relieve only a *slice* of tension after a real Studio push (leaving multi-day pull alive
    /// instead of flattening every ambition into a 1-afternoon closed ticket!). If `spiked_risk`
    /// is true (messy/unfinished/risky realization), tension rises instead.
    pub fn update_tension_after_studio(&mut self, query_vec: &[f32], progressed: bool, spiked_risk: bool) {
        let best_idx = self
            .state
            .cells
            .iter()
            .enumerate()
            .filter(|(_, c)| c.tension >= 0.20)
            .map(|(i, c)| (i, Self::cosine_f32_i8(query_vec, &c.centroid_q)))
            .max_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal))
            .filter(|(_, sim)| *sim >= 0.30)
            .map(|(i, _)| i);
        if let Some(idx) = best_idx {
            let cell = &mut self.state.cells[idx];
            if spiked_risk {
                cell.tension = (cell.tension + 0.16).clamp(0.25, 0.95);
            } else if progressed {
                // Partial relief only: real obsessions retain tension across sleep cycles!
                cell.tension = (cell.tension * 0.78).clamp(0.0, 0.95);
                if cell.tension < 0.12 {
                    cell.tension = 0.0;
                }
            }
        }
    }

    /// Top open unresolved Zeigarnik tension cell in the Fabric (organic multi-day attractor).
    pub fn top_unresolved_tension(&self) -> Option<&PatternCell> {
        self.state
            .cells
            .iter()
            .filter(|c| c.tension >= 0.25 && c.kind != "person")
            .max_by(|a, b| {
                let sa = a.tension * 0.65 + a.vitality * 0.20 + a.myelination * 0.15;
                let sb = b.tension * 0.65 + b.vitality * 0.20 + b.myelination * 0.15;
                sa.partial_cmp(&sb).unwrap_or(std::cmp::Ordering::Equal)
            })
    }

}
