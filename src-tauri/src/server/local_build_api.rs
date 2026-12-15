use std::collections::HashMap;
use std::sync::Arc;

use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::Json;
use serde::Deserialize;
use tracing::{info, warn};

use crate::AppState;

use super::hub::AgentHub;

impl AgentHub {
    /// Listen for validated agent-triggered `<deploy_ios />` requests from DM or Backchannel.
    pub(super) fn spawn_ios_deploy_listener(hub: Arc<Self>) {
        tokio::spawn(async move {
            let mut rx = crate::core::ios_deploy::ios_deploy_bus().subscribe();
            loop {
                match rx.recv().await {
                    Ok(req) => {
                        if let Err(err) = Arc::clone(&hub).start_ios_deploy(req).await {
                            warn!("Agent-triggered iOS deploy declined: {err}");
                        }
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                }
            }
        });
    }

    /// Validate and kick off a background iOS Release build & wireless `devicectl` install.
    pub async fn start_ios_deploy(
        self: Arc<Self>,
        req: crate::core::ios_deploy::IosDeployRequest,
    ) -> Result<serde_json::Value, String> {
        if crate::core::ios_deploy::is_ios_deploy_in_progress() {
            return Ok(serde_json::json!({
                "ok": true,
                "already_running": true,
                "progress": crate::core::ios_deploy::current_ios_progress(),
            }));
        }

        let cfg_path = self.primary_state.settings.config_path.clone();
        let req_check = req.clone();
        let validated = tokio::task::spawn_blocking(move || {
            crate::core::ios_deploy::validate_ios_deploy_request(&cfg_path, &req_check)
        })
        .await
        .map_err(|e| format!("iOS deploy validation task failed: {e}"))??;

        let target_sha = validated.target_ios_sha.clone();
        crate::core::ios_deploy::set_ios_progress(
            "checking",
            4,
            format!("Starting iOS build ({target_sha})…"),
            Some(req.triggered_by.clone()),
            Some(target_sha.clone()),
        );

        let hub_bg = Arc::clone(&self);
        let target_sha_bg = target_sha.clone();
        tokio::spawn(async move {
            let who = req.triggered_by.clone();
            let reason = req.reason.clone();
            let outcome =
                crate::core::ios_deploy::run_ios_build_and_install(validated, who.clone()).await;
            let (report, push_body) =
                format_ios_deploy_chat_report(&outcome, &target_sha_bg, &who, &reason);
            match &outcome {
                Ok(res) if res.lan_installed => {
                    info!("iOS deploy succeeded onto device ({}, triggered_by={who})", res.sha);
                }
                Ok(res) => {
                    info!("iOS build {} published via OTA (triggered_by={who})", res.sha);
                    if let Some(ref body) = push_body {
                        let _ = crate::actuators::push_apns::try_send_apns_push_with_kind(
                            &hub_bg.primary_state.settings,
                            &hub_bg.primary_state.db,
                            "Subcore iOS Update",
                            body,
                            Some("ios_ota_update"),
                        )
                        .await;
                    }
                }
                Err(err) => {
                    warn!("iOS deploy did not finish: {err}");
                }
            }

            // Report back cleanly in Backchannel or DM when triggered by an agent or auto-rebuild.
            if req.channel == "backchannel" || req.channel == "dm" {
                let all_entries: Vec<(crate::config::AgentProfile, Arc<AppState>)> = hub_bg
                    .entries
                    .read()
                    .map(|m| {
                        m.values()
                            .map(|e| (e.profile.clone(), Arc::clone(&e.state)))
                            .collect()
                    })
                    .unwrap_or_default();

                if req.channel == "backchannel" {
                    let (sid, sname, saccent, savatar) = req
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
                                req.triggered_by.clone(),
                                "#38bdf8".to_string(),
                                None,
                            )
                        });
                    let _ = crate::core::backchannel::append_backchannel_message(
                        &hub_bg.root_data_dir,
                        &sid,
                        &sname,
                        &saccent,
                        savatar,
                        &report,
                        None,
                    );
                    let _ = hub_bg
                        .primary_state
                        .emit_activation("chat_sync", 0.85, 0.2, "backchannel_sync", "ios_deploy")
                        .await;
                } else {
                    let target_state = req
                        .triggered_by_agent_id
                        .as_deref()
                        .and_then(|aid| all_entries.iter().find(|(p, _)| p.id == aid))
                        .map(|(_, st)| Arc::clone(st))
                        .unwrap_or_else(|| Arc::clone(&hub_bg.primary_state));
                    let _ = target_state.db.insert_chat_message(
                        "assistant",
                        &report,
                        Some("iOS Deploy"),
                        true,
                    );
                    let _ = target_state
                        .emit_activation("chat_sync", 0.9, 0.2, "assistant_reply", "ios_deploy")
                        .await;
                }
            }
        });

        Ok(serde_json::json!({
            "ok": true,
            "started": true,
            "target_ios_sha": target_sha,
            "progress": crate::core::ios_deploy::current_ios_progress(),
        }))
    }
}

pub(super) async fn api_hub_local_build_status(
    State(hub): State<Arc<AgentHub>>,
    Query(params): Query<HashMap<String, String>>,
) -> Json<serde_json::Value> {
    let force_fetch = params
        .get("fetch")
        .map(|v| v == "1" || v.eq_ignore_ascii_case("true"))
        .unwrap_or(false);
    let cfg_path = hub.primary_state.settings.config_path.clone();
    let status = tokio::task::spawn_blocking(move || {
        crate::core::local_rebuild::check_local_build_status(&cfg_path, force_fetch)
    })
    .await
    .unwrap_or_else(|_| crate::core::local_rebuild::LocalBuildStatus {
        configured: false,
        local_repo_path: None,
        codesign_identity: None,
        allow_agent_rebuild: false,
        running_sha: crate::core::local_rebuild::RUNNING_GIT_SHA.to_string(),
        main_sha: None,
        current_branch: None,
        working_tree_clean: false,
        behind_count: 0,
        recent_commits: Vec::new(),
        app_bundle_writable: false,
        cooldown_remaining_secs: 0,
        progress: crate::core::local_rebuild::current_progress(),
        error: Some("Failed inspecting local build status".to_string()),
    });
    Json(serde_json::to_value(status).unwrap_or_else(|_| serde_json::json!({ "configured": false })))
}

#[derive(Deserialize, Default)]
pub(super) struct LocalRebuildPayload {
    #[serde(default)]
    force: bool,
    #[serde(default)]
    bypass_cooldown: bool,
    #[serde(default)]
    reason: Option<String>,
}

fn build_human_rebuild_request(
    payload: LocalRebuildPayload,
) -> crate::core::local_rebuild::RebuildRequest {
    let reason = payload
        .reason
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| {
            if payload.bypass_cooldown {
                "Human force-rebuild (cooldown bypassed)".to_string()
            } else {
                "Human-triggered local rebuild from main".to_string()
            }
        });
    crate::core::local_rebuild::RebuildRequest {
        triggered_by: "human".to_string(),
        triggered_by_agent_id: None,
        channel: "ui".to_string(),
        reason,
        force: payload.force || payload.bypass_cooldown,
    }
}

pub(super) async fn api_hub_local_build_rebuild(
    State(hub): State<Arc<AgentHub>>,
    body: Option<Json<LocalRebuildPayload>>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    let payload = body.map(|Json(p)| p).unwrap_or_default();
    let req = build_human_rebuild_request(payload);
    let res = hub
        .start_local_rebuild(req)
        .await
        .map_err(|e| (StatusCode::BAD_REQUEST, e))?;
    Ok(Json(res))
}

pub(super) async fn api_hub_ios_devices() -> Json<serde_json::Value> {
    let res = tokio::task::spawn_blocking(crate::core::ios_deploy::list_paired_ios_devices)
        .await
        .unwrap_or_else(|e| Err(format!("Device scan task failed: {e}")));
    match res {
        Ok(devices) => Json(serde_json::json!({ "ok": true, "devices": devices })),
        Err(err) => Json(serde_json::json!({ "ok": false, "devices": [], "error": err })),
    }
}

pub(super) async fn api_hub_ios_deploy_status(
    State(hub): State<Arc<AgentHub>>,
) -> Json<serde_json::Value> {
    let cfg_path = hub.primary_state.settings.config_path.clone();
    let st = tokio::task::spawn_blocking(move || {
        crate::core::ios_deploy::check_ios_deploy_status(&cfg_path)
    })
    .await
    .unwrap_or_else(|_| crate::core::ios_deploy::IosDeployStatus {
        configured: false,
        device_id: None,
        auto_deploy_on_rebuild: false,
        signing_configured: false,
        main_ios_sha: None,
        last_deployed_sha: None,
        pending_sha: None,
        behind_count: 0,
        recent_ios_commits: Vec::new(),
        cooldown_remaining_secs: 0,
        progress: crate::core::ios_deploy::current_ios_progress(),
        error: Some("Failed inspecting iOS deploy status".to_string()),
    });
    Json(serde_json::to_value(st).unwrap_or_else(|_| serde_json::json!({ "configured": false })))
}

pub(super) async fn api_hub_ios_deploy(
    State(hub): State<Arc<AgentHub>>,
    body: Option<Json<LocalRebuildPayload>>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    let payload = body.map(|Json(p)| p).unwrap_or_default();
    let reason = payload
        .reason
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| {
            if payload.bypass_cooldown {
                "Human force iOS deploy (cooldown bypassed)".to_string()
            } else {
                "Human-triggered iOS deploy from main".to_string()
            }
        });
    let req = crate::core::ios_deploy::IosDeployRequest {
        triggered_by: "human".to_string(),
        triggered_by_agent_id: None,
        channel: "ui".to_string(),
        reason,
        force: true,
    };
    let res = hub
        .start_ios_deploy(req)
        .await
        .map_err(|e| (StatusCode::BAD_REQUEST, e))?;
    Ok(Json(res))
}

/// Build a rich `device_deploy` / `device_deploy_error` chat card plus an optional plain-text
/// APNs push preview for an iOS build/install outcome.
pub(crate) fn format_ios_deploy_chat_report(
    outcome: &Result<crate::core::ios_deploy::IosDeployOutcome, String>,
    target_sha: &str,
    triggered_by: &str,
    reason: &str,
) -> (String, Option<String>) {
    use crate::app::tags::{format_rich_action_card, ActionCardLink};
    match outcome {
        Ok(res) => {
            let (title, subtitle, mode_line, link_label, link_primary, push) = if res.lan_installed {
                ("iOS App Updated", format!("Installed build {} on device", res.sha), "Installed wirelessly on device", "OTA Release", false, None)
            } else {
                let push_msg = match res.ota_page_url.as_deref() {
                    Some(url) => format!("iOS build {} ready to install: {url}", res.sha),
                    None => format!("iOS build {} published over Tailscale OTA.", res.sha),
                };
                ("iOS Update Ready", format!("Build {} ready over Tailscale OTA", res.sha), "Published over Tailscale OTA", "Install Update", true, Some(push_msg))
            };
            let links: Vec<ActionCardLink> = res.ota_page_url.as_deref()
                .map(|u| ActionCardLink { label: link_label.into(), url: u.into(), primary: link_primary })
                .into_iter().collect();
            let mut details = vec![format!("Build {}", res.sha), mode_line.to_string()];
            if let Some(subj) = res.commit_subject.as_deref().filter(|s| !s.is_empty()) { details.push(subj.into()); }
            for c in res.commits_summary.iter().take(4) {
                if !details.iter().any(|d| d == c) { details.push(c.clone()); }
            }
            if !triggered_by.trim().is_empty() { details.push(format!("Triggered by {}", triggered_by.trim())); }
            (format_rich_action_card("device_deploy", title, Some(&subtitle), res.ota_page_url.as_deref(), &links, &details), push)
        }
        Err(err) => {
            let sub: String = err.lines().next().unwrap_or(err).trim().chars().take(120).collect();
            let mut details = vec![format!("Target build {target_sha}")];
            if !reason.trim().is_empty() { details.push(reason.trim().to_string()); }
            details.extend(err.lines().map(str::trim).filter(|l| !l.is_empty()).take(5).map(str::to_string));
            (format_rich_action_card("device_deploy_error", "iOS Deploy Paused", Some(&sub), None, &[], &details), None)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::ios_deploy::IosDeployOutcome;

    fn parse_card(raw: &str) -> serde_json::Value {
        assert!(raw.starts_with("[[action_card:") && raw.ends_with("]]"));
        serde_json::from_str(&raw["[[action_card:".len()..raw.len() - 2]).expect("valid card json")
    }

    #[test]
    fn formats_ota_lan_error_and_kickoff_ios_deploy_cards() {
        let ota = Ok(IosDeployOutcome {
            sha: "65fe00e".into(), lan_installed: false,
            ota_page_url: Some("https://ota.example.test/releases/65fe00e".into()), ota_install_url: None,
            commit_subject: Some("fix(ios): dynamic composer growth".into()),
            commits_summary: vec!["65fe00e fix(ios): dynamic composer growth".into()],
        });
        let (card, push) = format_ios_deploy_chat_report(&ota, "65fe00e", "Agent", "Deploy iOS");
        let v = parse_card(&card);
        assert_eq!(v["kind"], "device_deploy");
        assert_eq!(v["title"], "iOS Update Ready");
        assert_eq!(v["links"][0]["label"], "Install Update");
        assert_eq!(v["links"][0]["primary"], true);
        assert_eq!(v["links"][0]["url"], "https://ota.example.test/releases/65fe00e");
        assert!(v["details"].as_array().unwrap().iter().any(|d| d == "Build 65fe00e"));
        let push_body = push.expect("ota push preview");
        assert!(!push_body.contains("[[action_card:") && push_body.contains("https://ota.example.test/releases/65fe00e"));

        let lan = Ok(IosDeployOutcome {
            sha: "abc1234".into(), lan_installed: true, ota_page_url: None, ota_install_url: None,
            commit_subject: Some("feat(ios): polish cards".into()), commits_summary: vec![],
        });
        let (lan_card, lan_push) = format_ios_deploy_chat_report(&lan, "abc1234", "Agent", "Deploy");
        assert_eq!(parse_card(&lan_card)["title"], "iOS App Updated");
        assert!(lan_push.is_none());

        let (err_card, err_push) = format_ios_deploy_chat_report(&Err("Device is locked".into()), "abc1234", "Agent", "Deploy");
        let ev = parse_card(&err_card);
        assert_eq!(ev["kind"], "device_deploy_error");
        assert_eq!(ev["subtitle"], "Device is locked");
        assert!(err_push.is_none());

        let kickoff = crate::app::tags::format_deploy_kickoff_card(true, &Ok("65fe00e".into()), "Push iOS fix");
        let kv = parse_card(&kickoff);
        assert_eq!(kv["kind"], "device_deploy");
        assert_eq!(kv["title"], "Deploying iOS App");
    }

    #[test]
    fn cooldown_skipped_cards_emit_force_action_and_non_cooldown_cards_do_not() {
        let skipped = crate::app::tags::format_deploy_kickoff_card(
            false,
            &Err("Rebuild cooldown active (142s remaining) to prevent restart loops.".into()),
            "Apply merged PR #74",
        );
        let sv = parse_card(&skipped);
        assert_eq!(sv["kind"], "device_deploy_error");
        assert_eq!(sv["title"], "Rebuild Skipped");
        assert_eq!(sv["actions"][0]["id"], "force_rebuild");
        assert_eq!(sv["actions"][0]["label"], "Rebuild anyway");
        assert_eq!(sv["actions"][0]["primary"], true);
        assert_eq!(sv["actions"][0]["reason"], "Apply merged PR #74");

        let ios_skipped = crate::app::tags::format_deploy_kickoff_card(
            true,
            &Err("iOS deploy cooldown active (88s remaining).".into()),
            "",
        );
        let iv = parse_card(&ios_skipped);
        assert_eq!(iv["title"], "iOS Deploy Skipped");
        assert_eq!(iv["actions"][0]["id"], "force_ios_deploy");
        assert_eq!(iv["actions"][0]["label"], "Deploy anyway");
        assert_eq!(iv["actions"][0]["primary"], true);

        let dirty = crate::app::tags::format_deploy_kickoff_card(
            false,
            &Err("Local repo has uncommitted tracked changes — commit or stash them before rebuilding.".into()),
            "Apply merged PR #74",
        );
        let dv = parse_card(&dirty);
        assert_eq!(dv["title"], "Rebuild Skipped");
        assert!(dv.get("actions").is_none());
    }

    #[test]
    fn human_bypass_cooldown_payload_builds_forced_human_request() {
        let req = build_human_rebuild_request(LocalRebuildPayload {
            force: false,
            bypass_cooldown: true,
            reason: None,
        });
        assert_eq!(req.triggered_by, "human");
        assert!(req.triggered_by_agent_id.is_none());
        assert_eq!(req.channel, "ui");
        assert!(req.force);
        assert!(req.reason.contains("cooldown bypassed"));

        let custom = build_human_rebuild_request(LocalRebuildPayload {
            force: false,
            bypass_cooldown: false,
            reason: Some("  Rebuild after merge  ".into()),
        });
        assert!(!custom.force);
        assert_eq!(custom.reason, "Rebuild after merge");
    }
}
