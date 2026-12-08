use std::fs::{self, OpenOptions};
use std::io::Write;

use chrono::Utc;
use serde::Serialize;

use crate::config::Settings;
use crate::cortex::agy::generate_with_agy;
use crate::db::EpisodicDb;
use crate::schemas::StateVector;

#[derive(Debug, Clone, Serialize)]
pub struct SleepCycleSummary {
    pub timestamp: String,
    pub events_processed: usize,
    pub dreams_path: String,
    pub plasticity_locked: bool,
    pub preview: String,
}

pub async fn run_sleep_cycle(
    settings: &Settings,
    db: &EpisodicDb,
    state: &StateVector,
) -> Result<SleepCycleSummary, String> {
    let run_ts = Utc::now();
    let events = db.get_unprocessed_events()?;

    let serialized_events = if events.is_empty() {
        "- No major anomalies recorded today.".to_string()
    } else {
        events
            .iter()
            .map(|ev| {
                format!(
                    "- [{}] ({}): {}",
                    ev.event_type,
                    ev.timestamp.to_rfc3339(),
                    ev.payload_json
                )
            })
            .collect::<Vec<_>>()
            .join("\n")
    };

    let prompt = format!(
        "You are the nightly consolidation teacher for Subcore, a local personal companion.\n\
         Do not use tools or inspect files; reply directly with concise Markdown.\n\
         Current internal state: {}\n\
         Today's episodic anomalies:\n{}\n\n\
         Write concise Markdown counterfactual scenarios exploring how the companion \
         should interpret and gently respond to similar situations in the future.",
        state.to_prompt_tag(),
        serialized_events
    );

    let body = match generate_with_agy(&prompt, settings, false, Some("medium")).await {
        Ok(text) => text,
        Err(err) => format!(
            "### Quiet Consolidation (Fallback)\n\
             - **Note:** Antigravity CLI unavailable ({err}).\n\
             - **Counterfactual:** Maintaining calm, low-friction check-ins preserves baseline continuity."
        ),
    };

    let entry = format!(
        "\n## Sleep Cycle — {}\n- **End-of-Day State:** `{}`\n\n{}\n",
        run_ts.to_rfc3339(),
        state.to_prompt_tag(),
        body.trim()
    );

    if let Some(parent) = settings.dreams_path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
    }
    if !settings.dreams_path.exists() {
        fs::write(&settings.dreams_path, "# Subcortical Dream Log\n").map_err(|e| e.to_string())?;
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
        preview: body.trim().to_string(),
    })
}
