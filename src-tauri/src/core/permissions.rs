use std::fs;
use std::path::{Component, Path, PathBuf};

use serde::{Deserialize, Serialize};

/// User decision for a saved permission approval rule.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum PermissionDecision {
    Allow,
    #[default]
    Ask,
    Deny,
}

/// System-agnostic category for a permission approval rule.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum PermissionScope {
    #[default]
    Sandbox,
    Tool,
    Network,
    Path,
}

impl PermissionScope {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Sandbox => "sandbox",
            Self::Tool => "tool",
            Self::Network => "network",
            Self::Path => "path",
        }
    }
}

/// Persisted user-managed permission approval stored in `subcore.config.json`.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct PermissionApproval {
    pub id: String,
    pub scope: PermissionScope,
    /// Target identifier: sandbox id, tool name, domain/host, or validated directory prefix.
    pub target: String,
    pub decision: PermissionDecision,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    #[serde(default)]
    pub updated_at: String,
}

const MAX_APPROVALS: usize = 100;

/// Build a stable URL-safe slug ID from explicit id or `(scope, target)`.
pub fn normalize_approval_id(raw: Option<&str>, scope: PermissionScope, target: &str) -> String {
    let source = raw
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| format!("{}-{}", scope.as_str(), target.trim()));

    let mut slug = String::with_capacity(source.len().min(64));
    let mut prev_dash = false;
    for ch in source.chars() {
        if slug.len() >= 64 {
            break;
        }
        if ch.is_ascii_alphanumeric() {
            slug.push(ch.to_ascii_lowercase());
            prev_dash = false;
        } else if !prev_dash && !slug.is_empty() {
            slug.push('-');
            prev_dash = true;
        }
    }
    let trimmed = slug.trim_matches('-').to_string();
    if trimmed.is_empty() {
        format!("{}-rule", scope.as_str())
    } else {
        trimmed
    }
}

/// Verify a filesystem path prefix is safe to grant read-only access to under Seatbelt.
/// Rejects root, `/Users`, top-level home directories, system config dirs, and `..` traversal.
pub fn is_safe_approved_read_path(raw: &str) -> bool {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 240 {
        return false;
    }
    if trimmed.contains('\n') || trimmed.contains('\r') || trimmed.contains('"') || trimmed.contains('\\') {
        return false;
    }
    let path = Path::new(trimmed);
    if !path.is_absolute() {
        return false;
    }
    if path.components().any(|c| matches!(c, Component::ParentDir)) {
        return false;
    }
    let parts: Vec<String> = path
        .components()
        .filter_map(|c| match c {
            Component::Normal(s) => Some(s.to_string_lossy().to_string()),
            _ => None,
        })
        .collect();
    if parts.is_empty() {
        return false;
    }
    let first = parts[0].as_str();
    if matches!(first, "System" | "etc" | "var" | "private") && parts.len() <= 2 {
        return false;
    }
    if matches!(first, "Users" | "home") && parts.len() <= 2 {
        return false;
    }
    true
}

/// Validate a permission approval before persisting.
pub fn validate_approval(approval: &PermissionApproval) -> Result<(), String> {
    let target = approval.target.trim();
    if target.is_empty() {
        return Err("Target cannot be empty.".to_string());
    }
    if target.len() > 240 {
        return Err("Target must be 240 characters or fewer.".to_string());
    }
    if target.chars().any(|c| c.is_control() || c == '"') {
        return Err("Target contains unsupported control or quote characters.".to_string());
    }
    if approval.scope == PermissionScope::Path && !is_safe_approved_read_path(target) {
        return Err(
            "Path approvals must be an absolute subdirectory (not /, /Users, home root, or ..)."
                .to_string(),
        );
    }
    Ok(())
}

/// Insert or update a permission approval rule in `list`.
pub fn upsert_permission_approval(
    list: &mut Vec<PermissionApproval>,
    mut incoming: PermissionApproval,
) -> Result<PermissionApproval, String> {
    incoming.target = incoming.target.trim().to_string();
    incoming.note = incoming
        .note
        .take()
        .map(|s| s.trim().chars().take(160).collect::<String>())
        .filter(|s| !s.is_empty());
    validate_approval(&incoming)?;

    let normalized_id = normalize_approval_id(
        if incoming.id.trim().is_empty() {
            None
        } else {
            Some(incoming.id.as_str())
        },
        incoming.scope,
        &incoming.target,
    );
    incoming.id = normalized_id;
    incoming.updated_at = chrono::Utc::now().to_rfc3339();

    if let Some(existing) = list.iter_mut().find(|item| {
        item.id == incoming.id
            || (item.scope == incoming.scope
                && item.target.eq_ignore_ascii_case(&incoming.target))
    }) {
        *existing = incoming.clone();
        return Ok(incoming);
    }

    if list.len() >= MAX_APPROVALS {
        return Err(format!("Maximum of {MAX_APPROVALS} permission rules reached."));
    }
    list.push(incoming.clone());
    Ok(incoming)
}

/// Remove a permission approval by `id`, returning true if an entry was removed.
pub fn remove_permission_approval(list: &mut Vec<PermissionApproval>, id: &str) -> bool {
    let before = list.len();
    list.retain(|item| item.id != id);
    list.len() != before
}

/// Return validated canonicalized directories approved for Seatbelt read access.
pub fn approved_seatbelt_read_paths(approvals: &[PermissionApproval]) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for rule in approvals {
        if rule.scope != PermissionScope::Path || rule.decision != PermissionDecision::Allow {
            continue;
        }
        if !is_safe_approved_read_path(&rule.target) {
            continue;
        }
        let path = PathBuf::from(&rule.target);
        if path.is_dir() {
            let resolved = fs::canonicalize(&path).unwrap_or(path);
            let resolved_s = resolved.to_string_lossy();
            if is_safe_approved_read_path(&resolved_s) && !out.contains(&resolved) {
                out.push(resolved);
            }
        }
    }
    out
}

/// Return true if outbound network has been explicitly denied for any target sandbox or globally (`*`).
pub fn is_sandbox_network_denied(approvals: &[PermissionApproval], sandbox_ids: &[&str]) -> bool {
    approvals.iter().any(|rule| {
        rule.scope == PermissionScope::Network
            && rule.decision == PermissionDecision::Deny
            && (rule.target.trim() == "*"
                || sandbox_ids
                    .iter()
                    .any(|id| rule.target.trim().eq_ignore_ascii_case(id)))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_broad_or_traversal_paths() {
        assert!(!is_safe_approved_read_path("/"));
        assert!(!is_safe_approved_read_path("/Users"));
        assert!(!is_safe_approved_read_path(&format!("/{}/{}", "Users", "alice")));
        assert!(!is_safe_approved_read_path(&format!("/{}/{}", "home", "alice")));
        assert!(!is_safe_approved_read_path("/etc"));
        assert!(!is_safe_approved_read_path("/tmp/../etc"));
        assert!(!is_safe_approved_read_path("relative/path"));
        assert!(is_safe_approved_read_path("/opt/tools/sdk"));
    }

    #[test]
    fn upsert_deduplicates_and_removes_approvals() {
        let mut list = Vec::new();
        let added = upsert_permission_approval(
            &mut list,
            PermissionApproval {
                scope: PermissionScope::Sandbox,
                target: "demo-repo".to_string(),
                decision: PermissionDecision::Ask,
                note: Some("Require review".to_string()),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(added.id, "sandbox-demo-repo");
        assert_eq!(list.len(), 1);

        let updated = upsert_permission_approval(
            &mut list,
            PermissionApproval {
                scope: PermissionScope::Sandbox,
                target: "demo-repo".to_string(),
                decision: PermissionDecision::Allow,
                note: None,
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(updated.decision, PermissionDecision::Allow);
        assert!(remove_permission_approval(&mut list, &updated.id));
        assert!(list.is_empty());
    }

    #[test]
    fn network_deny_matches_wildcard_or_sandbox_id() {
        let rules = vec![PermissionApproval {
            id: "network-demo".to_string(),
            scope: PermissionScope::Network,
            target: "demo-contrib".to_string(),
            decision: PermissionDecision::Deny,
            ..Default::default()
        }];
        assert!(is_sandbox_network_denied(&rules, &["demo-contrib"]));
        assert!(!is_sandbox_network_denied(&rules, &["other-contrib"]));
    }
}
