// Pub/sub store for the Inbox-first Web UI (threads, Contact Card drawer, Light/Dark theme).
import { fetchInbox, isThreadUnread, loadReadMap, saveReadId } from "./api.js";
import { formatPeerPairTitle } from "./peer-dms-meta.js";
import { loadSidebarCollapsed, saveSidebarCollapsed } from "./sidebar.js";

const THEME_KEY = "subcore_theme";
const THREAD_KEY = "subcore_active_thread_v1";

function initialTheme() {
  const param = new URLSearchParams(window.location.search).get("theme");
  if (param === "light" || param === "dark") return param;
  const saved = localStorage.getItem(THEME_KEY);
  return saved === "light" || saved === "dark" ? saved : "dark";
}

function initialThread() {
  try {
    const raw = JSON.parse(localStorage.getItem(THREAD_KEY) || "null");
    if (
      raw &&
      (raw.kind === "dm" || raw.kind === "room" || raw.kind === "peer_dm") &&
      typeof raw.id === "string" &&
      raw.id
    ) return raw;
  } catch {}
  return { kind: "dm", id: localStorage.getItem("subcore_active_agent") || "primary" };
}

const listeners = new Set();
const bootThread = initialThread();

export const inboxState = {
  inbox: { dms: [], rooms: [], peer_dms: [], server_ts: null },
  activeThread: bootThread,
  railTab: bootThread.kind === "peer_dm" ? "peers" : "inbox",
  contactCard: { open: false, agentId: null },
  connectionsOpen: false,
  searchQuery: "",
  mobilePane: "thread",
  sidebarCollapsed: loadSidebarCollapsed(),
  theme: initialTheme(),
  readMap: loadReadMap(),
  loaded: false,
};

export function subscribe(fn) {
  listeners.add(fn);
  return () => listeners.delete(fn);
}

export function notify() {
  for (const fn of listeners) { try { fn(inboxState); } catch {} }
}

export function applyTheme(theme, persist = true) {
  const next = theme === "light" ? "light" : "dark";
  inboxState.theme = next;
  document.documentElement.setAttribute("data-theme", next);
  if (persist) { try { localStorage.setItem(THEME_KEY, next); } catch {} }
  notify();
}

export function setSearchQuery(q) {
  inboxState.searchQuery = String(q || "");
  notify();
}

export function setRailTab(tab) {
  const next = tab === "peers" ? "peers" : "inbox";
  if (inboxState.railTab === next) return;
  inboxState.railTab = next;
  notify();
}

export function setMobilePane(pane) {
  inboxState.mobilePane = pane === "inbox" ? "inbox" : "thread";
  notify();
}

export function setSidebarCollapsed(collapsed, persist = true) {
  const next = Boolean(collapsed);
  inboxState.sidebarCollapsed = next;
  if (persist) saveSidebarCollapsed(next);
  notify();
}

export function toggleSidebarCollapsed() {
  setSidebarCollapsed(!inboxState.sidebarCollapsed, true);
}

export function persistThread(thread) {
  try { localStorage.setItem(THREAD_KEY, JSON.stringify(thread)); } catch {}
}

export const getDmSummary = (agentId) => inboxState.inbox.dms.find((d) => d.agent_id === agentId) || null;
export const getRoomSummary = (roomId) => inboxState.inbox.rooms.find((r) => r.room_id === roomId) || null;
export const getPeerDmSummary = (threadId) => inboxState.inbox.peer_dms.find((p) => p.thread_id === threadId) || null;

export function setDmStoryState(agentId, unseenCount) {
  const dm = getDmSummary(agentId);
  const next = Math.max(0, Number(unseenCount || 0));
  if (!dm || Number(dm.unseen_stories || 0) === next) return;
  dm.unseen_stories = next;
  notify();
}

export function markActiveThreadRead() {
  const { kind, id } = inboxState.activeThread;
  const item = kind === "dm" ? getDmSummary(id) : kind === "room" ? getRoomSummary(id) : getPeerDmSummary(id);
  if (item?.last_message_id != null) {
    inboxState.readMap = saveReadId(kind, id, item.last_message_id);
  }
}

export function hasUnreadPeerDms() {
  const active = inboxState.connectionsOpen ? null : inboxState.activeThread;
  return inboxState.inbox.peer_dms.some((p) =>
    isThreadUnread("peer_dm", p.thread_id, p.last_message_id, inboxState.readMap, active),
  );
}

export function getPeerDmThreads() {
  const q = inboxState.searchQuery.trim().toLowerCase();
  const items = inboxState.inbox.peer_dms.map((p) => ({
    kind: "peer_dm",
    id: p.thread_id,
    name: formatPeerPairTitle(p.participants, p.thread_id),
    sortAt: p.last_at || "",
    data: p,
  }));
  items.sort((a, b) => {
    if (b.sortAt !== a.sortAt) return b.sortAt.localeCompare(a.sortAt);
    return a.name.toLowerCase().localeCompare(b.name.toLowerCase());
  });
  if (!q) return items;
  return items.filter((item) => {
    if (item.name.toLowerCase().includes(q)) return true;
    if (String(item.data.last_snippet || "").toLowerCase().includes(q)) return true;
    return (item.data.participants || []).some((p) => (p.name || "").toLowerCase().includes(q));
  });
}

export function getUnifiedThreads() {
  const q = inboxState.searchQuery.trim().toLowerCase();
  const items = [
    ...inboxState.inbox.dms.map((d) => ({ kind: "dm", id: d.agent_id, name: d.name || d.agent_id, sortAt: d.last_at || "", data: d })),
    ...inboxState.inbox.rooms.map((r) => ({ kind: "room", id: r.room_id, name: r.name || r.room_id, sortAt: r.last_at || "", data: r })),
  ];
  items.sort((a, b) => {
    if (b.sortAt !== a.sortAt) return b.sortAt.localeCompare(a.sortAt);
    if (a.kind !== b.kind) return a.kind === "dm" ? -1 : 1;
    return a.name.toLowerCase().localeCompare(b.name.toLowerCase());
  });
  if (!q) return items;
  return items.filter((item) => {
    if (item.name.toLowerCase().includes(q)) return true;
    if (String(item.data.last_snippet || "").toLowerCase().includes(q)) return true;
    if (item.kind === "room") return (item.data.members || []).some((m) => (m.name || "").toLowerCase().includes(q));
    return String(item.data.tagline || "").toLowerCase().includes(q);
  });
}

let refreshSeq = 0;

export async function refreshInbox() {
  const seq = ++refreshSeq;
  try {
    const data = await fetchInbox();
    if (seq !== refreshSeq) return inboxState.inbox;
    inboxState.inbox = {
      dms: Array.isArray(data.dms) ? data.dms : [],
      rooms: Array.isArray(data.rooms) ? data.rooms : [],
      peer_dms: Array.isArray(data.peer_dms) ? data.peer_dms : [],
      server_ts: data.server_ts || null,
    };
    const cur = inboxState.activeThread;
    if (cur.kind === "dm" && inboxState.inbox.dms.length && !getDmSummary(cur.id)) {
      inboxState.activeThread = { kind: "dm", id: inboxState.inbox.dms[0].agent_id };
      persistThread(inboxState.activeThread);
    } else if (cur.kind === "room" && inboxState.inbox.rooms.length && !getRoomSummary(cur.id)) {
      inboxState.activeThread = { kind: "room", id: inboxState.inbox.rooms[0].room_id };
      persistThread(inboxState.activeThread);
    } else if (cur.kind === "peer_dm" && !getPeerDmSummary(cur.id)) {
      if (inboxState.inbox.peer_dms.length) {
        inboxState.activeThread = { kind: "peer_dm", id: inboxState.inbox.peer_dms[0].thread_id };
      } else if (inboxState.inbox.dms.length) {
        inboxState.activeThread = { kind: "dm", id: inboxState.inbox.dms[0].agent_id };
        inboxState.railTab = "inbox";
      }
      persistThread(inboxState.activeThread);
    }
    markActiveThreadRead();
    inboxState.loaded = true;
    notify();
  } catch {}
  return inboxState.inbox;
}
