// Explicit HTTP client for Inbox & Multi-Room endpoints (no implicit activeAgentId coupling).
const READ_STORAGE_KEY = "subcore_inbox_read_v1";

export function apiUrl(path, ownerAgentId = null) {
  if (typeof globalThis.resolveHubAssetUrl === "function") return globalThis.resolveHubAssetUrl(path, ownerAgentId);
  const base = globalThis.__TAURI__?.core?.invoke ? "http://127.0.0.1:8080" : "";
  if (!path) return "";
  if (/^https?:\/\//i.test(path)) return path;
  const full = `${base}${path.startsWith("/") ? path : `/${path}`}`;
  if (ownerAgentId && (path.startsWith("/gallery/") || path.startsWith("/sandbox/"))) {
    return `${full}${full.includes("?") ? "&" : "?"}agent=${encodeURIComponent(ownerAgentId)}`;
  }
  return full;
}

export async function apiFetch(path, { agentId = null, json = undefined, headers = {}, ...init } = {}) {
  const hdrs = new Headers(headers);
  if (agentId) hdrs.set("X-Subcore-Agent", agentId);
  const nextInit = { cache: "no-store", ...init, headers: hdrs };
  if (json !== undefined) {
    if (!hdrs.has("Content-Type")) hdrs.set("Content-Type", "application/json");
    nextInit.body = JSON.stringify(json);
  }
  const res = await fetch(apiUrl(path), nextInit);
  if (!res.ok) throw new Error((await res.text().catch(() => "")) || `HTTP ${res.status}`);
  return res.json();
}

export const fetchInbox = () => apiFetch("/api/inbox");
export const fetchPeerDmThread = (threadId) =>
  apiFetch(`/api/peer-dms/${encodeURIComponent(threadId)}`);
export const clearPeerDmThread = (threadId) =>
  apiFetch(`/api/peer-dms/${encodeURIComponent(threadId)}/clear`, { method: "POST" });
export const createRoom = (name, memberIds = []) =>
  apiFetch("/api/rooms", { method: "POST", json: { name, member_ids: memberIds } });
export const updateRoom = (roomId, patch) =>
  apiFetch(`/api/rooms/${encodeURIComponent(roomId)}`, { method: "PATCH", json: patch });
export const clearRoomHistory = (roomId) =>
  roomId === "general"
    ? apiFetch("/api/backchannel/clear", { method: "POST" })
    : apiFetch(`/api/rooms/${encodeURIComponent(roomId)}/clear`, { method: "POST" });
export const deleteRoom = (roomId) =>
  apiFetch(`/api/rooms/${encodeURIComponent(roomId)}`, { method: "DELETE" });
export const updateAgent = (agentId, patch) =>
  apiFetch(`/api/agents/${encodeURIComponent(agentId)}`, { method: "PATCH", json: patch });
export const deleteAgent = (agentId, { purgeData = true } = {}) =>
  apiFetch(`/api/agents/${encodeURIComponent(agentId)}?purge_data=${purgeData ? "true" : "false"}`, { method: "DELETE" });

export const threadKey = (kind, id) => `${kind}:${id}`;

export function loadReadMap() {
  try {
    const parsed = JSON.parse(localStorage.getItem(READ_STORAGE_KEY) || "{}");
    return parsed && typeof parsed === "object" ? parsed : {};
  } catch { return {}; }
}

export function saveReadId(kind, id, messageId) {
  const num = Number(messageId);
  const map = loadReadMap();
  if (!id || !Number.isFinite(num) || num <= 0) return map;
  const key = threadKey(kind, id);
  if (Number(map[key] || 0) < num) {
    map[key] = num;
    try { localStorage.setItem(READ_STORAGE_KEY, JSON.stringify(map)); } catch {}
  }
  return map;
}

export function isThreadUnread(kind, id, lastMessageId, readMap, activeThread) {
  if (lastMessageId == null) return false;
  if (activeThread && activeThread.kind === kind && activeThread.id === id) return false;
  return Number(lastMessageId) > Number(readMap[threadKey(kind, id)] || 0);
}
