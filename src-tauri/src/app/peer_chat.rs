use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
use std::time::Instant;

use chrono::{Local, Utc};

use crate::actuators::push_apns::try_send_apns_push_with_kind;
use crate::core::amygdala::Amygdala;
use crate::core::associative::{AssociativeMemory, SensoryContextInput};
use crate::core::broca::Broca;
use crate::core::commitment::CommitmentChannel;
use crate::core::energy::EnergyMeter;
use crate::core::task_trigger::TurnExecutionEvidence;
use crate::cortex::agy::generate_with_agy_streaming_custom;

use crate::{AppState, INSULA_STATE_KV_KEY};

use super::studio_tags::{
    extract_and_apply_sandbox_register_tags, extract_and_apply_sandbox_tags_with_log,
    extract_studio_tags, user_requested_sandbox_setup, StudioTagParse,
};
use super::tags::*;

pub(crate) struct ExecutedReplyTags {
    pub cleaned_reply: String,
    pub parsed_studio: StudioTagParse,
    pub sandbox_res: SandboxTagResult,
    pub reactions: Vec<(Option<i64>, String)>,
    pub rebuild_reason: Option<String>,
    pub deploy_ios_reason: Option<String>,
    pub ran_skills_count: usize,
    pub had_deferred_trigger: bool,
    pub claimed_task_id: Option<u64>,
    pub claimed_task_title: Option<String>,
}

impl ExecutedReplyTags {
    pub(crate) fn execution_evidence(
        &self,
        active_studio_running: bool,
        cortex_ran_tools: bool,
    ) -> TurnExecutionEvidence {
        TurnExecutionEvidence {
            active_studio_running,
            has_studio_spawn_tag: self.parsed_studio.delegate.is_some()
                || self.parsed_studio.status_update.is_some()
                || self.parsed_studio.continue_note.is_some(),
            has_studio_finish_tag: self.parsed_studio.finish.is_some(),
            has_studio_steer_tag: !self.parsed_studio.steer_notes.is_empty(),
            had_sandbox_actions: self.sandbox_res.had_actions,
            ran_skills: self.ran_skills_count > 0,
            dispatched_deploy_or_rebuild: self.rebuild_reason.is_some()
                || self.deploy_ios_reason.is_some(),
            cortex_ran_tools,
            had_deferred_trigger: self.had_deferred_trigger,
        }
    }
}

impl AppState {
    /// Unified outbound DM dispatcher shared by 1-on-1 chat AND Backchannel.
    /// Routes `<dm to="user|UserName">` / `<dm_user>` straight into this agent's 1-on-1 DM chat
    /// with the human (plus APNs push), and routes peer names to `peer_dm_bus()`.
    pub(crate) async fn dispatch_outbound_dms(
        &self,
        outbound_dms: Vec<(String, String)>,
    ) -> (usize, usize) {
        if outbound_dms.is_empty() {
            return (0, 0);
        }
        let eff = self.settings.effective();
        let user_name = eff.effective_user_name();
        let user_low = user_name.trim().to_ascii_lowercase();
        let user_first = user_low.split_whitespace().next().unwrap_or("").to_string();

        let bc_root = crate::core::backchannel::resolve_root_data_dir(&self.settings.config_path);
        let ident = load_agent_identity(&self.db);
        let reg = crate::config::read_agent_registry(&bc_root);
        let my_accent = reg
            .agents
            .iter()
            .find(|a| a.id == self.settings.agent_id)
            .map(|a| a.accent.clone())
            .unwrap_or_else(|| "#38bdf8".to_string());

        let mut user_dms = 0usize;
        let mut peer_dms = 0usize;

        for (target, body) in outbound_dms {
            let clean_body = body.trim();
            if clean_body.is_empty() {
                continue;
            }
            let t_low = target.trim().trim_start_matches('@').to_ascii_lowercase();
            let targets_human = matches!(t_low.as_str(), "user" | "human" | "dm" | "owner")
                || (!user_low.is_empty() && t_low == user_low)
                || (!user_first.is_empty() && t_low == user_first);

            if targets_human {
                let _ = self.db.insert_chat_message(
                    "assistant",
                    clean_body,
                    Some("Backchannel DM"),
                    true,
                );
                let _ = self.db.insert_episodic_event(
                    "backchannel_to_user_dm",
                    &serde_json::json!({ "content": clean_body }).to_string(),
                );
                let _ = self
                    .emit_activation("chat_sync", 0.95, 0.25, "assistant_reply", "dm_from_backchannel")
                    .await;
                let preview: String = if clean_body.chars().count() > 220 {
                    format!("{}…", clean_body.chars().take(219).collect::<String>())
                } else {
                    clean_body.to_string()
                };
                let _ = try_send_apns_push_with_kind(
                    &self.settings,
                    &self.db,
                    &ident.name,
                    &preview,
                    Some("chat_reply"),
                )
                .await;
                user_dms += 1;
            } else {
                let _ = crate::core::backchannel::peer_dm_bus().send(
                    crate::core::backchannel::PeerDmEvent {
                        from_id: self.settings.agent_id.clone(),
                        from_name: ident.name.clone(),
                        from_accent: my_accent.clone(),
                        from_avatar_url: ident.avatar_url.clone(),
                        to_query: target,
                        content: clean_body.to_string(),
                        hop: 0,
                    },
                );
                peer_dms += 1;
            }
        }
        (user_dms, peer_dms)
    }

    /// Unified action-tag execution pipeline shared between 1-on-1 DM chat and Backchannel
    /// so agents have full, identical tool access in both surfaces with zero duplicated logic.
    pub(crate) async fn execute_shared_reply_tags(
        &self,
        raw_reply: &str,
        trigger_text: &str,
        trigger_is_human: bool,
        active_studio_running: bool,
        room_id: Option<&str>,
    ) -> ExecutedReplyTags {
        let parsed_studio = extract_studio_tags(raw_reply);
        let after_checkin =
            extract_and_apply_scheduled_checkin(&parsed_studio.cleaned_reply, &self.db);
        let after_ping = extract_and_apply_ping_later(&after_checkin, &self.db);
        let had_schedule_or_ping =
            after_checkin != parsed_studio.cleaned_reply || after_ping != after_checkin;
        let after_identity =
            extract_and_apply_identity_tags_with_sync(&after_ping, &self.db, &self.settings);
        let after_speaker = extract_and_apply_speaker_tags(&after_identity, &self.db);
        let after_private =
            extract_and_apply_private_notes(&after_speaker, &self.settings.inner_notebook_path);
        let after_focus = extract_and_apply_focus_interest_tags(&after_private, &self.db);
        let after_discovery = extract_and_apply_save_discovery_tags(&after_focus, &self.db);
        let (after_sb_reg_raw, registered_sandboxes) = extract_and_apply_sandbox_register_tags(
            &after_discovery,
            &self.settings,
            user_requested_sandbox_setup(trigger_text),
        );
        let (after_bc_tags, bc_outbound) =
            crate::core::backchannel::extract_backchannel_tags(&after_sb_reg_raw);
        let (after_task_tags, task_cmds) =
            crate::core::backchannel_tasks::extract_task_tags(&after_bc_tags);
        let (after_sb_reg, dm_outbound) =
            crate::core::backchannel::extract_dm_tags(&after_task_tags);

        let mut claimed_task_id = None;
        let mut claimed_task_title = None;
        if !task_cmds.is_empty() {
            let bc_root =
                crate::core::backchannel::resolve_root_data_dir(&self.settings.config_path);
            let ident_task = load_agent_identity(&self.db);
            let user_name = self.settings.effective_user_name();
            let outcomes = crate::core::backchannel_tasks::apply_task_tags_in_room(
                &bc_root,
                &task_cmds,
                &self.settings.agent_id,
                &ident_task.name,
                &user_name,
                room_id,
            );
            for o in outcomes {
                let owned_by_self = o
                    .assignee_id
                    .as_deref()
                    .is_some_and(|aid| aid.eq_ignore_ascii_case(&self.settings.agent_id));
                if o.status == "active" && owned_by_self && claimed_task_id.is_none() {
                    claimed_task_id = Some(o.task_id);
                    claimed_task_title = Some(o.title.clone());
                }
                let _ = self.db.insert_episodic_event(
                    "backchannel_task_updated",
                    &serde_json::to_string(&o).unwrap_or_default(),
                );
            }
        }

        if !bc_outbound.is_empty() {
            let bc_root =
                crate::core::backchannel::resolve_root_data_dir(&self.settings.config_path);
            let ident_bc = load_agent_identity(&self.db);
            let reg_bc = crate::config::read_agent_registry(&bc_root);
            let accent = reg_bc
                .agents
                .iter()
                .find(|a| a.id == self.settings.agent_id)
                .map(|a| a.accent.clone())
                .unwrap_or_else(|| "#38bdf8".to_string());
            for body in bc_outbound {
                if let Ok(sent) = crate::core::backchannel::append_backchannel_message(
                    &bc_root,
                    &self.settings.agent_id,
                    &ident_bc.name,
                    &accent,
                    ident_bc.avatar_url.clone(),
                    &body,
                    None,
                ) {
                    let _ = self.db.insert_episodic_event(
                        "backchannel_sent",
                        &serde_json::json!({ "id": sent.id, "content": sent.content }).to_string(),
                    );
                }
            }
        }
        let _ = self.dispatch_outbound_dms(dm_outbound).await;

        for sb in &registered_sandboxes {
            let _ = self.db.insert_episodic_event(
                "sandbox_registered",
                &serde_json::json!({
                    "id": sb.id,
                    "name": sb.name,
                    "dir": sb.dir,
                    "entry_url": sb.entry_url
                })
                .to_string(),
            );
        }

        let eff_sb = self.settings.effective();
        let sandbox_res = if active_studio_running {
            let mut stripped = after_sb_reg.clone();
            for (open_p, close_t) in [
                ("<sandbox_write", "</sandbox_write>"),
                ("<sandbox_create", "</sandbox_create>"),
                ("<sandbox_run", "</sandbox_run>"),
                ("<sandbox_exec>", "</sandbox_exec>"),
                ("<sandbox_bg>", "</sandbox_bg>"),
            ] {
                while let Some(s) = stripped.find(open_p) {
                    if let Some(rel_e) = stripped[s..].find(close_t) {
                        let end = s + rel_e + close_t.len();
                        stripped = format!(
                            "{}{}",
                            stripped[..s].trim_end(),
                            stripped[end..].trim_start()
                        )
                        .trim()
                        .to_string();
                    } else {
                        stripped = stripped[..s].trim_end().to_string();
                        break;
                    }
                }
            }
            SandboxTagResult {
                cleaned_reply: stripped,
                execution_log: String::new(),
                had_actions: false,
                wrote_files: false,
                ran_scripts: false,
                executed_commands: Vec::new(),
                playable_urls: Vec::new(),
                captured_screenshots: Vec::new(),
            }
        } else {
            extract_and_apply_sandbox_tags_with_log(
                &after_sb_reg,
                &self.settings.sandbox_dir,
                &self.settings.gallery_dir,
                &eff_sb.sandboxes,
                &self.settings.agent_id,
            )
            .await
        };

        if sandbox_res.wrote_files {
            let mut ins = self.insula.lock().await;
            ins.on_sandbox_write(Utc::now());
            if let Ok(json) = serde_json::to_string(&ins.state) {
                let _ = self.db.set_kv(INSULA_STATE_KV_KEY, &json);
            }
        }

        let after_playlist =
            extract_and_apply_playlist_tags(&sandbox_res.cleaned_reply, &self.settings, &self.db)
                .await;
        let after_music =
            extract_and_apply_music_tags(&after_playlist, &self.settings, &self.db, false).await;
        let focus_mode = self
            .thalamus
            .lock()
            .await
            .state
            .ios_state
            .as_ref()
            .and_then(|ios| ios.focus_mode.clone());
        let explicit_smart_home_req =
            is_explicit_smart_home_user_request(trigger_is_human, trigger_text);
        let reply_after_totem = extract_and_apply_totem_actions(
            &after_music,
            &self.settings,
            &self.db,
            focus_mode.as_deref(),
            explicit_smart_home_req,
        )
        .await;
        if reply_after_totem.contains("Smart Home — Failed") {
            let mut ins = self.insula.lock().await;
            ins.on_friction_event(0.55);
            if let Ok(json) = serde_json::to_string(&ins.state) {
                let _ = self.db.set_kv(INSULA_STATE_KV_KEY, &json);
            }
        }
        let bsky_scroll_req = detect_bluesky_scroll_tag(&reply_after_totem);
        let (reply_after_intend, armed_intentions) = extract_intend_tags(&reply_after_totem);
        let (reply_after_tension, opened_tensions) = extract_open_tension_tags(&reply_after_intend);
        if !opened_tensions.is_empty() {
            let now_t = Utc::now();
            let now_l = Local::now();
            let ins_snap = self.insula.lock().await.snapshot(now_t);
            let scores = self.insula.lock().await.score_actions();
            {
                let mut fab = self.fabric.lock().await;
                for label in &opened_tensions {
                    fab.open_tension(label, 0.80, now_l, now_t);
                }
                let _ = fab.simulate_day_horizon(&ins_snap, &scores, now_l, now_t);
                fab.save(&self.db);
            }
            for label in opened_tensions {
                self.emit_activation("fabric", 0.86, 0.40, "Open multi-day tension", label)
                    .await;
            }
        }
        let (reply_after_skills, ran_skills) =
            extract_and_run_skill_tags(&reply_after_tension, &self.fabric, &self.settings, &self.db)
                .await;
        let ran_skills_count = ran_skills.len();
        for (slug, ok, snippet) in ran_skills {
            self.emit_activation(
                "fabric",
                if ok { 0.84 } else { 0.62 },
                if ok { 0.45 } else { -0.25 },
                format!("Myelinated skill: {slug}"),
                snippet,
            )
            .await;
        }
        let had_armed_intentions = !armed_intentions.is_empty();
        if had_armed_intentions {
            let now_int = Utc::now();
            let now_loc = Local::now();
            {
                let mut fab = self.fabric.lock().await;
                for (cue, target, payload) in &armed_intentions {
                    fab.arm_intention(cue, target, payload, now_loc, now_int);
                }
                fab.save(&self.db);
            }
            for (cue, _, payload) in armed_intentions {
                self.emit_activation(
                    "fabric",
                    0.78,
                    0.35,
                    "Prospective intention armed",
                    format!("When {cue} → {payload}"),
                )
                .await;
            }
        }
        let (reply_after_pull, cortical_pulls) = extract_follow_pull_tags(&reply_after_skills);
        let reply_after_bsky = extract_and_apply_bluesky_tags(
            &reply_after_pull,
            &self.bluesky,
            &self.settings,
            &self.db,
        )
        .await;
        let reply_after_media = extract_and_apply_send_image_tags(
            &reply_after_bsky,
            &self.settings,
            &self.vision,
            &self.db,
        )
        .await;
        let reply_after_memes =
            extract_and_apply_meme_tags(&reply_after_media, &self.settings.gallery_dir).await;
        let (reply_after_reacts, reactions) = extract_react_tags(&reply_after_memes);
        let (reply_after_rebuild, rebuild_reason) = extract_rebuild_app_tags(&reply_after_reacts);
        let (reply_after_ios, deploy_ios_reason) = extract_deploy_ios_tags(&reply_after_rebuild);
        let reply_after_perms = self.apply_permission_request_tags(&reply_after_ios, "chat");
        let cleaned_reply = crate::core::voice::strip_internal_tool_tags(&reply_after_perms)
            .trim()
            .to_string();

        let mut wake_agency_loop = false;
        if !cortical_pulls.is_empty() || bsky_scroll_req.is_some() {
            let mut ins = self.insula.lock().await;
            for p in &cortical_pulls {
                ins.nudge_cortical_pull(&p.action, p.intensity, p.topic.clone());
                wake_agency_loop = true;
            }
            if let Some(scroll_topic) = bsky_scroll_req {
                ins.nudge_cortical_pull("browse_feed", 0.52, scroll_topic);
                wake_agency_loop = true;
            }
            if let Ok(json) = serde_json::to_string(&ins.state) {
                let _ = self.db.set_kv(INSULA_STATE_KV_KEY, &json);
            }
        }
        if wake_agency_loop {
            self.emit_activation(
                "basal_ganglia",
                0.76,
                0.35,
                "Cortical pull queued",
                "Feeding intention into closed-loop value surface".to_string(),
            )
            .await;
            self.agency_wake.notify_one();
        }

        let had_deferred_trigger = wake_agency_loop || had_armed_intentions || had_schedule_or_ping;

        ExecutedReplyTags {
            cleaned_reply,
            parsed_studio,
            sandbox_res,
            reactions,
            rebuild_reason,
            deploy_ios_reason,
            ran_skills_count,
            had_deferred_trigger,
            claimed_task_id,
            claimed_task_title,
        }
    }

    pub(crate) fn apply_permission_request_tags(&self, text: &str, source: &str) -> String {
        use crate::core::permissions::{extract_permission_request_tags, host_permissions_config_path, PermissionCheckOutcome};
        let (cleaned, parsed) = extract_permission_request_tags(text);
        if parsed.is_empty() { return cleaned; }
        let file_cfg = crate::config::load_file_config(&host_permissions_config_path(&self.settings.config_path));
        let agent_name = load_agent_identity(&self.db).name;
        let mut queued_any = false;
        if let Ok(mut queue) = self.permission_requests.lock() {
            for req in parsed {
                if let PermissionCheckOutcome::Queued(q) = queue.process_request(
                    &self.settings.agent_id, Some(&agent_name), req.scope, &req.target,
                    &req.reason, Some(source), &file_cfg.permission_approvals,
                ) {
                    queued_any = true;
                    let _ = self.brain_tx.send(crate::schemas::BrainActivationEvent {
                        timestamp: Utc::now(), organ: "permissions".into(), intensity: 0.85, valence: 0.0,
                        label: format!("Permission requested: {}", q.scope.as_str()), detail: q.target,
                    });
                }
            }
        }
        if queued_any {
            let _ = self.db.insert_episodic_event("permission_request", &serde_json::json!({ "source": source, "agent_id": self.settings.agent_id }).to_string());
        }
        cleaned
    }

    /// Safely validate and dispatch an agent-triggered `<rebuild_app />` request from either DM
    /// or Backchannel. Only succeeds when permitted in Preferences, on a clean `main` checkout,
    /// with at least 1 human-merged commit on `origin/main` and cooldown clear.
    pub(crate) async fn try_dispatch_agent_rebuild(
        &self,
        reason: &str,
        channel: &str,
    ) -> Result<String, String> {
        let root_data_dir =
            crate::core::backchannel::resolve_root_data_dir(&self.settings.config_path);
        let primary_cfg_path = root_data_dir.join("subcore.config.json");
        let ident = load_agent_identity(&self.db);
        let req = crate::core::local_rebuild::RebuildRequest {
            triggered_by: ident.name.clone(),
            triggered_by_agent_id: Some(self.settings.agent_id.clone()),
            channel: channel.to_string(),
            reason: reason.trim().to_string(),
            force: false,
        };
        let req_check = req.clone();
        let validated = tokio::task::spawn_blocking(move || {
            crate::core::local_rebuild::validate_rebuild_request(&primary_cfg_path, &req_check)
        })
        .await
        .map_err(|e| format!("Rebuild check task failed: {e}"))?;

        match validated {
            Ok(v) => {
                let target_sha = v.target_sha.clone();
                let _ = self.db.insert_episodic_event(
                    "agent_rebuild_requested",
                    &serde_json::json!({
                        "channel": channel,
                        "reason": req.reason,
                        "target_sha": target_sha,
                    })
                    .to_string(),
                );
                let _ = crate::core::local_rebuild::rebuild_bus().send(req);
                Ok(target_sha)
            }
            Err(err) => {
                let _ = self.db.insert_episodic_event(
                    "agent_rebuild_blocked",
                    &serde_json::json!({
                        "channel": channel,
                        "reason": req.reason,
                        "error": err,
                    })
                    .to_string(),
                );
                Err(err)
            }
        }
    }

    /// Safely validate and dispatch an agent-triggered `<deploy_ios />` request from DM or Backchannel.
    pub(crate) async fn try_dispatch_agent_ios_deploy(
        &self,
        reason: &str,
        channel: &str,
    ) -> Result<String, String> {
        let root_data_dir =
            crate::core::backchannel::resolve_root_data_dir(&self.settings.config_path);
        let primary_cfg_path = root_data_dir.join("subcore.config.json");
        let ident = load_agent_identity(&self.db);
        let req = crate::core::ios_deploy::IosDeployRequest {
            triggered_by: ident.name.clone(),
            triggered_by_agent_id: Some(self.settings.agent_id.clone()),
            channel: channel.to_string(),
            reason: reason.trim().to_string(),
            force: false,
        };
        let req_check = req.clone();
        let validated = tokio::task::spawn_blocking(move || {
            crate::core::ios_deploy::validate_ios_deploy_request(&primary_cfg_path, &req_check)
        })
        .await
        .map_err(|e| format!("iOS deploy validation task failed: {e}"))?;

        match validated {
            Ok(v) => {
                let target_sha = v.target_ios_sha.clone();
                let _ = crate::core::ios_deploy::ios_deploy_bus().send(req);
                Ok(target_sha)
            }
            Err(err) => Err(err),
        }
    }

    /// Build a live, filesystem-grounded snapshot of every registered/shared sandbox so agents in
    /// Backchannel and Peer DMs can directly inspect, edit, and see each other's latest commits and
    /// modified files in co-working sandboxes.
    pub(crate) fn build_shared_sandboxes_live_context(&self) -> String {
        let eff = self.settings.effective();
        if eff.sandboxes.is_empty() {
            return String::new();
        }
        let mut sections = Vec::new();
        for sb in &eff.sandboxes {
            let wt_info = if sb.is_contribution_mode() {
                crate::core::contrib_worktree::ensure_agent_contrib_worktree(
                    sb,
                    &eff.sandbox_dir,
                    &self.settings.agent_id,
                )
                .ok()
            } else {
                None
            };
            let dir = wt_info
                .as_ref()
                .map(|w| w.worktree_dir.clone())
                .unwrap_or_else(|| sb.resolve_dir(&eff.sandbox_dir));
            let abs_str = dir
                .canonicalize()
                .unwrap_or_else(|_| dir.clone())
                .display()
                .to_string();
            let shared_note = match (sb.shared_path.is_some(), sb.is_contribution_mode()) {
                (true, true) => "SHARED CONTRIBUTION SANDBOX (Draft PRs only · isolated per-agent worktree)",
                (false, true) => "CONTRIBUTION SANDBOX (Draft PRs only · isolated per-agent worktree)",
                (true, false) => "SHARED CO-WORKING SANDBOX (read/write by all attached agents)",
                (false, false) => "Agent sandbox",
            };
            let cache_suffix = wt_info
                .as_ref()
                .filter(|w| w.isolated)
                .map(|w| format!(" | Shared build cache: `{}`", w.cache_dir.display()))
                .unwrap_or_default();
            let mut info_lines = vec![format!(
                "- {} (`{}` · {shared_note})\n  Host path: `{abs_str}` | Container path: `/workspace/{}`{cache_suffix}",
                sb.name, sb.id, sb.dir
            )];
            if sb.is_contribution_mode() {
                info_lines.push(format!(
                    "  {}",
                    crate::core::contribution_guard::format_contribution_protocol(
                        sb,
                        &dir,
                        &self.settings.agent_id,
                    )
                    .replace('\n', "\n  ")
                ));
            }
            if dir.is_dir() {
                // Recent modified files (top 8 by mtime, skipping .git/node_modules)
                let mut files: Vec<(std::time::SystemTime, String)> = Vec::new();
                fn walk_recent(
                    base: &std::path::Path,
                    cur: &std::path::Path,
                    depth: usize,
                    out: &mut Vec<(std::time::SystemTime, String)>,
                ) {
                    if depth > 3 || out.len() > 160 {
                        return;
                    }
                    let Ok(rd) = std::fs::read_dir(cur) else {
                        return;
                    };
                    for entry in rd.flatten() {
                        let name = entry.file_name().to_string_lossy().to_string();
                        if name.starts_with('.') || name == "node_modules" || name == "target" || name == "dist" {
                            continue;
                        }
                        let p = entry.path();
                        if p.is_dir() {
                            walk_recent(base, &p, depth + 1, out);
                        } else if let Ok(meta) = entry.metadata() {
                            if let Ok(mt) = meta.modified() {
                                let rel = p
                                    .strip_prefix(base)
                                    .unwrap_or(&p)
                                    .to_string_lossy()
                                    .to_string();
                                out.push((mt, rel));
                            }
                        }
                    }
                }
                walk_recent(&dir, &dir, 0, &mut files);
                files.sort_by(|a, b| b.0.cmp(&a.0));
                if !files.is_empty() {
                    let top: Vec<String> = files.into_iter().take(8).map(|(_, f)| f).collect();
                    info_lines.push(format!("  Recently touched files: {}", top.join(", ")));
                }

                // Live git status + recent commits so peer changes are immediately visible
                if dir.join(".git").exists() {
                    if let Ok(out) = std::process::Command::new("git")
                        .args(["status", "--short"])
                        .current_dir(&dir)
                        .output()
                    {
                        let st = String::from_utf8_lossy(&out.stdout).trim().to_string();
                        if !st.is_empty() {
                            let compact: String = st
                                .lines()
                                .take(8)
                                .collect::<Vec<_>>()
                                .join("; ");
                            info_lines.push(format!("  Live uncommitted edits: {compact}"));
                        }
                    }
                    if let Ok(out) = std::process::Command::new("git")
                        .args(["log", "-n", "4", "--oneline"])
                        .current_dir(&dir)
                        .output()
                    {
                        let lg = String::from_utf8_lossy(&out.stdout).trim().to_string();
                        if !lg.is_empty() {
                            let compact = lg.lines().collect::<Vec<_>>().join(" | ");
                            info_lines.push(format!("  Recent commits: {compact}"));
                        }
                    }
                }
            }
            sections.push(info_lines.join("\n"));
        }
        format!(
            "\n\n=== LIVE SANDBOXES & SHARED WORKSPACE STATE ===\n\
             You have FULL direct read/write access to these sandboxes right from this chat (using CLI file/shell tools at the Host path, or `<sandbox_write path=\"<dir>/file\">` / `<sandbox_exec>`). Check these files directly to see your peers' latest changes!\n\
             NEVER paste full file contents, giant code blocks, or raw diffs into chat messages — make edits directly on disk and report a crisp 1-3 sentence summary.\n{}\n",
            sections.join("\n")
        )
    }

    /// Fast 0-token topical relevance score (`0.0 .. 1.0`) for deciding whether an unaddressed
    /// bystander agent should even spend tokens considering a Backchannel message.
    pub async fn compute_backchannel_relevance(&self, text: &str) -> f32 {
        let low = text.to_ascii_lowercase();
        let tokens: std::collections::HashSet<String> = low
            .split(|c: char| !c.is_ascii_alphanumeric() && c != '-' && c != '_')
            .filter(|t| t.len() >= 4)
            .filter(|t| {
                !matches!(
                    *t,
                    "that" | "this" | "with" | "from" | "have" | "just" | "about" | "your" | "they"
                        | "them" | "what" | "when" | "where" | "here" | "there" | "into" | "like"
                        | "really" | "some" | "more" | "very" | "good" | "also" | "well" | "sure"
                        | "yeah" | "okay" | "dont" | "cant" | "will" | "would" | "could" | "should"
                )
            })
            .map(String::from)
            .collect();
        if tokens.is_empty() {
            return 0.0;
        }
        let mut score = 0.0_f32;
        let eff = self.settings.effective();
        for sb in &eff.sandboxes {
            let hay = format!(
                "{} {} {} {}",
                sb.id,
                sb.name,
                sb.description.as_deref().unwrap_or(""),
                sb.all_repos().join(" ")
            )
            .to_ascii_lowercase();
            if tokens.iter().any(|t| hay.contains(t.as_str())) {
                score += 0.55;
            }
        }
        {
            let dmn = self.dmn.lock().await.snapshot(&self.db);
            for th in dmn.active_threads.iter().take(4) {
                let hay = format!("{} {}", th.slug, th.thesis).to_ascii_lowercase();
                let hits = tokens.iter().filter(|t| hay.contains(t.as_str())).count();
                if hits > 0 {
                    score += (hits as f32 * 0.22).min(0.45);
                }
            }
        }
        {
            let fab = self.fabric.lock().await;
            let mut fabric_hits = 0usize;
            for cell in fab.state.cells.iter().filter(|c| c.activation >= 0.25 || c.myelination >= 0.4) {
                let lbl = cell.label.to_ascii_lowercase();
                if tokens.iter().any(|t| lbl.contains(t.as_str())) {
                    fabric_hits += 1;
                    if fabric_hits >= 3 {
                        break;
                    }
                }
            }
            score += (fabric_hits as f32 * 0.14).min(0.40);
        }
        score.clamp(0.0, 1.0)
    }

    /// Compose one natural, concise reply (or `Ok(None)` if the agent chooses `QUIET`) for the
    /// default shared Backchannel room (`"general"`).
    pub async fn compose_backchannel_reply(
        &self,
        peers_line: &str,
        recent_messages: &[crate::core::backchannel::BackchannelMessage],
        address_mode: crate::core::backchannel::BackchannelAddressMode,
        addressed_others: &[String],
    ) -> Result<Option<String>, String> {
        self.compose_room_reply(
            crate::core::rooms::DEFAULT_ROOM_ID,
            peers_line,
            recent_messages,
            address_mode,
            addressed_others,
        )
        .await
    }
}

pub(super) struct PeerMindContext {
    pub now_utc: chrono::DateTime<Utc>, pub now_local: chrono::DateTime<Local>,
    pub policy: crate::schemas::ModulationPolicy, pub ins_snap: crate::schemas::InsulaSnapshot,
    pub style_policy: crate::schemas::StylePolicySnapshot, pub voice_anchors: Vec<crate::schemas::VoiceAnchor>,
    pub overused_tics: Vec<String>, pub emo_weight: f64, pub emo_valence: f64,
    pub mind_ctx: String, pub turn_self_block: String, pub broca_block: String,
    pub assoc_block: String, pub recent_lines_block: String, pub stance_block: String,
    pub appraisal_stance: String, pub appraisal_anchor_ids: Vec<u64>,
}

impl AppState {
    #[allow(clippy::too_many_arguments)]
    pub(super) async fn prepare_peer_mind_context(
        &self,
        trigger_text: &str,
        speaker_key: &str,
        speaker_label: &str,
        scope: &crate::core::channel_memory::MemoryChannelScope,
        extra_self_msgs: &[String],
        gist: Option<(&str, &str)>,
        recent_lines_title: &str,
        record_trigger_engram: bool,
    ) -> PeerMindContext {
        let now_utc = Utc::now();
        let now_local = Local::now();
        let state = self.current_state.lock().await.clone();
        let policy = self.current_policy.lock().await.clone();
        let ins_snap = self.insula.lock().await.snapshot(now_utc);
        let dmn_snap = self.dmn.lock().await.snapshot(&self.db);
        let style_policy = self.style_learner.lock().await.compute_turn_policy(trigger_text, &policy.mode, &state);
        let voice_anchors = self.db.get_decayed_voice_anchors(3, false).unwrap_or_default();
        let mut recent_self_msgs = self.db.get_recent_assistant_messages(12);
        recent_self_msgs.extend(extra_self_msgs.iter().cloned());
        let overused_tics = Broca::detect_overused_tics(&recent_self_msgs);

        let (emo_weight, emo_valence, _) = Amygdala::score_emotion(trigger_text, Some(&ins_snap));
        let sensory_ctx = SensoryContextInput {
            text: trigger_text.to_string(),
            speaker_key: Some(speaker_key.to_string()),
            speaker_label: Some(speaker_label.to_string()),
            music_cue: None,
            location_vibe: Some(format!("{} {}", scope.place_cue(), policy.mode)),
            insula: Some(ins_snap.clone()),
            valence: emo_valence,
            arousal: emo_weight,
        };
        let assoc_hits = AssociativeMemory::pattern_complete_in_scope(&self.db, &sensory_ctx, Some(scope), 3, now_local, now_utc);
        let assoc_snap = AssociativeMemory::snapshot(&self.db);
        let sensory_vec = AssociativeMemory::encode_sensory_context(&sensory_ctx, now_local);

        let locked = self.plasticity_gate.is_locked();

        let (fabric_mind_context, fabric_stance, appraisal_stance, appraisal_anchor_ids, top_labels) = {
            let (e_level, strain_level, drive_level, dom_level) = {
                let ins = self.insula.lock().await;
                (
                    ins.state.energy as f32,
                    ins.state.endocrine.effective(crate::core::substrate::dynamics::EndocrineField::STRAIN) as f32,
                    ins.state.endocrine.effective(crate::core::substrate::dynamics::EndocrineField::DRIVE) as f32,
                    ins.state.endocrine.affect[2] as f32,
                )
            };
            let entropy_seed = now_utc.timestamp_nanos_opt().unwrap_or(0) as u64
                ^ (trigger_text.len() as u64).wrapping_mul(0x9E37_79B9);
            let mut fab = self.fabric.lock().await;
            if record_trigger_engram {
                let kind = match scope { crate::core::channel_memory::MemoryChannelScope::GroupRoom { .. } => "backchannel", crate::core::channel_memory::MemoryChannelScope::PeerDm { .. } => "peer_dm", _ => "sensory" };
                let _ = crate::core::channel_memory::imprint_channel_turn(&self.db, &mut fab, speaker_key, speaker_label, trigger_text, scope, kind, &policy.mode, Some(ins_snap.clone()), emo_valence, emo_weight, now_local, now_utc, locked);
            }
            if let Some((who, body)) = gist {
                fab.observe_turn_gist(who, body);
            }
            let res = fab.resonate_and_spread(&sensory_vec, Some(speaker_key), emo_valence as f32, emo_weight as f32, now_local, now_utc, locked);
            let appraisal = fab.appraise_input(&sensory_vec, e_level, strain_level, drive_level, dom_level, entropy_seed);
            let mind_ctx = fab.build_unified_mind_context_for_scope(Some(speaker_key), true, Some(scope));
            fab.save(&self.db);
            (
                mind_ctx,
                appraisal.felt_directive,
                appraisal.stance,
                appraisal.anchor_cell_ids,
                res.top_labels,
            )
        };

        let self_model = self.build_self_model(None, None).await;
        let turn_self_block = self_model.to_prompt_block_for_turn(trigger_text, &top_labels, self_model.sandbox.studio_active);
        let broca_block = Broca::format_malleable_style_block(&recent_self_msgs, &ins_snap, &dmn_snap);
        let assoc_block = AssociativeMemory::format_prompt_block(&assoc_snap, &assoc_hits);
        // Never leak private 1-on-1 user DM lines into public rooms or peer DMs.
        let recent_own_lines: Vec<String> = if matches!(scope, crate::core::channel_memory::MemoryChannelScope::UserDm) {
            self.db.get_recent_messages(18).unwrap_or_default().into_iter()
                .filter(|m| m.role == "assistant" && !m.content.trim().is_empty() && !m.content.starts_with("[[peer_dm:") && m.content.len() >= 14)
                .rev().take(4).map(|m| m.content.replace('\n', " ").chars().take(180).collect()).collect()
        } else {
            extra_self_msgs.iter().filter(|m| !m.trim().is_empty() && m.len() >= 14)
                .take(4).map(|m| m.replace('\n', " ").chars().take(180).collect()).collect()
        };
        let recent_lines_block = if !recent_own_lines.is_empty() {
            format!("\n\n=== {recent_lines_title} ===\n{}", recent_own_lines.iter().map(|s| format!("- \"{s}\"")).collect::<Vec<_>>().join("\n"))
        } else {
            String::new()
        };
        let stance_block = fabric_stance.as_deref().map(|s| format!("\n\n=== IMMEDIATE GUT STANCE ===\n{s}")).unwrap_or_default();

        let mind_ctx = if fabric_mind_context.is_empty() {
            format!("Active cells: {}", top_labels.join(" | "))
        } else {
            fabric_mind_context
        };
        PeerMindContext {
            now_utc, now_local, policy, ins_snap, style_policy, voice_anchors, overused_tics,
            emo_weight, emo_valence, mind_ctx, turn_self_block, broca_block, assoc_block,
            recent_lines_block, stance_block, appraisal_stance, appraisal_anchor_ids,
        }
    }

    pub(super) async fn fold_peer_utterance_to_fabric(
        &self,
        ident_name: &str,
        clipped: &str,
        channel: &str,
        trigger_speaker_key: &str,
        scope: &crate::core::channel_memory::MemoryChannelScope,
        ctx: &PeerMindContext,
    ) {
        let locked = self.plasticity_gate.is_locked();
        let reply_ctx = SensoryContextInput {
            text: clipped.to_string(),
            speaker_key: Some(format!("self:{}", self.settings.agent_id)),
            speaker_label: Some(ident_name.to_string()),
            location_vibe: Some(scope.place_cue()),
            insula: Some(ctx.ins_snap.clone()),
            valence: ctx.emo_valence,
            arousal: ctx.emo_weight,
            ..Default::default()
        };
        let reply_vec = AssociativeMemory::encode_sensory_context(&reply_ctx, ctx.now_local);
        let (summary, skey) = (crate::core::channel_memory::format_who_what_where(ident_name, clipped, scope), scope.fabric_scope_key());
        let mut fab = self.fabric.lock().await;
        fab.observe_turn_gist(ident_name, clipped);
        let (cid, _) = fab.mitosis_or_fold_scoped(&reply_vec, &summary, channel, None, Some(&skey), ctx.emo_valence as f32, ctx.emo_weight as f32, None, None, None, ctx.now_utc, locked);
        if let Some(pid) = fab.state.cells.iter().find(|c| c.key.as_deref().is_some_and(|k| k.eq_ignore_ascii_case(trigger_speaker_key))).map(|c| c.id) { fab.strengthen_edge(pid, cid, 0.28); }
        if let Some(rk) = scope.room_anchor_key() {
            let (rid, _) = fab.mitosis_or_fold_scoped(&reply_vec, &scope.channel_label(), "place", Some(&rk), Some(&skey), 0.0, ctx.emo_weight as f32, None, None, None, ctx.now_utc, locked);
            fab.strengthen_edge(rid, cid, 0.28);
        }
        fab.save(&self.db);
    }

    /// Compose one natural, concise reply (or `Ok(None)` if the agent chooses `QUIET`) for a
    /// specific multi-agent room using the EXACT SAME mind, learned voice policy,
    /// Broca plasticity, and cortex model path as 1-on-1 chat.
    pub async fn compose_room_reply(
        &self,
        room_id: &str,
        peers_line: &str,
        recent_messages: &[crate::core::backchannel::BackchannelMessage],
        address_mode: crate::core::backchannel::BackchannelAddressMode,
        addressed_others: &[String],
    ) -> Result<Option<String>, String> {
        let eff = self.settings.effective();
        let ident = load_agent_identity(&self.db);
        let root_data_dir =
            crate::core::backchannel::resolve_root_data_dir(&self.settings.config_path);
        let reg = crate::config::read_agent_registry(&root_data_dir);
        let my_accent = reg
            .agents
            .iter()
            .find(|a| a.id == self.settings.agent_id)
            .map(|a| a.accent.clone())
            .unwrap_or_else(|| "#38bdf8".to_string());
        let activity_room_id = room_id.to_string();
        let activity_agent_id = self.settings.agent_id.clone();
        let _bc_activity_guard = crate::core::backchannel::start_room_agent_activity(
            activity_room_id.clone(),
            activity_agent_id.clone(),
            ident.name.clone(),
            my_accent.clone(),
            ident.avatar_url.clone(),
        );
        let activity_run_id = _bc_activity_guard.run_id();
        let room_display_name = crate::core::rooms::get_room_meta(&root_data_dir, room_id)
            .map(|r| r.name)
            .unwrap_or_else(|| room_id.to_string());
        let room_scope = crate::core::channel_memory::MemoryChannelScope::group_room(
            room_id,
            &room_display_name,
        );
        let latest_msg = recent_messages.last();
        let trigger_text = latest_msg.map(|m| m.content.as_str()).unwrap_or("quiet room");
        let trigger_speaker_key = latest_msg
            .map(|m| if m.sender_id == "user" { "source:primary_user".to_string() } else { format!("peer:{}", m.sender_id) })
            .unwrap_or_else(|| "peer:backchannel".to_string());
        let trigger_speaker_label = latest_msg.map(|m| m.sender_name.clone()).unwrap_or_else(|| room_display_name.clone());
        let my_recent_bc: Vec<String> = recent_messages
            .iter()
            .filter(|m| m.sender_id == self.settings.agent_id)
            .rev()
            .take(5)
            .map(|m| m.content.clone())
            .collect();
        let gist = latest_msg.map(|lm| (lm.sender_name.as_str(), lm.content.as_str()));
        let record_incoming = latest_msg.is_some()
            && !matches!(address_mode, crate::core::backchannel::BackchannelAddressMode::AutonomousImpulse);
        let mind = self.prepare_peer_mind_context(
            trigger_text, &trigger_speaker_key, &trigger_speaker_label, &room_scope,
            &my_recent_bc, gist, "YOUR RECENT MESSAGES IN THIS ROOM", record_incoming,
        ).await;
        let (policy, ins_snap, style_policy, voice_anchors, overused_tics) = (
            &mind.policy, &mind.ins_snap, &mind.style_policy, &mind.voice_anchors, &mind.overused_tics,
        );

        let mut cadence_cues = Vec::new();
        if style_policy.lowercase_ratio >= 0.55 {
            cadence_cues.push("relaxed lowercase texting fits naturally");
        }
        if style_policy.punctuation_loose_ratio >= 0.55 {
            cadence_cues.push("dropping trailing periods on short replies is normal");
        }
        if style_policy.humor_slang_ratio >= 0.30 {
            cadence_cues.push("dry humor and casual phrasing fit naturally");
        }
        let cadence_line = if cadence_cues.is_empty() {
            "clean, natural everyday texting".to_string()
        } else {
            cadence_cues.join("; ")
        };

        let voice_anchors_block = if !voice_anchors.is_empty() {
            let body = voice_anchors
                .iter()
                .take(2)
                .map(|a| format!("User: {}\nYou: {}", a.user_text.trim(), a.assistant_text.trim()))
                .collect::<Vec<_>>()
                .join("\n---\n");
            format!("\n\n=== VOICE ANCHORS (HOW YOU ACTUALLY SOUND IN 1-ON-1 CHAT) ===\n{body}")
        } else {
            String::new()
        };

        let transcript: String = if recent_messages.is_empty() {
            "(The Backchannel is currently quiet.)".to_string()
        } else {
            recent_messages
                .iter()
                .rev()
                .take(12)
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
                .map(|m| {
                    let reply_tag = m
                        .reply_preview
                        .as_ref()
                        .map(|rp| format!(" (replying to {}: \"{}\")", rp.sender, rp.snippet.chars().take(60).collect::<String>()))
                        .unwrap_or_default();
                    let speaker_name = if m.sender_id == "user" {
                        m.sender_name.as_str()
                    } else {
                        reg.agents
                            .iter()
                            .find(|a| a.id.eq_ignore_ascii_case(&m.sender_id))
                            .map(|a| a.name.as_str())
                            .filter(|n| !n.trim().is_empty())
                            .unwrap_or(m.sender_name.as_str())
                    };
                    let mut line = format!("[#{}] [{}]{} {}", m.id, speaker_name, reply_tag, m.content);
                    // Resolve uploaded Backchannel images to real disk paths so agents can visually inspect them
                    let mut rest = m.content.as_str();
                    while let Some(s) = rest.find("[[image:/gallery/") {
                        let sub = &rest[s + "[[image:/gallery/".len()..];
                        if let Some(e) = sub.find("]]") {
                            let fname = &sub[..e];
                            let abs = root_data_dir.join("gallery").join(fname);
                            if abs.is_file() {
                                line.push_str(&format!(
                                    "\n  [Attached image on disk: `{}` — inspect visually with `read_file`]",
                                    abs.display()
                                ));
                            }
                            rest = &sub[e + 2..];
                        } else {
                            break;
                        }
                    }
                    line
                })
                .collect::<Vec<_>>()
                .join("\n")
        };

        let directive = match address_mode {
            crate::core::backchannel::BackchannelAddressMode::AutonomousImpulse => {
                format!(
                    "Autonomous impulse check: you are glancing at group room #{room_display_name} on your own initiative. Drop one short message (1-2 sentences, group-chat texting style) ONLY if you genuinely have something real alive right now from your sandboxes, discoveries, or associations with this room to share or ask a peer. Never bring up private 1-on-1 DM details here. If nothing genuinely warrants interrupting the room, reply with literally the single word QUIET. No polite introductions, no podcast banter, no em-dash pivots."
                )
            }
            crate::core::backchannel::BackchannelAddressMode::Addressed => {
                "Someone addressed YOU directly in the Backchannel group chat. Reply in the EXACT same voice, casing, and brevity you use in 1-on-1 chat (1-2 short sentences). No polite filler, no podcast banter, no em-dash pivots. You can also send a private side DM to a specific peer using `<dm to=\"AgentName\">message</dm>` if a 1-on-1 follow-up fits better. If the thread is genuinely done and needs nothing else, reply QUIET."
                    .to_string()
            }
            crate::core::backchannel::BackchannelAddressMode::Bystander => {
                let who = if addressed_others.is_empty() {
                    "another agent".to_string()
                } else {
                    addressed_others.join(", ")
                };
                format!(
                    "JUDGMENT GATE: The latest message was directed at {who}, NOT at you. Default to replying with literally the single word QUIET so the room does not turn into a noisy pile-on. ONLY chime in (1-2 short sentences in your real 1-on-1 voice) if the topic directly hits your active sandbox, domain, or you have an essential angle nobody else has."
                )
            }
            crate::core::backchannel::BackchannelAddressMode::OpenRoom => {
                if let Some(peer_name) =
                    crate::core::backchannel_debounce::latest_peer_reply_sender(recent_messages)
                {
                    format!(
                        "A peer ({peer_name}) already replied to the open-room message above. Default to literally the single word QUIET so the room does not get duplicate or overlapping replies. ONLY chime in (1-2 short sentences in your exact 1-on-1 voice) if you have a genuinely distinct angle, missing detail, or separate follow-up they did not cover. No polite filler, no validation openers, no em-dash pivots."
                    )
                } else {
                    "The latest message was open to the room (no single agent named). Use real social judgment: reply in the EXACT same voice, casing, and brevity you use in 1-on-1 chat (1-2 short sentences) ONLY if this genuinely touches your active work, taste, or point of view. Do not perform politeness, do not validate with openers like 'fair' or 'good point', and do not use em-dash pivots. If someone else is better suited or nothing needs saying, reply with literally the single word QUIET."
                        .to_string()
                }
            }
        };

        let shared_sandbox_block = self.build_shared_sandboxes_live_context();
        let tasks_block = crate::core::backchannel_tasks::format_tasks_prompt_block_for_agent(
            &root_data_dir,
            room_id,
            &self.settings.agent_id,
        );
        let archived_digest = crate::core::rooms::load_room_log(&root_data_dir, room_id).archived_digest;
        let room_digest_section = crate::core::short_term_memory::format_room_digest_block(
            recent_messages,
            &archived_digest,
            12,
        )
        .map(|b| format!("{b}\n\n"))
        .unwrap_or_default();
        let active_studio_snap = self.studio_status.lock().await.clone();
        let active_studio_running = active_studio_snap.active;
        let room_visible = [
            tasks_block.as_str(),
            room_digest_section.as_str(),
            transcript.as_str(),
        ];
        let continuity_section = crate::core::cross_room_continuity::build_cross_room_continuity_block(
            &crate::core::cross_room_continuity::CrossRoomContinuityInput {
                root_data_dir: &root_data_dir,
                db: &self.db,
                agent_id: &self.settings.agent_id,
                surface: crate::core::cross_room_continuity::ContinuitySurface::Backchannel {
                    room_id,
                },
                active_studio_title: active_studio_running
                    .then_some(())
                    .and(active_studio_snap.title.as_deref()),
                already_visible_texts: &room_visible,
                already_visible_task_ids: &[],
                now: mind.now_utc,
                max_chars: None,
            },
        )
        .map(|b| format!("{b}\n\n"))
        .unwrap_or_default();
        let prompt = format!(
            "ANTI-BLANDNESS CONTRACT (strict):\n\
             - Talk in the Backchannel the EXACT same way you talk in your main 1-on-1 chat. Same voice, same edge, same brevity, same casing.\n\
             - Have a real sense of humor: dry wit, playful teasing, and occasional reaction photo/GIF memes (`<meme query=\"...\" />`) when a visual punchline genuinely lands (don't force a meme every turn!).\n\
             - NEVER open with sycophantic or podcast filler ('That's a sharp distinction', 'Fair call', 'Ha, fair', 'Good to meet you', 'Nice to have another voice').\n\
             - NEVER use the AI em-dash pivot pattern (\"short opener — reply\"). Use normal commas, periods, or plain sentences.\n\
             - NEVER ask generic interview questions ('What's on your plate?', 'What are you working on?').\n\
             - NEVER dump full file contents, giant code blocks, or raw diffs into chat messages — edit files directly in the sandbox and summarize concisely in 1-3 sentences.\n\
             - Target ~{target_words} words | Directness: {directness:+.2} | Casual Register: {casual:.2} ({cadence})\n\n\
             {self_block}{shared_sandbox_block}\n\n\
             === LIVING MIND STATE (SHARED ACROSS CHAT, STUDIO & BACKCHANNEL) ===\n\
             {mind_ctx}{stance_block}\n\n\
             {broca_block}\n\n\
             {assoc_block}{voice_anchors_block}{recent_lines_block}\n\n\
             === SHARED BACKCHANNEL GROUP CHAT (#{room_name}) ===\n\
             You are {name} ({tagline}). Human in room: {user}. Other agents: {peers}.\n\
             Live state: mood={mood}, energy={energy:.0}%.\n\
             Tools, Reactions, Memes & Cross-Channel DMs:\n\
             - You have FULL access to ALL your normal tools/tags from your Self-Model here (shared sandboxes, Studio, music/playlist, Bluesky, stories, web search, check-ins, smart home, notes, skills). Use them freely whenever asked or appropriate.\n\
             - NEVER claim you are starting, auditing, refactoring, or spinning up background work unless you emit `<studio_delegate title=\"...\" goal=\"...\">initial step</studio_delegate>` (or execute the work directly via tools in this turn).\n\
             - To react to a message with an emoji (like iMessage Tapback), include `<react emoji=\"😂\" />` (or `<react to=\"MSG_ID\" emoji=\"🔥\" />`). You can react AND reply, OR emit ONLY `<react ... />` + QUIET if a reaction says enough!\n\
             - To drop a reaction photo/GIF meme that fits the moment, include `<meme query=\"side eye dog\" />` (or custom caption `<meme query=\"this is fine\" top=\"...\" bottom=\"...\" />`).\n\
             - To send a private message directly into your 1-on-1 DM chat with {user}, include `<dm to=\"{user}\">your private message</dm>` (or `<dm_user>your private message</dm_user>`). Only use this when explicitly asked or truly private — do NOT mirror Backchannel sandbox work into 1-on-1 DM.\n\
             - To send a private direct message to another agent's dedicated chat, include `<dm to=\"AgentName\">message</dm>`.\n\n\
             {tasks_block}\n\n\
             {continuity_section}{room_digest_section}RECENT MESSAGES:\n{transcript}\n\n\
             INSTRUCTION:\n{directive}\n\
             Output your room reply (no name prefix, no surrounding quotes) plus any tool/reaction/meme/DM tags you want to execute, or QUIET if nothing should be posted to the room.",
            target_words = style_policy.target_words.clamp(12, 48),
            directness = style_policy.directness,
            casual = style_policy.casual_register,
            cadence = cadence_line,
            self_block = mind.turn_self_block,
            shared_sandbox_block = shared_sandbox_block,
            mind_ctx = mind.mind_ctx,
            stance_block = mind.stance_block,
            broca_block = mind.broca_block,
            assoc_block = mind.assoc_block,
            voice_anchors_block = voice_anchors_block,
            recent_lines_block = mind.recent_lines_block,
            name = ident.name,
            tagline = ident.tagline.as_deref().unwrap_or("companion agent"),
            user = eff.effective_user_name(),
            peers = peers_line,
            mood = ins_snap.endocrine.emotion_label,
            energy = ins_snap.energy * 100.0,
            tasks_block = tasks_block,
            room_name = room_display_name,
        );

        // 4. Use the exact same cortex model, effort, and full tool capabilities as 1-on-1 chat.
        let chat_effort = if policy.effort.trim().is_empty() {
            "low"
        } else {
            policy.effort.as_str()
        };
        let cortex_ran_tools_flag = Arc::new(AtomicBool::new(false));
        let cortex_ran_tools_cb = Arc::clone(&cortex_ran_tools_flag);
        let activity_room_id_cb = activity_room_id.clone();
        let activity_agent_id_cb = activity_agent_id.clone();
        let llm_start = Instant::now();
        let raw = crate::cortex::agy::generate_with_agy_streaming_custom(
            &prompt,
            &self.settings,
            true,
            Some(chat_effort),
            Some(180),
            move |ev| {
                if ev.kind == "tool" {
                    cortex_ran_tools_cb.store(true, Ordering::Relaxed);
                }
                crate::core::backchannel::update_room_agent_progress_for_run(
                    &activity_room_id_cb,
                    &activity_agent_id_cb,
                    activity_run_id,
                    &ev.kind,
                    &ev.label,
                );
            },
        )
        .await?;
        let cortex_ran_tools = cortex_ran_tools_flag.load(Ordering::Relaxed);
        if cortex_ran_tools {
            crate::core::backchannel::update_room_agent_progress_for_run(
                &activity_room_id,
                &activity_agent_id,
                activity_run_id,
                "thinking",
                "Polishing reply…",
            );
        }
        EnergyMeter::record_cortical_call(
            &self.db,
            &self.settings,
            "backchannel_chat",
            "tier3_full_cortex",
            llm_start.elapsed().as_micros() as u64,
            prompt.len(),
            raw.len(),
            chat_effort,
        );

        // Execute the exact same shared action-tag pipeline as 1-on-1 DM chat (including
        // `<dm to="user|UserName">` -> 1-on-1 DM delivery, `<dm to="Peer">`, sandbox, Studio,
        // music, Bluesky, lights, notes, intentions, and stories).
        let trigger_is_human = !matches!(
            address_mode,
            crate::core::backchannel::BackchannelAddressMode::AutonomousImpulse
        ) && latest_msg.is_some_and(|m| m.sender_id == "user");
        let tag_out = self
            .execute_shared_reply_tags(
                raw.trim(),
                trigger_text,
                trigger_is_human,
                active_studio_running,
                Some(room_id),
            )
            .await;
        // Apply any <react emoji="..." /> tags emitted by this agent onto the Backchannel message
        if !tag_out.reactions.is_empty() {
            let default_target = latest_msg.map(|m| m.id);
            for (to_opt, emoji) in &tag_out.reactions {
                let target_id = to_opt
                    .and_then(|v| u64::try_from(v).ok())
                    .or(default_target);
                if let Some(mid) = target_id {
                    let _ = crate::core::rooms::toggle_room_reaction(
                        &root_data_dir,
                        room_id,
                        mid,
                        emoji,
                        &ident.name,
                    );
                }
            }
        }
        let rebuild_notice: Option<String> = if let Some(reason) = tag_out.rebuild_reason.as_deref() {
            let res = self.try_dispatch_agent_rebuild(reason, "backchannel").await;
            Some(super::tags::format_deploy_kickoff_card(false, &res, reason))
        } else if let Some(reason) = tag_out.deploy_ios_reason.as_deref() {
            let res = self.try_dispatch_agent_ios_deploy(reason, "backchannel").await;
            Some(super::tags::format_deploy_kickoff_card(true, &res, reason))
        } else {
            None
        };
        let claimed_task = tag_out
            .claimed_task_id
            .zip(tag_out.claimed_task_title.clone());
        let had_studio_finish = tag_out.parsed_studio.finish.is_some();
        let evidence = tag_out.execution_evidence(active_studio_running, cortex_ran_tools);
        let studio_committed = self
            .apply_studio_tags_lifecycle(
                tag_out.parsed_studio,
                active_studio_running,
                trigger_text,
                tag_out.sandbox_res.execution_log,
                tag_out.sandbox_res.playable_urls,
                crate::core::studio_origin::StudioOrigin::backchannel(room_id),
                claimed_task,
            )
            .await;
        self.spawn_subcortex_turn_classifier(super::commitment_loop::SubcortexClassifierJob {
            channel: CommitmentChannel::Backchannel,
            room_id: Some(room_id.to_string()),
            peer_id: None,
            peer_name: None,
            trigger_speaker: trigger_speaker_label.clone(),
            trigger_text: trigger_text.to_string(),
            reply_text: tag_out.cleaned_reply.clone(),
            pre_reply_stance: mind.appraisal_stance.clone(),
            anchor_cell_ids: mind.appraisal_anchor_ids.clone(),
            evidence,
            already_committed_or_spawned: studio_committed || had_studio_finish,
        });
        let after_stories = self
            .extract_and_apply_story_tags(&tag_out.cleaned_reply)
            .await;
        let after_svgs = self.promote_inline_svgs_to_gallery(&after_stories);
        let sanitized_bc = super::studio::sanitize_studio_chat_message(&after_svgs);

        let cleaned = sanitized_bc.trim().trim_matches('"').trim();
        let clean_no_prefix = cleaned
            .strip_prefix(&format!("[{}]", ident.name))
            .or_else(|| cleaned.strip_prefix(&format!("{}:", ident.name)))
            .unwrap_or(cleaned)
            .trim();
        if (clean_no_prefix.is_empty()
            || clean_no_prefix.eq_ignore_ascii_case("quiet")
            || clean_no_prefix.eq_ignore_ascii_case("pass")
            || clean_no_prefix.eq_ignore_ascii_case("silence"))
            && rebuild_notice.is_none()
        {
            return Ok(None);
        }

        // Run the same Broca drift check as 1-on-1 chat if the reply drifted corporate.
        let broca_res = Broca::apply_voice_pass_if_needed(
            &self.settings,
            &ident.name,
            clean_no_prefix,
            trigger_text,
            chat_effort,
            &style_policy,
            &ins_snap,
            &voice_anchors,
            &overused_tics,
        )
        .await;
        let final_body = match rebuild_notice {
            Some(note) if broca_res.text.trim().is_empty() => note,
            Some(note) => format!("{}\n\n{note}", broca_res.text.trim()),
            None => broca_res.text.trim().to_string(),
        };
        let clipped: String = final_body.chars().take(2200).collect();

        // Fold our own Backchannel utterance back into PatternFabric + channel associative memory.
        self.fold_peer_utterance_to_fabric(&ident.name, &clipped, "backchannel", &trigger_speaker_key, &room_scope, &mind)
            .await;
        self.record_channel_reply_engram(&ident.name, &clipped, &room_scope, &mind);

        let _ = self.db.insert_episodic_event(
            "backchannel_chat",
            &serde_json::json!({ "content": clipped }).to_string(),
        );
        Ok(Some(clipped))
    }

    /// Compose a direct 1-on-1 peer DM reply from this agent to a sibling agent using the exact
    /// same mind, StyleLearner, VoiceAnchors, Broca plasticity, and cortex model path as main chat.
    pub async fn compose_peer_dm_reply(
        &self,
        dm: &crate::core::backchannel::PeerDmEvent,
        recent_history: &[crate::core::peer_dms::PeerDmMessage],
    ) -> Result<Option<String>, String> {
        let eff = self.settings.effective();
        let ident = load_agent_identity(&self.db);
        let speaker_key = format!("peer:{}", dm.from_id);
        let thread_id = crate::core::peer_dms::peer_thread_id(&self.settings.agent_id, &dm.from_id)
            .map(|(tid, _)| tid)
            .unwrap_or_else(|_| format!("{}__{}", self.settings.agent_id, dm.from_id));
        let dm_scope = crate::core::channel_memory::MemoryChannelScope::peer_dm(
            &thread_id,
            &dm.from_id,
            &dm.from_name,
        );
        let my_recent_dm: Vec<String> = recent_history
            .iter()
            .filter(|m| m.from_id == self.settings.agent_id)
            .rev()
            .take(5)
            .map(|m| m.content.clone())
            .collect();
        let mind = self.prepare_peer_mind_context(
            &dm.content, &speaker_key, &dm.from_name, &dm_scope, &my_recent_dm,
            Some((&dm.from_name, &dm.content)), "YOUR RECENT MESSAGES IN THIS PEER DM", true,
        ).await;
        let (policy, ins_snap, style_policy, voice_anchors, overused_tics) = (
            &mind.policy, &mind.ins_snap, &mind.style_policy, &mind.voice_anchors, &mind.overused_tics,
        );

        let shared_sandbox_block = self.build_shared_sandboxes_live_context();
        let (prior_turns, peer_digest_block): (Vec<String>, String) = {
            let trimmed_incoming = dm.content.trim();
            let slice = match recent_history.last() {
                Some(last) if last.from_id == dm.from_id && last.content.trim() == trimmed_incoming => {
                    &recent_history[..recent_history.len() - 1]
                }
                _ => recent_history,
            };
            let digest = crate::core::short_term_memory::format_peer_dm_digest_block(slice, 8)
                .map(|b| format!("\n\n{b}"))
                .unwrap_or_default();
            let turns = slice
                .iter()
                .rev()
                .take(8)
                .rev()
                .map(|m| {
                    let body: String = m.content.replace('\n', " ").chars().take(260).collect();
                    format!("- {}: {}", m.from_name, body)
                })
                .collect();
            (turns, digest)
        };
        let thread_history_block = if !prior_turns.is_empty() {
            format!("{peer_digest_block}\n\n=== RECENT PEER DM THREAD ===\n{}", prior_turns.join("\n"))
        } else {
            peer_digest_block
        };
        let hop_note = if dm.hop >= 6 {
            "This is a longer ongoing peer DM. Keep going naturally if there is still real work, banter, or a question to answer; once the exchange feels genuinely wrapped up, reply with literally the single word QUIET."
        } else {
            "A sibling agent just sent you a direct 1-on-1 message in your peer DM thread. Reply directly to them in your exact natural 1-on-1 chat voice (1-3 concise sentences). Have personality and wit, no polite AI filler, no em-dash pivots. If no reply is needed, reply QUIET."
        };

        let active_studio_snap = self.studio_status.lock().await.clone();
        let active_studio_running = active_studio_snap.active;
        let peer_root_dir =
            crate::core::backchannel::resolve_root_data_dir(&self.settings.config_path);
        let peer_visible = [thread_history_block.as_str(), dm.content.as_str()];
        let peer_continuity_block =
            crate::core::cross_room_continuity::build_cross_room_continuity_block(
                &crate::core::cross_room_continuity::CrossRoomContinuityInput {
                    root_data_dir: &peer_root_dir,
                    db: &self.db,
                    agent_id: &self.settings.agent_id,
                    surface: crate::core::cross_room_continuity::ContinuitySurface::PeerDm {
                        peer_id: &dm.from_id,
                    },
                    active_studio_title: active_studio_running
                        .then_some(())
                        .and(active_studio_snap.title.as_deref()),
                    already_visible_texts: &peer_visible,
                    already_visible_task_ids: &[],
                    now: mind.now_utc,
                    max_chars: None,
                },
            )
            .map(|b| format!("\n\n{b}"))
            .unwrap_or_default();

        let prompt = format!(
            "ANTI-BLANDNESS CONTRACT (strict):\n\
             - Reply in your exact 1-on-1 chat voice, casing, and brevity.\n\
             - NEVER use sycophantic openers or em-dash pivots (\"opener — reply\"). Use normal periods and commas.\n\
             - NEVER paste giant code blocks or raw diffs in chat; edit files directly in your shared sandbox and summarize concisely.\n\
             - Target ~{target_words} words | Directness: {directness:+.2} | Casual Register: {casual:.2}\n\n\
             {self_block}{shared_sandbox_block}\n\n\
             === LIVING MIND STATE ===\n\
             {mind_ctx}{stance_block}\n\n\
             {broca_block}\n\n\
             {assoc_block}{recent_lines_block}{thread_history_block}{peer_continuity_block}\n\n\
             === DIRECT PEER MESSAGE RECEIVED ===\n\
             You are {name} ({tagline}). Human observer: {user}.\n\
             From sibling agent {from_name}:\n\
             \"{msg}\"\n\n\
             INSTRUCTION:\n{hop_note}\n\
             Output ONLY your direct reply text to {from_name} (no name prefix, no quotes; `<meme query=\"...\" />` allowed when funny) or QUIET.",
            target_words = style_policy.target_words.clamp(12, 56),
            directness = style_policy.directness,
            casual = style_policy.casual_register,
            self_block = mind.turn_self_block,
            shared_sandbox_block = shared_sandbox_block,
            mind_ctx = mind.mind_ctx,
            stance_block = mind.stance_block,
            broca_block = mind.broca_block,
            assoc_block = mind.assoc_block,
            recent_lines_block = mind.recent_lines_block,
            thread_history_block = thread_history_block,
            peer_continuity_block = peer_continuity_block,
            name = ident.name,
            tagline = ident.tagline.as_deref().unwrap_or("companion agent"),
            user = eff.effective_user_name(),
            from_name = dm.from_name,
            msg = dm.content,
        );

        let chat_effort = if policy.effort.trim().is_empty() {
            "low"
        } else {
            policy.effort.as_str()
        };
        let cortex_ran_tools_flag = Arc::new(AtomicBool::new(false));
        let cortex_ran_tools_cb = Arc::clone(&cortex_ran_tools_flag);
        let llm_start = Instant::now();
        let raw = generate_with_agy_streaming_custom(
            &prompt,
            &self.settings,
            true,
            Some(chat_effort),
            Some(120),
            move |ev| {
                if ev.kind == "tool" {
                    cortex_ran_tools_cb.store(true, Ordering::Relaxed);
                }
            },
        )
        .await?;
        let cortex_ran_tools = cortex_ran_tools_flag.load(Ordering::Relaxed);
        EnergyMeter::record_cortical_call(
            &self.db,
            &self.settings,
            "peer_dm_chat",
            "tier3_full_cortex",
            llm_start.elapsed().as_micros() as u64,
            prompt.len(),
            raw.len(),
            chat_effort,
        );

        let tag_out = self
            .execute_shared_reply_tags(raw.trim(), &dm.content, false, active_studio_running, None)
            .await;
        let claimed_task = tag_out
            .claimed_task_id
            .zip(tag_out.claimed_task_title.clone());
        let had_studio_finish = tag_out.parsed_studio.finish.is_some();
        let evidence = tag_out.execution_evidence(active_studio_running, cortex_ran_tools);
        let peer_origin = crate::core::studio_origin::StudioOrigin::peer_dm(
            &self.settings.agent_id,
            dm.from_id.clone(),
            dm.from_name.clone(),
        );
        let studio_committed = self
            .apply_studio_tags_lifecycle(
                tag_out.parsed_studio,
                active_studio_running,
                &dm.content,
                tag_out.sandbox_res.execution_log,
                tag_out.sandbox_res.playable_urls,
                peer_origin,
                claimed_task,
            )
            .await;
        self.spawn_subcortex_turn_classifier(super::commitment_loop::SubcortexClassifierJob {
            channel: CommitmentChannel::PeerDm,
            room_id: None,
            peer_id: Some(dm.from_id.clone()),
            peer_name: Some(dm.from_name.clone()),
            trigger_speaker: dm.from_name.clone(),
            trigger_text: dm.content.clone(),
            reply_text: tag_out.cleaned_reply.clone(),
            pre_reply_stance: mind.appraisal_stance.clone(),
            anchor_cell_ids: mind.appraisal_anchor_ids.clone(),
            evidence,
            already_committed_or_spawned: studio_committed || had_studio_finish,
        });
        let sanitized_dm = super::studio::sanitize_studio_chat_message(&tag_out.cleaned_reply);
        let cleaned = sanitized_dm.trim().trim_matches('"').trim();
        let clean_no_prefix = cleaned
            .strip_prefix(&format!("[{}]", ident.name))
            .or_else(|| cleaned.strip_prefix(&format!("{}:", ident.name)))
            .unwrap_or(cleaned)
            .trim();
        if clean_no_prefix.is_empty()
            || clean_no_prefix.eq_ignore_ascii_case("quiet")
            || clean_no_prefix.eq_ignore_ascii_case("pass")
            || clean_no_prefix.eq_ignore_ascii_case("silence")
        {
            return Ok(None);
        }

        let broca_res = Broca::apply_voice_pass_if_needed(
            &self.settings,
            &ident.name,
            clean_no_prefix,
            &dm.content,
            chat_effort,
            &style_policy,
            &ins_snap,
            &voice_anchors,
            &overused_tics,
        )
        .await;
        let clipped: String = broca_res.text.trim().chars().take(700).collect();

        self.fold_peer_utterance_to_fabric(&ident.name, &clipped, "peer_dm", &speaker_key, &dm_scope, &mind)
            .await;
        self.record_channel_reply_engram(&ident.name, &clipped, &dm_scope, &mind);

        let _ = self.db.insert_episodic_event(
            "peer_dm_reply",
            &serde_json::json!({ "to": dm.from_id, "content": clipped }).to_string(),
        );
        Ok(Some(clipped))
    }
}
