// Entrypoint for the Inbox-first Web UI: coordinates ES modules with Subcore's live views.
import { mountInboxChrome } from "./chrome.js";
import { mountPeerDmStage } from "./peer-dms.js";
import { mountInboxRail } from "./rail.js";
import { applySidebarLayout, DESKTOP_BREAKPOINT_PX, isDesktopViewport } from "./sidebar.js";
import {
  applyTheme, inboxState, markActiveThreadRead, notify,
  persistThread, refreshInbox, setDmStoryState, setMobilePane,
  subscribe, toggleSidebarCollapsed,
} from "./store.js";

function syncSidebarDom(state) {
  applySidebarLayout(
    {
      shell: document.getElementById("inboxShell"),
      body: document.body,
      rail: document.getElementById("inboxRail"),
      toggleBtn: document.getElementById("btnSidebarToggle"),
      composeMenu: document.getElementById("inboxComposePopover"),
      composeBtn: document.getElementById("btnInboxCompose"),
    },
    { collapsed: state.sidebarCollapsed, viewportWidth: window.innerWidth },
  );
}

function syncWorkspaceLayout(state) {
  const shell = document.getElementById("inboxShell");
  const ws = document.getElementById("hubWorkspace");
  const dmStage = document.getElementById("leftSidebar");
  const agentBox = document.getElementById("agentStageContainer");
  const connBox = document.getElementById("connectionsStageView");
  const bcBox = document.getElementById("backchannelStageView");
  const peerDmBox = document.getElementById("peerDmStageView");
  const backdrop = document.getElementById("contactCardBackdrop");
  const dmHeader = document.getElementById("headerAgentIdentity");
  const roomHeader = document.getElementById("headerBackchannelContext");
  const peerDmHeader = document.getElementById("headerPeerDmContext");
  const mobileBack = document.getElementById("inboxMobileBackBtn");

  const isConn = state.connectionsOpen;
  const isRoom = !isConn && state.activeThread.kind === "room";
  const isPeerDm = !isConn && state.activeThread.kind === "peer_dm";
  const isDm = !isConn && state.activeThread.kind === "dm";
  const ccOpen = !isConn && state.contactCard.open;

  shell?.setAttribute("data-mobile-pane", state.mobilePane);
  document.body.setAttribute("data-mobile-pane", state.mobilePane);
  document.getElementById("appHeader")?.setAttribute("data-contact-card-open", ccOpen ? "true" : "false");
  syncSidebarDom(state);
  mobileBack?.classList.toggle("hidden", state.mobilePane === "inbox");
  dmHeader?.classList.toggle("hidden", !isDm);
  if (roomHeader) {
    roomHeader.classList.toggle("hidden", !isRoom);
    roomHeader.classList.toggle("flex", isRoom);
  }
  if (peerDmHeader) {
    peerDmHeader.classList.toggle("hidden", !isPeerDm);
    peerDmHeader.classList.toggle("flex", isPeerDm);
  }
  dmStage?.classList.toggle("hidden", !isDm);

  const showWs = isConn || isRoom || isPeerDm || ccOpen;
  ws?.classList.toggle("hidden", !showWs);
  ws?.classList.toggle("is-backchannel-mode", (isRoom || isPeerDm) && !ccOpen);
  ws?.classList.toggle("is-contact-card-drawer", ccOpen);
  backdrop?.classList.toggle("hidden", !ccOpen);

  agentBox?.classList.toggle("hidden", !ccOpen);
  connBox?.classList.toggle("hidden", !isConn);
  bcBox?.classList.toggle("hidden", !(isRoom && !ccOpen));
  peerDmBox?.classList.toggle("hidden", !(isPeerDm && !ccOpen));
  document.getElementById("railConnectionsBtn")?.classList.toggle("is-active", isConn);
}

async function ensureActiveAgent(agentId) {
  if (agentId && typeof globalThis.switchActiveAgent === "function") {
    await globalThis.switchActiveAgent(agentId);
  }
}

async function selectDm(agentId, { focusComposer = false } = {}) {
  if (!agentId) return;
  inboxState.connectionsOpen = false;
  inboxState.contactCard.open = false;
  inboxState.railTab = "inbox";
  inboxState.activeThread = { kind: "dm", id: agentId };
  persistThread(inboxState.activeThread);
  markActiveThreadRead();
  setMobilePane("thread");
  if (typeof globalThis.setGlobalStage === "function") globalThis.setGlobalStage("agent");
  await ensureActiveAgent(agentId);
  notify();
  if (focusComposer) setTimeout(() => document.getElementById("textInput")?.focus(), 40);
}

async function selectRoom(roomId) {
  const id = roomId || "general";
  inboxState.connectionsOpen = false;
  inboxState.contactCard.open = false;
  inboxState.railTab = "inbox";
  inboxState.activeThread = { kind: "room", id };
  persistThread(inboxState.activeThread);
  markActiveThreadRead();
  setMobilePane("thread");
  if (typeof globalThis.setActiveRoomId === "function") globalThis.setActiveRoomId(id);
  if (typeof globalThis.setGlobalStage === "function") globalThis.setGlobalStage("backchannel");
  notify();
  if (typeof globalThis.loadBackchannel === "function") await globalThis.loadBackchannel(true);
}

let peerDmStageApi = null;

async function selectPeerDm(threadId) {
  if (!threadId) return;
  inboxState.connectionsOpen = false;
  inboxState.contactCard.open = false;
  inboxState.railTab = "peers";
  inboxState.activeThread = { kind: "peer_dm", id: threadId };
  persistThread(inboxState.activeThread);
  markActiveThreadRead();
  setMobilePane("thread");
  notify();
  await peerDmStageApi?.openThread(threadId);
}

async function openContactCardFor(agentId) {
  const target = agentId || (inboxState.activeThread.kind === "dm" ? inboxState.activeThread.id : null);
  if (!target) return;
  inboxState.connectionsOpen = false;
  inboxState.contactCard = { open: true, agentId: target };
  await ensureActiveAgent(target);
  notify();
  setTimeout(() => window.dispatchEvent(new Event("resize")), 60);
}

function closeContactCard() {
  if (!inboxState.contactCard.open) return;
  inboxState.contactCard.open = false;
  notify();
}

async function startFaceTime(agentId) {
  await selectDm(agentId);
  const chip = document.getElementById("ttsChip");
  if (chip && chip.getAttribute("aria-pressed") !== "true") chip.click();
}

async function openStoryFor(agentId) {
  if (!agentId) return;
  await selectDm(agentId);
  await globalThis.openStoryViewer?.({ refresh: true });
}

function bootInbox() {
  applyTheme(inboxState.theme, false);

  let chromeApi = null;
  const actions = {
    selectDm,
    selectRoom,
    selectPeerDm,
    openContactCardFor,
    closeContactCard,
    toggleContactCard: () => (inboxState.contactCard.open ? closeContactCard() : openContactCardFor(inboxState.activeThread.id)),
    startFaceTime,
    openStoryFor,
    showMobileInbox: () => setMobilePane("inbox"),
    toggleSidebar: () => {
      if (isDesktopViewport(window.innerWidth)) {
        toggleSidebarCollapsed();
        setTimeout(() => window.dispatchEvent(new Event("resize")), 210);
      } else {
        setMobilePane(inboxState.mobilePane === "inbox" ? "thread" : "inbox");
      }
    },
    openNewRoom: () => chromeApi?.openRoomModal("create"),
    openNewAgent: () => chromeApi?.openCreateAgentModal(),
    toggleTheme: () => applyTheme(inboxState.theme === "light" ? "dark" : "light"),
  };

  const renderRail = mountInboxRail(actions);
  chromeApi = mountInboxChrome(actions);
  peerDmStageApi = mountPeerDmStage(actions);
  subscribe((state) => {
    syncWorkspaceLayout(state);
    renderRail(state);
    chromeApi.renderChrome(state);
    peerDmStageApi.syncFromInbox(state);
  });

  document.getElementById("railConnectionsBtn")?.addEventListener("click", () => {
    inboxState.connectionsOpen = !inboxState.connectionsOpen;
    inboxState.contactCard.open = false;
    setMobilePane("thread");
    if (inboxState.connectionsOpen && typeof globalThis.setGlobalStage === "function") globalThis.setGlobalStage("connections");
    notify();
  });
  document.getElementById("btnConnectionsBackAgent")?.addEventListener("click", () => {
    inboxState.connectionsOpen = false;
    notify();
  });

  window.addEventListener("keydown", (e) => {
    if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === "i") {
      e.preventDefault();
      if (inboxState.activeThread.kind === "room") chromeApi.openRoomModal("info");
      else if (inboxState.activeThread.kind === "dm") actions.toggleContactCard();
    }
  });

  document.addEventListener("subcore:inbox-refresh", () => refreshInbox());
  document.addEventListener("subcore:stories-updated", (e) => { if (e.detail?.agentId) setDmStoryState(e.detail.agentId, e.detail.unseenCount); });
  document.addEventListener("subcore:open-connections", () => {
    inboxState.connectionsOpen = true;
    inboxState.contactCard.open = false;
    setMobilePane("thread");
    notify();
  });
  document.addEventListener("subcore:toggle-contact-card", () => actions.toggleContactCard());
  document.addEventListener("subcore:toggle-sidebar", () => actions.toggleSidebar());
  const desktopMq = window.matchMedia?.(`(min-width: ${DESKTOP_BREAKPOINT_PX}px)`);
  desktopMq?.addEventListener?.("change", () => syncSidebarDom(inboxState));
  document.addEventListener("subcore:agent-created", (e) => {
    const id = e.detail?.agentId;
    refreshInbox().then(() => { if (id) selectDm(id); });
  });
  document.addEventListener("subcore:open-manage-agent", (e) => {
    const id = e.detail?.agentId || inboxState.contactCard.agentId || inboxState.activeThread.id;
    if (id) chromeApi?.openManageAgentModal(id);
  });
  document.addEventListener("subcore:agent-deleted", async (e) => {
    const removedId = e.detail?.agentId;
    const fallbackId = e.detail?.activeId || "primary";
    if (typeof globalThis.setHubEditMode === "function") globalThis.setHubEditMode(false);
    if (inboxState.contactCard.open && (!removedId || inboxState.contactCard.agentId === removedId)) {
      inboxState.contactCard.open = false;
    }
    await Promise.all([refreshInbox(), globalThis.loadAgentsRegistry?.()]);
    const viewingDeletedDm = inboxState.activeThread.kind === "dm" && inboxState.activeThread.id === removedId;
    const viewingArchivedRoom = inboxState.activeThread.kind === "room"
      && !inboxState.inbox.rooms.some((r) => r.room_id === inboxState.activeThread.id);
    const viewingArchivedPeer = inboxState.activeThread.kind === "peer_dm"
      && !inboxState.inbox.peer_dms.some((p) => p.thread_id === inboxState.activeThread.id);
    if (viewingDeletedDm || viewingArchivedRoom || viewingArchivedPeer) {
      await selectDm(fallbackId);
    } else {
      notify();
    }
  });

  if (inboxState.activeThread.kind === "room") {
    selectRoom(inboxState.activeThread.id);
  } else if (inboxState.activeThread.kind === "peer_dm") {
    selectPeerDm(inboxState.activeThread.id);
  } else {
    if (window.innerWidth < 768) inboxState.mobilePane = "inbox";
    syncWorkspaceLayout(inboxState);
    ensureActiveAgent(inboxState.activeThread.id);
  }
  refreshInbox();
  requestAnimationFrame(() => {
    document.getElementById("inboxShell")?.setAttribute("data-sidebar-ready", "true");
  });
  setInterval(() => {
    if (!document.hidden) refreshInbox();
  }, 2500);
  document.addEventListener("visibilitychange", () => {
    if (!document.hidden) refreshInbox();
  });
}

if (document.readyState === "loading") document.addEventListener("DOMContentLoaded", bootInbox, { once: true });
else bootInbox();
