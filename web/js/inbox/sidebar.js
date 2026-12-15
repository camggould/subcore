// Desktop left-sidebar collapse state, persistence, and responsive layout helpers.

export const SIDEBAR_STORAGE_KEY = "subcore_sidebar_collapsed_v1";
export const DESKTOP_BREAKPOINT_PX = 768;

function resolveStorage(storage) {
  if (storage !== undefined) return storage;
  try {
    return globalThis.localStorage ?? null;
  } catch {
    return null;
  }
}

export function loadSidebarCollapsed(storage) {
  const store = resolveStorage(storage);
  if (!store || typeof store.getItem !== "function") return false;
  try {
    const raw = store.getItem(SIDEBAR_STORAGE_KEY);
    return raw === "1" || raw === "true";
  } catch {
    return false;
  }
}

export function saveSidebarCollapsed(collapsed, storage) {
  const store = resolveStorage(storage);
  if (!store || typeof store.setItem !== "function") return;
  try {
    store.setItem(SIDEBAR_STORAGE_KEY, collapsed ? "1" : "0");
  } catch {}
}

export function isDesktopViewport(viewportWidth) {
  const width =
    viewportWidth !== undefined
      ? Number(viewportWidth)
      : Number(globalThis.innerWidth || 0);
  return Number.isFinite(width) && width >= DESKTOP_BREAKPOINT_PX;
}

export function computeSidebarLayoutState({ collapsed, viewportWidth } = {}) {
  const persistedCollapsed = Boolean(collapsed);
  const desktop = isDesktopViewport(viewportWidth);
  const effectivelyCollapsed = desktop && persistedCollapsed;
  return {
    isDesktop: desktop,
    persistedCollapsed,
    effectivelyCollapsed,
    railHidden: effectivelyCollapsed,
    toggleAriaExpanded: persistedCollapsed ? "false" : "true",
    toggleLabel: persistedCollapsed ? "Show sidebar" : "Hide sidebar",
    toggleTitle: persistedCollapsed ? "Show sidebar (⌘B)" : "Hide sidebar (⌘B)",
  };
}

export function applySidebarLayout(elements = {}, opts = {}) {
  const layout = computeSidebarLayoutState(opts);
  const { shell, body, rail, toggleBtn, composeMenu, composeBtn } = elements;
  const attrVal = layout.persistedCollapsed ? "true" : "false";

  shell?.setAttribute("data-sidebar-collapsed", attrVal);
  body?.setAttribute("data-sidebar-collapsed", attrVal);

  if (rail) {
    rail.inert = layout.railHidden;
    if (layout.railHidden) rail.setAttribute("aria-hidden", "true");
    else rail.removeAttribute("aria-hidden");
  }

  if (toggleBtn) {
    toggleBtn.setAttribute("aria-expanded", layout.toggleAriaExpanded);
    toggleBtn.setAttribute("aria-label", layout.toggleLabel);
    toggleBtn.title = layout.toggleTitle;
    toggleBtn.classList.toggle("is-collapsed", layout.persistedCollapsed);
  }

  if (layout.effectivelyCollapsed) {
    composeMenu?.classList.add("hidden");
    composeBtn?.setAttribute("aria-expanded", "false");
    const activeEl = opts.activeElement ?? globalThis.document?.activeElement;
    if (activeEl && typeof rail?.contains === "function" && rail.contains(activeEl)) {
      toggleBtn?.focus?.();
    }
  }

  return layout;
}
