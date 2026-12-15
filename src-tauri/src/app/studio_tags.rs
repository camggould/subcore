
use tracing::{info, warn};

use crate::config::Settings;
use crate::core::sandbox::{
    capture_webpage_screenshot, exec_bg_in_sandbox, exec_in_sandbox_with_policy,
    run_sandbox_script,
    write_sandbox_file,
};


use super::tags::*;

#[derive(Debug, Clone, Default)]
pub(crate) struct StudioStatusUpdate {
    pub(crate) title: Option<String>,
    pub(crate) phase: Option<String>,
    pub(crate) progress: Option<f32>,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct StudioFinishCall {
    pub(crate) arc: Option<String>,
    pub(crate) summary: Option<String>,
    pub(crate) message: String,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct StudioCheckpointCall {
    pub(crate) arc: Option<String>,
    pub(crate) title: Option<String>,
    pub(crate) vision: Option<String>,
    pub(crate) dir: Option<String>,
    pub(crate) next: Option<String>,
    pub(crate) summary: Option<String>,
    pub(crate) draws_from: Vec<String>,
    pub(crate) message: String,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct StudioDelegateCall {
    pub(crate) title: Option<String>,
    pub(crate) goal: Option<String>,
    pub(crate) instructions: String,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct StudioTagParse {
    pub(crate) cleaned_reply: String,
    pub(crate) status_update: Option<StudioStatusUpdate>,
    pub(crate) delegate: Option<StudioDelegateCall>,
    pub(crate) steer_notes: Vec<String>,
    pub(crate) continue_note: Option<String>,
    pub(crate) checkpoint: Option<StudioCheckpointCall>,
    pub(crate) craft_notes: Vec<String>,
    pub(crate) finish: Option<StudioFinishCall>,
}

/// Quote-aware XML opening tag end finder: ignores `>` inside `"..."` or `'...'` attribute values
/// (with `\"` / `\'` escape support) so CSS selectors like `.nav > a` or nested `<header>` tags
/// inside `<studio_checkpoint next="...">` never choke the parser or spill raw attributes to chat.
pub(crate) fn find_xml_tag_end(s: &str, open_idx: usize) -> Option<usize> {
    let mut quote: Option<char> = None;
    let mut escaped = false;
    for (rel_i, ch) in s[open_idx..].char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        if let Some(q) = quote {
            if ch == '\\' {
                escaped = true;
            } else if ch == q {
                quote = None;
            }
        } else if ch == '"' || ch == '\'' {
            quote = Some(ch);
        } else if ch == '>' {
            return Some(open_idx + rel_i + 1);
        }
    }
    None
}

pub(crate) fn parse_tag_attr(header: &str, attr: &str) -> Option<String> {
    let bytes = header.as_bytes();
    let needle_eq = format!("{attr}=");
    let mut search_from = 0usize;
    while let Some(rel) = header[search_from..].find(&needle_eq) {
        let pos = search_from + rel;
        let boundary_ok = pos == 0
            || matches!(
                bytes[pos - 1] as char,
                ' ' | '\t' | '\n' | '\r' | '<'
            );
        if !boundary_ok {
            search_from = pos + needle_eq.len();
            continue;
        }
        let val_start = pos + needle_eq.len();
        let rest = &header[val_start..];
        let mut chars = rest.char_indices();
        let Some((_, q)) = chars.next() else {
            return None;
        };
        if q != '"' && q != '\'' {
            search_from = val_start;
            continue;
        }
        let mut out = String::new();
        let mut escaped = false;
        for (_, ch) in chars {
            if escaped {
                out.push(ch);
                escaped = false;
                continue;
            }
            if ch == '\\' {
                escaped = true;
                continue;
            }
            if ch == q {
                let clean = out.trim().to_string();
                return if clean.is_empty() { None } else { Some(clean) };
            }
            out.push(ch);
        }
        // Unterminated quote: still return whatever clean prefix was captured before end of tag
        let clean = out.trim().trim_end_matches("/>").trim_end_matches('>').trim().to_string();
        return if clean.is_empty() { None } else { Some(clean) };
    }
    None
}

#[derive(Clone, Copy)]
pub(crate) enum UnclosedTag { Break, Truncate, OpenTagOnly, TailAsBody }

pub(crate) struct XmlTagSpan {
    pub(crate) start: usize,
    pub(crate) after: usize,
    pub(crate) header: String,
    pub(crate) body: String,
}

impl XmlTagSpan {
    pub(crate) fn attr(&self, name: &str) -> Option<String> { parse_tag_attr(&self.header, name) }
}

pub(crate) fn replace_span(s: &str, start: usize, after: usize, replacement: &str) -> String {
    format!("{}{}{}", s[..start].trim_end(), replacement, s[after..].trim_start()).trim().to_string()
}

pub(crate) fn take_next_xml_tag(
    current: &mut String,
    tag_name: &str,
    live_only: bool,
    unclosed: UnclosedTag,
) -> Option<XmlTagSpan> {
    let open = format!("<{tag_name}");
    let start = if live_only {
        crate::core::task_trigger::find_live_xml_tag(current, &open)?
    } else {
        let mut from = 0;
        loop {
            let pos = from + current[from..].find(&open)?;
            if matches!(current[pos + open.len()..].chars().next(), Some(' ' | '\t' | '\n' | '\r' | '>' | '/')) {
                break pos;
            }
            from = pos + open.len();
        }
    };
    let close = format!("</{tag_name}>");
    let Some(tag_end) = find_xml_tag_end(current, start) else {
        return match unclosed {
            UnclosedTag::Break => None,
            UnclosedTag::TailAsBody => {
                let (header, after) = match current[start..].find(&close) {
                    Some(rel) => (current[start..start + rel].to_string(), start + rel + close.len()),
                    None => (current[start..].to_string(), current.len()),
                };
                Some(XmlTagSpan { start, after, header, body: String::new() })
            }
            UnclosedTag::Truncate | UnclosedTag::OpenTagOnly => {
                *current = current[..start].trim_end().to_string();
                None
            }
        };
    };
    let header = current[start..tag_end].to_string();
    let (body, after) = if header.trim_end().ends_with("/>") {
        (String::new(), tag_end)
    } else if let Some(rel_close) = current[tag_end..].find(&close) {
        (current[tag_end..tag_end + rel_close].trim().to_string(), tag_end + rel_close + close.len())
    } else {
        match unclosed {
            UnclosedTag::Break => return None,
            UnclosedTag::Truncate => { *current = current[..start].trim_end().to_string(); return None; }
            UnclosedTag::OpenTagOnly => (String::new(), tag_end),
            UnclosedTag::TailAsBody => (current[tag_end..].trim().to_string(), current.len()),
        }
    };
    Some(XmlTagSpan { start, after, header, body })
}

pub(crate) fn extract_xml_tags(
    current: &mut String, tag_name: &str, max: usize, live_only: bool, unclosed: UnclosedTag, sep: &str,
) -> Vec<XmlTagSpan> {
    let mut out = Vec::new();
    for _ in 0..max {
        let Some(tag) = take_next_xml_tag(current, tag_name, live_only, unclosed) else { break; };
        *current = replace_span(current, tag.start, tag.after, sep);
        out.push(tag);
    }
    out
}

pub(crate) fn extract_xml_tag_once(
    current: &mut String, tag_name: &str, live_only: bool, unclosed: UnclosedTag, sep: &str,
) -> Option<XmlTagSpan> {
    extract_xml_tags(current, tag_name, 1, live_only, unclosed, sep).into_iter().next()
}

pub(crate) fn extract_studio_tags(reply: &str) -> StudioTagParse {
    let mut current = reply.to_string();
    let mut out = StudioTagParse::default();

    // 1. <studio_status title="..." phase="..." progress="0.45" />
    for tag in extract_xml_tags(&mut current, "studio_status", 3, true, UnclosedTag::Truncate, "") {
        let mut upd = out.status_update.clone().unwrap_or_default();
        if let Some(t) = tag.attr("title") { upd.title = Some(t); }
        if let Some(p) = tag.attr("phase") { upd.phase = Some(p); }
        if let Some(pr) = tag.attr("progress").and_then(|s| s.parse::<f32>().ok()) {
            upd.progress = Some(pr.clamp(0.0, 1.0));
        }
        if upd.phase.is_none() && !tag.body.is_empty() { upd.phase = Some(tag.body); }
        out.status_update = Some(upd);
    }

    // 2. Explicit side-channel delegation: <studio_delegate ...> or <studio_start ...>
    let delegate_tag = extract_xml_tag_once(&mut current, "studio_delegate", true, UnclosedTag::TailAsBody, "")
        .or_else(|| extract_xml_tag_once(&mut current, "studio_start", true, UnclosedTag::TailAsBody, ""));
    if let Some(tag) = delegate_tag {
        out.delegate = Some(StudioDelegateCall { title: tag.attr("title"), goal: tag.attr("goal"), instructions: tag.body });
    }

    // 3. Non-interrupting mid-flight steering: <studio_steer>note</studio_steer>
    for tag in extract_xml_tags(&mut current, "studio_steer", 3, true, UnclosedTag::Truncate, "") {
        if !tag.body.is_empty() { out.steer_notes.push(tag.body); }
    }

    // 4. Reusable craft lessons: <craft_note>lesson learned</craft_note>
    for tag in extract_xml_tags(&mut current, "craft_note", 4, true, UnclosedTag::Truncate, "") {
        if !tag.body.is_empty() { out.craft_notes.push(tag.body); }
    }

    // 5. Multi-session checkpoint: <studio_checkpoint ...>optional handoff</studio_checkpoint>
    if let Some(tag) = extract_xml_tag_once(&mut current, "studio_checkpoint", true, UnclosedTag::TailAsBody, "") {
        let mut next = tag.attr("next");
        let draws_from = tag
            .attr("draws_from")
            .map(|raw| raw.split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect())
            .unwrap_or_default();
        if next.is_none() && !tag.body.is_empty() {
            next = tag.body.lines().find_map(|l| {
                let t = l.trim();
                t.strip_prefix("NEXT:").or_else(|| t.strip_prefix("Next:")).or_else(|| t.strip_prefix("next:"))
                    .map(|rest| rest.trim().to_string())
            }).filter(|s| !s.is_empty()).or_else(|| Some(tag.body.chars().take(240).collect()));
        }
        out.checkpoint = Some(StudioCheckpointCall {
            arc: tag.attr("arc"), title: tag.attr("title"), vision: tag.attr("vision"),
            dir: tag.attr("dir"), next, summary: tag.attr("summary"), draws_from, message: tag.body,
        });
    }

    // 6. Terminal tool call: <studio_finish arc="..." summary="...">final message</studio_finish>
    if let Some(tag) = extract_xml_tag_once(&mut current, "studio_finish", true, UnclosedTag::TailAsBody, "") {
        out.finish = Some(StudioFinishCall { arc: tag.attr("arc"), summary: tag.attr("summary"), message: tag.body });
    }

    // 7. Backwards-compatible <continue_work>next step</continue_work>
    if let Some(tag) = extract_xml_tag_once(&mut current, "continue_work", true, UnclosedTag::TailAsBody, "") {
        out.continue_note = Some(if tag.body.is_empty() {
            "Continuing creative studio iteration".to_string()
        } else {
            tag.body.chars().take(160).collect()
        });
    }

    out.cleaned_reply = current.replace("<studio_done>", "").replace("</studio_done>", "").trim().to_string();
    out
}

pub(crate) fn is_creative_work_request(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    if let Some(repo_slug) = crate::config::current_runtime_config()
        .sandbox_github_repo
        .or_else(|| std::env::var("SANDBOX_GITHUB_REPO").ok())
        .and_then(|r| r.split('/').next_back().map(|s| s.trim().to_ascii_lowercase()))
        .filter(|s| !s.is_empty())
    {
        if lower.contains(&repo_slug) {
            return true;
        }
    }
    const CREATIVE_SIGNALS: &[&str] = &[
        "vercel",
        "sandbox",
        "shader",
        "webgl",
        "synth",
        "audio worklet",
        "website",
        "web app",
        "webpage",
        "landing page",
        "deploy",
        "push to github",
        "creative",
        "generative",
        "make an art",
        "make art",
        "build a ",
        "build an ",
        "build something",
        "create a ",
        "create an ",
        "code a ",
        "write a game",
        "prototype",
        "canvas",
        "svg",
        "/workspace/site",
        "sandbox",
        "simulation",
        "lab",
        "learning rule",
        "research",
        "experiment",
        "ablation",
        "benchmark",
        "hypothesis",
        "keep iterating",
        "go ham",
    ];
    CREATIVE_SIGNALS.iter().any(|kw| lower.contains(kw))
}

/// Hard guardrail: the agent may ONLY register a new sandbox via `<sandbox_register>`
/// when the user explicitly asks to add/set up/create/register a sandbox or lab project.
pub(crate) fn user_requested_sandbox_setup(user_text: &str) -> bool {
    let lower = user_text.to_ascii_lowercase();
    let mentions_sandbox = lower.contains("sandbox")
        || lower.contains("new lab")
        || lower.contains("co-dev")
        || lower.contains("simulation tab")
        || lower.contains("workspace tab");
    let mentions_setup = lower.contains("add ")
        || lower.contains("set up")
        || lower.contains("setup")
        || lower.contains("create ")
        || lower.contains("register ")
        || lower.contains("wire up")
        || lower.contains("spin up")
        || lower.contains("clone ")
        || lower.contains("attach ")
        || lower.contains("make a ")
        || lower.contains("new ");
    mentions_sandbox && mentions_setup
}

/// Parse `<sandbox_register id="slug" name="Title" dir="slug" entry="/sandbox/slug/index.html" repo="optional" bench="optional" tick="optional">optional protocol</sandbox_register>`.
/// Strictly gated by `allow_register` (only true on direct user chat turns that requested sandbox setup).
pub(crate) fn extract_and_apply_sandbox_register_tags(
    reply: &str,
    settings: &Settings,
    allow_register: bool,
) -> (String, Vec<crate::config::SandboxAppConfig>) {
    let mut current = reply.to_string();
    let mut registered = Vec::new();
    for tag in extract_xml_tags(&mut current, "sandbox_register", 3, false, UnclosedTag::OpenTagOnly, "") {
        if !allow_register {
            warn!("Ignored unprompted <sandbox_register> tag (user did not request sandbox setup).");
            continue;
        }
        let id = tag.attr("id").unwrap_or_default();
        let name = tag.attr("name").unwrap_or_else(|| id.clone());
        let dir = tag.attr("dir").unwrap_or_else(|| id.clone());
        let entry_url = tag.attr("entry").or_else(|| tag.attr("entry_url")).unwrap_or_default();
        let repo = tag.attr("repo");
        let repos = tag
            .attr("repos")
            .map(|r| {
                r.split(',')
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        let bench_cmd = tag.attr("bench").or_else(|| tag.attr("bench_cmd"));
        let tick_cmd = tag.attr("tick").or_else(|| tag.attr("tick_cmd"));
        let description = tag.attr("desc").or_else(|| tag.attr("description"));
        let instructions = if tag.body.is_empty() { None } else { Some(tag.body) };

        let cfg = crate::config::SandboxAppConfig {
            id,
            name,
            description,
            repo,
            repos,
            dir,
            entry_url,
            bench_cmd,
            tick_cmd,
            instructions,
            shared_path: None,
            contribution_mode: None,
            pr_policy: None,
            branch_prefix: None,
            protected_branches: Vec::new(),
            max_open_prs: None,
        };
        match crate::config::upsert_sandbox_config(&settings.config_path, &settings.sandbox_dir, cfg) {
            Ok(saved) => {
                info!("Registered user-requested sandbox '{}' at /workspace/{}", saved.id, saved.dir);
                registered.push(saved);
            }
            Err(err) => warn!("Failed registering sandbox from tag: {err}"),
        }
    }
    (current, registered)
}

/// Resolve `<sandbox_write path="...">` so writes targeting a shared sandbox (e.g.
/// `subcore-organism/engine.js`) land directly inside the canonical `shared_path` rather than
/// a secondary agent's private `data/agents/<id>/sandbox/` directory.
fn resolve_sandbox_write_root_and_rel(
    sandbox_dir: &std::path::Path,
    sandboxes: &[crate::config::SandboxAppConfig],
    agent_id: &str,
    raw_filename: &str,
) -> (std::path::PathBuf, String) {
    let trimmed = raw_filename
        .trim()
        .trim_start_matches("/workspace/")
        .trim_start_matches("./");
    if let Some((first, rest)) = trimmed.split_once('/') {
        for sb in sandboxes {
            if (sb.shared_path.is_some() || sb.is_contribution_mode())
                && (first.eq_ignore_ascii_case(&sb.dir) || first.eq_ignore_ascii_case(&sb.id))
            {
                let target_dir = crate::core::contrib_worktree::resolve_effective_sandbox_dir(
                    sb,
                    sandbox_dir,
                    agent_id,
                );
                return (target_dir, rest.to_string());
            }
        }
    }
    (sandbox_dir.to_path_buf(), trimmed.to_string())
}

fn resolve_seatbelt_policy(
    sandbox_dir: &std::path::Path,
    exec_root: &std::path::Path,
    sandboxes: &[crate::config::SandboxAppConfig],
    agent_id: &str,
    cmd: &str,
) -> crate::core::sandbox_seatbelt::SeatbeltPolicy {
    let refs: Vec<crate::core::sandbox_seatbelt::ContributionSandboxRef<'_>> = sandboxes
        .iter()
        .filter(|s| s.is_contribution_mode())
        .map(|s| {
            let base_dir = s.resolve_dir(sandbox_dir);
            let wt_dir = crate::core::contrib_worktree::resolve_agent_contrib_dir(
                s,
                sandbox_dir,
                agent_id,
            );
            let cache_dir = crate::core::contrib_worktree::shared_cache_dir_for_base(&base_dir);
            crate::core::sandbox_seatbelt::ContributionSandboxRef {
                id: s.id.as_str(),
                dir: s.dir.as_str(),
                shared_path: s.shared_path.as_deref(),
                worktree_path: Some(wt_dir),
                cache_dir: Some(cache_dir),
                repos: s
                    .repo
                    .iter()
                    .chain(s.repos.iter())
                    .map(String::as_str)
                    .collect(),
            }
        })
        .collect();
    crate::core::sandbox_seatbelt::resolve_seatbelt_policy(sandbox_dir, exec_root, &refs, cmd)
}

fn parent_if_matching_leaf(path: &std::path::Path, dir_name: &str) -> std::path::PathBuf {
    if let Some(parent) = path.parent() {
        if path
            .file_name()
            .and_then(|n| n.to_str())
            .map(|n| n.eq_ignore_ascii_case(dir_name))
            .unwrap_or(false)
        {
            return parent.to_path_buf();
        }
    }
    path.to_path_buf()
}

fn resolve_sandbox_exec_root(
    sandbox_dir: &std::path::Path,
    sandboxes: &[crate::config::SandboxAppConfig],
    agent_id: &str,
    cmd_or_hint: &str,
) -> std::path::PathBuf {
    let low = cmd_or_hint.to_ascii_lowercase();
    for sb in sandboxes {
        if sb.shared_path.is_none() && !sb.is_contribution_mode() {
            continue;
        }
        let base_dir = sb.resolve_dir(sandbox_dir);
        let dir_low = sb.dir.to_ascii_lowercase();
        let id_low = sb.id.to_ascii_lowercase();
        let sp_low = sb.shared_path.as_deref().unwrap_or("").to_ascii_lowercase();
        let wt_hint_low = if sb.is_contribution_mode() {
            crate::core::contrib_worktree::expected_worktree_dir(&base_dir, sb, agent_id)
                .to_string_lossy()
                .to_ascii_lowercase()
        } else {
            String::new()
        };
        if (!dir_low.is_empty() && low.contains(&dir_low))
            || (!id_low.is_empty() && low.contains(&id_low))
            || (!sp_low.is_empty() && low.contains(&sp_low))
            || (!wt_hint_low.is_empty() && low.contains(&wt_hint_low))
        {
            let eff_dir = crate::core::contrib_worktree::resolve_effective_sandbox_dir(
                sb,
                sandbox_dir,
                agent_id,
            );
            return parent_if_matching_leaf(&eff_dir, &sb.dir);
        }
    }
    // If this agent has exactly one shared/contrib sandbox, default workspace root to its
    // isolated worktree parent (or shared parent) so `/workspace/<dir>` works directly.
    let shared_sbs: Vec<&crate::config::SandboxAppConfig> = sandboxes
        .iter()
        .filter(|sb| sb.shared_path.is_some() || sb.is_contribution_mode())
        .collect();
    if shared_sbs.len() == 1 {
        let sb = shared_sbs[0];
        let eff_dir = crate::core::contrib_worktree::resolve_effective_sandbox_dir(
            sb,
            sandbox_dir,
            agent_id,
        );
        return parent_if_matching_leaf(&eff_dir, &sb.dir);
    }
    sandbox_dir.to_path_buf()
}

pub(crate) async fn extract_and_apply_sandbox_tags_with_log(
    reply: &str,
    sandbox_dir: &std::path::Path,
    gallery_dir: &std::path::Path,
    sandboxes: &[crate::config::SandboxAppConfig],
    agent_id: &str,
) -> SandboxTagResult {
    let mut current = reply.to_string();
    let mut exec_logs: Vec<String> = Vec::new();
    let mut playable_urls: Vec<String> = Vec::new();
    let mut captured_screenshots: Vec<std::path::PathBuf> = Vec::new();
    let mut had_actions = false;
    let mut wrote_files = false;
    let mut ran_scripts = false;
    let mut executed_commands: Vec<String> = Vec::new();

    // 1. <sandbox_write path="project/file.ext">...</sandbox_write> and <sandbox_create filename="...">...</sandbox_create>
    for (open_prefix, close_tag) in [
        ("<sandbox_write", "</sandbox_write>"),
        ("<sandbox_create", "</sandbox_create>"),
    ] {
        for _ in 0..8 {
            let Some(start) = current.find(open_prefix) else {
                break;
            };
            let Some(rel_gt) = current[start..].find('>') else {
                current = current[..start].trim_end().to_string();
                exec_logs.push("WRITE ERROR: sandbox file tag truncated before '>'".to_string());
                break;
            };
            let body_start = start + rel_gt + 1;
            let header = current[start..body_start].to_string();
            let fname = parse_tag_attr(&header, "path")
                .or_else(|| parse_tag_attr(&header, "filename"))
                .unwrap_or_else(|| "sketch.html".to_string());

            let Some(rel_end) = current[body_start..].find(close_tag) else {
                current = current[..start].trim_end().to_string();
                exec_logs.push(format!("WRITE ERROR ({fname}): hit response limit before closing tag"));
                break;
            };
            let body_end = body_start + rel_end;
            let body = current[body_start..body_end].trim().to_string();

            current = format!(
                "{}{}",
                current[..start].trim_end(),
                current[body_end + close_tag.len()..].trim_start()
            )
            .trim()
            .to_string();

            if !body.is_empty() {
                had_actions = true;
                wrote_files = true;
                let (write_root, write_rel) =
                    resolve_sandbox_write_root_and_rel(sandbox_dir, sandboxes, agent_id, &fname);
                match write_sandbox_file(&write_root, &write_rel, &body) {
                    Ok(art) => {
                        if art.is_playable && !playable_urls.contains(&art.preview_url) {
                            playable_urls.push(art.preview_url.clone());
                        }
                        exec_logs.push(format!(
                            "WROTE /workspace/{} ({} bytes, preview {})",
                            art.filename, art.bytes, art.preview_url
                        ));
                    }
                    Err(err) => {
                        exec_logs.push(format!("WRITE FAILED ({fname}): {err}"));
                    }
                }
            }
        }
    }

    // 2. <sandbox_run lang="node|python|bash" filename="exp.js">...</sandbox_run>
    for tag in extract_xml_tags(&mut current, "sandbox_run", 3, false, UnclosedTag::Truncate, "") {
        let lang = tag.attr("lang").unwrap_or_else(|| "node".to_string());
        let fname = tag.attr("filename").unwrap_or_else(|| {
            if lang.starts_with("py") {
                "exp.py".to_string()
            } else if lang.starts_with("ba") || lang == "sh" {
                "exp.sh".to_string()
            } else {
                "exp.js".to_string()
            }
        });
        let body = tag.body;

        if !body.is_empty() {
            had_actions = true;
            ran_scripts = true;
            executed_commands.push(format!("run:{lang}:{fname}"));
            let run_root = resolve_sandbox_exec_root(
                sandbox_dir,
                sandboxes,
                agent_id,
                &format!("{fname} {body}"),
            );
            match run_sandbox_script(&run_root, &lang, &fname, &body).await {
                Ok(run) => {
                    exec_logs.push(format!(
                        "RUN {} ({}, exit {:?}, timed_out={}):\nSTDOUT:\n{}\nSTDERR:\n{}",
                        run.filename,
                        run.lang,
                        run.exit_code,
                        run.timed_out,
                        run.stdout.chars().take(4000).collect::<String>(),
                        run.stderr.chars().take(2000).collect::<String>()
                    ));
                }
                Err(err) => {
                    exec_logs.push(format!("RUN FAILED ({fname}): {err}"));
                }
            }
        }
    }

    // 3. <sandbox_exec>arbitrary command in isolated container microVM /workspace</sandbox_exec>
    for tag in extract_xml_tags(&mut current, "sandbox_exec", 4, false, UnclosedTag::Truncate, "") {
        let shell_cmd = tag.body;

        if !shell_cmd.is_empty() {
            had_actions = true;
            executed_commands.push(shell_cmd.split_whitespace().collect::<Vec<_>>().join(" "));
            let cmd_low = shell_cmd.to_ascii_lowercase();
            let looks_like_script_run = cmd_low.contains("node ")
                || cmd_low.contains("python")
                || cmd_low.contains("npm ")
                || cmd_low.contains("cargo ")
                || cmd_low.contains("pytest");
            if looks_like_script_run {
                ran_scripts = true;
            }
            let looks_like_file_write = cmd_low.contains(" > ")
                || cmd_low.contains(">>")
                || cmd_low.contains("tee ")
                || cmd_low.contains("sed -i")
                || cmd_low.contains("perl -i")
                || cmd_low.contains("cat <<")
                || cmd_low.contains("git commit")
                || cmd_low.contains("git push")
                || cmd_low.contains("git add")
                || cmd_low.contains("mv ")
                || cmd_low.contains("cp ")
                || cmd_low.contains("npm run build")
                || cmd_low.contains("vite build")
                || cmd_low.contains("writefilesync")
                || cmd_low.contains("fs.write")
                || cmd_low.contains("write_text(")
                || (cmd_low.contains("open(")
                    && (cmd_low.contains("'w'")
                        || cmd_low.contains("\"w\"")
                        || cmd_low.contains("'a'")
                        || cmd_low.contains("\"a\"")));
            if looks_like_file_write {
                wrote_files = true;
            }
            if let Err(blocked) =
                crate::core::contribution_guard::check_contribution_shell_command(&shell_cmd, sandboxes)
            {
                exec_logs.push(format!("EXEC BLOCKED (`{shell_cmd}`): {blocked}"));
                continue;
            }
            let exec_root = resolve_sandbox_exec_root(sandbox_dir, sandboxes, agent_id, &shell_cmd);
            let seatbelt_policy =
                resolve_seatbelt_policy(sandbox_dir, &exec_root, sandboxes, agent_id, &shell_cmd);
            match exec_in_sandbox_with_policy(
                &exec_root,
                &shell_cmd,
                "exec",
                "sh",
                45,
                seatbelt_policy,
            )
            .await
            {
                Ok(run) => {
                    exec_logs.push(format!(
                        "EXEC `{}` (exit {:?}, timed_out={}):\nSTDOUT:\n{}\nSTDERR:\n{}",
                        shell_cmd.chars().take(180).collect::<String>(),
                        run.exit_code,
                        run.timed_out,
                        run.stdout.chars().take(8000).collect::<String>(),
                        run.stderr.chars().take(2500).collect::<String>()
                    ));
                }
                Err(err) => {
                    exec_logs.push(format!("EXEC FAILED (`{shell_cmd}`): {err}"));
                }
            }
        }
    }

    // 4. <sandbox_bg>command</sandbox_bg> — truly detached background daemon/server (`docker exec -d`)
    for tag in extract_xml_tags(&mut current, "sandbox_bg", 2, false, UnclosedTag::Truncate, "") {
        let bg_cmd = tag.body;

        if !bg_cmd.is_empty() {
            had_actions = true;
            if let Err(blocked) =
                crate::core::contribution_guard::check_contribution_shell_command(&bg_cmd, sandboxes)
            {
                exec_logs.push(format!("BG DAEMON BLOCKED: {blocked}"));
                continue;
            }
            let bg_root = resolve_sandbox_exec_root(sandbox_dir, sandboxes, agent_id, &bg_cmd);
            match exec_bg_in_sandbox(&bg_root, &bg_cmd).await {
                Ok(run) => {
                    exec_logs.push(format!(
                        "BG DAEMON `{}` (exit {:?}): {} {}",
                        bg_cmd.chars().take(160).collect::<String>(),
                        run.exit_code,
                        run.stdout,
                        run.stderr
                    ));
                }
                Err(err) => {
                    exec_logs.push(format!("BG DAEMON FAILED: {err}"));
                }
            }
        }
    }

    // 5. <sandbox_screenshot url="https://..." viewport="desktop|mobile|both" />
    for tag in extract_xml_tags(&mut current, "sandbox_screenshot", 3, false, UnclosedTag::OpenTagOnly, "") {
        let url = tag.attr("url").unwrap_or_default();
        let viewport = tag.attr("viewport").unwrap_or_else(|| "both".to_string());

        if !url.is_empty() {
            had_actions = true;
            wrote_files = true;
            match capture_webpage_screenshot(gallery_dir, &url, &viewport).await {
                Ok(shots) => {
                    for s in shots {
                        exec_logs.push(format!(
                            "SCREENSHOT CAPTURED ({}, {}): inspect visually with `read_file` at `{}` (web URL {})",
                            s.viewport,
                            s.url,
                            s.local_path.display(),
                            s.gallery_url
                        ));
                        captured_screenshots.push(s.local_path);
                    }
                }
                Err(err) => {
                    exec_logs.push(format!("SCREENSHOT FAILED ({url}): {err}"));
                }
            }
        }
    }

    // Keep chat bubbles 100% clean human prose — never dump raw shell stdout or exit codes!
    // Only surface a playable /sandbox/*.html|svg link if the agent didn't already mention it.
    let unmentioned_playable: Vec<String> = playable_urls
        .iter()
        .filter(|u| !current.contains(u.as_str()))
        .cloned()
        .collect();
    if !unmentioned_playable.is_empty() {
        if !current.is_empty() {
            current.push_str("\n\n");
        }
        current.push_str(&unmentioned_playable.join(" · "));
    }

    SandboxTagResult {
        cleaned_reply: current,
        execution_log: exec_logs.join("\n---\n"),
        had_actions,
        wrote_files,
        ran_scripts,
        executed_commands,
        playable_urls,
        captured_screenshots,
    }
}

#[cfg(test)]
mod studio_tests {
    use super::*;

    #[test]
    fn extracts_studio_status_and_terminal_finish_cleanly() {
        let p1 = extract_studio_tags(
            "Heading into the studio now.\n<studio_status title=\"Edition 001\" phase=\"Writing renderer.ts\" progress=\"0.55\" />",
        );
        assert_eq!(p1.cleaned_reply, "Heading into the studio now.");
        let upd = p1.status_update.expect("status update");
        assert_eq!(upd.title.as_deref(), Some("Edition 001"));
        assert_eq!(upd.phase.as_deref(), Some("Writing renderer.ts"));
        assert!((upd.progress.unwrap() - 0.55).abs() < 0.001);
        assert!(p1.finish.is_none());

        let p2 = extract_studio_tags(
            "<studio_finish summary=\"Pushed Edition 001\">Edition 001 is live on subcore-art.</studio_finish>",
        );
        let fin = p2.finish.expect("terminal finish call");
        assert_eq!(fin.summary.as_deref(), Some("Pushed Edition 001"));
        let p3 = extract_studio_tags(
            "On it, handing that to the studio.\n<studio_delegate title=\"Edition 001\" goal=\"Build and push Edition 001 to subcore-art\">Inspect repo and finish renderer.ts</studio_delegate>\n<studio_steer>Keep ink slightly warmer</studio_steer>",
        );
        assert_eq!(p3.cleaned_reply, "On it, handing that to the studio.");
        let del = p3.delegate.expect("delegate call");
        assert_eq!(del.title.as_deref(), Some("Edition 001"));
        assert_eq!(del.goal.as_deref(), Some("Build and push Edition 001 to subcore-art"));
        assert_eq!(del.instructions, "Inspect repo and finish renderer.ts");
        assert_eq!(p3.steer_notes, vec!["Keep ink slightly warmer".to_string()]);
    }

    #[test]
    fn detects_creative_work_requests_without_false_positives() {
        assert!(is_creative_work_request("build a generative art piece for subcore-art and deploy to vercel"));
        assert!(is_creative_work_request("make a WebGL shader synth in your sandbox"));
        assert!(!is_creative_work_request("lol nice, how's my sleep looking today?"));
    }

    #[test]
    fn studio_checkpoint_survives_nested_tags_arrows_and_escaped_quotes() {
        let raw = r#"Wrapping session 10 cleanly.
<studio_checkpoint arc="site-revamp" title="Site Revamp" dir="/workspace/site" summary="Cleared 390px overflow in .nav > a and <header>" next="Audit <main> grid on 768px and replace \"placeholder\" SVGs">DONE: Fixed 390px horizontal overflow in styles.css (.nav > a).
NEXT: Audit <main> tablet breakpoint and ship updated SVG.</studio_checkpoint>"#;
        let parsed = extract_studio_tags(raw);
        assert_eq!(parsed.cleaned_reply, "Wrapping session 10 cleanly.");
        let cp = parsed.checkpoint.expect("checkpoint must parse cleanly");
        assert_eq!(cp.arc.as_deref(), Some("site-revamp"));
        assert_eq!(
            cp.summary.as_deref(),
            Some("Cleared 390px overflow in .nav > a and <header>")
        );
        assert_eq!(
            cp.next.as_deref(),
            Some("Audit <main> grid on 768px and replace \"placeholder\" SVGs")
        );
        assert!(cp.message.contains("Fixed 390px horizontal overflow"));
        assert!(!parsed.cleaned_reply.contains("studio_checkpoint"));
    }

    #[test]
    fn resolves_shared_sandbox_write_target_and_react_tags() {
        let sbs = vec![crate::config::SandboxAppConfig {
            id: "lab".to_string(),
            name: "Shared Lab".to_string(),
            description: None,
            repo: None,
            repos: Vec::new(),
            dir: "lab".to_string(),
            entry_url: String::new(),
            bench_cmd: None,
            tick_cmd: None,
            instructions: None,
            shared_path: Some("/tmp/primary/sandbox/lab".to_string()),
            contribution_mode: None,
            pr_policy: None,
            branch_prefix: None,
            protected_branches: Vec::new(),
            max_open_prs: None,
        }];
        let (root, rel) = resolve_sandbox_write_root_and_rel(
            std::path::Path::new("/tmp/agent2/sandbox"),
            &sbs,
            "agent2",
            "lab/src/engine.js",
        );
        assert_eq!(root, std::path::PathBuf::from("/tmp/primary/sandbox/lab"));
        assert_eq!(rel, "src/engine.js");

        let (cleaned, reacts) = extract_react_tags("lol fair <react emoji=\"💀\" /> <react to=\"42\" emoji=\"🔥\" />");
        assert_eq!(cleaned, "lol fair");
        assert_eq!(reacts, vec![(None, "💀".to_string()), (Some(42), "🔥".to_string())]);
    }

    #[test]
    fn resolves_isolated_per_agent_worktree_for_contrib_sandbox_tags() {
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let root = std::env::temp_dir().join(format!("subcore-tags-contrib-{nanos}"));
        let repo_dir = root.join("sandbox/contrib-app");
        std::fs::create_dir_all(&repo_dir).unwrap();
        let git = |args: &[&str]| {
            let mut cmd = std::process::Command::new("git");
            cmd.args(args).current_dir(&repo_dir);
            for var in [
                "GIT_DIR",
                "GIT_WORK_TREE",
                "GIT_INDEX_FILE",
                "GIT_COMMON_DIR",
                "GIT_OBJECT_DIRECTORY",
                "GIT_ALTERNATE_OBJECT_DIRECTORIES",
                "GIT_PREFIX",
            ] {
                cmd.env_remove(var);
            }
            assert!(cmd.output().unwrap().status.success());
        };
        git(&["init", "-b", "main"]);
        git(&["config", "user.name", "Test"]);
        git(&["config", "user.email", "test@example.com"]);
        std::fs::write(repo_dir.join("README.md"), "hi\n").unwrap();
        git(&["add", "README.md"]);
        git(&["commit", "-m", "init"]);

        let sbs = vec![crate::config::SandboxAppConfig {
            id: "contrib-app".into(), name: "Contrib App".into(), description: None, repo: None,
            repos: Vec::new(), dir: "contrib-app".into(), entry_url: String::new(),
            bench_cmd: None, tick_cmd: None, instructions: None,
            shared_path: Some(repo_dir.to_string_lossy().into()),
            contribution_mode: Some(true), pr_policy: Some("draft_pr".into()),
            branch_prefix: Some("agent/".into()), protected_branches: vec!["main".into()],
            max_open_prs: Some(2),
        }];
        let (root_a, rel_a) = resolve_sandbox_write_root_and_rel(&root.join("a/sb"), &sbs, "alpha", "contrib-app/src/main.rs");
        let (root_b, rel_b) = resolve_sandbox_write_root_and_rel(&root.join("b/sb"), &sbs, "beta", "contrib-app/src/main.rs");
        assert_eq!((rel_a.as_str(), rel_b.as_str()), ("src/main.rs", "src/main.rs"));
        assert_ne!(root_a, root_b);
        assert_ne!(root_a, std::fs::canonicalize(&repo_dir).unwrap());
        assert!(root_a.join(".git").is_file() && root_b.join(".git").is_file());

        let exec_a = resolve_sandbox_exec_root(&root.join("a/sb"), &sbs, "alpha", "cd contrib-app && git status");
        assert_eq!(exec_a, root_a.parent().unwrap());
        let policy_a = resolve_seatbelt_policy(&root.join("a/sb"), &exec_a, &sbs, "alpha", "cd contrib-app && cargo test");
        assert!(policy_a.contribution_mode && policy_a.contribution_dirs == vec![root_a] && !policy_a.shared_cache_dirs.is_empty());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn studio_delegate_skips_backticked_prose_and_accepts_studio_start_alias() {
        let raw = "Without a `<studio_delegate>` tag, nothing spawns. Firing a real run now.\n\
                   <studio_delegate title=\"Enforce Triggers\" goal=\"Audit reply pipeline\">Checking peer_chat.rs</studio_delegate>";
        let parsed = extract_studio_tags(raw);
        assert_eq!(
            parsed.cleaned_reply,
            "Without a `<studio_delegate>` tag, nothing spawns. Firing a real run now."
        );
        let del = parsed.delegate.expect("must parse real delegate tag");
        assert_eq!(del.title.as_deref(), Some("Enforce Triggers"));
        assert_eq!(del.goal.as_deref(), Some("Audit reply pipeline"));
        assert_eq!(del.instructions, "Checking peer_chat.rs");

        let alias = extract_studio_tags(
            "Starting now.\n<studio_start title=\"Alias Run\" goal=\"Verify alias\">Step 1</studio_start>",
        );
        let del2 = alias.delegate.expect("must parse studio_start alias");
        assert_eq!(del2.title.as_deref(), Some("Alias Run"));
        assert_eq!(del2.goal.as_deref(), Some("Verify alias"));
        assert_eq!(del2.instructions, "Step 1");
    }
}
