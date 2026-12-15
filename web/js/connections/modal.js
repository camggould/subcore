// Repeatable Connection Setup & Test modal controller.
import {
  escapeConnHtml,
  getActivePermission,
  getPermissionOptions,
} from "./meta.js";

function apiUrl(path) {
  return typeof globalThis.resolveHubAssetUrl === "function"
    ? globalThis.resolveHubAssetUrl(path)
    : path;
}

function buildFieldsHtml(item) {
  const f = item.fields || {};
  const opts = getPermissionOptions(item);
  const current = getActivePermission(item);

  let html = `
    <div class="conn-field-row">
      <span class="text-[12.5px] font-medium text-[var(--sc-fg-2)]">Permission</span>
      <select id="csPermission" class="conn-field-select">
        ${opts.map((o) => `<option value="${o.value}" ${current === o.value ? "selected" : ""}>${o.fullLabel}</option>`).join("")}
      </select>
    </div>`;

  if (item.id === "bluesky") {
    html += `
      <label class="block">
        <span class="conn-field-label">Handle</span>
        <input id="csBskyHandle" type="text" value="${escapeConnHtml(f.bsky_handle || "")}" placeholder="companion.bsky.social" class="conn-field-input" />
      </label>
      <label class="block">
        <span class="conn-field-label">App Password</span>
        <input id="csBskyPass" type="password" autocomplete="off" placeholder="${f.has_app_password ? "Saved — leave blank to keep" : "xxxx-xxxx-xxxx-xxxx"}" class="conn-field-input" />
      </label>
      <label class="block">
        <span class="conn-field-label">PDS URL</span>
        <input id="csBskyPds" type="text" value="${escapeConnHtml(f.bsky_pds_url || "https://bsky.social")}" class="conn-field-input" />
      </label>`;
  } else if (item.id === "room_lights") {
    html += `
      <label class="block">
        <span class="conn-field-label">Smart Home Bridge URL</span>
        <input id="csTotemUrl" type="text" value="${escapeConnHtml(f.totem_url || "")}" placeholder="http://127.0.0.1:7700 (optional)" class="conn-field-input" />
      </label>
      <label class="block">
        <span class="conn-field-label">Bridge Token</span>
        <input id="csTotemToken" type="password" autocomplete="off" placeholder="${f.has_totem_token ? "Saved — leave blank to keep" : "Optional bearer token"}" class="conn-field-input" />
      </label>
      <label class="block">
        <span class="conn-field-label">WiZ Bulb IPs (comma-separated)</span>
        <input id="csWizIps" type="text" value="${escapeConnHtml(f.wiz_bulb_ips || "")}" placeholder="192.168.1.40, 192.168.1.41" class="conn-field-input" />
      </label>`;
  } else if (item.id === "ambient_vision") {
    html += `
      <label class="conn-check-row">
        <span>Enable camera glances</span>
        <input id="csVisEnabled" type="checkbox" ${f.camera_enabled ? "checked" : ""} class="accent-sky-400 w-4 h-4 cursor-pointer" />
      </label>
      <label class="block">
        <span class="conn-field-label">Glance cadence (seconds, 0 = on-demand)</span>
        <input id="csVisInterval" type="number" min="0" step="60" value="${Number(f.interval_sec ?? 300)}" class="conn-field-input" />
      </label>`;
  } else if (item.id === "ambient_soundscape") {
    html += `
      <label class="conn-check-row">
        <span>Enable room acoustic sensing</span>
        <input id="csSsEnabled" type="checkbox" ${f.mic_enabled ? "checked" : ""} class="accent-sky-400 w-4 h-4 cursor-pointer" />
      </label>`;
  } else {
    html += `<p class="conn-modal-note">${escapeConnHtml(item.status_detail || "No additional credentials required.")}</p>`;
  }

  return html;
}

function readFormPayload(connId) {
  const perm = document.getElementById("csPermission")?.value || "read_only";
  const payload = { enabled: perm !== "off", permission: perm };
  if (connId === "bluesky") {
    payload.bsky_handle = document.getElementById("csBskyHandle")?.value || "";
    payload.bsky_app_password = document.getElementById("csBskyPass")?.value || "";
    payload.bsky_pds_url = document.getElementById("csBskyPds")?.value || "";
  } else if (connId === "room_lights") {
    payload.totem_url = document.getElementById("csTotemUrl")?.value || "";
    payload.totem_token = document.getElementById("csTotemToken")?.value || "";
    payload.wiz_bulb_ips = document.getElementById("csWizIps")?.value || "";
  } else if (connId === "ambient_vision") {
    payload.enabled = Boolean(document.getElementById("csVisEnabled")?.checked);
    payload.interval_sec = Number(document.getElementById("csVisInterval")?.value || 300);
  } else if (connId === "ambient_soundscape") {
    payload.enabled = Boolean(document.getElementById("csSsEnabled")?.checked);
  }
  return payload;
}

export function createConnectionModal({ getItem, onUpdated }) {
  let activeConnId = null;
  let bound = false;

  function setBanner(tone, text) {
    const banner = document.getElementById("connSetupTestBanner");
    if (!banner) return;
    if (!text) {
      banner.className = "conn-test-banner hidden";
      banner.textContent = "";
      return;
    }
    const toneClass = ["ok", "warn", "error"].includes(tone) ? ` is-${tone}` : "";
    banner.className = `conn-test-banner${toneClass}`;
    banner.textContent = text;
  }

  function close() {
    document.getElementById("connectionSetupModal")?.classList.add("hidden");
    activeConnId = null;
  }

  async function runTest(connId) {
    if (!connId) return;
    setBanner("neutral", "Testing connection…");
    try {
      const r = await fetch(apiUrl(`/api/connections/${encodeURIComponent(connId)}/test`), {
        method: "POST",
      });
      const res = await r.json();
      setBanner(res.ok ? "ok" : "warn", res.detail || (res.ok ? "Connected" : "Check settings"));
    } catch (err) {
      setBanner("error", String(err?.message || err));
    }
  }

  function open(connId) {
    const item = getItem(connId);
    if (!item) return;
    mount();
    activeConnId = connId;
    const titleEl = document.getElementById("connSetupTitle");
    const subEl = document.getElementById("connSetupSub");
    const fieldsEl = document.getElementById("connSetupFields");
    if (titleEl) titleEl.textContent = item.name;
    if (subEl) subEl.textContent = item.summary || "";
    setBanner("", "");
    if (fieldsEl) fieldsEl.innerHTML = buildFieldsHtml(item);
    document.getElementById("connectionSetupModal")?.classList.remove("hidden");
  }

  function mount() {
    if (bound) return;
    bound = true;

    document.getElementById("connSetupCloseBtn")?.addEventListener("click", close);
    document.getElementById("connectionSetupModal")?.addEventListener("click", (e) => {
      if (e.target.id === "connectionSetupModal") close();
    });
    document.getElementById("btnConnSetupTest")?.addEventListener("click", () => {
      if (activeConnId) runTest(activeConnId);
    });
    document.addEventListener("keydown", (e) => {
      if (e.key !== "Escape") return;
      const modal = document.getElementById("connectionSetupModal");
      if (modal && !modal.classList.contains("hidden")) close();
    });

    document.getElementById("connSetupForm")?.addEventListener("submit", async (e) => {
      e.preventDefault();
      if (!activeConnId) return;
      const connId = activeConnId;
      const payload = readFormPayload(connId);
      const btn = document.getElementById("btnConnSetupSave");
      if (btn) {
        btn.disabled = true;
        btn.textContent = "Saving…";
      }
      try {
        const r = await fetch(apiUrl(`/api/connections/${encodeURIComponent(connId)}/configure`), {
          method: "POST",
          headers: { "Content-Type": "application/json" },
          body: JSON.stringify(payload),
        });
        if (r.ok) {
          const data = await r.json();
          onUpdated(data, { triggerSensesRefresh: true });
          await runTest(connId);
        } else {
          setBanner("error", `Save failed (${r.status})`);
        }
      } catch (err) {
        setBanner("error", String(err?.message || err));
      } finally {
        if (btn) {
          btn.disabled = false;
          btn.textContent = "Save";
        }
      }
    });
  }

  return { mount, open, close, runTest };
}
