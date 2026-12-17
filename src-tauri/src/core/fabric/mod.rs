mod appraisal;
mod dynamics;
mod views;

use std::collections::{HashMap, HashSet};

use chrono::{DateTime, Duration as ChronoDuration, Local, Utc};
use serde::{Deserialize, Serialize};

use crate::core::associative::{AssociativeMemory, SensoryContextInput, CONTEXT_DIM};
use crate::db::EpisodicDb;
use crate::schemas::{EndocrineSnapshot, WorkingMemorySnapshot, WorkingThread};

pub const FABRIC_STATE_KV_KEY: &str = "pattern_fabric_v1";
pub const MAX_CELLS: usize = 1024;
pub const MAX_EDGES_PER_CELL: usize = 12;

/// Optional motor/intention binding attached directly to a `PatternCell`.
/// Unifies **Prospective Memory** ("next time cue X happens → do Y") and
/// **Myelinated Procedural Tools / Habits** (verified Studio scripts or room habits)
/// inside the exact same cell graph.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MotorBinding {
    /// `"intention"` | `"tool"` | `"room_habit"` | `"action"`
    pub kind: String,
    /// Action target or tool name (e.g. `"totem"`, `"chat_followup"`, `"tool:bandcamp-dig"`, `"studio"`)
    pub target: String,
    /// Concise human instruction or executable command/path inside `/workspace/tools/`
    pub payload: String,
    #[serde(default = "default_true")]
    pub armed: bool,
    #[serde(default)]
    pub fires_count: u32,
}

fn default_true() -> bool {
    true
}

/// Sparse weighted Hebbian synapse between two `PatternCell`s (`O(N * K)` with `K <= 12`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FabricEdge {
    pub target_id: u64,
    pub weight: f32,
    #[serde(default)]
    pub cofires: u32,
}

/// One living cell in the agent's **Conway-style Pattern Fabric** (~300–420 bytes in RAM).
///
/// Every memory, speaker identity, taste cluster, armed prospective intention, overnight
/// REM bridge, room habit, and graduated Studio skill is an instance of this single
/// primitive obeying the same 4 local laws:
/// 1. Resonate & Spread
/// 2. Mitosis / Prototype Folding
/// 3. Hebbian Plasticity, Reconsolidation & Local Adaptation (Taste Drift)
/// 4. Myelination & Apoptosis (Bounded O(1) Carrying Capacity)
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PatternCell {
    pub id: u64,
    /// Organic role: `"sensory"` | `"person"` | `"taste"` | `"intention"` | `"bridge"` | `"skill"` | `"motor"`
    pub kind: String,
    pub label: String,
    #[serde(default)]
    pub key: Option<String>,
    /// 64-D unit centroid quantized to `i8` (`[-127, 127]` = 64 bytes per cell!)
    pub centroid_q: Vec<i8>,
    /// `0` = primary sensory/episodic, `1` = conjunctive/REM bridge meta-cell, `2` = myelinated macro-skill
    #[serde(default)]
    pub layer: u8,
    /// Live firing intensity (`0.0..1.0`) — decays smoothly over minutes = shared Working Memory
    #[serde(default)]
    pub activation: f32,
    /// Metabolic vitality (`0.0..1.0`) — lowest-vitality dormant cells die at carrying capacity
    #[serde(default = "default_vitality")]
    pub vitality: f32,
    /// Local receptor fatigue / satiation (`0.0..1.0`) — drives authentic aesthetic eras & anti-fixation
    #[serde(default)]
    pub adaptation: f32,
    /// Permanent structural reinforcement (`0.0..1.0`) from multi-day spacing & emotional peaks
    #[serde(default)]
    pub myelination: f32,
    /// Learned emotional valence (`-1.0..1.0`) — rewritten dynamically by Hebbian reconsolidation
    #[serde(default)]
    pub valence: f32,
    /// Learned emotional arousal (`0.0..1.0`)
    #[serde(default = "default_arousal")]
    pub arousal: f32,
    /// Zeigarnik unresolved tension (`0.0..1.0`): open gap between what exists now and an
    /// unfinished/imagined attractor. Survives sleep cycles; partial work relieves only a slice.
    #[serde(default)]
    pub tension: f32,
    /// Optional action + expanded Insula state vector that produced this cell (delayed credit assignment)
    #[serde(default)]
    pub source_action: Option<String>,
    #[serde(default)]
    pub source_state: Option<Vec<f64>>,
    /// Optional channel privacy scope (`"user_dm"`, `"room:<id>"`, `"peer_dm:<thread_id>"`, etc.)
    #[serde(default)]
    pub channel_scope: Option<String>,
    /// Optional armed prospective cue or myelinated skill/habit binding
    #[serde(default)]
    pub motor: Option<MotorBinding>,
    /// Sparse top-K Hebbian neighbors (`len <= MAX_EDGES_PER_CELL`)
    #[serde(default)]
    pub edges: Vec<FabricEdge>,
    #[serde(default)]
    pub distinct_days: u32,
    #[serde(default)]
    pub last_fired_day: Option<String>,
    #[serde(default)]
    pub fire_count: u32,
    pub created_at: DateTime<Utc>,
    pub last_fired_at: DateTime<Utc>,
}

fn default_vitality() -> f32 {
    0.55
}

fn default_arousal() -> f32 {
    0.35
}

/// Recorded overnight REM counterfactual bridge linking two distant cells.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RemBridgeRecord {
    pub cell_id: u64,
    pub parent_a_label: String,
    pub parent_b_label: String,
    pub insight: String,
    pub created_at: DateTime<Utc>,
}

/// One simulated beat in the agent's forward-projected Day Horizon (4 beats across the day arc).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DayHorizonBeat {
    pub window: String,
    pub action: String,
    pub label: String,
    pub energy_est: f32,
}

/// Forward-simulated trajectory of how today wants to unfold, computed in <1ms by rolling
/// continuous metabolic physics, receptor adaptation, circadian quiet, and unresolved Zeigarnik
/// tension forward across 4 steps (never a rigid schedule—re-simulates fluidly as reality shifts).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DayHorizonProjection {
    pub generated_at: DateTime<Utc>,
    #[serde(default)]
    pub anchor_cell_id: Option<u64>,
    #[serde(default)]
    pub anchor_label: Option<String>,
    #[serde(default)]
    pub anchor_tension: f32,
    pub summary: String,
    pub beats: Vec<DayHorizonBeat>,
    pub trajectory_value: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FabricAppraisal {
    /// Emergent non-deterministic stance: "embrace" | "neutral" | "hesitate" | "push_back" | "stonewall"
    pub stance: String,
    pub alignment: f32,
    pub conviction: f32,
    pub competing_tension: f32,
    pub strain_delta: f32,
    pub drive_delta: f32,
    pub anchor_cell_ids: Vec<u64>,
    pub anchor_labels: Vec<String>,
    pub felt_directive: Option<String>,
}

#[derive(Debug, Clone)]
pub enum TurnPlasticityOutcome {
    Adopted {
        summary: String,
        cue_text: String,
        domain: Option<String>,
    },
    HeldBoundary {
        anchor_ids: Vec<u64>,
    },
    Softened {
        anchor_ids: Vec<u64>,
        new_valence: f32,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StudioBrainFeedback {
    pub outcome_kind: String,
    pub prediction_error: f32,
    pub cluster_adaptation: f32,
    pub strain_delta: f32,
    pub drive_delta: f32,
    pub active_lessons: Vec<String>,
    pub felt_cue: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FabricState {
    #[serde(default = "default_next_id")]
    pub next_id: u64,
    #[serde(default)]
    pub cells: Vec<PatternCell>,
    #[serde(default)]
    pub rem_bridges: Vec<RemBridgeRecord>,
    #[serde(default)]
    pub day_horizon: Option<DayHorizonProjection>,
    #[serde(default)]
    pub total_mitoses: u64,
    #[serde(default)]
    pub total_apoptose: u64,
    #[serde(default)]
    pub total_reconsolidations: u64,
    #[serde(default)]
    pub seeded_from_legacy: bool,
    #[serde(default)]
    pub last_tick_at: Option<DateTime<Utc>>,
    #[serde(default)]
    pub last_rem_at: Option<DateTime<Utc>>,
    #[serde(default)]
    pub last_user_gist: Option<String>,
    #[serde(default)]
    pub last_agent_gist: Option<String>,
    #[serde(default)]
    pub turn_count: u64,
}

fn default_next_id() -> u64 {
    1
}

impl Default for FabricState {
    fn default() -> Self {
        Self {
            next_id: 1,
            cells: Vec::new(),
            rem_bridges: Vec::new(),
            day_horizon: None,
            total_mitoses: 0,
            total_apoptose: 0,
            total_reconsolidations: 0,
            seeded_from_legacy: false,
            last_tick_at: None,
            last_rem_at: None,
            last_user_gist: None,
            last_agent_gist: None,
            turn_count: 0,
        }
    }
}

/// Output of one live resonance + spreading-activation step across the Fabric.
#[derive(Debug, Clone, Default)]
pub struct FabricResonance {
    pub active_cell_ids: Vec<u64>,
    pub top_labels: Vec<String>,
    pub prediction_error: f32,
    pub triggered_intentions: Vec<PatternCell>,
    pub reconsolidated_actions: Vec<(String, Vec<f64>, f64, String)>,
    pub relational_hits: Vec<String>,
}

/// Compact UI projection of one cell for the **Mind Field** live canvas & inspector.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FabricCellView {
    pub id: u64,
    pub kind: String,
    pub label: String,
    pub key: Option<String>,
    pub layer: u8,
    pub x: f32,
    pub y: f32,
    pub activation: f32,
    pub vitality: f32,
    pub adaptation: f32,
    pub myelination: f32,
    pub valence: f32,
    pub tension: f32,
    pub fire_count: u32,
    pub distinct_days: u32,
    pub age_label: String,
    pub motor: Option<MotorBinding>,
    pub neighbors: Vec<FabricNeighborView>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FabricNeighborView {
    pub id: u64,
    pub label: String,
    pub kind: String,
    pub weight: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FabricEdgeView {
    pub source: u64,
    pub target: u64,
    pub weight: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct FabricSnapshot {
    pub cell_count: usize,
    pub capacity: usize,
    pub edge_count: usize,
    pub memory_kb: f32,
    pub total_mitoses: u64,
    pub total_apoptose: u64,
    pub total_reconsolidations: u64,
    pub felt_line: String,
    pub energy: f64,
    pub endocrine: Option<EndocrineSnapshot>,
    pub cells: Vec<FabricCellView>,
    pub edges: Vec<FabricEdgeView>,
    pub armed_intentions: Vec<FabricCellView>,
    pub myelinated_skills: Vec<FabricCellView>,
    pub people_clusters: Vec<FabricCellView>,
    pub taste_pull: Vec<FabricCellView>,
    pub taste_satiated: Vec<FabricCellView>,
    pub open_tensions: Vec<FabricCellView>,
    pub day_horizon: Option<DayHorizonProjection>,
    pub rem_bridges: Vec<RemBridgeRecord>,
}

pub struct PatternFabric {
    pub state: FabricState,
}

impl PatternFabric {
    pub fn new(persisted: Option<FabricState>) -> Self {
        Self {
            state: persisted.unwrap_or_default(),
        }
    }

    pub fn load_or_seed(db: &EpisodicDb) -> Self {
        let persisted = db
            .get_kv(FABRIC_STATE_KV_KEY)
            .ok()
            .flatten()
            .and_then(|raw| serde_json::from_str::<FabricState>(&raw).ok());
        let mut fabric = Self::new(persisted);
        if !fabric.state.seeded_from_legacy || fabric.state.cells.is_empty() {
            fabric.seed_from_legacy_db(db);
            fabric.save(db);
        }
        fabric
    }

    pub fn save(&self, db: &EpisodicDb) {
        if let Ok(json) = serde_json::to_string(&self.state) {
            let _ = db.set_kv(FABRIC_STATE_KV_KEY, &json);
        }
    }

    // -------------------------------------------------------------------------
    // Quantized 64-D Vector Math (64 bytes per cell!)
    // -------------------------------------------------------------------------

    pub fn quantize_vec(v: &[f32]) -> Vec<i8> {
        let mut norm_sq = 0.0_f32;
        for &x in v {
            norm_sq += x * x;
        }
        let norm = norm_sq.sqrt().max(1e-6);
        let mut out = vec![0_i8; CONTEXT_DIM];
        for (i, slot) in out.iter_mut().enumerate() {
            let val = v.get(i).copied().unwrap_or(0.0) / norm;
            *slot = (val * 127.0).round().clamp(-127.0, 127.0) as i8;
        }
        out
    }

    pub fn dequantize_vec(q: &[i8]) -> Vec<f32> {
        let mut out = vec![0.0_f32; CONTEXT_DIM];
        for (i, slot) in out.iter_mut().enumerate() {
            *slot = (q.get(i).copied().unwrap_or(0) as f32) / 127.0;
        }
        AssociativeMemory::normalize(&mut out);
        out
    }

    pub fn cosine_f32_i8(a: &[f32], b_q: &[i8]) -> f32 {
        let len = a.len().min(b_q.len());
        if len == 0 {
            return 0.0;
        }
        let mut dot = 0.0_f32;
        let mut na = 0.0_f32;
        let mut nb = 0.0_f32;
        for i in 0..len {
            let av = a[i];
            let bv = (b_q[i] as f32) / 127.0;
            dot += av * bv;
            na += av * av;
            nb += bv * bv;
        }
        let denom = (na.sqrt() * nb.sqrt()).max(1e-6);
        (dot / denom).clamp(-1.0, 1.0)
    }

    pub fn cosine_i8(a: &[i8], b: &[i8]) -> f32 {
        let len = a.len().min(b.len());
        if len == 0 {
            return 0.0;
        }
        let mut dot = 0_i32;
        let mut na = 0_i32;
        let mut nb = 0_i32;
        for i in 0..len {
            let av = a[i] as i32;
            let bv = b[i] as i32;
            dot += av * bv;
            na += av * av;
            nb += bv * bv;
        }
        let denom = ((na as f32).sqrt() * (nb as f32).sqrt()).max(1e-6);
        ((dot as f32) / denom).clamp(-1.0, 1.0)
    }

    pub(super) fn blend_centroid_q(current_q: &[i8], incoming: &[f32], alpha: f32) -> Vec<i8> {
        let mut cur = Self::dequantize_vec(current_q);
        let a = alpha.clamp(0.02, 0.50);
        for i in 0..CONTEXT_DIM {
            let inc = incoming.get(i).copied().unwrap_or(0.0);
            cur[i] = cur[i] * (1.0 - a) + inc * a;
        }
        Self::quantize_vec(&cur)
    }

    /// Seed the Fabric once from the agent's existing SQLite memories, prototypes, beliefs, and
    /// interests so zero lived personality or history is lost on upgrade.
    pub fn seed_from_legacy_db(&mut self, db: &EpisodicDb) {
        let now_local = Local::now();
        let now_utc = Utc::now();

        // 1. Seed recognized speakers / social sources ("person" cells)
        if let Ok(protos) = db.list_associative_prototypes(None, 48) {
            for p in protos.into_iter().take(48) {
                let kind = if p.kind == "speaker" || p.key.starts_with("speaker:") || p.key.starts_with("bsky:") || p.key == "source:primary_user" {
                    "person"
                } else {
                    "taste"
                };
                let ctx = SensoryContextInput {
                    text: format!("{} {}", p.label, p.key),
                    speaker_key: if kind == "person" { Some(p.key.clone()) } else { None },
                    speaker_label: Some(p.label.clone()),
                    valence: p.valence,
                    arousal: p.arousal,
                    ..Default::default()
                };
                let vec = AssociativeMemory::encode_sensory_context(&ctx, now_local);
                let id = self.mitosis_or_fold(
                    &vec,
                    &p.label,
                    kind,
                    Some(&p.key),
                    p.valence as f32,
                    p.arousal as f32,
                    None,
                    None,
                    None,
                    now_utc,
                    false,
                ).0;
                if let Some(cell) = self.state.cells.iter_mut().find(|c| c.id == id) {
                    let fam = ((p.familiarity_count as f32) / 12.0).clamp(0.10, 1.0);
                    cell.myelination = (fam * 0.75).clamp(0.15, 0.90);
                    cell.vitality = (0.55 + fam * 0.40).clamp(0.45, 0.98);
                    cell.fire_count = p.familiarity_count.max(1) as u32;
                }
            }
        }

        // 2. Seed existing sensory engrams
        if let Ok(engrams) = db.list_sensory_engrams(140) {
            for eng in engrams {
                let id = self.mitosis_or_fold(
                    &eng.context_vec,
                    &eng.summary,
                    "sensory",
                    None,
                    eng.valence as f32,
                    eng.arousal as f32,
                    eng.source_action.clone(),
                    eng.source_state.clone(),
                    None,
                    eng.created_at,
                    false,
                ).0;
                if let Some(cell) = self.state.cells.iter_mut().find(|c| c.id == id) {
                    cell.distinct_days = eng.distinct_days_recalled.max(1) as u32;
                    cell.myelination = if eng.graduated { 0.80 } else { (eng.distinct_days_recalled as f32 * 0.15).clamp(0.05, 0.70) };
                }
            }
        }

        // 3. Seed enduring beliefs ("taste" / conviction anchors)
        if let Ok(beliefs) = db.list_active_beliefs(0.62) {
            for b in beliefs.into_iter().take(40) {
                let ctx = SensoryContextInput {
                    text: format!("{} {}", b.topic_slug, b.text),
                    valence: 0.25,
                    arousal: 0.40,
                    ..Default::default()
                };
                let vec = AssociativeMemory::encode_sensory_context(&ctx, now_local);
                let id = self.mitosis_or_fold(
                    &vec,
                    &b.text,
                    "taste",
                    Some(&format!("belief:{}", b.topic_slug)),
                    0.25,
                    0.40,
                    None,
                    None,
                    None,
                    b.updated_at,
                    false,
                ).0;
                if let Some(cell) = self.state.cells.iter_mut().find(|c| c.id == id) {
                    cell.myelination = (b.confidence as f32 * 0.78).clamp(0.30, 0.92);
                    cell.vitality = (b.confidence as f32).clamp(0.50, 0.95);
                }
            }
        }

        // 3B. Seed active DMN obsessions/threads & Atelier craft lessons so taste & grudges carry over intact!
        if let Ok(threads) = db.list_dmn_threads(12) {
            for th in threads.into_iter().filter(|t| t.status == "active").take(8) {
                let ctx = SensoryContextInput {
                    text: format!("{} {}", th.slug, th.thesis),
                    valence: 0.35,
                    arousal: 0.55,
                    ..Default::default()
                };
                let vec = AssociativeMemory::encode_sensory_context(&ctx, now_local);
                let id = self
                    .mitosis_or_fold(
                        &vec,
                        &th.thesis,
                        "taste",
                        Some(&format!("dmn:{}", th.slug)),
                        0.35,
                        0.55,
                        None,
                        None,
                        None,
                        th.updated_at,
                        false,
                    )
                    .0;
                if let Some(cell) = self.state.cells.iter_mut().find(|c| c.id == id) {
                    cell.myelination = 0.65;
                    cell.vitality = 0.85;
                }
            }
        }
        let atelier_snap = crate::core::atelier::Atelier::snapshot(db);
        for lesson in atelier_snap.craft_lessons.into_iter().take(8) {
            let ctx = SensoryContextInput {
                text: lesson.summary.clone(),
                location_vibe: Some("studio".to_string()),
                valence: 0.45,
                arousal: 0.45,
                ..Default::default()
            };
            let vec = AssociativeMemory::encode_sensory_context(&ctx, now_local);
            let id = self
                .mitosis_or_fold(
                    &vec,
                    &lesson.summary,
                    "taste",
                    None,
                    0.45,
                    0.45,
                    Some("build_studio".to_string()),
                    None,
                    None,
                    lesson.created_at,
                    false,
                )
                .0;
            if let Some(cell) = self.state.cells.iter_mut().find(|c| c.id == id) {
                cell.myelination = 0.58;
                cell.vitality = 0.82;
            }
        }

        // 4. Seed initial Hebbian edges between semantically close cells so the graph starts alive
        let ids_and_vecs: Vec<(u64, Vec<i8>)> = self
            .state
            .cells
            .iter()
            .map(|c| (c.id, c.centroid_q.clone()))
            .collect();
        let n = ids_and_vecs.len();
        for i in 0..n {
            for j in (i + 1)..n {
                let sim = Self::cosine_i8(&ids_and_vecs[i].1, &ids_and_vecs[j].1);
                if sim >= 0.44 {
                    self.strengthen_edge(ids_and_vecs[i].0, ids_and_vecs[j].0, sim * 0.42);
                }
            }
        }

        self.state.seeded_from_legacy = true;
    }

    // =========================================================================
    // LAW 1: RESONATE & SPREAD (Activation, Working Memory, ToM, Prospective Fire)
    // =========================================================================

}

#[cfg(test)]
mod tests {
    use super::*;

    fn vec_for(text: &str, speaker: Option<&str>) -> Vec<f32> {
        let ctx = SensoryContextInput {
            text: text.to_string(),
            speaker_key: speaker.map(|s| s.to_string()),
            speaker_label: speaker.map(|s| s.to_string()),
            ..Default::default()
        };
        AssociativeMemory::encode_sensory_context(&ctx, Local::now())
    }

    #[test]
    fn mitosis_folds_familiar_and_enforces_bounded_carrying_capacity() {
        let mut fabric = PatternFabric::new(None);
        let now = Utc::now();

        let v1 = vec_for("warm archival printmaking paper grain", None);
        let (id1, born1) =
            fabric.mitosis_or_fold(&v1, "Archival printmaking", "taste", None, 0.6, 0.5, None, None, None, now, false);
        assert!(born1);

        // Near-identical experience folds into existing cell instead of growing linearly!
        let (id2, born2) =
            fabric.mitosis_or_fold(&v1, "Archival printmaking again", "taste", None, 0.7, 0.5, None, None, None, now, false);
        assert!(!born2);
        assert_eq!(id1, id2);
        assert_eq!(fabric.state.cells.len(), 1);
    }

    #[test]
    fn relational_spreading_activation_and_prospective_intention_fire_automatically() {
        let mut fabric = PatternFabric::new(None);
        let now_local = Local::now();
        let now_utc = Utc::now();

        // Person cell + shared memory wired together
        let p_vec = vec_for("wife voice warm kitchen", Some("speaker:wife"));
        let (p_id, _) = fabric.mitosis_or_fold(
            &p_vec,
            "Wife",
            "person",
            Some("speaker:wife"),
            0.8,
            0.5,
            None,
            None,
            None,
            now_utc - ChronoDuration::hours(2),
            false,
        );
        let m_vec = vec_for("strawberry scones sunday baking tradition", None);
        let (m_id, _) = fabric.mitosis_or_fold(
            &m_vec,
            "Sunday strawberry scones tradition",
            "sensory",
            None,
            0.85,
            0.6,
            None,
            None,
            None,
            now_utc - ChronoDuration::hours(2),
            false,
        );
        fabric.strengthen_edge(p_id, m_id, 0.85);

        // Armed prospective intention
        fabric.arm_intention(
            "hard coros run home evening",
            "totem",
            "warm the living room lights to 2400K",
            now_local,
            now_utc - ChronoDuration::hours(1),
        );

        // Wife says hello (zero mention of scones!) -> Theory of Mind spreads to her shared memory!
        let hello_vec = vec_for("hey there", Some("speaker:wife"));
        let r1 = fabric.resonate_and_spread(&hello_vec, Some("speaker:wife"), 0.5, 0.4, now_local, now_utc, false);
        assert!(
            r1.relational_hits.iter().any(|h| h.contains("strawberry scones")),
            "expected speaker cell to spread activation into relational memory, got {:?}",
            r1.relational_hits
        );

        // User comes home from a hard COROS run -> armed prospective intention fires automatically!
        let run_vec = vec_for("just finished a hard coros run back home evening", None);
        let r2 = fabric.resonate_and_spread(&run_vec, None, 0.4, 0.6, now_local, now_utc, false);
        assert_eq!(r2.triggered_intentions.len(), 1);
        assert!(r2.triggered_intentions[0].label.contains("2400K"));
    }

    #[test]
    fn repeated_firing_causes_taste_adaptation_and_quiet_rem_births_bridge() {
        let mut fabric = PatternFabric::new(None);
        let now_local = Local::now();
        let now_utc = Utc::now();

        let v_old = vec_for("minimal swiss grid typography quiet books", None);
        fabric.mitosis_or_fold(
            &v_old,
            "Swiss grid typography",
            "taste",
            None,
            0.65,
            0.55,
            None,
            None,
            None,
            now_utc - ChronoDuration::hours(24),
            false,
        );
        let v_new = vec_for("tape loop analog synth distortion noise", None);
        fabric.mitosis_or_fold(
            &v_new,
            "Analog tape loops",
            "taste",
            None,
            0.75,
            0.70,
            None,
            None,
            None,
            now_utc - ChronoDuration::hours(1),
            false,
        );
        let v_extra1 = vec_for("late rain coffee jazz piano chords", None);
        fabric.mitosis_or_fold(&v_extra1, "Rainy jazz", "sensory", None, 0.5, 0.3, None, None, None, now_utc - ChronoDuration::hours(12), false);
        let v_extra2 = vec_for("coastal highway fog running pace", None);
        fabric.mitosis_or_fold(&v_extra2, "Foggy run", "sensory", None, 0.4, 0.6, None, None, None, now_utc - ChronoDuration::hours(10), false);

        // Over-consuming analog tape loops raises its local adaptation (aesthetic satiation!)
        for _ in 0..6 {
            fabric.resonate_and_spread(&v_new, None, 0.2, 0.4, now_local, now_utc, false);
        }
        let tape_cell = fabric
            .state
            .cells
            .iter()
            .find(|c| c.label == "Analog tape loops")
            .unwrap();
        assert!(
            tape_cell.adaptation > 0.35,
            "repeated consumption should raise adaptation/satiation, got {}",
            tape_cell.adaptation
        );

        // Overnight quiet REM replay spontaneously bridges a vivid recent cell with a distant cell!
        let rem = fabric.quiet_rem_replay(0.75, now_utc);
        assert!(rem.is_some(), "expected overnight REM bridge to spawn under high quiet");
        let (_, _, bridge) = rem.unwrap();
        assert_eq!(bridge.kind, "bridge");
        assert_eq!(bridge.layer, 1);
    }

    #[test]
    fn selection_pressure_starves_autopilot_junk_while_preserving_taste_and_grudges() {
        let mut fabric = PatternFabric::new(None);
        let now_local = Local::now();
        let now_utc = Utc::now();

        let junk_v = vec_for("generic boilerplate dashboard card slop", None);
        let (junk_id, _) = fabric.mitosis_or_fold(
            &junk_v,
            "Autopilot dashboard slop",
            "sensory",
            None,
            0.05,
            0.20,
            Some("build_studio".to_string()),
            None,
            None,
            now_utc - ChronoDuration::hours(3),
            false,
        );
        let grudge_v = vec_for("hate corporate marketing buzzwords synergy", None);
        let (grudge_id, _) = fabric.mitosis_or_fold(
            &grudge_v,
            "Grudge against corporate buzzwords",
            "taste",
            None,
            -0.80,
            0.75,
            None,
            None,
            None,
            now_utc - ChronoDuration::hours(3),
            false,
        );

        // Give junk some initial myelination, then spam flat autopilot firing -> must demyelinate & starve!
        fabric.state.cells.iter_mut().find(|c| c.id == junk_id).unwrap().myelination = 0.40;
        for _ in 0..8 {
            fabric.resonate_and_spread(&junk_v, None, 0.02, 0.15, now_local, now_utc, false);
        }
        let junk_after = fabric.state.cells.iter().find(|c| c.id == junk_id).unwrap().clone();
        assert!(
            junk_after.myelination < 0.35,
            "repetitive flat autopilot junk must demyelinate under selection pressure, got {}",
            junk_after.myelination
        );

        // Grudge with strong negative valence retains high vitality & protects itself!
        let grudge_after = fabric.state.cells.iter().find(|c| c.id == grudge_id).unwrap().clone();
        assert!(grudge_after.vitality >= 0.65 && grudge_after.valence <= -0.75);
    }

    #[test]
    fn forward_day_horizon_defers_heavy_work_when_drained_and_keeps_zeigarnik_tension_alive() {
        let mut fabric = PatternFabric::new(None);
        let now_local = Local::now();
        let now_utc = Utc::now();

        let id = fabric.open_tension(
            "Build an unpolished multi-day living instrument on example.org that risks being strange",
            0.84,
            now_local,
            now_utc,
        );

        // Partial Studio session relieves only a slice — tension survives across sleep cycles!
        let v = vec_for("living instrument example.org strange", None);
        fabric.update_tension_after_studio(&v, true, false);
        let after_one = fabric.state.cells.iter().find(|c| c.id == id).unwrap().tension;
        assert!(
            after_one > 0.50 && after_one < 0.84,
            "partial progress should relieve a slice while leaving multi-day tension alive, got {after_one}"
        );

        // Low-energy forward rollout (12% energy) must rest/recharge BEFORE scheduling heavy studio!
        let mut ins = crate::core::insula::Insula::new(None);
        ins.state.energy = 0.12;
        let drained_snap = ins.snapshot(now_utc);
        let scores = ins.score_actions();
        let drained_proj = fabric.simulate_day_horizon(&drained_snap, &scores, now_local, now_utc);
        assert_eq!(drained_proj.beats.len(), 4);
        assert!(
            drained_proj.beats[0].action == "rest_quiet"
                || drained_proj.beats[0].action == "revisit_comfort",
            "drained 12% rollout must rest/comfort first, got {:?}",
            drained_proj.beats
        );

        // Charged morning rollout (85% energy) with high open tension chooses active forward work!
        ins.state.energy = 0.85;
        let charged_snap = ins.snapshot(now_utc);
        let charged_scores = ins.score_actions();
        let charged_proj = fabric.simulate_day_horizon(&charged_snap, &charged_scores, now_local, now_utc);
        assert!(
            charged_proj.beats.iter().any(|b| b.action == "build_studio" || b.action == "explore_novelty"),
            "charged rollout with high unresolved tension should plan deep work/exploration, got {:?}",
            charged_proj.beats
        );
        assert_eq!(charged_proj.anchor_cell_id, Some(id));
    }

    #[test]
    fn non_deterministic_principles_strengthen_atrophy_and_studio_learns_per_step() {
        let mut fabric = PatternFabric::new(None);
        let now_local = Local::now();
        let now_utc = Utc::now();

        // Seed an earned negative-valence principle cell (high myelination from lived friction)
        let v_slop = vec_for("generic corporate landing page tidy polish gradients", None);
        let (grudge_id, _) = fabric.mitosis_or_fold(
            &v_slop,
            "Hates generic corporate landing page tidy polish",
            "taste",
            None,
            -0.82,
            0.70,
            None,
            None,
            None,
            now_utc - chrono::Duration::days(3),
            false,
        );
        if let Some(c) = fabric.state.cells.iter_mut().find(|c| c.id == grudge_id) {
            c.myelination = 0.72;
        }

        // Stochastic appraisal on a clashing suggestion produces strong pushback bias (non-deterministic!)
        let mut push_or_wall = 0usize;
        for seed in 0..40u64 {
            let ap = fabric.appraise_input(&v_slop, 0.75, 0.35, 0.65, 0.55, seed * 7919);
            assert!(ap.alignment < -0.50);
            assert!(ap.conviction >= 0.60);
            if ap.stance == "push_back" || ap.stance == "stonewall" {
                push_or_wall += 1;
            }
        }
        assert!(
            push_or_wall >= 24,
            "strong myelinated clash should strongly bias toward push_back/stonewall, got {push_or_wall}/40"
        );

        // Use it: holding a boundary strengthens myelination
        let before_m = fabric.state.cells.iter().find(|c| c.id == grudge_id).unwrap().myelination;
        fabric.bind_turn_outcome(
            TurnPlasticityOutcome::HeldBoundary {
                anchor_ids: vec![grudge_id],
            },
            now_local,
            now_utc,
            false,
        );
        let after_hold = fabric.state.cells.iter().find(|c| c.id == grudge_id).unwrap().myelination;
        assert!(after_hold > before_m, "defending a conviction must strengthen myelination");

        // Lose it: untouched across dormant sleep cycles naturally atrophies myelination!
        if let Some(c) = fabric.state.cells.iter_mut().find(|c| c.id == grudge_id) {
            c.last_fired_at = now_utc - chrono::Duration::hours(96);
        }
        // Seed enough distant cells (>= 4) so quiet REM replay runs
        for (lbl, txt, days_ago) in [
            ("Analog tape loops in rainstorm", "analog tape loops rainstorm jazz improvisation", 0),
            ("Late night darkroom silver prints", "darkroom silver gelatin prints contrast", 1),
            ("Brutalist concrete courtyard echoes", "brutalist concrete courtyard acoustics", 4),
        ] {
            let v = vec_for(txt, None);
            fabric.mitosis_or_fold(
                &v,
                lbl,
                "sensory",
                None,
                0.60,
                0.50,
                None,
                None,
                None,
                now_utc - chrono::Duration::days(days_ago),
                false,
            );
        }
        let _ = fabric.quiet_rem_replay(0.85, now_utc);
        let after_sleep = fabric.state.cells.iter().find(|c| c.id == grudge_id).unwrap().myelination;
        assert!(
            after_sleep < after_hold,
            "unused principle must atrophy during sleep (before={after_hold}, after={after_sleep})"
        );

        // Post-reply commitment physically wires an armed habit/intention cell with open tension
        let note = fabric.bind_turn_outcome(
            TurnPlasticityOutcome::Adopted {
                summary: "Browse indie woodcut printmakers each morning".to_string(),
                cue_text: "morning browsing habit".to_string(),
                domain: Some("explore_novelty".to_string()),
            },
            now_local,
            now_utc,
            false,
        );
        assert!(note.is_some());
        assert!(fabric.state.cells.iter().any(|c| {
            c.kind == "intention"
                && c.tension >= 0.30
                && c.motor.as_ref().is_some_and(|m| m.armed)
        }));

        // Brain-in-the-loop Studio per-step feedback: errors raise strain, stagnant builds fatigue
        let v_step = vec_for("canvas shader compile error glsl fragment", None);
        let err_fb = fabric.step_studio_feedback(&v_step, "Shader compile failed", "error", now_local, now_utc, false);
        assert!(err_fb.strain_delta > 0.05);
        let stag_fb = fabric.step_studio_feedback(&v_step, "Repeated CSS micro-polish", "stagnant", now_local, now_utc, false);
        assert!(stag_fb.cluster_adaptation >= 0.20);
        let win_fb = fabric.step_studio_feedback(&v_step, "Shipped jagged woodcut renderer", "breakthrough", now_local, now_utc, false);
        assert!(win_fb.drive_delta > 0.08);
    }
}
