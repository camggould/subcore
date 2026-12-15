//! Structural XML Tag & Execution-Evidence Primitives for Cortex Replies.
//!
//! Provides code-fence/inline-backtick-aware XML tag scanning (`find_live_xml_tag`)
//! and structured per-turn execution evidence (`TurnExecutionEvidence`) consumed by
//! the subcortex commitment classifier in `core::commitment`.

/// Execution evidence collected during a single DM, Backchannel, or Peer DM turn.
#[derive(Debug, Clone, Default)]
pub struct TurnExecutionEvidence {
    /// Whether a Studio loop was already active before this turn started.
    pub active_studio_running: bool,
    /// Whether the reply emitted `<studio_delegate>`, `<studio_start>`, `<studio_status>`, or `<continue_work>`.
    pub has_studio_spawn_tag: bool,
    /// Whether the reply emitted `<studio_finish>`.
    pub has_studio_finish_tag: bool,
    /// Whether the reply emitted `<studio_steer>`.
    pub has_studio_steer_tag: bool,
    /// Whether any sandbox XML tag (`<sandbox_write>`, `<sandbox_exec>`, etc.) executed.
    pub had_sandbox_actions: bool,
    /// Whether any myelinated `<run_skill>` executed.
    pub ran_skills: bool,
    /// Whether `<rebuild_app>` or `<deploy_ios>` was dispatched.
    pub dispatched_deploy_or_rebuild: bool,
    /// Whether the underlying CLI cortex invoked any native tool during this turn.
    pub cortex_ran_tools: bool,
    /// Whether a deferred/agency trigger (`<follow_pull>`, `<ping_later>`, `<schedule_checkin>`, `<intend>`, `<bluesky_scroll>`) fired.
    pub had_deferred_trigger: bool,
}

impl TurnExecutionEvidence {
    /// Compact machine-readable summary for the local subcortex commitment classifier.
    pub fn prompt_summary(&self) -> String {
        let mut parts = Vec::with_capacity(6);
        if self.active_studio_running {
            parts.push("studio_already_running=true");
        }
        if self.has_studio_spawn_tag {
            parts.push("emitted_studio_delegate=true");
        }
        if self.has_studio_finish_tag {
            parts.push("emitted_studio_finish=true");
        }
        if self.had_sandbox_actions {
            parts.push("ran_sandbox_tags=true");
        }
        if self.cortex_ran_tools {
            parts.push("ran_cli_tools=true");
        }
        if self.ran_skills {
            parts.push("ran_skills=true");
        }
        if self.dispatched_deploy_or_rebuild {
            parts.push("dispatched_deploy_or_rebuild=true");
        }
        if self.had_deferred_trigger {
            parts.push("had_deferred_trigger=true");
        }
        if parts.is_empty() {
            "no_tools_or_studio_triggers_ran".to_string()
        } else {
            parts.join(", ")
        }
    }
}

/// Find the byte offset of a live XML opening tag `open_prefix` (e.g. `"<studio_delegate"`),
/// skipping occurrences quoted inside fenced code blocks (`` ``` ``) or inline backticks (`` ` ``).
/// Ensures a valid tag-name boundary immediately follows `open_prefix` unless it already ends with `>`.
pub fn find_live_xml_tag(s: &str, open_prefix: &str) -> Option<usize> {
    if open_prefix.is_empty() || s.len() < open_prefix.len() {
        return None;
    }
    let bytes = s.as_bytes();
    let prefix_ends_gt = open_prefix.ends_with('>');
    let mut i = 0usize;
    let mut in_fence = false;
    let mut in_inline_code = false;

    while i < bytes.len() {
        if bytes[i..].starts_with(b"```") {
            in_fence = !in_fence;
            i += 3;
            continue;
        }
        if !in_fence && bytes[i] == b'`' {
            in_inline_code = !in_inline_code;
            i += 1;
            continue;
        }
        if !in_fence && !in_inline_code && s.is_char_boundary(i) && s[i..].starts_with(open_prefix)
        {
            let after = i + open_prefix.len();
            let boundary_ok = prefix_ends_gt
                || after >= bytes.len()
                || matches!(bytes[after] as char, ' ' | '\t' | '\n' | '\r' | '>' | '/');
            if boundary_ok {
                return Some(i);
            }
        }
        let ch_len = s[i..].chars().next().map(|c| c.len_utf8()).unwrap_or(1);
        i += ch_len;
    }
    None
}

#[cfg(test)]
mod tests;
