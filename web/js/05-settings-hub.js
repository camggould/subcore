// ── Config File & First-Run Onboarding Flow ──────────────────────────
let cachedHubConfig = null;
let obStepIndex = 0;
let obSelectedProvider = "auto";
let obMockVal = false;
let cfgMockVal = false;
let cfgAllowAgentRebuildVal = false;
const OB_SUBTITLES = [
  "Step 1 of 3 — Name your companion",
  "Step 2 of 3 — Connect a reasoning cortex",
  "Step 3 of 3 — Senses & local environment",
];

function renderDiagnosticsRows(container, diag) {
  if (!container || !diag) return;
  const items = [
    { label: "Antigravity CLI (agy)", ok: !!diag.agy_installed, detail: diag.agy_installed ? "Detected" : "Optional" },
    { label: "OpenAI Codex CLI (codex)", ok: !!diag.codex_installed, detail: diag.codex_installed ? "Detected" : "Optional" },
    { label: "Claude Code CLI (claude)", ok: !!diag.claude_installed, detail: diag.claude_installed ? "Detected" : "Optional" },
    { label: "Apple ~3B Reflex Model", ok: !!diag.apple_fm_available, detail: diag.apple_fm_available ? "On-device macOS" : "Use Ollama URL" },
    { label: "Local Ollama (:11434)", ok: !!diag.ollama_reachable, detail: diag.ollama_reachable ? "Running" : "Not running" },
    { label: "Camera (ffmpeg)", ok: !!diag.ffmpeg_installed, detail: diag.ffmpeg_installed ? "Ready" : "Optional" },
  ];
  container.innerHTML = items.map((it) => `
    <div class="flex items-center justify-between gap-2 py-2 px-3 rounded-xl bg-white/[0.03] border border-white/[0.05] min-w-0">
      <span class="flex items-center gap-2 text-[#d4d8e4] min-w-0 flex-1">
        <span class="w-2 h-2 rounded-full shrink-0 ${it.ok ? "bg-emerald-400" : "bg-[#555768]"}"></span>
        <span class="truncate">${it.label}</span>
      </span>
      <span class="text-[11px] ${it.ok ? "text-emerald-300" : "text-[#7a7c8c]"} shrink-0">${it.detail}</span>
    </div>
  `).join("");
}

function syncObProviderUI() {
  document.querySelectorAll(".ob-prov-btn").forEach((btn) => {
    const active = btn.dataset.obProvider === obSelectedProvider;
    btn.className = active
      ? "ob-prov-btn text-left p-3.5 rounded-2xl border border-sky-400/70 bg-sky-500/[0.10] cursor-pointer space-y-1"
      : "ob-prov-btn text-left p-3.5 rounded-2xl border border-white/[0.09] bg-[#14141d] hover:border-sky-400/40 cursor-pointer space-y-1";
  });
  const apiFields = document.getElementById("obApiFields");
  const presets = document.getElementById("obApiPresets");
  const isCli = obSelectedProvider === "agy" || obSelectedProvider === "codex_cli" || obSelectedProvider === "claude_cli";
  if (apiFields) apiFields.classList.toggle("hidden", isCli);
  if (presets) presets.classList.toggle("hidden", obSelectedProvider !== "openai_compat");
  const urlInp = document.getElementById("obCortexUrl");
  const modelInp = document.getElementById("obCortexModel");
  if (obSelectedProvider === "anthropic") {
    if (urlInp && !urlInp.value) urlInp.placeholder = "https://api.anthropic.com/v1/messages (default)";
    if (modelInp && !modelInp.value) modelInp.placeholder = "claude-sonnet-4-5";
  } else if (obSelectedProvider === "openai_compat") {
    if (urlInp && !urlInp.value) urlInp.placeholder = "https://api.openai.com/v1";
    if (modelInp && !modelInp.value) modelInp.placeholder = "gpt-4o-mini";
  }
}

function setObStep(idx) {
  obStepIndex = Math.max(0, Math.min(2, idx));
  document.querySelectorAll("[data-ob-step]").forEach((el) => {
    el.classList.toggle("hidden", Number(el.dataset.obStep) !== obStepIndex);
  });
  document.querySelectorAll("[data-ob-dot]").forEach((dot) => {
    const i = Number(dot.dataset.obDot);
    dot.className = i === obStepIndex
      ? "w-6 h-1.5 rounded-full bg-sky-400 transition-all"
      : i < obStepIndex
        ? "w-2 h-1.5 rounded-full bg-emerald-400/70 transition-all"
        : "w-2 h-1.5 rounded-full bg-white/15 transition-all";
  });
  const sub = document.getElementById("obStepSubtitle");
  if (sub) sub.textContent = OB_SUBTITLES[obStepIndex] || "";
  const backBtn = document.getElementById("obBackBtn");
  const nextBtn = document.getElementById("obNextBtn");
  if (backBtn) backBtn.classList.toggle("invisible", obStepIndex === 0);
  if (nextBtn) nextBtn.textContent = obStepIndex === 2 ? "Save & Wake Companion" : "Continue";
}

function populateConfigFields(cfg) {
  if (!cfg) return;
  cachedHubConfig = cfg;
  const setVal = (id, v) => { const el = document.getElementById(id); if (el) el.value = v ?? ""; };
  setVal("cfgUserName", cfg.user_name || "");
  setVal("cfgAgentName", cfg.agent_name || "");
  setVal("cfgCortexProvider", cfg.cortex_provider || "auto");
  setVal("cfgCortexModel", cfg.cortex_model || cfg.agy_model || "");
  setVal("cfgCortexUrl", cfg.cortex_api_url || "");
  setVal("cfgCortexKey", "");
  const ck = document.getElementById("cfgCortexKey");
  if (ck) ck.placeholder = cfg.has_cortex_api_key ? "Saved — leave blank to keep current key" : "sk-... (optional for local Ollama / agy)";
  setVal("cfgSmallUrl", cfg.small_llm_url || "");
  setVal("cfgSmallModel", cfg.small_llm_model || "qwen2.5:3b");
  setVal("cfgLat", cfg.latitude != null ? String(cfg.latitude) : "");
  setVal("cfgLon", cfg.longitude != null ? String(cfg.longitude) : "");
  const pl = document.getElementById("cfgPathLabel");
  if (pl && cfg.config_path) {
    pl.textContent = cfg.config_path;
    pl.title = cfg.config_path;
  }
  const verEl = document.getElementById("settingsVersionLabel");
  if (verEl && cfg.app_version) {
    const shaSuffix = cfg.running_git_sha && cfg.running_git_sha !== "unknown" ? ` (${cfg.running_git_sha})` : "";
    verEl.textContent = `Subcore ${cfg.app_version}${shaSuffix}`;
  }
  setVal("cfgLocalRepoPath", cfg.local_repo_path || "");
  setVal("cfgCodesignIdentity", cfg.codesign_identity || "");
  setVal("cfgIosDeviceId", cfg.ios_device_id || "");
  const adIos = document.getElementById("cfgAutoDeployIosToggle");
  if (adIos) adIos.setAttribute("aria-checked", cfg.auto_deploy_ios_on_rebuild ? "true" : "false");
  cfgAllowAgentRebuildVal = !!cfg.allow_agent_rebuild;
  const arb = document.getElementById("cfgAllowAgentRebuildToggle");
  if (arb) arb.setAttribute("aria-checked", cfgAllowAgentRebuildVal ? "true" : "false");
  const sb = document.getElementById("cfgSmallBackendLabel");
  if (sb && cfg.small_llm_backend) sb.textContent = `Active: ${cfg.small_llm_backend}`;
  cfgMockVal = !!cfg.mock_hardware;
  const mt = document.getElementById("cfgMockHardwareToggle");
  if (mt) mt.setAttribute("aria-checked", cfgMockVal ? "true" : "false");
  renderDiagnosticsRows(document.getElementById("cfgDiagnosticsList"), cfg.diagnostics);

  // Sync onboarding fields
  setVal("obUserName", cfg.user_name && cfg.user_name !== "User" ? cfg.user_name : "");
  setVal("obAgentName", cfg.agent_name || "Subcore");
  setVal("obCortexModel", cfg.cortex_model || "");
  setVal("obCortexUrl", cfg.cortex_api_url || "");
  setVal("obCortexKey", "");
  setVal("obLat", cfg.latitude != null ? String(cfg.latitude) : "");
  setVal("obLon", cfg.longitude != null ? String(cfg.longitude) : "");
  obMockVal = !!cfg.mock_hardware;
  const omt = document.getElementById("obMockToggle");
  if (omt) omt.setAttribute("aria-checked", obMockVal ? "true" : "false");
  const agyHint = document.getElementById("obAgyDetectHint");
  if (agyHint && cfg.diagnostics) {
    agyHint.textContent = cfg.diagnostics.agy_installed ? "Detected on this Mac" : "Install agy CLI";
  }
  const codexHint = document.getElementById("obCodexDetectHint");
  if (codexHint && cfg.diagnostics) {
    codexHint.textContent = cfg.diagnostics.codex_installed ? "Detected on this Mac" : "Install codex CLI";
  }
  const claudeHint = document.getElementById("obClaudeDetectHint");
  if (claudeHint && cfg.diagnostics) {
    claudeHint.textContent = cfg.diagnostics.claude_installed ? "Detected on this Mac" : "Install claude CLI";
  }
  if (cfg.cortex_provider && cfg.cortex_provider !== "auto") {
    obSelectedProvider = cfg.cortex_provider;
  } else {
    obSelectedProvider = cfg.diagnostics?.agy_installed
      ? "agy"
      : cfg.diagnostics?.codex_installed
        ? "codex_cli"
        : cfg.diagnostics?.claude_installed
          ? "claude_cli"
          : "openai_compat";
  }
  syncObProviderUI();
  renderDiagnosticsRows(document.getElementById("obDiagnosticsGrid"), cfg.diagnostics);
}

async function loadHubConfig(autoShowOnboarding = false) {
  try {
    const r = await fetch(resolveHubAssetUrl("/api/config"));
    if (!r.ok) return null;
    const cfg = await r.json();
    populateConfigFields(cfg);
    if (autoShowOnboarding && !cfg.onboarding_completed && !localStorage.getItem("subcore_onboarding_dismissed")) {
      openOnboardingModal();
    }
    return cfg;
  } catch (_) {
    return null;
  }
}

function openOnboardingModal() {
  document.getElementById("settingsModal")?.classList.add("hidden");
  setObStep(0);
  document.getElementById("onboardingModal")?.classList.remove("hidden");
}

document.getElementById("btnOpenOnboardingFromSettings")?.addEventListener("click", () => {
  openOnboardingModal();
});
document.getElementById("obSkipBtn")?.addEventListener("click", async () => {
  localStorage.setItem("subcore_onboarding_dismissed", "1");
  document.getElementById("onboardingModal")?.classList.add("hidden");
  try {
    await fetch(resolveHubAssetUrl("/api/config"), {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ onboarding_completed: true }),
    });
  } catch (_) {}
});
document.getElementById("obBackBtn")?.addEventListener("click", () => setObStep(obStepIndex - 1));
document.getElementById("obNextBtn")?.addEventListener("click", async () => {
  if (obStepIndex < 2) {
    setObStep(obStepIndex + 1);
    return;
  }
  const nextBtn = document.getElementById("obNextBtn");
  const errEl = document.getElementById("obSaveError");
  if (errEl) errEl.classList.add("hidden");
  if (nextBtn) { nextBtn.disabled = true; nextBtn.textContent = "Saving…"; }
  try {
    const latRaw = (document.getElementById("obLat")?.value || "").trim();
    const lonRaw = (document.getElementById("obLon")?.value || "").trim();
    const payload = {
      onboarding_completed: true,
      user_name: (document.getElementById("obUserName")?.value || "").trim() || "User",
      agent_name: (document.getElementById("obAgentName")?.value || "").trim() || "Subcore",
      cortex_provider: obSelectedProvider,
      cortex_model: (document.getElementById("obCortexModel")?.value || "").trim(),
      cortex_api_url: (document.getElementById("obCortexUrl")?.value || "").trim(),
      cortex_api_key: (document.getElementById("obCortexKey")?.value || "").trim(),
      mock_hardware: false,
    };
    if (latRaw && !Number.isNaN(Number(latRaw))) payload.latitude = Number(latRaw);
    if (lonRaw && !Number.isNaN(Number(lonRaw))) payload.longitude = Number(lonRaw);
    const r = await fetch(resolveHubAssetUrl("/api/config"), {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify(payload),
    });
    if (!r.ok) throw new Error(await r.text());
    const saved = await r.json();
    populateConfigFields(saved);
    localStorage.setItem("subcore_onboarding_dismissed", "1");
    document.getElementById("onboardingModal")?.classList.add("hidden");
    refreshSnapshot();
  } catch (e) {
    if (errEl) {
      errEl.textContent = `Could not save config: ${e.message || e}`;
      errEl.classList.remove("hidden");
    }
  } finally {
    if (nextBtn) { nextBtn.disabled = false; nextBtn.textContent = "Save & Wake Companion"; }
  }
});

document.querySelectorAll(".ob-prov-btn").forEach((btn) => {
  btn.addEventListener("click", () => {
    obSelectedProvider = btn.dataset.obProvider || "auto";
    syncObProviderUI();
  });
});
document.querySelectorAll("[data-ob-preset]").forEach((btn) => {
  btn.addEventListener("click", () => {
    const p = btn.dataset.obPreset;
    const url = document.getElementById("obCortexUrl");
    const model = document.getElementById("obCortexModel");
    if (p === "openai") {
      if (url) url.value = "https://api.openai.com/v1";
      if (model) model.value = "gpt-4o-mini";
    } else if (p === "openrouter") {
      if (url) url.value = "https://openrouter.ai/api/v1";
      if (model) model.value = "anthropic/claude-sonnet-4";
    } else if (p === "ollama") {
      if (url) url.value = "http://127.0.0.1:11434/v1";
      if (model) model.value = "qwen2.5:7b";
    }
  });
});
document.getElementById("obMockToggle")?.addEventListener("click", () => {
  obMockVal = !obMockVal;
  document.getElementById("obMockToggle")?.setAttribute("aria-checked", obMockVal ? "true" : "false");
});
document.getElementById("cfgMockHardwareToggle")?.addEventListener("click", () => {
  cfgMockVal = !cfgMockVal;
  document.getElementById("cfgMockHardwareToggle")?.setAttribute("aria-checked", cfgMockVal ? "true" : "false");
});

async function runCortexTest(payload, statusEl, isBanner = false) {
  if (!statusEl) return;
  statusEl.classList.remove("hidden");
  statusEl.textContent = "Testing connection…";
  if (isBanner) {
    statusEl.className = "text-[12px] rounded-xl px-3.5 py-2 border border-white/10 bg-white/[0.03] text-[#c8ccd8] break-words";
  } else {
    statusEl.className = "text-[12px] text-[#94a3b8] break-words";
  }
  try {
    const r = await fetch(resolveHubAssetUrl("/api/config/test-cortex"), {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify(payload),
    });
    const res = await r.json();
    if (res.ok) {
      statusEl.textContent = `Connected via ${res.provider} (${res.latency_ms} ms)`;
      statusEl.className = isBanner
        ? "text-[12px] rounded-xl px-3.5 py-2 border border-emerald-400/30 bg-emerald-500/10 text-emerald-300 break-words"
        : "text-[12px] text-emerald-300 break-words";
    } else {
      statusEl.textContent = res.error || "Connection failed";
      statusEl.className = isBanner
        ? "text-[12px] rounded-xl px-3.5 py-2 border border-rose-400/30 bg-rose-500/10 text-rose-300 break-words"
        : "text-[12px] text-rose-300 break-words";
    }
  } catch (e) {
    statusEl.textContent = `Test failed: ${e.message || e}`;
  }
}

document.getElementById("obTestCortexBtn")?.addEventListener("click", () => {
  runCortexTest({
    cortex_provider: obSelectedProvider,
    cortex_model: (document.getElementById("obCortexModel")?.value || "").trim(),
    cortex_api_url: (document.getElementById("obCortexUrl")?.value || "").trim(),
    cortex_api_key: (document.getElementById("obCortexKey")?.value || "").trim(),
  }, document.getElementById("obTestCortexStatus"), false);
});
document.getElementById("btnCfgTestCortex")?.addEventListener("click", () => {
  runCortexTest({
    cortex_provider: document.getElementById("cfgCortexProvider")?.value || "auto",
    cortex_model: (document.getElementById("cfgCortexModel")?.value || "").trim(),
    cortex_api_url: (document.getElementById("cfgCortexUrl")?.value || "").trim(),
    cortex_api_key: (document.getElementById("cfgCortexKey")?.value || "").trim(),
  }, document.getElementById("cfgCortexTestResult"), true);
});

document.getElementById("btnSaveFullConfig")?.addEventListener("click", async () => {
  const btn = document.getElementById("btnSaveFullConfig");
  const fb = document.getElementById("cfgSaveFeedback");
  if (btn) { btn.disabled = true; btn.textContent = "Saving…"; }
  try {
    const latRaw = (document.getElementById("cfgLat")?.value || "").trim();
    const lonRaw = (document.getElementById("cfgLon")?.value || "").trim();
    const payload = {
      onboarding_completed: true,
      user_name: (document.getElementById("cfgUserName")?.value || "").trim(),
      agent_name: (document.getElementById("cfgAgentName")?.value || "").trim(),
      cortex_provider: document.getElementById("cfgCortexProvider")?.value || "auto",
      cortex_model: (document.getElementById("cfgCortexModel")?.value || "").trim(),
      cortex_api_url: (document.getElementById("cfgCortexUrl")?.value || "").trim(),
      cortex_api_key: (document.getElementById("cfgCortexKey")?.value || "").trim(),
      small_llm_url: (document.getElementById("cfgSmallUrl")?.value || "").trim(),
      small_llm_model: (document.getElementById("cfgSmallModel")?.value || "").trim(),
      mock_hardware: cfgMockVal,
      local_repo_path: (document.getElementById("cfgLocalRepoPath")?.value || "").trim(),
      codesign_identity: (document.getElementById("cfgCodesignIdentity")?.value || "").trim(),
      allow_agent_rebuild: cfgAllowAgentRebuildVal,
      ios_device_id: (document.getElementById("cfgIosDeviceId")?.value || "").trim(),
      auto_deploy_ios_on_rebuild: document.getElementById("cfgAutoDeployIosToggle")?.getAttribute("aria-checked") === "true",
    };
    if (latRaw && !Number.isNaN(Number(latRaw))) payload.latitude = Number(latRaw);
    if (lonRaw && !Number.isNaN(Number(lonRaw))) payload.longitude = Number(lonRaw);
    const r = await fetch(resolveHubAssetUrl("/api/config"), {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify(payload),
    });
    if (!r.ok) throw new Error(await r.text());
    const saved = await r.json();
    populateConfigFields(saved);
    checkLocalBuildStatus(true);
    if (fb) {
      fb.textContent = "Saved to ./data/subcore.config.json — active immediately.";
      fb.classList.remove("hidden");
      setTimeout(() => fb.classList.add("hidden"), 3500);
    }
    refreshSnapshot();
  } catch (e) {
    if (fb) {
      fb.textContent = `Save failed: ${e.message || e}`;
      fb.classList.remove("hidden");
    }
  } finally {
    if (btn) { btn.disabled = false; btn.textContent = "Save Changes"; }
  }
});

// ── Global Stage + Multi-Agent Rail + Apple-Style Hub Canvas + Repeatable Connection State Machine ──
const HUB_WIDGET_DEFS = [
  { id: "screen_time", label: "Screen Time", desc: "Activity timeline", group: "Core", connKey: null, defW: 6, defH: 8 },
  { id: "resonance", label: "Resonance & Drives", desc: "Mood & chemical tide", group: "Core", connKey: null, defW: 6, defH: 5 },
  { id: "mind_field", label: "Mind Field", desc: "Live pattern fabric", group: "Core", connKey: null, defW: 6, defH: 7 },
  { id: "sandboxes", label: "Sandboxes", desc: "Interactive workspaces", group: "Core", connKey: null, defW: 6, defH: 4 },
  { id: "bluesky", label: "Bluesky", desc: "Social feed & stats", group: "Connections", connKey: "bluesky", defW: 6, defH: 5 },
  { id: "apple_music", label: "Apple Music", desc: "Curated rotation", group: "Connections", connKey: "apple_music", defW: 6, defH: 5 },
  { id: "discoveries", label: "Discoveries", desc: "Latest web reads", group: "Connections", connKey: "web_discovery", defW: 6, defH: 5 },
];

const TAB_GRID_SPECS = {
  overview: {
    gridId: "hubWidgetsGrid",
    removable: true,
    serverSynced: true,
    defs: HUB_WIDGET_DEFS,
    defaultLayout: [
      { id: "screen_time", x: 0, y: 0, w: 6, h: 8 },
      { id: "resonance", x: 6, y: 0, w: 6, h: 5 },
      { id: "bluesky", x: 6, y: 5, w: 6, h: 5 },
      { id: "mind_field", x: 0, y: 8, w: 6, h: 7 },
      { id: "apple_music", x: 6, y: 10, w: 6, h: 5 },
    ],
  },
  inner: {
    gridId: "mindWidgetsGrid",
    removable: false,
    serverSynced: false,
    defs: [
      { id: "obsessions", connKey: null, defW: 6, defH: 5 },
      { id: "vitality", connKey: null, defW: 6, defH: 5 },
      { id: "horizon", connKey: null, defW: 6, defH: 4 },
      { id: "skills", connKey: null, defW: 6, defH: 4 },
      { id: "people", connKey: null, defW: 6, defH: 4 },
      { id: "rem", connKey: null, defW: 6, defH: 4 },
      { id: "thoughts", connKey: null, defW: 6, defH: 4 },
      { id: "actions", connKey: null, defW: 6, defH: 4 },
    ],
    defaultLayout: [
      { id: "obsessions", x: 0, y: 0, w: 6, h: 5 },
      { id: "vitality", x: 6, y: 0, w: 6, h: 5 },
      { id: "horizon", x: 0, y: 5, w: 6, h: 4 },
      { id: "skills", x: 6, y: 5, w: 6, h: 4 },
      { id: "people", x: 0, y: 9, w: 6, h: 4 },
      { id: "rem", x: 6, y: 9, w: 6, h: 4 },
      { id: "thoughts", x: 0, y: 13, w: 6, h: 4 },
      { id: "actions", x: 6, y: 13, w: 6, h: 4 },
    ],
  },
  world: {
    gridId: "worldWidgetsGrid",
    removable: false,
    serverSynced: false,
    defs: [
      { id: "bluesky", connKey: "bluesky", defW: 6, defH: 5 },
      { id: "music", connKey: "apple_music", defW: 6, defH: 5 },
      { id: "news", connKey: "web_discovery", defW: 12, defH: 6 },
      { id: "building", connKey: "creative_builds", defW: 12, defH: 4 },
    ],
    defaultLayout: [
      { id: "bluesky", x: 0, y: 0, w: 6, h: 5 },
      { id: "music", x: 6, y: 0, w: 6, h: 5 },
      { id: "news", x: 0, y: 5, w: 12, h: 6 },
      { id: "building", x: 0, y: 11, w: 12, h: 4 },
    ],
  },
  home: {
    gridId: "vibeWidgetsGrid",
    removable: false,
    serverSynced: false,
    defs: [
      { id: "vibe_hero", connKey: null, defW: 6, defH: 6 },
      { id: "vibe_spectrum", connKey: null, defW: 6, defH: 6 },
      { id: "physiology", connKey: "physiology", defW: 6, defH: 10 },
      { id: "room_lights", connKey: "room_lights", defW: 6, defH: 4 },
      { id: "vision", connKey: "ambient_vision", defW: 6, defH: 4 },
      { id: "soundscape", connKey: "ambient_soundscape", defW: 6, defH: 4 },
    ],
    defaultLayout: [
      { id: "vibe_hero", x: 0, y: 0, w: 6, h: 6 },
      { id: "physiology", x: 6, y: 0, w: 6, h: 10 },
      { id: "vibe_spectrum", x: 0, y: 6, w: 6, h: 6 },
      { id: "room_lights", x: 6, y: 10, w: 6, h: 4 },
      { id: "vision", x: 0, y: 12, w: 6, h: 4 },
      { id: "soundscape", x: 6, y: 14, w: 6, h: 4 },
    ],
  },
  sandboxes: {
    gridId: "sandboxCardsGrid",
    removable: false,
    serverSynced: false,
    dynamic: true,
    defs: [],
    defaultLayout: [],
  },
};

const HUB_GRID_COLS = 12;
const HUB_ROW_PX = 44;
const HUB_GAP_PX = 14;
const HUB_ROW_STRIDE = HUB_ROW_PX + HUB_GAP_PX;

let globalStage = "agent"; // "agent" | "connections" | "backchannel"
let bcLastSeenId = Number(localStorage.getItem("subcore_bc_seen_id") || "0");
let bcAutoReply = true;
let bcMessagesCache = [];
let bcParticipantsCache = [];
let hubEditMode = false;
let hubPointerInteraction = null;
let cachedAgentsList = [];
let cachedConnectionsState = null;
let cachedConnectionItems = [];
let cachedHubLayout = TAB_GRID_SPECS.overview.defaultLayout.map((p) => ({ ...p }));
const cachedTabLayouts = {};
let activeSetupConnId = null;
let newAgentPreset = "researcher";
let newAgentAccent = "#38bdf8";

let bcRailWasHidden = null;

function setGlobalStage(stage) {
  const prevStage = globalStage;
  globalStage = stage === "connections" ? "connections" : stage === "backchannel" ? "backchannel" : "agent";
  const isBc = globalStage === "backchannel";
  if (document.getElementById("inboxShell")) {
    if (globalStage === "connections") {
      setHubEditMode(false);
      loadConnectionsAndWidgets();
      document.dispatchEvent(new Event("subcore:open-connections"));
    } else if (isBc) {
      setHubEditMode(false);
      if (typeof renderBackchannelView === "function") renderBackchannelView(true);
    }
    return;
  }
  document.getElementById("agentStageContainer")?.classList.toggle("hidden", globalStage !== "agent");
  document.getElementById("connectionsStageView")?.classList.toggle("hidden", globalStage !== "connections");
  document.getElementById("backchannelStageView")?.classList.toggle("hidden", !isBc);
  document.getElementById("headerAgentIdentity")?.classList.toggle("hidden", isBc);
  const bcHeaderCtx = document.getElementById("headerBackchannelContext");
  if (bcHeaderCtx) {
    bcHeaderCtx.classList.toggle("hidden", !isBc);
    bcHeaderCtx.classList.toggle("flex", isBc);
  }

  // Give the global Backchannel room the full viewport width & height (hide the 1-on-1 agent chat rail)
  const ws = document.getElementById("hubWorkspace");
  const rightRail = document.getElementById("leftSidebar");
  if (ws) {
    if (isBc) ws.classList.remove("hidden");
    ws.classList.toggle("is-backchannel-mode", isBc);
  }
  if (rightRail) {
    if (isBc && prevStage !== "backchannel") {
      bcRailWasHidden = rightRail.classList.contains("hidden");
      rightRail.classList.add("hidden");
    } else if (!isBc && prevStage === "backchannel") {
      rightRail.classList.toggle("hidden", Boolean(bcRailWasHidden));
      bcRailWasHidden = null;
    }
    syncSidebarToggleStyle();
  }
  document.getElementById("sidebarToggleBtn")?.classList.toggle("hidden", isBc);

  const connBtn = document.getElementById("railConnectionsBtn");
  if (connBtn) {
    connBtn.className = globalStage === "connections"
      ? "w-full py-2 rounded-xl flex flex-col items-center justify-center gap-1 bg-[#1b1b26] text-[#f4f4f6] cursor-pointer transition-colors"
      : "w-full py-2 rounded-xl flex flex-col items-center justify-center gap-1 text-[#7a7a85] hover:text-[#e4e4e7] hover:bg-white/[0.05] cursor-pointer transition-colors";
  }
  const bcBtn = document.getElementById("railBackchannelBtn");
  if (bcBtn) {
    bcBtn.className = globalStage === "backchannel"
      ? "relative w-full py-2 rounded-xl flex flex-col items-center justify-center gap-1 bg-[#1b1b26] text-[#f4f4f6] cursor-pointer transition-colors"
      : "relative w-full py-2 rounded-xl flex flex-col items-center justify-center gap-1 text-[#7a7a85] hover:text-[#e4e4e7] hover:bg-white/[0.05] cursor-pointer transition-colors";
  }
  renderAgentRail();
  if (globalStage === "connections") {
    setHubEditMode(false);
    loadConnectionsAndWidgets();
  } else if (globalStage === "backchannel") {
    setHubEditMode(false);
    if (typeof renderBackchannelView === "function") renderBackchannelView(true);
    loadBackchannel(true);
  }
}

function hubRectsOverlap(a, b) {
  return a.x < b.x + b.w && a.x + a.w > b.x && a.y < b.y + b.h && a.y + a.h > b.y;
}

function tabLayoutStorageKey(tabName) {
  return `subcore_tab_layout_${activeAgentId || "primary"}_${tabName}`;
}

function getTabDefs(tabName) {
  const spec = TAB_GRID_SPECS[tabName];
  if (!spec) return [];
  if (spec.dynamic && tabName === "sandboxes") {
    return (registeredSandboxes || []).map((sb) => ({
      id: sb.id,
      connKey: null,
      defW: 6,
      defH: 4,
    }));
  }
  return spec.defs || [];
}

function getTabDefaultLayout(tabName) {
  const spec = TAB_GRID_SPECS[tabName];
  if (!spec) return [];
  if (spec.dynamic && tabName === "sandboxes") {
    return (registeredSandboxes || []).map((sb, i) => ({
      id: sb.id,
      x: (i % 2) * 6,
      y: Math.floor(i / 2) * 4,
      w: 6,
      h: 4,
    }));
  }
  return spec.defaultLayout.map((p) => ({ ...p }));
}

function normalizeTabLayout(tabName, rawList) {
  const defs = getTabDefs(tabName);
  const spec = TAB_GRID_SPECS[tabName];
  const defById = new Map(defs.map((d) => [d.id, d]));
  const items = (Array.isArray(rawList) ? rawList : [])
    .map((p) => {
      const def = defById.get(p.id);
      if (!def) return null;
      const w = Number.isFinite(Number(p.w)) && Number(p.w) >= 4
        ? Math.min(HUB_GRID_COLS, Math.max(4, Math.round(Number(p.w))))
        : (p.size === "full" ? 12 : def.defW);
      const h = Number.isFinite(Number(p.h)) && Number(p.h) >= 3
        ? Math.min(16, Math.max(3, Math.round(Number(p.h))))
        : def.defH;
      const x = Math.min(HUB_GRID_COLS - w, Math.max(0, Math.round(Number(p.x) || 0)));
      const y = Math.max(0, Math.round(Number(p.y) || 0));
      return { id: p.id, x, y, w, h };
    })
    .filter(Boolean);

  if (!spec?.removable) {
    const present = new Set(items.map((p) => p.id));
    let maxY = items.reduce((acc, p) => Math.max(acc, p.y + p.h), 0);
    for (const def of defs) {
      if (!present.has(def.id)) {
        const fallback = spec.defaultLayout.find((d) => d.id === def.id);
        items.push(fallback ? { ...fallback, y: Math.max(fallback.y, maxY) } : { id: def.id, x: 0, y: maxY, w: def.defW, h: def.defH });
        maxY += def.defH;
      }
    }
  }
  if (!items.length) return compactHubLayout(getTabDefaultLayout(tabName), null);
  return compactHubLayout(items, null);
}

function normalizeClientLayout(rawList) {
  return normalizeTabLayout("overview", rawList);
}

function getTabLayout(tabName) {
  if (tabName === "overview") return cachedHubLayout;
  const cacheKey = `${activeAgentId}:${tabName}`;
  if (cachedTabLayouts[cacheKey] && !TAB_GRID_SPECS[tabName]?.dynamic) {
    return cachedTabLayouts[cacheKey];
  }
  let stored = null;
  try {
    const raw = localStorage.getItem(tabLayoutStorageKey(tabName));
    if (raw) stored = JSON.parse(raw);
  } catch {}
  const resolved = stored ? normalizeTabLayout(tabName, stored) : compactHubLayout(getTabDefaultLayout(tabName), null);
  cachedTabLayouts[cacheKey] = resolved;
  return resolved;
}

function saveTabLayout(tabName, layoutList) {
  const clean = compactHubLayout(layoutList, null);
  if (tabName === "overview") {
    cachedHubLayout = clean;
    saveConnectionsAndWidgets({ hub_layout: clean });
    return;
  }
  const cacheKey = `${activeAgentId}:${tabName}`;
  cachedTabLayouts[cacheKey] = clean;
  try {
    localStorage.setItem(tabLayoutStorageKey(tabName), JSON.stringify(clean));
  } catch {}
}

// 2D collision resolution + vertical gravity compaction: closes every vertical gap automatically!
function compactHubLayout(layout, pinnedId = null) {
  const items = layout.map((p) => ({ ...p }));
  const pinned = pinnedId ? items.find((p) => p.id === pinnedId) : null;
  if (pinned) {
    pinned.w = Math.min(HUB_GRID_COLS, Math.max(4, pinned.w));
    pinned.h = Math.min(16, Math.max(3, pinned.h));
    pinned.x = Math.min(HUB_GRID_COLS - pinned.w, Math.max(0, pinned.x));
    pinned.y = Math.max(0, pinned.y);
  }

  const others = items
    .filter((p) => p.id !== pinnedId)
    .sort((a, b) => (a.y - b.y) || (a.x - b.x));

  const placed = [];
  if (pinned) placed.push(pinned);

  for (const item of others) {
    let bestY = 0;
    while (true) {
      const candidate = { ...item, y: bestY };
      const blocker = placed.find((o) => hubRectsOverlap(candidate, o));
      if (!blocker) {
        item.y = bestY;
        break;
      }
      bestY = blocker.y + blocker.h;
    }
    placed.push(item);
  }

  if (pinned) {
    let testY = pinned.y;
    while (testY > 0) {
      const above = { ...pinned, y: testY - 1 };
      if (placed.some((o) => o.id !== pinned.id && hubRectsOverlap(above, o))) break;
      testY -= 1;
    }
    pinned.y = testY;
  }

  return placed.sort((a, b) => (a.y - b.y) || (a.x - b.x));
}

function showTabSnapGhost(tabName, p) {
  const spec = TAB_GRID_SPECS[tabName];
  const grid = spec ? document.getElementById(spec.gridId) : null;
  const ghost = grid?.querySelector(".hub-snap-ghost");
  if (!ghost) return;
  if (!p) {
    ghost.classList.add("hidden");
    return;
  }
  ghost.classList.remove("hidden");
  ghost.style.gridColumn = `${p.x + 1} / span ${p.w}`;
  ghost.style.gridRow = `${p.y + 1} / span ${p.h}`;
}

function applyTabGridPositions(tabName, layoutList, activeDragId = null) {
  const spec = TAB_GRID_SPECS[tabName];
  if (!spec) return;
  const grid = document.getElementById(spec.gridId);
  if (!grid) return;
  const conns = cachedConnectionsState || {};
  const isEnabled = (k) => conns[k]?.enabled !== false;
  const defs = getTabDefs(tabName);
  const defById = new Map(defs.map((d) => [d.id, d]));

  // Compact only visible cards so disabled connections never leave empty vertical holes!
  const visibleItems = layoutList.filter((p) => {
    const def = defById.get(p.id);
    return def && (!def.connKey || isEnabled(def.connKey));
  });
  const compactedVisible = compactHubLayout(visibleItems, activeDragId);
  const map = new Map(compactedVisible.map((p) => [p.id, p]));

  for (const def of defs) {
    const el = grid.querySelector(`[data-grid-widget="${CSS.escape(def.id)}"]`);
    if (!el) continue;
    const p = map.get(def.id);
    const show = Boolean(p);
    el.classList.toggle("hidden", !show);
    if (show) {
      if (def.id !== activeDragId) {
        el.style.gridColumn = `${p.x + 1} / span ${p.w}`;
        el.style.gridRow = `${p.y + 1} / span ${p.h}`;
      }
      el.style.order = String(p.y * HUB_GRID_COLS + p.x);
    }
  }
}

function ensureTabWidgetEditOverlays(tabName) {
  const spec = TAB_GRID_SPECS[tabName];
  if (!spec) return;
  const grid = document.getElementById(spec.gridId);
  if (!grid) return;
  grid.querySelectorAll("[data-grid-widget]").forEach((card) => {
    const wid = card.dataset.gridWidget;
    if (card.dataset.gridWired === "1") return;
    card.dataset.gridWired = "1";

    const bar = document.createElement("div");
    bar.className = "hub-widget-edit-bar absolute top-2.5 right-2.5 z-30 items-center gap-1 px-1.5 py-1 rounded-xl bg-[#0b0b12]/95 border border-sky-400/35 shadow-lg";
    bar.innerHTML = spec.removable
      ? `<span class="px-1 text-[11px] text-sky-300/80 select-none" title="Drag to move">⋮⋮</span>
         <button type="button" data-wid-remove="${escapeHtml(wid)}" title="Remove widget" class="w-5 h-5 rounded-md bg-rose-500/18 hover:bg-rose-500/35 text-rose-200 text-[12px] leading-none flex items-center justify-center cursor-pointer">×</button>`
      : `<span class="px-1.5 text-[11px] text-sky-300/80 select-none" title="Drag to move">⋮⋮</span>`;
    card.appendChild(bar);

    const handle = document.createElement("div");
    handle.className = "hub-resize-handle";
    handle.title = "Drag corner to resize";
    handle.innerHTML = `<svg width="12" height="12" viewBox="0 0 12 12" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round"><path d="M11 5L5 11M11 9L9 11"/></svg>`;
    card.appendChild(handle);

    if (spec.removable) {
      bar.querySelector("[data-wid-remove]")?.addEventListener("pointerdown", (e) => e.stopPropagation());
      bar.querySelector("[data-wid-remove]")?.addEventListener("click", (e) => {
        e.stopPropagation();
        const curLayout = getTabLayout(tabName);
        if (curLayout.length <= 1) return;
        const next = compactHubLayout(curLayout.filter((p) => p.id !== wid), null);
        applyTabGridPositions(tabName, next);
        saveTabLayout(tabName, next);
      });
    }

    handle.addEventListener("pointerdown", (e) => {
      if (!hubEditMode) return;
      e.preventDefault();
      e.stopPropagation();
      const curLayout = getTabLayout(tabName);
      const cur = curLayout.find((p) => p.id === wid);
      if (!cur) return;
      const rect = grid.getBoundingClientRect();
      const colStride = (rect.width + HUB_GAP_PX) / HUB_GRID_COLS;
      handle.setPointerCapture(e.pointerId);
      card.classList.add("hub-resizing");
      hubPointerInteraction = {
        mode: "resize",
        tabName,
        wid,
        pointerId: e.pointerId,
        startX: e.clientX,
        startY: e.clientY,
        orig: { ...cur },
        baseLayout: curLayout.map((p) => ({ ...p })),
        colStride,
        preview: curLayout.map((p) => ({ ...p })),
      };
      showTabSnapGhost(tabName, cur);
    });

    handle.addEventListener("pointermove", (e) => {
      const st = hubPointerInteraction;
      if (!st || st.mode !== "resize" || st.wid !== wid || st.tabName !== tabName) return;
      e.preventDefault();
      const dx = e.clientX - st.startX;
      const dy = e.clientY - st.startY;
      const nextW = Math.min(HUB_GRID_COLS - st.orig.x, Math.max(4, st.orig.w + Math.round(dx / st.colStride)));
      const nextH = Math.min(16, Math.max(3, st.orig.h + Math.round(dy / HUB_ROW_STRIDE)));
      const updated = st.baseLayout.map((p) => (p.id === wid ? { ...p, w: nextW, h: nextH } : { ...p }));
      const resolved = compactHubLayout(updated, wid);
      st.preview = resolved;
      const pinned = resolved.find((p) => p.id === wid);
      showTabSnapGhost(tabName, pinned);
      applyTabGridPositions(tabName, resolved, null);
    });

    const finishResize = (e) => {
      const st = hubPointerInteraction;
      if (!st || st.mode !== "resize" || st.wid !== wid || st.tabName !== tabName) return;
      try { handle.releasePointerCapture(e.pointerId); } catch {}
      card.classList.remove("hub-resizing");
      showTabSnapGhost(tabName, null);
      const finalLayout = st.preview || st.baseLayout;
      hubPointerInteraction = null;
      applyTabGridPositions(tabName, finalLayout);
      saveTabLayout(tabName, finalLayout);
    };
    handle.addEventListener("pointerup", finishResize);
    handle.addEventListener("pointercancel", finishResize);

    card.addEventListener("pointerdown", (e) => {
      if (!hubEditMode) return;
      if (e.target.closest(".hub-resize-handle") || e.target.closest("[data-wid-remove]")) return;
      const curLayout = getTabLayout(tabName);
      const cur = curLayout.find((p) => p.id === wid);
      if (!cur) return;
      e.preventDefault();
      const rect = grid.getBoundingClientRect();
      const colStride = (rect.width + HUB_GAP_PX) / HUB_GRID_COLS;
      card.setPointerCapture(e.pointerId);
      card.classList.add("hub-dragging");
      hubPointerInteraction = {
        mode: "move",
        tabName,
        wid,
        pointerId: e.pointerId,
        startX: e.clientX,
        startY: e.clientY,
        orig: { ...cur },
        baseLayout: curLayout.map((p) => ({ ...p })),
        colStride,
        preview: curLayout.map((p) => ({ ...p })),
      };
      showTabSnapGhost(tabName, cur);
    });

    card.addEventListener("pointermove", (e) => {
      const st = hubPointerInteraction;
      if (!st || st.mode !== "move" || st.wid !== wid || st.tabName !== tabName) return;
      e.preventDefault();
      const dx = e.clientX - st.startX;
      const dy = e.clientY - st.startY;
      card.style.transform = `translate3d(${dx}px, ${dy}px, 0)`;
      const targetX = Math.min(HUB_GRID_COLS - st.orig.w, Math.max(0, st.orig.x + Math.round(dx / st.colStride)));
      const targetY = Math.max(0, st.orig.y + Math.round(dy / HUB_ROW_STRIDE));
      const updated = st.baseLayout.map((p) => (p.id === wid ? { ...p, x: targetX, y: targetY } : { ...p }));
      const resolved = compactHubLayout(updated, wid);
      st.preview = resolved;
      const pinned = resolved.find((p) => p.id === wid);
      showTabSnapGhost(tabName, pinned);
      applyTabGridPositions(tabName, resolved, wid);
    });

    const finishMove = (e) => {
      const st = hubPointerInteraction;
      if (!st || st.mode !== "move" || st.wid !== wid || st.tabName !== tabName) return;
      try { card.releasePointerCapture(e.pointerId); } catch {}
      card.classList.remove("hub-dragging");
      card.style.transform = "";
      showTabSnapGhost(tabName, null);
      const finalLayout = st.preview || st.baseLayout;
      hubPointerInteraction = null;
      applyTabGridPositions(tabName, finalLayout);
      saveTabLayout(tabName, finalLayout);
    };
    card.addEventListener("pointerup", finishMove);
    card.addEventListener("pointercancel", finishMove);
  });
}

function applyTabGridLayout(tabName) {
  if (!TAB_GRID_SPECS[tabName]) return;
  ensureTabWidgetEditOverlays(tabName);
  applyTabGridPositions(tabName, getTabLayout(tabName));
}

function isActiveTabCustomizable() {
  if (globalStage !== "agent") return false;
  if (activeHubTab === "overview" || activeHubTab === "home") return true;
  if (activeHubTab === "inner") return activeMindSubtab === "overview";
  if (activeHubTab === "world") return !activeWorldSubtab;
  if (activeHubTab === "sandboxes") return activeSandboxViewMode === "grid" && (registeredSandboxes || []).length > 0;
  return false;
}

function updateCustomizeToolbarVisibility() {
  const canEdit = isActiveTabCustomizable();
  document.getElementById("hubEditToolbar")?.classList.toggle("hidden", !canEdit);
  if (!canEdit && hubEditMode) {
    setHubEditMode(false);
  }
}

function setHubEditMode(on) {
  hubEditMode = Boolean(on) && isActiveTabCustomizable();
  for (const [tabKey, spec] of Object.entries(TAB_GRID_SPECS)) {
    const grid = document.getElementById(spec.gridId);
    if (!grid) continue;
    const isTarget = hubEditMode && tabKey === activeHubTab;
    if (isTarget) ensureTabWidgetEditOverlays(tabKey);
    grid.classList.toggle("hub-edit-mode", isTarget);
    if (!isTarget) showTabSnapGhost(tabKey, null);
  }
  document.getElementById("btnHubCustomize")?.classList.toggle("hidden", hubEditMode);
  document.getElementById("btnHubAddWidget")?.classList.toggle("hidden", !hubEditMode || activeHubTab !== "overview");
  document.getElementById("btnHubResetLayout")?.classList.toggle("hidden", !hubEditMode);
  document.getElementById("btnHubEditDone")?.classList.toggle("hidden", !hubEditMode);
  document.getElementById("hubEditHint")?.classList.toggle("hidden", !hubEditMode);
  const activeAg = cachedAgentsList.find((a) => a.id === activeAgentId);
  document.getElementById("btnRemoveActiveAgentInline")?.classList.toggle("hidden", !hubEditMode || !activeAg || activeAg.is_primary);
}

function applyConnectionsAndWidgets() {
  for (const tabName of Object.keys(TAB_GRID_SPECS)) {
    applyTabGridLayout(tabName);
  }
  updateCustomizeToolbarVisibility();
}

function renderWidgetGallery() {
  const list = document.getElementById("widgetGalleryList");
  if (!list) return;
  const placedIds = new Set(cachedHubLayout.map((p) => p.id));
  const itemById = new Map(cachedConnectionItems.map((it) => [it.id, it]));

  list.innerHTML = HUB_WIDGET_DEFS.map((def) => {
    const placed = placedIds.has(def.id);
    const connItem = def.connKey ? itemById.get(def.connKey) : null;
    const needsSetup = Boolean(connItem && (!connItem.enabled || !connItem.configured));
    let actionHtml = "";
    if (placed && !needsSetup) {
      actionHtml = `<span class="text-[11px] font-medium text-emerald-300/90">Added</span>`;
    } else if (needsSetup) {
      actionHtml = `<button type="button" data-gal-setup="${def.connKey}" class="ui-btn text-[11.5px] py-1 px-2.5 text-amber-200 border-amber-400/30">Set up →</button>`;
    } else {
      actionHtml = `<button type="button" data-gal-add="${def.id}" class="ui-btn ui-btn-accent text-[11.5px] py-1 px-2.5">+ Add</button>`;
    }
    return `
      <div class="rounded-xl bg-[#16161f] border border-white/[0.07] p-3.5 flex items-center justify-between gap-3">
        <div class="min-w-0">
          <div class="text-[13px] font-semibold text-[#f0f0f2] truncate">${def.label}</div>
          <div class="text-[11px] text-[#7c8090] truncate mt-0.5">${def.desc}</div>
        </div>
        <div class="shrink-0">${actionHtml}</div>
      </div>`;
  }).join("");

  list.querySelectorAll("[data-gal-add]").forEach((btn) => {
    btn.addEventListener("click", () => {
      const id = btn.dataset.galAdd;
      const def = HUB_WIDGET_DEFS.find((d) => d.id === id);
      if (def && !cachedHubLayout.some((p) => p.id === id)) {
        const maxY = cachedHubLayout.reduce((acc, p) => Math.max(acc, p.y + p.h), 0);
        const next = compactHubLayout([...cachedHubLayout, { id, x: 0, y: maxY, w: def.defW, h: def.defH }], null);
        cachedHubLayout = next;
        applyTabGridPositions("overview", next);
        saveConnectionsAndWidgets({ hub_layout: next });
        if (id === "discoveries") import("./js/feeds.js").then((m) => m.ensureWorldCategoryLoaded("news"));
        if (id === "sandboxes") refreshSandboxesRegistry(false);
      }
    });
  });
  list.querySelectorAll("[data-gal-setup]").forEach((btn) => {
    btn.addEventListener("click", () => {
      document.getElementById("widgetGalleryModal")?.classList.add("hidden");
      openConnectionSetupModal(btn.dataset.galSetup);
    });
  });
}

function renderConnectionsDirectory() {
  const agGrid = document.getElementById("connectionsAgentGrid");
  const hostGrid = document.getElementById("connectionsHostGrid");
  const sub = document.getElementById("connectionsStageSub");
  const activeAg = cachedAgentsList.find((a) => a.id === activeAgentId);
  if (sub) {
    sub.textContent = activeAg
      ? `Configuring connections & autonomy permissions for ${activeAg.name}.`
      : "Configure integrations and set autonomy permissions.";
  }
  const statusBadge = (st) => {
    if (st === "connected") return `<span class="text-[11px] font-medium text-emerald-300">Connected</span>`;
    if (st === "unconfigured") return `<span class="text-[11px] font-medium text-amber-300">Not set up</span>`;
    if (st === "offline") return `<span class="text-[11px] font-medium text-[#9aa0b4]">Offline</span>`;
    return `<span class="text-[11px] font-medium text-[#6e7280]">Off</span>`;
  };
  const makeCard = (it) => {
    const opts = it.supports_autonomous
      ? [["off", "Off"], ["read_only", "Read only"], ["ask", "Ask"], ["autonomous", "Autonomous"]]
      : [["off", "Off"], ["read_only", "Read only"]];
    return `
      <div class="rounded-2xl bg-[#121217] border border-white/[0.07] p-4 flex flex-col justify-between gap-3.5">
        <div class="flex items-start justify-between gap-3">
          <div class="min-w-0">
            <div class="flex items-center gap-2">
              <h4 class="text-[14px] font-semibold text-[#f0f0f2] truncate">${escapeHtml(it.name)}</h4>
              ${statusBadge(it.status)}
            </div>
            <p class="text-[12px] text-[#8a8e9c] mt-0.5 leading-snug">${escapeHtml(it.status_detail || it.summary)}</p>
          </div>
          <button type="button" data-open-conn-setup="${escapeHtml(it.id)}" class="ui-btn text-[11.5px] py-1 px-2.5 shrink-0">Configure</button>
        </div>
        <div class="flex items-center justify-between gap-3 pt-2.5 border-t border-white/[0.06]">
          <span class="text-[11px] text-[#7c8090] truncate">${escapeHtml(it.summary)}</span>
          <select data-dir-conn-perm="${escapeHtml(it.id)}" class="bg-[#0b0b11] border border-white/[0.10] rounded-lg px-2 py-1 text-[11px] text-[#d8dce8] cursor-pointer shrink-0">
            ${opts.map(([v, lbl]) => `<option value="${v}" ${(it.enabled ? it.permission : "off") === v ? "selected" : ""}>${lbl}</option>`).join("")}
          </select>
        </div>
      </div>`;
  };

  const agentItems = cachedConnectionItems.filter((it) => it.category === "agent");
  const hostItems = cachedConnectionItems.filter((it) => it.category === "host");
  if (agGrid) agGrid.innerHTML = agentItems.map(makeCard).join("");
  if (hostGrid) hostGrid.innerHTML = hostItems.map(makeCard).join("");

  [agGrid, hostGrid].forEach((container) => {
    if (!container) return;
    container.querySelectorAll("[data-open-conn-setup]").forEach((btn) => {
      btn.addEventListener("click", () => openConnectionSetupModal(btn.dataset.openConnSetup));
    });
    container.querySelectorAll("[data-dir-conn-perm]").forEach((sel) => {
      sel.addEventListener("change", async () => {
        const cid = sel.dataset.dirConnPerm;
        const perm = sel.value;
        const enabled = perm !== "off";
        try {
          const r = await fetch(resolveHubAssetUrl(`/api/connections/${encodeURIComponent(cid)}/configure`), {
            method: "POST",
            headers: { "Content-Type": "application/json" },
            body: JSON.stringify({ enabled, permission: perm }),
          });
          if (r.ok) applyConnectionsResponse(await r.json());
        } catch {}
      });
    });
  });
}

function openConnectionSetupModal(connId) {
  const it = cachedConnectionItems.find((x) => x.id === connId);
  if (!it) return;
  activeSetupConnId = connId;
  document.getElementById("connSetupTitle").textContent = it.name;
  document.getElementById("connSetupSub").textContent = it.summary || "";
  const banner = document.getElementById("connSetupTestBanner");
  if (banner) banner.classList.add("hidden");

  const f = it.fields || {};
  const opts = it.supports_autonomous
    ? [["off", "Off"], ["read_only", "Read only"], ["ask", "Ask"], ["autonomous", "Autonomous"]]
    : [["off", "Off"], ["read_only", "Read only"]];
  let html = `
    <div class="flex items-center justify-between gap-3 pb-3 border-b border-white/[0.06]">
      <span class="text-[12.5px] text-[#d4d8e4]">Autonomy permission</span>
      <select id="csPermission" class="bg-[#0a0a10] border border-white/[0.10] rounded-lg px-2.5 py-1.5 text-[12px] text-[#f0f0f2] cursor-pointer">
        ${opts.map(([v, lbl]) => `<option value="${v}" ${(it.enabled ? it.permission : "off") === v ? "selected" : ""}>${lbl}</option>`).join("")}
      </select>
    </div>`;

  if (connId === "bluesky") {
    html += `
      <label class="block space-y-1">
        <span class="text-[11.5px] text-[#9aa0b4]">Handle</span>
        <input id="csBskyHandle" type="text" value="${escapeHtml(f.bsky_handle || "")}" placeholder="companion.bsky.social" class="w-full bg-[#0a0a10] border border-white/[0.10] rounded-xl px-3 py-2 text-[13px] text-[#f8fafc] focus:outline-none focus:border-sky-400" />
      </label>
      <label class="block space-y-1">
        <span class="text-[11.5px] text-[#9aa0b4]">App Password</span>
        <input id="csBskyPass" type="password" autocomplete="off" placeholder="${f.has_app_password ? "Saved — leave blank to keep" : "xxxx-xxxx-xxxx-xxxx"}" class="w-full bg-[#0a0a10] border border-white/[0.10] rounded-xl px-3 py-2 text-[13px] text-[#f8fafc] focus:outline-none focus:border-sky-400" />
      </label>
      <label class="block space-y-1">
        <span class="text-[11.5px] text-[#9aa0b4]">PDS URL</span>
        <input id="csBskyPds" type="text" value="${escapeHtml(f.bsky_pds_url || "https://bsky.social")}" class="w-full bg-[#0a0a10] border border-white/[0.10] rounded-xl px-3 py-2 text-[13px] text-[#f8fafc] focus:outline-none focus:border-sky-400" />
      </label>`;
  } else if (connId === "room_lights") {
    html += `
      <label class="block space-y-1">
        <span class="text-[11.5px] text-[#9aa0b4]">Smart Home Bridge URL (Totem)</span>
        <input id="csTotemUrl" type="text" value="${escapeHtml(f.totem_url || "")}" placeholder="http://127.0.0.1:7700 (optional)" class="w-full bg-[#0a0a10] border border-white/[0.10] rounded-xl px-3 py-2 text-[13px] text-[#f8fafc] focus:outline-none focus:border-sky-400" />
      </label>
      <label class="block space-y-1">
        <span class="text-[11.5px] text-[#9aa0b4]">Bridge Token</span>
        <input id="csTotemToken" type="password" autocomplete="off" placeholder="${f.has_totem_token ? "Saved — leave blank to keep" : "Optional bearer token"}" class="w-full bg-[#0a0a10] border border-white/[0.10] rounded-xl px-3 py-2 text-[13px] text-[#f8fafc] focus:outline-none focus:border-sky-400" />
      </label>
      <label class="block space-y-1">
        <span class="text-[11.5px] text-[#9aa0b4]">WiZ Bulb IPs (comma-separated)</span>
        <input id="csWizIps" type="text" value="${escapeHtml(f.wiz_bulb_ips || "")}" placeholder="192.168.1.40, 192.168.1.41" class="w-full bg-[#0a0a10] border border-white/[0.10] rounded-xl px-3 py-2 text-[13px] text-[#f8fafc] focus:outline-none focus:border-sky-400" />
      </label>`;
  } else if (connId === "ambient_vision") {
    html += `
      <label class="flex items-center justify-between gap-3 py-1 cursor-pointer">
        <span class="text-[12.5px] text-[#d4d8e4]">Enable camera glances</span>
        <input id="csVisEnabled" type="checkbox" ${f.camera_enabled ? "checked" : ""} class="accent-sky-400 w-4 h-4 cursor-pointer" />
      </label>
      <label class="block space-y-1">
        <span class="text-[11.5px] text-[#9aa0b4]">Glance cadence (seconds, 0 = on-demand)</span>
        <input id="csVisInterval" type="number" min="0" step="60" value="${Number(f.interval_sec ?? 300)}" class="w-full bg-[#0a0a10] border border-white/[0.10] rounded-xl px-3 py-2 text-[13px] text-[#f8fafc] focus:outline-none focus:border-sky-400" />
      </label>`;
  } else if (connId === "ambient_soundscape") {
    html += `
      <label class="flex items-center justify-between gap-3 py-1 cursor-pointer">
        <span class="text-[12.5px] text-[#d4d8e4]">Enable room acoustic sensing</span>
        <input id="csSsEnabled" type="checkbox" ${f.mic_enabled ? "checked" : ""} class="accent-sky-400 w-4 h-4 cursor-pointer" />
      </label>`;
  } else {
    html += `<p class="text-[12px] text-[#8a8e9c] leading-relaxed">${escapeHtml(it.status_detail || "Ready to use.")}</p>`;
  }

  document.getElementById("connSetupFields").innerHTML = html;
  document.getElementById("connectionSetupModal")?.classList.remove("hidden");
}

async function runConnectionTest(connId) {
  const banner = document.getElementById("connSetupTestBanner");
  if (banner) {
    banner.className = "rounded-xl px-3.5 py-2 text-[12px] border border-white/10 bg-white/[0.04] text-[#c8ccd8]";
    banner.textContent = "Testing connection…";
    banner.classList.remove("hidden");
  }
  try {
    const r = await fetch(resolveHubAssetUrl(`/api/connections/${encodeURIComponent(connId)}/test`), { method: "POST" });
    const res = await r.json();
    if (banner) {
      banner.className = res.ok
        ? "rounded-xl px-3.5 py-2 text-[12px] border border-emerald-400/30 bg-emerald-500/10 text-emerald-300"
        : "rounded-xl px-3.5 py-2 text-[12px] border border-amber-400/30 bg-amber-500/10 text-amber-200";
      banner.textContent = res.detail || (res.ok ? "Connected" : "Check settings");
    }
  } catch (e) {
    if (banner) {
      banner.className = "rounded-xl px-3.5 py-2 text-[12px] border border-rose-400/30 bg-rose-500/10 text-rose-300";
      banner.textContent = String(e.message || e);
    }
  }
}

function applyConnectionsResponse(data) {
  if (!data) return;
  cachedConnectionsState = data.connections || cachedConnectionsState;
  if (Array.isArray(data.items)) cachedConnectionItems = data.items;
  if (Array.isArray(data.hub_layout) && data.hub_layout.length) {
    cachedHubLayout = normalizeClientLayout(data.hub_layout);
  } else if (Array.isArray(data.hub_widgets) && data.hub_widgets.length) {
    cachedHubLayout = normalizeClientLayout(data.hub_widgets.map((id) => ({ id })));
  }
  applyConnectionsAndWidgets();
  renderWidgetGallery();
  renderConnectionsDirectory();
}

async function loadConnectionsAndWidgets() {
  try {
    const r = await fetch(resolveHubAssetUrl("/api/connections"), { cache: "no-store" });
    if (!r.ok) return;
    applyConnectionsResponse(await r.json());
  } catch {}
}

async function saveConnectionsAndWidgets(patch) {
  try {
    const r = await fetch(resolveHubAssetUrl("/api/connections"), {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify(patch),
    });
    if (!r.ok) return;
    applyConnectionsResponse(await r.json());
  } catch {}
}

document.getElementById("railBackchannelBtn")?.addEventListener("click", () => setGlobalStage("backchannel"));
if (!document.getElementById("inboxShell")) {
  document.getElementById("railConnectionsBtn")?.addEventListener("click", () => setGlobalStage("connections"));
}
document.getElementById("btnConnectionsBackAgent")?.addEventListener("click", () => setGlobalStage("agent"));
document.getElementById("btnWorldConnections")?.addEventListener("click", () => setGlobalStage("connections"));
document.getElementById("btnSettingsOpenConnections")?.addEventListener("click", () => {
  document.getElementById("settingsModal")?.classList.add("hidden");
  setGlobalStage("connections");
});
document.getElementById("btnHubCustomize")?.addEventListener("click", () => setHubEditMode(true));
document.getElementById("btnHubEditDone")?.addEventListener("click", () => setHubEditMode(false));
document.getElementById("btnHubResetLayout")?.addEventListener("click", () => {
  const tab = activeHubTab;
  if (!TAB_GRID_SPECS[tab]) return;
  const def = compactHubLayout(getTabDefaultLayout(tab), null);
  applyTabGridPositions(tab, def);
  saveTabLayout(tab, def);
});
document.getElementById("btnHubAddWidget")?.addEventListener("click", () => {
  renderWidgetGallery();
  document.getElementById("widgetGalleryModal")?.classList.remove("hidden");
});
document.getElementById("widgetGalleryCloseBtn")?.addEventListener("click", () => {
  document.getElementById("widgetGalleryModal")?.classList.add("hidden");
});
document.getElementById("widgetGalleryModal")?.addEventListener("click", (e) => {
  if (e.target.id === "widgetGalleryModal") e.target.classList.add("hidden");
});
document.getElementById("connSetupCloseBtn")?.addEventListener("click", () => {
  document.getElementById("connectionSetupModal")?.classList.add("hidden");
});
document.getElementById("connectionSetupModal")?.addEventListener("click", (e) => {
  if (e.target.id === "connectionSetupModal") e.target.classList.add("hidden");
});
document.getElementById("btnConnSetupTest")?.addEventListener("click", () => {
  if (activeSetupConnId) runConnectionTest(activeSetupConnId);
});
document.getElementById("connSetupForm")?.addEventListener("submit", async (e) => {
  e.preventDefault();
  if (!activeSetupConnId) return;
  const perm = document.getElementById("csPermission")?.value || "read_only";
  const payload = { enabled: perm !== "off", permission: perm };
  if (activeSetupConnId === "bluesky") {
    payload.bsky_handle = document.getElementById("csBskyHandle")?.value || "";
    payload.bsky_app_password = document.getElementById("csBskyPass")?.value || "";
    payload.bsky_pds_url = document.getElementById("csBskyPds")?.value || "";
  } else if (activeSetupConnId === "room_lights") {
    payload.totem_url = document.getElementById("csTotemUrl")?.value || "";
    payload.totem_token = document.getElementById("csTotemToken")?.value || "";
    payload.wiz_bulb_ips = document.getElementById("csWizIps")?.value || "";
  } else if (activeSetupConnId === "ambient_vision") {
    payload.enabled = Boolean(document.getElementById("csVisEnabled")?.checked);
    payload.interval_sec = Number(document.getElementById("csVisInterval")?.value || 300);
  } else if (activeSetupConnId === "ambient_soundscape") {
    payload.enabled = Boolean(document.getElementById("csSsEnabled")?.checked);
  }
  const btn = document.getElementById("btnConnSetupSave");
  if (btn) { btn.disabled = true; btn.textContent = "Saving…"; }
  try {
    const r = await fetch(resolveHubAssetUrl(`/api/connections/${encodeURIComponent(activeSetupConnId)}/configure`), {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify(payload),
    });
    if (r.ok) {
      applyConnectionsResponse(await r.json());
      await runConnectionTest(activeSetupConnId);
      refreshWorldSenses(true);
      fetchSoundscapeState();
      loadHubTotemDevices();
    }
  } finally {
    if (btn) { btn.disabled = false; btn.textContent = "Save & Connect"; }
  }
});

function renderAgentRail() {
  const rail = document.getElementById("agentRailList");
  if (!rail) return;
  rail.innerHTML = cachedAgentsList.map((ag) => {
    const active = ag.id === activeAgentId && globalStage === "agent";
    const initial = (ag.name || "S").trim().charAt(0).toUpperCase();
    const accent = ag.accent || "#38bdf8";
    const tip = ag.tagline ? `${ag.name} — ${ag.tagline}` : ag.name;
    const avHtml = ag.avatar_url
      ? `<img src="${escapeHtml(resolveHubAssetUrl(ag.avatar_url, ag.id))}" alt="" class="w-full h-full object-cover" onerror="this.style.display='none';this.nextElementSibling?.classList.remove('hidden');" /><span class="hidden text-[12.5px] font-semibold text-white">${escapeHtml(initial)}</span>`
      : `<span class="text-[12.5px] font-semibold text-white">${escapeHtml(initial)}</span>`;
    return `
      <button type="button" data-select-agent="${escapeHtml(ag.id)}" title="${escapeHtml(tip)}" class="relative w-9 h-9 rounded-xl overflow-hidden flex items-center justify-center shrink-0 cursor-pointer transition-all ${active ? "ring-2 ring-white/85 scale-[1.03]" : "opacity-65 hover:opacity-100 ring-1 ring-white/10"}" style="background:${escapeHtml(accent)}26">
        ${active ? `<span class="absolute -left-[1px] top-1.5 bottom-1.5 w-[3px] rounded-r-full" style="background:${escapeHtml(accent)}"></span>` : ""}
        ${avHtml}
      </button>`;
  }).join("");
  rail.querySelectorAll("[data-select-agent]").forEach((btn) => {
    btn.addEventListener("click", () => {
      const id = btn.dataset.selectAgent;
      setGlobalStage("agent");
      if (id !== activeAgentId) switchActiveAgent(id);
    });
  });
}

async function loadAgentsRegistry() {
  try {
    const r = await fetch(resolveHubAssetUrl("/api/agents"), { cache: "no-store" });
    if (!r.ok) return;
    const data = await r.json();
    cachedAgentsList = Array.isArray(data.agents) ? data.agents : [];
    if (data.active_id && !cachedAgentsList.some((a) => a.id === activeAgentId)) {
      activeAgentId = data.active_id;
      localStorage.setItem("subcore_active_agent", activeAgentId);
    }
    renderAgentRail();
  } catch {}
}

async function switchActiveAgent(nextId) {
  if (!nextId || nextId === activeAgentId) return;
  activeAgentId = nextId;
  localStorage.setItem("subcore_active_agent", activeAgentId);
  setHubEditMode(false);
  renderAgentRail();
  try {
    await fetch(resolveHubAssetUrl(`/api/agents/${encodeURIComponent(nextId)}/activate`), { method: "POST" });
  } catch {}

  // Cleanly reset per-agent UI state so zero messages/memories bleed between agents
  chatList.innerHTML = "";
  renderedMsgIds.clear();
  lastRenderedMsgId = 0;
  oldestRenderedMsgId = null;
  chatLoadMoreBanner?.classList.add("hidden");
  if (typeof updateStoryRing === "function") updateStoryRing(null);
  const feeds = await import("./js/feeds.js");
  feeds.resetFeedsState();
  liveVisualState.fabric = null;
  selectedSandboxId = null;
  activeSandboxViewMode = "grid";
  openMindDetail("overview");
  openWorldDetail(null);

  feeds.connectBrainStream();
  await Promise.all([
    loadConnectionsAndWidgets(),
    refreshSnapshot(),
    loadHubConfig(false),
    refreshWorldSenses(true),
    refreshSandboxesRegistry(true),
    loadCheckins(),
  ]);
  fetchFabricSnapshot();
}

document.getElementById("btnAddAgentRail")?.addEventListener("click", () => {
  document.getElementById("createAgentError")?.classList.add("hidden");
  document.getElementById("createAgentForm")?.reset();
  document.getElementById("createAgentModal")?.classList.remove("hidden");
  setTimeout(() => document.getElementById("newAgentName")?.focus(), 40);
});
document.getElementById("createAgentCloseBtn")?.addEventListener("click", () => {
  document.getElementById("createAgentModal")?.classList.add("hidden");
});
document.getElementById("createAgentModal")?.addEventListener("click", (e) => {
  if (e.target.id === "createAgentModal") e.target.classList.add("hidden");
});
document.querySelectorAll(".agent-preset-btn").forEach((btn) => {
  btn.addEventListener("click", () => {
    newAgentPreset = btn.dataset.agentPreset || "researcher";
    document.querySelectorAll(".agent-preset-btn").forEach((b) => {
      const act = b.dataset.agentPreset === newAgentPreset;
      b.className = act
        ? "agent-preset-btn px-3 py-2 rounded-xl border border-sky-400/60 bg-sky-500/12 text-[12px] font-medium text-[#f4f4f6] cursor-pointer"
        : "agent-preset-btn px-3 py-2 rounded-xl border border-white/[0.09] bg-[#14141c] text-[12px] font-medium text-[#9a9aa8] hover:text-[#e4e4e7] cursor-pointer";
    });
  });
});
document.querySelectorAll(".agent-accent-dot").forEach((dot) => {
  dot.addEventListener("click", () => {
    newAgentAccent = dot.dataset.agentAccent || "#38bdf8";
    document.querySelectorAll(".agent-accent-dot").forEach((d) => {
      const act = d.dataset.agentAccent === newAgentAccent;
      d.classList.toggle("ring-2", act);
      d.classList.toggle("ring-white", act);
      d.classList.toggle("opacity-70", !act);
    });
  });
});
document.getElementById("createAgentForm")?.addEventListener("submit", async (e) => {
  e.preventDefault();
  const errEl = document.getElementById("createAgentError");
  const subBtn = document.getElementById("btnCreateAgentSubmit");
  errEl?.classList.add("hidden");
  const name = (document.getElementById("newAgentName")?.value || "").trim();
  const tagline = (document.getElementById("newAgentTagline")?.value || "").trim() || null;
  if (!name) return;
  if (subBtn) { subBtn.disabled = true; subBtn.textContent = "Creating…"; }
  try {
    const r = await fetch(resolveHubAssetUrl("/api/agents"), {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({
        name,
        tagline,
        accent: newAgentAccent,
        preset: newAgentPreset,
        activate: true,
      }),
    });
    if (!r.ok) throw new Error(await r.text());
    const res = await r.json();
    document.getElementById("createAgentModal")?.classList.add("hidden");
    setGlobalStage("agent");
    await loadAgentsRegistry();
    if (res.agent?.id) await switchActiveAgent(res.agent.id);
    document.dispatchEvent(new CustomEvent("subcore:agent-created", { detail: { agentId: res.agent?.id || null } }));
  } catch (err) {
    if (errEl) {
      errEl.textContent = String(err.message || err);
      errEl.classList.remove("hidden");
    }
  } finally {
    if (subBtn) { subBtn.disabled = false; subBtn.textContent = "Create"; }
  }
});
document.getElementById("btnRemoveActiveAgentInline")?.addEventListener("click", async () => {
  if (activeAgentId === "primary") return;
  if (!confirm("Remove this agent from the sidebar? (Its local data folder stays on disk.)")) return;
  try {
    const r = await fetch(resolveHubAssetUrl(`/api/agents/${encodeURIComponent(activeAgentId)}`), {
      method: "DELETE",
    });
    if (r.ok) {
      setHubEditMode(false);
      await loadAgentsRegistry();
      await switchActiveAgent("primary");
      document.dispatchEvent(new Event("subcore:inbox-refresh"));
    }
  } catch {}
});

let latestUpdateDownloadUrl = null;
let latestUpdateInPlace = false;
let latestUpdateVersion = null;
let updatePollTimer = null;
let localBuildState = null;
let localBuildPollTimer = null;
let railActionMode = "release"; // "release" | "local_rebuild"

document.getElementById("cfgAllowAgentRebuildToggle")?.addEventListener("click", () => {
  cfgAllowAgentRebuildVal = !cfgAllowAgentRebuildVal;
  document.getElementById("cfgAllowAgentRebuildToggle")?.setAttribute("aria-checked", cfgAllowAgentRebuildVal ? "true" : "false");
});

function waitForSubcoreReconnect() {
  setTimeout(() => {
    const waitBoot = setInterval(async () => {
      try {
        const ping = await fetch(resolveHubAssetUrl("/api/config"), { cache: "no-store" });
        if (ping.ok) {
          clearInterval(waitBoot);
          window.location.reload();
        }
      } catch (_) {}
    }, 1000);
  }, 1600);
}

function renderLocalBuildUI(data) {
  localBuildState = data;
  const bar = document.getElementById("cfgLocalBuildBar");
  const statusEl = document.getElementById("cfgLocalBuildStatus");
  const subEl = document.getElementById("cfgLocalBuildSub");
  const btn = document.getElementById("btnLocalRebuild");
  const railBtn = document.getElementById("railUpdateBtn");

  if (!data || !data.configured) {
    if (bar) bar.classList.add("hidden");
    return;
  }
  if (bar) bar.classList.remove("hidden");

  const prog = data.progress || {};
  const busy = ["checking", "pulling", "testing", "building", "signing", "restarting"].includes(prog.phase);
  const behind = Number(data.behind_count || 0);
  const runSha = data.running_sha || "?";
  const mainSha = data.main_sha || "?";

  if (busy) {
    if (statusEl) statusEl.textContent = prog.detail || `Rebuilding (${prog.phase})…`;
    if (subEl) subEl.textContent = prog.triggered_by ? `Triggered by ${prog.triggered_by}` : "";
    if (btn) {
      btn.disabled = true;
      btn.textContent = prog.phase === "restarting" ? "Restarting…" : `${prog.progress_pct || 0}%`;
    }
    if (railBtn) {
      railActionMode = "local_rebuild";
      railBtn.classList.remove("hidden");
      railBtn.disabled = true;
      railBtn.title = prog.detail || "Rebuilding Subcore from main…";
      const span = railBtn.querySelector("span");
      if (span) span.textContent = prog.phase === "restarting" ? "…" : `${prog.progress_pct || 0}%`;
    }
    ensureLocalBuildPolling();
    if (prog.phase === "restarting") {
      waitForSubcoreReconnect();
    }
    return;
  }

  if (btn) {
    btn.disabled = !data.app_bundle_writable;
    btn.textContent = behind > 0 ? `Pull & Rebuild (${behind})` : "Rebuild";
  }

  if (prog.phase === "error" && prog.detail) {
    if (statusEl) statusEl.textContent = `Rebuild failed: ${prog.detail}`;
    if (subEl) subEl.textContent = `Running ${runSha} · main ${mainSha}`;
  } else if (data.error) {
    if (statusEl) statusEl.textContent = `Local repo: ${data.error}`;
    if (subEl) subEl.textContent = `Running ${runSha}`;
  } else if (behind > 0) {
    if (statusEl) statusEl.textContent = `${behind} new commit${behind === 1 ? "" : "s"} on main (${runSha} → ${mainSha})`;
    const firstCommit = Array.isArray(data.recent_commits) && data.recent_commits.length > 0 ? data.recent_commits[0] : "";
    if (subEl) subEl.textContent = !data.working_tree_clean
      ? "Local checkout has uncommitted changes"
      : (data.current_branch !== "main" ? `Repo on branch ${data.current_branch} (switch to main)` : firstCommit);
    if (railBtn) {
      railActionMode = "local_rebuild";
      railBtn.disabled = false;
      railBtn.classList.remove("hidden");
      railBtn.title = `${behind} new commit${behind === 1 ? "" : "s"} on main — Pull, Rebuild & Relaunch`;
      const span = railBtn.querySelector("span");
      if (span) span.textContent = "Rebuild";
    }
  } else {
    if (statusEl) statusEl.textContent = `Up to date with main (${runSha})`;
    if (subEl) subEl.textContent = data.allow_agent_rebuild
      ? "Agent rebuilds enabled (merged main only)"
      : "Human-triggered rebuilds only";
    if (railBtn && railActionMode === "local_rebuild") {
      railBtn.classList.add("hidden");
    }
  }
}

function ensureLocalBuildPolling() {
  if (localBuildPollTimer) return;
  localBuildPollTimer = setInterval(async () => {
    try {
      const r = await fetch(resolveHubAssetUrl("/api/app/local-build"), { cache: "no-store" });
      if (!r.ok) return;
      const data = await r.json();
      renderLocalBuildUI(data);
      const phase = data?.progress?.phase || "idle";
      if (phase === "idle" || phase === "error") {
        clearInterval(localBuildPollTimer);
        localBuildPollTimer = null;
      } else if (phase === "restarting") {
        clearInterval(localBuildPollTimer);
        localBuildPollTimer = null;
        waitForSubcoreReconnect();
      }
    } catch (_) {
      // Server exited for atomic bundle swap — reload once it comes back
      clearInterval(localBuildPollTimer);
      localBuildPollTimer = null;
      waitForSubcoreReconnect();
    }
  }, 900);
}

async function checkLocalBuildStatus(forceFetch = false) {
  try {
    const q = forceFetch ? "?fetch=1" : "";
    const r = await fetch(resolveHubAssetUrl(`/api/app/local-build${q}`), { cache: "no-store" });
    if (!r.ok) return;
    const data = await r.json();
    renderLocalBuildUI(data);
  } catch (_) {}
}

async function startLocalRebuild() {
  const statusEl = document.getElementById("cfgLocalBuildStatus");
  const btn = document.getElementById("btnLocalRebuild");
  const behind = Number(localBuildState?.behind_count || 0);
  if (btn) { btn.disabled = true; btn.textContent = "Starting…"; }
  if (statusEl) statusEl.textContent = "Starting local rebuild from main…";
  try {
    const r = await fetch(resolveHubAssetUrl("/api/app/local-build/rebuild"), {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ force: behind === 0, reason: "Human-triggered local rebuild" }),
    });
    if (!r.ok) {
      const msg = await r.text();
      throw new Error(msg || `HTTP ${r.status}`);
    }
    ensureLocalBuildPolling();
    await checkLocalBuildStatus(false);
  } catch (err) {
    if (statusEl) statusEl.textContent = `Rebuild declined: ${err.message || err}`;
    if (btn) { btn.disabled = false; btn.textContent = "Pull & Rebuild"; }
  }
}

function setUpdateButtonsBusy(busy, label = "") {
  const dlBtn = document.getElementById("btnDownloadUpdate");
  const railBtn = document.getElementById("railUpdateBtn");
  const checkBtn = document.getElementById("btnCheckUpdates");
  if (dlBtn) {
    dlBtn.disabled = busy;
    if (label) dlBtn.textContent = label;
  }
  if (railBtn) {
    railBtn.disabled = busy;
    const span = railBtn.querySelector("span");
    if (span) span.textContent = busy ? (label.includes("%") ? label.replace(/[^0-9%]/g, "") : "…") : "Update";
  }
  if (checkBtn) checkBtn.disabled = busy;
}

async function startInPlaceAppUpdate() {
  const statusEl = document.getElementById("cfgUpdateStatus");
  if (!latestUpdateInPlace) {
    if (latestUpdateDownloadUrl) openUrlExternally(latestUpdateDownloadUrl);
    return;
  }
  setUpdateButtonsBusy(true, "Starting…");
  if (statusEl) statusEl.textContent = `Starting update to v${latestUpdateVersion || "latest"}…`;
  try {
    const r = await fetch(resolveHubAssetUrl("/api/app/update/install"), { method: "POST" });
    if (!r.ok) {
      const msg = await r.text();
      throw new Error(msg || `HTTP ${r.status}`);
    }
    if (updatePollTimer) clearInterval(updatePollTimer);
    updatePollTimer = setInterval(async () => {
      try {
        const sr = await fetch(resolveHubAssetUrl("/api/app/update/status"), { cache: "no-store" });
        const st = await sr.json();
        if (statusEl && st.detail) statusEl.textContent = st.detail;
        if (st.phase === "downloading") {
          setUpdateButtonsBusy(true, `${st.progress_pct || 0}%`);
        } else if (st.phase === "extracting") {
          setUpdateButtonsBusy(true, "Extracting…");
        } else if (st.phase === "verifying") {
          setUpdateButtonsBusy(true, "Verifying…");
        } else if (st.phase === "restarting") {
          setUpdateButtonsBusy(true, "Restarting…");
          clearInterval(updatePollTimer);
          updatePollTimer = null;
          // If viewed from a browser tab, reload once the new Subcore binary comes back up.
          setTimeout(() => {
            const waitBoot = setInterval(async () => {
              try {
                const ping = await fetch(resolveHubAssetUrl("/api/config"), { cache: "no-store" });
                if (ping.ok) {
                  clearInterval(waitBoot);
                  window.location.reload();
                }
              } catch (_) {}
            }, 1000);
          }, 1500);
        } else if (st.phase === "error") {
          clearInterval(updatePollTimer);
          updatePollTimer = null;
          latestUpdateInPlace = false;
          setUpdateButtonsBusy(false, latestUpdateDownloadUrl ? "Download .dmg" : "Retry");
          if (statusEl) statusEl.textContent = `Auto-update failed: ${st.detail || "unknown error"} — click to download .dmg`;
        }
      } catch (_) {
        // Server went down for restart — keep waiting cleanly
        setUpdateButtonsBusy(true, "Restarting…");
      }
    }, 400);
  } catch (err) {
    latestUpdateInPlace = false;
    setUpdateButtonsBusy(false, latestUpdateDownloadUrl ? "Download .dmg" : "Retry");
    if (statusEl) statusEl.textContent = `Could not auto-update (${err.message || err}) — click to download .dmg`;
  }
}

async function checkForAppUpdates(silent = false) {
  const statusEl = document.getElementById("cfgUpdateStatus");
  const checkBtn = document.getElementById("btnCheckUpdates");
  const dlBtn = document.getElementById("btnDownloadUpdate");
  const railBtn = document.getElementById("railUpdateBtn");
  if (!silent && statusEl) statusEl.textContent = "Checking GitHub Releases…";
  if (!silent && checkBtn) { checkBtn.disabled = true; checkBtn.textContent = "Checking…"; }
  try {
    const r = await fetch(resolveHubAssetUrl("/api/app/update"), { cache: "no-store" });
    const data = await r.json();
    const cur = data.current_version ? `v${data.current_version}` : "";
    if (data.ok && data.update_available) {
      latestUpdateDownloadUrl = data.dmg_url || data.release_url;
      latestUpdateInPlace = !!data.in_place_supported;
      latestUpdateVersion = data.latest_version || null;
      if (statusEl) statusEl.textContent = `Update available: v${data.latest_version} (current ${cur})`;
      if (dlBtn) {
        dlBtn.textContent = latestUpdateInPlace
          ? `Update to v${data.latest_version}`
          : `Download v${data.latest_version}`;
        dlBtn.classList.remove("hidden");
      }
      if (railBtn) {
        railActionMode = "release";
        railBtn.title = latestUpdateInPlace
          ? `Install Subcore v${data.latest_version} & restart`
          : `Download Subcore v${data.latest_version}`;
        const span = railBtn.querySelector("span");
        if (span) span.textContent = "Update";
        railBtn.classList.remove("hidden");
      }
    } else if (data.ok) {
      latestUpdateDownloadUrl = data.release_url || null;
      latestUpdateInPlace = false;
      if (statusEl) statusEl.textContent = `Subcore ${cur} is up to date.`;
      if (dlBtn) dlBtn.classList.add("hidden");
      if (railBtn && railActionMode === "release") railBtn.classList.add("hidden");
    } else if (!silent && statusEl) {
      statusEl.textContent = `${cur ? `Subcore ${cur} — ` : ""}${data.error || "Could not check for updates"}`;
    } else if (statusEl && cur) {
      statusEl.textContent = `Subcore ${cur}`;
    }
  } catch (err) {
    if (!silent && statusEl) statusEl.textContent = `Update check failed: ${err}`;
  } finally {
    if (checkBtn) { checkBtn.disabled = false; checkBtn.textContent = "Check"; }
  }
}

document.getElementById("btnCheckUpdates")?.addEventListener("click", () => {
  checkForAppUpdates(false);
  checkLocalBuildStatus(true);
});
document.getElementById("btnDownloadUpdate")?.addEventListener("click", () => startInPlaceAppUpdate());
document.getElementById("btnLocalRebuild")?.addEventListener("click", () => startLocalRebuild());
document.getElementById("railUpdateBtn")?.addEventListener("click", () => {
  if (railActionMode === "local_rebuild") {
    startLocalRebuild();
  } else {
    startInPlaceAppUpdate();
  }
});
checkForAppUpdates(true);
checkLocalBuildStatus(false);
// Quietly check for newly merged commits on main every 2 minutes when local dev build is configured.
setInterval(() => {
  if (localBuildState?.configured && !localBuildPollTimer) {
    checkLocalBuildStatus(false);
  }
}, 120000);
