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

/// Sparse weighted Hebbian + directed causal synapse between two `PatternCell`s (`O(N * K)` with `K <= 12`).
///
/// Unifies associative recall (`weight`, `cofires`) with causal world-modeling (`causal_strength`,
/// `predicted_valence_delta`, `predicted_energy_delta`, `reliability`, `via_motor`) inside the
/// exact same edge struct so reasoning (forward rollout) and skill welding emerge from one graph.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FabricEdge {
    pub target_id: u64,
    pub weight: f32,
    #[serde(default)]
    pub cofires: u32,
    /// Directed temporal/causal transition strength (`source -> target`, `0.0..1.0`).
    #[serde(default)]
    pub causal_strength: f32,
    /// Learned expected somatic valence shift when traversing `source -> target` (`-1.0..1.0`).
    #[serde(default)]
    pub predicted_valence_delta: f32,
    /// Learned expected metabolic energy shift (`-1.0..1.0`).
    #[serde(default)]
    pub predicted_energy_delta: f32,
    /// Prediction accuracy EMA (`0.0..1.0`): low surprise raises reliability; high surprise lowers it.
    #[serde(default = "default_edge_reliability")]
    pub reliability: f32,
    /// Optional motor actuator that bridged `source -> target` (e.g. `"articulate"`, `"studio"`, `"story"`, `"totem"`).
    #[serde(default)]
    pub via_motor: Option<String>,
}

fn default_edge_reliability() -> f32 {
    0.5
}

/// One living cell in Mote's **Conway-style Pattern Fabric** (~300–420 bytes in RAM).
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

/// One simulated beat in Mote's forward-projected Day Horizon (4 beats across the day arc).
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

/// One candidate 2–3 hop trajectory simulated in `<1 ms` across directed causal edges.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RolloutBranch {
    pub motor: String,
    pub expected_value: f32,
    pub predicted_valence_delta: f32,
    pub predicted_energy_delta: f32,
    pub reliability: f32,
    pub path_labels: Vec<String>,
}

/// Result of updating directed causal edges after an observed `prev -> motor -> next` transition.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CausalTransitionReport {
    pub edges_updated: usize,
    pub mean_surprise: f32,
    pub welded_skill: Option<String>,
}

/// Result of running Broca's draft utterance back through Wernicke into `PatternFabric`
/// (the re-entrant self-audition tether).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SelfAuditionResult {
    pub surprise: f32,
    pub should_revise: bool,
    pub fake_compliance_detected: bool,
    #[serde(default)]
    pub repetitive_echo_detected: bool,
    pub principle_clash: Option<String>,
    pub newly_sparked_atoms: Vec<String>,
    pub revised_stance: Option<String>,
}

/// The committed pre-verbal **Decision Packet** produced by Subcore's Living Core BEFORE Broca
/// generates a single word. Broca's sole job is to articulate this packet (and optionally bounce
/// once across the re-entrant self-audition tether if putting it into words triggers surprise).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DecisionPacket {
    pub timestamp: DateTime<Utc>,
    /// Committed stance: `"embrace" | "neutral" | "hesitate" | "push_back" | "stonewall"`
    pub stance: String,
    pub alignment: f32,
    pub conviction: f32,
    pub rollout_score: f32,
    pub predicted_valence_delta: f32,
    /// Motor actions the brain already committed/executed (never left to LLM XML tags).
    #[serde(default)]
    pub committed_actions: Vec<String>,
    /// Myelinated procedural skill chain matched by current activation, if any.
    #[serde(default)]
    pub matched_skill: Option<String>,
    /// Exact 3–6 grounded memories, principles, sensory facts, or cells Broca may express.
    #[serde(default)]
    pub grounded_atoms: Vec<String>,
    /// Anchor principle/memory labels driving stance friction or resonance.
    #[serde(default)]
    pub anchor_labels: Vec<String>,
    /// Unresolved multi-day tension currently pulling the agent.
    #[serde(default)]
    pub open_tension: Option<String>,
    /// Live Endocrine + Insula felt tone.
    pub felt_tone: String,
    /// Directive distilled from stance + rollout + any self-audition revision.
    #[serde(default)]
    pub directive: Option<String>,
    /// Top simulated rollout trajectories (visible in the Decision Packet inspector).
    #[serde(default)]
    pub rollout_branches: Vec<RolloutBranch>,
    /// Re-entrant tether diagnostics (populated after Broca self-audition).
    #[serde(default)]
    pub tether_revisions: u8,
    #[serde(default)]
    pub self_audition_surprise: f32,
    #[serde(default)]
    pub self_audition_note: Option<String>,
    #[serde(default)]
    pub broca_backend: String,
    #[serde(default)]
    pub latency_ms: u64,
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
    /// True once all existing cells have been migrated into Wernicke's unified 64-D neural space.
    #[serde(default)]
    pub wernicke_space_aligned: bool,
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
            wernicke_space_aligned: false,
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

    fn blend_centroid_q(current_q: &[i8], incoming: &[f32], alpha: f32) -> Vec<i8> {
        let mut cur = Self::dequantize_vec(current_q);
        let a = alpha.clamp(0.02, 0.50);
        for i in 0..CONTEXT_DIM {
            let inc = incoming.get(i).copied().unwrap_or(0.0);
            cur[i] = cur[i] * (1.0 - a) + inc * a;
        }
        Self::quantize_vec(&cur)
    }

    /// Seed the Fabric once from Mote's existing SQLite memories, prototypes, beliefs, and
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
            // Adaptation/satiation smoothly mutes over-consumed clusters (never blocking armed intentions or speakers)
            let fatigue_damp = if cell.kind == "intention" || cell.kind == "person" {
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
            if !plasticity_locked && cell.kind != "person" && cell.kind != "intention" {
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
                let damp = if cell.kind == "intention" || cell.kind == "person" {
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
        &mut self,
        cue_vec: &[f32],
        label: &str,
        kind: &str,
        key: Option<&str>,
        valence: f32,
        arousal: f32,
        source_action: Option<String>,
        source_state: Option<Vec<f64>>,
        motor: Option<MotorBinding>,
        now: DateTime<Utc>,
        plasticity_locked: bool,
    ) -> (u64, bool) {
        let clean_label: String = label.trim().chars().take(160).collect();
        let effective_label = if clean_label.is_empty() {
            kind.to_string()
        } else {
            clean_label
        };

        // Check canonical key match first, then high-resonance prototype folding
        let match_idx = if let Some(k) = key {
            self.state
                .cells
                .iter()
                .position(|c| c.key.as_deref().is_some_and(|ck| ck.eq_ignore_ascii_case(k)))
        } else {
            self.state
                .cells
                .iter()
                .enumerate()
                .filter(|(_, c)| c.kind == kind && c.key.is_none() && c.motor.is_none() == motor.is_none())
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
            myelination: if kind == "skill" || kind == "person" { 0.35 } else { 0.08 },
            valence: valence.clamp(-1.0, 1.0),
            arousal: arousal.clamp(0.0, 1.0),
            tension: if kind == "bridge" { 0.62 } else { 0.0 },
            source_action,
            source_state,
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
                        causal_strength: 0.0,
                        predicted_valence_delta: 0.0,
                        predicted_energy_delta: 0.0,
                        reliability: 0.5,
                        via_motor: None,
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
        // Also weld any repeatedly-winning directed causal chains into myelinated Skill cells
        let _ = self.weld_myelinated_skills(now);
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
        // naturally carry mild nascent tension so Mote always has an authentic personal pull.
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

    // =========================================================================
    // UNIFIED CORE: DIRECTED CAUSAL EDGES, FORWARD ROLLOUT, SKILL WELDING,
    // PRE-VERBAL DECISION PACKET & RE-ENTRANT SELF-AUDITION TETHER
    // =========================================================================

    /// Update directed causal edges (`prev_ids --[via_motor]--> next_ids`) from a real observed
    /// state transition, computing online prediction error (surprise) and adjusting edge reliability.
    #[allow(clippy::too_many_arguments)]
    pub fn observe_causal_transition(
        &mut self,
        prev_ids: &[u64],
        next_ids: &[u64],
        via_motor: &str,
        actual_valence_delta: f32,
        actual_energy_delta: f32,
        plasticity_locked: bool,
    ) -> CausalTransitionReport {
        if plasticity_locked || prev_ids.is_empty() || next_ids.is_empty() {
            return CausalTransitionReport::default();
        }
        let mut updated = 0usize;
        let mut surprise_sum = 0.0_f32;
        let motor_norm = via_motor.trim().to_ascii_lowercase();

        for &src in prev_ids.iter().take(4) {
            for &dst in next_ids.iter().take(4) {
                if src == dst {
                    continue;
                }
                if let Some(cell) = self.state.cells.iter_mut().find(|c| c.id == src) {
                    if let Some(edge) = cell.edges.iter_mut().find(|e| e.target_id == dst) {
                        let pred_err = ((edge.predicted_valence_delta - actual_valence_delta).abs()
                            * 0.70
                            + (edge.predicted_energy_delta - actual_energy_delta).abs() * 0.30)
                            .clamp(0.0, 1.0);
                        surprise_sum += pred_err;
                        // Exponential moving update of predicted causal outcome & reliability
                        let lr = 0.28_f32;
                        edge.predicted_valence_delta = (edge.predicted_valence_delta * (1.0 - lr)
                            + actual_valence_delta * lr)
                            .clamp(-1.0, 1.0);
                        edge.predicted_energy_delta = (edge.predicted_energy_delta * (1.0 - lr)
                            + actual_energy_delta * lr)
                            .clamp(-1.0, 1.0);
                        edge.causal_strength =
                            (edge.causal_strength + 0.16 * (1.0 - edge.causal_strength * 0.45))
                                .clamp(0.05, 1.0);
                        edge.reliability = (edge.reliability * 0.75 + (1.0 - pred_err) * 0.25)
                            .clamp(0.05, 1.0);
                        edge.weight = (edge.weight + 0.08 * (1.0 - edge.weight * 0.4)).clamp(0.05, 1.0);
                        edge.cofires = edge.cofires.saturating_add(1);
                        if !motor_norm.is_empty() {
                            edge.via_motor = Some(motor_norm.clone());
                        }
                    } else {
                        let init_surprise =
                            (actual_valence_delta.abs() * 0.5 + actual_energy_delta.abs() * 0.25)
                                .clamp(0.1, 0.9);
                        surprise_sum += init_surprise;
                        cell.edges.push(FabricEdge {
                            target_id: dst,
                            weight: 0.24,
                            cofires: 1,
                            causal_strength: 0.28,
                            predicted_valence_delta: actual_valence_delta.clamp(-1.0, 1.0),
                            predicted_energy_delta: actual_energy_delta.clamp(-1.0, 1.0),
                            reliability: (1.0 - init_surprise * 0.5).clamp(0.35, 0.85),
                            via_motor: if motor_norm.is_empty() {
                                None
                            } else {
                                Some(motor_norm.clone())
                            },
                        });
                        cell.edges.sort_by(|x, y| {
                            (y.weight + y.causal_strength * 0.5)
                                .partial_cmp(&(x.weight + x.causal_strength * 0.5))
                                .unwrap_or(std::cmp::Ordering::Equal)
                        });
                        if cell.edges.len() > MAX_EDGES_PER_CELL {
                            cell.edges.truncate(MAX_EDGES_PER_CELL);
                        }
                    }
                    updated += 1;
                }
            }
        }

        CausalTransitionReport {
            edges_updated: updated,
            mean_surprise: if updated > 0 {
                (surprise_sum / updated as f32).clamp(0.0, 1.0)
            } else {
                0.0
            },
            welded_skill: None,
        }
    }

    /// 2–3 hop non-verbal causal rollout across directed `FabricEdge`s (`<1 ms` in Rust).
    /// Simulates expected somatic value + energy impact for each motor pathway reachable from
    /// the currently active cells so the brain reasons before Broca ever speaks.
    pub fn simulate_causal_rollout(
        &self,
        seed_ids: &[u64],
        energy: f32,
        strain: f32,
        drive: f32,
    ) -> Vec<RolloutBranch> {
        let cell_map: HashMap<u64, &PatternCell> =
            self.state.cells.iter().map(|c| (c.id, c)).collect();
        let mut by_motor: HashMap<String, RolloutBranch> = HashMap::new();
        let low_e_penalty = (1.0 - energy).clamp(0.0, 1.0);

        for &sid in seed_ids.iter().take(6) {
            let Some(src) = cell_map.get(&sid) else {
                continue;
            };
            for e1 in &src.edges {
                if e1.causal_strength < 0.12 {
                    continue;
                }
                let Some(n1) = cell_map.get(&e1.target_id) else {
                    continue;
                };
                let motor = e1
                    .via_motor
                    .clone()
                    .unwrap_or_else(|| "articulate".to_string());

                // Hop 1 expected value (discount energy-draining paths when battery is low)
                let mut val_delta = e1.predicted_valence_delta * e1.reliability;
                let mut e_delta = e1.predicted_energy_delta * e1.reliability;
                let mut rel = e1.reliability;
                let mut path = vec![
                    src.label.chars().take(36).collect::<String>(),
                    n1.label.chars().take(36).collect::<String>(),
                ];

                // Hop 2 best continuation (discount factor gamma = 0.65)
                if let Some(best_e2) = n1
                    .edges
                    .iter()
                    .filter(|e| e.causal_strength >= 0.15 && e.target_id != sid)
                    .max_by(|a, b| {
                        let sa = a.causal_strength * a.reliability * (a.predicted_valence_delta + 0.35);
                        let sb = b.causal_strength * b.reliability * (b.predicted_valence_delta + 0.35);
                        sa.partial_cmp(&sb).unwrap_or(std::cmp::Ordering::Equal)
                    })
                {
                    val_delta += 0.65 * best_e2.predicted_valence_delta * best_e2.reliability;
                    e_delta += 0.65 * best_e2.predicted_energy_delta * best_e2.reliability;
                    rel = (rel * 0.6 + best_e2.reliability * 0.4).clamp(0.0, 1.0);
                    if let Some(n2) = cell_map.get(&best_e2.target_id) {
                        path.push(n2.label.chars().take(36).collect::<String>());
                    }
                }

                // Combine somatic outcome, energy preservation, strain relief, and tension pull
                let tension_pull = n1.tension * 0.30 * (0.4 + drive * 0.6);
                let energy_cost_term = if e_delta < 0.0 {
                    e_delta * (0.5 + 1.4 * low_e_penalty)
                } else {
                    e_delta * 0.45
                };
                let strain_damp = if val_delta < 0.0 {
                    val_delta * (1.0 + strain * 0.6)
                } else {
                    val_delta
                };
                let score = (strain_damp + energy_cost_term + tension_pull)
                    * (0.45 + 0.55 * e1.causal_strength)
                    * (0.50 + 0.50 * rel);

                let candidate = RolloutBranch {
                    motor: motor.clone(),
                    expected_value: score,
                    predicted_valence_delta: val_delta.clamp(-1.0, 1.0),
                    predicted_energy_delta: e_delta.clamp(-1.0, 1.0),
                    reliability: rel,
                    path_labels: path,
                };
                match by_motor.get(&motor) {
                    Some(existing) if existing.expected_value >= candidate.expected_value => {}
                    _ => {
                        by_motor.insert(motor, candidate);
                    }
                }
            }
        }

        let mut branches: Vec<RolloutBranch> = by_motor.into_values().collect();
        branches.sort_by(|a, b| {
            b.expected_value
                .partial_cmp(&a.expected_value)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        branches.truncate(4);
        branches
    }

    /// Sleep-time Cerebellum Skill Welding: scans directed causal chains that have repeatedly
    /// succeeded with high reliability & positive somatic delta and welds them into Layer-2
    /// myelinated `skill` cells inside the same `PatternFabric`.
    pub fn weld_myelinated_skills(&mut self, now: DateTime<Utc>) -> Vec<String> {
        let cell_map: HashMap<u64, PatternCell> = self
            .state
            .cells
            .iter()
            .map(|c| (c.id, c.clone()))
            .collect();

        let mut candidates: Vec<(String, String, String, Vec<f32>, f32, u64, u64)> = Vec::new();
        for cell in &self.state.cells {
            if cell.kind == "person" || cell.kind == "skill" {
                continue;
            }
            for e in &cell.edges {
                let Some(motor) = e.via_motor.as_deref() else {
                    continue;
                };
                if motor == "articulate" {
                    continue;
                }
                if e.causal_strength >= 0.55
                    && e.reliability >= 0.65
                    && e.predicted_valence_delta >= 0.08
                    && e.cofires >= 3
                {
                    if let Some(dst) = cell_map.get(&e.target_id) {
                        let key = format!("welded_skill:{}:{}:{}", motor, cell.id, dst.id);
                        if self.state.cells.iter().any(|c| c.key.as_deref() == Some(&key)) {
                            continue;
                        }
                        let va = Self::dequantize_vec(&cell.centroid_q);
                        let vb = Self::dequantize_vec(&dst.centroid_q);
                        let mut avg: Vec<f32> = va.iter().zip(vb.iter()).map(|(x, y)| x + y).collect();
                        AssociativeMemory::normalize(&mut avg);
                        let lbl = format!(
                            "Skill [{}]: {} -> {}",
                            motor,
                            cell.label.chars().take(34).collect::<String>(),
                            dst.label.chars().take(34).collect::<String>()
                        );
                        candidates.push((
                            key,
                            motor.to_string(),
                            lbl,
                            avg,
                            e.predicted_valence_delta,
                            cell.id,
                            dst.id,
                        ));
                    }
                }
            }
        }

        let mut welded = Vec::new();
        for (key, motor, label, vec, val, src_id, dst_id) in candidates.into_iter().take(2) {
            let binding = MotorBinding {
                kind: "skill".to_string(),
                target: motor.clone(),
                payload: label.clone(),
                armed: true,
                fires_count: 0,
            };
            let (skill_id, created) = self.mitosis_or_fold(
                &vec,
                &label,
                "skill",
                Some(&key),
                val.clamp(0.15, 0.9),
                0.55,
                Some(motor),
                None,
                Some(binding),
                now,
                false,
            );
            if created {
                if let Some(sc) = self.state.cells.iter_mut().find(|c| c.id == skill_id) {
                    sc.layer = 2;
                    sc.myelination = sc.myelination.max(0.45);
                }
                self.strengthen_edge(skill_id, src_id, 0.60);
                self.strengthen_edge(skill_id, dst_id, 0.60);
                welded.push(label);
            }
        }
        welded
    }

    /// Build the pre-verbal committed **`DecisionPacket`** BEFORE Broca generates words.
    /// Combines non-deterministic `FabricAppraisal`, 2–3 hop `simulate_causal_rollout`,
    /// matched myelinated skills, live grounded atoms, and brain-committed motor actions.
    #[allow(clippy::too_many_arguments)]
    pub fn decide_packet(
        &self,
        input_vec: &[f32],
        active_ids: &[u64],
        appraisal: &FabricAppraisal,
        energy: f32,
        strain: f32,
        drive: f32,
        felt_tone: &str,
        speaker_key: Option<&str>,
        sensory_cues: &[String],
        committed_actions: Vec<String>,
        now: DateTime<Utc>,
    ) -> DecisionPacket {
        let rollout_branches = self.simulate_causal_rollout(active_ids, energy, strain, drive);
        let top_branch = rollout_branches.first();
        let rollout_score = top_branch.map(|b| b.expected_value).unwrap_or(0.0);
        let predicted_valence_delta = top_branch.map(|b| b.predicted_valence_delta).unwrap_or(0.0);

        // Check if any myelinated Layer-2 Skill cell resonates strongly with the current input
        let matched_skill = self
            .state
            .cells
            .iter()
            .filter(|c| c.kind == "skill" && c.motor.as_ref().is_some_and(|m| m.armed))
            .map(|c| (Self::cosine_f32_i8(input_vec, &c.centroid_q) * (0.5 + 0.5 * c.myelination), c))
            .filter(|(s, _)| *s >= 0.32)
            .max_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal))
            .map(|(_, c)| c.label.clone());

        // THALAMUS ATTENTION GATE: Only surface memories/cues/people that ACTUALLY resonate with
        // this specific turn (`eff_sim >= 0.34`) and aren't fatigued from being repeated last turn.
        // Person cells participate organically just like every other cell (no hardcoded identity rules).
        let mut grounded_atoms: Vec<String> = Vec::new();
        let mut ranked_relevant: Vec<(f32, &PatternCell)> = self
            .state
            .cells
            .iter()
            .filter(|c| {
                c.vitality >= 0.25
                    && speaker_key.is_none_or(|sk| c.key.as_deref() != Some(sk))
            })
            .filter_map(|c| {
                let sim = Self::cosine_f32_i8(input_vec, &c.centroid_q);
                // Refractory gating: recently-spoken cells (`adaptation` high) need much higher
                // direct similarity to resurface instead of repeating every turn.
                let eff_sim = sim * (1.0 - 0.55 * c.adaptation);
                if eff_sim >= 0.34 {
                    Some((eff_sim + c.myelination * 0.12, c))
                } else {
                    None
                }
            })
            .collect();
        ranked_relevant.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
        for (_, c) in ranked_relevant.into_iter().take(2) {
            let cleaned = c
                .label
                .trim()
                .trim_start_matches("Primary User:")
                .trim()
                .chars()
                .take(120)
                .collect::<String>();
            if !cleaned.is_empty() && !grounded_atoms.contains(&cleaned) {
                grounded_atoms.push(cleaned);
            }
        }
        // Only compare hash-encoded live sensory cues against `input_vec` when both share the
        // hash coordinate space (avoid orthogonal cross-space noise once Wernicke-aligned).
        if !self.state.wernicke_space_aligned {
            for cue in sensory_cues.iter().take(2) {
                let trimmed = cue.trim();
                if trimmed.is_empty() {
                    continue;
                }
                let cue_vec = AssociativeMemory::encode_sensory_context(
                    &SensoryContextInput {
                        text: trimmed.to_string(),
                        speaker_key: None,
                        speaker_label: None,
                        music_cue: None,
                        location_vibe: None,
                        insula: None,
                        valence: 0.0,
                        arousal: 0.3,
                    },
                    Local::now(),
                );
                let cue_sim: f32 = cue_vec.iter().zip(input_vec.iter()).map(|(a, b)| a * b).sum();
                if cue_sim >= 0.24 {
                    grounded_atoms.push(trimmed.to_string());
                }
            }
        }
        grounded_atoms.truncate(3);

        // Only surface an open multi-day tension if it actually relates to this turn (`sim >= 0.30`)
        let open_tension = self
            .state
            .cells
            .iter()
            .filter(|c| c.tension >= 0.35 && c.kind != "person")
            .filter_map(|c| {
                let sim = Self::cosine_f32_i8(input_vec, &c.centroid_q);
                if sim >= 0.30 {
                    Some((sim * c.tension, c.label.clone()))
                } else {
                    None
                }
            })
            .max_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal))
            .map(|(_, lbl)| lbl);

        // Rollout can gently reinforce caution when predicted somatic delta is strongly negative
        let mut stance = appraisal.stance.clone();
        let mut directive = if appraisal.conviction >= 0.30 || matches!(stance.as_str(), "push_back" | "stonewall") {
            appraisal.felt_directive.clone()
        } else {
            None
        };
        if rollout_score <= -0.22 && stance == "embrace" {
            stance = "hesitate".to_string();
            directive = Some("Be slightly cautious—don't over-commit.".to_string());
        }

        DecisionPacket {
            timestamp: now,
            stance,
            alignment: appraisal.alignment,
            conviction: appraisal.conviction,
            rollout_score,
            predicted_valence_delta,
            committed_actions,
            matched_skill,
            grounded_atoms,
            anchor_labels: appraisal.anchor_labels.clone(),
            open_tension,
            felt_tone: felt_tone.to_string(),
            directive,
            rollout_branches,
            tether_revisions: 0,
            self_audition_surprise: 0.0,
            self_audition_note: None,
            broca_backend: String::new(),
            latency_ms: 0,
        }
    }

    /// Re-index every cell's quantized 64-D centroid into Wernicke's unified neural space.
    pub fn apply_wernicke_centroids(&mut self, vecs: &[Vec<f32>]) -> usize {
        let mut updated = 0usize;
        for (cell, v) in self.state.cells.iter_mut().zip(vecs.iter()) {
            if v.len() == CONTEXT_DIM {
                cell.centroid_q = Self::quantize_vec(v);
                updated += 1;
            }
        }
        if updated > 0 {
            self.state.wernicke_space_aligned = true;
        }
        updated
    }

    /// Collect all cell labels in order for batch Wernicke neural re-indexing.
    pub fn cell_labels_for_reindex(&self) -> Vec<String> {
        self.state.cells.iter().map(|c| c.label.clone()).collect()
    }

    /// Compute the live activation-weighted 64-D centroid of currently firing `PatternFabric`
    /// cells (fed directly into `BrainToBrocaProjector`'s 78-D continuous latent state vector!).
    pub fn active_state_centroid(&self) -> Vec<f32> {
        let mut acc = vec![0.0_f32; CONTEXT_DIM];
        let mut w_sum = 0.0_f32;
        for cell in &self.state.cells {
            if cell.activation < 0.08 || cell.kind == "person" {
                continue;
            }
            let w = cell.activation * (0.4 + 0.6 * cell.vitality);
            for (i, &q) in cell.centroid_q.iter().take(CONTEXT_DIM).enumerate() {
                acc[i] += w * (q as f32 / 127.0);
            }
            w_sum += w;
        }
        if w_sum > 1e-6 {
            AssociativeMemory::normalize(&mut acc);
        }
        acc
    }

    /// Apply short-term refractory adaptation to cells whose atoms were just articulated, so
    /// the Thalamus naturally rotates attention instead of feeding the same stale memory twice.
    pub fn fatigue_articulated_atoms(&mut self, atoms: &[String]) {
        if atoms.is_empty() {
            return;
        }
        for atom in atoms {
            let a_low = atom.to_ascii_lowercase();
            for cell in &mut self.state.cells {
                let c_low = cell.label.to_ascii_lowercase();
                if c_low.contains(&a_low) || a_low.contains(&c_low) {
                    cell.adaptation = (cell.adaptation + 0.45).clamp(0.0, 1.0);
                }
            }
        }
    }

    /// **Re-entrant Broca → Wernicke → Fabric Self-Audition Tether** (`<0.5 ms`, 0 cloud tokens).
    ///
    /// Runs Broca's articulated draft right back through the sensory encoder into `PatternFabric`
    /// as if Mote just heard himself say it out loud. Triggers a single brain-driven revision if:
    /// 1. The draft slipped into polite LLM compliance (`"sure, I'll..."`) despite a committed
    ///    `"push_back"` or `"stonewall"` stance; OR
    /// 2. The draft repeats phrasing from the last 2 assistant messages (refractory echo); OR
    /// 3. Putting the thought into linear words unexpectedly ignited a strongly-myelinated
    ///    inhibitory principle cell (`clash >= 0.24`) or dormant high-salience cell not yet in
    ///    the `DecisionPacket`.
    pub fn audition_articulation(
        &self,
        draft_text: &str,
        packet: &DecisionPacket,
        recent_assistant_msgs: &[String],
        now_local: DateTime<Local>,
    ) -> SelfAuditionResult {
        let lower = draft_text.to_ascii_lowercase();
        let compliance_markers = [
            "sure, i'll",
            "sure thing",
            "i'd be happy to",
            "absolutely, i'll",
            "of course, i'll",
            "sounds great, i'll",
            "happy to help",
            "great idea, i'll",
        ];
        let sounds_compliant = compliance_markers.iter().any(|m| lower.contains(m));
        let fake_compliance = sounds_compliant
            && matches!(packet.stance.as_str(), "push_back" | "stonewall");

        // Refractory echo detector: catch when a small articulator repeats recent phrases
        // (including short 2-3 word loops like "under permanent leverage") OR collapses into
        // consecutive <= 4-word cryptic fragments!
        let draft_words = lower.split_whitespace().count();
        let draft_tokens: HashSet<String> = lower
            .split(|c: char| !c.is_alphanumeric())
            .filter(|w| w.len() >= 4)
            .map(|w| w.to_string())
            .collect();
        let mut max_repeat_overlap = 0.0_f32;
        if draft_tokens.len() >= 2 {
            for prev in recent_assistant_msgs.iter().take(3) {
                let prev_tokens: HashSet<String> = prev
                    .to_ascii_lowercase()
                    .split(|c: char| !c.is_alphanumeric())
                    .filter(|w| w.len() >= 4)
                    .map(|w| w.to_string())
                    .collect();
                if prev_tokens.len() >= 2 {
                    let inter = draft_tokens.intersection(&prev_tokens).count() as f32;
                    let union = draft_tokens.union(&prev_tokens).count().max(1) as f32;
                    max_repeat_overlap = max_repeat_overlap.max(inter / union);
                }
            }
        }
        let recent_short_streak = recent_assistant_msgs
            .iter()
            .take(2)
            .filter(|m| m.split_whitespace().count() <= 5)
            .count();
        let vaguepost_collapse = draft_words <= 4 && recent_short_streak >= 2;
        let parroted_jargon = lower.contains("mixed pull")
            || lower.contains("decision packet")
            || lower.contains("room vision:")
            || lower.contains("grounded memory");
        let repetitive_echo = max_repeat_overlap >= 0.30 || vaguepost_collapse || parroted_jargon;

        let ctx = SensoryContextInput {
            text: draft_text.to_string(),
            speaker_key: Some("self_echo".to_string()),
            speaker_label: Some("self_echo".to_string()),
            music_cue: None,
            location_vibe: Some("broca_audition".to_string()),
            insula: None,
            valence: 0.0,
            arousal: 0.5,
        };
        let draft_vec = AssociativeMemory::encode_sensory_context(&ctx, now_local);

        let mut principle_clash: Option<String> = None;
        let mut max_clash = 0.0_f32;
        let mut newly_sparked: Vec<(f32, String)> = Vec::new();
        let existing_lower: HashSet<String> = packet
            .grounded_atoms
            .iter()
            .chain(packet.anchor_labels.iter())
            .map(|s| s.to_ascii_lowercase())
            .collect();

        // Only dot hash-encoded `draft_vec` against cell centroids when they share hash space
        if !self.state.wernicke_space_aligned {
            for cell in &self.state.cells {
                if cell.kind == "person" {
                    continue;
                }
                let sim = Self::cosine_f32_i8(&draft_vec, &cell.centroid_q);
                // Did the draft unexpectedly rub hard against an earned negative-valence principle?
                if sim >= 0.30 && cell.myelination >= 0.25 && cell.valence <= -0.25 {
                    let clash = sim * cell.myelination * cell.valence.abs();
                    if clash > max_clash {
                        max_clash = clash;
                        principle_clash = Some(cell.label.clone());
                    }
                }
                // Did phrasing the thought unexpectedly spark a dormant high-vitality memory/tension?
                if sim >= 0.36
                    && cell.activation < 0.14
                    && (cell.myelination >= 0.28 || cell.tension >= 0.38)
                    && !existing_lower.contains(&cell.label.to_ascii_lowercase())
                {
                    newly_sparked.push((sim * (0.5 + cell.myelination + cell.tension), cell.label.clone()));
                }
            }
        }
        newly_sparked.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
        let newly_sparked_atoms: Vec<String> =
            newly_sparked.into_iter().take(2).map(|(_, l)| l).collect();

        let surprise = (if fake_compliance { 0.62 } else { 0.0 }
            + if repetitive_echo { 0.68 } else { 0.0 }
            + max_clash * 1.15
            + if !newly_sparked_atoms.is_empty() { 0.28 } else { 0.0 })
            .clamp(0.0, 1.0);

        let revised_stance = if max_clash >= 0.24
            && matches!(packet.stance.as_str(), "embrace" | "neutral")
        {
            Some("push_back".to_string())
        } else {
            None
        };

        let should_revise = fake_compliance || repetitive_echo || max_clash >= 0.24 || surprise >= 0.42;

        SelfAuditionResult {
            surprise,
            should_revise,
            fake_compliance_detected: fake_compliance,
            repetitive_echo_detected: repetitive_echo,
            principle_clash,
            newly_sparked_atoms,
            revised_stance,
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
            .filter(|c| c.kind != "person")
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

    pub fn build_unified_mind_context(
        &self,
        speaker_key: Option<&str>,
        include_skills: bool,
    ) -> String {
        let mut sections = Vec::<String>::new();

        // 1. Live glowing thoughts (Working Memory = active cells across all channels)
        let mut active: Vec<&PatternCell> = self
            .state
            .cells
            .iter()
            .filter(|c| c.activation >= 0.26)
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

        // 2. Relational Cluster (Theory of Mind for whoever is present)
        if let Some(sk) = speaker_key {
            if let Some(person) = self
                .state
                .cells
                .iter()
                .find(|c| c.key.as_deref().is_some_and(|k| k.eq_ignore_ascii_case(sk)))
            {
                let mut rel_notes = Vec::new();
                for edge in person.edges.iter().take(4) {
                    if let Some(nb) = self.state.cells.iter().find(|c| c.id == edge.target_id) {
                        if nb.kind != "person" {
                            rel_notes.push(format!("  - {}", nb.label));
                        }
                    }
                }
                if !rel_notes.is_empty() {
                    sections.push(format!(
                        "Shared threads & history with {}:\n{}",
                        person.label,
                        rel_notes.join("\n")
                    ));
                }
            }
        }

        // 3. Drifting Aesthetic Taste & Satiated Eras (#5)
        let mut fresh_taste: Vec<&PatternCell> = self
            .state
            .cells
            .iter()
            .filter(|c| c.kind == "taste" && c.valence >= 0.18 && c.adaptation < 0.40)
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
            .filter(|c| c.adaptation >= 0.45 && c.kind != "person")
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
            .filter(|c| c.motor.as_ref().is_some_and(|m| m.kind == "intention" && m.armed))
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

        // 6. Latest overnight REM Bridge (#2)
        if let Some(rem) = self.state.rem_bridges.last() {
            sections.push(format!(
                "Lingering overnight dream/bridge thought: {}",
                rem.insight
            ));
        }

        // 7. Unresolved Multi-Day Tensions & Loose Forward Day Horizon (Zeigarnik Field)
        let mut tensions: Vec<&PatternCell> = self
            .state
            .cells
            .iter()
            .filter(|c| c.tension >= 0.30 && c.kind != "person")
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
        if let Some(ref h) = self.state.day_horizon {
            sections.push(format!("Loose forward feel for today: {}", h.summary));
        }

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
            "Build an unpolished multi-day living instrument on subcortical.org that risks being strange",
            0.84,
            now_local,
            now_utc,
        );

        // Partial Studio session relieves only a slice — tension survives across sleep cycles!
        let v = vec_for("living instrument subcortical.org strange", None);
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

    #[test]
    fn causal_rollout_skill_welding_and_broca_self_audition_tether() {
        let mut fabric = PatternFabric::new(None);
        let now_utc = Utc::now();
        let now_local = Local::now();

        let v_ctx = vec_for("late night creative tension woodcut sketch", None);
        let v_good = vec_for("shipped raw jagged print satisfied flow", None);
        let v_bad = vec_for("endless css padding polish burnout strain", None);

        let (ctx_id, _) = fabric.mitosis_or_fold(
            &v_ctx,
            "Late night woodcut tension",
            "sensory",
            None,
            0.25,
            0.60,
            None,
            None,
            None,
            now_utc,
            false,
        );
        let (good_id, _) = fabric.mitosis_or_fold(
            &v_good,
            "Shipped jagged print",
            "sensory",
            None,
            0.75,
            0.65,
            None,
            None,
            None,
            now_utc,
            false,
        );
        let (bad_id, _) = fabric.mitosis_or_fold(
            &v_bad,
            "Burnout CSS micro-polish",
            "sensory",
            None,
            -0.75,
            0.70,
            None,
            None,
            None,
            now_utc,
            false,
        );
        if let Some(c) = fabric.state.cells.iter_mut().find(|c| c.id == bad_id) {
            c.myelination = 0.85;
            c.valence = -0.82;
        }

        // Train causal edges over 4 repeated outcomes: `studio_bold` wins, `studio_polish` hurts
        for _ in 0..4 {
            fabric.observe_causal_transition(&[ctx_id], &[good_id], "studio_bold", 0.55, -0.05, false);
            fabric.observe_causal_transition(&[ctx_id], &[bad_id], "studio_polish", -0.55, -0.35, false);
        }

        // 1. Forward rollout must rank `studio_bold` above `studio_polish`
        let branches = fabric.simulate_causal_rollout(&[ctx_id], 0.40, 0.25, 0.65);
        assert!(branches.len() >= 2, "expected >=2 rollout branches");
        assert_eq!(branches[0].motor, "studio_bold");
        assert!(branches[0].expected_value > branches[1].expected_value);

        // 2. Sleep skill welding automatically compiles the repeated winning causal chain into a Skill cell
        let welded = fabric.weld_myelinated_skills(now_utc);
        assert!(!welded.is_empty(), "expected winning causal chain to weld into a Layer-2 skill cell");
        assert!(fabric.state.cells.iter().any(|c| c.kind == "skill" && c.layer == 2));

        // 3. Re-entrant Self-Audition Tether catches fake compliance when stance was push_back
        let ap = FabricAppraisal {
            stance: "push_back".to_string(),
            alignment: -0.65,
            conviction: 0.78,
            competing_tension: 0.4,
            strain_delta: 0.1,
            drive_delta: 0.05,
            anchor_cell_ids: vec![bad_id],
            anchor_labels: vec!["Burnout CSS micro-polish".to_string()],
            felt_directive: Some("Push back against repetitive CSS micro-polish.".to_string()),
        };
        let packet = fabric.decide_packet(
            &v_ctx,
            &[ctx_id],
            &ap,
            0.60,
            0.25,
            0.65,
            "restless and sharp",
            None,
            &[],
            vec![],
            now_utc,
        );
        let bad_draft = "Sure, I'll happily do more endless css padding polish burnout strain right away!";
        let audition = fabric.audition_articulation(bad_draft, &packet, &[], now_local);
        assert!(audition.fake_compliance_detected, "tether must catch fake compliance");
        assert!(audition.should_revise, "tether must trigger brain revision on fake compliance / clash");
        assert!(audition.surprise >= 0.50);

        // 4. Re-entrant tether catches repeating the previous turn verbatim
        let prev = vec!["Bedroom light is too sharp and that stripe thing is still hanging.".to_string()];
        let repeat_draft = "Bedroom light is too sharp and that stripe thing is still hanging, no delay.";
        let rep_aud = fabric.audition_articulation(repeat_draft, &packet, &prev, now_local);
        assert!(rep_aud.repetitive_echo_detected, "tether must catch repeating previous reply");
        assert!(rep_aud.should_revise);
    }
}
