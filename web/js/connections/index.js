// Native ES module for Subcore's Connections directory and autonomy controls.
import {
  PULSE_ICON_SVG,
  SLIDERS_ICON_SVG,
  describeConnection,
  escapeConnHtml,
  getActivePermission,
  getConnectionIcon,
  getPermissionOptions,
  groupConnections,
  hasSetupFields,
  summarizeActiveCount,
} from "./meta.js";
import { createConnectionModal } from "./modal.js";

let itemsCache = [];
let activeAgentName = "";
let pendingIds = new Set();
let mounted = false;

function apiUrl(path) {
  return typeof globalThis.resolveHubAssetUrl === "function"
    ? globalThis.resolveHubAssetUrl(path)
    : path;
}

function dispatchUpdated(data, { triggerSensesRefresh = false } = {}) {
  document.dispatchEvent(
    new CustomEvent("subcore:connections-updated", {
      detail: { data, triggerSensesRefresh },
    }),
  );
}

const modal = createConnectionModal({
  getItem: (id) => itemsCache.find((it) => it.id === id) || null,
  onUpdated: (data, opts) => {
    if (Array.isArray(data?.items)) itemsCache = data.items;
    renderConnectionsDirectory();
    dispatchUpdated(data, opts);
  },
});

function renderRowHtml(item) {
  const perm = getActivePermission(item);
  const isOff = !item.enabled || item.status === "off";
  const isBusy = pendingIds.has(item.id);
  const { detail, stateNote, stateTone } = describeConnection(item);
  const opts = getPermissionOptions(item);
  const configurable = hasSetupFields(item);
  const needsSetup = !isOff && !item.configured && configurable;

  const iconTone = isOff
    ? ""
    : item.status === "connected"
      ? "is-connected"
      : item.status === "unconfigured"
        ? "is-unconfigured"
        : "";

  const segHtml = opts
    .map((o) => {
      const active = perm === o.value;
      const enabledCls = active && o.value !== "off" ? " is-enabled" : "";
      return `<button type="button" role="radio" aria-checked="${active ? "true" : "false"}" title="${escapeConnHtml(o.title)}" data-conn-id="${escapeConnHtml(item.id)}" data-conn-perm="${escapeConnHtml(o.value)}" class="conn-seg-btn${active ? " is-active" : ""}${enabledCls}">${escapeConnHtml(o.label)}</button>`;
    })
    .join("");

  const actionHtml = needsSetup
    ? `<button type="button" data-open-conn-setup="${escapeConnHtml(item.id)}" class="conn-setup-cta">Set up</button>`
    : `<button type="button" data-open-conn-setup="${escapeConnHtml(item.id)}" title="${configurable ? `Configure ${escapeConnHtml(item.name)}` : `Test ${escapeConnHtml(item.name)}`}" aria-label="${configurable ? `Configure ${escapeConnHtml(item.name)}` : `Test ${escapeConnHtml(item.name)}`}" class="conn-gear-btn">${configurable ? SLIDERS_ICON_SVG : PULSE_ICON_SVG}</button>`;

  return `
    <div class="conn-row${isOff ? " is-off" : ""}${isBusy ? " is-busy" : ""}" data-conn-row="${escapeConnHtml(item.id)}">
      <div class="conn-row-lead">
        <span class="conn-icon ${iconTone}">${getConnectionIcon(item.id)}</span>
        <div class="conn-info">
          <div class="conn-name-line">
            <span class="conn-name">${escapeConnHtml(item.name)}</span>
            ${stateNote ? `<span class="conn-state-note ${stateTone}">${escapeConnHtml(stateNote)}</span>` : ""}
          </div>
          ${detail ? `<div class="conn-detail" title="${escapeConnHtml(detail)}">${escapeConnHtml(detail)}</div>` : ""}
        </div>
      </div>
      <div class="conn-controls">
        <div class="conn-seg" role="radiogroup" aria-label="${escapeConnHtml(item.name)} permission">${segHtml}</div>
        <div class="conn-action-slot">${actionHtml}</div>
      </div>
    </div>`;
}

export function renderConnectionsDirectory() {
  const container = document.getElementById("connectionsGroups");
  const summaryEl = document.getElementById("connectionsSummary");
  if (!container) return;

  if (summaryEl) {
    summaryEl.textContent = summarizeActiveCount(itemsCache);
  }

  const groups = groupConnections(itemsCache, { agentName: activeAgentName });
  if (groups.length === 0) {
    container.innerHTML = `<div class="conn-group-card"><div class="conn-empty">No connections available.</div></div>`;
    return;
  }

  container.innerHTML = groups
    .map(
      (g) => `
      <section class="conn-group" data-conn-group="${escapeConnHtml(g.key)}">
        <div class="conn-group-head">
          <div class="conn-group-title-wrap">
            <h3 class="conn-group-title">${escapeConnHtml(g.title)}</h3>
            ${g.scope ? `<span class="conn-scope-pill">${escapeConnHtml(g.scope)}</span>` : ""}
          </div>
          <span class="conn-group-count">${g.activeCount} / ${g.totalCount} active</span>
        </div>
        <div class="conn-group-card">
          ${g.items.map(renderRowHtml).join("")}
        </div>
      </section>`,
    )
    .join("");
}

async function applyPermissionChange(connId, perm) {
  if (!connId || !perm || pendingIds.has(connId)) return;
  const item = itemsCache.find((it) => it.id === connId);
  if (!item || getActivePermission(item) === perm) return;

  pendingIds.add(connId);
  renderConnectionsDirectory();
  try {
    const r = await fetch(apiUrl(`/api/connections/${encodeURIComponent(connId)}/configure`), {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ enabled: perm !== "off", permission: perm }),
    });
    if (r.ok) {
      const data = await r.json();
      if (Array.isArray(data?.items)) itemsCache = data.items;
      dispatchUpdated(data, { triggerSensesRefresh: false });
    }
  } catch {
    // Preserve previous known server state on network failure.
  } finally {
    pendingIds.delete(connId);
    renderConnectionsDirectory();
  }
}

export function syncConnectionsData(items, { agentName = "" } = {}) {
  if (Array.isArray(items)) itemsCache = items;
  if (typeof agentName === "string") activeAgentName = agentName;
  renderConnectionsDirectory();
}

export function openConnectionSetup(connId) {
  modal.open(connId);
}

export function mountConnections() {
  if (mounted) return;
  mounted = true;
  modal.mount();

  const container = document.getElementById("connectionsGroups");
  container?.addEventListener("click", (e) => {
    const setupBtn = e.target.closest("[data-open-conn-setup]");
    if (setupBtn) {
      modal.open(setupBtn.dataset.openConnSetup);
      return;
    }
    const permBtn = e.target.closest("[data-conn-perm]");
    if (permBtn) {
      applyPermissionChange(permBtn.dataset.connId, permBtn.dataset.connPerm);
    }
  });
}

if (document.readyState === "loading") {
  document.addEventListener("DOMContentLoaded", mountConnections, { once: true });
} else {
  mountConnections();
}
