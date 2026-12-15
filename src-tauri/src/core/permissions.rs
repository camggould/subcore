use std::collections::VecDeque;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use serde::{Deserialize, Serialize};

const MAX_APPROVALS: usize = 100;
const MAX_QUEUE_ITEMS: usize = 64;
static REQ_SEQ: AtomicU64 = AtomicU64::new(1);

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum PermissionDecision { Allow, #[default] Ask, Deny }

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum PermissionScope { #[default] Sandbox, Tool, Network, Path }

impl PermissionScope {
    pub fn as_str(self) -> &'static str {
        match self { Self::Sandbox => "sandbox", Self::Tool => "tool", Self::Network => "network", Self::Path => "path" }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct PermissionApproval {
    pub id: String,
    pub scope: PermissionScope,
    pub target: String,
    pub decision: PermissionDecision,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    #[serde(default)]
    pub updated_at: String,
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum PermissionRequestStatus { #[default] Pending, ApprovedOnce, AlwaysAllowed, Rejected }

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum PermissionResolution { AllowOnce, Reject, AlwaysAllow }

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PendingPermissionRequest {
    pub id: String,
    pub agent_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_name: Option<String>,
    pub scope: PermissionScope,
    pub target: String,
    pub reason: String,
    pub status: PermissionRequestStatus,
    pub created_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resolved_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedPermissionRequest { pub scope: PermissionScope, pub target: String, pub reason: String }

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PermissionCheckOutcome { AllowedSaved, AllowedOnce, DeniedSaved, Queued(PendingPermissionRequest), Invalid(String) }

pub fn parse_permission_scope(raw: &str) -> Option<PermissionScope> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "sandbox" | "repo" | "workspace" => Some(PermissionScope::Sandbox),
        "tool" | "action" | "command" | "cmd" => Some(PermissionScope::Tool),
        "network" | "net" | "host" | "domain" | "url" => Some(PermissionScope::Network),
        "path" | "fs" | "filesystem" | "dir" | "directory" | "file" => Some(PermissionScope::Path),
        _ => None,
    }
}

pub fn host_permissions_config_path(agent_config_path: &Path) -> PathBuf {
    crate::core::backchannel::resolve_root_data_dir(agent_config_path).join("subcore.config.json")
}

pub fn normalize_approval_id(raw: Option<&str>, scope: PermissionScope, target: &str) -> String {
    let source = raw.map(str::trim).filter(|s| !s.is_empty()).map(str::to_string)
        .unwrap_or_else(|| format!("{}-{}", scope.as_str(), target.trim()));
    let (mut slug, mut prev_dash) = (String::with_capacity(source.len().min(64)), false);
    for ch in source.chars() {
        if slug.len() >= 64 { break; }
        if ch.is_ascii_alphanumeric() { slug.push(ch.to_ascii_lowercase()); prev_dash = false; }
        else if !prev_dash && !slug.is_empty() { slug.push('-'); prev_dash = true; }
    }
    let trimmed = slug.trim_matches('-').to_string();
    if trimmed.is_empty() { format!("{}-rule", scope.as_str()) } else { trimmed }
}

/// Reject overly broad roots, traversal segments, and unsafe characters for `path` approvals.
pub fn is_safe_approved_read_path(raw: &str) -> bool {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 240 || trimmed.contains(['\n', '\r', '"', '\\']) { return false; }
    let path = Path::new(trimmed);
    if !path.is_absolute() || path.components().any(|c| matches!(c, Component::ParentDir)) { return false; }
    let parts: Vec<String> = path.components().filter_map(|c| match c {
        Component::Normal(s) => Some(s.to_string_lossy().to_string()),
        _ => None,
    }).collect();
    !parts.is_empty() && !(matches!(parts[0].as_str(), "System" | "etc" | "var" | "private" | "Users" | "home") && parts.len() <= 2)
}

pub fn validate_target(scope: PermissionScope, raw_target: &str) -> Result<String, String> {
    let target = raw_target.trim();
    if target.is_empty() { return Err("Target cannot be empty.".into()); }
    if target.len() > 240 { return Err("Target must be 240 characters or fewer.".into()); }
    if target.chars().any(|c| c.is_control() || c == '"') {
        return Err("Target contains unsupported control or quote characters.".into());
    }
    if scope == PermissionScope::Path {
        let normalized = target.trim_end_matches('/');
        if !is_safe_approved_read_path(normalized) {
            return Err("Path approvals must be an absolute subdirectory (not /, system roots, home root, or ..).".into());
        }
        return Ok(normalized.to_string());
    }
    Ok(target.to_string())
}

pub fn upsert_permission_approval(list: &mut Vec<PermissionApproval>, mut incoming: PermissionApproval) -> Result<PermissionApproval, String> {
    incoming.target = validate_target(incoming.scope, &incoming.target)?;
    incoming.note = incoming.note.take().map(|s| s.trim().chars().take(160).collect::<String>()).filter(|s| !s.is_empty());
    let raw_id = if incoming.id.trim().is_empty() { None } else { Some(incoming.id.as_str()) };
    incoming.id = normalize_approval_id(raw_id, incoming.scope, &incoming.target);
    incoming.updated_at = chrono::Utc::now().to_rfc3339();
    if let Some(ex) = list.iter_mut().find(|item| item.id == incoming.id || (item.scope == incoming.scope && item.target.eq_ignore_ascii_case(&incoming.target))) {
        *ex = incoming.clone();
        return Ok(incoming);
    }
    if list.len() >= MAX_APPROVALS { return Err(format!("Maximum of {MAX_APPROVALS} permission rules reached.")); }
    list.push(incoming.clone());
    Ok(incoming)
}

pub fn remove_permission_approval(list: &mut Vec<PermissionApproval>, id: &str) -> bool {
    let before = list.len();
    list.retain(|item| item.id != id);
    list.len() != before
}

pub fn evaluate_saved_decision(approvals: &[PermissionApproval], scope: PermissionScope, target: &str) -> PermissionDecision {
    let trimmed = target.trim();
    if trimmed.is_empty() { return PermissionDecision::Ask; }
    let mut allowed = false;
    for rule in approvals.iter().filter(|r| r.scope == scope) {
        let rt = rule.target.trim();
        let hit = match scope {
            PermissionScope::Path => {
                let (t, r) = (trimmed.trim_end_matches('/'), rt.trim_end_matches('/'));
                !r.is_empty() && (t == r || (t.starts_with(r) && t.as_bytes().get(r.len()) == Some(&b'/')))
            }
            _ => rt == "*" || rt.eq_ignore_ascii_case(trimmed),
        };
        if hit {
            match rule.decision {
                PermissionDecision::Deny => return PermissionDecision::Deny,
                PermissionDecision::Allow => allowed = true,
                PermissionDecision::Ask => {}
            }
        }
    }
    if allowed { PermissionDecision::Allow } else { PermissionDecision::Ask }
}

pub fn format_resolution_steer_note(req: &PendingPermissionRequest) -> String {
    let action = match req.status {
        PermissionRequestStatus::ApprovedOnce => "ALLOWED ONCE — you may proceed once",
        PermissionRequestStatus::AlwaysAllowed => "ALWAYS ALLOWED (saved rule) — you may proceed",
        PermissionRequestStatus::Rejected => "REJECTED — do not perform this action",
        PermissionRequestStatus::Pending => "PENDING",
    };
    format!("Permission decision for {} \"{}\": {}.", req.scope.as_str(), req.target, action)
}

pub fn format_outcome_log_line(req: &ParsedPermissionRequest, outcome: &PermissionCheckOutcome) -> String {
    match outcome {
        PermissionCheckOutcome::AllowedSaved => format!("PERMISSION ALLOWED (saved): {} {}", req.scope.as_str(), req.target),
        PermissionCheckOutcome::AllowedOnce => format!("PERMISSION ALLOWED (once): {} {}", req.scope.as_str(), req.target),
        PermissionCheckOutcome::DeniedSaved => format!("PERMISSION DENIED (saved): {} {}", req.scope.as_str(), req.target),
        PermissionCheckOutcome::Queued(q) => format!("PERMISSION QUEUED ({}): awaiting user decision for {} {}", q.id, q.scope.as_str(), q.target),
        PermissionCheckOutcome::Invalid(err) => format!("PERMISSION REQUEST INVALID: {err}"),
    }
}

#[derive(Debug, Default)]
pub struct PermissionRequestQueue {
    requests: VecDeque<PendingPermissionRequest>,
    once_grants: VecDeque<(String, PermissionScope, String)>,
}

impl PermissionRequestQueue {
    pub fn enqueue(
        &mut self, agent_id: &str, agent_name: Option<&str>, scope: PermissionScope,
        target: &str, reason: &str, source: Option<&str>,
    ) -> Result<PendingPermissionRequest, String> {
        let clean_target = validate_target(scope, target)?;
        let clean_agent = match agent_id.trim() { "" => "primary", s => s };
        let clean_name = agent_name.map(str::trim).filter(|s| !s.is_empty()).map(|s| s.chars().take(64).collect());
        let clean_reason: String = reason.trim().chars().take(240).collect();
        let clean_source = source.map(str::trim).filter(|s| !s.is_empty()).map(str::to_string);

        if let Some(ex) = self.requests.iter_mut().find(|r| {
            r.status == PermissionRequestStatus::Pending && r.agent_id == clean_agent
                && r.scope == scope && r.target.eq_ignore_ascii_case(&clean_target)
        }) {
            if !clean_reason.is_empty() { ex.reason = clean_reason; }
            if clean_name.is_some() { ex.agent_name = clean_name; }
            if clean_source.is_some() { ex.source = clean_source; }
            return Ok(ex.clone());
        }

        let seq = REQ_SEQ.fetch_add(1, Ordering::Relaxed);
        let req = PendingPermissionRequest {
            id: format!("perm-{}-{seq}", chrono::Utc::now().timestamp_millis()),
            agent_id: clean_agent.to_string(), agent_name: clean_name, scope, target: clean_target,
            reason: clean_reason, status: PermissionRequestStatus::Pending,
            created_at: chrono::Utc::now().to_rfc3339(), resolved_at: None, source: clean_source,
        };
        self.requests.push_front(req.clone());
        while self.requests.len() > MAX_QUEUE_ITEMS {
            if let Some(pos) = self.requests.iter().rposition(|r| r.status != PermissionRequestStatus::Pending) {
                self.requests.remove(pos);
            } else { self.requests.pop_back(); }
        }
        Ok(req)
    }

    pub fn process_request(
        &mut self, agent_id: &str, agent_name: Option<&str>, scope: PermissionScope,
        target: &str, reason: &str, source: Option<&str>, approvals: &[PermissionApproval],
    ) -> PermissionCheckOutcome {
        let clean_target = match validate_target(scope, target) { Ok(t) => t, Err(e) => return PermissionCheckOutcome::Invalid(e) };
        match evaluate_saved_decision(approvals, scope, &clean_target) {
            PermissionDecision::Allow => PermissionCheckOutcome::AllowedSaved,
            PermissionDecision::Deny => PermissionCheckOutcome::DeniedSaved,
            PermissionDecision::Ask => {
                if self.take_once_grant(agent_id, scope, &clean_target) { return PermissionCheckOutcome::AllowedOnce; }
                match self.enqueue(agent_id, agent_name, scope, &clean_target, reason, source) {
                    Ok(req) => PermissionCheckOutcome::Queued(req),
                    Err(e) => PermissionCheckOutcome::Invalid(e),
                }
            }
        }
    }

    pub fn list_pending(&self) -> Vec<PendingPermissionRequest> {
        self.requests.iter().filter(|r| r.status == PermissionRequestStatus::Pending).cloned().collect()
    }

    pub fn list_recent(&self, limit: usize) -> Vec<PendingPermissionRequest> {
        self.requests.iter().filter(|r| r.status != PermissionRequestStatus::Pending).take(limit).cloned().collect()
    }

    pub fn resolve(
        &mut self, id: &str, resolution: PermissionResolution, approvals: &mut Vec<PermissionApproval>,
    ) -> Result<(PendingPermissionRequest, Option<PermissionApproval>), String> {
        let req = self.requests.iter_mut().find(|r| r.id == id.trim()).ok_or_else(|| "Permission request not found.".to_string())?;
        if req.status != PermissionRequestStatus::Pending { return Err("Permission request is already resolved.".into()); }
        let now = chrono::Utc::now().to_rfc3339();
        let saved = match resolution {
            PermissionResolution::AllowOnce => {
                req.status = PermissionRequestStatus::ApprovedOnce;
                req.resolved_at = Some(now);
                self.once_grants.push_front((req.agent_id.clone(), req.scope, req.target.clone()));
                while self.once_grants.len() > MAX_QUEUE_ITEMS { self.once_grants.pop_back(); }
                None
            }
            PermissionResolution::Reject => { req.status = PermissionRequestStatus::Rejected; req.resolved_at = Some(now); None }
            PermissionResolution::AlwaysAllow => {
                let rule = upsert_permission_approval(approvals, PermissionApproval {
                    scope: req.scope, target: req.target.clone(), decision: PermissionDecision::Allow,
                    note: Some(req.reason.clone()), ..Default::default()
                })?;
                req.status = PermissionRequestStatus::AlwaysAllowed;
                req.resolved_at = Some(now);
                Some(rule)
            }
        };
        Ok((req.clone(), saved))
    }

    pub fn take_once_grant(&mut self, agent_id: &str, scope: PermissionScope, target: &str) -> bool {
        let (a, t) = (agent_id.trim(), target.trim());
        self.once_grants.iter().position(|(ag, s, v)| *s == scope && v.eq_ignore_ascii_case(t) && (ag == a || a.is_empty()))
            .map(|pos| { self.once_grants.remove(pos); true }).unwrap_or(false)
    }
}

fn extract_tag_attr(attrs: &str, name: &str) -> Option<String> {
    let (lower, needle, mut from) = (attrs.to_ascii_lowercase(), format!("{}=", name.to_ascii_lowercase()), 0);
    while let Some(rel) = lower[from..].find(&needle) {
        let (idx, after) = (from + rel, from + rel + needle.len());
        if idx > 0 && !attrs.as_bytes()[idx - 1].is_ascii_whitespace() { from = after; continue; }
        let rest = attrs[after..].trim_start();
        let q = rest.chars().next()?;
        if q == '"' || q == '\'' { let inner = &rest[1..]; return Some(inner[..inner.find(q)?].trim().to_string()); }
        let end = rest.find(|c: char| c.is_ascii_whitespace() || c == '/' || c == '>').unwrap_or(rest.len());
        return Some(rest[..end].trim().to_string());
    }
    None
}

/// Extract `<request_permission scope="..." target="..." reason="..." />` (or paired form) from agent text.
pub fn extract_permission_request_tags(text: &str) -> (String, Vec<ParsedPermissionRequest>) {
    let (mut out, mut parsed, mut cur) = (String::with_capacity(text.len()), Vec::new(), 0);
    let (lower, open, close) = (text.to_ascii_lowercase(), "<request_permission", "</request_permission>");
    while let Some(rel) = lower[cur..].find(open) {
        let (start, after) = (cur + rel, cur + rel + open.len());
        if !matches!(text[after..].chars().next(), Some(c) if c.is_ascii_whitespace() || c == '>' || c == '/') {
            out.push_str(&text[cur..after]); cur = after; continue;
        }
        let Some(gt_rel) = text[after..].find('>') else { out.push_str(&text[cur..start]); cur = text.len(); break; };
        let (gt, raw) = (after + gt_rel, &text[after..after + gt_rel]);
        let attrs = raw.trim_end().trim_end_matches('/').trim();
        let (end_idx, body) = if raw.trim_end().ends_with('/') { (gt + 1, "") }
            else if let Some(cr) = lower[gt + 1..].find(close) { (gt + 1 + cr + close.len(), text[gt + 1..gt + 1 + cr].trim()) }
            else { (gt + 1, "") };
        out.push_str(&text[cur..start]); cur = end_idx;
        let target = extract_tag_attr(attrs, "target").unwrap_or_default();
        if !target.trim().is_empty() {
            parsed.push(ParsedPermissionRequest {
                scope: extract_tag_attr(attrs, "scope").and_then(|s| parse_permission_scope(&s)).unwrap_or(PermissionScope::Tool),
                target: target.trim().to_string(),
                reason: extract_tag_attr(attrs, "reason").filter(|s| !s.is_empty()).unwrap_or_else(|| body.to_string()),
            });
        }
    }
    out.push_str(&text[cur..]);
    (out.trim().to_string(), parsed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_broad_or_traversal_paths() {
        let (ha, hb) = (format!("/{}/{}", "Users", "alice"), format!("/{}/{}", "home", "alice"));
        for bad in ["/", "/Users", &ha, &hb, "/etc", "/tmp/../etc", "relative/dir"] {
            assert!(!is_safe_approved_read_path(bad), "expected reject for {bad}");
        }
        assert!(is_safe_approved_read_path("/opt/tools/sdk"));
        assert_eq!(validate_target(PermissionScope::Path, "/opt/tools/").unwrap(), "/opt/tools");
        let path_rules = vec![PermissionApproval {
            scope: PermissionScope::Path, target: "/opt/tools/".into(), decision: PermissionDecision::Allow, ..Default::default()
        }];
        assert_eq!(evaluate_saved_decision(&path_rules, PermissionScope::Path, "/opt/tools/sdk"), PermissionDecision::Allow);
    }

    #[test]
    fn rules_dedup_remove_and_deny_precedence() {
        let mut rules = Vec::new();
        let added = upsert_permission_approval(&mut rules, PermissionApproval {
            scope: PermissionScope::Network, target: "crates.io".into(), decision: PermissionDecision::Allow, ..Default::default()
        }).unwrap();
        assert_eq!(added.id, "network-crates-io");
        assert_eq!(evaluate_saved_decision(&rules, PermissionScope::Network, "crates.io"), PermissionDecision::Allow);
        upsert_permission_approval(&mut rules, PermissionApproval {
            scope: PermissionScope::Network, target: "*".into(), decision: PermissionDecision::Deny, ..Default::default()
        }).unwrap();
        assert_eq!(evaluate_saved_decision(&rules, PermissionScope::Network, "crates.io"), PermissionDecision::Deny);
        assert!(remove_permission_approval(&mut rules, &added.id));
    }

    #[test]
    fn extract_and_lifecycle_permission_requests() {
        let raw = "Hold on <request_permission scope=\"path\" target=\"/opt/tools/sdk\" reason=\"Inspect headers\" /> and <request_permission scope='network' target='crates.io'>Fetch index</request_permission>";
        let (clean, reqs) = extract_permission_request_tags(raw);
        assert!(!clean.contains("request_permission") && reqs.len() == 2 && reqs[0].scope == PermissionScope::Path && reqs[1].reason == "Fetch index");

        let (mut q, mut approvals) = (PermissionRequestQueue::default(), Vec::new());
        let r1 = q.enqueue("agent-a", Some("Alpha"), PermissionScope::Tool, "deploy_ios", "Push", Some("chat")).unwrap();
        assert_eq!(r1.id, q.enqueue("agent-a", Some("Alpha"), PermissionScope::Tool, "deploy_ios", "Push latest", Some("studio")).unwrap().id);
        let (res1, rule1) = q.resolve(&r1.id, PermissionResolution::AllowOnce, &mut approvals).unwrap();
        assert!(res1.status == PermissionRequestStatus::ApprovedOnce && rule1.is_none());
        assert_eq!(q.process_request("agent-a", Some("Alpha"), PermissionScope::Tool, "deploy_ios", "Retry", Some("studio"), &approvals), PermissionCheckOutcome::AllowedOnce);
        assert!(matches!(q.process_request("agent-a", Some("Alpha"), PermissionScope::Tool, "deploy_ios", "Again", Some("studio"), &approvals), PermissionCheckOutcome::Queued(_)));

        let r2 = q.enqueue("agent-a", Some("Alpha"), PermissionScope::Network, "crates.io", "Fetch", Some("studio")).unwrap();
        let (res2, rule2) = q.resolve(&r2.id, PermissionResolution::AlwaysAllow, &mut approvals).unwrap();
        assert!(res2.status == PermissionRequestStatus::AlwaysAllowed && rule2.is_some());
        assert_eq!(q.process_request("agent-b", Some("Beta"), PermissionScope::Network, "crates.io", "Check", Some("chat"), &approvals), PermissionCheckOutcome::AllowedSaved);
        assert!(q.resolve(&r2.id, PermissionResolution::Reject, &mut approvals).is_err());
        assert!(matches!(q.process_request("agent-a", None, PermissionScope::Path, "/etc", "No", None, &approvals), PermissionCheckOutcome::Invalid(_)));
    }

    #[test]
    fn host_config_path_unifies_primary_and_secondary_agents() {
        assert_eq!(
            host_permissions_config_path(Path::new("/tmp/subcore-data/subcore.config.json")),
            host_permissions_config_path(Path::new("/tmp/subcore-data/agents/beta/subcore.config.json")),
        );
    }
}
