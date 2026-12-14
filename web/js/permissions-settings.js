// Preferences -> Permissions tab + live Subcore UI permission approval prompt.
const apiUrl = (p) => (typeof window.resolveHubAssetUrl === "function" ? window.resolveHubAssetUrl(p) : p);
const esc = (s) => String(s ?? "").replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" }[c]));
const SCOPE_LABELS = { sandbox: "Sandbox", tool: "Tool", network: "Network", path: "Path" };
const DECISION_OPTS = [["allow", "Allow"], ["ask", "Ask"], ["deny", "Deny"]];
const AUTONOMY_OPTS = [["off", "Off"], ["read_only", "Read only"], ["ask", "Ask"], ["autonomous", "Autonomous"]];
const PR_LABELS = { draft_pr: "Draft PRs", ready_pr: "Ready PRs", local_branch: "Local branch" };
const state = { system: { allow_agent_rebuild: false, auto_deploy_ios_on_rebuild: false }, sandboxes: [], approvals: [], pending: [], connections: [], agents: [], pendingSig: "", feedback: null };
let agentsFetchPending = false;
function agentLabel(req) {
  if (req?.agent_name) return String(req.agent_name);
  const id = String(req?.agent_id || "").trim();
  const list = typeof cachedAgentsList !== "undefined" && Array.isArray(cachedAgentsList) && cachedAgentsList.length ? cachedAgentsList : state.agents;
  const hit = id && list.find((a) => a && a.id === id && a.name);
  if (hit) return hit.name;
  const actId = typeof activeAgentId !== "undefined" ? activeAgentId : "";
  const curName = typeof currentAgentName !== "undefined" ? String(currentAgentName || "").trim() : "";
  if (curName && (!id || id === actId)) return curName;
  return id || "Agent";
}
async function ensureAgentsLoaded() {
  if ((typeof cachedAgentsList !== "undefined" && cachedAgentsList?.length) || state.agents.length || agentsFetchPending) return;
  agentsFetchPending = true;
  try {
    const r = await fetch(apiUrl("/api/agents"), { cache: "no-store" });
    const d = r.ok ? await r.json().catch(() => ({})) : {};
    if (Array.isArray(d.agents) && d.agents.length) {
      state.agents = d.agents;
      renderLivePrompt();
      const panel = document.getElementById("permissionsSettingsPanel");
      if (panel && !panel.classList.contains("hidden")) renderPermissionsPanel();
    }
  } catch {} finally { agentsFetchPending = false; }
}
async function apiJson(path, opts = {}) {
  const r = await fetch(apiUrl(path), opts);
  const data = await r.json().catch(() => ({}));
  return { ok: r.ok && data.ok !== false, data };
}
function setFeedback(text, isError = false) {
  state.feedback = text ? { text, isError } : null;
  const el = document.getElementById("permSettingsFeedback");
  if (!el) return;
  el.textContent = text || "";
  el.className = !text ? "hidden" : isError
    ? "text-[12px] rounded-xl px-3.5 py-2 border border-rose-400/25 bg-rose-500/10 text-rose-200"
    : "text-[12px] rounded-xl px-3.5 py-2 border border-emerald-400/25 bg-emerald-500/10 text-emerald-200";
}
function renderActionButtons(reqId) {
  const id = esc(reqId);
  return `
    <div class="flex flex-wrap items-center gap-1.5 shrink-0">
      <button type="button" data-perm-resolve="${id}" data-perm-action="allow_once"
        class="px-2.5 py-1 rounded-lg text-[11.5px] font-medium bg-emerald-500/15 hover:bg-emerald-500/25 text-emerald-200 border border-emerald-400/25 cursor-pointer transition-colors">Allow once</button>
      <button type="button" data-perm-resolve="${id}" data-perm-action="always_allow"
        class="px-2.5 py-1 rounded-lg text-[11.5px] font-medium bg-white/[0.08] hover:bg-white/[0.14] text-[#f4f4f6] border border-white/[0.12] cursor-pointer transition-colors">Always allow</button>
      <button type="button" data-perm-resolve="${id}" data-perm-action="reject"
        class="px-2.5 py-1 rounded-lg text-[11.5px] font-medium bg-rose-500/10 hover:bg-rose-500/20 text-rose-200 border border-rose-400/20 cursor-pointer transition-colors">Reject</button>
    </div>`;
}
function renderReqBody(req, targetCls, reasonCls) {
  const scope = SCOPE_LABELS[req.scope] || req.scope;
  return `<div class="min-w-0 flex-1">
    <div class="flex items-center gap-1.5 min-w-0">
      <span class="text-[11px] font-medium text-[#d4d7e0] truncate">${esc(agentLabel(req))}</span>
      <span class="text-[10px] uppercase tracking-wide px-1.5 py-0.5 rounded-md bg-amber-400/15 text-amber-200 shrink-0">${esc(scope)}</span>
    </div>
    <div class="${targetCls} text-[#f4f4f6] truncate mt-1">${esc(req.target)}</div>
    ${req.reason ? `<p class="text-[11.5px] text-[#9ea3b2] mt-1 ${reasonCls}">${esc(req.reason)}</p>` : ""}
  </div>`;
}
function renderPendingRow(req) {
  return `<div class="flex flex-col gap-2.5 px-3.5 py-3 rounded-xl bg-[#0d0d13] border border-white/[0.08]">
    ${renderReqBody(req, "text-[13px] font-medium", "leading-snug")}${renderActionButtons(req.id)}
  </div>`;
}
async function resolvePendingRequest(id, resolution) {
  try {
    const { ok, data } = await apiJson(`/api/permissions/requests/${encodeURIComponent(id)}/resolve`, {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ resolution }),
    });
    if (!ok) {
      setFeedback(data.error || "Could not resolve permission request.", true);
      return;
    }
    state.pending = Array.isArray(data.pending) ? data.pending : [];
    if (Array.isArray(data.approvals)) state.approvals = data.approvals;
    const msg = resolution === "always_allow" ? "Saved permanent allow rule." : resolution === "allow_once" ? "Allowed once." : "Permission request rejected.";
    state.feedback = { text: msg, isError: false };
    renderLivePrompt();
    renderPermissionsPanel();
  } catch {
    setFeedback("Network error resolving permission request.", true);
  }
}
function bindResolveButtons(root) {
  root.querySelectorAll("[data-perm-resolve]").forEach((btn) => {
    btn.addEventListener("click", () => { btn.disabled = true; resolvePendingRequest(btn.dataset.permResolve, btn.dataset.permAction); });
  });
}
function updateTabBadge() {
  const tabBtn = document.querySelector('[data-settings-tab="permissions"]');
  if (!tabBtn) return;
  const n = state.pending.length;
  tabBtn.innerHTML = n > 0
    ? `<span class="flex items-center justify-between gap-2"><span>Permissions</span><span class="px-1.5 py-0.5 rounded-full text-[10px] font-semibold bg-amber-400/20 text-amber-200">${n}</span></span>`
    : "Permissions";
}
function renderLivePrompt() {
  state.pendingSig = state.pending.map((r) => `${r.id}:${agentLabel(r)}`).join("|");
  updateTabBadge();
  let host = document.getElementById("livePermissionPrompt");
  if (!state.pending.length) {
    if (host) host.classList.add("hidden");
    return;
  }
  if (!host) {
    host = document.createElement("div");
    host.id = "livePermissionPrompt";
    host.className = "fixed bottom-[104px] left-4 right-4 sm:left-auto sm:right-4 sm:w-[400px] z-40 rounded-2xl bg-[#13131b]/95 backdrop-blur-md border border-amber-400/25 shadow-2xl p-3.5 space-y-2.5";
    document.body.appendChild(host);
  }
  const req = state.pending[0];
  const extra = state.pending.length - 1;
  if (!req.agent_name) ensureAgentsLoaded();
  host.classList.remove("hidden");
  host.innerHTML = `
    <div class="flex items-start justify-between gap-2">
      ${renderReqBody(req, "text-[12.5px] font-semibold", "line-clamp-2")}
      ${extra > 0 ? `<button type="button" id="livePermOpenTab" class="text-[11px] text-amber-200/90 hover:text-amber-100 shrink-0 cursor-pointer">+${extra} more</button>` : ""}
    </div>${renderActionButtons(req.id)}`;
  bindResolveButtons(host);
  host.querySelector("#livePermOpenTab")?.addEventListener("click", () => {
    if (typeof window.openSettingsModal === "function") window.openSettingsModal("permissions");
  });
}
function renderPermissionsPanel() {
  const panel = document.getElementById("permissionsSettingsPanel");
  if (!panel) return;
  const fb = state.feedback
    ? `<div id="permSettingsFeedback" class="text-[12px] rounded-xl px-3.5 py-2 border ${state.feedback.isError ? "border-rose-400/25 bg-rose-500/10 text-rose-200" : "border-emerald-400/25 bg-emerald-500/10 text-emerald-200"}">${esc(state.feedback.text)}</div>`
    : `<div id="permSettingsFeedback" class="hidden"></div>`;
  const pendingSection = `
    <div class="rounded-2xl border ${state.pending.length ? "border-amber-400/25 bg-amber-500/[0.03]" : "border-white/[0.08] bg-white/[0.02]"} p-4 space-y-2.5">
      <div class="flex items-center justify-between gap-2">
        <h3 class="text-[13px] font-semibold text-[#f4f4f6]">Pending Requests</h3>
        <span class="text-[11.5px] ${state.pending.length ? "text-amber-200" : "text-[#7c8090]"}">${state.pending.length} waiting</span>
      </div>
      <div class="space-y-2">${state.pending.length ? state.pending.map(renderPendingRow).join("") : `<p class="text-[12px] text-[#7c8090] px-1">No live permission requests waiting.</p>`}</div>
    </div>`;
  const approvalRows = state.approvals.length
    ? state.approvals.map((rule) => `
      <div class="flex items-center justify-between gap-3 px-3.5 py-2.5 rounded-xl bg-[#0d0d13] border border-white/[0.07]">
        <div class="min-w-0 flex-1">
          <div class="flex items-center gap-2">
            <span class="text-[11px] uppercase tracking-wide px-1.5 py-0.5 rounded-md bg-white/[0.06] text-[#b4b8c5]">${esc(SCOPE_LABELS[rule.scope] || rule.scope)}</span>
            <span class="text-[13px] text-[#f4f4f6] truncate">${esc(rule.target)}</span>
          </div>
          ${rule.note ? `<p class="text-[11.5px] text-[#7c8090] mt-0.5 truncate">${esc(rule.note)}</p>` : ""}
        </div>
        <div class="flex items-center gap-2 shrink-0">
          <select data-perm-rule-decision="${esc(rule.id)}" aria-label="Decision for ${esc(rule.target)}" class="bg-[#15151e] border border-white/[0.1] rounded-lg px-2 py-1 text-[12px] text-[#e4e4e7]">
            ${DECISION_OPTS.map(([v, lbl]) => `<option value="${v}" ${rule.decision === v ? "selected" : ""}>${lbl}</option>`).join("")}
          </select>
          <button type="button" data-perm-rule-revoke="${esc(rule.id)}" title="Revoke" class="w-7 h-7 rounded-lg hover:bg-rose-500/15 text-[#8a8e9c] hover:text-rose-300 flex items-center justify-center cursor-pointer transition-colors">×</button>
        </div>
      </div>`).join("")
    : `<p class="text-[12px] text-[#7c8090] px-1">No custom approval rules saved yet.</p>`;
  const connRows = state.connections.map((it) => {
    const cur = it.enabled ? it.permission || "read_only" : "off";
    return `<div class="flex items-center justify-between gap-3 py-2 border-b border-white/[0.06] last:border-b-0">
      <span class="text-[13px] text-[#e4e4e7] truncate">${esc(it.name || it.id)}</span>
      <select data-perm-conn-id="${esc(it.id)}" aria-label="Autonomy for ${esc(it.name || it.id)}" class="bg-[#0d0d13] border border-white/[0.1] rounded-lg px-2.5 py-1 text-[12px] text-[#e4e4e7] shrink-0">
        ${AUTONOMY_OPTS.map(([v, lbl]) => `<option value="${v}" ${cur === v ? "selected" : ""}>${lbl}</option>`).join("")}
      </select>
    </div>`;
  }).join("");
  const sandboxSection = state.sandboxes.length
    ? `<div class="rounded-2xl border border-white/[0.08] bg-white/[0.02] p-4 space-y-2.5">
      <h3 class="text-[13px] font-semibold text-[#f4f4f6]">Sandbox Policies</h3>
      <div class="divide-y divide-white/[0.06]">${state.sandboxes.map((sb) => `
        <div class="flex items-center justify-between gap-3 py-2">
          <span class="text-[13px] text-[#e4e4e7] truncate">${esc(sb.name || sb.id)}</span>
          <span class="text-[12px] text-[#8a8e9c] shrink-0">${esc(sb.contribution_mode ? PR_LABELS[sb.pr_policy] || "Draft PRs" : "Standard")}</span>
        </div>`).join("")}</div>
    </div>`
    : "";
  panel.innerHTML = `${fb}${pendingSection}
    <div class="rounded-2xl border border-white/[0.08] bg-white/[0.02] p-4 space-y-3">
      <div class="flex items-center justify-between gap-2">
        <h3 class="text-[13px] font-semibold text-[#f4f4f6]">Approval Rules</h3>
        <span class="text-[11.5px] text-[#7c8090]">${state.approvals.length} saved</span>
      </div>
      <div class="space-y-2">${approvalRows}</div>
      <form id="permAddRuleForm" class="pt-2 border-t border-white/[0.06] grid grid-cols-1 sm:grid-cols-12 gap-2">
        <select id="permNewScope" class="sm:col-span-3 bg-[#0d0d13] border border-white/[0.1] rounded-xl px-2.5 py-1.5 text-[12px] text-[#e4e4e7]">
          <option value="sandbox">Sandbox</option><option value="tool">Tool</option><option value="network">Network</option><option value="path">Path</option>
        </select>
        <input id="permNewTarget" type="text" required placeholder="Target (tool, host, path)" class="sm:col-span-5 bg-[#0d0d13] border border-white/[0.1] rounded-xl px-3 py-1.5 text-[12px] text-[#f4f4f6] placeholder-[#626675]" />
        <select id="permNewDecision" class="sm:col-span-2 bg-[#0d0d13] border border-white/[0.1] rounded-xl px-2 py-1.5 text-[12px] text-[#e4e4e7]">
          <option value="allow">Allow</option><option value="ask" selected>Ask</option><option value="deny">Deny</option>
        </select>
        <button type="submit" class="sm:col-span-2 ui-btn ui-btn-accent justify-center text-[12px] py-1.5">Add</button>
        <input id="permNewNote" type="text" placeholder="Optional note" class="sm:col-span-12 bg-[#0d0d13] border border-white/[0.08] rounded-xl px-3 py-1.5 text-[12px] text-[#d4d8e4] placeholder-[#626675]" />
      </form>
    </div>
    <div class="rounded-2xl border border-white/[0.08] bg-white/[0.02] p-4 space-y-3">
      <h3 class="text-[13px] font-semibold text-[#f4f4f6]">System Approvals</h3>
      <label class="flex items-center justify-between gap-3 cursor-pointer"><span class="text-[13px] text-[#e4e4e7]">Allow agent app rebuilds</span><input id="permSysRebuild" type="checkbox" ${state.system.allow_agent_rebuild ? "checked" : ""} class="w-4 h-4 accent-[#c89a64] cursor-pointer" /></label>
      <label class="flex items-center justify-between gap-3 cursor-pointer"><span class="text-[13px] text-[#e4e4e7]">Auto-deploy iOS on rebuild</span><input id="permSysIos" type="checkbox" ${state.system.auto_deploy_ios_on_rebuild ? "checked" : ""} class="w-4 h-4 accent-[#c89a64] cursor-pointer" /></label>
    </div>
    <div class="rounded-2xl border border-white/[0.08] bg-white/[0.02] p-4 space-y-2">
      <h3 class="text-[13px] font-semibold text-[#f4f4f6]">Agent Autonomy</h3>
      <div>${connRows || `<p class="text-[12px] text-[#7c8090]">No external connections configured.</p>`}</div>
    </div>${sandboxSection}`;
  bindResolveButtons(panel);
  panel.querySelector("#permAddRuleForm")?.addEventListener("submit", async (e) => {
    e.preventDefault();
    const target = panel.querySelector("#permNewTarget")?.value.trim() || "";
    if (!target) return;
    const { ok, data } = await apiJson("/api/permissions/approvals", {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({
        scope: panel.querySelector("#permNewScope")?.value || "sandbox",
        target,
        decision: panel.querySelector("#permNewDecision")?.value || "ask",
        note: panel.querySelector("#permNewNote")?.value.trim() || null,
      }),
    }).catch(() => ({ ok: false, data: { error: "Network error saving approval." } }));
    if (ok) {
      state.approvals = data.approvals || [];
      state.feedback = { text: "Approval rule saved.", isError: false };
      renderPermissionsPanel();
    } else setFeedback(data.error || "Could not save rule.", true);
  });
  panel.querySelectorAll("[data-perm-rule-decision]").forEach((sel) => {
    sel.addEventListener("change", async () => {
      const rule = state.approvals.find((a) => a.id === sel.dataset.permRuleDecision);
      if (!rule) return;
      const { ok, data } = await apiJson("/api/permissions/approvals", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ id: rule.id, scope: rule.scope, target: rule.target, decision: sel.value, note: rule.note || null }),
      }).catch(() => ({ ok: false, data: { error: "Network error updating rule." } }));
      if (ok) { state.approvals = data.approvals || []; setFeedback("Updated approval rule."); }
      else setFeedback(data.error || "Update failed.", true);
    });
  });
  panel.querySelectorAll("[data-perm-rule-revoke]").forEach((btn) => {
    btn.addEventListener("click", async () => {
      const { ok, data } = await apiJson(`/api/permissions/approvals/${encodeURIComponent(btn.dataset.permRuleRevoke)}`, { method: "DELETE" })
        .catch(() => ({ ok: false, data: { error: "Network error revoking rule." } }));
      if (ok) { state.approvals = data.approvals || []; state.feedback = { text: "Approval revoked.", isError: false }; renderPermissionsPanel(); }
      else setFeedback(data.error || "Could not revoke rule.", true);
    });
  });
  const saveSys = async () => {
    const { ok, data } = await apiJson("/api/permissions/system", {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({
        allow_agent_rebuild: Boolean(panel.querySelector("#permSysRebuild")?.checked),
        auto_deploy_ios_on_rebuild: Boolean(panel.querySelector("#permSysIos")?.checked),
      }),
    }).catch(() => ({ ok: false, data: { error: "Network error saving system approvals." } }));
    if (ok) { state.system = data.system || state.system; setFeedback("System approvals saved."); }
    else setFeedback(data.error || "Could not save system approvals.", true);
  };
  panel.querySelector("#permSysRebuild")?.addEventListener("change", saveSys);
  panel.querySelector("#permSysIos")?.addEventListener("change", saveSys);
  panel.querySelectorAll("[data-perm-conn-id]").forEach((sel) => {
    sel.addEventListener("change", async () => {
      const perm = sel.value;
      const { ok, data } = await apiJson(`/api/connections/${encodeURIComponent(sel.dataset.permConnId)}/configure`, {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ enabled: perm !== "off", permission: perm }),
      }).catch(() => ({ ok: false, data: {} }));
      if (ok) {
        if (typeof window.applyConnectionsResponse === "function") window.applyConnectionsResponse(data);
        setFeedback("Autonomy permission updated.");
      } else setFeedback("Could not update autonomy permission.", true);
    });
  });
}
async function pollPendingRequests() {
  if (document.hidden) return;
  try {
    const { ok, data } = await apiJson("/api/permissions/requests");
    if (!ok) return;
    const next = Array.isArray(data.pending) ? data.pending : [];
    const nextSig = next.map((r) => `${r.id}:${agentLabel(r)}`).join("|");
    const changed = nextSig !== state.pendingSig;
    state.pending = next;
    state.pendingSig = nextSig;
    if (changed) {
      renderLivePrompt();
      const panel = document.getElementById("permissionsSettingsPanel");
      if (panel && !panel.classList.contains("hidden")) renderPermissionsPanel();
    } else updateTabBadge();
  } catch {}
}
async function loadPermissionsSettings() {
  state.feedback = null;
  try {
    const [pRes, cRes] = await Promise.all([apiJson("/api/permissions"), apiJson("/api/connections")]);
    if (pRes.ok) {
      state.system = pRes.data.system || state.system;
      state.sandboxes = Array.isArray(pRes.data.sandboxes) ? pRes.data.sandboxes : [];
      state.approvals = Array.isArray(pRes.data.approvals) ? pRes.data.approvals : [];
      state.pending = Array.isArray(pRes.data.pending_requests) ? pRes.data.pending_requests : [];
    }
    if (cRes.ok) {
      state.connections = [
        ...(Array.isArray(cRes.data.agent_connections) ? cRes.data.agent_connections : []),
        ...(Array.isArray(cRes.data.host_connections) ? cRes.data.host_connections : []),
      ];
    }
  } catch {
    state.feedback = { text: "Failed to load permissions.", isError: true };
  }
  renderLivePrompt();
  renderPermissionsPanel();
}
window.loadPermissionsSettings = loadPermissionsSettings;
window.refreshPendingPermissionRequests = pollPendingRequests;
pollPendingRequests();
setInterval(pollPendingRequests, 4000);
window.addEventListener("focus", pollPendingRequests);
