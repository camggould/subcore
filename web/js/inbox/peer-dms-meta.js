// Pure formatting and grouping helpers for Peer-to-Peer Agent DM threads (zero DOM deps).
const TIME_GAP_MS = 10 * 60 * 1000;

export function formatPeerPairTitle(participants = [], fallbackId = "") {
  const names = (Array.isArray(participants) ? participants : [])
    .map((p) => (p?.name || p?.id || "").trim())
    .filter(Boolean);
  if (names.length >= 2) return `${names[0]} · ${names[1]}`;
  if (names.length === 1) return names[0];
  return String(fallbackId || "Peer DM").replace(/__/g, " · ");
}

export function resolvePeerSide(msg, participants = []) {
  const firstId = participants[0]?.id;
  if (!firstId) return "left";
  return msg?.from_id === firstId ? "left" : "right";
}

export function formatClockLabel(iso) {
  if (!iso) return "";
  const d = new Date(iso);
  if (Number.isNaN(d.getTime())) return "";
  return d.toLocaleTimeString([], { hour: "numeric", minute: "2-digit" });
}

export function formatDividerLabel(iso) {
  if (!iso) return "";
  const d = new Date(iso);
  if (Number.isNaN(d.getTime())) return "";
  const now = new Date();
  const sameDay = d.toDateString() === now.toDateString();
  const time = d.toLocaleTimeString([], { hour: "numeric", minute: "2-digit" });
  if (sameDay) return `Today ${time}`;
  return `${d.toLocaleDateString([], { month: "short", day: "numeric" })} ${time}`;
}

export function groupPeerMessages(messages = [], participants = []) {
  const list = Array.isArray(messages) ? messages : [];
  let prevSender = null;
  let prevTs = null;
  return list.map((msg) => {
    const ts = msg?.timestamp ? new Date(msg.timestamp).getTime() : NaN;
    const gap = Number.isFinite(ts) && prevTs != null && ts - prevTs >= TIME_GAP_MS;
    const timeDivider = prevTs == null || gap ? formatDividerLabel(msg?.timestamp) : "";
    const showHeader = Boolean(timeDivider) || msg?.from_id !== prevSender;
    if (Number.isFinite(ts)) prevTs = ts;
    prevSender = msg?.from_id || null;
    return {
      msg,
      side: resolvePeerSide(msg, participants),
      showHeader,
      timeDivider,
    };
  });
}

export function buildPeerDmPreview(thread) {
  const participants = Array.isArray(thread?.participants) ? thread.participants : [];
  const active = Array.isArray(thread?.active_agents) ? thread.active_agents : [];
  if (active.length) {
    const names = active
      .slice(0, 2)
      .map((a) => {
        const aid = String(a?.agent_id || "").trim();
        const part = aid
          ? participants.find((p) => String(p?.id || "").toLowerCase() === aid.toLowerCase())
          : null;
        return String(part?.name || a?.name || aid || "Agent").trim();
      })
      .join(", ");
    return { text: `${names} replying…`, live: true };
  }
  if (thread?.last_snippet) {
    const prefix = thread.last_sender_name ? `${thread.last_sender_name}: ` : "";
    return { text: `${prefix}${thread.last_snippet}`, live: false };
  }
  return { text: "No messages yet", live: false };
}
