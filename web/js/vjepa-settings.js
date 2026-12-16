// Native ES module: V-JEPA 2 live vision settings & honest sidecar status probe.

function apiUrl(path) {
  return typeof globalThis.resolveHubAssetUrl === "function" ? globalThis.resolveHubAssetUrl(path) : path;
}

export async function syncVjepaSettings(cfg) {
  if (!cfg) return;
  const toggle = document.getElementById("cfgVjepaToggle");
  const fields = document.getElementById("cfgVjepaFields");
  const urlEl = document.getElementById("cfgVjepaUrl");
  const labelEl = document.getElementById("cfgVjepaLabel");
  const enabled = !!cfg.vjepa_enabled;
  if (toggle) toggle.setAttribute("aria-checked", enabled ? "true" : "false");
  if (fields) fields.classList.toggle("hidden", !enabled);
  if (urlEl) urlEl.value = cfg.vjepa_url || "";
  if (!labelEl) return;
  if (!enabled) {
    labelEl.textContent = "Off";
    return;
  }
  labelEl.textContent = "Checking sidecar…";
  try {
    const res = await fetch(apiUrl("/api/vision/vjepa/status"));
    if (!res.ok) throw new Error();
    const snap = await res.json();
    const dev = snap?.health?.device;
    labelEl.textContent = snap?.reachable
      ? (dev && dev !== "unloaded" ? `Active · ${dev}` : "Active · standby")
      : "Sidecar offline (using heuristic fallback)";
  } catch {
    labelEl.textContent = "Enabled";
  }
}

export function readVjepaConfigPayload() {
  const toggle = document.getElementById("cfgVjepaToggle");
  if (!toggle) return {};
  return {
    vjepa_enabled: toggle.getAttribute("aria-checked") === "true",
    vjepa_url: (document.getElementById("cfgVjepaUrl")?.value || "").trim(),
  };
}

function wireVjepaToggle() {
  const toggle = document.getElementById("cfgVjepaToggle");
  toggle?.addEventListener("click", () => {
    const next = toggle.getAttribute("aria-checked") !== "true";
    toggle.setAttribute("aria-checked", next ? "true" : "false");
    document.getElementById("cfgVjepaFields")?.classList.toggle("hidden", !next);
    const labelEl = document.getElementById("cfgVjepaLabel");
    if (labelEl) labelEl.textContent = next ? "On — save to apply" : "Off — save to apply";
  });
}

if (typeof document !== "undefined") {
  if (document.readyState === "loading") document.addEventListener("DOMContentLoaded", wireVjepaToggle, { once: true });
  else wireVjepaToggle();
}
