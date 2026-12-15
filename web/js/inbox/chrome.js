// Thread Header, Contact Card Hero/Drawer, Video Call Picker, Room Info/Create Modal & Theme Controls.
import { apiFetch, clearRoomHistory, createRoom, deleteAgent, deleteRoom, updateAgent, updateRoom } from "./api.js";
import { ensureVoiceCatalog, populateVoiceSelect, previewVoiceById, syncAgentVoiceSelection } from "../voice-stream.js";
import { formatPeerPairTitle } from "./peer-dms-meta.js";
import { esc, renderAvatar, renderRoomCollage } from "./rail.js";
import { applyTheme, getDmSummary, getPeerDmSummary, getRoomSummary, inboxState, refreshInbox } from "./store.js";

export function mountInboxChrome(actions) {
  const ftBtn = document.getElementById("btnHeaderFaceTime");
  const ftPop = document.getElementById("faceTimePickerPopover");
  const infoBtn = document.getElementById("btnHeaderThreadInfo");
  const roomModal = document.getElementById("roomModal");
  const roomModalTitle = document.getElementById("roomModalTitle");
  const roomForm = document.getElementById("roomModalForm");
  const roomNameInput = document.getElementById("roomModalNameInput");
  const roomMembersList = document.getElementById("roomModalMembers");
  const roomAutoWrap = document.getElementById("roomModalAutoWrap");
  const roomAutoToggle = document.getElementById("roomModalAutoToggle");
  const roomClearBtn = document.getElementById("btnRoomModalClear");
  const roomDeleteBtn = document.getElementById("btnRoomModalDelete");
  const roomSubmitBtn = document.getElementById("btnRoomModalSubmit");
  const roomError = document.getElementById("roomModalError");
  const roomQuickMembers = document.getElementById("roomModalQuickMembers");
  let roomModalMode = "create";
  let roomModalTargetId = null;

  const activeContactId = () => inboxState.contactCard.agentId || inboxState.activeThread.id;
  document.getElementById("btnContactCardClose")?.addEventListener("click", () => actions.closeContactCard());
  document.getElementById("btnContactCardEdit")?.addEventListener("click", () => openManageAgentModal(activeContactId()));
  document.getElementById("btnCcMessage")?.addEventListener("click", () => actions.selectDm(activeContactId(), { focusComposer: true }));
  document.getElementById("btnCcFaceTime")?.addEventListener("click", () => actions.startFaceTime(activeContactId()));
  document.getElementById("btnCcVoice")?.addEventListener("click", () => actions.startFaceTime(activeContactId()));
  document.getElementById("btnCcStory")?.addEventListener("click", () => globalThis.openStoryViewer?.({ refresh: true }));
  document.getElementById("contactCardAvatar")?.addEventListener("click", () => globalThis.openStoryViewer?.({ refresh: true }));
  document.getElementById("contactCardBackdrop")?.addEventListener("click", () => actions.closeContactCard());
  document.getElementById("inboxMobileBackBtn")?.addEventListener("click", () => actions.showMobileInbox());
  document.getElementById("btnSidebarToggle")?.addEventListener("click", () => actions.toggleSidebar?.());

  document.getElementById("headerAgentIdentity")?.addEventListener("click", (e) => {
    const av = e.target.closest("#storyAvatarTrigger");
    if (av && (av.classList.contains("story-ring-unseen") || av.classList.contains("story-ring-seen"))) return;
    actions.toggleContactCard();
  });
  document.getElementById("headerBackchannelContext")?.addEventListener("click", () => openRoomModal("info"));
  document.addEventListener("subcore:open-room-info", () => {
    if (inboxState.activeThread.kind === "room") openRoomModal("info");
  });
  infoBtn?.addEventListener("click", () => {
    if (inboxState.activeThread.kind === "room") openRoomModal("info");
    else actions.toggleContactCard();
  });

  const closeFtPicker = () => {
    ftPop?.classList.add("hidden");
    ftBtn?.setAttribute("aria-expanded", "false");
  };

  ftBtn?.addEventListener("click", (e) => {
    e.stopPropagation();
    if (inboxState.activeThread.kind === "dm") {
      actions.startFaceTime(inboxState.activeThread.id);
      return;
    }
    const room = getRoomSummary(inboxState.activeThread.id);
    const members = room?.members?.length
      ? room.members
      : inboxState.inbox.dms.map((d) => ({ id: d.agent_id, name: d.name, accent: d.accent, avatar_url: d.avatar_url }));
    if (!members.length) return;
    if (members.length === 1) { actions.startFaceTime(members[0].id); return; }
    if (!ftPop) return;
    if (!ftPop.classList.contains("hidden")) { closeFtPicker(); return; }
    ftPop.innerHTML = `<div class="inbox-pop-label">Video Call member</div>` + members.map((m) =>
      `<button type="button" class="inbox-pop-item" data-ft-member="${esc(m.id)}">${renderAvatar(m, 26)}<span class="truncate">${esc(m.name)}</span></button>`
    ).join("");
    ftPop.classList.remove("hidden");
    ftBtn.setAttribute("aria-expanded", "true");
  });

  ftPop?.addEventListener("click", (e) => {
    const btn = e.target.closest("[data-ft-member]");
    if (!btn) return;
    closeFtPicker();
    actions.startFaceTime(btn.dataset.ftMember);
  });

  const closeRoomModal = () => roomModal?.classList.add("hidden");

  function openRoomModal(mode = "create") {
    roomModalMode = mode;
    roomError?.classList.add("hidden");
    const room = mode === "info" ? getRoomSummary(inboxState.activeThread.id) : null;
    roomModalTargetId = room?.room_id || null;
    if (roomModalTitle) roomModalTitle.textContent = mode === "info" ? "Room Info" : "New Group Room";
    if (roomSubmitBtn) roomSubmitBtn.textContent = mode === "info" ? "Save" : "Create Room";
    if (roomNameInput) roomNameInput.value = room ? room.name : "";
    if (roomAutoWrap) roomAutoWrap.classList.toggle("hidden", mode !== "info");
    if (roomAutoToggle && room) roomAutoToggle.checked = room.auto_reply !== false;
    if (roomClearBtn) roomClearBtn.classList.toggle("hidden", mode !== "info" || !room);
    if (roomDeleteBtn) roomDeleteBtn.classList.toggle("hidden", !room || room.room_id === "general");

    const selected = new Set(room?.member_ids || []);
    if (roomMembersList) {
      roomMembersList.innerHTML = inboxState.inbox.dms.map((a) => {
        const checked = mode === "info" && selected.size > 0 ? selected.has(a.agent_id) : false;
        return `<label class="inbox-member-check"><input type="checkbox" value="${esc(a.agent_id)}" ${checked ? "checked" : ""} />${renderAvatar({ id: a.agent_id, name: a.name, accent: a.accent, avatar_url: a.avatar_url }, 26)}<span class="truncate flex-1">${esc(a.name)}</span></label>`;
      }).join("");
    }
    if (roomQuickMembers) {
      const showQuick = mode === "info" && room && (room.members || []).length > 0;
      roomQuickMembers.classList.toggle("hidden", !showQuick);
      if (showQuick) {
        roomQuickMembers.innerHTML = `<div class="inbox-section-label">Participants</div><div class="space-y-1">${room.members.map((m) =>
          `<div class="inbox-participant-row"><button type="button" class="inbox-participant-open" data-open-contact="${esc(m.id)}">${renderAvatar(m, 30)}<span class="truncate font-medium">${esc(m.name)}</span><span class="inbox-row-chevron">›</span></button><button type="button" class="inbox-icon-btn" title="Video Call ${esc(m.name)}" aria-label="Video Call ${esc(m.name)}" data-quick-ft="${esc(m.id)}"><svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"><polygon points="23 7 16 12 23 17 23 7"/><rect x="1" y="5" width="15" height="14" rx="2"/></svg></button></div>`
        ).join("")}</div>`;
      }
    }
    roomModal?.classList.remove("hidden");
    setTimeout(() => roomNameInput?.focus(), 40);
  }

  roomQuickMembers?.addEventListener("click", (e) => {
    const contactBtn = e.target.closest("[data-open-contact]");
    if (contactBtn) { closeRoomModal(); actions.openContactCardFor(contactBtn.dataset.openContact); return; }
    const ftMemberBtn = e.target.closest("[data-quick-ft]");
    if (ftMemberBtn) { closeRoomModal(); actions.startFaceTime(ftMemberBtn.dataset.quickFt); }
  });
  document.getElementById("roomModalCloseBtn")?.addEventListener("click", closeRoomModal);
  roomModal?.addEventListener("click", (e) => { if (e.target === roomModal) closeRoomModal(); });

  roomForm?.addEventListener("submit", async (e) => {
    e.preventDefault();
    const name = (roomNameInput?.value || "").trim();
    if (!name) return;
    const memberIds = Array.from(roomMembersList?.querySelectorAll("input:checked") || []).map((i) => i.value);
    if (roomSubmitBtn) roomSubmitBtn.disabled = true;
    roomError?.classList.add("hidden");
    try {
      if (roomModalMode === "info" && roomModalTargetId) {
        await updateRoom(roomModalTargetId, { name, member_ids: memberIds, auto_reply: Boolean(roomAutoToggle?.checked) });
        await refreshInbox();
        if (typeof globalThis.loadBackchannel === "function") await globalThis.loadBackchannel(false);
        closeRoomModal();
      } else {
        const res = await createRoom(name, memberIds);
        await refreshInbox();
        closeRoomModal();
        if (res?.room?.id) actions.selectRoom(res.room.id);
      }
    } catch (err) {
      if (roomError) { roomError.textContent = String(err.message || err); roomError.classList.remove("hidden"); }
    } finally {
      if (roomSubmitBtn) roomSubmitBtn.disabled = false;
    }
  });

  roomClearBtn?.addEventListener("click", async () => {
    if (!roomModalTargetId) return;
    if (!confirm("Clear room message history?")) return;
    roomClearBtn.disabled = true;
    roomError?.classList.add("hidden");
    try {
      const targetId = roomModalTargetId;
      await clearRoomHistory(targetId);
      if (targetId === "general") {
        try { localStorage.setItem("subcore_bc_seen_id", "0"); } catch {}
      }
      closeRoomModal();
      await refreshInbox();
      if (typeof globalThis.loadBackchannel === "function") await globalThis.loadBackchannel(true);
    } catch (err) {
      if (roomError) { roomError.textContent = String(err.message || err); roomError.classList.remove("hidden"); }
    } finally {
      roomClearBtn.disabled = false;
    }
  });

  roomDeleteBtn?.addEventListener("click", async () => {
    if (!roomModalTargetId || roomModalTargetId === "general") return;
    if (!confirm("Delete this room and its message history?")) return;
    try {
      await deleteRoom(roomModalTargetId);
      closeRoomModal();
      await refreshInbox();
      actions.selectRoom("general");
    } catch (err) {
      if (roomError) { roomError.textContent = String(err.message || err); roomError.classList.remove("hidden"); }
    }
  });

  const manageModal = document.getElementById("manageAgentModal");
  const manageTitle = document.getElementById("manageAgentTitle");
  const manageForm = document.getElementById("manageAgentForm");
  const manageNameInput = document.getElementById("manageAgentName");
  const manageTaglineInput = document.getElementById("manageAgentTagline");
  const managePresetRow = document.getElementById("manageAgentPresetRow");
  const manageVoiceRow = document.getElementById("manageAgentVoiceRow");
  const manageVoiceSelect = document.getElementById("manageAgentVoice");
  const manageVoicePreviewBtn = document.getElementById("btnPreviewManageVoice");
  const manageDangerZone = document.getElementById("manageAgentDangerZone");
  const managePurgeToggle = document.getElementById("manageAgentPurgeData");
  const manageDeleteBtn = document.getElementById("btnManageAgentDelete");
  const manageSaveBtn = document.getElementById("btnManageAgentSave");
  const manageError = document.getElementById("manageAgentError");
  let manageMode = "edit";
  let manageTargetId = null;
  let manageAccent = "#38bdf8";
  let managePreset = "researcher";

  const closeManageModal = () => manageModal?.classList.add("hidden");
  const syncManagePresetBtns = (preset) => {
    managePreset = preset || "researcher";
    document.querySelectorAll(".agent-preset-btn").forEach((b) => {
      const act = b.dataset.agentPreset === managePreset;
      b.className = act
        ? "agent-preset-btn px-3 py-2 rounded-xl border border-sky-400/60 bg-sky-500/12 text-[12px] font-medium text-[#f4f4f6] cursor-pointer"
        : "agent-preset-btn px-3 py-2 rounded-xl border border-white/[0.09] bg-[#14141c] text-[12px] font-medium text-[#9a9aa8] hover:text-[#e4e4e7] cursor-pointer";
    });
  };
  document.querySelectorAll(".agent-preset-btn").forEach((btn) => {
    btn.addEventListener("click", () => syncManagePresetBtns(btn.dataset.agentPreset));
  });
  const syncManageAccentDots = (accent) => {
    manageAccent = accent || "#38bdf8";
    document.querySelectorAll(".manage-accent-dot").forEach((dot) => {
      const act = dot.dataset.manageAccent === manageAccent;
      dot.classList.toggle("ring-2", act);
      dot.classList.toggle("ring-white", act);
      dot.classList.toggle("opacity-70", !act);
    });
  };
  document.querySelectorAll(".manage-accent-dot").forEach((dot) => {
    dot.addEventListener("click", () => syncManageAccentDots(dot.dataset.manageAccent));
  });

  manageVoicePreviewBtn?.addEventListener("click", () => {
    const voiceId = manageVoiceSelect?.value || "am_michael";
    previewVoiceById(voiceId, manageVoicePreviewBtn, manageTargetId);
  });

  function openCreateAgentModal() {
    manageMode = "create";
    manageTargetId = null;
    manageError?.classList.add("hidden");
    manageForm?.reset();
    if (manageTitle) manageTitle.textContent = "New Agent";
    if (manageSaveBtn) manageSaveBtn.textContent = "Create";
    managePresetRow?.classList.remove("hidden");
    manageVoiceRow?.classList.add("hidden");
    manageDangerZone?.classList.add("hidden");
    syncManagePresetBtns("researcher");
    syncManageAccentDots("#38bdf8");
    manageModal?.classList.remove("hidden");
    setTimeout(() => manageNameInput?.focus(), 40);
  }

  function openManageAgentModal(agentId) {
    const dm = agentId ? getDmSummary(agentId) : null;
    if (!dm) return;
    manageMode = "edit";
    manageTargetId = dm.agent_id;
    manageError?.classList.add("hidden");
    if (manageTitle) manageTitle.textContent = dm.name ? `Edit ${dm.name}` : "Edit Agent";
    if (manageSaveBtn) manageSaveBtn.textContent = "Save";
    managePresetRow?.classList.add("hidden");
    manageVoiceRow?.classList.remove("hidden");
    if (manageNameInput) manageNameInput.value = dm.name || "";
    if (manageTaglineInput) manageTaglineInput.value = dm.tagline || "";
    syncManageAccentDots(dm.accent || "#38bdf8");
    const targetVoice = dm.tts_voice || "am_michael";
    if (manageVoiceSelect) {
      ensureVoiceCatalog(dm.agent_id).then((cat) => {
        if (manageTargetId !== dm.agent_id) return;
        const resolved = dm.tts_voice || cat?.selected_voice || targetVoice;
        if (cat?.voices) populateVoiceSelect(manageVoiceSelect, cat.voices, resolved);
        else manageVoiceSelect.value = resolved;
      }).catch(() => {});
    }
    const isPrimary = dm.is_primary === true || dm.agent_id === "primary";
    manageDangerZone?.classList.toggle("hidden", isPrimary);
    if (managePurgeToggle) managePurgeToggle.checked = true;
    manageModal?.classList.remove("hidden");
    setTimeout(() => manageNameInput?.focus(), 40);
  }

  document.getElementById("manageAgentCloseBtn")?.addEventListener("click", closeManageModal);
  manageModal?.addEventListener("click", (e) => { if (e.target === manageModal) closeManageModal(); });

  manageForm?.addEventListener("submit", async (e) => {
    e.preventDefault();
    const name = (manageNameInput?.value || "").trim();
    if (!name) return;
    const tagline = (manageTaglineInput?.value || "").trim() || null;
    if (manageMode === "create") {
      if (manageSaveBtn) { manageSaveBtn.disabled = true; manageSaveBtn.textContent = "Creating…"; }
      manageError?.classList.add("hidden");
      try {
        const res = await apiFetch("/api/agents", {
          method: "POST",
          json: { name, tagline, accent: manageAccent, preset: managePreset, activate: true },
        });
        closeManageModal();
        globalThis.setGlobalStage?.("agent");
        await globalThis.loadAgentsRegistry?.();
        if (res.agent?.id) await globalThis.switchActiveAgent?.(res.agent.id);
        document.dispatchEvent(new CustomEvent("subcore:agent-created", { detail: { agentId: res.agent?.id || null } }));
      } catch (err) {
        if (manageError) { manageError.textContent = String(err.message || err); manageError.classList.remove("hidden"); }
      } finally {
        if (manageSaveBtn) { manageSaveBtn.disabled = false; manageSaveBtn.textContent = "Create"; }
      }
      return;
    }
    if (!manageTargetId) return;
    const ttsVoice = (manageVoiceSelect?.value || "").trim() || null;
    if (manageSaveBtn) manageSaveBtn.disabled = true;
    manageError?.classList.add("hidden");
    try {
      const savedId = manageTargetId;
      await updateAgent(savedId, { name, tagline, accent: manageAccent, ...(ttsVoice ? { tts_voice: ttsVoice } : {}) });
      closeManageModal();
      const currentActiveId = (() => { try { return localStorage.getItem("subcore_active_agent") || "primary"; } catch { return "primary"; } })();
      if (ttsVoice && currentActiveId === savedId) {
        await syncAgentVoiceSelection(ttsVoice);
      }
      await Promise.all([refreshInbox(), globalThis.loadAgentsRegistry?.(), globalThis.refreshSnapshot?.()]);
    } catch (err) {
      if (manageError) { manageError.textContent = String(err.message || err); manageError.classList.remove("hidden"); }
    } finally {
      if (manageSaveBtn) manageSaveBtn.disabled = false;
    }
  });

  manageDeleteBtn?.addEventListener("click", async () => {
    if (!manageTargetId || manageTargetId === "primary") return;
    const dm = getDmSummary(manageTargetId);
    const label = dm?.name || manageTargetId;
    const purgeData = managePurgeToggle ? Boolean(managePurgeToggle.checked) : true;
    const promptMsg = purgeData
      ? `Delete "${label}"? This stops its background loops, cleans up its rooms/tasks/worktrees, and removes its local data folder.`
      : `Remove "${label}"? This stops its background loops and cleans up its rooms/tasks/worktrees while keeping its local data folder on disk.`;
    if (!confirm(promptMsg)) return;
    manageDeleteBtn.disabled = true;
    manageError?.classList.add("hidden");
    try {
      const targetId = manageTargetId;
      const res = await deleteAgent(targetId, { purgeData });
      closeManageModal();
      document.dispatchEvent(new CustomEvent("subcore:agent-deleted", {
        detail: { agentId: targetId, activeId: res?.active_id || "primary" },
      }));
    } catch (err) {
      if (manageError) { manageError.textContent = String(err.message || err); manageError.classList.remove("hidden"); }
    } finally {
      manageDeleteBtn.disabled = false;
    }
  });

  document.querySelectorAll("[data-set-theme]").forEach((btn) => {
    btn.addEventListener("click", () => applyTheme(btn.dataset.setTheme));
  });
  document.addEventListener("click", (e) => {
    if (ftPop && !ftPop.classList.contains("hidden") && !ftPop.contains(e.target) && !ftBtn?.contains(e.target)) closeFtPicker();
  });
  document.addEventListener("keydown", (e) => {
    if (e.key !== "Escape") return;
    closeFtPicker();
    if (manageModal && !manageModal.classList.contains("hidden")) closeManageModal();
    else if (roomModal && !roomModal.classList.contains("hidden")) closeRoomModal();
    else if (document.body?.getAttribute("data-settings-open") === "true") return;
    else if (inboxState.contactCard.open) actions.closeContactCard();
  });

  function renderChrome(state) {
    const isRoom = state.activeThread.kind === "room";
    const isPeerDm = state.activeThread.kind === "peer_dm";
    document.querySelectorAll("[data-set-theme]").forEach((b) => {
      const active = b.dataset.setTheme === state.theme;
      b.classList.toggle("is-active", active);
      b.setAttribute("aria-pressed", active ? "true" : "false");
    });

    if (isRoom) {
      const room = getRoomSummary(state.activeThread.id);
      const rName = room?.name || (state.activeThread.id === "general" ? "General" : state.activeThread.id);
      const roomTitleEl = document.getElementById("headerRoomTitle");
      const bcTitleEl = document.getElementById("bcRoomTitle");
      const roomAvEl = document.getElementById("headerRoomAvatar");
      if (roomTitleEl && roomTitleEl.textContent !== rName) roomTitleEl.textContent = rName;
      if (bcTitleEl && bcTitleEl.textContent !== rName) bcTitleEl.textContent = rName;
      if (roomAvEl) {
        const avHtml = renderRoomCollage(room?.members || [], 28);
        if (roomAvEl.dataset.sig !== avHtml) { roomAvEl.dataset.sig = avHtml; roomAvEl.innerHTML = avHtml; }
      }
    } else if (isPeerDm) {
      const thread = getPeerDmSummary(state.activeThread.id);
      const title = formatPeerPairTitle(thread?.participants, state.activeThread.id);
      const titleEl = document.getElementById("headerPeerDmTitle");
      const avEl = document.getElementById("headerPeerDmAvatar");
      if (titleEl && titleEl.textContent !== title) titleEl.textContent = title;
      if (avEl) {
        const avHtml = renderRoomCollage(thread?.participants || [], 28);
        if (avEl.dataset.sig !== avHtml) { avEl.dataset.sig = avHtml; avEl.innerHTML = avHtml; }
      }
    }

    ftBtn?.classList.toggle("hidden", isPeerDm || isRoom);
    infoBtn?.classList.toggle("hidden", isPeerDm || isRoom);
    infoBtn?.classList.toggle("is-active", state.contactCard.open);
    if (infoBtn) infoBtn.title = state.contactCard.open ? "Close Contact Card" : "Contact Card (⌘I)";

    const ccAgentId = state.contactCard.open && state.contactCard.agentId ? state.contactCard.agentId : (state.activeThread.kind === "dm" ? state.activeThread.id : null);
    const dm = ccAgentId ? getDmSummary(ccAgentId) : null;
    if (dm) {
      const ccAvatar = document.getElementById("contactCardAvatar");
      const ccName = document.getElementById("contactCardName");
      const ccTagline = document.getElementById("contactCardTagline");
      const ccMood = document.getElementById("contactCardMood");
      const unseenStories = Number(dm.unseen_stories || 0);
      const avRing = unseenStories > 0 ? "inbox-ring-story" : "";
      const avSig = `${dm.agent_id}|${dm.avatar_url || ""}|${dm.name}|${dm.accent}|${avRing}`;
      if (ccAvatar && ccAvatar.dataset.sig !== avSig) {
        ccAvatar.dataset.sig = avSig;
        ccAvatar.innerHTML = renderAvatar({ id: dm.agent_id, name: dm.name, accent: dm.accent, avatar_url: dm.avatar_url }, 64, avRing);
      }
      if (ccAvatar) {
        ccAvatar.title = unseenStories > 0 ? `${unseenStories} new in ${dm.name}'s Story` : `View ${dm.name}'s Story`;
        ccAvatar.style.cursor = unseenStories > 0 ? "pointer" : "";
      }
      const hdrTrigger = !isRoom && dm.agent_id === state.activeThread.id ? document.getElementById("storyAvatarTrigger") : null;
      if (hdrTrigger && unseenStories > 0 && !hdrTrigger.classList.contains("story-ring-unseen")) {
        hdrTrigger.classList.remove("story-ring-seen", "cursor-default");
        hdrTrigger.classList.add("story-ring-unseen", "cursor-pointer");
        hdrTrigger.title = `${unseenStories} new in ${dm.name}'s Story`;
      } else if (hdrTrigger && unseenStories === 0 && hdrTrigger.classList.contains("story-ring-unseen")) {
        const hasSeen = hdrTrigger.dataset.storyAgent === dm.agent_id && Number(hdrTrigger.dataset.storyCount || 0) > 0;
        hdrTrigger.classList.remove("story-ring-unseen", "cursor-pointer", "cursor-default");
        hdrTrigger.classList.add(hasSeen ? "story-ring-seen" : "cursor-default", ...(hasSeen ? ["cursor-pointer"] : []));
        hdrTrigger.title = hasSeen ? `View ${dm.name}'s Story` : dm.name;
      }
      if (ccName && ccName.textContent !== dm.name) ccName.textContent = dm.name;
      if (ccTagline) { ccTagline.textContent = dm.tagline || ""; ccTagline.classList.toggle("hidden", !dm.tagline); }
      if (ccMood) ccMood.textContent = [dm.energy_state, dm.mood].filter(Boolean).join(" · ");
    }
  }

  return { renderChrome, openRoomModal, openCreateAgentModal, openManageAgentModal };
}
