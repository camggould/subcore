//! Thin HTTP handlers for Subcore's hub-wide Morning Brief endpoints.

use std::sync::Arc;

use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::Json;
use chrono::Utc;
use serde::Deserialize;

use crate::core::atelier::Atelier;
use crate::core::backchannel_tasks::{list_task_views_with_work, snapshot_live_studio_work};
use crate::core::commitment::load_commitments;
use crate::core::curiosity::CuriosityEngine;
use crate::core::morning_brief::{
    ack_brief, build_morning_brief, dismiss_brief_item, load_brief_cursor, AgentBriefSource,
    MorningBriefSnapshot,
};

use super::hub::AgentHub;
use super::rooms_api::{ordered_agent_entries, participant_chip};

#[derive(Deserialize, Default)]
pub(super) struct BriefQuery { #[serde(default)] hours: Option<u32> }

#[derive(Deserialize)]
pub(super) struct DismissBriefPayload { id: String, #[serde(default)] hours: Option<u32> }

async fn collect_hub_brief(hub: &AgentHub, requested_hours: Option<u32>) -> MorningBriefSnapshot {
    let now = Utc::now();
    let entries = ordered_agent_entries(hub);
    let mut sources = Vec::with_capacity(entries.len());

    for (prof, st) in entries {
        let ident = crate::load_agent_identity(&st.db);
        let chip = participant_chip(&prof, &ident);
        let (studio_active, studio_title, studio_phase, studio_step, studio_max_steps) = {
            let s = st.studio_status.lock().await;
            (s.active, s.title.clone(), s.phase.clone(), s.step, s.max_steps)
        };
        sources.push(AgentBriefSource {
            agent_id: prof.id, agent_name: chip.name,
            studio_active, studio_title, studio_phase, studio_step, studio_max_steps,
            atelier: Atelier::load(&st.db),
            commitments: load_commitments(&st.db),
            monologue: st.db.list_monologue_entries(24).unwrap_or_default(),
            experiences: st.db.list_agent_experiences(16).unwrap_or_default(),
            inner_notebook_md: CuriosityEngine::read_inner_notebook(&st.settings.inner_notebook_path),
        });
    }

    let live_map = snapshot_live_studio_work();
    let task_views = list_task_views_with_work(&hub.root_data_dir, &live_map, now);
    let pending_permissions = hub.primary_state.permission_requests.lock().map(|q| q.list_pending()).unwrap_or_default();
    let cursor = load_brief_cursor(&hub.root_data_dir);
    build_morning_brief(now, &cursor, requested_hours, &sources, &task_views, &pending_permissions)
}

pub(super) async fn api_hub_get_brief(
    State(hub): State<Arc<AgentHub>>, Query(query): Query<BriefQuery>,
) -> Json<serde_json::Value> {
    Json(serde_json::json!({ "ok": true, "brief": collect_hub_brief(&hub, query.hours).await }))
}

pub(super) async fn api_hub_ack_brief(
    State(hub): State<Arc<AgentHub>>,
) -> (StatusCode, Json<serde_json::Value>) {
    if let Err(err) = ack_brief(&hub.root_data_dir, Utc::now()) {
        return (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "ok": false, "error": err })));
    }
    (StatusCode::OK, Json(serde_json::json!({ "ok": true, "brief": collect_hub_brief(&hub, None).await })))
}

pub(super) async fn api_hub_dismiss_brief(
    State(hub): State<Arc<AgentHub>>, Json(body): Json<DismissBriefPayload>,
) -> (StatusCode, Json<serde_json::Value>) {
    if let Err(err) = dismiss_brief_item(&hub.root_data_dir, &body.id) {
        return (StatusCode::BAD_REQUEST, Json(serde_json::json!({ "ok": false, "error": err })));
    }
    (StatusCode::OK, Json(serde_json::json!({ "ok": true, "brief": collect_hub_brief(&hub, body.hours).await })))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::time::{SystemTime, UNIX_EPOCH};
    use axum::body::Body;
    use axum::http::Request;
    use tower::ServiceExt;

    use crate::config::{AgentProfile, Settings, SubcoreFileConfig};
    use crate::core::backchannel_tasks::{create_task, CreateTaskInput, TaskActor, TaskPriority, TaskStatus};
    use crate::core::permissions::PermissionScope;
    use crate::server::build_hub_router;
    use crate::AppState;

    #[tokio::test]
    async fn brief_endpoints_aggregate_dismiss_and_ack() {
        let nanos = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let root = std::env::temp_dir().join(format!("subcore_brief_api_{nanos}"));
        fs::create_dir_all(&root).unwrap();
        crate::config::save_file_config(&root.join("subcore.config.json"), &SubcoreFileConfig {
            onboarding_completed: true, agent_name: Some("Alpha".into()), mock_hardware: Some(true), ..Default::default()
        }).unwrap();

        let primary_state = Arc::new(AppState::new(Settings::for_agent_dir(&Settings::for_test(&root), &AgentProfile::default(), &root)).unwrap());
        let hub = Arc::new(AgentHub::boot(Arc::clone(&primary_state)));
        let task = create_task(&root, CreateTaskInput {
            title: "Ship morning brief".into(), status: Some(TaskStatus::Done), priority: Some(TaskPriority::High),
            assignee_id: Some("primary".into()), assignee_name: Some("Alpha".into()), note: Some("Verified green".into()),
            pr_url: Some("https://github.com/org/repo/pull/108".into()), room_id: Some("general".into()),
            created_by: "Alpha".into(), actor: TaskActor::Agent("primary".into()), ..Default::default()
        }).unwrap();
        primary_state.permission_requests.lock().unwrap().enqueue(
            "primary", Some("Alpha"), PermissionScope::Tool, "deploy_preview", "Publish staging build", Some("studio"),
        ).unwrap();

        let router = build_hub_router(Arc::clone(&hub));
        let send = |req: Request<Body>| {
            let r = router.clone();
            async move {
                let res = r.oneshot(req).await.unwrap();
                let st = res.status();
                let bytes = axum::body::to_bytes(res.into_body(), usize::MAX).await.unwrap();
                (st, serde_json::from_slice::<serde_json::Value>(&bytes).unwrap())
            }
        };

        let (st1, b1) = send(Request::builder().uri("/api/brief").body(Body::empty()).unwrap()).await;
        assert_eq!((st1, b1["ok"].as_bool(), b1["brief"]["counts"]["decisions"].as_u64(), b1["brief"]["counts"]["shipped"].as_u64()), (StatusCode::OK, Some(true), Some(2), Some(1)));

        let (st2, b2) = send(Request::builder().method("POST").uri("/api/brief/dismiss")
            .header("content-type", "application/json")
            .body(Body::from(format!(r#"{{"id":"pr:{}"}}"#, task.id))).unwrap()).await;
        assert_eq!((st2, b2["brief"]["counts"]["decisions"].as_u64()), (StatusCode::OK, Some(1)));

        let (st3, b3) = send(Request::builder().method("POST").uri("/api/brief/ack").body(Body::empty()).unwrap()).await;
        assert_eq!((st3, b3["brief"]["counts"]["shipped"].as_u64(), b3["brief"]["unread_count"].as_u64()), (StatusCode::OK, Some(0), Some(1)));

        let _ = fs::remove_dir_all(root);
    }
}
