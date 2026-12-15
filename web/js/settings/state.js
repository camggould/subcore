// Pure routing and state helpers for Subcore's full-screen Settings view.

export const SETTINGS_TABS = Object.freeze([
  { id: "preferences", label: "Preferences" },
  { id: "appearance", label: "Appearance" },
  { id: "connections", label: "Connections" },
]);

export const PREFERENCE_SECTIONS = Object.freeze([
  { id: "setup", label: "Setup" },
  { id: "permissions", label: "Permissions" },
  { id: "checkins", label: "Check-ins" },
  { id: "shortcuts", label: "iPhone" },
  { id: "learning", label: "Learning" },
]);

const TAB_IDS = new Set(SETTINGS_TABS.map((t) => t.id));
const SECTION_IDS = new Set(PREFERENCE_SECTIONS.map((s) => s.id));

export const DEFAULT_SETTINGS_TAB = "preferences";
export const DEFAULT_PREFERENCE_SECTION = "setup";

export function isSettingsTab(id) {
  return TAB_IDS.has(id);
}

export function isPreferenceSection(id) {
  return SECTION_IDS.has(id);
}

/**
 * Resolves any top-level tab id ("preferences" | "appearance" | "connections")
 * or legacy/deep-link section id ("setup" | "permissions" | "checkins" | "shortcuts" | "learning")
 * into a concrete { tab, section } pair while preserving the current Preferences sub-section.
 */
export function resolveSettingsRoute(target, currentSection = DEFAULT_PREFERENCE_SECTION) {
  const safeSection = isPreferenceSection(currentSection)
    ? currentSection
    : DEFAULT_PREFERENCE_SECTION;

  if (isPreferenceSection(target)) {
    return { tab: "preferences", section: target };
  }
  if (isSettingsTab(target)) {
    return { tab: target, section: safeSection };
  }
  return { tab: DEFAULT_SETTINGS_TAB, section: safeSection };
}

/**
 * Overlay modals that can open on top of Settings (z >= 50) and must claim Escape first.
 */
export const OVERLAY_MODAL_IDS = Object.freeze([
  "storyViewerModal",
  "mediaLightboxModal",
  "onboardingModal",
  "connectionSetupModal",
  "fileDrawer",
  "sensesSettingsModal",
  "sandboxManageModal",
  "sandboxShareModal",
  "smartHomeModal",
  "widgetGalleryModal",
  "bcTasksModal",
  "bcStudioModal",
  "roomModal",
  "manageAgentModal",
]);

export function hasBlockingOverlayOpen(doc = globalThis.document) {
  if (!doc || typeof doc.getElementById !== "function") return false;
  return OVERLAY_MODAL_IDS.some((id) => {
    const el = doc.getElementById(id);
    return Boolean(el && !el.classList?.contains("hidden"));
  });
}

export function createSettingsState(initial = {}) {
  const route = resolveSettingsRoute(
    initial.tab ?? DEFAULT_SETTINGS_TAB,
    initial.section ?? DEFAULT_PREFERENCE_SECTION,
  );
  return {
    open: Boolean(initial.open),
    tab: route.tab,
    section: route.section,
  };
}
