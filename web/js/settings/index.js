// Full-screen Settings view controller (Preferences, Appearance, Connections).
import {
  DEFAULT_PREFERENCE_SECTION,
  createSettingsState,
  hasBlockingOverlayOpen,
  isPreferenceSection,
  resolveSettingsRoute,
} from "./state.js";

const state = createSettingsState();
let mounted = false;
let returnFocusEl = null;

function triggerLoaderForRoute(tab, section) {
  if (tab === "connections") {
    globalThis.loadConnectionsAndWidgets?.();
    return;
  }
  if (tab !== "preferences") return;
  if (section === "setup") {
    globalThis.loadHubConfig?.();
  } else if (section === "permissions") {
    import("../permissions/index.js").then((m) => m.loadPermissionsSettings?.()).catch(() => {});
  } else if (section === "checkins") {
    globalThis.loadCheckins?.();
  } else if (section === "shortcuts") {
    import("../shortcuts/index.js").then((m) => m.loadIosIngestSettings?.()).catch(() => {});
  }
}

function syncSettingsDom() {
  const view = document.getElementById("settingsView");
  const railBtn = document.getElementById("railSettingsBtn");
  const shell = document.getElementById("inboxShell");
  const header = document.getElementById("appHeader");

  document.body?.setAttribute("data-settings-open", state.open ? "true" : "false");
  if (view) {
    view.classList.toggle("hidden", !state.open);
    view.setAttribute("aria-hidden", state.open ? "false" : "true");
  }
  if (shell) shell.inert = state.open;
  if (header) header.inert = state.open;

  if (railBtn) {
    railBtn.classList.toggle("is-active", state.open);
    railBtn.setAttribute("aria-expanded", state.open ? "true" : "false");
  }

  document.querySelectorAll("[data-settings-tab]").forEach((btn) => {
    const active = btn.dataset.settingsTab === state.tab;
    btn.classList.toggle("is-active", active);
    btn.setAttribute("aria-selected", active ? "true" : "false");
  });

  document.querySelectorAll("[data-settings-panel]").forEach((panel) => {
    const active = panel.dataset.settingsPanel === state.tab;
    panel.classList.toggle("hidden", !active);
  });

  document.querySelectorAll("[data-settings-section]").forEach((btn) => {
    const active = btn.dataset.settingsSection === state.section;
    btn.classList.toggle("is-active", active);
    btn.setAttribute("aria-selected", active ? "true" : "false");
  });

  document.querySelectorAll("[data-pref-panel]").forEach((panel) => {
    const active = panel.dataset.prefPanel === state.section;
    panel.classList.toggle("hidden", !active);
  });
}

export function setSettingsTab(target) {
  const next = resolveSettingsRoute(target, state.section);
  state.tab = next.tab;
  state.section = next.section;
  syncSettingsDom();
  if (state.open) triggerLoaderForRoute(state.tab, state.section);
}

export function setPreferenceSection(section) {
  state.tab = "preferences";
  state.section = isPreferenceSection(section) ? section : DEFAULT_PREFERENCE_SECTION;
  syncSettingsDom();
  if (state.open) triggerLoaderForRoute(state.tab, state.section);
}

export function openSettingsView(target = "preferences") {
  const wasOpen = state.open;
  if (!wasOpen) {
    returnFocusEl = document.activeElement instanceof HTMLElement ? document.activeElement : null;
  }
  const next = resolveSettingsRoute(target, state.section);
  state.open = true;
  state.tab = next.tab;
  state.section = next.section;
  syncSettingsDom();
  triggerLoaderForRoute(state.tab, state.section);
  if (!wasOpen) {
    document.getElementById("settingsCloseBtn")?.focus?.();
  }
}

export function closeSettingsView() {
  if (!state.open) return;
  state.open = false;
  syncSettingsDom();
  if (returnFocusEl && document.contains(returnFocusEl)) {
    returnFocusEl.focus?.();
  }
  returnFocusEl = null;
}

export function isSettingsOpen() {
  return state.open;
}

export function mountSettingsView() {
  if (mounted) return;
  mounted = true;

  document.getElementById("railSettingsBtn")?.addEventListener("click", () => {
    if (state.open) closeSettingsView();
    else openSettingsView("preferences");
  });

  document.getElementById("settingsCloseBtn")?.addEventListener("click", () => {
    closeSettingsView();
  });

  document.querySelectorAll("[data-settings-tab]").forEach((btn) => {
    btn.addEventListener("click", () => setSettingsTab(btn.dataset.settingsTab));
  });

  document.querySelectorAll("[data-settings-section]").forEach((btn) => {
    btn.addEventListener("click", () => setPreferenceSection(btn.dataset.settingsSection));
  });

  document.addEventListener("subcore:open-settings", (e) => {
    openSettingsView(e.detail?.tab || "preferences");
  });
  document.addEventListener("subcore:open-connections", () => {
    openSettingsView("connections");
  });
  document.addEventListener("subcore:close-settings", () => {
    closeSettingsView();
  });

  window.addEventListener("keydown", (e) => {
    if ((e.metaKey || e.ctrlKey) && !e.shiftKey && !e.altKey && e.key === ",") {
      e.preventDefault();
      if (state.open) closeSettingsView();
      else openSettingsView("preferences");
      return;
    }
    if (e.key === "Escape" && state.open && !hasBlockingOverlayOpen(document)) {
      e.preventDefault();
      closeSettingsView();
    }
  });

  // Expose compatibility hooks for legacy deferred scripts and ES modules.
  globalThis.openSettingsView = openSettingsView;
  globalThis.openSettingsModal = openSettingsView;
  globalThis.closeSettingsView = closeSettingsView;
  globalThis.setSettingsTab = setSettingsTab;

  syncSettingsDom();
}

if (document.readyState === "loading") {
  document.addEventListener("DOMContentLoaded", mountSettingsView, { once: true });
} else {
  mountSettingsView();
}
