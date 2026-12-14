use std::collections::VecDeque;
use std::fs;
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

pub fn parse_permission_scope(raw: &str) -> Option<PermissionScope> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "sandbox" | "repo" | "workspace" => Some(PermissionScope::Sandbox),
        "tool" | "action" | "command" | "cmd" => Some(PermissionScope::Tool),
        "network" | "net" | "host" | "domain" | "url" => Some(PermissionScope::Network),
        "path" | "fs" | "filesystem" | "dir" | "directory" | "file" => Some(PermissionScope::Path),
        _ => None,
    }
}

pub fn normalize_approval_id(raw: Option<&str>, scope: PermissionScope, target: &str) -> String {
    let source = raw.map(str::trim).filter(|s| !s.is_empty()).map(str::to_string)
        .unwrap_or_else(|| format!("{}-{}", scope.as_str(), target.trim()));
    let mut slug = String::with_capacity(source.len().min(64));
    let mut prev_dash = false;
    for ch in source.chars() {
        if slug.len() >= 64 { break; }
        if ch.is_ascii_alphanumeric() { slug.push(ch.to_ascii_lowercase()); prev_dash = false; }
        else if !prev_dash && !slug.is_empty() { slug.push('-'); prev_dash = true; }
    }
    let trimmed = slug.trim_matches('-').to_string();
    if trimmed.is_empty() { format!("{}-rule", scope.as_str()) } else { trimmed }
}

/// Verify a filesystem path prefix is safe to grant read-only access to under Seatbelt.
pub fn is_safe_approved_read_path(raw: &str) -> bool {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 240 || trimmed.contains('\n') || trimmed.contains('\r') || trimmed.contains('"') || trimmed.contains('\\') {
        return false;
    }
    let path = Path::new(trimmed);
    if !path.is_absolute() || path.components().any(|c| matches!(c, Component::ParentDir)) {
        return false;
    }
    let parts: Vec<String> = path.components().filter_map(|c| match c {
        Component::Normal(s) => Some(s.to_string_lossy().to_string()),
        _ => None,
    }).collect();
    if parts.is_empty() { return false; }
    let first = parts[0].as_str();
    if matches!(first, "System" | "etc" | "var" | "private" | "Users" | "home") && parts.len() <= 2 {
        return false;
    }
    true
}

pub fn validate_approval(approval: &PermissionApproval) -> Result<(), String> {
    let target = approval.target.trim();
    if target.is_empty() { return Err("Target cannot be empty.".to_string()); }
    if target.len() > 240 { return Err("Target must be 240 characters or fewer.".to_string()); }
    if target.chars().any(|c| c.is_control() || c == '"') {
        return Err("Target contains unsupported control or quote characters.".to_string());
    }
    if approval.scope == PermissionScope::Path && !is_safe_approved_read_path(target) {
        return Err("Path approvals must be an absolute subdirectory (not /, /Users, home root, or ..).".to_string());
    }
    Ok(())
}

pub fn upsert_permission_approval(list: &mut Vec<PermissionApproval>, mut incoming: PermissionApproval) -> Result<PermissionApproval, String> {
    incoming.target = incoming.target.trim().to_string();
    incoming.note = incoming.note.take().map(|s| s.trim().chars().take(160).collect::<String>()).filter(|s| !s.is_empty());
    validate_approval(&incoming)?;
    incoming.id = normalize_approval_id(if incoming.id.trim().is_empty() { None } else { Some(incoming.id.as_str()) }, incoming.scope, &incoming.target);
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

pub fn approved_seatbelt_read_paths(approvals: &[PermissionApproval]) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for rule in approvals {
        if rule.scope != PermissionScope::Path || rule.decision != PermissionDecision::Allow || !is_safe_approved_read_path(&rule.target) {
            continue;
        }
        let path = PathBuf::from(&rule.target);
        if path.is_dir() {
            let resolved = fs::canonicalize(&path).unwrap_or(path);
            if is_safe_approved_read_path(&resolved.to_string_lossy()) && !out.contains(&resolved) {
                out.push(resolved);
            }
        }
    }
    out
}

pub fn is_sandbox_network_denied(approvals: &[PermissionApproval], sandbox_ids: &[&str]) -> bool {
    approvals.iter().any(|rule| {
        rule.scope == PermissionScope::Network
            && rule.decision == PermissionDecision::Deny
            && (rule.target.trim() == "*" || sandbox_ids.iter().any(|id| rule.target.trim().eq_ignore_ascii_case(id)))
    })
}

pub fn evaluate_saved_decision(approvals: &[PermissionApproval], scope: PermissionScope, target: &str) -> PermissionDecision {
    let trimmed = target.trim();
    if trimmed.is_empty() { return PermissionDecision::Ask; }
    let mut allowed = false;
    for rule in approvals.iter().filter(|r| r.scope == scope) {
        let rt = rule.target.trim();
        let hit = match scope {
            PermissionScope::Path => trimmed == rt || (trimmed.starts_with(rt) && trimmed.as_bytes().get(rt.len()) == Some(&b'/')),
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

#[derive(Debug, Default)]
pub struct PermissionRequestQueue {
    requests: VecDeque<PendingPermissionRequest>,
    once_grants: VecDeque<(PermissionScope, String)>,
}

impl PermissionRequestQueue {
    pub fn enqueue(&mut self, agent_id: &str, scope: PermissionScope, target: &str, reason: &str, source: Option<&str>) -> Result<PendingPermissionRequest, String> {
        let clean_target = target.trim().to_string();
        let clean_reason: String = reason.trim().chars().take(220).collect();
        let clean_agent: String = {
            let a = agent_id.trim();
            if a.is_empty() { "primary".to_string() } else { a.chars().take(64).collect() }
        };
        validate_approval(&PermissionApproval { scope, target: clean_target.clone(), ..Default::default() })?;
        let now = chrono::Utc::now().to_rfc3339();
        if let Some(ex) = self.requests.iter_mut().find(|r| r.status == PermissionRequestStatus::Pending && r.agent_id == clean_agent && r.scope == scope && r.target.eq_ignore_ascii_case(&clean_target)) {
            if !clean_reason.is_empty() { ex.reason = clean_reason; }
            ex.created_at = now;
            return Ok(ex.clone());
        }
        let id = format!("preq-{}-{}", chrono::Utc::now().timestamp_millis(), REQ_SEQ.fetch_add(1, Ordering::Relaxed));
        let req = PendingPermissionRequest {
            id, agent_id: clean_agent, scope, target: clean_target,
            reason: if clean_reason.is_empty() { format!("Requesting {} access", scope.as_str()) } else { clean_reason },
            status: PermissionRequestStatus::Pending, created_at: now, resolved_at: None,
            source: source.map(|s| s.trim().to_string()).filter(|s| !s.is_empty()),
        };
        self.requests.push_front(req.clone());
        while self.requests.len() > MAX_QUEUE_ITEMS {
            if let Some(pos) = self.requests.iter().rposition(|r| r.status != PermissionRequestStatus::Pending) {
                self.requests.remove(pos);
            } else { self.requests.pop_back(); }
        }
        Ok(req)
    }

    pub fn list_pending(&self) -> Vec<PendingPermissionRequest> {
        self.requests.iter().filter(|r| r.status == PermissionRequestStatus::Pending).cloned().collect()
    }

    pub fn list_recent(&self, limit: usize) -> Vec<PendingPermissionRequest> {
        let mut out = self.list_pending();
        for item in &self.requests {
            if out.len() >= limit { break; }
            if item.status != PermissionRequestStatus::Pending { out.push(item.clone()); }
        }
        out.truncate(limit);
        out
    }

    pub fn resolve(&mut self, id: &str, resolution: PermissionResolution, approvals: &mut Vec<PermissionApproval>) -> Result<(PendingPermissionRequest, Option<PermissionApproval>), String> {
        let req = self.requests.iter_mut().find(|r| r.id == id.trim()).ok_or_else(|| "Permission request not found.".to_string())?;
        if req.status != PermissionRequestStatus::Pending {
            return Err("Permission request is already resolved.".to_string());
        }
        let now = chrono::Utc::now().to_rfc3339();
        let saved = match resolution {
            PermissionResolution::AllowOnce => {
                req.status = PermissionRequestStatus::ApprovedOnce;
                req.resolved_at = Some(now);
                self.once_grants.push_front((req.scope, req.target.clone()));
                while self.once_grants.len() > MAX_QUEUE_ITEMS { self.once_grants.pop_back(); }
                None
            }
            PermissionResolution::Reject => {
                req.status = PermissionRequestStatus::Rejected;
                req.resolved_at = Some(now);
                None
            }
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

    pub fn take_once_grant(&mut self, scope: PermissionScope, target: &str) -> bool {
        let t = target.trim();
        if let Some(pos) = self.once_grants.iter().position(|(s, v)| *s == scope && v.eq_ignore_ascii_case(t)) {
            self.once_grants.remove(pos);
            true
        } else { false }
    }
}

fn extract_tag_attr(attrs: &str, name: &str) -> Option<String> {
    let lower = attrs.to_ascii_lowercase();
    let needle = format!("{}=", name.to_ascii_lowercase());
    let mut from = 0;
    while let Some(rel) = lower[from..].find(&needle) {
        let idx = from + rel;
        let after = idx + needle.len();
        if idx > 0 && !attrs.as_bytes()[idx - 1].is_ascii_whitespace() { from = after; continue; }
        let rest = attrs[after..].trim_start();
        let q = rest.chars().next()?;
        if q == '"' || q == '\'' {
            let inner = &rest[1..];
            return Some(inner[..inner.find(q)?].trim().to_string());
        }
        let end = rest.find(|c: char| c.is_ascii_whitespace() || c == '/' || c == '>').unwrap_or(rest.len());
        return Some(rest[..end].trim().to_string());
    }
    None
}

/// Extract `<request_permission scope="..." target="..." reason="..." />` tags from agent output.
pub fn extract_permission_request_tags(text: &str) -> (String, Vec<ParsedPermissionRequest>) {
    let (mut out, mut parsed, mut cur) = (String::with_capacity(text.len()), Vec::new(), 0);
    let lower = text.to_ascii_lowercase();
    let (open, close) = ("<request_permission", "</request_permission>");
    while let Some(rel) = lower[cur..].find(open) {
        let start = cur + rel;
        let after = start + open.len();
        if !matches!(text[after..].chars().next(), Some(c) if c.is_ascii_whitespace() || c == '>' || c == '/') {
            out.push_str(&text[cur..after]); cur = after; continue;
        }
        let Some(gt_rel) = text[after..].find('>') else { break; };
        let gt = after + gt_rel;
        let raw = &text[after..gt];
        let attrs = raw.trim_end().trim_end_matches('/').trim();
        let (end_idx, body) = if raw.trim_end().ends_with('/') { (gt + 1, "") }
            else if let Some(cr) = lower[gt + 1..].find(close) { (gt + 1 + cr + close.len(), text[gt + 1..gt + 1 + cr].trim()) }
            else { (gt + 1, "") };
        out.push_str(&text[cur..start]);
        cur = end_idx;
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
        for bad in ["/", "/Users", &format!("/{}/{}", "Users", "alice"), &format!("/{}/{}", "home", "alice"), "/etc", "/tmp/../etc", "relative/path"] {
            assert!(!is_safe_approved_read_path(bad), "expected reject for {bad}");
        }
        assert!(is_safe_approved_read_path("/opt/tools/sdk"));
    }

    #[test]
    fn upsert_deduplicates_removes_and_checks_network_deny() {
        let mut list = Vec::new();
        let added = upsert_permission_approval(&mut list, PermissionApproval { scope: PermissionScope::Sandbox, target: "demo-repo".into(), decision: PermissionDecision::Ask, note: Some("Review".into()), ..Default::default() }).unwrap();
        assert_eq!(added.id, "sandbox-demo-repo");
        let updated = upsert_permission_approval(&mut list, PermissionApproval { scope: PermissionScope::Sandbox, target: "demo-repo".into(), decision: PermissionDecision::Allow, ..Default::default() }).unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(updated.decision, PermissionDecision::Allow);
        assert!(remove_permission_approval(&mut list, &updated.id));
        upsert_permission_approval(&mut list, PermissionApproval { scope: PermissionScope::Network, target: "demo-repo".into(), decision: PermissionDecision::Deny, ..Default::default() }).unwrap();
        assert!(is_sandbox_network_denied(&list, &["demo-repo"]));
        assert!(!is_sandbox_network_denied(&list, &["other"]));
    }

    #[test]
    fn extract_and_resolve_permission_requests() {
        let raw = "Hold on <request_permission scope=\"path\" target=\"/opt/tools/sdk\" reason=\"Inspect headers\" /> and <request_permission scope='network' target='crates.io'>Fetch index</request_permission>";
        let (clean, reqs) = extract_permission_request_tags(raw);
        assert!(!clean.contains("request_permission"));
        assert_eq!(reqs.len(), 2);
        assert_eq!(reqs[0].scope, PermissionScope::Path);
        assert_eq!(reqs[1].reason, "Fetch index");

        let mut q = PermissionRequestQueue::default();
        let mut approvals = Vec::new();
        let r1 = q.enqueue("primary", PermissionScope::Tool, "deploy_ios", "Push build", Some("chat")).unwrap();
        let r1_dup = q.enqueue("primary", PermissionScope::Tool, "deploy_ios", "Push latest", Some("chat")).unwrap();
        assert_eq!(r1.id, r1_dup.id);
        let (res1, rule1) = q.resolve(&r1.id, PermissionResolution::AllowOnce, &mut approvals).unwrap();
        assert_eq!(res1.status, PermissionRequestStatus::ApprovedOnce);
        assert!(rule1.is_none());
        assert!(q.take_once_grant(PermissionScope::Tool, "deploy_ios"));
        assert!(!q.take_once_grant(PermissionScope::Tool, "deploy_ios"));

        let r2 = q.enqueue("primary", PermissionScope::Network, "crates.io", "Fetch index", Some("studio")).unwrap();
        let (res2, rule2) = q.resolve(&r2.id, PermissionResolution::AlwaysAllow, &mut approvals).unwrap();
        assert_eq!(res2.status, PermissionRequestStatus::AlwaysAllowed);
        assert!(rule2.is_some());
        assert_eq!(evaluate_saved_decision(&approvals, PermissionScope::Network, "crates.io"), PermissionDecision::Allow);

        let r3 = q.enqueue("primary", PermissionScope::Sandbox, "contrib", "Run check", None).unwrap();
        let (res3, _) = q.resolve(&r3.id, PermissionResolution::Reject, &mut approvals).unwrap();
        assert_eq!(res3.status, PermissionRequestStatus::Rejected);
        assert!(q.enqueue("primary", PermissionScope::Path, "/etc", "No", None).is_err());
    }
}
