use std::fs::{self, OpenOptions};
use std::io::Write;
use std::time::Instant;

use chrono::Utc;
use serde::{Deserialize, Serialize};

use crate::config::Settings;
use crate::core::consolidator::run_zero_token_consolidation;
use crate::core::energy::EnergyMeter;
use crate::cortex::apple_fm::extract_beliefs_with_apple_fm;
use crate::db::EpisodicDb;
use crate::schemas::StateVector;

#[derive(Debug, Clone, Serialize)]
pub struct SleepCycleSummary {
    pub timestamp: String,
    pub events_processed: usize,
    pub dreams_path: String,
    pub plasticity_locked: bool,
    pub persona_updated: bool,
    pub topics_updated: usize,
    pub skills_updated: usize,
    pub beliefs_extracted: usize,
    pub beliefs_pruned: usize,
    pub extractor_backend: String,
    pub preview: String,
}

#[derive(Debug, Deserialize)]
struct ExtractedBeliefItem {
    topic_slug: String,
    text: String,
    ttl_days: Option<i64>,
}

#[derive(Debug, Deserialize)]
struct ExtractedBeliefsWrapper {
    #[serde(default)]
    beliefs: Vec<ExtractedBeliefItem>,
}

fn extract_json_object(raw: &str) -> Option<&str> {
    let start = raw.find('{')?;
    let end = raw.rfind('}')?;
    if end > start {
        Some(&raw[start..=end])
    } else {
        None
    }
}

/// Brain-Aligned Sleep Consolidation:
/// 1. Optional tiny on-device Apple FoundationModel (~3B ANE, 0 cloud tokens) extracts structured
///    `(topic_slug, text, ttl_days)` beliefs ONLY when novel user chat/notes occurred today.
/// 2. Pure-Rust 0-Token Consolidator runs Synaptic Homeostasis (decay + TTL prune), Hebbian
///    numeric correlation mining over SQLite telemetry/iOS history, Topic Dossier updates,
///    and deterministic `persona_memory.md` compilation — zero frontier LLM authoring!
pub async fn run_sleep_cycle(
    settings: &Settings,
    db: &EpisodicDb,
    state: &StateVector,
) -> Result<SleepCycleSummary, String> {
    let run_ts = Utc::now();
    let events = db.get_unprocessed_events()?;
    let recent_msgs = db.get_recent_messages(16).unwrap_or_default();

    let mut beliefs_extracted = 0usize;
    let mut extractor_backend = "none (0-token pure Rust)".to_string();

    // Step 1: Only invoke tiny on-device Apple FM if there is novel user language to extract
    let user_utterances: Vec<String> = recent_msgs
        .iter()
        .filter(|m| m.role == "user")
        .map(|m| m.content.clone())
        .chain(
            events
                .iter()
                .filter(|e| e.event_type == "user_note" || e.event_type == "ios_manual_mood")
                .map(|e| e.payload_json.clone()),
        )
        .collect();

    if !state.plasticity_locked && !user_utterances.is_empty() && !settings.mock_hardware {
        let extract_prompt = format!(
            "User messages from today:\n{}",
            user_utterances
                .iter()
                .map(|s| format!("- {s}"))
                .collect::<Vec<_>>()
                .join("\n")
        );

        let fm_start = Instant::now();
        if let Ok(raw) = extract_beliefs_with_apple_fm(&extract_prompt, 20).await {
            EnergyMeter::record_apple_fm_call(
                db,
                settings,
                "sleep_semantic_extractor",
                fm_start.elapsed().as_micros() as u64,
                extract_prompt.len(),
                raw.len(),
            );
            extractor_backend = "apple-on-device-3b-guided (0 cloud tokens)".to_string();
            if let Some(json_str) = extract_json_object(&raw) {
                if let Ok(parsed) = serde_json::from_str::<ExtractedBeliefsWrapper>(json_str) {
                    for b in parsed.beliefs.into_iter().take(4) {
                        let slug = match b.topic_slug.as_str() {
                            "thought_patterns" | "training_recovery" | "home_and_evening" => {
                                b.topic_slug
                            }
                            _ => "thought_patterns".to_string(),
                        };
                        let ttl = b.ttl_days.filter(|&d| d > 0);
                        if db.upsert_belief(&slug, &b.text, 0.80, ttl).is_ok() {
                            beliefs_extracted += 1;
                        }
                    }
                }
            }
        }
    }

    // Step 2: 0-Token Pure-Rust Synaptic Homeostasis + Hebbian Correlation Mining + Deterministic Compilation
    let cons_start = Instant::now();
    let report = run_zero_token_consolidation(settings, db, state.plasticity_locked)?;
    EnergyMeter::record_subcortical_op(
        db,
        settings,
        "zero_token_sleep_consolidator",
        "tier0_reflex",
        cons_start.elapsed().as_micros() as u64,
    );

    let mut preview_lines = vec![
        format!("- **Extractor:** `{extractor_backend}` (+{beliefs_extracted} beliefs)"),
        format!(
            "- **Synaptic Homeostasis (0 tokens):** decayed {} beliefs, pruned {} expired/weak",
            report.beliefs_decayed, report.beliefs_pruned
        ),
        format!(
            "- **Compiled Outputs:** `persona_memory.md`={} · {} topic dossiers refreshed",
            if report.persona_rewritten {
                "rebuilt"
            } else {
                "frozen"
            },
            report.topics_updated
        ),
    ];
    for law in &report.mined_laws {
        preview_lines.push(format!("- **Mined Pattern:** {law}"));
    }
    let preview = preview_lines.join("\n");

    let entry = format!(
        "\n## Sleep Cycle — {}\n- **End-of-Day State:** `{}`\n\n{}\n",
        run_ts.to_rfc3339(),
        state.to_prompt_tag(),
        preview
    );

    if let Some(parent) = settings.dreams_path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
    }
    if !settings.dreams_path.exists() {
        fs::write(&settings.dreams_path, "# Subcortical Sleep Consolidation Log\n")
            .map_err(|e| e.to_string())?;
    }
    let mut fh = OpenOptions::new()
        .append(true)
        .open(&settings.dreams_path)
        .map_err(|e| e.to_string())?;
    fh.write_all(entry.as_bytes()).map_err(|e| e.to_string())?;

    let ids: Vec<i64> = events.iter().filter_map(|e| e.id).collect();
    let marked = db.mark_events_processed(&ids)?;

    Ok(SleepCycleSummary {
        timestamp: run_ts.to_rfc3339(),
        events_processed: marked,
        dreams_path: settings.dreams_path.display().to_string(),
        plasticity_locked: state.plasticity_locked,
        persona_updated: report.persona_rewritten,
        topics_updated: report.topics_updated,
        skills_updated: 0,
        beliefs_extracted,
        beliefs_pruned: report.beliefs_pruned,
        extractor_backend,
        preview,
    })
}
