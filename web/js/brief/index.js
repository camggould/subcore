// Native ES module for Subcore's hub-wide Morning Brief (overnight work & decisions).
import {
  DECISION_KIND_LABELS, NOTE_KIND_LABELS, buildBriefSignature, escBriefHtml,
  formatBriefBadge, formatBriefSummaryLine, formatBriefTime, safeExternalUrl, sliceSection,
} from "./meta.js";

const POLL_MS = 30000;
const state = {
  brief: null, sig: "", open: false, windowHours: null, busyIds: new Set(), acking: false,
  expanded: { decisions: false, shipped: false, notes: false }, feedback: null,
};
let mounted = false;

const apiUrl = (p) => (typeof globalThis.resolveHubAssetUrl === "function" ? globalThis.resolveHubAssetUrl(p) : p);
const apiJson = async (path, opts = {}) => {
  const res = await fetch(apiUrl(path), { cache: "no-store", ...opts });
  const data = await res.json().catch(() => ({}));
  return { ok: res.ok && data.ok !== false, data };
};

function setFeedback(text, isError = false) {
  state.feedback = text ? { text, isError } : null;
  const el = document.getElementById("briefFeedbackBanner");
  if (!el) return;
  el.textContent = text || "";
  el.className = !text ? "hidden" : (isError ? "brief-feedback is-error" : "brief-feedback is-ok");
}

function renderRailEntry() {
  const btn = document.getElementById("btnInboxBrief");
  const badge = document.getElementById("inboxBriefBadge");
  const banner = document.getElementById("inboxBriefBanner");
  const unread = Number(state.brief?.unread_count || 0);
  const badgeText = formatBriefBadge(unread);
  btn?.classList.toggle("has-unread", unread > 0);
  if (badge) { badge.textContent = badgeText; badge.classList.toggle("hidden", !badgeText); }
  if (!banner) return;
  if (!state.brief || unread <= 0) { banner.classList.add("hidden"); banner.innerHTML = ""; return; }
  banner.classList.remove("hidden");
  banner.innerHTML = `<button type="button" data-brief-open="1" class="brief-rail-banner">
    <span class="brief-rail-icon" aria-hidden="true"><svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M12 2v4"/><path d="m4.93 10.93 2.83 2.83"/><path d="M2 18h20"/><path d="m19.07 10.93-2.83 2.83"/><path d="M16 18a4 4 0 0 0-8 0"/></svg></span>
    <span class="brief-rail-text"><strong>Morning brief</strong><span>${escBriefHtml(formatBriefSummaryLine(state.brief.counts))}</span></span>
    <span class="brief-rail-chev" aria-hidden="true">›</span>
  </button>`;
}

function renderDecisionRow(item) {
  const id = escBriefHtml(item.id);
  const dis = state.busyIds.has(item.id) || state.busyIds.has(item.permission_id) ? " disabled" : "";
  const safePr = safeExternalUrl(item.pr_url);
  const agent = item.agent_name ? `<span class="brief-agent">${escBriefHtml(item.agent_name)}</span>` : "";
  let actions = "";
  if (item.kind === "permission" && item.permission_id) {
    const pid = escBriefHtml(item.permission_id);
    actions = `<button type="button" data-brief-perm="${pid}" data-brief-perm-action="allow_once" class="brief-btn brief-btn-allow"${dis}>Allow once</button>
      <button type="button" data-brief-perm="${pid}" data-brief-perm-action="always_allow" class="brief-btn"${dis}>Always</button>
      <button type="button" data-brief-perm="${pid}" data-brief-perm-action="reject" class="brief-btn brief-btn-reject"${dis}>Reject</button>`;
  } else {
    const btns = [];
    if (safePr) btns.push(`<a href="${escBriefHtml(safePr)}" target="_blank" rel="noopener noreferrer" class="brief-btn brief-btn-accent">${escBriefHtml(item.pr_label || "Open PR")}</a>`);
    if (item.task_id && item.task_status !== "done") btns.push(`<button type="button" data-brief-done-task="${escBriefHtml(item.task_id)}" data-brief-item-id="${id}" class="brief-btn brief-btn-allow"${dis}>Mark done</button>`);
    if (item.kind === "checkpoint" && item.agent_id) btns.push(`<button type="button" data-brief-dm="${escBriefHtml(item.agent_id)}" class="brief-btn">Reply</button>`);
    else if (item.kind === "stale_task" && item.room_id) btns.push(`<button type="button" data-brief-room="${escBriefHtml(item.room_id)}" class="brief-btn">Open room</button>`);
    btns.push(`<button type="button" data-brief-dismiss="${id}" class="brief-btn brief-btn-ghost" title="Dismiss" aria-label="Dismiss"${dis}>✕</button>`);
    actions = btns.join("");
  }
  return `<article class="brief-row brief-row-decision">
    <div class="brief-row-top"><div class="brief-meta">${agent}<span class="brief-pill is-${escBriefHtml(item.kind)}">${escBriefHtml(DECISION_KIND_LABELS[item.kind] || "Action")}</span></div><span class="brief-time">${escBriefHtml(formatBriefTime(item.timestamp))}</span></div>
    <div class="brief-title">${escBriefHtml(item.title)}</div>
    ${item.summary ? `<p class="brief-body">${escBriefHtml(item.summary)}</p>` : ""}
    <div class="brief-actions">${actions}</div>
  </article>`;
}

function renderShippedRow(item) {
  const id = escBriefHtml(item.id);
  const dis = state.busyIds.has(item.id) ? " disabled" : "";
  const safePr = safeExternalUrl(item.pr_url);
  const agent = item.agent_name ? `<span class="brief-agent">${escBriefHtml(item.agent_name)}</span>` : "";
  return `<article class="brief-row">
    <div class="brief-row-top"><div class="brief-meta">${agent}<span class="brief-pill is-shipped">${item.kind === "task" ? "Done" : "Built"}</span></div>
      <div class="brief-row-right"><span class="brief-time">${escBriefHtml(formatBriefTime(item.timestamp))}</span><button type="button" data-brief-dismiss="${id}" class="brief-x-btn" title="Dismiss" aria-label="Dismiss"${dis}>✕</button></div></div>
    <div class="brief-title">${escBriefHtml(item.title)}</div>
    ${item.summary ? `<p class="brief-body">${escBriefHtml(item.summary)}</p>` : ""}
    ${safePr ? `<div class="brief-actions"><a href="${escBriefHtml(safePr)}" target="_blank" rel="noopener noreferrer" class="brief-btn">${escBriefHtml(item.pr_label || "Open PR")}</a></div>` : ""}
  </article>`;
}

function renderNoteRow(item) {
  const id = escBriefHtml(item.id);
  const dis = state.busyIds.has(item.id) ? " disabled" : "";
  const safeLink = safeExternalUrl(item.url);
  return `<article class="brief-row">
    <div class="brief-row-top"><div class="brief-meta"><span class="brief-agent">${escBriefHtml(item.agent_name)}</span><span class="brief-pill is-note">${escBriefHtml(NOTE_KIND_LABELS[item.kind] || "Note")}</span></div>
      <div class="brief-row-right"><span class="brief-time">${escBriefHtml(formatBriefTime(item.timestamp))}</span><button type="button" data-brief-dismiss="${id}" class="brief-x-btn" title="Dismiss" aria-label="Dismiss"${dis}>✕</button></div></div>
    ${item.kind === "discovery" ? `<div class="brief-title">${escBriefHtml(item.title)}</div>` : ""}
    <p class="brief-body">${escBriefHtml(item.body)}</p>
    <div class="brief-actions"><button type="button" data-brief-dm="${escBriefHtml(item.agent_id)}" class="brief-btn">Reply</button>${safeLink ? `<a href="${escBriefHtml(safeLink)}" target="_blank" rel="noopener noreferrer" class="brief-btn brief-btn-ghost">Open</a>` : ""}</div>
  </article>`;
}

function renderSection(key, heading, items, rowRenderer) {
  if (!items?.length) return "";
  const { visible, hiddenCount } = sliceSection(items, state.expanded[key]);
  const moreBtn = hiddenCount > 0 || (state.expanded[key] && items.length > 5)
    ? `<button type="button" data-brief-toggle-more="${key}" class="brief-more-btn">${state.expanded[key] ? "Show fewer" : `Show ${hiddenCount} more`}</button>` : "";
  return `<section class="brief-section"><div class="brief-section-head"><h4 class="brief-section-title">${escBriefHtml(heading)}</h4><span class="brief-count">${items.length}</span></div><div class="brief-list">${visible.map(rowRenderer).join("")}</div>${moreBtn}</section>`;
}

function ensureModalHost() {
  let host = document.getElementById("morningBriefModal");
  if (!host) {
    host = document.createElement("div");
    host.id = "morningBriefModal";
    host.className = "brief-backdrop hidden";
    host.setAttribute("role", "dialog");
    host.setAttribute("aria-modal", "true");
    host.setAttribute("aria-label", "Morning Brief");
    document.body.appendChild(host);
  }
  return host;
}

function renderModal() {
  const host = ensureModalHost();
  if (!state.open) { host.classList.add("hidden"); return; }
  host.classList.remove("hidden");
  const brief = state.brief;
  const counts = brief?.counts || {};
  const unread = Number(brief?.unread_count || 0);
  const activeWin = state.windowHours ? String(state.windowHours) : "";
  const fbCls = state.feedback ? (state.feedback.isError ? "brief-feedback is-error" : "brief-feedback is-ok") : "hidden";
  const liveStrip = brief?.live_work?.length
    ? `<div class="brief-live-strip">${brief.live_work.map((w) => `<div class="brief-live-row"><strong>${escBriefHtml(w.agent_name)}</strong><span>${escBriefHtml(w.title)}${w.phase ? ` · ${escBriefHtml(w.phase)}` : ""}${w.step > 0 && w.max_steps > 0 ? ` (${w.step}/${w.max_steps})` : ""}</span></div>`).join("")}</div>` : "";
  const bodyHtml = !brief
    ? `<div class="brief-empty">Loading brief…</div>`
    : (counts.total || 0) === 0 && !brief.live_work?.length
      ? `<div class="brief-empty"><strong>All caught up</strong><span>${activeWin ? "Nothing recorded in this window." : "No new overnight items. Switch to 24h to look back."}</span></div>`
      : `${liveStrip}${renderSection("decisions", "Needs your call", brief.decisions, renderDecisionRow)}${renderSection("shipped", "Shipped", brief.shipped, renderShippedRow)}${renderSection("notes", "Held & discovered", brief.notes, renderNoteRow)}`;
  host.innerHTML = `<div class="brief-dialog">
    <header class="brief-head">
      <div class="brief-head-copy"><h3 class="brief-head-title">Morning Brief</h3><span class="brief-head-sub">${escBriefHtml(brief ? formatBriefSummaryLine(counts) : "Loading…")}</span></div>
      <div class="brief-head-controls">
        <div class="brief-win-group" role="group" aria-label="Time range">${[["", "Since last"], ["24", "24h"], ["72", "72h"]].map(([v, l]) => `<button type="button" data-brief-window="${v}" class="brief-win-btn${activeWin === v ? " is-active" : ""}">${l}</button>`).join("")}</div>
        <button type="button" data-brief-ack="1" class="brief-btn brief-btn-accent"${unread === 0 || state.acking ? " disabled" : ""}>${state.acking ? "Saving…" : "Catch up"}</button>
        <button type="button" data-brief-close="1" class="brief-x-btn brief-close-btn" aria-label="Close">✕</button>
      </div>
    </header>
    <div id="briefFeedbackBanner" class="${fbCls}">${state.feedback ? escBriefHtml(state.feedback.text) : ""}</div>
    <div class="brief-scroll">${bodyHtml}</div>
  </div>`;
}

async function fetchBrief({ forceRender = false } = {}) {
  const qs = state.windowHours ? `?hours=${encodeURIComponent(state.windowHours)}` : "";
  const { ok, data } = await apiJson(`/api/brief${qs}`).catch(() => ({ ok: false, data: {} }));
  if (!ok || !data.brief) return;
  const sig = buildBriefSignature(data.brief);
  state.brief = data.brief;
  if (sig !== state.sig || forceRender) { state.sig = sig; renderRailEntry(); if (state.open) renderModal(); }
}

const openBrief = async () => { state.open = true; state.feedback = null; renderModal(); await fetchBrief({ forceRender: true }); };
const closeBrief = () => { if (!state.open) return; state.open = false; renderModal(); };

async function runItemAction(busyKey, fn) {
  if (!busyKey || state.busyIds.has(busyKey)) return;
  state.busyIds.add(busyKey);
  renderModal();
  try { await fn(); } finally { state.busyIds.delete(busyKey); renderRailEntry(); renderModal(); }
}

async function handleAck() {
  if (state.acking) return;
  state.acking = true; renderModal();
  try {
    const { ok, data } = await apiJson("/api/brief/ack", { method: "POST" });
    if (ok && data.brief) { state.windowHours = null; state.brief = data.brief; state.sig = buildBriefSignature(data.brief); setFeedback("Marked caught up."); }
    else setFeedback(data.error || "Could not update brief.", true);
  } catch { setFeedback("Network error.", true); }
  finally { state.acking = false; renderRailEntry(); renderModal(); }
}

function mountMorningBrief() {
  if (mounted) return;
  mounted = true;
  document.getElementById("btnInboxBrief")?.addEventListener("click", () => (state.open ? closeBrief() : openBrief()));
  document.addEventListener("click", (e) => {
    if (e.target.closest("[data-brief-open]")) return openBrief();
    if (e.target.id === "morningBriefModal" || e.target.closest("[data-brief-close]")) return closeBrief();
    if (e.target.closest("[data-brief-ack]")) return handleAck();
    const winBtn = e.target.closest("[data-brief-window]");
    if (winBtn) { state.windowHours = winBtn.dataset.briefWindow ? Number(winBtn.dataset.briefWindow) : null; return fetchBrief({ forceRender: true }); }
    const moreBtn = e.target.closest("[data-brief-toggle-more]");
    if (moreBtn) { state.expanded[moreBtn.dataset.briefToggleMore] = !state.expanded[moreBtn.dataset.briefToggleMore]; return renderModal(); }
    const permBtn = e.target.closest("[data-brief-perm]");
    if (permBtn) {
      const { briefPerm: pid, briefPermAction: resolution } = permBtn.dataset;
      return runItemAction(pid, async () => {
        const { ok, data } = await apiJson(`/api/permissions/requests/${encodeURIComponent(pid)}/resolve`, { method: "POST", headers: { "Content-Type": "application/json" }, body: JSON.stringify({ resolution }) });
        if (ok) { setFeedback(resolution === "always_allow" ? "Saved always-allow rule." : resolution === "allow_once" ? "Allowed once." : "Rejected."); document.dispatchEvent(new CustomEvent("subcore:permissions-changed")); await fetchBrief({ forceRender: true }); }
        else setFeedback(data.error || "Could not resolve request.", true);
      });
    }
    const doneBtn = e.target.closest("[data-brief-done-task]");
    if (doneBtn) {
      const { briefDoneTask: tid, briefItemId: key } = doneBtn.dataset;
      return runItemAction(key || `task:${tid}`, async () => {
        const { ok, data } = await apiJson(`/api/backchannel/tasks/${encodeURIComponent(tid)}`, { method: "POST", headers: { "Content-Type": "application/json" }, body: JSON.stringify({ status: "done" }) });
        if (ok) { setFeedback("Marked task done."); await fetchBrief({ forceRender: true }); }
        else setFeedback(data.error || "Could not update task.", true);
      });
    }
    const dismissBtn = e.target.closest("[data-brief-dismiss]");
    if (dismissBtn) {
      const id = dismissBtn.dataset.briefDismiss;
      return runItemAction(id, async () => {
        const { ok, data } = await apiJson("/api/brief/dismiss", { method: "POST", headers: { "Content-Type": "application/json" }, body: JSON.stringify({ id, hours: state.windowHours }) });
        if (ok && data.brief) { state.brief = data.brief; state.sig = buildBriefSignature(data.brief); }
      });
    }
    const dmBtn = e.target.closest("[data-brief-dm]");
    if (dmBtn) { closeBrief(); document.dispatchEvent(new CustomEvent("subcore:select-dm", { detail: { agentId: dmBtn.dataset.briefDm, focusComposer: true } })); return; }
    const roomBtn = e.target.closest("[data-brief-room]");
    if (roomBtn) { closeBrief(); document.dispatchEvent(new CustomEvent("subcore:select-room", { detail: { roomId: roomBtn.dataset.briefRoom } })); }
  });
  window.addEventListener("keydown", (e) => {
    if (e.key === "Escape" && state.open) return closeBrief();
    if ((e.metaKey || e.ctrlKey) && e.shiftKey && e.key.toLowerCase() === "b") { e.preventDefault(); state.open ? closeBrief() : openBrief(); }
  });
  document.addEventListener("subcore:permissions-changed", () => fetchBrief({ forceRender: state.open }));
  document.addEventListener("subcore:brief-refresh", () => fetchBrief({ forceRender: state.open }));
  document.addEventListener("visibilitychange", () => { if (!document.hidden) fetchBrief(); });
  fetchBrief();
  setInterval(() => { if (!document.hidden) fetchBrief(); }, POLL_MS);
}

if (document.readyState === "loading") document.addEventListener("DOMContentLoaded", mountMorningBrief, { once: true });
else mountMorningBrief();
