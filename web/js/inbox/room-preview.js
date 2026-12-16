// Pure preview formatting helpers for Inbox sidebar room rows (zero DOM deps).

export function resolveActivityDisplayName(activity, members = []) {
  const agentId = String(activity?.agent_id || "").trim();
  const list = Array.isArray(members) ? members : [];
  if (agentId) {
    const member = list.find((m) => String(m?.id || "").toLowerCase() === agentId.toLowerCase());
    const memberName = String(member?.name || "").trim();
    if (memberName) return memberName;
  }
  const direct = String(activity?.name || activity?.agent_name || "").trim();
  if (direct) return direct;
  return agentId || "Agent";
}

export function buildRoomPreview(room) {
  const members = Array.isArray(room?.members) ? room.members : [];
  const active = Array.isArray(room?.active_agents) ? room.active_agents : [];
  if (active.length) {
    const names = active
      .slice(0, 2)
      .map((a) => resolveActivityDisplayName(a, members))
      .join(", ");
    return { text: `${names} replying…`, live: true };
  }
  if (room?.last_snippet) {
    const sender = String(room.last_sender_name || "").trim();
    return { text: sender ? `${sender}: ${room.last_snippet}` : room.last_snippet, live: false };
  }
  const n = members.length;
  return { text: n ? `${n} ${n === 1 ? "agent" : "agents"}` : "Empty room", live: false };
}
