// Dedicated Peer-to-Peer Agent DM stage (read-only observer view + participant jump & clear).
import { clearPeerDmThread, fetchPeerDmThread } from "./api.js";
import { formatMentionsInHtml, getMentionParticipants } from "../mentions.js";
import { formatClockLabel, groupPeerMessages } from "./peer-dms-meta.js";
import { esc, renderAvatar } from "./rail.js";
import { getPeerDmSummary, refreshInbox } from "./store.js";

function renderBodyHtml(rawText, mentionParticipants = []) {
  const text = String(rawText ?? "").trim();
  const baseHtml = typeof globalThis.renderMarkdownHtml === "function"
    ? globalThis.renderMarkdownHtml(text)
    : esc(text).replace(/\n/g, "<br>");
  return mentionParticipants.length
    ? formatMentionsInHtml(baseHtml, mentionParticipants, { isUserBubble: false })
    : baseHtml;
}

export function mountPeerDmStage(actions) {
  const participantsEl = document.getElementById("peerDmParticipants");
  const metaEl = document.getElementById("peerDmMeta");
  const clearBtn = document.getElementById("btnPeerDmClear");
  const scrollEl = document.getElementById("peerDmScroll");
  const listEl = document.getElementById("peerDmMessages");
  const typingEl = document.getElementById("peerDmTyping");

  let activeThreadId = null, loadSeq = 0, lastInboxSig = "", lastRenderSig = "";
  let currentThread = null, currentMessages = [];

  const resolveSender = (msg, parts) => {
    const hit = (parts || []).find((p) => p.id === msg.from_id);
    return {
      id: msg.from_id,
      name: hit?.name || msg.from_name || msg.from_id,
      accent: hit?.accent || msg.from_accent || "#38bdf8",
      avatar_url: hit?.avatar_url || msg.from_avatar_url || null,
    };
  };

  function renderHeader(thread) {
    const participants = thread?.participants || [];
    if (participantsEl) {
      participantsEl.innerHTML = participants.map((p) =>
        `<button type="button" class="peer-dm-chip" data-peer-jump="${esc(p.id)}" title="Open ${esc(p.name)}'s DM" style="--peer-accent:${esc(p.accent || "#38bdf8")}">${renderAvatar(p, 22)}<span class="truncate">${esc(p.name)}</span></button>`,
      ).join('<span class="peer-dm-sep" aria-hidden="true">↔</span>');
    }
    const count = Number(thread?.message_count ?? currentMessages.length);
    if (metaEl) metaEl.textContent = count > 0 ? `${count} ${count === 1 ? "msg" : "msgs"}` : "";
    clearBtn?.classList.toggle("hidden", count === 0);
  }

  function renderTyping(activeAgents = [], participants = []) {
    if (!typingEl) return;
    if (!activeAgents.length) { typingEl.classList.add("hidden"); typingEl.innerHTML = ""; return; }
    const names = activeAgents.map((a) => {
      const aid = String(a?.agent_id || "").trim();
      const part = aid
        ? participants.find((p) => String(p?.id || "").toLowerCase() === aid.toLowerCase())
        : null;
      return esc(String(part?.name || a?.name || aid || "Agent").trim());
    });
    typingEl.innerHTML = `<span class="peer-dm-typing-pill">${names.join(", ")} replying…</span>`;
    typingEl.classList.remove("hidden");
  }

  function renderMessages(thread, messages, { forceScroll = false } = {}) {
    if (!listEl) return;
    const participants = thread?.participants || [];
    const activeAgents = thread?.active_agents || [];
    const sig = JSON.stringify([
      thread?.thread_id,
      messages.map((m) => [m.id, m.content.length]),
      activeAgents.map((a) => a.agent_id),
      participants.map((p) => [p.id, p.name, p.accent, p.avatar_url]),
    ]);
    renderHeader(thread);
    renderTyping(activeAgents, participants);
    if (sig === lastRenderSig) return;
    lastRenderSig = sig;

    const nearBottom = !scrollEl || scrollEl.scrollHeight - scrollEl.scrollTop - scrollEl.clientHeight < 96;
    if (!messages.length) {
      listEl.innerHTML = `<div class="peer-dm-empty">No messages in this thread yet.</div>`;
      return;
    }

    const grouped = groupPeerMessages(messages, participants);
    const mentionParticipants = getMentionParticipants(participants);
    listEl.innerHTML = grouped.map(({ msg, side, showHeader, timeDivider }) => {
      const sender = resolveSender(msg, participants);
      const clock = formatClockLabel(msg.timestamp);
      const dividerHtml = timeDivider ? `<div class="peer-dm-divider"><span>${esc(timeDivider)}</span></div>` : "";
      const headHtml = showHeader
        ? `<div class="peer-dm-sender">${renderAvatar(sender, 20)}<span class="peer-dm-sender-name" style="color:${esc(sender.accent)}">${esc(sender.name)}</span>${clock ? `<span class="peer-dm-clock">${esc(clock)}</span>` : ""}</div>`
        : "";
      return `${dividerHtml}<div class="peer-dm-row is-${side}${showHeader ? " has-head" : ""}" data-peer-msg-id="${msg.id}">${headHtml}<div class="peer-dm-bubble" style="--peer-accent:${esc(sender.accent)}"><div class="md-prose text-[13.5px] leading-relaxed">${renderBodyHtml(msg.content, mentionParticipants)}</div></div></div>`;
    }).join("");

    if (typeof globalThis.wireFileLinks === "function") {
      listEl.querySelectorAll(".peer-dm-row").forEach((row, idx) => {
        globalThis.wireFileLinks(row, grouped[idx]?.msg?.from_id || null);
      });
    }
    if (scrollEl && (forceScroll || nearBottom)) {
      requestAnimationFrame(() => { scrollEl.scrollTop = scrollEl.scrollHeight; });
    }
  }

  async function loadThread(threadId, { forceScroll = false } = {}) {
    if (!threadId) return;
    const seq = ++loadSeq;
    try {
      const data = await fetchPeerDmThread(threadId);
      if (seq !== loadSeq || activeThreadId !== threadId) return;
      currentThread = data?.thread || getPeerDmSummary(threadId);
      currentMessages = Array.isArray(data?.messages) ? data.messages : [];
      renderMessages(currentThread, currentMessages, { forceScroll });
    } catch {
      if (seq !== loadSeq || activeThreadId !== threadId) return;
      const summary = getPeerDmSummary(threadId);
      if (summary) renderMessages(summary, [], { forceScroll });
    }
  }

  participantsEl?.addEventListener("click", (e) => {
    const btn = e.target.closest("[data-peer-jump]");
    if (btn) actions.selectDm(btn.dataset.peerJump);
  });

  clearBtn?.addEventListener("click", async () => {
    if (!activeThreadId || !confirm("Clear messages in this peer DM thread?")) return;
    clearBtn.disabled = true;
    try {
      await clearPeerDmThread(activeThreadId);
      lastRenderSig = "";
      currentMessages = [];
      await refreshInbox();
      await loadThread(activeThreadId, { forceScroll: true });
    } finally {
      clearBtn.disabled = false;
    }
  });

  return {
    openThread(threadId) {
      if (!threadId) return;
      const switched = activeThreadId !== threadId;
      activeThreadId = threadId;
      if (switched) {
        lastInboxSig = "";
        lastRenderSig = "";
        const summary = getPeerDmSummary(threadId);
        if (summary) renderHeader(summary);
      }
      return loadThread(threadId, { forceScroll: switched });
    },
    syncFromInbox(state) {
      if (state.activeThread.kind !== "peer_dm") return;
      const id = state.activeThread.id;
      const summary = getPeerDmSummary(id);
      if (!summary) return;
      const sig = [
        id, summary.last_message_id ?? "", summary.message_count ?? 0,
        (summary.active_agents || []).map((a) => a.agent_id).join(","),
        (summary.participants || []).map((p) => `${p.id}:${p.name}:${p.accent}`).join(","),
      ].join("|");
      if (id !== activeThreadId) {
        activeThreadId = id;
        lastInboxSig = sig;
        loadThread(id, { forceScroll: true });
      } else if (sig !== lastInboxSig) {
        lastInboxSig = sig;
        loadThread(id, { forceScroll: false });
      }
    },
  };
}
