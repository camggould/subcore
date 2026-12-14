// Preferences -> Permissions tab: unified management of saved approval rules,
// system action approvals, agent autonomy levels, and sandbox policies.

const apiUrl = (path) =>
  typeof window.resolveHubAssetUrl === "function" ? window.resolveHubAssetUrl(path) : path;

const esc = (s) =>
  String(s ?? "")
    .replace(/&/g, "&amp;")
    .replace(/</g, "&lt;")
    .replace(/>/g, "&gt;")
    .replace(/"/g, "&quot;")
    .replace(/'/g, "&#39;");

const SCOPE_LABELS = {
  sandbox: "Sandbox",
  tool: "Tool",
  network: "Network",
  path: "Path",
};

const DECISION_OPTS = [
  ["allow", "Allow"],
  ["ask", "Ask"],
  ["deny", "Deny"],
];

const AUTONOMY_OPTS = [
  ["off", "Off"],
  ["read_only", "Read only"],
  ["ask", "Ask"],
  ["autonomous", "Autonomous"],
];

const PR_POLICY_LABELS = {
  draft_pr: "Draft PRs",
  ready_pr: "Ready PRs",
  local_branch: "Local branch",
};

let state = {
  system: { allow_agent_rebuild: false, auto_deploy_ios_on_rebuild: false },
  sandboxes: [],
  approvals: [],
  connections: [],
  feedback: null,
};

function setFeedback(text, isError = false) {
  state.feedback = text ? { text, isError } : null;
  const el = document.getElementById("permSettingsFeedback");
  if (!el) return;
  if (!text) {
    el.classList.add("hidden");
    el.textContent = "";
    return;
  }
  el.textContent = text;
  el.className = isError
    ? "text-[12px] rounded-xl px-3.5 py-2 border border-rose-400/25 bg-rose-500/10 text-rose-200"
    : "text-[12px] rounded-xl px-3.5 py-2 border border-emerald-400/25 bg-emerald-500/10 text-emerald-200";
}

function renderPermissionsPanel() {
  const panel = document.getElementById("permissionsSettingsPanel");
  if (!panel) return;

  const feedbackHtml = state.feedback
    ? `<div id="permSettingsFeedback" class="text-[12px] rounded-xl px-3.5 py-2 border ${
        state.feedback.isError
          ? "border-rose-400/25 bg-rose-500/10 text-rose-200"
          : "border-emerald-400/25 bg-emerald-500/10 text-emerald-200"
      }">${esc(state.feedback.text)}</div>`
    : `<div id="permSettingsFeedback" class="hidden"></div>`;

  const approvalRows = state.approvals.length
    ? state.approvals
        .map(
          (rule) => `
      <div class="flex items-center justify-between gap-3 px-3.5 py-2.5 rounded-xl bg-[#0d0d13] border border-white/[0.07]">
        <div class="min-w-0 flex-1">
          <div class="flex items-center gap-2">
            <span class="text-[11px] uppercase tracking-wide px-1.5 py-0.5 rounded-md bg-white/[0.06] text-[#b4b8c5]">${esc(
              SCOPE_LABELS[rule.scope] || rule.scope
            )}</span>
            <span class="text-[13px] text-[#f4f4f6] truncate">${esc(rule.target)}</span>
          </div>
          ${rule.note ? `<p class="text-[11.5px] text-[#7c8090] mt-0.5 truncate">${esc(rule.note)}</p>` : ""}
        </div>
        <div class="flex items-center gap-2 shrink-0">
          <select data-perm-rule-decision="${esc(rule.id)}" aria-label="Decision for ${esc(rule.target)}"
            class="bg-[#15151e] border border-white/[0.1] rounded-lg px-2 py-1 text-[12px] text-[#e4e4e7]">
            ${DECISION_OPTS.map(
              ([v, lbl]) => `<option value="${v}" ${rule.decision === v ? "selected" : ""}>${lbl}</option>`
            ).join("")}
          </select>
          <button type="button" data-perm-rule-revoke="${esc(rule.id)}" title="Revoke"
            class="w-7 h-7 rounded-lg hover:bg-rose-500/15 text-[#8a8e9c] hover:text-rose-300 flex items-center justify-center cursor-pointer transition-colors">×</button>
        </div>
      </div>`
        )
        .join("")
    : `<p class="text-[12px] text-[#7c8090] px-1">No custom approval rules saved yet.</p>`;

  const connRows = state.connections
    .map((it) => {
      const current = it.enabled ? it.permission || "read_only" : "off";
      return `
      <div class="flex items-center justify-between gap-3 py-2 border-b border-white/[0.06] last:border-b-0">
        <span class="text-[13px] text-[#e4e4e7] truncate">${esc(it.name || it.id)}</span>
        <select data-perm-conn-id="${esc(it.id)}" aria-label="Autonomy for ${esc(it.name || it.id)}"
          class="bg-[#0d0d13] border border-white/[0.1] rounded-lg px-2.5 py-1 text-[12px] text-[#e4e4e7] shrink-0">
          ${AUTONOMY_OPTS.map(
            ([v, lbl]) => `<option value="${v}" ${current === v ? "selected" : ""}>${lbl}</option>`
          ).join("")}
        </select>
      </div>`;
    })
    .join("");

  const sandboxSection = state.sandboxes.length
    ? `
    <div class="rounded-2xl border border-white/[0.08] bg-white/[0.02] p-4 space-y-2.5">
      <h3 class="text-[13px] font-semibold text-[#f4f4f6]">Sandbox Policies</h3>
      <div class="divide-y divide-white/[0.06]">
        ${state.sandboxes
          .map((sb) => {
            const label = sb.contribution_mode
              ? PR_POLICY_LABELS[sb.pr_policy] || "Draft PRs"
              : "Standard";
            return `
            <div class="flex items-center justify-between gap-3 py-2">
              <span class="text-[13px] text-[#e4e4e7] truncate">${esc(sb.name || sb.id)}</span>
              <span class="text-[12px] text-[#8a8e9c] shrink-0">${esc(label)}</span>
            </div>`;
          })
          .join("")}
      </div>
    </div>`
    : "";

  panel.innerHTML = `
    ${feedbackHtml}
    <div class="rounded-2xl border border-white/[0.08] bg-white/[0.02] p-4 space-y-3">
      <div class="flex items-center justify-between gap-2">
        <h3 class="text-[13px] font-semibold text-[#f4f4f6]">Approval Rules</h3>
        <span class="text-[11.5px] text-[#7c8090]">${state.approvals.length} saved</span>
      </div>
      <div class="space-y-2">${approvalRows}</div>
      <form id="permAddRuleForm" class="pt-2 border-t border-white/[0.06] grid grid-cols-1 sm:grid-cols-12 gap-2">
        <select id="permNewScope" class="sm:col-span-3 bg-[#0d0d13] border border-white/[0.1] rounded-xl px-2.5 py-1.5 text-[12px] text-[#e4e4e7]">
          <option value="sandbox">Sandbox</option>
          <option value="tool">Tool</option>
          <option value="network">Network</option>
          <option value="path">Path</option>
        </select>
        <input id="permNewTarget" type="text" required placeholder="Target (id, tool, host, or path)"
          class="sm:col-span-5 bg-[#0d0d13] border border-white/[0.1] rounded-xl px-3 py-1.5 text-[12px] text-[#f4f4f6] placeholder-[#626675]" />
        <select id="permNewDecision" class="sm:col-span-2 bg-[#0d0d13] border border-white/[0.1] rounded-xl px-2 py-1.5 text-[12px] text-[#e4e4e7]">
          <option value="allow">Allow</option>
          <option value="ask" selected>Ask</option>
          <option value="deny">Deny</option>
        </select>
        <button type="submit" class="sm:col-span-2 ui-btn ui-btn-accent justify-center text-[12px] py-1.5">Add</button>
        <input id="permNewNote" type="text" placeholder="Optional note"
          class="sm:col-span-12 bg-[#0d0d13] border border-white/[0.08] rounded-xl px-3 py-1.5 text-[12px] text-[#d4d8e4] placeholder-[#626675]" />
      </form>
    </div>

    <div class="rounded-2xl border border-white/[0.08] bg-white/[0.02] p-4 space-y-3">
      <h3 class="text-[13px] font-semibold text-[#f4f4f6]">System Approvals</h3>
      <label class="flex items-center justify-between gap-3 cursor-pointer">
        <div>
          <div class="text-[13px] text-[#e4e4e7]">Agent self-rebuild</div>
          <div class="text-[11.5px] text-[#7c8090]">Allow rebuilding from human-merged main</div>
        </div>
        <input id="permSysRebuild" type="checkbox" ${state.system.allow_agent_rebuild ? "checked" : ""}
          class="w-4 h-4 accent-indigo-400 cursor-pointer" />
      </label>
      <label class="flex items-center justify-between gap-3 cursor-pointer pt-2 border-t border-white/[0.06]">
        <div>
          <div class="text-[13px] text-[#e4e4e7]">Auto-deploy iOS</div>
          <div class="text-[11.5px] text-[#7c8090]">Install merged iOS updates onto paired device</div>
        </div>
        <input id="permSysIos" type="checkbox" ${state.system.auto_deploy_ios_on_rebuild ? "checked" : ""}
          class="w-4 h-4 accent-indigo-400 cursor-pointer" />
      </label>
    </div>

    ${
      connRows
        ? `<div class="rounded-2xl border border-white/[0.08] bg-white/[0.02] p-4 space-y-1.5">
            <h3 class="text-[13px] font-semibold text-[#f4f4f6] mb-1">Agent Autonomy</h3>
            ${connRows}
          </div>`
        : ""
    }

    ${sandboxSection}
  `;

  bindPermissionsHandlers(panel);
}

function bindPermissionsHandlers(panel) {
  const form = panel.querySelector("#permAddRuleForm");
  form?.addEventListener("submit", async (e) => {
    e.preventDefault();
    const scope = panel.querySelector("#permNewScope")?.value || "sandbox";
    const target = (panel.querySelector("#permNewTarget")?.value || "").trim();
    const decision = panel.querySelector("#permNewDecision")?.value || "ask";
    const note = (panel.querySelector("#permNewNote")?.value || "").trim() || null;
    if (!target) return;
    try {
      const r = await fetch(apiUrl("/api/permissions/approvals"), {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ scope, target, decision, note }),
      });
      const data = await r.json();
      if (!r.ok || !data.ok) {
        setFeedback(data.error || "Could not save rule.", true);
        return;
      }
      state.approvals = data.approvals || [];
      state.feedback = { text: "Approval rule saved.", isError: false };
      renderPermissionsPanel();
    } catch {
      setFeedback("Network error saving approval rule.", true);
    }
  });

  panel.querySelectorAll("[data-perm-rule-decision]").forEach((sel) => {
    sel.addEventListener("change", async () => {
      const id = sel.dataset.permRuleDecision;
      const rule = state.approvals.find((a) => a.id === id);
      if (!rule) return;
      try {
        const r = await fetch(apiUrl("/api/permissions/approvals"), {
          method: "POST",
          headers: { "Content-Type": "application/json" },
          body: JSON.stringify({
            id: rule.id,
            scope: rule.scope,
            target: rule.target,
            decision: sel.value,
            note: rule.note || null,
          }),
        });
        const data = await r.json();
        if (r.ok && data.ok) {
          state.approvals = data.approvals || [];
          setFeedback("Updated approval rule.");
        } else {
          setFeedback(data.error || "Update failed.", true);
        }
      } catch {
        setFeedback("Network error updating rule.", true);
      }
    });
  });

  panel.querySelectorAll("[data-perm-rule-revoke]").forEach((btn) => {
    btn.addEventListener("click", async () => {
      const id = btn.dataset.permRuleRevoke;
      try {
        const r = await fetch(apiUrl(`/api/permissions/approvals/${encodeURIComponent(id)}`), {
          method: "DELETE",
        });
        const data = await r.json();
        if (r.ok && data.ok) {
          state.approvals = data.approvals || [];
          state.feedback = { text: "Approval revoked.", isError: false };
          renderPermissionsPanel();
        } else {
          setFeedback(data.error || "Could not revoke rule.", true);
        }
      } catch {
        setFeedback("Network error revoking rule.", true);
      }
    });
  });

  const saveSystem = async () => {
    const allow_agent_rebuild = Boolean(panel.querySelector("#permSysRebuild")?.checked);
    const auto_deploy_ios_on_rebuild = Boolean(panel.querySelector("#permSysIos")?.checked);
    try {
      const r = await fetch(apiUrl("/api/permissions/system"), {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ allow_agent_rebuild, auto_deploy_ios_on_rebuild }),
      });
      const data = await r.json();
      if (r.ok && data.ok) {
        state.system = data.system || state.system;
        setFeedback("System approvals saved.");
      } else {
        setFeedback(data.error || "Could not save system approvals.", true);
      }
    } catch {
      setFeedback("Network error saving system approvals.", true);
    }
  };
  panel.querySelector("#permSysRebuild")?.addEventListener("change", saveSystem);
  panel.querySelector("#permSysIos")?.addEventListener("change", saveSystem);

  panel.querySelectorAll("[data-perm-conn-id]").forEach((sel) => {
    sel.addEventListener("change", async () => {
      const cid = sel.dataset.permConnId;
      const perm = sel.value;
      try {
        const r = await fetch(apiUrl(`/api/connections/${encodeURIComponent(cid)}/configure`), {
          method: "POST",
          headers: { "Content-Type": "application/json" },
          body: JSON.stringify({ enabled: perm !== "off", permission: perm }),
        });
        if (r.ok) {
          const data = await r.json();
          if (typeof window.applyConnectionsResponse === "function") {
            window.applyConnectionsResponse(data);
          }
          setFeedback("Autonomy permission updated.");
        } else {
          setFeedback("Could not update autonomy permission.", true);
        }
      } catch {
        setFeedback("Network error updating autonomy permission.", true);
      }
    });
  });
}

async function loadPermissionsSettings() {
  state.feedback = null;
  try {
    const [permRes, connRes] = await Promise.all([
      fetch(apiUrl("/api/permissions")),
      fetch(apiUrl("/api/connections")),
    ]);
    if (permRes.ok) {
      const p = await permRes.json();
      state.system = p.system || state.system;
      state.sandboxes = Array.isArray(p.sandboxes) ? p.sandboxes : [];
      state.approvals = Array.isArray(p.approvals) ? p.approvals : [];
    }
    if (connRes.ok) {
      const c = await connRes.json();
      state.connections = [
        ...(Array.isArray(c.agent_connections) ? c.agent_connections : []),
        ...(Array.isArray(c.host_connections) ? c.host_connections : []),
      ];
    }
  } catch {
    state.feedback = { text: "Unable to load permissions.", isError: true };
  }
  renderPermissionsPanel();
}

window.loadPermissionsSettings = loadPermissionsSettings;
