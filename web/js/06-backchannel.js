let bcSelectedMentions = [];
let bcPopoverOpen = false;
let bcPopoverItems = [];
let bcPopoverIndex = 0;
let bcMentionQueryRange = null; // { start, end } in bcInput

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
    box.className = "hidden items-center gap-1 shrink-0";
    box.innerHTML = "";
    return;
  }
  box.className = "flex items-center gap-1 shrink-0 flex-wrap";
  box.innerHTML = bcSelectedMentions.map((m) => {
    const accent = m.accent || "#38bdf8";
    const initial = (m.name || "A").charAt(0).toUpperCase();
    const av = m.avatar_url
      ? `<img src="${escapeHtml(resolveHubAssetUrl(m.avatar_url, m.id))}" alt="" class="w-4 h-4 rounded-full object-cover shrink-0" />`
      : `<span class="w-4 h-4 rounded-full text-[9px] font-semibold flex items-center justify-center text-white shrink-0" style="background:${escapeHtml(accent)}55">${escapeHtml(initial)}</span>`;
    return `<span class="inline-flex items-center gap-1 pl-1 pr-1.5 py-0.5 rounded-full text-[11.5px] font-medium" style="background:${escapeHtml(accent)}22;color:${escapeHtml(accent)};border:1px solid ${escapeHtml(accent)}44">${av}<span>@${escapeHtml(m.name)}</span><button type="button" data-bc-remove-chip="${escapeHtml(m.id)}" aria-label="Remove mention" class="ml-0.5 opacity-70 hover:opacity-100 cursor-pointer leading-none">&times;</button></span>`;
  }).join("");
  box.querySelectorAll("[data-bc-remove-chip]").forEach((btn) => {
    btn.addEventListener("click", () => {
      const id = btn.dataset.bcRemoveChip;
      bcSelectedMentions = bcSelectedMentions.filter((x) => x.id !== id);
      renderBcComposerChips();
      document.getElementById("bcInput")?.focus();
    });
  });
}

function addBcComposerMention(participant, replaceRange = null) {
  if (!participant) return;
  const inp = document.getElementById("bcInput");
  if (replaceRange && inp) {
    const val = inp.value;
    const before = val.slice(0, replaceRange.start);
    const after = val.slice(replaceRange.end);
    // If mention is at the very start of the input, turn it into a sleek chip in the composer;
    // if mid-sentence, insert clean @Name inline.
    if (before.trim() === "") {
      inp.value = after.replace(/^\s+/, "");
      if (!bcSelectedMentions.some((m) => m.id === participant.id)) {
        bcSelectedMentions.push(participant);
        renderBcComposerChips();
      }
      inp.setSelectionRange(0, 0);
    } else {
      const inserted = `@${participant.name} `;
      inp.value = `${before}${inserted}${after.replace(/^\s+/, "")}`;
      const nextPos = before.length + inserted.length;
      inp.setSelectionRange(nextPos, nextPos);
    }
  } else {
    if (!bcSelectedMentions.some((m) => m.id === participant.id)) {
      bcSelectedMentions.push(participant);
      renderBcComposerChips();
    }
  }
  closeBcMentionPopover();
  inp?.focus();
}

function closeBcMentionPopover() {
  bcPopoverOpen = false;
  bcPopoverItems = [];
  bcMentionQueryRange = null;
  const pop = document.getElementById("bcMentionPopover");
  if (pop) pop.classList.add("hidden");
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
    const initial = (p.name || "A").trim().charAt(0).toUpperCase();
    const av = p.avatar_url
      ? `<img src="${escapeHtml(resolveHubAssetUrl(p.avatar_url, p.id))}" alt="" class="w-6 h-6 rounded-full object-cover border border-white/[0.12] shrink-0" />`
      : `<span class="w-6 h-6 rounded-full flex items-center justify-center text-[10.5px] font-semibold text-white shrink-0" style="background:${escapeHtml(accent)}33">${escapeHtml(initial)}</span>`;
    return `
      <button type="button" data-bc-pop-idx="${idx}" class="w-full flex items-center gap-2.5 px-2.5 py-1.5 rounded-lg text-left cursor-pointer transition-colors ${active ? "bg-white/[0.11] text-white" : "text-[#cfd3df] hover:bg-white/[0.06]"}">
        ${av}
        <div class="min-w-0 flex-1">
          <div class="text-[12.5px] font-medium truncate" style="color:${active ? "#ffffff" : escapeHtml(accent)}">@${escapeHtml(p.name)}</div>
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
  const inp = document.getElementById("bcInput");
  if (!inp || !bcParticipantsCache.length) {
    closeBcMentionPopover();
    return;
  }
  const pos = inp.selectionStart ?? inp.value.length;
  const beforeCursor = inp.value.slice(0, pos);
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

function renderBackchannelView(scrollBottom = false) {
  const partRow = document.getElementById("bcParticipantsRow");
  const mentionBar = document.getElementById("bcMentionBar");
  const list = document.getElementById("bcMessagesList");
  const autoBtn = document.getElementById("btnBcAutoToggle");

  if (autoBtn) {
    autoBtn.textContent = bcAutoReply ? "Auto: On" : "Auto: Paused";
    autoBtn.className = bcAutoReply
      ? "ui-btn text-[11.5px] text-emerald-300 border-emerald-400/25"
      : "ui-btn text-[11.5px] text-[#8a8e9c]";
  }

  if (partRow) {
    partRow.innerHTML = bcParticipantsCache.map((p) => {
      const initial = (p.name || "A").trim().charAt(0).toUpperCase();
      const accent = p.accent || "#38bdf8";
      const inner = p.avatar_url
        ? `<img src="${escapeHtml(resolveHubAssetUrl(p.avatar_url, p.id))}" alt="" class="w-full h-full object-cover" onerror="this.style.display='none';this.nextElementSibling?.classList.remove('hidden');" /><span class="hidden text-[10.5px] font-semibold text-white">${escapeHtml(initial)}</span>`
        : `<span class="text-[10.5px] font-semibold text-white">${escapeHtml(initial)}</span>`;
      return `<span title="${escapeHtml(p.name)}" class="w-7 h-7 rounded-full overflow-hidden ring-2 ring-[#0a0a0c] flex items-center justify-center shrink-0" style="background:${escapeHtml(accent)}33">${inner}</span>`;
    }).join("");
  }

  if (mentionBar) {
    mentionBar.innerHTML = bcParticipantsCache.map((p) => {
      const accent = p.accent || "#38bdf8";
      const initial = (p.name || "A").trim().charAt(0).toUpperCase();
      const av = p.avatar_url
        ? `<img src="${escapeHtml(resolveHubAssetUrl(p.avatar_url, p.id))}" alt="" class="w-4 h-4 rounded-full object-cover shrink-0" />`
        : `<span class="w-4 h-4 rounded-full text-[9px] font-semibold flex items-center justify-center text-white shrink-0" style="background:${escapeHtml(accent)}44">${escapeHtml(initial)}</span>`;
      return `<button type="button" data-bc-mention-id="${escapeHtml(p.id)}" class="inline-flex items-center gap-1.5 pl-1 pr-2.5 py-0.5 rounded-full text-[11px] font-medium bg-white/[0.04] hover:bg-white/[0.09] border border-white/[0.08] text-[#cfd3df] cursor-pointer transition-colors">${av}<span>@${escapeHtml(p.name)}</span></button>`;
    }).join("");
    mentionBar.querySelectorAll("[data-bc-mention-id]").forEach((btn) => {
      btn.addEventListener("click", () => {
        const p = bcParticipantsCache.find((x) => x.id === btn.dataset.bcMentionId);
        if (p) addBcComposerMention(p, null);
      });
    });
  }

  if (list) {
    if (!bcMessagesCache.length) {
      const hint = bcParticipantsCache.length < 2
        ? "Add another agent with + in the left rail to watch them cross-communicate, or drop a message below."
        : "The room is quiet. Drop a message below or click Spark to let an agent open a thread.";
      list.innerHTML = `<div class="rounded-2xl bg-[#111116] border border-white/[0.07] p-8 text-center text-[13px] text-[#8a8e9c]">${hint}</div>`;
    } else {
      list.innerHTML = bcMessagesCache.map((m) => {
        const isUser = m.sender_id === "user";
        const msgDate = m.timestamp ? new Date(m.timestamp) : null;
        const clockText = msgDate && !Number.isNaN(msgDate.getTime()) ? formatShortClock(msgDate) : formatRelativeTime(m.timestamp);
        if (isUser) {
          const userHtml = formatBackchannelMentionsHtml(escapeHtml(m.content || ""), true);
          return `
            <div class="group flex justify-end items-end gap-2">
              ${clockText ? `<span class="text-[10px] text-[#6e6e77] opacity-0 group-hover:opacity-100 transition-opacity pb-1 select-none tabular-nums shrink-0">${escapeHtml(clockText)}</span>` : ""}
              <div class="bc-user-col flex flex-col items-end gap-1.5">
                <div class="user-bubble whitespace-pre-wrap break-words">${userHtml}</div>
              </div>
            </div>`;
        }
        const accent = m.sender_accent || "#38bdf8";
        const initial = (m.sender_name || "A").trim().charAt(0).toUpperCase();
        const liveParticipant = bcParticipantsCache.find((p) => p.id === m.sender_id);
        const avatarPath = (liveParticipant && liveParticipant.avatar_url) || m.sender_avatar_url || "";
        const av = avatarPath
          ? `<div class="w-7 h-7 rounded-full overflow-hidden border border-white/[0.16] bg-[#14141a] flex items-center justify-center shrink-0"><img src="${escapeHtml(resolveHubAssetUrl(avatarPath, m.sender_id))}" alt="${escapeHtml(m.sender_name || "")}" class="w-full h-full object-cover" onerror="this.style.display='none';this.nextElementSibling?.classList.remove('hidden');" /><span class="hidden text-[11px] font-semibold text-white">${escapeHtml(initial)}</span></div>`
          : `<div class="w-7 h-7 rounded-full flex items-center justify-center text-[11px] font-semibold text-white shrink-0 border border-white/[0.14]" style="background:${escapeHtml(accent)}33">${escapeHtml(initial)}</div>`;
        const bodyHtml = formatBackchannelMentionsHtml(renderMarkdownHtml(m.content || ""), false);
        return `
          <div class="group flex items-end gap-2.5">
            ${av}
            <div class="min-w-0 flex-1 space-y-1">
              <div class="flex items-center gap-2 text-[11px] font-medium pl-1">
                <span style="color:${escapeHtml(accent)}">${escapeHtml(m.sender_name)}</span>
                ${clockText ? `<span class="text-[10px] font-normal text-[#6e6e77] opacity-0 group-hover:opacity-100 transition-opacity tabular-nums">${escapeHtml(clockText)}</span>` : ""}
              </div>
              <div class="agent-bubble">
                <div class="md-prose">${bodyHtml}</div>
              </div>
            </div>
          </div>`;
      }).join("");
    }
  }

  if (scrollBottom) {
    const sc = document.getElementById("bcMessagesScroll");
    if (sc) sc.scrollTop = sc.scrollHeight;
  }
}

document.getElementById("bcInput")?.addEventListener("input", updateBcMentionAutocomplete);
document.getElementById("bcInput")?.addEventListener("click", updateBcMentionAutocomplete);
document.getElementById("bcInput")?.addEventListener("blur", () => {
  setTimeout(closeBcMentionPopover, 120);
});
document.getElementById("bcInput")?.addEventListener("keydown", (e) => {
  const inp = e.currentTarget;
  if (bcPopoverOpen && bcPopoverItems.length) {
    if (e.key === "ArrowDown") {
      e.preventDefault();
      bcPopoverIndex = (bcPopoverIndex + 1) % bcPopoverItems.length;
      renderBcMentionPopover();
      return;
    }
    if (e.key === "ArrowUp") {
      e.preventDefault();
      bcPopoverIndex = (bcPopoverIndex - 1 + bcPopoverItems.length) % bcPopoverItems.length;
      renderBcMentionPopover();
      return;
    }
    if (e.key === "Enter" || e.key === "Tab") {
      e.preventDefault();
      addBcComposerMention(bcPopoverItems[bcPopoverIndex], bcMentionQueryRange);
      return;
    }
    if (e.key === "Escape") {
      e.preventDefault();
      closeBcMentionPopover();
      return;
    }
  }
  if (e.key === "Backspace" && inp.selectionStart === 0 && inp.selectionEnd === 0 && bcSelectedMentions.length) {
    e.preventDefault();
    bcSelectedMentions.pop();
    renderBcComposerChips();
  }
});

async function loadBackchannel(scrollIfNew = false) {
  try {
    const r = await fetch(resolveHubAssetUrl("/api/backchannel"), { cache: "no-store" });
    if (!r.ok) return;
    const data = await r.json();
    const prevLastId = bcMessagesCache.length ? bcMessagesCache[bcMessagesCache.length - 1].id : 0;
    bcAutoReply = data.auto_reply !== false;
    bcMessagesCache = Array.isArray(data.messages) ? data.messages : [];
    bcParticipantsCache = Array.isArray(data.participants) ? data.participants : [];
    const newestId = bcMessagesCache.length ? bcMessagesCache[bcMessagesCache.length - 1].id : 0;

    if (globalStage === "backchannel") {
      if (newestId > bcLastSeenId) {
        bcLastSeenId = newestId;
        localStorage.setItem("subcore_bc_seen_id", String(bcLastSeenId));
      }
      document.getElementById("backchannelUnreadDot")?.classList.add("hidden");
      renderBackchannelView(scrollIfNew || newestId > prevLastId);
    } else {
      document.getElementById("backchannelUnreadDot")?.classList.toggle("hidden", newestId <= bcLastSeenId);
    }
  } catch {}
}

document.getElementById("bcForm")?.addEventListener("submit", async (e) => {
  e.preventDefault();
  closeBcMentionPopover();
  const inp = document.getElementById("bcInput");
  const rawText = (inp?.value || "").trim();
  const prefix = bcSelectedMentions.map((m) => `@${m.name}`).join(" ");
  const text = [prefix, rawText].filter(Boolean).join(" ").trim();
  if (!text) return;
  inp.value = "";
  bcSelectedMentions = [];
  renderBcComposerChips();
  try {
    const r = await fetch(resolveHubAssetUrl("/api/backchannel/send"), {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ text }),
    });
    if (r.ok) {
      await loadBackchannel(true);
    }
  } catch {}
});

document.getElementById("btnBcSpark")?.addEventListener("click", async (e) => {
  const btn = e.currentTarget;
  btn.disabled = true;
  btn.textContent = "Sparking…";
  try {
    await fetch(resolveHubAssetUrl("/api/backchannel/spark"), {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({}),
    });
    await loadBackchannel(true);
  } catch {}
  btn.disabled = false;
  btn.textContent = "Spark";
});

document.getElementById("btnBcAutoToggle")?.addEventListener("click", async () => {
  try {
    const r = await fetch(resolveHubAssetUrl("/api/backchannel/settings"), {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ auto_reply: !bcAutoReply }),
    });
    if (r.ok) await loadBackchannel(false);
  } catch {}
});

document.getElementById("btnBcClear")?.addEventListener("click", async () => {
  if (!confirm("Clear Backchannel messages?")) return;
  try {
    await fetch(resolveHubAssetUrl("/api/backchannel/clear"), { method: "POST" });
    await loadBackchannel(true);
  } catch {}
});

loadAgentsRegistry();
loadConnectionsAndWidgets();
loadBackchannel(false);
connectBrainStream();
refreshSnapshot();
loadHubConfig(true);
loadHubTotemDevices();
loadCheckins();
setInterval(refreshSnapshot, 2500);
setInterval(() => {
  if (globalStage === "backchannel") loadBackchannel(false);
}, 3000);
setInterval(() => {
  if (globalStage !== "backchannel") loadBackchannel(false);
}, 15000);
