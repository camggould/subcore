// Pure formatting and view-model helpers for Subcore's Morning Brief.

export const BRIEF_DEFAULT_SLICE = 5;
export const DECISION_KIND_LABELS = Object.freeze({
  permission: "Approval", pr_review: "PR Review", checkpoint: "Checkpoint", stale_task: "Needs nudge",
});
export const NOTE_KIND_LABELS = Object.freeze({
  held_for_morning: "Held", rem_bridge: "Connection", discovery: "Discovery",
});

export const escBriefHtml = (raw) =>
  String(raw ?? "").replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;").replace(/"/g, "&quot;");

export function safeExternalUrl(raw) {
  const s = String(raw ?? "").trim();
  if (!s) return null;
  try {
    const parsed = new URL(s);
    return parsed.protocol === "http:" || parsed.protocol === "https:" ? parsed.href : null;
  } catch { return null; }
}

export function formatBriefBadge(count) {
  const n = Math.max(0, Number(count || 0));
  return !n ? "" : n > 99 ? "99+" : String(n);
}

export function formatBriefSummaryLine(counts = {}) {
  const parts = [];
  const d = Number(counts.decisions || 0), s = Number(counts.shipped || 0), n = Number(counts.notes || 0), l = Number(counts.live || 0);
  if (d > 0) parts.push(`${d} ${d === 1 ? "decision" : "decisions"}`);
  if (s > 0) parts.push(`${s} shipped`);
  if (n > 0) parts.push(`${n} ${n === 1 ? "note" : "notes"}`);
  if (!parts.length && l > 0) parts.push(`${l} working`);
  return parts.length ? parts.join(" · ") : "All caught up";
}

export function formatBriefTime(iso, nowMs = Date.now()) {
  if (!iso) return "";
  const ts = new Date(iso).getTime();
  if (!Number.isFinite(ts)) return "";
  const diffSec = Math.max(0, Math.floor((nowMs - ts) / 1000));
  if (diffSec < 60) return "now";
  if (diffSec < 3600) return `${Math.floor(diffSec / 60)}m`;
  if (diffSec < 86400) return `${Math.floor(diffSec / 3600)}h`;
  return `${Math.floor(diffSec / 86400)}d`;
}

export function sliceSection(items, expanded = false, limit = BRIEF_DEFAULT_SLICE) {
  const list = Array.isArray(items) ? items : [];
  if (expanded || list.length <= limit) return { visible: list, hiddenCount: 0 };
  return { visible: list.slice(0, limit), hiddenCount: list.length - limit };
}

export function buildBriefSignature(brief) {
  if (!brief) return "";
  const c = brief.counts || {};
  const head = [brief.unread_count || 0, c.decisions || 0, c.shipped || 0, c.notes || 0, c.live || 0, brief.last_acked_at || ""];
  const ids = [...(brief.decisions || []), ...(brief.shipped || []), ...(brief.notes || [])].map((x) => x.id);
  return `${head.join("|")}::${ids.join(",")}`;
}
