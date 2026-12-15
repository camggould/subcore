use std::sync::Arc;
use std::time::Duration;

use tracing::{info, warn};

use crate::AppState;

use super::hub::AgentHub;

impl AgentHub {
    /// Listen for validated agent-triggered `<rebuild_app />` requests dispatched from DM or Backchannel.
    pub(super) fn spawn_rebuild_listener(hub: Arc<Self>) {
        tokio::spawn(async move {
            let mut rx = crate::core::local_rebuild::rebuild_bus().subscribe();
            loop {
                match rx.recv().await {
                    Ok(req) => {
                        if let Err(err) = Arc::clone(&hub).start_local_rebuild(req).await {
                            warn!("Agent-triggered local rebuild declined: {err}");
                        }
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                }
            }
        });
    }

    /// Gracefully quiesce all running agents, pause active Studio loops with full goal snapshots,
    /// flush SQLite WALs & insula state, stop managed `totemd`, and persist `restart_handoff.json`.
    async fn prepare_graceful_shutdown(
        &self,
        req: &crate::core::local_rebuild::RebuildRequest,
        staged: &crate::core::local_rebuild::StagedRebuild,
    ) -> Result<(), String> {
        let entries: Vec<(crate::config::AgentProfile, Arc<AppState>)> = self
            .entries
            .read()
            .map(|m| {
                m.values()
                    .map(|e| (e.profile.clone(), Arc::clone(&e.state)))
                    .collect()
            })
            .unwrap_or_default();

        let mut interrupted_studios = Vec::new();
        for (prof, st) in &entries {
            // Capture and cleanly cancel any active Studio session so it resumes automatically post-boot.
            {
                let mut studio = st.studio_status.lock().await;
                if studio.active {
                    st.studio_cancel
                        .store(true, std::sync::atomic::Ordering::SeqCst);
                    st.studio_cancel_notify.notify_waiters();
                    interrupted_studios.push(crate::core::local_rebuild::InterruptedStudio {
                        agent_id: prof.id.clone(),
                        agent_name: crate::load_agent_identity(&st.db).name,
                        title: studio
                            .title
                            .clone()
                            .unwrap_or_else(|| "Active Studio session".to_string()),
                        goal: studio
                            .goal
                            .clone()
                            .unwrap_or_else(|| "Continue active workbench task".to_string()),
                        step: studio.step,
                        max_steps: studio.max_steps,
                        last_note: studio.last_note.clone(),
                        origin: studio.origin.clone(),
                    });
                    studio.phase = Some("Paused for clean rebuild…".to_string());
                }
            }
            // Persist latest insula state & checkpoint SQLite WAL so zero state is lost.
            {
                let ins = st.insula.lock().await;
                if let Ok(json) = serde_json::to_string(&ins.state) {
                    let _ = st.db.set_kv(crate::INSULA_STATE_KV_KEY, &json);
                }
            }
            st.db.checkpoint_wal();
        }

        crate::actuators::totem::stop_managed_totemd().await;

        let handoff = crate::core::local_rebuild::RestartHandoff {
            triggered_by: req.triggered_by.clone(),
            triggered_by_agent_id: req.triggered_by_agent_id.clone(),
            channel: req.channel.clone(),
            reason: req.reason.clone(),
            from_sha: crate::core::local_rebuild::RUNNING_GIT_SHA.to_string(),
            target_sha: staged.target_sha.clone(),
            commits_summary: staged.commits_summary.clone(),
            interrupted_studios,
            ios_changed: staged.ios_changed,
            initiated_at: chrono::Utc::now().to_rfc3339(),
        };
        crate::core::local_rebuild::write_restart_handoff(&self.root_data_dir, &handoff)
    }

    /// Validate and launch the background Pull -> Test -> Release Build -> Sign -> Quiesce -> Swap pipeline.
    pub async fn start_local_rebuild(
        self: Arc<Self>,
        req: crate::core::local_rebuild::RebuildRequest,
    ) -> Result<serde_json::Value, String> {
        if crate::core::local_rebuild::is_rebuild_in_progress() {
            let p = crate::core::local_rebuild::current_progress();
            return Ok(serde_json::json!({
                "ok": true,
                "already_running": true,
                "progress": p,
            }));
        }

        let cfg_path = self.primary_state.settings.config_path.clone();
        let req_check = req.clone();
        let validated = tokio::task::spawn_blocking(move || {
            crate::core::local_rebuild::validate_rebuild_request(&cfg_path, &req_check)
        })
        .await
        .map_err(|e| format!("Rebuild validation task failed: {e}"))??;

        let target_sha = validated.target_sha.clone();
        crate::core::local_rebuild::set_progress(
            "checking",
            4,
            format!("Starting local rebuild to {target_sha}…"),
            Some(req.triggered_by.clone()),
            Some(target_sha.clone()),
        );

        let hub_bg = Arc::clone(&self);
        tokio::spawn(async move {
            let who = req.triggered_by.clone();
            match crate::core::local_rebuild::build_and_stage_local_app(validated, who.clone())
                .await
            {
                Ok(staged) => {
                    crate::core::local_rebuild::set_progress(
                        "restarting",
                        96,
                        format!(
                            "Verified {}. Quiescing agents & relaunching…",
                            staged.target_sha
                        ),
                        Some(who.clone()),
                        Some(staged.target_sha.clone()),
                    );
                    if let Err(err) = hub_bg.prepare_graceful_shutdown(&req, &staged).await {
                        crate::core::local_rebuild::set_progress(
                            "error",
                            0,
                            format!("Graceful shutdown prep failed: {err}"),
                            Some(who),
                            Some(staged.target_sha),
                        );
                        return;
                    }
                    // Give the UI one beat to observe "restarting" before exiting.
                    tokio::time::sleep(Duration::from_millis(650)).await;
                    if let Err(err) =
                        crate::core::local_rebuild::spawn_atomic_swap_and_exit(&staged)
                    {
                        crate::core::local_rebuild::set_progress(
                            "error",
                            0,
                            err,
                            Some(who),
                            Some(staged.target_sha),
                        );
                    }
                }
                Err(err) => {
                    warn!("Local rebuild failed: {err}");
                    crate::core::local_rebuild::set_progress(
                        "error",
                        0,
                        err,
                        Some(who),
                        None,
                    );
                }
            }
        });

        Ok(serde_json::json!({
            "ok": true,
            "started": true,
            "target_sha": target_sha,
            "progress": crate::core::local_rebuild::current_progress(),
        }))
    }

    /// Runs once on startup: if `restart_handoff.json` exists, restores continuity across all
    /// agents, resumes any Studio sessions paused by the rebuild, and posts a concise check-in.
    pub(super) fn spawn_post_restart_recovery(hub: Arc<Self>) {
        let Some(handoff) =
            crate::core::local_rebuild::take_restart_handoff(&hub.root_data_dir)
        else {
            return;
        };
        tokio::spawn(async move {
            // Let HTTP listener, totemd auto-start, and background loops finish booting cleanly.
            tokio::time::sleep(Duration::from_secs(4)).await;

            let running_sha = crate::core::local_rebuild::RUNNING_GIT_SHA.to_string();
            let upgraded = running_sha != handoff.from_sha;
            let commits_brief = if handoff.commits_summary.is_empty() {
                String::new()
            } else {
                format!(
                    " ({})",
                    handoff
                        .commits_summary
                        .iter()
                        .take(3)
                        .cloned()
                        .collect::<Vec<_>>()
                        .join("; ")
                )
            };

            let all_entries: Vec<(crate::config::AgentProfile, Arc<AppState>)> = hub
                .entries
                .read()
                .map(|m| {
                    m.values()
                        .map(|e| (e.profile.clone(), Arc::clone(&e.state)))
                        .collect()
                })
                .unwrap_or_default();

            let payload_json = serde_json::json!({
                "from_sha": handoff.from_sha,
                "running_sha": running_sha,
                "target_sha": handoff.target_sha,
                "upgraded": upgraded,
                "triggered_by": handoff.triggered_by,
                "channel": handoff.channel,
                "reason": handoff.reason,
                "commits": handoff.commits_summary,
                "resumed_studios": handoff.interrupted_studios.len(),
            })
            .to_string();

            for (_prof, st) in &all_entries {
                let _ = st
                    .db
                    .insert_episodic_event("app_restarted_after_rebuild", &payload_json);
                let _ = st
                    .emit_activation(
                        "chat_sync",
                        0.85,
                        0.2,
                        "rebuild_recovered",
                        format!("Back online on {running_sha}"),
                    )
                    .await;
            }

            // Resume any Studio sessions that were cleanly paused right before the rebuild.
            let mut resumed_titles: Vec<String> = Vec::new();
            for paused in &handoff.interrupted_studios {
                if let Some((_prof, st)) =
                    all_entries.iter().find(|(p, _)| p.id == paused.agent_id)
                {
                    let resume_goal = format!(
                        "{}\n\n[Restart recovery: Subcore rebuilt cleanly from {} to {}. Your previous Studio session '{}' paused at step {}/{} (last note: {}). Verify state and continue cleanly without duplicating completed work.]",
                        paused.goal,
                        handoff.from_sha,
                        running_sha,
                        paused.title,
                        paused.step,
                        paused.max_steps,
                        paused.last_note.as_deref().unwrap_or("none"),
                    );
                    let _ = std::fs::OpenOptions::new()
                        .create(true)
                        .append(true)
                        .open(&st.settings.inner_notebook_path)
                        .and_then(|mut f| {
                            use std::io::Write;
                            writeln!(
                                f,
                                "\n- [{}] Restart recovery ({} -> {}): resuming Studio '{}' from step {}/{}.",
                                chrono::Local::now().format("%Y-%m-%d %H:%M"),
                                handoff.from_sha,
                                running_sha,
                                paused.title,
                                paused.step,
                                paused.max_steps
                            )
                        });
                    let resume_origin = paused
                        .origin
                        .clone()
                        .unwrap_or(crate::core::studio_origin::StudioOrigin::Dm);
                    if st
                        .spawn_creative_studio_loop_with_origin(
                            resume_goal,
                            Some(paused.title.clone()),
                            format!("Recovered on {running_sha} — resuming…"),
                            None,
                            format!(
                                "Recovered automatically after Subcore rebuild ({} -> {}).",
                                handoff.from_sha, running_sha
                            ),
                            Vec::new(),
                            resume_origin,
                            None,
                        )
                        .await
                    {
                        resumed_titles.push(format!("{}: {}", paused.agent_name, paused.title));
                    }
                }
            }

            let resumed_suffix = if resumed_titles.is_empty() {
                String::new()
            } else {
                format!(" Resuming paused Studio: {}.", resumed_titles.join(", "))
            };
            let push_status_line = if upgraded {
                format!(
                    "Back online on {running_sha} (from {}{commits_brief}). Systems recovered.{resumed_suffix}",
                    handoff.from_sha
                )
            } else {
                format!(
                    "Back online on {running_sha} after rebuild. Systems recovered.{resumed_suffix}"
                )
            };
            let chat_card = format_rebuild_recovery_chat_report(
                &running_sha,
                &handoff,
                &resumed_titles,
            );

            match handoff.channel.as_str() {
                "backchannel" => {
                    let (sender_id, sender_name, sender_accent, sender_avatar) = handoff
                        .triggered_by_agent_id
                        .as_deref()
                        .and_then(|aid| all_entries.iter().find(|(p, _)| p.id == aid))
                        .map(|(p, st)| {
                            let ident = crate::load_agent_identity(&st.db);
                            (p.id.clone(), ident.name, p.accent.clone(), ident.avatar_url)
                        })
                        .unwrap_or_else(|| {
                            (
                                "primary".to_string(),
                                handoff.triggered_by.clone(),
                                "#38bdf8".to_string(),
                                None,
                            )
                        });
                    let _ = crate::core::backchannel::append_backchannel_message(
                        &hub.root_data_dir,
                        &sender_id,
                        &sender_name,
                        &sender_accent,
                        sender_avatar,
                        &chat_card,
                        None,
                    );
                    let _ = hub
                        .primary_state
                        .emit_activation(
                            "chat_sync",
                            0.9,
                            0.2,
                            "backchannel_sync",
                            "post_rebuild_recovery",
                        )
                        .await;
                }
                "dm" => {
                    let target_state = handoff
                        .triggered_by_agent_id
                        .as_deref()
                        .and_then(|aid| all_entries.iter().find(|(p, _)| p.id == aid))
                        .map(|(_, st)| Arc::clone(st))
                        .unwrap_or_else(|| Arc::clone(&hub.primary_state));
                    let ident = crate::load_agent_identity(&target_state.db);
                    let _ = target_state.db.insert_chat_message(
                        "assistant",
                        &chat_card,
                        Some("Rebuild recovery"),
                        true,
                    );
                    let _ = target_state
                        .emit_activation(
                            "chat_sync",
                            0.95,
                            0.25,
                            "assistant_reply",
                            "rebuild_recovered",
                        )
                        .await;
                    let _ = crate::actuators::push_apns::try_send_apns_push_with_kind(
                        &target_state.settings,
                        &target_state.db,
                        &ident.name,
                        &push_status_line,
                        Some("chat_reply"),
                    )
                    .await;
                }
                _ => {
                    // Human UI rebuild: notify any agent whose Studio session was resumed.
                    for paused in &handoff.interrupted_studios {
                        if let Some((_, st)) =
                            all_entries.iter().find(|(p, _)| p.id == paused.agent_id)
                        {
                            let _ = st.db.insert_chat_message(
                                "assistant",
                                &format!(
                                    "Back online on `{running_sha}` — picking Studio `{}` back up from step {}/{}.",
                                    paused.title, paused.step, paused.max_steps
                                ),
                                Some("Rebuild recovery"),
                                true,
                            );
                        }
                    }
                }
            }

            info!(
                "Subcore post-restart recovery complete: {} -> {} (channel={}, resumed_studios={}, ios_changed={})",
                handoff.from_sha,
                running_sha,
                handoff.channel,
                resumed_titles.len(),
                handoff.ios_changed
            );

            // If merged commits touched `ios/` and auto-deploy is enabled for a paired device,
            // build and wirelessly push the iOS update cleanly in the background.
            if handoff.ios_changed {
                let cfg = crate::config::load_file_config(&hub.primary_state.settings.config_path);
                if cfg.auto_deploy_ios_on_rebuild.unwrap_or(false)
                    && cfg
                        .ios_device_id
                        .as_deref()
                        .is_some_and(|s| !s.trim().is_empty())
                {
                    let ios_req = crate::core::ios_deploy::IosDeployRequest {
                        triggered_by: handoff.triggered_by.clone(),
                        triggered_by_agent_id: handoff.triggered_by_agent_id.clone(),
                        channel: handoff.channel.clone(),
                        reason: format!("Auto-deploying iOS changes from {running_sha}"),
                        force: true,
                    };
                    if let Err(err) = Arc::clone(&hub).start_ios_deploy(ios_req).await {
                        warn!("Post-rebuild iOS auto-deploy skipped: {err}");
                    }
                }
            }
        });
    }
}

pub(crate) fn format_rebuild_recovery_chat_report(
    running_sha: &str,
    handoff: &crate::core::local_rebuild::RestartHandoff,
    resumed_titles: &[String],
) -> String {
    let upgraded = running_sha != handoff.from_sha;
    let title = if upgraded { "App Updated" } else { "App Rebuilt" };
    let subtitle = if upgraded { format!("Running {running_sha} (from {})", handoff.from_sha) } else { format!("Running {running_sha}") };
    let mut details: Vec<String> = handoff.commits_summary.iter().take(5).map(|c| c.trim().to_string()).filter(|c| !c.is_empty()).collect();
    if !resumed_titles.is_empty() { details.push(format!("Resumed Studio: {}", resumed_titles.join(", "))); }
    if !handoff.triggered_by.trim().is_empty() { details.push(format!("Triggered by {}", handoff.triggered_by.trim())); }
    crate::app::tags::format_rich_action_card("device_deploy", title, Some(&subtitle), None, &[], &details)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::local_rebuild::RestartHandoff;

    #[test]
    fn formats_rebuild_recovery_as_device_deploy_card() {
        let handoff = RestartHandoff {
            triggered_by: "Agent".into(), triggered_by_agent_id: Some("primary".into()),
            channel: "dm".into(), reason: "Pull latest merged main".into(),
            from_sha: "1111aaa".into(), target_sha: "2222bbb".into(),
            commits_summary: vec!["2222bbb feat: rich deploy cards".into()],
            interrupted_studios: vec![], ios_changed: false, initiated_at: "2026-12-15T12:00:00Z".into(),
        };
        let card = format_rebuild_recovery_chat_report("2222bbb", &handoff, &["Agent: Layout Polish".into()]);
        let v: serde_json::Value = serde_json::from_str(&card["[[action_card:".len()..card.len() - 2]).expect("valid card json");
        assert_eq!(v["kind"], "device_deploy");
        assert_eq!(v["title"], "App Updated");
        assert_eq!(v["subtitle"], "Running 2222bbb (from 1111aaa)");
        assert!(v["details"].as_array().unwrap().iter().any(|d| d == "Resumed Studio: Agent: Layout Polish"));
    }
}
