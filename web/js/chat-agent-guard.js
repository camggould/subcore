// Active-agent guards for incoming DM chat replies, SSE brain streams, and per-agent composer state.

export function normalizeAgentId(agentId) {
  return typeof agentId === "string" ? agentId.trim() : "";
}

/**
 * Returns true only when a response initiated for `reqAgentId` still belongs
 * to the currently viewed `activeAgentId`.
 */
export function isAgentResponseCurrent(reqAgentId, activeAgentId) {
  const req = normalizeAgentId(reqAgentId);
  const active = normalizeAgentId(activeAgentId);
  return Boolean(req && active && req === active);
}

/**
 * Pins `/api/brain/stream` URLs to an explicit `?agent=<id>` query parameter
 * (including `"primary"`) so EventSource subscriptions and auto-reconnects
 * never drift onto the server's mutable active agent pointer.
 */
export function buildScopedStreamUrl(path, targetAgentId) {
  const raw = String(path || "").trim();
  const agent = normalizeAgentId(targetAgentId);
  if (!raw || !agent) return raw;
  const [base, hash] = raw.split("#");
  if (/(?:^|[?&])agent=/.test(base)) return raw;
  const sep = base.includes("?") ? "&" : "?";
  return `${base}${sep}agent=${encodeURIComponent(agent)}${hash ? "#" + hash : ""}`;
}

/**
 * Guards incoming `/api/brain/stream` SSE events against stale EventSource
 * instances, mid-flight agent switches, and mismatched payload `agent_id`s.
 */
export function shouldAcceptBrainEvent({
  streamAgentId,
  activeAgentId,
  isCurrentSource = true,
  event = null,
} = {}) {
  if (!isCurrentSource) return false;
  if (!isAgentResponseCurrent(streamAgentId, activeAgentId)) return false;
  const eventAgentId = normalizeAgentId(event?.agent_id);
  if (eventAgentId && eventAgentId !== normalizeAgentId(activeAgentId)) {
    return false;
  }
  return true;
}

/**
 * Guards native desktop `agent-progress` events so tool/thinking progress
 * from agent A never mutates agent B's typing row.
 */
export function shouldAcceptAgentProgress({
  workingAgentId,
  activeAgentId,
  payload = null,
} = {}) {
  if (!payload) return false;
  if (!isAgentResponseCurrent(workingAgentId, activeAgentId)) return false;
  const payloadAgentId = normalizeAgentId(payload?.agent_id);
  if (payloadAgentId && payloadAgentId !== normalizeAgentId(activeAgentId)) {
    return false;
  }
  return true;
}

/**
 * Tracks in-flight chat turns independently per agent ID so switching from a
 * busy agent to an idle agent immediately unlocks the composer and finishing
 * agent A's turn never clears agent B's busy state.
 */
export function createAgentInFlightTracker() {
  const counts = new Map();
  return {
    start(agentId) {
      const id = normalizeAgentId(agentId);
      if (!id) return 0;
      const next = (counts.get(id) || 0) + 1;
      counts.set(id, next);
      return next;
    },
    finish(agentId) {
      const id = normalizeAgentId(agentId);
      if (!id) return 0;
      const next = Math.max(0, (counts.get(id) || 0) - 1);
      if (next === 0) counts.delete(id);
      else counts.set(id, next);
      return next;
    },
    isBusy(agentId) {
      const id = normalizeAgentId(agentId);
      return Boolean(id && (counts.get(id) || 0) > 0);
    },
    clear(agentId) {
      const id = normalizeAgentId(agentId);
      if (id) counts.delete(id);
    },
  };
}
