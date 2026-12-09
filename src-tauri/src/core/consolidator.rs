use chrono::{Local, Timelike, Utc};

use crate::config::Settings;
use crate::core::amygdala::Amygdala;
use crate::core::memory::rewrite_persona_memory;
use crate::db::EpisodicDb;
use crate::schemas::{BeliefRecord, MemoryTopic};

#[derive(Debug, Clone)]
pub struct ZeroTokenConsolidationReport {
    pub beliefs_decayed: usize,
    pub beliefs_pruned: usize,
    pub mined_laws: Vec<String>,
    pub topics_updated: usize,
    pub persona_rewritten: bool,
}

/// Pure-Rust, 0-Token Sleep Consolidation Engine:
/// 1. Synaptic Homeostasis — decays all belief confidences (`x 0.92`) and prunes expired/weak beliefs.
/// 2. Hebbian Numeric Mining — discovers Sleep->HRV sensitivity and typical Home Arrival time directly from SQLite.
/// 3. Topic Dossier Synthesis — refreshes `memory_topics` from active structured beliefs + mined laws.
/// 4. Deterministic Behavioral Core Rendering — compiles `persona_memory.md` with zero LLM authorship.
pub fn run_zero_token_consolidation(
    settings: &Settings,
    db: &EpisodicDb,
    plasticity_locked: bool,
) -> Result<ZeroTokenConsolidationReport, String> {
    let (beliefs_decayed, beliefs_pruned) = if plasticity_locked {
        (0, 0)
    } else {
        let _ = Amygdala::run_decay_pass(db, Utc::now());
        db.decay_and_prune_beliefs(0.92, 0.25)?
    };

    let mut mined_laws: Vec<String> = Vec::new();

    // A. Mine Sleep -> HRV sensitivity from raw SQLite telemetry
    if let Ok(pairs) = db.get_sleep_hrv_pairs(200) {
        let short_hrvs: Vec<f64> = pairs
            .iter()
            .filter(|(hrs, _, _)| *hrs < 6.5)
            .map(|(_, hrv, _)| *hrv)
            .collect();
        let good_hrvs: Vec<f64> = pairs
            .iter()
            .filter(|(hrs, _, _)| *hrs >= 7.5)
            .map(|(_, hrv, _)| *hrv)
            .collect();
        if short_hrvs.len() >= 2 && good_hrvs.len() >= 2 {
            let short_avg = short_hrvs.iter().sum::<f64>() / (short_hrvs.len() as f64);
            let good_avg = good_hrvs.iter().sum::<f64>() / (good_hrvs.len() as f64);
            if good_avg > 1.0 {
                let drop_pct = ((short_avg - good_avg) / good_avg) * 100.0;
                mined_laws.push(format!(
                    "Sleep <6.5h averages {:.0} ms HRV vs {:.0} ms on >=7.5h ({:+.0}% delta).",
                    short_avg, good_avg, drop_pct
                ));
            }
        }
    }

    // B. Mine typical Home Arrival window from raw iOS geofence transitions
    if let Ok(arrivals) = db.get_home_arrival_timestamps(30) {
        if arrivals.len() >= 2 {
            let avg_min: f64 = arrivals
                .iter()
                .map(|dt| {
                    let loc = dt.with_timezone(&Local);
                    (loc.hour() * 60 + loc.minute()) as f64
                })
                .sum::<f64>()
                / (arrivals.len() as f64);
            let hh = ((avg_min.round() as u32) / 60) % 24;
            let mm = (avg_min.round() as u32) % 60;
            mined_laws.push(format!(
                "Typical home arrival averages around {:02}:{:02} local time ({} samples).",
                hh,
                mm,
                arrivals.len()
            ));
        }
    }

    // C. Refresh Topic Dossiers deterministically from active structured beliefs + mined laws
    let active_beliefs = db.list_active_beliefs(0.30).unwrap_or_default();
    let existing_topics = db.list_memory_topics().unwrap_or_default();
    let mut topics_updated = 0usize;

    if !plasticity_locked {
        for mut topic in existing_topics {
            let matching: Vec<&BeliefRecord> = active_beliefs
                .iter()
                .filter(|b| b.topic_slug == topic.slug)
                .take(6)
                .collect();

            let topic_laws: Vec<&String> = mined_laws
                .iter()
                .filter(|law| {
                    (topic.slug == "training_recovery" && law.contains("HRV"))
                        || (topic.slug == "home_and_evening" && law.contains("arrival"))
                })
                .collect();

            if matching.is_empty() && topic_laws.is_empty() {
                continue;
            }

            let mut lines: Vec<String> = Vec::new();
            for law in topic_laws {
                lines.push(format!("- [Mined] {law}"));
            }
            for b in matching {
                lines.push(format!("- {} (conf {:.0}%)", b.text, b.confidence * 100.0));
            }
            topic.summary_md = lines.join("\n");
            topic.updated_at = Utc::now();
            if db.upsert_memory_topic(&topic).is_ok() {
                topics_updated += 1;
            }
        }
    }

    // D. Deterministically render fixed-budget `persona_memory.md` (0 LLM tokens!)
    let mut persona_rewritten = false;
    if !plasticity_locked {
        let mut out = String::from(
            "# Behavioral Core (Compiled by 0-Token Rust Consolidator)\n\n\
             - Voice: warm, grounded close friend—contractions, zero metric spreadsheets unless asked.\n\
             - Protection vs. Challenge: protect energy when physiology is strained; challenge warmly when recovery is green and avoiding hard work.\n",
        );

        if !mined_laws.is_empty() {
            out.push_str("\n## Mined Personal Baselines\n");
            for law in &mined_laws {
                out.push_str(&format!("- {law}\n"));
            }
        }

        if !active_beliefs.is_empty() {
            out.push_str("\n## Active Durable Context\n");
            for b in active_beliefs.iter().take(8) {
                let ttl_tag = b
                    .expires_at
                    .map(|exp| {
                        let days = (exp - Utc::now()).num_days().max(0);
                        format!(" [~{days}d left]")
                    })
                    .unwrap_or_default();
                out.push_str(&format!("- [{}] {}{}\n", b.topic_slug, b.text, ttl_tag));
            }
        }

        if rewrite_persona_memory(&settings.persona_memory_path, &out).is_ok() {
            persona_rewritten = true;
        }
    }

    let _ = MemoryTopic::default_unused_guard;

    Ok(ZeroTokenConsolidationReport {
        beliefs_decayed,
        beliefs_pruned,
        mined_laws,
        topics_updated,
        persona_rewritten,
    })
}

trait MemoryTopicGuard {
    fn default_unused_guard() {}
}
impl MemoryTopicGuard for MemoryTopic {}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::memory::ensure_memory_initialized;
    use crate::schemas::{IosSignalPayload, TelemetryTick};
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn zero_token_consolidator_decays_beliefs_mines_correlations_and_renders_persona() {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("subcore_cons_{nanos}"));
        std::fs::create_dir_all(&dir).unwrap();

        let settings = Settings {
            mock_hardware: true,
            db_path: dir.join("subcortical.db"),
            dreams_path: dir.join("dreams.md"),
            scratchpad_path: dir.join("scratchpad.md"),
            persona_memory_path: dir.join("persona_memory.md"),
            inner_notebook_path: dir.join("inner_notebook.md"),
            sandbox_dir: dir.join("sandbox"),
            gallery_dir: dir.join("gallery"),
            local_cpu_watts: 0.6,
            api_port: 0,
            tick_interval_sec: 30,
            coros_poll_interval_min: 15,
            wiz_bulb_ips: vec![],
            agy_bin: "agy".to_string(),
            agy_model: String::new(),
            agy_effort: "low".to_string(),
            agy_timeout_sec: 30,
            ema_alpha: 0.2,
            ios_ingest_token: None,
            ntfy_topic_url: None,
            ntfy_token: None,
            apns_key_path: None,
            apns_key_id: None,
            apns_team_id: None,
            apns_bundle_id: "com.camggould.subcore".to_string(),
            focus_shortcut_on: "Subcore Evening DND".to_string(),
            focus_shortcut_off: "Subcore Focus Off".to_string(),
            home_arrival_wiz_brightness: 120,
            home_arrival_wiz_temp: 2700,
            latitude: None,
            longitude: None,
            totem_bin: "totem".to_string(),
            totem_url: None,
            totem_token: None,
            totem_arrival_scene: None,
            sandbox_github_repo: None,
            sandbox_deploy_url: None,
            creative_effort: "high".to_string(),
            creative_timeout_sec: 180,
            creative_max_steps: 20,
            small_llm_url: None,
            small_llm_model: "qwen2.5:3b".to_string(),
            small_llm_api_key: None,
            bsky_handle: None,
            bsky_app_password: None,
            bsky_pds_url: "https://bsky.social".to_string(),
            bsky_enabled: false,
        };
        let db = EpisodicDb::open(&settings.db_path).unwrap();
        ensure_memory_initialized(&settings, &db);

        // Seed durable belief + a weak belief that should prune immediately under decay
        db.upsert_belief("training_recovery", "Left calf tight after hills", 0.85, Some(7))
            .unwrap();
        db.upsert_belief("thought_patterns", "Transient noise fact", 0.26, None)
            .unwrap();

        // Seed Sleep->HRV telemetry samples
        for (hrs, hrv) in [(5.8, 48.0), (6.0, 50.0), (7.8, 74.0), (8.0, 76.0)] {
            let mut t = TelemetryTick::empty("coros");
            t.sleep_hours = Some(hrs);
            t.hrv_ms = Some(hrv);
            db.insert_telemetry_tick(&t).unwrap();
        }
        // Seed home arrival samples
        for _ in 0..2 {
            db.insert_ios_signal(&IosSignalPayload {
                event_type: "arrived_home".to_string(),
                location_context: Some("home".to_string()),
                ..Default::default()
            })
            .unwrap();
        }

        let report = run_zero_token_consolidation(&settings, &db, false).unwrap();
        assert!(report.persona_rewritten);
        assert_eq!(report.beliefs_pruned, 1, "weak belief 0.26*0.92 < 0.25 should be pruned");
        assert!(report.mined_laws.iter().any(|l| l.contains("Sleep <6.5h")));
        assert!(report.mined_laws.iter().any(|l| l.contains("Typical home arrival")));
        assert!(report.topics_updated >= 2);

        let rendered = std::fs::read_to_string(&settings.persona_memory_path).unwrap();
        assert!(rendered.contains("Left calf tight after hills"));
        assert!(rendered.contains("Sleep <6.5h"));
        assert!(!rendered.contains("Transient noise fact"));

        let _ = std::fs::remove_dir_all(dir);
    }
}
