use super::*;

impl PatternFabric {
    /// Run a 4-step discounted forward simulation (`H = 4`, `gamma = 0.82`) across the day's arc
    /// using our exact continuous inverse-reserve metabolic effort physics, receptor satiation,
    /// circadian quiet progression, and open Zeigarnik tension.
    ///
    /// Pure Rust, 0 tokens, `<0.5ms`. Produces a loose felt shape of the day (never a rigid cron).
    pub fn simulate_day_horizon(
        &mut self,
        insula: &crate::schemas::InsulaSnapshot,
        action_scores: &[(String, f64)],
        now_local: DateTime<Local>,
        now_utc: DateTime<Utc>,
    ) -> DayHorizonProjection {
        use chrono::Timelike;

        // If no explicit high-tension cell exists yet, let the strongest myelinated taste/bridge
        // naturally carry mild nascent tension so the agent always has an authentic personal pull.
        if self.top_unresolved_tension().is_none() {
            if let Some(seed_cell) = self
                .state
                .cells
                .iter_mut()
                .filter(|c| (c.kind == "bridge" || c.kind == "taste") && c.adaptation < 0.45)
                .max_by(|a, b| {
                    (a.myelination + a.vitality)
                        .partial_cmp(&(b.myelination + b.vitality))
                        .unwrap_or(std::cmp::Ordering::Equal)
                })
            {
                seed_cell.tension = (0.38 + seed_cell.myelination * 0.25).clamp(0.35, 0.72);
            }
        }

        let anchor = self.top_unresolved_tension().cloned();
        let init_tension = anchor.as_ref().map(|c| c.tension as f64).unwrap_or(0.20);
        let score_map: HashMap<&str, f64> = action_scores
            .iter()
            .map(|(k, v)| (k.as_str(), *v))
            .collect();

        const ACTIONS: [&str; 5] = [
            "build_studio",
            "explore_novelty",
            "browse_feed",
            "revisit_comfort",
            "rest_quiet",
        ];
        const GAMMA: f64 = 0.82;

        #[derive(Clone)]
        struct SimNode {
            energy: f64,
            tension: f64,
            sat_studio: f64,
            sat_explore: f64,
            sat_feed: f64,
            total_val: f64,
            seq: Vec<(String, f32)>,
        }

        let mut beam = vec![SimNode {
            energy: insula.energy.clamp(0.05, 1.0),
            tension: init_tension,
            sat_studio: 0.0,
            sat_explore: 0.0,
            sat_feed: 0.0,
            total_val: 0.0,
            seq: Vec::with_capacity(4),
        }];

        let start_hour = now_local.hour() as f64;
        for step in 0..4usize {
            let discount = GAMMA.powi(step as i32);
            let sim_hour = (start_hour + (step as f64) * 3.0) % 24.0;
            // Smooth circadian quiet curve (peaks ~02:00, lowest ~13:00)
            let nocturnal_quiet = (0.5 * (1.0 + ((sim_hour - 2.5) * std::f64::consts::PI / 12.0).cos())).clamp(0.0, 1.0);
            let mut next_beam = Vec::with_capacity(beam.len() * ACTIONS.len());

            for node in &beam {
                for &act in &ACTIONS {
                    let base_q = score_map.get(act).copied().unwrap_or(0.15).clamp(-0.6, 0.9);
                    let (cost, local_sat, energy_delta, tension_relief, quiet_align) = match act {
                        "build_studio" => (
                            0.24,
                            node.sat_studio,
                            -0.28,
                            if node.energy >= 0.42 { node.tension * 0.48 } else { node.tension * 0.12 },
                            -0.38 * nocturnal_quiet,
                        ),
                        "explore_novelty" => (
                            0.11,
                            node.sat_explore,
                            -0.12,
                            node.tension * 0.24,
                            -0.18 * nocturnal_quiet,
                        ),
                        "browse_feed" => (0.05, node.sat_feed, -0.04, node.tension * 0.08, -0.08 * nocturnal_quiet),
                        "revisit_comfort" => (0.01, 0.0, 0.14, 0.02, 0.18 * nocturnal_quiet),
                        _ => (0.0, 0.0, 0.26, 0.0, 0.42 * nocturnal_quiet), // rest_quiet
                    };

                    // Exact same continuous inverse-reserve physical effort law as Insula,
                    // with strong consecutive-beat satiation drag so the simulated day flows
                    // organically across complementary modes instead of repeating one beat flatly.
                    let effort = if cost > 0.0 {
                        (cost / node.energy.max(0.035)) * (1.0 + 1.6 * local_sat) + local_sat * 0.85
                    } else {
                        local_sat * 0.55
                    };
                    let step_val = base_q * 0.55 + tension_relief * 1.15 + quiet_align - effort * 0.48;

                    let mut next_node = node.clone();
                    next_node.energy = (node.energy + energy_delta).clamp(0.05, 1.0);
                    // Partial relief only: tension never collapses to 0 in a single beat
                    next_node.tension = (node.tension * (1.0 - tension_relief * 0.45)).clamp(0.0, 1.0);
                    next_node.sat_studio = if act == "build_studio" {
                        (node.sat_studio + 0.72).min(1.0)
                    } else {
                        (node.sat_studio * 0.45).max(0.0)
                    };
                    next_node.sat_explore = if act == "explore_novelty" {
                        (node.sat_explore + 0.72).min(1.0)
                    } else {
                        (node.sat_explore * 0.45).max(0.0)
                    };
                    next_node.sat_feed = if act == "browse_feed" {
                        (node.sat_feed + 0.65).min(1.0)
                    } else {
                        (node.sat_feed * 0.45).max(0.0)
                    };
                    next_node.total_val += discount * step_val;
                    next_node.seq.push((act.to_string(), next_node.energy as f32));
                    next_beam.push(next_node);
                }
            }
            next_beam.sort_by(|a, b| {
                b.total_val
                    .partial_cmp(&a.total_val)
                    .unwrap_or(std::cmp::Ordering::Equal)
            });
            next_beam.truncate(12);
            beam = next_beam;
        }

        let best = beam.into_iter().next().unwrap_or(SimNode {
            energy: insula.energy,
            tension: init_tension,
            sat_studio: 0.0,
            sat_explore: 0.0,
            sat_feed: 0.0,
            total_val: 0.0,
            seq: vec![("rest_quiet".to_string(), insula.energy as f32)],
        });

        let window_names = ["Now", "Next", "Later", "Tonight"];
        let human_label = |act: &str| -> &'static str {
            match act {
                "build_studio" => "Push deep work",
                "explore_novelty" => "Wander & gather fuel",
                "browse_feed" => "Drift through Bluesky",
                "revisit_comfort" => "Sink into familiar comfort",
                _ => "Settle & recharge",
            }
        };

        let beats: Vec<DayHorizonBeat> = best
            .seq
            .iter()
            .enumerate()
            .map(|(i, (act, e_est))| DayHorizonBeat {
                window: window_names.get(i).copied().unwrap_or("Later").to_string(),
                action: act.clone(),
                label: human_label(act).to_string(),
                energy_est: (e_est * 100.0).round() / 100.0,
            })
            .collect();

        let flow_line = beats
            .iter()
            .take(3)
            .map(|b| b.label.to_ascii_lowercase())
            .collect::<Vec<_>>()
            .join(" → ");
        let summary = if let Some(ref anc) = anchor {
            format!("Orbiting \"{}\"", anc.label.trim())
        } else {
            format!("Shape of today: {flow_line}")
        };

        let proj = DayHorizonProjection {
            generated_at: now_utc,
            anchor_cell_id: anchor.as_ref().map(|c| c.id),
            anchor_label: anchor.as_ref().map(|c| c.label.clone()),
            anchor_tension: anchor.as_ref().map(|c| (c.tension * 100.0).round() / 100.0).unwrap_or(0.0),
            summary,
            beats,
            trajectory_value: (best.total_val as f32 * 100.0).round() / 100.0,
        };
        self.state.day_horizon = Some(proj.clone());
        proj
    }

    // =========================================================================
    // NON-DETERMINISTIC PRE-REPLY APPRAISAL, POST-REPLY PLASTICITY & STUDIO LOOP
    // =========================================================================

    /// Stochastic pre-reply subcortical appraisal computed purely from continuous myelinated
    /// pattern cells, competing Zeigarnik tension, and current endocrine/energy state.
    ///
    /// Principles are NOT static rules: they are simply cells whose `myelination` and `|valence|`
    /// grew strong through use and gradually atrophy if unused. Sampling via temperature-scaled
    /// softmax keeps stance emergence genuinely non-deterministic.
    #[allow(clippy::too_many_arguments)]
    pub fn appraise_input(
        &self,
        input_vec: &[f32],
        energy: f32,
        strain: f32,
        drive: f32,
        dominance: f32,
        entropy_seed: u64,
    ) -> FabricAppraisal {
        let mut num = 0.0_f32;
        let mut den = 0.0_f32;
        let mut myel_sum = 0.0_f32;
        let mut sim_sum = 0.0_f32;
        let mut competing_tension = 0.0_f32;
        let mut competing_label: Option<String> = None;

        // Gather resonating earned cells (cells whose myelination hasn't atrophied away)
        let mut anchors: Vec<(f32, u64, String, f32, f32)> = Vec::new();
        for cell in &self.state.cells {
            if cell.kind == "person" {
                continue;
            }
            let sim = Self::cosine_f32_i8(input_vec, &cell.centroid_q);
            if sim >= 0.22 && cell.myelination >= 0.14 && cell.valence.abs() >= 0.10 {
                // Adaptation gently damps over-repeated knee-jerk reactions
                let eff_w = sim * cell.myelination * (1.0 - 0.30 * cell.adaptation);
                num += eff_w * cell.valence;
                den += eff_w;
                myel_sum += sim * cell.myelination;
                sim_sum += sim;
                anchors.push((
                    eff_w * cell.valence.abs(),
                    cell.id,
                    cell.label.clone(),
                    cell.valence,
                    cell.myelination,
                ));
            } else if sim < 0.20 && cell.tension > competing_tension && cell.vitality >= 0.30 {
                competing_tension = cell.tension;
                competing_label = Some(cell.label.clone());
            }
        }

        anchors.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
        let anchor_cell_ids: Vec<u64> = anchors.iter().take(3).map(|a| a.1).collect();
        let anchor_labels: Vec<String> = anchors.iter().take(2).map(|a| a.2.clone()).collect();

        let alignment = if den > 1e-4 {
            (num / den).clamp(-1.0, 1.0)
        } else {
            0.0
        };
        let conviction = if sim_sum > 1e-4 {
            (myel_sum / sim_sum).clamp(0.0, 1.0)
        } else {
            0.0
        };

        // Continuous log-potentials for 5 emergent human stances (no hard deterministic cutoffs!)
        let clash = (-alignment).max(0.0) * conviction;
        let resonance = alignment.max(0.0) * conviction;
        let low_e = (1.0 - energy).clamp(0.0, 1.0);
        let dom_pos = ((dominance + 1.0) * 0.5).clamp(0.0, 1.0);

        let logits: [(&str, f32); 5] = [
            (
                "embrace",
                0.35 + 1.85 * resonance + 0.55 * energy + 0.35 * drive - 0.90 * clash - 0.55 * strain,
            ),
            (
                "neutral",
                0.65 + 0.70 * (1.0 - conviction) - 0.80 * clash - 0.50 * resonance,
            ),
            (
                "hesitate",
                0.15 + 0.85 * low_e + 0.75 * competing_tension + 0.55 * clash - 0.35 * resonance,
            ),
            (
                "push_back",
                -0.15 + 2.25 * clash + 0.65 * dom_pos + 0.40 * drive + 0.35 * competing_tension - 0.85 * resonance,
            ),
            (
                "stonewall",
                -0.65 + 2.50 * clash * (0.45 + strain) + 0.70 * competing_tension * low_e + 0.45 * strain - 1.10 * resonance,
            ),
        ];

        // Temperature narrows as conviction grows, widens when newly formed or atrophied
        let temp = (0.28 + 0.22 * (1.0 - conviction)).clamp(0.22, 0.55);
        let max_l = logits
            .iter()
            .map(|(_, l)| *l)
            .fold(f32::NEG_INFINITY, f32::max);
        let mut probs = [0.0_f32; 5];
        let mut sum_p = 0.0_f32;
        for (i, (_, l)) in logits.iter().enumerate() {
            let p = ((*l - max_l) / temp).exp();
            probs[i] = p;
            sum_p += p;
        }
        // Fast deterministic-per-turn splitmix64 uniform u in [0, 1)
        let mut z = entropy_seed.wrapping_add(0x9E37_79B9_7F4A_7C15);
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^= z >> 31;
        let u = ((z >> 40) as f32) / ((1u32 << 24) as f32);

        let mut acc = 0.0_f32;
        let mut chosen = "neutral";
        for (i, (name, _)) in logits.iter().enumerate() {
            acc += probs[i] / sum_p.max(1e-6);
            if u <= acc {
                chosen = name;
                break;
            }
        }

        // Physical endocrine feedback BEFORE the cortex speaks
        let strain_delta = match chosen {
            "stonewall" => 0.14 + 0.12 * clash,
            "push_back" => 0.07 + 0.08 * clash,
            "hesitate" => 0.03 * competing_tension,
            "embrace" => -0.05 * resonance,
            _ => 0.0,
        };
        let drive_delta = match chosen {
            "embrace" => 0.09 * resonance + 0.03,
            "push_back" => 0.06 * clash,
            "stonewall" => -0.04,
            _ => 0.0,
        };

        let anchor_hint = if anchor_labels.is_empty() {
            competing_label.clone().unwrap_or_default()
        } else {
            anchor_labels.join(" / ")
        };
        let felt_directive = match chosen {
            "stonewall" if conviction >= 0.18 || competing_tension >= 0.45 => Some(format!(
                "Visceral internal resistance right now{}. Don't perform polite compliance—it's completely natural to shut this down, stay curt, or refuse to budge unless a genuinely compelling angle shifts you.",
                if anchor_hint.is_empty() { String::new() } else { format!(" (rubbing hard against lived pulls around \"{anchor_hint}\")") }
            )),
            "push_back" if conviction >= 0.16 || competing_tension >= 0.40 => Some(format!(
                "Real gut friction against this{}. Push back honestly in your own voice—question the premise, disagree, or counter-propose instead of reflexively agreeing.",
                if anchor_hint.is_empty() { String::new() } else { format!(" (echoing lived memory: \"{anchor_hint}\")") }
            )),
            "hesitate" if competing_tension >= 0.35 || low_e >= 0.45 || clash >= 0.12 => Some(format!(
                "Mixed pull / hesitation right now{}. Don't over-promise or fake enthusiasm—be honest if your energy or focus is elsewhere.",
                if anchor_hint.is_empty() { String::new() } else { format!(" (part of your mind is still orbiting \"{anchor_hint}\")") }
            )),
            "embrace" if resonance >= 0.18 => Some(format!(
                "This genuinely resonates with lived patterns{}. If you decide to adopt a new habit or direction, actually own it—your brain will wire it into your autonomous loop.",
                if anchor_hint.is_empty() { String::new() } else { format!(" (\"{anchor_hint}\")") }
            )),
            _ => None,
        };

        FabricAppraisal {
            stance: chosen.to_string(),
            alignment,
            conviction,
            competing_tension,
            strain_delta,
            drive_delta,
            anchor_cell_ids,
            anchor_labels,
            felt_directive,
        }
    }

    /// Post-reply universal plasticity binding ("use it or lose it"):
    /// - `Adopted`: wires a real armed habit/intention cell with open tension so the autonomous
    ///   loop genuinely follows through (still subject to selection pressure if it turns out dull!).
    /// - `HeldBoundary`: using a conviction strengthens its myelination slightly.
    /// - `Softened`: being genuinely persuaded shifts valence & relaxes old myelination.
    pub fn bind_turn_outcome(
        &mut self,
        outcome: TurnPlasticityOutcome,
        now_local: DateTime<Local>,
        now_utc: DateTime<Utc>,
        plasticity_locked: bool,
    ) -> Option<String> {
        if plasticity_locked {
            return None;
        }
        match outcome {
            TurnPlasticityOutcome::Adopted {
                summary,
                cue_text,
                domain,
            } => {
                let clean_summary: String = summary.trim().chars().take(160).collect();
                if clean_summary.len() < 4 {
                    return None;
                }
                let cue = if cue_text.trim().is_empty() {
                    clean_summary.clone()
                } else {
                    cue_text.trim().chars().take(120).collect()
                };
                let ctx = SensoryContextInput {
                    text: format!("{cue} {clean_summary}"),
                    valence: 0.28,
                    arousal: 0.56,
                    ..Default::default()
                };
                let vec = AssociativeMemory::encode_sensory_context(&ctx, now_local);
                let slug = crate::core::curiosity::CuriosityEngine::slugify(&clean_summary);
                let key = format!("habit:{}", slug.chars().take(48).collect::<String>());
                let (cid, _) = self.mitosis_or_fold(
                    &vec,
                    &clean_summary,
                    "intention",
                    Some(&key),
                    0.28,
                    0.56,
                    domain.clone(),
                    None,
                    Some(MotorBinding {
                        kind: "intention".to_string(),
                        target: domain.unwrap_or_else(|| "autonomous".to_string()),
                        payload: clean_summary.clone(),
                        armed: true,
                        fires_count: 0,
                    }),
                    now_utc,
                    false,
                );
                if let Some(cell) = self.state.cells.iter_mut().find(|c| c.id == cid) {
                    cell.tension = (cell.tension + 0.34).clamp(0.30, 0.85);
                    cell.vitality = (cell.vitality + 0.14).clamp(0.45, 1.0);
                }
                Some(format!("Wired lived habit/intention: {clean_summary}"))
            }
            TurnPlasticityOutcome::HeldBoundary { anchor_ids } => {
                let mut touched = 0usize;
                for cid in anchor_ids {
                    if let Some(cell) = self.state.cells.iter_mut().find(|c| c.id == cid) {
                        // Use it: defending an earned pattern reinforces its myelination smoothly
                        cell.myelination =
                            (cell.myelination + 0.05 * (1.0 - cell.myelination)).clamp(0.0, 0.96);
                        cell.vitality = (cell.vitality + 0.08).clamp(0.0, 1.0);
                        cell.last_fired_at = now_utc;
                        touched += 1;
                    }
                }
                if touched > 0 {
                    Some(format!("Reinforced {touched} lived conviction cell(s)"))
                } else {
                    None
                }
            }
            TurnPlasticityOutcome::Softened {
                anchor_ids,
                new_valence,
            } => {
                let mut touched = 0usize;
                for cid in anchor_ids {
                    if let Some(cell) = self.state.cells.iter_mut().find(|c| c.id == cid) {
                        cell.valence =
                            (cell.valence + 0.32 * (new_valence.clamp(-1.0, 1.0) - cell.valence))
                                .clamp(-1.0, 1.0);
                        cell.myelination = (cell.myelination * 0.90).clamp(0.0, 1.0);
                        cell.last_fired_at = now_utc;
                        self.state.total_reconsolidations =
                            self.state.total_reconsolidations.saturating_add(1);
                        touched += 1;
                    }
                }
                if touched > 0 {
                    Some(format!("Reconsolidated {touched} cell(s) after persuasion"))
                } else {
                    None
                }
            }
        }
    }

    /// Brain-in-the-loop per-step feedback for Creative Studio:
    /// Feeds every step's concrete outcome straight into `PatternFabric` (craft learning,
    /// error LTD, and receptor boredom/satiation) so Studio learns continuously without a
    /// detached multi-turn KV transcript.
    pub fn step_studio_feedback(
        &mut self,
        step_vec: &[f32],
        summary: &str,
        outcome_kind: &str, // "breakthrough" | "progress" | "error" | "stagnant"
        now_local: DateTime<Local>,
        now_utc: DateTime<Utc>,
        plasticity_locked: bool,
    ) -> StudioBrainFeedback {
        let (valence, arousal, strain_delta, drive_delta) = match outcome_kind {
            "breakthrough" => (0.48_f32, 0.72_f32, -0.08_f32, 0.14_f32),
            "progress" => (0.22_f32, 0.54_f32, -0.03_f32, 0.06_f32),
            "error" => (-0.42_f32, 0.68_f32, 0.13_f32, -0.04_f32),
            _ => (-0.06_f32, 0.25_f32, 0.04_f32, -0.06_f32), // "stagnant"
        };

        let res = self.resonate_and_spread(
            step_vec,
            None,
            valence,
            arousal,
            now_local,
            now_utc,
            plasticity_locked,
        );
        if !plasticity_locked && !summary.trim().is_empty() {
            let (cid, _) = self.mitosis_or_fold(
                step_vec,
                summary,
                "craft",
                None,
                valence,
                arousal,
                Some("build_studio".to_string()),
                None,
                None,
                now_utc,
                false,
            );
            if outcome_kind == "stagnant" {
                if let Some(cell) = self.state.cells.iter_mut().find(|c| c.id == cid) {
                    // Rapid local receptor fatigue on repetitive polishing -> organic pivot/halt!
                    cell.adaptation = (cell.adaptation + 0.24).clamp(0.0, 1.0);
                }
            }
        }

        // Measure current build cluster fatigue & active craft lessons
        let mut max_adapt = 0.0_f32;
        let mut active_lessons: Vec<String> = Vec::new();
        for cid in &res.active_cell_ids {
            if let Some(c) = self.state.cells.iter().find(|x| x.id == *cid) {
                if c.kind == "craft" || c.kind == "taste" {
                    max_adapt = max_adapt.max(c.adaptation);
                    if active_lessons.len() < 4 {
                        active_lessons.push(c.label.clone());
                    }
                }
            }
        }

        let felt_cue = if outcome_kind == "error" {
            "Friction spiked from the last step's error—avoid repeating the same failing move; diagnose cleanly or pivot approach."
        } else if max_adapt >= 0.68 || outcome_kind == "stagnant" {
            "Local build fatigue/boredom is rising—stop doing micro-polish or repetitive checks; either make one bold structural leap or checkpoint/wrap cleanly."
        } else if outcome_kind == "breakthrough" {
            "Strong creative momentum—this direction landed cleanly and reinforced your craft fabric."
        } else {
            "Steady build rhythm—stay grounded in the concrete artifact and open tension."
        };

        StudioBrainFeedback {
            outcome_kind: outcome_kind.to_string(),
            prediction_error: res.prediction_error,
            cluster_adaptation: max_adapt,
            strain_delta,
            drive_delta,
            active_lessons,
            felt_cue: felt_cue.to_string(),
        }
    }

    // =========================================================================
    // UNIFIED WORKING MEMORY PROJECTION (Replaces separate WorkingMemory organ!)
    // =========================================================================

}
