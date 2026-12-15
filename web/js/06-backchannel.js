let activeRoomId = "general";
let bcSelectedMentions = [];
let bcPopoverOpen = false;
let bcPopoverItems = [];
let bcPopoverIndex = 0;
let bcMentionQueryRange = null; // { start, end } in bcInput
let bcPendingReply = null;
let bcPendingImagePayload = null;
let bcWorkspacesCache = [];
let bcWorkspacePopoverOpen = false;
let bcSettingsPopoverOpen = false;
let bcActiveAgentsMap = new Map();
let bcLoadSeq = 0;
const bcStudioModulePromise = import("./backchannel-studio.js");
const bcTasksModulePromise = import("./backchannel-tasks.js");

const bcFormEl = document.getElementById("bcForm");
const bcInputEl = document.getElementById("bcInput");
const bcSendBtnEl = document.getElementById("btnBcSend");
const bcImageInputEl = document.getElementById("bcImageInput");
const bcAttachImageBtn = document.getElementById("btnBcAttachImage");
const bcPendingImagePreviewEl = document.getElementById("bcPendingImagePreview");
const bcPendingImageThumbEl = document.getElementById("bcPendingImageThumb");
const bcPendingImageNameEl = document.getElementById("bcPendingImageName");

function roomApiPath(suffix = "") {
  return `/api/rooms/${encodeURIComponent(activeRoomId || "general")}${suffix}`;
}

function setActiveRoomId(nextId) {
  const target = (nextId || "general").trim() || "general";
  if (target === activeRoomId) return;
  activeRoomId = target;
  bcMessagesCache = [];
  bcParticipantsCache = [];
  bcActiveAgentsMap = new Map();
  bcSelectedMentions = [];
  bcPendingReply = null;
  renderBcComposerChips();
  clearBcReplyTarget();
  document.getElementById("btnBcClear")?.classList.toggle("hidden", activeRoomId !== "general");
}

function setBcReplyTarget(target) {
  bcPendingReply = target || null;
  const banner = document.getElementById("bcReplyBanner");
  const senderEl = document.getElementById("bcReplySender");
  const snipEl = document.getElementById("bcReplySnippet");
  if (!banner) return;
  if (!bcPendingReply) {
    banner.classList.add("hidden");
    return;
  }
  if (senderEl) senderEl.textContent = `Replying to ${bcPendingReply.sender || "message"}`;
  if (snipEl) snipEl.textContent = bcPendingReply.snippet || "";
  banner.classList.remove("hidden");
  bcInputEl?.focus();
}

function clearBcReplyTarget() {
  setBcReplyTarget(null);
}

function clearBcPendingImage() {
  bcPendingImagePayload = null;
  if (bcImageInputEl) bcImageInputEl.value = "";
  bcPendingImagePreviewEl?.classList.add("hidden");
  fitBcPrompt?.();
}

function loadBcImageFile(file) {
  if (!file || !file.type?.startsWith("image/")) return;
  const reader = new FileReader();
  reader.onload = () => {
    const dataUrl = String(reader.result || "");
    if (!dataUrl) return;
    bcPendingImagePayload = {
      image_base64: dataUrl,
      mime_type: file.type || "image/jpeg",
    };
    if (bcPendingImageThumbEl) bcPendingImageThumbEl.src = dataUrl;
    if (bcPendingImageNameEl) bcPendingImageNameEl.textContent = file.name || "Image attached";
    bcPendingImagePreviewEl?.classList.remove("hidden");
    fitBcPrompt?.();
    bcInputEl?.focus();
  };
  reader.readAsDataURL(file);
}

async function reactToBcMessage(msgId, emoji) {
  if (msgId == null || !emoji) return;
  try {
    const r = await fetch(resolveHubAssetUrl(roomApiPath("/react")), {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ message_id: Number(msgId), emoji }),
    });
    if (r.ok) {
      await loadBackchannel(false);
    }
  } catch {}
}

document.getElementById("btnClearBcReply")?.addEventListener("click", clearBcReplyTarget);
document.getElementById("btnClearBcPendingImage")?.addEventListener("click", clearBcPendingImage);
bcAttachImageBtn?.addEventListener("click", () => bcImageInputEl?.click());
bcImageInputEl?.addEventListener("change", () => {
  const file = bcImageInputEl.files?.[0];
  if (file) loadBcImageFile(file);
});
bcInputEl?.addEventListener("paste", (e) => {
  const items = Array.from(e.clipboardData?.items || []);
  const imgItem = items.find((it) => it.type && it.type.startsWith("image/"));
  if (imgItem) {
    const f = imgItem.getAsFile();
    if (f) {
      e.preventDefault();
      loadBcImageFile(f);
    }
  }
});

function formatBackchannelMentionsHtml(rawHtml, isUserBubble) {
  if (!rawHtml || !bcParticipantsCache.length) return rawHtml;
  const names = bcParticipantsCache
    .map((p) => ({
      name: (p.name || "").trim(),
      accent: p.accent || "#38bdf8",
    }))
    .filter((p) => p.name.length > 0)
    .sort((a, b) => b.name.length - a.name.length);
  if (!names.length) return rawHtml;
  const pattern = names
    .map((p) => p.name.replace(/[.*+?^${}()|[\]\\]/g, "\\$&"))
    .join("|");
  const re = new RegExp(`(^|[\\s(>])@(${pattern})(?=\\b|[\\s.,!?:;)<]|$)`, "gi");
  return rawHtml.replace(re, (full, prefix, matchedName) => {
    const hit = names.find((p) => p.name.toLowerCase() === matchedName.toLowerCase());
    const accent = hit ? hit.accent : "#38bdf8";
    if (isUserBubble) {
      return `${prefix}<span class="bc-mention-chip bc-mention-chip-user">@${escapeHtml(hit ? hit.name : matchedName)}</span>`;
    }
    return `${prefix}<span class="bc-mention-chip" style="background:${escapeHtml(accent)}22;color:${escapeHtml(accent)};border:1px solid ${escapeHtml(accent)}40;">@${escapeHtml(hit ? hit.name : matchedName)}</span>`;
  });
}

function renderBcComposerChips() {
  const box = document.getElementById("bcComposerChips");
  if (!box) return;
  if (!bcSelectedMentions.length) {
    box.className = "hidden items-center gap-1 flex-wrap px-3 pt-2.5";
    box.innerHTML = "";
    fitBcPrompt();
    return;
  }
  box.className = "flex items-center gap-1 flex-wrap px-3 pt-2.5";
  box.innerHTML = bcSelectedMentions.map((m) => {
    const accent = m.accent || "#38bdf8";
    const av = renderAgentAvatarHtml(m, "w-4 h-4", "text-[9px]", "");
    return `<span class="inline-flex items-center gap-1 pl-1 pr-1.5 py-0.5 rounded-full text-[11.5px] font-medium" style="background:${escapeHtml(accent)}22;color:${escapeHtml(accent)};border:1px solid ${escapeHtml(accent)}44">${av}<span>@${escapeHtml(m.name)}</span><button type="button" data-bc-remove-chip="${escapeHtml(m.id)}" aria-label="Remove mention" class="ml-0.5 opacity-70 hover:opacity-100 cursor-pointer leading-none">&times;</button></span>`;
  }).join("");
  box.querySelectorAll("[data-bc-remove-chip]").forEach((btn) => {
    btn.addEventListener("click", () => {
      const id = btn.dataset.bcRemoveChip;
      bcSelectedMentions = bcSelectedMentions.filter((x) => x.id !== id);
      renderBcComposerChips();
      bcInputEl?.focus();
    });
  });
  fitBcPrompt();
}

function addBcComposerMention(participant, replaceRange = null) {
  if (!participant) return;
  if (replaceRange && bcInputEl) {
    const val = bcInputEl.value;
    const before = val.slice(0, replaceRange.start);
    const after = val.slice(replaceRange.end);
    if (before.trim() === "") {
      bcInputEl.value = after.replace(/^\s+/, "");
      if (!bcSelectedMentions.some((m) => m.id === participant.id)) {
        bcSelectedMentions.push(participant);
        renderBcComposerChips();
      }
      bcInputEl.setSelectionRange(0, 0);
    } else {
      const inserted = `@${participant.name} `;
      bcInputEl.value = `${before}${inserted}${after.replace(/^\s+/, "")}`;
      const nextPos = before.length + inserted.length;
      bcInputEl.setSelectionRange(nextPos, nextPos);
    }
  } else if (!bcSelectedMentions.some((m) => m.id === participant.id)) {
    bcSelectedMentions.push(participant);
    renderBcComposerChips();
  }
  closeBcMentionPopover();
  fitBcPrompt();
  bcInputEl?.focus();
}

function closeBcMentionPopover() {
  bcPopoverOpen = false;
  bcPopoverItems = [];
  bcMentionQueryRange = null;
  document.getElementById("bcMentionPopover")?.classList.add("hidden");
}

function renderBcMentionPopover() {
  const pop = document.getElementById("bcMentionPopover");
  if (!pop) return;
  if (!bcPopoverOpen || !bcPopoverItems.length) {
    pop.classList.add("hidden");
    return;
  }
  pop.classList.remove("hidden");
  pop.innerHTML = bcPopoverItems.map((p, idx) => {
    const active = idx === bcPopoverIndex;
    const accent = p.accent || "#38bdf8";
    const av = renderAgentAvatarHtml(p, "w-6 h-6", "text-[10.5px]", "border border-white/[0.12]");
    return `
      <button type="button" data-bc-pop-idx="${idx}" class="w-full flex items-center gap-2.5 px-2.5 py-1.5 rounded-lg text-left cursor-pointer transition-colors ${active ? "bg-white/[0.11] text-white" : "text-[#cfd3df] hover:bg-white/[0.06]"}">
        ${av}
        <div class="min-w-0 flex-1">
          <div class="text-[12.5px] font-medium truncate" style="color:${active ? "var(--sc-fg, #ffffff)" : escapeHtml(accent)}">@${escapeHtml(p.name)}</div>
        </div>
        <span class="text-[10px] text-[#6e7280] shrink-0">${active ? "↵" : ""}</span>
      </button>`;
  }).join("");
  pop.querySelectorAll("[data-bc-pop-idx]").forEach((btn) => {
    btn.addEventListener("mousedown", (ev) => {
      ev.preventDefault();
      const item = bcPopoverItems[Number(btn.dataset.bcPopIdx)];
      if (item) addBcComposerMention(item, bcMentionQueryRange);
    });
  });
}

function updateBcMentionAutocomplete() {
  if (!bcInputEl || !bcParticipantsCache.length) {
    closeBcMentionPopover();
    return;
  }
  const pos = bcInputEl.selectionStart ?? bcInputEl.value.length;
  const beforeCursor = bcInputEl.value.slice(0, pos);
  const match = /(?:^|\s)@([^\s@]*)$/.exec(beforeCursor);
  if (!match) {
    closeBcMentionPopover();
    return;
  }
  const query = (match[1] || "").toLowerCase();
  const atStart = pos - match[1].length - 1;
  const matches = bcParticipantsCache.filter((p) => {
    const n = (p.name || "").toLowerCase();
    const id = (p.id || "").toLowerCase();
    return !query || n.startsWith(query) || n.includes(query) || id.startsWith(query);
  });
  if (!matches.length) {
    closeBcMentionPopover();
    return;
  }
  bcPopoverItems = matches;
  bcPopoverIndex = Math.min(bcPopoverIndex, matches.length - 1);
  bcMentionQueryRange = { start: atStart, end: pos };
  bcPopoverOpen = true;
  renderBcMentionPopover();
}

function scrollBackchannelToBottom() {
  const sc = document.getElementById("bcMessagesScroll");
  if (!sc) return;
  sc.scrollTop = sc.scrollHeight;
  requestAnimationFrame(() => {
    sc.scrollTop = sc.scrollHeight;
  });
}

function closeBcWorkspacePopover() {
  bcWorkspacePopoverOpen = false;
  document.getElementById("bcWorkspacePopover")?.classList.add("hidden");
  document.getElementById("btnBcWorkspacePill")?.setAttribute("aria-expanded", "false");
}

function closeBcSettingsPopover() {
  bcSettingsPopoverOpen = false;
  document.getElementById("bcRoomSettingsPopover")?.classList.add("hidden");
  document.getElementById("btnBcRoomSettings")?.setAttribute("aria-expanded", "false");
}

function renderBcSettingsPopover() {
  const pop = document.getElementById("bcRoomSettingsPopover");
  const btn = document.getElementById("btnBcRoomSettings");
  if (!pop || !btn) return;
  pop.classList.toggle("hidden", !bcSettingsPopoverOpen);
  btn.setAttribute("aria-expanded", bcSettingsPopoverOpen ? "true" : "false");
}

function formatBcWorkspacePillLabel(workspaces) {
  if (!Array.isArray(workspaces) || !workspaces.length) return "";
  const primary = workspaces[0];
  const branch = (primary.short_branch || primary.branch || primary.name || "").trim();
  const detail = primary.dirty_count > 0
    ? `${primary.dirty_count} edited`
    : (primary.commit_at ? formatRelativeTime(primary.commit_at) : "Clean");
  const extra = workspaces.length > 1 ? ` +${workspaces.length - 1}` : "";
  return [branch, detail].filter(Boolean).join(" · ") + extra;
}

function renderBcWorkspacePill() {
  const wrap = document.getElementById("bcWorkspacePillWrap");
  const btn = document.getElementById("btnBcWorkspacePill");
  const textEl = document.getElementById("bcWorkspacePillText");
  const pop = document.getElementById("bcWorkspacePopover");
  const mobileWsBox = document.getElementById("bcRoomSettingsWorkspaces");
  if (!wrap || !btn || !textEl || !pop) return;

  if (!bcWorkspacesCache.length) {
    wrap.classList.add("hidden");
    closeBcWorkspacePopover();
    if (mobileWsBox) {
      mobileWsBox.classList.add("hidden");
      mobileWsBox.innerHTML = "";
    }
    return;
  }

  wrap.classList.remove("hidden");
  const primary = bcWorkspacesCache[0];
  const label = formatBcWorkspacePillLabel(bcWorkspacesCache);
  if (textEl.textContent !== label) {
    textEl.textContent = label;
  }
  btn.title = `${primary.name || primary.id} · ${primary.branch || ""}`.trim();

  const popSig = bcWorkspacesCache
    .slice(0, 5)
    .map((w) => `${w.id}|${w.branch}|${w.dirty_count}|${w.commit_hash || ""}|${w.commit_at || ""}`)
    .join(";");
  const wsCardsHtml = bcWorkspacesCache.slice(0, 5).map((w) => {
    const statusText = w.dirty_count > 0 ? `${w.dirty_count} edited` : "Clean";
    const relTime = w.commit_at ? formatRelativeTime(w.commit_at) : "";
    const commitLine = w.commit_subject
      ? `<div class="text-[11.5px] text-[#cfd3df] truncate">${escapeHtml(w.commit_subject)}${relTime ? `<span class="text-[#7c8090]"> · ${escapeHtml(relTime)}</span>` : ""}</div>`
      : "";
    return `
      <div class="rounded-lg bg-white/[0.03] border border-white/[0.06] px-2.5 py-2 space-y-0.5">
        <div class="flex items-center justify-between gap-2">
          <span class="text-[12px] font-medium text-[#f0f2f8] truncate">${escapeHtml(w.name || w.id)}</span>
          <span class="text-[11px] text-[#9ea3b2] shrink-0">${escapeHtml(statusText)}</span>
        </div>
        <div class="text-[11px] text-[#8a8e9c] truncate">${escapeHtml(w.branch || "")}</div>
        ${commitLine}
      </div>`;
  }).join("");

  if (!isSameDomSig(pop, `ws:${popSig}`)) {
    pop.innerHTML = wsCardsHtml;
  }
  if (mobileWsBox) {
    mobileWsBox.classList.remove("hidden");
    if (!isSameDomSig(mobileWsBox, `mws:${popSig}`)) {
      mobileWsBox.innerHTML = wsCardsHtml;
    }
  }

  pop.classList.toggle("hidden", !bcWorkspacePopoverOpen);
  btn.setAttribute("aria-expanded", bcWorkspacePopoverOpen ? "true" : "false");
}

document.getElementById("btnBcWorkspacePill")?.addEventListener("click", (e) => {
  e.stopPropagation();
  bcWorkspacePopoverOpen = !bcWorkspacePopoverOpen;
  if (bcWorkspacePopoverOpen) {
    closeBcSettingsPopover();
    document.dispatchEvent(new CustomEvent("subcore:bc-popover-open", { detail: { source: "workspace" } }));
  }
  renderBcWorkspacePill();
});
document.getElementById("btnBcRoomSettings")?.addEventListener("click", (e) => {
  e.stopPropagation();
  bcSettingsPopoverOpen = !bcSettingsPopoverOpen;
  if (bcSettingsPopoverOpen) {
    closeBcWorkspacePopover();
    document.dispatchEvent(new CustomEvent("subcore:bc-popover-open", { detail: { source: "settings" } }));
  }
  renderBcSettingsPopover();
});
document.getElementById("btnBcTasksPill")?.addEventListener("click", () => {
  closeBcWorkspacePopover();
  closeBcSettingsPopover();
  document.dispatchEvent(new CustomEvent("subcore:bc-popover-open", { detail: { source: "tasks" } }));
});
document.addEventListener("subcore:bc-popover-open", (e) => {
  const src = e.detail?.source;
  if (src !== "workspace" && bcWorkspacePopoverOpen) closeBcWorkspacePopover();
  if (src !== "settings" && bcSettingsPopoverOpen) closeBcSettingsPopover();
});
document.addEventListener("click", (e) => {
  if (bcWorkspacePopoverOpen) {
    const wrap = document.getElementById("bcWorkspacePillWrap");
    if (wrap && !wrap.contains(e.target)) {
      closeBcWorkspacePopover();
    }
  }
  if (bcSettingsPopoverOpen) {
    const wrap = document.getElementById("bcRoomSettingsWrap");
    if (wrap && !wrap.contains(e.target)) {
      closeBcSettingsPopover();
    }
  }
});
document.addEventListener("keydown", (e) => {
  if (e.key === "Escape") {
    if (bcWorkspacePopoverOpen) closeBcWorkspacePopover();
    if (bcSettingsPopoverOpen) closeBcSettingsPopover();
  }
});

function renderBackchannelView(scrollBottom = false) {
  const partRow = document.getElementById("bcParticipantsRow");
  const mentionBar = document.getElementById("bcMentionBar");
  const list = document.getElementById("bcMessagesList");
  const autoBtn = document.getElementById("btnBcAutoToggle");

  renderBcWorkspacePill();

  if (autoBtn) {
    autoBtn.setAttribute("aria-checked", bcAutoReply ? "true" : "false");
    const stateEl = document.getElementById("bcAutoToggleState");
    if (stateEl) {
      stateEl.textContent = bcAutoReply ? "On" : "Paused";
      stateEl.className = bcAutoReply
        ? "text-[11px] font-medium px-2 py-0.5 rounded-full bg-emerald-500/15 text-emerald-300 border border-emerald-400/25 shrink-0"
        : "text-[11px] font-medium px-2 py-0.5 rounded-full bg-white/[0.06] text-[#8a8e9c] border border-white/[0.08] shrink-0";
    } else {
      autoBtn.textContent = bcAutoReply ? "Auto: On" : "Auto: Paused";
    }
  }

  const partSig = bcParticipantsCache.map((p) => `${p.id}|${p.name}|${p.avatar_url || ""}|${p.accent || ""}`).join(";");
  const activeAgentsList = Array.from(bcActiveAgentsMap.values());
  bcStudioModulePromise
    .then((m) => m.syncBackchannelStudios(bcParticipantsCache, addBcComposerMention, activeAgentsList))
    .catch(() => {});
  updateBcHeaderContext();
  renderBcLiveActivityStack();

  if (mentionBar && !isSameDomSig(mentionBar, `mb:${partSig}`)) {
    mentionBar.innerHTML = bcParticipantsCache.map((p) => {
      const av = renderAgentAvatarHtml(p, "w-4 h-4", "text-[9px]", "");
      return `<button type="button" data-bc-mention-id="${escapeHtml(p.id)}" class="dh-prompt-chip shrink-0 !h-[26px] !pl-1 !pr-2.5 !text-[11px]">${av}<span>@${escapeHtml(p.name)}</span></button>`;
    }).join("");
    mentionBar.querySelectorAll("[data-bc-mention-id]").forEach((btn) => {
      btn.addEventListener("click", () => {
        const p = bcParticipantsCache.find((x) => x.id === btn.dataset.bcMentionId);
        if (p) addBcComposerMention(p, null);
      });
    });
  }

  const msgSig = `${partSig}::` + bcMessagesCache.map((m) => `${m.id}:${m.sender_id}:${(m.content || "").length}:${m.reply_to || ""}:${JSON.stringify(m.reactions || [])}`).join("|");
  if (list && !isSameDomSig(list, msgSig)) {
    const sc = document.getElementById("bcMessagesScroll");
    const prevTop = sc ? sc.scrollTop : 0;
    const wasNearBottom = sc ? (sc.scrollHeight - sc.scrollTop - sc.clientHeight < 72) : true;
    list.innerHTML = "";
    if (!bcMessagesCache.length) {
      const hint = bcParticipantsCache.length < 2
        ? "Add another agent with + in the left rail to watch them cross-communicate, or drop a message below."
        : "The room is quiet. Drop a message below or click Spark to let an agent open a thread.";
      const empty = document.createElement("div");
      empty.className = "rounded-2xl bg-[#111116] border border-white/[0.07] p-8 text-center text-[13px] text-[#8a8e9c]";
      empty.textContent = hint;
      list.appendChild(empty);
    } else {
      let prevTsMs = null;
      const frag = document.createDocumentFragment();
      for (const m of bcMessagesCache) {
        const msgDate = m.timestamp ? new Date(m.timestamp) : null;
        if (msgDate && !Number.isNaN(msgDate.getTime())) {
          if (shouldInsertTimeDivider(prevTsMs, msgDate)) {
            frag.appendChild(createTimeDividerElement(msgDate));
          }
          prevTsMs = msgDate.getTime();
        }
        const isUser = m.sender_id === "user";
        const livePart = !isUser ? bcParticipantsCache.find((p) => p.id === m.sender_id) : null;
        const el = buildMessageElement(
          isUser ? "user" : "assistant",
          m.content || "",
          null,
          false,
          m.timestamp,
          {
            msgId: m.id,
            showTimestamp: true,
            formatMentions: true,
            replyPreview: m.reply_preview || null,
            reactions: m.reactions || [],
            onReply: setBcReplyTarget,
            onReact: reactToBcMessage,
            userColClass: "bc-user-col flex flex-col items-end gap-1.5",
            sender: isUser
              ? null
              : {
                  id: m.sender_id,
                  name: m.sender_name || livePart?.name || "Agent",
                  accent: m.sender_accent || livePart?.accent || "#38bdf8",
                  avatar_url: (livePart && livePart.avatar_url) || m.sender_avatar_url || "",
                },
          }
        );
        frag.appendChild(el);
      }
      list.appendChild(frag);
    }
    if (sc && !scrollBottom && !wasNearBottom && prevTop > 0) {
      sc.scrollTop = prevTop;
    } else if (wasNearBottom) {
      scrollBottom = true;
    }
  }

  if (scrollBottom) {
    scrollBackchannelToBottom();
  }
}

// Reuse the exact same auto-resizing prompt composer controller as 1-on-1 DM chat
const fitBcPrompt = wirePromptComposer({
  form: bcFormEl,
  input: bcInputEl,
  sendBtn: bcSendBtnEl,
  canSend: () => Boolean((bcInputEl?.value || "").trim() || bcSelectedMentions.length || bcPendingImagePayload),
  onKeyDown: (e) => {
    if (bcPopoverOpen && bcPopoverItems.length) {
      if (e.key === "ArrowDown") {
        e.preventDefault();
        bcPopoverIndex = (bcPopoverIndex + 1) % bcPopoverItems.length;
        renderBcMentionPopover();
        return true;
      }
      if (e.key === "ArrowUp") {
        e.preventDefault();
        bcPopoverIndex = (bcPopoverIndex - 1 + bcPopoverItems.length) % bcPopoverItems.length;
        renderBcMentionPopover();
        return true;
      }
      if (e.key === "Enter" || e.key === "Tab") {
        e.preventDefault();
        addBcComposerMention(bcPopoverItems[bcPopoverIndex], bcMentionQueryRange);
        return true;
      }
      if (e.key === "Escape") {
        e.preventDefault();
        closeBcMentionPopover();
        return true;
      }
    }
    if (
      e.key === "Backspace" &&
      bcInputEl &&
      bcInputEl.selectionStart === 0 &&
      bcInputEl.selectionEnd === 0 &&
      bcSelectedMentions.length
    ) {
      e.preventDefault();
      bcSelectedMentions.pop();
      renderBcComposerChips();
      return true;
    }
    return false;
  },
});

bcInputEl?.addEventListener("input", updateBcMentionAutocomplete);
bcInputEl?.addEventListener("click", updateBcMentionAutocomplete);
bcInputEl?.addEventListener("blur", () => setTimeout(closeBcMentionPopover, 120));

let bcTypingIndicatorMod = null;
const bcTypingIndicatorModPromise = import("./backchannel-typing.js")
  .then((mod) => {
    bcTypingIndicatorMod = mod;
    return mod;
  })
  .catch(() => null);

function updateBcHeaderContext() {
  const metaEl = document.getElementById("headerBackchannelMeta");
  if (!metaEl) return;
  const activeCount = bcActiveAgentsMap.size;
  const studioCount = bcParticipantsCache.filter((p) => p && p.studio && p.studio.active).length;
  const totalCount = bcParticipantsCache.length;
  const parts = [];
  if (totalCount > 0) parts.push(`${totalCount} ${totalCount === 1 ? "agent" : "agents"}`);
  if (activeCount > 0) parts.push(`${activeCount} replying`);
  else if (studioCount > 0) parts.push(`${studioCount} in studio`);
  const nextText = parts.join(" · ");
  if (metaEl.textContent !== nextText) metaEl.textContent = nextText;
}

function syncBcActiveAgents(list) {
  const next = new Map();
  if (Array.isArray(list)) {
    for (const item of list) {
      if (item && item.agent_id) {
        next.set(item.agent_id, item);
      }
    }
  }
  bcActiveAgentsMap = next;
  const activeAgentsList = Array.from(bcActiveAgentsMap.values());
  bcStudioModulePromise
    .then((m) => m.syncBackchannelStudios(bcParticipantsCache, addBcComposerMention, activeAgentsList))
    .catch(() => {});
  updateBcHeaderContext();
  renderBcLiveActivityStack();
}

function renderBcLiveActivityStack() {
  const stackEl = document.getElementById("bcLiveActivityStack");
  if (!stackEl) return;
  const active = Array.from(bcActiveAgentsMap.values());
  const helpers = {
    renderAgentAvatarHtml:
      typeof renderAgentAvatarHtml === "function" ? renderAgentAvatarHtml : null,
    isSameDomSig: typeof isSameDomSig === "function" ? isSameDomSig : null,
  };
  if (bcTypingIndicatorMod?.renderBackchannelTypingIndicator) {
    bcTypingIndicatorMod.renderBackchannelTypingIndicator(
      stackEl,
      active,
      bcParticipantsCache,
      helpers
    );
    return;
  }
  if (!active.length) {
    if (helpers.isSameDomSig) helpers.isSameDomSig(stackEl, "");
    stackEl.classList.add("hidden");
    stackEl.innerHTML = "";
    return;
  }
  bcTypingIndicatorModPromise.then((mod) => {
    if (mod?.renderBackchannelTypingIndicator) {
      mod.renderBackchannelTypingIndicator(
        stackEl,
        Array.from(bcActiveAgentsMap.values()),
        bcParticipantsCache,
        helpers
      );
    }
  });
}

async function loadBackchannel(scrollIfNew = false) {
  const reqSeq = ++bcLoadSeq;
  const targetRoom = activeRoomId || "general";
  try {
    const r = await fetch(resolveHubAssetUrl(roomApiPath("")), { cache: "no-store" });
    if (!r.ok || reqSeq !== bcLoadSeq || targetRoom !== activeRoomId) return;
    const data = await r.json();
    if (reqSeq !== bcLoadSeq || targetRoom !== activeRoomId) return;
    const prevLastId = bcMessagesCache.length ? bcMessagesCache[bcMessagesCache.length - 1].id : 0;
    bcAutoReply = data.auto_reply !== false;
    bcMessagesCache = Array.isArray(data.messages) ? data.messages : [];
    bcParticipantsCache = Array.isArray(data.participants) ? data.participants : [];
    bcWorkspacesCache = Array.isArray(data.workspaces) ? data.workspaces : [];
    const tasksList = Array.isArray(data.tasks) ? data.tasks : [];
    bcTasksModulePromise.then((m) => m.syncBackchannelTasks(tasksList, bcParticipantsCache, () => loadBackchannel(false))).catch(() => {});
    syncBcActiveAgents(data.active_agents);
    const newestId = bcMessagesCache.length ? bcMessagesCache[bcMessagesCache.length - 1].id : 0;
    const newestUnreadCandidateId = bcMessagesCache.reduce(
      (maxId, m) => (m && m.sender_id !== "user" && m.id > maxId ? m.id : maxId),
      0
    );
    if (bcLastSeenId > newestId) {
      bcLastSeenId = newestId;
      localStorage.setItem("subcore_bc_seen_id", String(bcLastSeenId));
    }

    if (globalStage === "backchannel") {
      if (newestId > bcLastSeenId) {
        bcLastSeenId = newestId;
        localStorage.setItem("subcore_bc_seen_id", String(bcLastSeenId));
      }
      document.getElementById("backchannelUnreadDot")?.classList.add("hidden");
      renderBackchannelView(scrollIfNew || newestId > prevLastId);
    } else {
      document
        .getElementById("backchannelUnreadDot")
        ?.classList.toggle("hidden", newestUnreadCandidateId <= bcLastSeenId);
    }
  } catch {}
}

bcFormEl?.addEventListener("submit", async (e) => {
  e.preventDefault();
  closeBcMentionPopover();
  const rawText = (bcInputEl?.value || "").trim();
  const prefix = bcSelectedMentions.map((m) => `@${m.name}`).join(" ");
  const text = [prefix, rawText].filter(Boolean).join(" ").trim();
  const imagePayload = bcPendingImagePayload;
  const replyTarget = bcPendingReply;
  if (!text && !imagePayload) return;
  if (bcInputEl) bcInputEl.value = "";
  bcSelectedMentions = [];
  renderBcComposerChips();
  if (imagePayload) clearBcPendingImage();
  if (replyTarget) clearBcReplyTarget();
  fitBcPrompt();
  try {
    let r;
    if (imagePayload) {
      r = await fetch(resolveHubAssetUrl(roomApiPath("/image")), {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({
          image_base64: imagePayload.image_base64,
          mime_type: imagePayload.mime_type,
          caption: text || null,
          reply_to: replyTarget ? Number(replyTarget.id) : null,
        }),
      });
    } else {
      r = await fetch(resolveHubAssetUrl(roomApiPath("/send")), {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({
          text,
          reply_to: replyTarget ? Number(replyTarget.id) : null,
        }),
      });
    }
    if (r.ok) {
      await loadBackchannel(true);
      document.dispatchEvent(new Event("subcore:inbox-refresh"));
    }
  } catch {}
});

document.getElementById("btnBcSpark")?.addEventListener("click", async (e) => {
  const btn = e.currentTarget;
  const labelEl = document.getElementById("bcSparkLabel");
  btn.disabled = true;
  if (labelEl) labelEl.textContent = "Sparking…";
  else btn.textContent = "Sparking…";
  try {
    await fetch(resolveHubAssetUrl(roomApiPath("/spark")), {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({}),
    });
    await loadBackchannel(true);
    document.dispatchEvent(new Event("subcore:inbox-refresh"));
    closeBcSettingsPopover();
  } catch {}
  btn.disabled = false;
  if (labelEl) labelEl.textContent = "Spark";
  else btn.textContent = "Spark";
});

document.getElementById("btnBcAutoToggle")?.addEventListener("click", async () => {
  try {
    const r = await fetch(resolveHubAssetUrl(roomApiPath("")), {
      method: "PATCH",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ auto_reply: !bcAutoReply }),
    });
    if (r.ok) {
      await loadBackchannel(false);
      document.dispatchEvent(new Event("subcore:inbox-refresh"));
    }
  } catch {}
});

document.getElementById("btnBcClear")?.addEventListener("click", async () => {
  closeBcSettingsPopover();
  if (!confirm("Clear Backchannel messages?")) return;
  try {
    await fetch(resolveHubAssetUrl("/api/backchannel/clear"), { method: "POST" });
    bcLastSeenId = 0;
    localStorage.setItem("subcore_bc_seen_id", "0");
    document.getElementById("backchannelUnreadDot")?.classList.add("hidden");
    await loadBackchannel(true);
  } catch {}
});

loadAgentsRegistry();
loadConnectionsAndWidgets();
loadBackchannel(false);
import("./feeds.js").then((m) => m.connectBrainStream());
refreshSnapshot();
loadHubConfig(true);
loadHubTotemDevices();
loadCheckins();
setInterval(refreshSnapshot, 2500);
setInterval(() => {
  if (globalStage === "backchannel") loadBackchannel(false);
}, 1500);
setInterval(() => {
  if (globalStage !== "backchannel") loadBackchannel(false);
}, 15000);
