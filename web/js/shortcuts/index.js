// Native ES module for Preferences -> iPhone & Shortcuts.
import {
  SHORTCUT_PRESETS,
  describeSaveOutcome,
  describeTokenState,
  formatPresetJson,
  resolveIngestEndpoint,
  summarizeIphoneStatus,
} from "./meta.js";

const EYE_OPEN_SVG = `<svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M2 12s3.5-6.5 10-6.5S22 12 22 12s-3.5 6.5-10 6.5S2 12 2 12z"/><circle cx="12" cy="12" r="3"/></svg>`;
const EYE_OFF_SVG = `<svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M17.94 17.94A10.94 10.94 0 0 1 12 19c-6.5 0-10-7-10-7a18.8 18.8 0 0 1 5.06-5.94"/><path d="M9.9 4.24A10.94 10.94 0 0 1 12 4.5c6.5 0 10 7.5 10 7.5a18.8 18.8 0 0 1-2.16 3.19"/><line x1="1" y1="1" x2="23" y2="23"/></svg>`;
const COPY_ICON_SVG = `<svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><rect x="9" y="9" width="13" height="13" rx="2"/><path d="M5 15H4a2 2 0 0 1-2-2V4a2 2 0 0 1 2-2h9a2 2 0 0 1 2 2v1"/></svg>`;
const CHECK_ICON_SVG = `<svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><polyline points="20 6 9 17 4 12"/></svg>`;

let mounted = false;
let tokenRevealed = false;
let activePresetId = SHORTCUT_PRESETS[0].id;
let feedbackTimer = null;

function apiUrl(path) {
  return typeof globalThis.resolveHubAssetUrl === "function"
    ? globalThis.resolveHubAssetUrl(path)
    : path;
}

async function copyText(text) {
  if (!text) return false;
  try {
    await navigator.clipboard?.writeText(text);
    return true;
  } catch {
    return false;
  }
}

function flashFeedback(text, tone = "ok") {
  const el = document.getElementById("iosTokenStatusMsg");
  if (!el) return;
  if (feedbackTimer) {
    clearTimeout(feedbackTimer);
    feedbackTimer = null;
  }
  el.textContent = text;
  el.classList.remove("hidden", "is-error", "is-muted");
  if (tone === "error") el.classList.add("is-error");
  else if (tone === "muted") el.classList.add("is-muted");
  feedbackTimer = setTimeout(() => {
    el.classList.add("hidden");
    feedbackTimer = null;
  }, 2800);
}

function syncTokenVisibility() {
  const inp = document.getElementById("iosIngestTokenInput");
  const toggleBtn = document.getElementById("btnToggleIosToken");
  const copyBtn = document.getElementById("btnCopyIosToken");
  const hasVal = Boolean(inp?.value?.trim());

  if (inp) {
    inp.type = tokenRevealed ? "text" : "password";
  }
  if (toggleBtn) {
    toggleBtn.innerHTML = tokenRevealed ? EYE_OFF_SVG : EYE_OPEN_SVG;
    toggleBtn.setAttribute("aria-pressed", tokenRevealed ? "true" : "false");
    toggleBtn.title = tokenRevealed ? "Hide token" : "Show token";
    toggleBtn.disabled = !hasVal;
  }
  if (copyBtn) {
    copyBtn.disabled = !hasVal;
  }
}

function renderShortcutPreset(presetId) {
  activePresetId = presetId;
  const pre = document.getElementById("shortcutsJsonSample");
  if (pre) pre.textContent = formatPresetJson(presetId);

  document.querySelectorAll("[data-shortcut-preset]").forEach((btn) => {
    const active = btn.dataset.shortcutPreset === presetId;
    btn.classList.toggle("is-active", active);
    btn.setAttribute("aria-pressed", active ? "true" : "false");
  });
}

function applySettingsPayload(data) {
  const inp = document.getElementById("iosIngestTokenInput");
  const badge = document.getElementById("iosTokenSourceBadge");
  const clearBtn = document.getElementById("btnClearIosToken");
  const titleEl = document.getElementById("iosStatusTitle");
  const subEl = document.getElementById("iosStatusDetail");
  const iconEl = document.getElementById("iosStatusIcon");
  const endpointEl = document.getElementById("shortcutsEndpointValue");

  if (inp) inp.value = data?.token || "";

  const tokenState = describeTokenState(data?.source);
  if (badge) {
    badge.textContent = tokenState.label;
    badge.classList.toggle("is-ok", tokenState.tone === "is-ok");
  }
  if (clearBtn) {
    clearBtn.classList.toggle("hidden", !tokenState.canClear);
  }

  const status = summarizeIphoneStatus(data);
  if (titleEl) titleEl.textContent = status.headline;
  if (subEl) subEl.textContent = status.detail;
  if (iconEl) iconEl.classList.toggle("is-active", status.hasActivity);

  if (endpointEl) {
    endpointEl.textContent = resolveIngestEndpoint(window.location);
  }

  syncTokenVisibility();
}

export async function loadIosIngestSettings() {
  const endpointEl = document.getElementById("shortcutsEndpointValue");
  if (endpointEl && !endpointEl.textContent.trim()) {
    endpointEl.textContent = resolveIngestEndpoint(window.location);
  }
  try {
    const r = await fetch(apiUrl("/api/settings/ios-ingest"));
    if (!r.ok) return;
    const data = await r.json();
    applySettingsPayload(data);
  } catch {
    // Preserve last rendered state on transient fetch error.
  }
}

async function saveToken(nextToken) {
  try {
    const r = await fetch(apiUrl("/api/settings/ios-ingest"), {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ token: nextToken }),
    });
    if (!r.ok) {
      flashFeedback("Could not save token.", "error");
      return;
    }
    const data = await r.json();
    if (!nextToken) tokenRevealed = false;
    applySettingsPayload(data);
    const outcome = describeSaveOutcome(nextToken, data);
    flashFeedback(outcome.text, outcome.tone);
  } catch {
    flashFeedback("Could not reach Mac Hub.", "error");
  }
}

async function generateToken() {
  try {
    const r = await fetch(apiUrl("/api/settings/ios-ingest"), {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ generate: true }),
    });
    if (!r.ok) {
      flashFeedback("Could not generate token.", "error");
      return;
    }
    const data = await r.json();
    tokenRevealed = true;
    applySettingsPayload(data);
    const copied = await copyText(data?.token || "");
    flashFeedback(
      copied ? "Generated and copied to clipboard." : "Generated and saved.",
      "ok",
    );
  } catch {
    flashFeedback("Could not reach Mac Hub.", "error");
  }
}

function flashButtonLabel(btn, nextLabel, fallbackLabel) {
  if (!btn) return;
  btn.textContent = nextLabel;
  setTimeout(() => {
    btn.textContent = fallbackLabel;
  }, 1400);
}

export function mountShortcutsSettings() {
  if (mounted) return;
  mounted = true;

  const inp = document.getElementById("iosIngestTokenInput");
  const toggleBtn = document.getElementById("btnToggleIosToken");
  const copyBtn = document.getElementById("btnCopyIosToken");
  const genBtn = document.getElementById("btnGenIosToken");
  const saveBtn = document.getElementById("btnSaveIosToken");
  const clearBtn = document.getElementById("btnClearIosToken");

  if (copyBtn) copyBtn.innerHTML = COPY_ICON_SVG;
  syncTokenVisibility();
  renderShortcutPreset(activePresetId);

  const endpointEl = document.getElementById("shortcutsEndpointValue");
  if (endpointEl) {
    endpointEl.textContent = resolveIngestEndpoint(window.location);
  }

  inp?.addEventListener("input", syncTokenVisibility);
  inp?.addEventListener("keydown", (e) => {
    if (e.key === "Enter") {
      e.preventDefault();
      saveToken((inp.value || "").trim());
    }
  });

  toggleBtn?.addEventListener("click", () => {
    tokenRevealed = !tokenRevealed;
    syncTokenVisibility();
  });

  copyBtn?.addEventListener("click", async () => {
    const val = (inp?.value || "").trim();
    if (!val) return;
    const ok = await copyText(val);
    if (!ok) return;
    copyBtn.innerHTML = CHECK_ICON_SVG;
    copyBtn.classList.add("is-copied");
    setTimeout(() => {
      copyBtn.innerHTML = COPY_ICON_SVG;
      copyBtn.classList.remove("is-copied");
    }, 1400);
  });

  genBtn?.addEventListener("click", generateToken);
  saveBtn?.addEventListener("click", () => {
    saveToken((inp?.value || "").trim());
  });
  clearBtn?.addEventListener("click", () => {
    saveToken("");
  });

  document.getElementById("btnCopyShortcutsEndpoint")?.addEventListener("click", async (e) => {
    const btn = e.currentTarget;
    const text = document.getElementById("shortcutsEndpointValue")?.textContent?.trim() || "";
    if (await copyText(text)) flashButtonLabel(btn, "Copied", "Copy");
  });

  document.getElementById("btnCopyShortcutsHeader")?.addEventListener("click", async (e) => {
    const btn = e.currentTarget;
    if (await copyText("X-Subcore-Token")) flashButtonLabel(btn, "Copied", "Copy");
  });

  document.getElementById("btnCopyShortcutsJson")?.addEventListener("click", async (e) => {
    const btn = e.currentTarget;
    const text = document.getElementById("shortcutsJsonSample")?.textContent || "";
    if (await copyText(text)) flashButtonLabel(btn, "Copied", "Copy");
  });

  document.querySelectorAll("[data-shortcut-preset]").forEach((btn) => {
    btn.addEventListener("click", () => {
      renderShortcutPreset(btn.dataset.shortcutPreset);
    });
  });
}

if (document.readyState === "loading") {
  document.addEventListener("DOMContentLoaded", mountShortcutsSettings, { once: true });
} else {
  mountShortcutsSettings();
}
