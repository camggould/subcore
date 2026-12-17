//! App-layer Subcortex Commitment-to-Studio Loop & Unified Local Turn Classifier.
//!
//! Bridges deterministic commitments (claimed `<task>` items, busy-queued `<studio_delegate>`
//! requests, externally assigned `Active` tasks) and semantic commitments classified by the
//! local `SmallModel` (`core::commitment`) directly into Studio execution via `agency_wake`.

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use chrono::{DateTime, Local, Utc};
use tracing::info;

use crate::core::backchannel_tasks::{TaskActor, TaskStatus, UpdateTaskInput};
use crate::core::commitment::{
    build_subcortex_turn_classifier_prompt, enqueue_commitment, has_dispatchable_work,
    load_commitments, mark_commitment_dispatched, parse_subcortex_turn_classification,
    prune_commitments, reconcile_commitment_end, recover_orphaned_dispatched,
    revert_commitment_pending, save_commitments, select_next_dispatchable, CommitmentChannel,
    CommitmentSource, EnqueueCommitmentRequest, SubcortexTurnClassification, TurnClassifierInput,
};
use crate::core::studio_context::format_trigger_brief;
use crate::core::studio_continuation::{
    evaluate_studio_continuation, load_continuation_state,
    reset_continuation_chain_on_manual_start, save_continuation_state, ContinuationDecision,
    ContinuationProspect, ContinuationStopReason, StudioContinuationPolicy, StudioRunOutcome,
};
use crate::core::studio_origin::StudioOrigin;
use crate::core::task_trigger::TurnExecutionEvidence;
use crate::cortex::small_model::SmallModel;
use crate::db::EpisodicDb;
use crate::schemas::BrainActivationEvent;
use crate::{AppState, INSULA_STATE_KV_KEY};

use super::studio_tags::{StudioDelegateCall, StudioTagParse};

pub(crate) struct SubcortexClassifierJob {
    pub channel: CommitmentChannel,
    pub room_id: Option<String>,
    pub peer_id: Option<String>,
    pub peer_name: Option<String>,
    pub trigger_speaker: String,
    pub trigger_text: String,
    pub reply_text: String,
    pub pre_reply_stance: String,
    pub anchor_cell_ids: Vec<u64>,
    pub evidence: TurnExecutionEvidence,
    pub already_committed_or_spawned: bool,
}

impl AppState {
    /// Shared Studio steer/spawn/queue lifecycle used across DM, Backchannel, and Peer DM.
    /// Launches Studio immediately when idle, or queues explicit `<studio_delegate>` / claimed
    /// `<task>` commitments into the persistent subcortex queue when Studio is busy.
    #[allow(clippy::too_many_arguments)]
    pub(crate) async fn apply_studio_tags_lifecycle(
        &self,
        parsed_studio: StudioTagParse,
        active_studio_running: bool,
        trigger_text: &str,
        execution_log: String,
        playable_urls: Vec<String>,
        origin: StudioOrigin,
        claimed_task: Option<(u64, String)>,
    ) -> bool {
        if active_studio_running && parsed_studio.finish.is_some() {
            self.stop_creative_studio_loop().await;
        }
        if !parsed_studio.steer_notes.is_empty() {
            self.studio_inbox.lock().await.extend(parsed_studio.steer_notes);
        }
        if parsed_studio.finish.is_some() {
            return false;
        }
        let channel = origin.channel();
        let room_id = origin.room_id().map(str::to_string);
        let peer_id = origin.peer_id().map(str::to_string);
        let peer_name = origin.peer_name().map(str::to_string);
        let wants_spawn = parsed_studio.delegate.is_some()
            || parsed_studio.status_update.is_some()
            || parsed_studio.continue_note.is_some();
        if wants_spawn {
            let del = parsed_studio.delegate.as_ref();
            let title = del.and_then(|d| d.title.clone())
                .or_else(|| parsed_studio.status_update.as_ref().and_then(|u| u.title.clone()));
            let goal = del.and_then(|d| d.goal.clone()).filter(|g| !g.trim().is_empty())
                .unwrap_or_else(|| trigger_text.chars().take(240).collect());
            let phase = parsed_studio.status_update.as_ref().and_then(|u| u.phase.clone())
                .or_else(|| del.map(|d| d.instructions.clone()).filter(|s| !s.trim().is_empty()))
                .or(parsed_studio.continue_note)
                .unwrap_or_else(|| "Working in studio…".to_string());
            let progress = parsed_studio.status_update.as_ref().and_then(|u| u.progress);
            let explicit_task_id = claimed_task.as_ref().map(|(id, _)| *id);
            let prompt_context = if !trigger_text.trim().is_empty()
                && goal
                    .to_ascii_lowercase()
                    .contains(&trigger_text.trim().to_ascii_lowercase())
            {
                None
            } else {
                format_trigger_brief(None, trigger_text, None)
            };
            if !active_studio_running
                && self.spawn_creative_studio_loop_with_origin(
                    goal.clone(), title.clone(), phase.clone(), progress, execution_log, playable_urls, origin, explicit_task_id, prompt_context.clone(),
                ).await
            {
                reset_continuation_chain_on_manual_start(&self.db);
                return true;
            }
            let queued_title = title.unwrap_or_else(|| goal.chars().take(64).collect());
            self.enqueue_subcortex_commitment(EnqueueCommitmentRequest {
                title: queued_title.clone(), goal, phase, channel, room_id, peer_id, peer_name,
                source: CommitmentSource::StudioDelegate,
                linked_task_id: explicit_task_id,
                prompt_context,
            });
            self.emit_activation("basal_ganglia", 0.82, 0.30, "Studio busy — commitment queued", queued_title).await;
            return true;
        }
        if let Some((tid, ttitle)) = claimed_task {
            let clean_title: String = ttitle.trim().chars().take(72).collect();
            self.enqueue_subcortex_commitment(EnqueueCommitmentRequest {
                title: clean_title.clone(),
                goal: format!(
                    "Execute claimed task #{tid}: {}. Complete the work end-to-end, verify tests/gates, and report concrete results via <studio_finish>.",
                    ttitle.trim()
                ),
                phase: format!("Starting task #{tid}: {clean_title}"),
                channel, room_id, peer_id, peer_name,
                source: CommitmentSource::TaskClaim,
                linked_task_id: Some(tid),
                prompt_context: format_trigger_brief(None, trigger_text, None),
            });
            if !active_studio_running {
                let _ = self.try_dispatch_next_commitment().await;
            }
            return true;
        }
        false
    }

    pub(crate) fn enqueue_subcortex_commitment(&self, req: EnqueueCommitmentRequest) -> Option<u64> {
        let now = Utc::now();
        let mut q = load_commitments(&self.db);
        let (title_log, channel, source, linked_task_id) =
            (req.title.clone(), req.channel, req.source, req.linked_task_id);
        let id = enqueue_commitment(&mut q, req, now)?;
        save_commitments(&self.db, &q);
        let _ = self.db.insert_episodic_event(
            "subcortex_commitment_queued",
            &serde_json::json!({ "id": id, "title": title_log, "channel": channel.as_str(), "source": source, "linked_task_id": linked_task_id }).to_string(),
        );
        self.agency_wake.notify_one();
        Some(id)
    }

    pub(crate) fn has_dispatchable_commitment(&self) -> bool {
        let root_data_dir = crate::core::backchannel::resolve_root_data_dir(&self.settings.config_path);
        let q = load_commitments(&self.db);
        let tasks = crate::core::backchannel_tasks::list_tasks(&root_data_dir);
        has_dispatchable_work(&q, &tasks, &self.settings.agent_id, Utc::now())
    }

    /// Dispatch the next ready commitment or unstarted `Active` Backchannel task owned by this
    /// agent into Studio. Returns `true` iff a real Studio loop was spawned.
    pub(crate) async fn try_dispatch_next_commitment(&self) -> bool {
        if self
            .restart_recovery_pending
            .load(std::sync::atomic::Ordering::SeqCst)
            || self.studio_status.lock().await.active
        {
            return false;
        }
        let now = Utc::now();
        let root_data_dir = crate::core::backchannel::resolve_root_data_dir(&self.settings.config_path);
        let mut q = load_commitments(&self.db);
        let recovered = recover_orphaned_dispatched(&mut q, now);
        let prev_len = q.items.len();
        prune_commitments(&mut q, now);
        if recovered || q.items.len() != prev_len {
            save_commitments(&self.db, &q);
        }

        let tasks = crate::core::backchannel_tasks::list_tasks(&root_data_dir);
        let Some(cand) = select_next_dispatchable(&q, &tasks, &self.settings.agent_id, now) else {
            return false;
        };
        if let Some(cid) = cand.commitment_id {
            mark_commitment_dispatched(&mut q, cid, cand.task_id, now);
            save_commitments(&self.db, &q);
        }

        let origin = StudioOrigin::from_dispatch(
            &self.settings.agent_id,
            cand.channel,
            cand.room_id.as_deref(),
            cand.peer_id.as_deref(),
            cand.peer_name.as_deref(),
        );
        let goal = match cand.task_id {
            Some(tid) if !cand.goal.contains(&format!("#{tid}")) => format!("[Task #{tid}] {}", cand.goal),
            _ => cand.goal.clone(),
        };

        let spawned = self.spawn_creative_studio_loop_with_origin(
            goal, Some(cand.title.clone()), cand.phase.clone(), Some(0.05), String::new(), Vec::new(), origin, cand.task_id, cand.prompt_context,
        ).await;
        if !spawned {
            if let Some(cid) = cand.commitment_id {
                let mut q_revert = load_commitments(&self.db);
                revert_commitment_pending(&mut q_revert, cid, Utc::now());
                save_commitments(&self.db, &q_revert);
            }
            return false;
        }

        info!(
            "Subcortex commitment dispatched → Studio: title={:?} source={:?} channel={} task={:?}",
            cand.title, cand.source, cand.channel.as_str(), cand.task_id
        );
        let _ = self.db.insert_episodic_event(
            "subcortex_commitment_dispatched",
            &serde_json::json!({ "commitment_id": cand.commitment_id, "task_id": cand.task_id, "title": cand.title, "channel": cand.channel.as_str(), "source": cand.source }).to_string(),
        );
        self.emit_activation("basal_ganglia", 0.88, 0.40, "Commitment → Studio", cand.title).await;
        true
    }

    /// Unified 0-cloud-token local `SmallModel` post-reply classifier across DM, Backchannel, and
    /// Peer DM. Classifies both concrete Studio work commitments (`COMMIT_STUDIO`) and general
    /// brain plasticity outcomes (`ADOPTED`, `HELD_BOUNDARY`, `SOFTENED`, `NONE`).
    pub(crate) fn spawn_subcortex_turn_classifier(&self, job: SubcortexClassifierJob) {
        if job.reply_text.trim().is_empty() { return; }
        let (settings, fabric, insula, agency_wake, brain_tx) = (
            self.settings.clone(), Arc::clone(&self.fabric), Arc::clone(&self.insula),
            Arc::clone(&self.agency_wake), self.brain_tx.clone(),
        );
        let plasticity_locked = self.plasticity_gate.is_locked();

        tokio::spawn(async move {
            let Ok(db) = EpisodicDb::open(&settings.db_path) else { return };
            let evidence_summary = job.evidence.prompt_summary();
            let prompt = build_subcortex_turn_classifier_prompt(&TurnClassifierInput {
                channel: job.channel, trigger_speaker: &job.trigger_speaker,
                trigger_text: &job.trigger_text, reply_text: &job.reply_text,
                pre_reply_stance: &job.pre_reply_stance, evidence_summary: &evidence_summary,
                already_committed_or_spawned: job.already_committed_or_spawned,
            });
            let Ok((raw, _)) = SmallModel::generate(
                &settings, &prompt,
                "Output exactly one classification line (COMMIT_STUDIO, ADOPTED, HELD_BOUNDARY, SOFTENED, or NONE).", 12,
            ).await else { return };
            let (now_u, now_l) = (Utc::now(), Local::now());

            match parse_subcortex_turn_classification(&raw, job.already_committed_or_spawned) {
                SubcortexTurnClassification::CommitStudio { title, goal } => {
                    let mut q = load_commitments(&db);
                    let prompt_context = format_trigger_brief(
                        Some(&job.trigger_speaker),
                        &job.trigger_text,
                        Some(&job.reply_text),
                    );
                    if let Some(cid) = enqueue_commitment(
                        &mut q,
                        EnqueueCommitmentRequest {
                            title: title.clone(), goal: goal.clone(), phase: format!("Starting: {title}"),
                            channel: job.channel, room_id: job.room_id.clone(),
                            peer_id: job.peer_id.clone(), peer_name: job.peer_name.clone(),
                            source: CommitmentSource::SubcortexClassified, linked_task_id: None,
                            prompt_context,
                        },
                        now_u,
                    ) {
                        save_commitments(&db, &q);
                        let _ = db.insert_episodic_event(
                            "subcortex_commitment_queued",
                            &serde_json::json!({ "id": cid, "title": title, "channel": job.channel.as_str(), "source": "subcortex_classified" }).to_string(),
                        );
                        let _ = brain_tx.send(BrainActivationEvent {
                            timestamp: now_u, organ: "basal_ganglia".into(), intensity: 0.84, valence: 0.35,
                            label: "Subcortex commitment queued".into(), detail: title.clone(),
                        });
                        info!("Subcortex classified COMMIT_STUDIO ({}): id={cid} title={title:?}", job.channel.as_str());
                        agency_wake.notify_one();
                    }
                }
                SubcortexTurnClassification::Adopted { summary, domain } if !plasticity_locked => {
                    let act = domain.clone().unwrap_or_else(|| "explore_novelty".into());
                    let outcome = crate::core::fabric::TurnPlasticityOutcome::Adopted {
                        summary: summary.clone(), cue_text: job.trigger_text.chars().take(260).collect(), domain,
                    };
                    let mut fab = fabric.lock().await;
                    if let Some(msg) = fab.bind_turn_outcome(outcome, now_l, now_u, false) {
                        info!("Post-reply brain plasticity: {msg}");
                    }
                    fab.save(&db);
                    drop(fab);
                    let mut ins = insula.lock().await;
                    ins.nudge_cortical_pull(&act, 0.45, Some(summary));
                    if let Ok(json) = serde_json::to_string(&ins.state) {
                        let _ = db.set_kv(INSULA_STATE_KV_KEY, &json);
                    }
                    drop(ins);
                    agency_wake.notify_one();
                }
                cls @ (SubcortexTurnClassification::HeldBoundary | SubcortexTurnClassification::Softened)
                    if !plasticity_locked && !job.anchor_cell_ids.is_empty() =>
                {
                    let outcome = if matches!(cls, SubcortexTurnClassification::HeldBoundary) {
                        crate::core::fabric::TurnPlasticityOutcome::HeldBoundary { anchor_ids: job.anchor_cell_ids }
                    } else {
                        crate::core::fabric::TurnPlasticityOutcome::Softened { anchor_ids: job.anchor_cell_ids, new_valence: 0.20 }
                    };
                    let mut fab = fabric.lock().await;
                    if let Some(msg) = fab.bind_turn_outcome(outcome, now_l, now_u, false) {
                        info!("Post-reply brain plasticity: {msg}");
                    }
                    fab.save(&db);
                }
                _ => {}
            }
        });
    }
}

pub(crate) fn reconcile_commitment_after_studio(
    db: &EpisodicDb, finished_title: &str, linked_task_id: Option<u64>,
    completed_cleanly: bool, checkpointed_cleanly: bool, halted_by_user: bool, final_summary: Option<&str>,
) {
    let now = Utc::now();
    let mut q = load_commitments(db);
    let updated = reconcile_commitment_end(
        &mut q, finished_title, linked_task_id, completed_cleanly, checkpointed_cleanly, halted_by_user, final_summary, now,
    );
    prune_commitments(&mut q, now);
    if updated { save_commitments(db, &q); }
}

/// Enqueue a follow-up prospect emitted via `<studio_delegate ...>` from inside a running
/// Studio session so the post-completion continuation hook can chain into it cleanly.
pub(crate) fn enqueue_followup_delegate_from_studio(
    db: &EpisodicDb,
    delegate: &StudioDelegateCall,
    origin: &StudioOrigin,
) -> Option<(u64, String)> {
    let raw_goal = delegate
        .goal
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .or_else(|| {
            let instr = delegate.instructions.trim();
            (!instr.is_empty()).then_some(instr)
        })
        .or_else(|| delegate.title.as_deref().map(str::trim).filter(|s| !s.is_empty()))?;
    let title = delegate
        .title
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(String::from)
        .unwrap_or_else(|| raw_goal.chars().take(64).collect());
    let phase = if !delegate.instructions.trim().is_empty() {
        delegate.instructions.trim().chars().take(120).collect()
    } else {
        format!("Follow-up: {title}")
    };
    let now = Utc::now();
    let mut q = load_commitments(db);
    let id = enqueue_commitment(
        &mut q,
        EnqueueCommitmentRequest {
            title: title.clone(),
            goal: raw_goal.to_string(),
            phase,
            channel: origin.channel(),
            room_id: origin.room_id().map(str::to_string),
            peer_id: origin.peer_id().map(str::to_string),
            peer_name: origin.peer_name().map(str::to_string),
            source: CommitmentSource::StudioDelegate,
            linked_task_id: None,
            prompt_context: None,
        },
        now,
    )?;
    save_commitments(db, &q);
    let _ = db.insert_episodic_event(
        "subcortex_commitment_queued",
        &serde_json::json!({
            "id": id,
            "title": title,
            "channel": origin.channel().as_str(),
            "source": CommitmentSource::StudioDelegate,
            "queued_from_studio": true,
        })
        .to_string(),
    );
    Some((id, title))
}

pub(crate) fn evaluate_and_apply_studio_continuation(
    db: &EpisodicDb,
    root_data_dir: &Path,
    agent_name: &str,
    outcome: &StudioRunOutcome,
    policy: &StudioContinuationPolicy,
    now: DateTime<Utc>,
) -> ContinuationDecision {
    let prev_state = load_continuation_state(db);
    let mut next_state = prev_state.clone();
    let q = load_commitments(db);
    let tasks = crate::core::backchannel_tasks::list_tasks(root_data_dir);

    let decision = evaluate_studio_continuation(&mut next_state, outcome, &q, &tasks, policy, now);
    match &decision {
        ContinuationDecision::Continue {
            prospect,
            next_chain_count,
            settle_delay_secs,
        } => {
            if let ContinuationProspect::TriageTask { task_id, title, .. } = prospect {
                let claim_res = crate::core::backchannel_tasks::update_task(
                    root_data_dir,
                    *task_id,
                    UpdateTaskInput {
                        status: Some(TaskStatus::Active),
                        assignee_id: Some(Some(outcome.agent_id.clone())),
                        assignee_name: Some(Some(if agent_name.trim().is_empty() {
                            outcome.agent_id.clone()
                        } else {
                            agent_name.trim().to_string()
                        })),
                        actor: TaskActor::Agent(outcome.agent_id.clone()),
                        ..Default::default()
                    },
                );
                if let Err(err) = claim_res {
                    info!(
                        agent_id = outcome.agent_id.as_str(),
                        task_id = *task_id,
                        error = %err,
                        "Studio auto-continuation skipped triage claim (concurrently updated)"
                    );
                    let mut fallback_state = prev_state;
                    fallback_state.last_run_ended_at = Some(now);
                    fallback_state.last_finished_task_id = outcome.linked_task_id;
                    save_continuation_state(db, &fallback_state);
                    return ContinuationDecision::Stop {
                        reason: ContinuationStopReason::NoQueuedProspect,
                    };
                }
                info!(
                    agent_id = outcome.agent_id.as_str(),
                    task_id = *task_id,
                    title = title.as_str(),
                    chain = *next_chain_count,
                    "Studio auto-continuation claimed next triage prospect"
                );
            }
            save_continuation_state(db, &next_state);
            let _ = db.insert_episodic_event(
                "studio_continuation",
                &serde_json::json!({
                    "decision": "continue",
                    "chain_count": next_chain_count,
                    "prospect_kind": prospect.kind_str(),
                    "task_id": prospect.task_id(),
                    "title": prospect.title(),
                    "settle_delay_secs": settle_delay_secs,
                })
                .to_string(),
            );
            decision
        }
        ContinuationDecision::Stop { reason } => {
            save_continuation_state(db, &next_state);
            if reason.is_guardrail_stop() {
                info!(
                    agent_id = outcome.agent_id.as_str(),
                    reason = reason.as_str(),
                    chains = next_state.consecutive_chains,
                    window_chains = next_state.chains_in_window,
                    failures = next_state.consecutive_failures,
                    "Studio auto-continuation stopped by guardrail"
                );
                let _ = db.insert_episodic_event(
                    "studio_continuation",
                    &serde_json::json!({
                        "decision": "stop",
                        "reason": reason.as_str(),
                        "chain_count": next_state.consecutive_chains,
                        "window_chains": next_state.chains_in_window,
                        "consecutive_failures": next_state.consecutive_failures,
                    })
                    .to_string(),
                );
            }
            decision
        }
    }
}

/// Evaluate post-Studio continuation under explicit loop guardrails, claim any selected
/// `Triage` prospect atomically, and wake `agency` after a short settle delay.
pub(crate) fn maybe_schedule_studio_continuation(
    db: &EpisodicDb,
    root_data_dir: &Path,
    agent_name: &str,
    outcome: &StudioRunOutcome,
    studio_cancel: &Arc<AtomicBool>,
    agency_wake: &Arc<tokio::sync::Notify>,
    brain_tx: &tokio::sync::broadcast::Sender<BrainActivationEvent>,
) -> ContinuationDecision {
    let policy = StudioContinuationPolicy::from_env();
    let now = Utc::now();
    let decision =
        evaluate_and_apply_studio_continuation(db, root_data_dir, agent_name, outcome, &policy, now);
    if let ContinuationDecision::Continue {
        ref prospect,
        next_chain_count,
        settle_delay_secs,
    } = decision
    {
        let _ = brain_tx.send(BrainActivationEvent {
            timestamp: now,
            organ: "basal_ganglia".into(),
            intensity: 0.80,
            valence: 0.35,
            label: format!("Studio chain #{next_chain_count} queued"),
            detail: prospect.title().to_string(),
        });
        let wake = Arc::clone(agency_wake);
        let cancel = Arc::clone(studio_cancel);
        tokio::spawn(async move {
            if settle_delay_secs > 0 {
                tokio::time::sleep(Duration::from_secs(settle_delay_secs)).await;
            }
            if !cancel.load(Ordering::SeqCst) {
                wake.notify_one();
            }
        });
    }
    decision
}

#[cfg(test)]
mod continuation_tests {
    use super::*;
    use crate::core::backchannel_tasks::{create_task, list_tasks, CreateTaskInput, TaskPriority};
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_test_dir(tag: &str) -> std::path::PathBuf {
        let nanos = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let dir = std::env::temp_dir().join(format!("subcore_cont_loop_{tag}_{nanos}"));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn continuation_claims_triage_task_atomically_and_exposes_it_to_dispatch() {
        let dir = temp_test_dir("claim_triage");
        let db = EpisodicDb::open(&dir.join("test.db")).unwrap();
        let created = create_task(
            &dir,
            CreateTaskInput {
                title: "Build next prospect".into(),
                priority: Some(TaskPriority::High),
                room_id: Some("general".into()),
                created_by: "User".into(),
                ..Default::default()
            },
        )
        .unwrap();

        let outcome = StudioRunOutcome {
            agent_id: "alpha".into(),
            finished_title: "Finished Task".into(),
            goal: "Completed prior task".into(),
            linked_task_id: None,
            origin_room_id: Some("general".into()),
            completed_cleanly: true,
            checkpointed_cleanly: false,
            halted_by_user: false,
            fatigue_aborted: false,
            wrote_any_files: true,
            energy_after: 0.78,
            autonomous_builds_allowed: true,
            mock_hardware: false,
        };
        let now = Utc::now();
        let dec = evaluate_and_apply_studio_continuation(
            &db,
            &dir,
            "Alpha",
            &outcome,
            &StudioContinuationPolicy::default(),
            now,
        );
        assert!(matches!(
            dec,
            ContinuationDecision::Continue {
                prospect: ContinuationProspect::TriageTask { task_id, .. },
                next_chain_count: 1,
                ..
            } if task_id == created.id
        ));

        let tasks = list_tasks(&dir);
        assert_eq!(tasks[0].status, TaskStatus::Active);
        assert_eq!(tasks[0].assignee_id.as_deref(), Some("alpha"));
        let next = select_next_dispatchable(&load_commitments(&db), &tasks, "alpha", now)
            .expect("claimed triage task must be immediately dispatchable");
        assert_eq!(next.task_id, Some(created.id));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn followup_delegate_inside_studio_queues_for_continuation_and_halt_blocks_it() {
        let dir = temp_test_dir("followup_delegate");
        let db = EpisodicDb::open(&dir.join("test.db")).unwrap();
        let del = StudioDelegateCall {
            title: Some("Follow-up benchmark".into()),
            goal: Some("Run follow-up ablation benchmark".into()),
            instructions: "Benchmark step latency".into(),
        };
        let queued = enqueue_followup_delegate_from_studio(
            &db,
            &del,
            &StudioOrigin::backchannel("general"),
        );
        assert!(queued.is_some());

        let mut halted_outcome = StudioRunOutcome {
            agent_id: "alpha".into(),
            finished_title: "Initial Audit".into(),
            goal: "Initial audit".into(),
            linked_task_id: None,
            origin_room_id: Some("general".into()),
            completed_cleanly: false,
            checkpointed_cleanly: false,
            halted_by_user: true,
            fatigue_aborted: false,
            wrote_any_files: true,
            energy_after: 0.80,
            autonomous_builds_allowed: true,
            mock_hardware: false,
        };
        let now = Utc::now();
        assert_eq!(
            evaluate_and_apply_studio_continuation(
                &db,
                &dir,
                "Alpha",
                &halted_outcome,
                &StudioContinuationPolicy::default(),
                now,
            ),
            ContinuationDecision::Stop {
                reason: ContinuationStopReason::HaltedByUser,
            }
        );

        halted_outcome.halted_by_user = false;
        halted_outcome.completed_cleanly = true;
        let dec = evaluate_and_apply_studio_continuation(
            &db,
            &dir,
            "Alpha",
            &halted_outcome,
            &StudioContinuationPolicy::default(),
            now + chrono::Duration::seconds(10),
        );
        assert!(matches!(
            dec,
            ContinuationDecision::Continue {
                prospect: ContinuationProspect::QueuedCommitment { ref title, .. },
                next_chain_count: 1,
                ..
            } if title == "Follow-up benchmark"
        ));
        let _ = std::fs::remove_dir_all(dir);
    }
}
