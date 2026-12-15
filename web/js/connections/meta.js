// Pure metadata, grouping, and presentation helpers for the Connections directory.

const CATEGORY_ORDER = ["agent", "host"];

const CATEGORY_META = {
  agent: {
    title: "Agent",
    scopeFallback: "Selected agent",
  },
  host: {
    title: "Host & Room",
    scopeFallback: "This Mac · shared",
  },
};

const SETUP_FIELD_IDS = new Set([
  "bluesky",
  "room_lights",
  "ambient_vision",
  "ambient_soundscape",
]);

const ICONS = {
  bluesky: `<svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><circle cx="12" cy="12" r="4"/><path d="M16 8v5a3 3 0 0 0 6 0v-1a10 10 0 1 0-4 8"/></svg>`,
  apple_music: `<svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M9 18V5l12-2v13"/><circle cx="6" cy="18" r="3"/><circle cx="18" cy="16" r="3"/></svg>`,
  web_discovery: `<svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><circle cx="12" cy="12" r="10"/><path d="M2 12h20"/><path d="M12 2a15.3 15.3 0 0 1 4 10 15.3 15.3 0 0 1-4 10 15.3 15.3 0 0 1-4-10 15.3 15.3 0 0 1 4-10z"/></svg>`,
  creative_builds: `<svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><polyline points="16 18 22 12 16 6"/><polyline points="8 6 2 12 8 18"/></svg>`,
  physiology: `<svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><polyline points="22 12 18 12 15 21 9 3 6 12 2 12"/></svg>`,
  room_lights: `<svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M9 18h6"/><path d="M10 22h4"/><path d="M12 2a7 7 0 0 0-4 12.7V17h8v-2.3A7 7 0 0 0 12 2z"/></svg>`,
  ambient_vision: `<svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M2 12s3.5-7 10-7 10 7 10 7-3.5 7-10 7-10-7-10-7Z"/><circle cx="12" cy="12" r="3"/></svg>`,
  ambient_soundscape: `<svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M2 10v4"/><path d="M6 6v12"/><path d="M10 3v18"/><path d="M14 8v8"/><path d="M18 5v14"/><path d="M22 10v4"/></svg>`,
  default: `<svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M12 22v-5"/><path d="M9 8V2"/><path d="M15 8V2"/><path d="M18 8v5a4 4 0 0 1-4 4h-4a4 4 0 0 1-4-4V8Z"/></svg>`,
};

export const SLIDERS_ICON_SVG = `<svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><line x1="4" y1="21" x2="4" y2="14"/><line x1="4" y1="10" x2="4" y2="3"/><line x1="12" y1="21" x2="12" y2="12"/><line x1="12" y1="8" x2="12" y2="3"/><line x1="20" y1="21" x2="20" y2="16"/><line x1="20" y1="12" x2="20" y2="3"/><line x1="1" y1="14" x2="7" y2="14"/><line x1="9" y1="8" x2="15" y2="8"/><line x1="17" y1="16" x2="23" y2="16"/></svg>`;

export const PULSE_ICON_SVG = `<svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><polyline points="22 12 18 12 15 21 9 3 6 12 2 12"/></svg>`;

export function getConnectionIcon(id) {
  return ICONS[id] || ICONS.default;
}

export function hasSetupFields(item) {
  if (!item) return false;
  if (SETUP_FIELD_IDS.has(item.id)) return true;
  return Boolean(item.fields && Object.keys(item.fields).length > 0);
}

export function getPermissionOptions(item) {
  if (item?.supports_autonomous) {
    return [
      { value: "off", label: "Off", fullLabel: "Off", title: "Disabled" },
      { value: "read_only", label: "Read", fullLabel: "Read only", title: "Read only — observe without acting" },
      { value: "ask", label: "Ask", fullLabel: "Ask", title: "Ask — confirm before acting" },
      { value: "autonomous", label: "Auto", fullLabel: "Autonomous", title: "Autonomous — act independently" },
    ];
  }
  return [
    { value: "off", label: "Off", fullLabel: "Off", title: "Disabled" },
    { value: "read_only", label: "Read", fullLabel: "Read only", title: "Read only — observe without acting" },
  ];
}

export function getActivePermission(item) {
  if (!item || !item.enabled) return "off";
  return item.permission || "read_only";
}

export function describeConnection(item) {
  if (!item) return { detail: "", stateNote: "", stateTone: "" };
  const isOff = !item.enabled || item.status === "off";
  if (isOff) {
    return {
      detail: item.summary || item.status_detail || "",
      stateNote: "",
      stateTone: "",
    };
  }
  const detail = item.status_detail || item.summary || "";
  if (item.status === "unconfigured") {
    return { detail, stateNote: "Needs setup", stateTone: "is-warn" };
  }
  if (item.status === "offline") {
    return { detail, stateNote: "Offline", stateTone: "is-muted" };
  }
  return { detail, stateNote: "", stateTone: "" };
}

export function groupConnections(items, { agentName = "" } = {}) {
  const buckets = new Map();
  for (const item of Array.isArray(items) ? items : []) {
    const key = String(item?.category || "other").trim().toLowerCase() || "other";
    if (!buckets.has(key)) buckets.set(key, []);
    buckets.get(key).push(item);
  }

  const orderedKeys = [
    ...CATEGORY_ORDER.filter((k) => buckets.has(k)),
    ...[...buckets.keys()].filter((k) => !CATEGORY_ORDER.includes(k)),
  ];

  return orderedKeys.map((key) => {
    const list = buckets.get(key) || [];
    const meta = CATEGORY_META[key] || {
      title: key.charAt(0).toUpperCase() + key.slice(1).replaceAll("_", " "),
      scopeFallback: "",
    };
    const scope = key === "agent" ? (agentName || meta.scopeFallback) : meta.scopeFallback;
    const activeCount = list.filter((it) => it.enabled && it.status !== "off").length;
    return {
      key,
      title: meta.title,
      scope,
      activeCount,
      totalCount: list.length,
      items: list,
    };
  });
}

export function summarizeActiveCount(items) {
  const list = Array.isArray(items) ? items : [];
  if (list.length === 0) return "";
  const active = list.filter((it) => it.enabled && it.status !== "off").length;
  return `${active} of ${list.length} active`;
}

export function escapeConnHtml(value) {
  return String(value ?? "")
    .replaceAll("&", "&amp;")
    .replaceAll("<", "&lt;")
    .replaceAll(">", "&gt;")
    .replaceAll('"', "&quot;")
    .replaceAll("'", "&#39;");
}
