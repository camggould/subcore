import assert from "node:assert/strict";
import test from "node:test";
import {
  FALLBACK_INGEST_ENDPOINT,
  SHORTCUT_PRESETS,
  describeSaveOutcome,
  describeTokenState,
  formatPresetJson,
  formatRelativeTime,
  formatSignalEvent,
  resolveIngestEndpoint,
  summarizeIphoneStatus,
} from "./meta.js";

test("resolveIngestEndpoint uses remote Tailnet/LAN origin and falls back on localhost or tauri", () => {
  assert.equal(
    resolveIngestEndpoint({ protocol: "https:", hostname: "mac.example.ts.net", origin: "https://mac.example.ts.net" }),
    "https://mac.example.ts.net/api/ingest/ios",
  );
  assert.equal(
    resolveIngestEndpoint({ protocol: "http:", hostname: "192.168.1.40", origin: "http://192.168.1.40:8080" }),
    "http://192.168.1.40:8080/api/ingest/ios",
  );
  assert.equal(
    resolveIngestEndpoint({ protocol: "http:", hostname: "127.0.0.1", origin: "http://127.0.0.1:8080" }),
    FALLBACK_INGEST_ENDPOINT,
  );
  assert.equal(
    resolveIngestEndpoint({ protocol: "tauri:", hostname: "localhost", origin: "tauri://localhost" }),
    FALLBACK_INGEST_ENDPOINT,
  );
  assert.equal(resolveIngestEndpoint(null), FALLBACK_INGEST_ENDPOINT);
});

test("describeTokenState distinguishes app, env, and open Tailnet states", () => {
  assert.deepEqual(describeTokenState("app"), { label: "Token active", tone: "is-ok", canClear: true });
  assert.deepEqual(describeTokenState("env"), { label: "From .env", tone: "is-ok", canClear: false });
  assert.deepEqual(describeTokenState("none"), { label: "Open Tailnet", tone: "is-muted", canClear: false });
});

test("formatPresetJson outputs valid JSON for every preset and falls back safely", () => {
  for (const preset of SHORTCUT_PRESETS) {
    const parsed = JSON.parse(formatPresetJson(preset.id));
    assert.equal(parsed.event_type, preset.payload.event_type);
  }
  const fallback = JSON.parse(formatPresetJson("unknown_id"));
  assert.equal(fallback.event_type, "arrived_home");
});

test("summarizeIphoneStatus formats paired devices, signals, and unpaired defaults", () => {
  const now = Date.parse("2026-12-15T12:00:00Z");

  assert.deepEqual(
    summarizeIphoneStatus(
      {
        device_count: 1,
        devices: [{ name: "Studio iPhone" }],
        last_signal: { event_type: "arrived_home", updated_at: "2026-12-15T11:48:00Z" },
      },
      now,
    ),
    { headline: "Studio iPhone", detail: "Arrived home · 12m ago", hasActivity: true },
  );

  assert.deepEqual(
    summarizeIphoneStatus(
      {
        device_count: 2,
        devices: [{ name: "Phone A" }, { name: "Phone B" }],
        last_signal: null,
      },
      now,
    ),
    { headline: "2 iPhones paired", detail: "Paired · Waiting for first signal", hasActivity: true },
  );

  assert.deepEqual(
    summarizeIphoneStatus({ device_count: 0, devices: [], last_signal: null }, now),
    {
      headline: "iPhone",
      detail: "Connect in the Subcore iOS app (Settings → Mac Hub)",
      hasActivity: false,
    },
  );
});

test("describeSaveOutcome reports .env fallback accurately when clearing override", () => {
  assert.deepEqual(describeSaveOutcome("abc", { source: "app" }), {
    text: "Saved — active immediately.",
    tone: "ok",
  });
  assert.deepEqual(describeSaveOutcome("", { source: "env" }), {
    text: "App override cleared — using .env token.",
    tone: "muted",
  });
  assert.deepEqual(describeSaveOutcome("", { source: "none" }), {
    text: "Token cleared — open Tailnet.",
    tone: "muted",
  });
});

test("formatSignalEvent and formatRelativeTime handle custom events and bounds", () => {
  assert.equal(formatSignalEvent("focus_changed"), "Focus changed");
  assert.equal(formatSignalEvent("custom_trigger"), "Custom trigger");
  const base = Date.parse("2026-12-15T12:00:00Z");
  assert.equal(formatRelativeTime("2026-12-15T11:59:40Z", base), "just now");
  assert.equal(formatRelativeTime("2026-12-15T09:00:00Z", base), "3h ago");
  assert.equal(formatRelativeTime("2026-12-13T12:00:00Z", base), "2d ago");
  assert.equal(formatRelativeTime("not-a-date", base), "");
});
