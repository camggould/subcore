// Native ES module for local iOS device detection and wireless Xcode/devicectl deploy from main.

let iosPollTimer = null;

function apiUrl(path) {
  if (typeof globalThis.resolveHubAssetUrl === "function") {
    return globalThis.resolveHubAssetUrl(path);
  }
  return path;
}

function renderIosDeployUI(data) {
  const bar = document.getElementById("cfgIosDeployBar");
  const statusEl = document.getElementById("cfgIosDeployStatus");
  const subEl = document.getElementById("cfgIosDeploySub");
  const btn = document.getElementById("btnDeployIos");
  if (!bar) return;

  if (!data || (!data.configured && !data.device_id)) {
    bar.classList.add("hidden");
    return;
  }
  bar.classList.remove("hidden");

  const prog = data.progress || {};
  const busy = ["checking", "pulling", "building", "installing"].includes(prog.phase);
  const behind = Number(data.behind_count || 0);
  const mainSha = data.main_ios_sha || "main";
  const lastSha = data.last_deployed_sha || null;

  if (busy) {
    if (statusEl) statusEl.textContent = prog.detail || `Deploying iOS (${prog.phase})…`;
    if (subEl) subEl.textContent = prog.triggered_by ? `Triggered by ${prog.triggered_by}` : "";
    if (btn) {
      btn.disabled = true;
      btn.textContent = `${prog.progress_pct || 0}%`;
    }
    ensureIosPolling();
    return;
  }

  if (btn) {
    btn.disabled = !data.configured || !data.signing_configured;
    btn.textContent = behind > 0 ? `Deploy iOS (${behind})` : "Deploy iOS";
  }

  if (!data.signing_configured) {
    if (statusEl) statusEl.textContent = "iOS signing not configured";
    if (subEl) subEl.textContent = "Copy ios/LocalSigning.xcconfig.example → ios/LocalSigning.xcconfig";
  } else if (prog.phase === "error" && prog.detail) {
    if (statusEl) statusEl.textContent = prog.detail;
    if (subEl) subEl.textContent = data.pending_sha ? `Pending iOS ${data.pending_sha} — unlock iPhone & retry` : `iOS main: ${mainSha}`;
  } else if (data.pending_sha) {
    if (statusEl) statusEl.textContent = `iOS ${data.pending_sha} pending install on iPhone`;
    if (subEl) subEl.textContent = data.error || "Unlock iPhone on Wi-Fi and click Deploy iOS";
  } else if (behind > 0) {
    if (statusEl) statusEl.textContent = `iOS: ${behind} new commit${behind === 1 ? "" : "s"} on main (${lastSha || "?"} → ${mainSha})`;
    const first = Array.isArray(data.recent_ios_commits) && data.recent_ios_commits[0] ? data.recent_ios_commits[0] : "";
    if (subEl) subEl.textContent = first || (data.auto_deploy_on_rebuild ? "Auto-deploys on Mac rebuild" : "Manual deploy");
  } else if (lastSha) {
    if (statusEl) statusEl.textContent = `iOS up to date (${lastSha})`;
    if (subEl) subEl.textContent = data.auto_deploy_on_rebuild ? "Auto-deploys when main changes ios/" : "Manual iOS deploy";
  } else {
    if (statusEl) statusEl.textContent = `iOS ready to deploy (${mainSha})`;
    if (subEl) subEl.textContent = data.auto_deploy_on_rebuild ? "Auto-deploys when main changes ios/" : "Manual iOS deploy";
  }
}

function ensureIosPolling() {
  if (iosPollTimer) return;
  iosPollTimer = setInterval(async () => {
    try {
      const r = await fetch(apiUrl("/api/app/local-build/ios"), { cache: "no-store" });
      if (!r.ok) return;
      const data = await r.json();
      renderIosDeployUI(data);
      const phase = data?.progress?.phase || "idle";
      if (!["checking", "pulling", "building", "installing"].includes(phase)) {
        clearInterval(iosPollTimer);
        iosPollTimer = null;
      }
    } catch (_) {}
  }, 1500);
}

export async function refreshIosDeployStatus() {
  try {
    const r = await fetch(apiUrl("/api/app/local-build/ios"), { cache: "no-store" });
    if (!r.ok) return;
    const data = await r.json();
    renderIosDeployUI(data);
  } catch (_) {}
}

export async function scanPairedIosDevices() {
  const btn = document.getElementById("btnScanIosDevices");
  const select = document.getElementById("cfgIosDeviceSelect");
  const input = document.getElementById("cfgIosDeviceId");
  const hint = document.getElementById("cfgIosDeviceHint");
  if (btn) { btn.disabled = true; btn.textContent = "Scanning…"; }
  if (hint) hint.textContent = "Scanning paired physical devices via Xcode devicectl…";
  try {
    const r = await fetch(apiUrl("/api/app/local-build/ios-devices"), { cache: "no-store" });
    const data = await r.json();
    const devices = Array.isArray(data?.devices) ? data.devices : [];
    if (!data?.ok) {
      if (hint) hint.textContent = data?.error || "Could not scan devices";
      return;
    }
    if (devices.length === 0) {
      if (hint) hint.textContent = "No paired physical iOS devices found. Connect once via Xcode first.";
      return;
    }
    if (select) {
      select.innerHTML = "";
      const cur = (input?.value || "").trim();
      for (const d of devices) {
        const opt = document.createElement("option");
        opt.value = d.udid;
        opt.textContent = `${d.name} (${d.model} · ${d.pairing_state})`;
        if (d.udid === cur) opt.selected = true;
        select.appendChild(opt);
      }
      select.classList.remove("hidden");
      if (!cur && devices[0] && input) {
        input.value = devices[0].udid;
      }
    }
    if (hint) hint.textContent = `Found ${devices.length} paired device${devices.length === 1 ? "" : "s"}. Click Save to store.`;
  } catch (err) {
    if (hint) hint.textContent = `Scan failed: ${err?.message || err}`;
  } finally {
    if (btn) { btn.disabled = false; btn.textContent = "Scan"; }
  }
}

export async function startIosDeploy() {
  const statusEl = document.getElementById("cfgIosDeployStatus");
  const btn = document.getElementById("btnDeployIos");
  if (btn) { btn.disabled = true; btn.textContent = "Starting…"; }
  if (statusEl) statusEl.textContent = "Starting iOS Release build & wireless install…";
  try {
    const r = await fetch(apiUrl("/api/app/local-build/deploy-ios"), {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ reason: "Human-triggered iOS deploy" }),
    });
    if (!r.ok) {
      const msg = await r.text();
      throw new Error(msg || `HTTP ${r.status}`);
    }
    ensureIosPolling();
    await refreshIosDeployStatus();
  } catch (err) {
    if (statusEl) statusEl.textContent = `iOS deploy declined: ${err?.message || err}`;
    if (btn) { btn.disabled = false; btn.textContent = "Deploy iOS"; }
  }
}

function wireIosDeployControls() {
  const toggle = document.getElementById("cfgAutoDeployIosToggle");
  toggle?.addEventListener("click", () => {
    const next = toggle.getAttribute("aria-checked") !== "true";
    toggle.setAttribute("aria-checked", next ? "true" : "false");
  });

  document.getElementById("cfgIosDeviceSelect")?.addEventListener("change", (ev) => {
    const input = document.getElementById("cfgIosDeviceId");
    if (input && ev.target?.value) input.value = ev.target.value;
  });

  document.getElementById("btnScanIosDevices")?.addEventListener("click", () => scanPairedIosDevices());
  document.getElementById("btnDeployIos")?.addEventListener("click", () => startIosDeploy());
  document.getElementById("btnCheckUpdates")?.addEventListener("click", () => refreshIosDeployStatus());
  document.getElementById("btnSaveFullConfig")?.addEventListener("click", () => {
    setTimeout(() => refreshIosDeployStatus(), 400);
  });
  window.addEventListener("subcore:ios-deploy-started", () => {
    ensureIosPolling();
    refreshIosDeployStatus();
  });

  refreshIosDeployStatus();
}

if (document.readyState === "loading") {
  document.addEventListener("DOMContentLoaded", wireIosDeployControls);
} else {
  wireIosDeployControls();
}
