// Pure helpers for Preferences -> Permissions and live approval prompts.
export const SCOPE_LABELS = Object.freeze({ sandbox: "Sandbox", tool: "Tool", network: "Network", path: "Path" });
export const SCOPE_OPTIONS = Object.freeze([["sandbox", "Sandbox"], ["tool", "Tool"], ["network", "Network"], ["path", "Path"]]);
export const DECISION_OPTIONS = Object.freeze([["allow", "Allow"], ["ask", "Ask"], ["deny", "Deny"]]);
export const STATUS_LABELS = Object.freeze({
  pending: "Pending",
  approved_once: "Allowed once",
  always_allowed: "Always allowed",
  rejected: "Rejected",
});

export function escapePermHtml(value) {
  return String(value ?? "").replace(/[&<>"']/g, (ch) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" }[ch]));
}

export function formatAgentLabel(req, fallbackAgents = []) {
  const direct = String(req?.agent_name || "").trim();
  if (direct) return direct;
  const id = String(req?.agent_id || "").trim();
  const match = id && Array.isArray(fallbackAgents) ? fallbackAgents.find((a) => a && a.id === id && a.name) : null;
  return match ? String(match.name) : (id || "Agent");
}

export function buildPendingSignature(pendingList) {
  if (!Array.isArray(pendingList) || !pendingList.length) return "";
  return pendingList.map((r) => `${r.id}:${r.agent_id || ""}:${r.agent_name || ""}:${r.reason || ""}`).join("|");
}

export function formatPendingBadge(count) {
  const n = Number(count) || 0;
  return n <= 0 ? "" : (n > 99 ? "99+" : String(n));
}

export function validateRuleDraft({ scope, target }) {
  const cleanScope = String(scope || "").trim().toLowerCase();
  const cleanTarget = String(target || "").trim();
  if (!SCOPE_LABELS[cleanScope]) return { ok: false, error: "Choose a valid permission scope." };
  if (!cleanTarget) return { ok: false, error: "Enter a target." };
  if (cleanTarget.length > 240) return { ok: false, error: "Target must be 240 characters or fewer." };
  if (cleanScope === "path" && !cleanTarget.startsWith("/")) return { ok: false, error: "Path rules must be an absolute path." };
  return { ok: true, scope: cleanScope, target: cleanTarget };
}
