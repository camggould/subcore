// Per-agent Flow Studio hue-breathing palettes and deterministic phase desync.
// Mirrors ios/Subcore/FlowStudioCard.swift so desktop and mobile assign the exact
// same distinct color band and wave phase offset to each agent.

export const UNISON_HUE_STOPS = [206, 188, 258, 308, 16, 206];

// Curated, well-separated hue-breathing bands (~55–65° apart around the hue wheel)
// so simultaneously active agents in group chats stay visually distinct at all times.
export const AGENT_PALETTE_BANDS = [
  [204, 186, 224, 204], // Cobalt / Cyan
  [268, 248, 292, 268], // Violet / Orchid
  [12, 354, 30, 12],    // Coral / Rose
  [156, 138, 174, 156], // Emerald / Teal
  [318, 298, 338, 318], // Magenta / Berry
  [40, 26, 54, 40],     // Amber / Gold
];

const FNV_OFFSET_64 = 14695981039346656037n;
const FNV_PRIME_64 = 1099511628211n;
const MASK_64 = 0xffffffffffffffffn;
const HUE_CYCLE_SECS = 28;
const UTF8_ENCODER = new TextEncoder();

/**
 * Stable FNV-1a 64-bit hash + SplitMix64 avalanche finalizer (bit-identical to iOS UInt64).
 */
export function stableHash(seed) {
  const bytes = UTF8_ENCODER.encode(String(seed ?? ""));
  let hash = FNV_OFFSET_64;
  for (let i = 0; i < bytes.length; i += 1) {
    hash ^= BigInt(bytes[i]);
    hash = (hash * FNV_PRIME_64) & MASK_64;
  }
  hash ^= hash >> 30n;
  hash = (hash * 0xbf58476d1ce4e5b9n) & MASK_64;
  hash ^= hash >> 27n;
  hash = (hash * 0x94d049bb133111ebn) & MASK_64;
  hash ^= hash >> 31n;
  return hash;
}

/**
 * Deterministic wave time offset (seconds) seeded from an agent/card ID so
 * multiple cards never animate in lockstep.
 */
export function phaseOffset(seed) {
  const key = String(seed ?? "");
  if (!key) return 0;
  return Number(stableHash(key) % 2300n) / 100;
}

/**
 * Extracts HSV hue degrees [0, 360) from a 6-digit hex color when saturation >= 0.25.
 * Returns null for neutral/gray or invalid strings so neutral accents fall back to hashing.
 */
export function accentHueDegrees(hexString) {
  if (typeof hexString !== "string") return null;
  const cleaned = hexString.trim().replace(/^#/, "");
  if (!/^[0-9a-fA-F]{6}$/.test(cleaned)) return null;
  const val = parseInt(cleaned, 16);
  const r = ((val >> 16) & 0xff) / 255;
  const g = ((val >> 8) & 0xff) / 255;
  const b = (val & 0xff) / 255;
  const max = Math.max(r, g, b);
  const min = Math.min(r, g, b);
  const d = max - min;
  const s = max === 0 ? 0 : d / max;
  if (s < 0.25) return null;
  let h = 0;
  if (d !== 0) {
    if (max === r) h = ((g - b) / d + (g < b ? 6 : 0)) / 6;
    else if (max === g) h = ((b - r) / d + 2) / 6;
    else h = ((r - g) / d + 4) / 6;
  }
  return h * 360;
}

function nearestBandIndex(hueDeg) {
  let bestIdx = 0;
  let bestDist = 360;
  for (let idx = 0; idx < AGENT_PALETTE_BANDS.length; idx += 1) {
    const center = AGENT_PALETTE_BANDS[idx][0];
    const raw = Math.abs(hueDeg - center) % 360;
    const dist = Math.min(raw, 360 - raw);
    if (dist < bestDist) {
      bestDist = dist;
      bestIdx = idx;
    }
  }
  return bestIdx;
}

/**
 * Assigns collision-free per-agent palette bands for a group chat roster.
 * Prefers each agent's own accent hue band when unclaimed, and probes deterministically
 * to an unused band when multiple agents share a similar/default accent.
 */
export function distinctPaletteMap(participants) {
  const result = new Map();
  if (!Array.isArray(participants) || !participants.length) return result;

  const sorted = participants
    .filter((p) => p && typeof p.id === "string" && p.id.length > 0)
    .slice()
    .sort((a, b) => (a.id < b.id ? -1 : a.id > b.id ? 1 : 0));

  const usedBands = new Set();
  const count = AGENT_PALETTE_BANDS.length;
  const countBig = BigInt(count);

  for (const entry of sorted) {
    const hue = accentHueDegrees(entry.accent ?? entry.accentHex ?? null);
    const preferred =
      hue !== null ? nearestBandIndex(hue) : Number(stableHash(entry.id) % countBig);

    let chosen;
    if (!usedBands.has(preferred)) {
      chosen = preferred;
    } else if (usedBands.size < count) {
      const hashStart = Number(stableHash(entry.id) % countBig);
      chosen = hashStart;
      for (let step = 0; step < count; step += 1) {
        const candidate = (hashStart + step) % count;
        if (!usedBands.has(candidate)) {
          chosen = candidate;
          break;
        }
      }
    } else {
      chosen = Number(stableHash(entry.id) % countBig);
    }

    usedBands.add(chosen);
    result.set(entry.id, AGENT_PALETTE_BANDS[chosen]);
  }
  return result;
}

/**
 * Fallback single-agent palette band when no room roster map is available.
 */
export function paletteStops(agentId, accentHex = null) {
  const hue = accentHueDegrees(accentHex);
  if (hue !== null) {
    return AGENT_PALETTE_BANDS[nearestBandIndex(hue)];
  }
  const key = String(agentId ?? "");
  if (!key) return UNISON_HUE_STOPS;
  return AGENT_PALETTE_BANDS[Number(stableHash(key) % BigInt(AGENT_PALETTE_BANDS.length))];
}

/**
 * Samples a smoothstep shortest-arc hue from `stops` over a 28s breathing cycle.
 */
export function sampleHue(t, stops = UNISON_HUE_STOPS) {
  if (!Array.isArray(stops) || stops.length < 2) {
    return Array.isArray(stops) && stops.length === 1 ? stops[0] : 206;
  }
  const phase01 = (((t % HUE_CYCLE_SECS) + HUE_CYCLE_SECS) % HUE_CYCLE_SECS) / HUE_CYCLE_SECS;
  const n = stops.length - 1;
  const scaled = phase01 * n;
  const i = Math.min(n - 1, Math.max(0, Math.floor(scaled)));
  const f = scaled - i;
  const s = f * f * (3 - 2 * f);
  const h0 = stops[i];
  const h1 = stops[i + 1];
  let diff = h1 - h0;
  if (diff > 180) diff -= 360;
  if (diff < -180) diff += 360;
  return (((h0 + diff * s) % 360) + 360) % 360;
}

export function sampleUnisonHue(phase01) {
  return sampleHue(phase01 * HUE_CYCLE_SECS, UNISON_HUE_STOPS);
}
