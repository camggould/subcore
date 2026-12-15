// Pure presentation and formatting helpers for the iPhone & Shortcuts settings panel.

export const FALLBACK_INGEST_ENDPOINT = "https://your-mac.ts.net/api/ingest/ios";

export const SHORTCUT_PRESETS = [
  {
    id: "arrived_home",
    label: "Arrive Home",
    payload: {
      event_type: "arrived_home",
      location_context: "home",
      focus_mode: "none",
      is_charging: false,
    },
  },
  {
    id: "left_home",
    label: "Leave Home",
    payload: {
      event_type: "left_home",
      location_context: "away",
      focus_mode: "none",
      is_charging: false,
    },
  },
  {
    id: "focus_work",
    label: "Focus",
    payload: {
      event_type: "focus_changed",
      focus_mode: "work",
    },
  },
  {
    id: "bedtime",
    label: "Wind Down",
    payload: {
      event_type: "bedtime",
      location_context: "home",
      focus_mode: "sleep",
      is_charging: true,
    },
  },
];

const EVENT_LABELS = {
  arrived_home: "Arrived home",
  arriving_home: "Arriving home",
  left_home: "Left home",
  commute_start: "Commuting",
  focus_changed: "Focus changed",
  focus_change: "Focus changed",
  charging_night: "Wind down",
  bedtime: "Wind down",
  wake_up: "Woke up",
  health_sync: "Health synced",
  manual_mood: "Mood check-in",
  state_ping: "Status ping",
};

export function formatPresetJson(presetId) {
  const preset =
    SHORTCUT_PRESETS.find((p) => p.id === presetId) || SHORTCUT_PRESETS[0];
  return JSON.stringify(preset.payload, null, 2);
}

export function resolveIngestEndpoint(locationObj) {
  if (!locationObj || typeof locationObj.origin !== "string") {
    return FALLBACK_INGEST_ENDPOINT;
  }
  const protocol = String(locationObj.protocol || "");
  const hostname = String(locationObj.hostname || "").toLowerCase();
  const isRemoteHttp =
    (protocol === "https:" || protocol === "http:") &&
    hostname !== "" &&
    hostname !== "localhost" &&
    hostname !== "127.0.0.1" &&
    hostname !== "::1" &&
    hostname !== "[::1]";
  if (!isRemoteHttp) return FALLBACK_INGEST_ENDPOINT;
  return `${locationObj.origin.replace(/\/+$/, "")}/api/ingest/ios`;
}

export function describeTokenState(source) {
  if (source === "app") {
    return { label: "Token active", tone: "is-ok", canClear: true };
  }
  if (source === "env") {
    return { label: "From .env", tone: "is-ok", canClear: false };
  }
  return { label: "Open Tailnet", tone: "is-muted", canClear: false };
}

export function formatSignalEvent(eventType) {
  const key = String(eventType || "").trim().toLowerCase();
  if (!key) return "Signal received";
  if (EVENT_LABELS[key]) return EVENT_LABELS[key];
  const spaced = key.replace(/[_-]+/g, " ");
  return spaced.charAt(0).toUpperCase() + spaced.slice(1);
}

export function formatRelativeTime(isoString, nowMs = Date.now()) {
  if (!isoString) return "";
  const ts = Date.parse(isoString);
  if (!Number.isFinite(ts)) return "";
  const diffSec = Math.max(0, Math.round((nowMs - ts) / 1000));
  if (diffSec < 45) return "just now";
  const diffMin = Math.round(diffSec / 60);
  if (diffMin < 60) return `${diffMin}m ago`;
  const diffHr = Math.round(diffMin / 60);
  if (diffHr < 24) return `${diffHr}h ago`;
  const diffDay = Math.round(diffHr / 24);
  return `${diffDay}d ago`;
}

export function summarizeIphoneStatus(data, nowMs = Date.now()) {
  const devices = Array.isArray(data?.devices) ? data.devices : [];
  const deviceCount =
    typeof data?.device_count === "number" ? data.device_count : devices.length;
  const firstDeviceName =
    String(devices[0]?.name || "").trim() || "iPhone";
  const lastSignal = data?.last_signal || null;

  let headline = "iPhone";
  if (deviceCount === 1) {
    headline = firstDeviceName;
  } else if (deviceCount > 1) {
    headline = `${deviceCount} iPhones paired`;
  }

  if (lastSignal?.event_type) {
    const label = formatSignalEvent(lastSignal.event_type);
    const ago = formatRelativeTime(lastSignal.updated_at, nowMs);
    return {
      headline,
      detail: ago ? `${label} · ${ago}` : label,
      hasActivity: true,
    };
  }

  if (deviceCount > 0) {
    return {
      headline,
      detail: "Paired · Waiting for first signal",
      hasActivity: true,
    };
  }

  return {
    headline,
    detail: "Connect in the Subcore iOS app (Settings → Mac Hub)",
    hasActivity: false,
  };
}

export function describeSaveOutcome(requestedToken, responseData) {
  const trimmed = String(requestedToken || "").trim();
  if (trimmed) {
    return { text: "Saved — active immediately.", tone: "ok" };
  }
  if (responseData?.source === "env") {
    return { text: "App override cleared — using .env token.", tone: "muted" };
  }
  return { text: "Token cleared — open Tailnet.", tone: "muted" };
}
