// Native ES module for live <request_permission> prompts and Preferences -> Permissions.
import {
  DECISION_OPTIONS, SCOPE_LABELS, SCOPE_OPTIONS, STATUS_LABELS,
  buildPendingSignature, escapePermHtml, formatAgentLabel, formatPendingBadge, validateRuleDraft,
} from "./meta.js";

const POLL_INTERVAL_MS = 10000;
const RECENT_DEFAULT_SLICE = 5;
const state = {
  approvals: [], pending: [], recent: [], pendingSig: "",
  busyIds: new Set(), showAddForm: false, showAllRecent: false, feedback: null,
};
let mounted = false;

const apiUrl = (p) => (typeof globalThis.resolveHubAssetUrl === "function" ? globalThis.resolveHubAssetUrl(p) : p);
const knownAgents = () => (Array.isArray(globalThis.cachedAgentsList) ? globalThis.cachedAgentsList : []);
const isPanelVisible = () => {
  const view = document.getElementById("settingsView");
  const prefPanel = document.querySelector('[data-settings-panel="preferences"]');
  const el = document.getElementById("permissionsSettingsPanel");
  return Boolean(
    view && !view.classList.contains("hidden")
    && prefPanel && !prefPanel.classList.contains("hidden")
    && el && !el.classList.contains("hidden")
  );
};

async function apiJson(path, opts = {}) {
  const res = await fetch(apiUrl(path), { cache: "no-store", ...opts });
  const data = await res.json().catch(() => ({}));
  return { ok: res.ok && data.ok !== false, data };
}

function setFeedback(text, isError = false) {
  state.feedback = text ? { text, isError } : null;
  const el = document.getElementById("permFeedbackBanner");
  if (!el) return;
  el.textContent = text || "";
  el.className = !text ? "hidden" : (isError ? "perm-feedback is-error" : "perm-feedback is-ok");
}

function syncBadgeOn(el, label) {
  if (!el) return;
  let badge = el.querySelector("[data-perm-nav-badge]");
  if (!label) { badge?.remove(); return; }
  if (!badge) {
    badge = document.createElement("span");
    badge.dataset.permNavBadge = "1";
    badge.className = "perm-nav-badge";
    el.appendChild(badge);
  }
  badge.textContent = label;
}

function updateNavBadge() {
  const label = formatPendingBadge(state.pending.length);
  syncBadgeOn(document.querySelector('[data-settings-section="permissions"]'), label);
  syncBadgeOn(document.querySelector('[data-settings-tab="preferences"]'), label);
  syncBadgeOn(document.getElementById("railSettingsBtn"), label);
}

function renderActionButtons(reqId) {
  const id = escapePermHtml(reqId);
  const dis = state.busyIds.has(reqId) ? " disabled" : "";
  return `<div class="perm-actions">
    <button type="button" data-perm-resolve="${id}" data-perm-action="allow_once" class="perm-btn perm-btn-allow"${dis}>Allow once</button>
    <button type="button" data-perm-resolve="${id}" data-perm-action="always_allow" class="perm-btn perm-btn-always"${dis}>Always allow</button>
    <button type="button" data-perm-resolve="${id}" data-perm-action="reject" class="perm-btn perm-btn-reject"${dis}>Reject</button>
  </div>`;
}

function renderRequestMeta(req) {
  const scope = SCOPE_LABELS[req.scope] || req.scope || "Tool";
  const agent = formatAgentLabel(req, knownAgents());
  return `<div class="perm-req-meta">
      <span class="perm-agent-name">${escapePermHtml(agent)}</span>
      <span class="perm-scope-pill">${escapePermHtml(scope)}</span>
    </div>
    <div class="perm-target" title="${escapePermHtml(req.target)}">${escapePermHtml(req.target)}</div>
    ${req.reason ? `<p class="perm-reason">${escapePermHtml(req.reason)}</p>` : ""}`;
}

function ensureFloatingHost() {
  let host = document.getElementById("livePermissionPromptHost");
  if (!host) {
    host = document.createElement("div");
    host.id = "livePermissionPromptHost";
    host.className = "perm-toast-host hidden";
    host.setAttribute("role", "region");
    host.setAttribute("aria-label", "Pending permission requests");
    document.body.appendChild(host);
  }
  return host;
}

function renderLivePrompt() {
  updateNavBadge();
  const host = ensureFloatingHost();
  if (!state.pending.length) { host.classList.add("hidden"); host.innerHTML = ""; return; }
  const visible = state.pending.slice(0, 2);
  const overflow = state.pending.length - visible.length;
  host.classList.remove("hidden");
  host.innerHTML = `${visible.map((req) => `<div class="perm-toast-card" data-perm-card="${escapePermHtml(req.id)}">${renderRequestMeta(req)}${renderActionButtons(req.id)}</div>`).join("")}${overflow > 0 ? `<button type="button" data-perm-open-tab="1" class="perm-overflow-btn">+${overflow} more waiting in Permissions</button>` : ""}`;
}

function renderPermissionsPanel() {
  const panel = document.getElementById("permissionsSettingsPanel");
  if (!panel) return;
  const pendingHtml = state.pending.length
    ? `<div class="perm-list">${state.pending.map((req) => `<div class="perm-row perm-row-pending"><div class="perm-row-body">${renderRequestMeta(req)}</div>${renderActionButtons(req.id)}</div>`).join("")}</div>`
    : `<div class="perm-empty">No pending approval requests.</div>`;
  const addFormHtml = state.showAddForm
    ? `<form id="permAddRuleForm" class="perm-add-form">
        <select id="permRuleScope" class="perm-select" aria-label="Scope">${SCOPE_OPTIONS.map(([v, l]) => `<option value="${v}">${l}</option>`).join("")}</select>
        <input id="permRuleTarget" type="text" placeholder="Target (e.g. crates.io, deploy_ios, /opt/sdk)" class="perm-input" />
        <select id="permRuleDecision" class="perm-select" aria-label="Decision">${DECISION_OPTIONS.map(([v, l]) => `<option value="${v}">${l}</option>`).join("")}</select>
        <button type="submit" class="perm-btn perm-btn-always">Save</button>
      </form>` : "";
  const rulesHtml = state.approvals.length
    ? `<div class="perm-list">${state.approvals.map((rule) => `<div class="perm-row">
        <div class="perm-rule-lead"><span class="perm-scope-pill">${escapePermHtml(SCOPE_LABELS[rule.scope] || rule.scope)}</span><span class="perm-rule-target" title="${escapePermHtml(rule.target)}">${escapePermHtml(rule.target)}</span></div>
        <div class="perm-rule-controls">
          <select data-perm-rule-decision="${escapePermHtml(rule.id)}" class="perm-select" aria-label="Decision for ${escapePermHtml(rule.target)}">${DECISION_OPTIONS.map(([v, l]) => `<option value="${v}"${rule.decision === v ? " selected" : ""}>${l}</option>`).join("")}</select>
          <button type="button" data-perm-rule-revoke="${escapePermHtml(rule.id)}" class="perm-btn perm-btn-ghost">Revoke</button>
        </div>
      </div>`).join("")}</div>`
    : `<div class="perm-empty">No saved rules yet.</div>`;
  const visibleRecent = state.showAllRecent ? state.recent : state.recent.slice(0, RECENT_DEFAULT_SLICE);
  const recentHtml = visibleRecent.length
    ? `<div class="perm-list">${visibleRecent.map((item) => `<div class="perm-row">
        <div class="perm-rule-lead"><span class="perm-agent-name">${escapePermHtml(formatAgentLabel(item, knownAgents()))}</span><span class="perm-scope-pill">${escapePermHtml(SCOPE_LABELS[item.scope] || item.scope)}</span><span class="perm-rule-target" title="${escapePermHtml(item.target)}">${escapePermHtml(item.target)}</span></div>
        <span class="perm-status-pill is-${escapePermHtml(item.status)}">${escapePermHtml(STATUS_LABELS[item.status] || item.status)}</span>
      </div>`).join("")}</div>${state.recent.length > RECENT_DEFAULT_SLICE ? `<button type="button" data-perm-toggle-recent="1" class="perm-link-btn">${state.showAllRecent ? "Show fewer" : `Load more (${state.recent.length - RECENT_DEFAULT_SLICE})`}</button>` : ""}`
    : `<div class="perm-empty">No recent decisions.</div>`;
  const fbCls = state.feedback ? (state.feedback.isError ? "perm-feedback is-error" : "perm-feedback is-ok") : "hidden";

  panel.innerHTML = `<div class="perm-stack">
    <div id="permFeedbackBanner" class="${fbCls}">${state.feedback ? escapePermHtml(state.feedback.text) : ""}</div>
    <section class="perm-card"><div class="perm-card-head"><h3 class="perm-card-title">Pending Requests</h3>${state.pending.length ? `<span class="perm-count-pill">${state.pending.length}</span>` : ""}</div>${pendingHtml}</section>
    <section class="perm-card"><div class="perm-card-head"><h3 class="perm-card-title">Saved Rules</h3><button type="button" data-perm-toggle-add="1" class="perm-btn perm-btn-ghost">${state.showAddForm ? "Cancel" : "+ Add rule"}</button></div>${addFormHtml}${rulesHtml}</section>
    <section class="perm-card"><div class="perm-card-head"><h3 class="perm-card-title">Recent Decisions</h3></div>${recentHtml}</section>
  </div>`;
}

async function resolveRequest(reqId, resolution) {
  if (!reqId || state.busyIds.has(reqId)) return;
  state.busyIds.add(reqId);
  renderLivePrompt();
  if (isPanelVisible()) renderPermissionsPanel();
  try {
    const { ok, data } = await apiJson(`/api/permissions/requests/${encodeURIComponent(reqId)}/resolve`, {
      method: "POST", headers: { "Content-Type": "application/json" }, body: JSON.stringify({ resolution }),
    });
    if (ok) {
      state.pending = Array.isArray(data.pending) ? data.pending : state.pending.filter((r) => r.id !== reqId);
      state.recent = Array.isArray(data.recent) ? data.recent : state.recent;
      if (Array.isArray(data.approvals)) state.approvals = data.approvals;
      state.pendingSig = buildPendingSignature(state.pending);
      setFeedback(resolution === "always_allow" ? "Saved always-allow rule." : resolution === "allow_once" ? "Allowed once." : "Request rejected.");
      document.dispatchEvent(new CustomEvent("subcore:brief-refresh"));
    } else setFeedback(data.error || "Could not resolve request.", true);
  } catch { setFeedback("Network error resolving request.", true); }
  finally {
    state.busyIds.delete(reqId);
    renderLivePrompt();
    if (isPanelVisible()) renderPermissionsPanel();
  }
}

async function saveRule(payload, successMsg, closeForm = false) {
  const { ok, data } = await apiJson("/api/permissions/approvals", {
    method: "POST", headers: { "Content-Type": "application/json" }, body: JSON.stringify(payload),
  }).catch(() => ({ ok: false, data: { error: "Network error saving rule." } }));
  if (ok) {
    state.approvals = Array.isArray(data.approvals) ? data.approvals : state.approvals;
    if (closeForm) state.showAddForm = false;
    state.feedback = { text: successMsg, isError: false };
    if (closeForm) renderPermissionsPanel(); else setFeedback(successMsg);
  } else setFeedback(data.error || "Could not save rule.", true);
}

async function handleRuleAddSubmit(form) {
  const check = validateRuleDraft({ scope: form.querySelector("#permRuleScope")?.value, target: form.querySelector("#permRuleTarget")?.value });
  if (!check.ok) { setFeedback(check.error, true); return; }
  await saveRule({ scope: check.scope, target: check.target, decision: form.querySelector("#permRuleDecision")?.value || "allow" }, "Rule saved.", true);
}

async function handleRuleDecisionChange(ruleId, decision) {
  const rule = state.approvals.find((a) => a.id === ruleId);
  if (rule) await saveRule({ id: rule.id, scope: rule.scope, target: rule.target, decision, note: rule.note || null }, "Rule updated.");
}

async function handleRuleRevoke(ruleId) {
  const { ok, data } = await apiJson(`/api/permissions/approvals/${encodeURIComponent(ruleId)}`, { method: "DELETE" })
    .catch(() => ({ ok: false, data: { error: "Network error revoking rule." } }));
  if (ok) {
    state.approvals = Array.isArray(data.approvals) ? data.approvals : state.approvals;
    state.feedback = { text: "Rule revoked.", isError: false };
    renderPermissionsPanel();
  } else setFeedback(data.error || "Could not revoke rule.", true);
}

export async function refreshPendingPermissionRequests() {
  if (document.hidden && !isPanelVisible()) return;
  try {
    const { ok, data } = await apiJson("/api/permissions/requests");
    if (!ok) return;
    const nextPending = Array.isArray(data.pending) ? data.pending : [];
    const nextRecent = Array.isArray(data.recent) ? data.recent : state.recent;
    const nextSig = buildPendingSignature(nextPending);
    const changed = nextSig !== state.pendingSig || nextRecent.length !== state.recent.length;
    state.pending = nextPending;
    state.recent = nextRecent;
    state.pendingSig = nextSig;
    if (changed) { renderLivePrompt(); if (isPanelVisible()) renderPermissionsPanel(); }
    else updateNavBadge();
  } catch {}
}

export async function loadPermissionsSettings() {
  state.feedback = null;
  try {
    const { ok, data } = await apiJson("/api/permissions");
    if (ok) {
      state.approvals = Array.isArray(data.approvals) ? data.approvals : [];
      state.pending = Array.isArray(data.pending_requests) ? data.pending_requests : [];
      state.recent = Array.isArray(data.recent_requests) ? data.recent_requests : [];
      state.pendingSig = buildPendingSignature(state.pending);
    } else state.feedback = { text: data.error || "Failed to load permissions.", isError: true };
  } catch { state.feedback = { text: "Failed to load permissions.", isError: true }; }
  renderLivePrompt();
  renderPermissionsPanel();
}

function handleActionClick(e) {
  const resolveBtn = e.target.closest("[data-perm-resolve]");
  if (resolveBtn) { resolveRequest(resolveBtn.dataset.permResolve, resolveBtn.dataset.permAction); return; }
  if (e.target.closest("[data-perm-open-tab]")) {
    document.dispatchEvent(new CustomEvent("subcore:open-settings", { detail: { tab: "permissions" } }));
    return;
  }
  if (e.target.closest("[data-perm-toggle-add]")) { state.showAddForm = !state.showAddForm; renderPermissionsPanel(); return; }
  if (e.target.closest("[data-perm-toggle-recent]")) { state.showAllRecent = !state.showAllRecent; renderPermissionsPanel(); return; }
  const revokeBtn = e.target.closest("[data-perm-rule-revoke]");
  if (revokeBtn) handleRuleRevoke(revokeBtn.dataset.permRuleRevoke);
}

export function mountPermissions() {
  if (mounted) return;
  mounted = true;
  ensureFloatingHost().addEventListener("click", handleActionClick);
  const panel = document.getElementById("permissionsSettingsPanel");
  panel?.addEventListener("click", handleActionClick);
  panel?.addEventListener("submit", (e) => { if (e.target?.id === "permAddRuleForm") { e.preventDefault(); handleRuleAddSubmit(e.target); } });
  panel?.addEventListener("change", (e) => { const s = e.target.closest("[data-perm-rule-decision]"); if (s) handleRuleDecisionChange(s.dataset.permRuleDecision, s.value); });
  document.addEventListener("subcore:permissions-changed", () => (isPanelVisible() ? loadPermissionsSettings() : refreshPendingPermissionRequests()));
  window.addEventListener("focus", refreshPendingPermissionRequests);
  setInterval(refreshPendingPermissionRequests, POLL_INTERVAL_MS);
  refreshPendingPermissionRequests();
}

if (document.readyState === "loading") document.addEventListener("DOMContentLoaded", mountPermissions, { once: true });
else mountPermissions();
