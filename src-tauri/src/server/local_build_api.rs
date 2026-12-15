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
        tokio::spawn(async move {
            let who = req.triggered_by.clone();
            let outcome =
                crate::core::ios_deploy::run_ios_build_and_install(validated, who.clone()).await;
            let report = match &outcome {
                Ok(res) if res.lan_installed => {
                    info!("iOS deploy succeeded onto device ({}, triggered_by={who})", res.sha);
                    match res.ota_page_url.as_deref() {
                        Some(url) => format!("iOS app updated to `{}` on your iPhone (OTA: {url}).", res.sha),
                        None => format!("iOS app updated to `{}` on your iPhone.", res.sha),
                    }
                }
                Ok(res) => {
                    info!("iOS build {} published via OTA (triggered_by={who})", res.sha);
                    let msg = match res.ota_page_url.as_deref() {
                        Some(url) => format!("iOS build `{}` ready over Tailscale OTA — install here: {url}", res.sha),
                        None => format!("iOS build `{}` published over Tailscale OTA.", res.sha),
                    };
                    let _ = crate::actuators::push_apns::try_send_apns_push_with_kind(
                        &hub_bg.primary_state.settings,
                        &hub_bg.primary_state.db,
                        "Subcore iOS Update",
                        &msg,
                        Some("ios_ota_update"),
                    )
                    .await;
                    msg
                }
                Err(err) => {
                    warn!("iOS deploy did not finish: {err}");
                    format!("iOS deploy note: {err}")
                }
            };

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
    reason: Option<String>,
}

pub(super) async fn api_hub_local_build_rebuild(
    State(hub): State<Arc<AgentHub>>,
    body: Option<Json<LocalRebuildPayload>>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    let payload = body.map(|Json(p)| p).unwrap_or_default();
    let req = crate::core::local_rebuild::RebuildRequest {
        triggered_by: "human".to_string(),
        triggered_by_agent_id: None,
        channel: "ui".to_string(),
        reason: payload
            .reason
            .unwrap_or_else(|| "Human-triggered local rebuild from main".to_string()),
        force: payload.force,
    };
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
    let req = crate::core::ios_deploy::IosDeployRequest {
        triggered_by: "human".to_string(),
        triggered_by_agent_id: None,
        channel: "ui".to_string(),
        reason: payload
            .reason
            .unwrap_or_else(|| "Human-triggered iOS deploy from main".to_string()),
        force: true,
    };
    let res = hub
        .start_ios_deploy(req)
        .await
        .map_err(|e| (StatusCode::BAD_REQUEST, e))?;
    Ok(Json(res))
}
