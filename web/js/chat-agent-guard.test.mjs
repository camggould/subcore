import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

import {
  buildScopedStreamUrl,
  createAgentInFlightTracker,
  isAgentResponseCurrent,
  shouldAcceptAgentProgress,
  shouldAcceptBrainEvent,
} from "./chat-agent-guard.js";

const HERE = dirname(fileURLToPath(import.meta.url));
const WEB_DIR = dirname(HERE);

test("isAgentResponseCurrent blocks agent A responses after switching to agent B", () => {
  assert.equal(isAgentResponseCurrent("agent-a", "agent-a"), true);
  assert.equal(isAgentResponseCurrent(" primary ", "primary"), true);
  assert.equal(isAgentResponseCurrent("agent-a", "agent-b"), false);
  assert.equal(isAgentResponseCurrent("", "agent-b"), false);
  assert.equal(isAgentResponseCurrent("agent-a", ""), false);
  assert.equal(isAgentResponseCurrent(null, "primary"), false);
});

test("buildScopedStreamUrl always pins ?agent= including for primary", () => {
  assert.equal(
    buildScopedStreamUrl("/api/brain/stream", "primary"),
    "/api/brain/stream?agent=primary"
  );
  assert.equal(
    buildScopedStreamUrl("/api/brain/stream", "agent-a"),
    "/api/brain/stream?agent=agent-a"
  );
  assert.equal(
    buildScopedStreamUrl("/api/brain/stream?foo=1", "agent-b"),
    "/api/brain/stream?foo=1&agent=agent-b"
  );
  assert.equal(
    buildScopedStreamUrl("/api/brain/stream?agent=already", "agent-b"),
    "/api/brain/stream?agent=already"
  );
  assert.equal(
    buildScopedStreamUrl("/api/brain/stream#live", "primary"),
    "/api/brain/stream?agent=primary#live"
  );
});

test("shouldAcceptBrainEvent drops stale SSE sources and cross-agent events", () => {
  assert.equal(
    shouldAcceptBrainEvent({
      streamAgentId: "agent-a",
      activeAgentId: "agent-a",
      isCurrentSource: true,
      event: { organ: "chat_sync", label: "assistant_reply" },
    }),
    true
  );

  // Switched to agent-b while agent-a's stream fires chat_sync
  assert.equal(
    shouldAcceptBrainEvent({
      streamAgentId: "agent-a",
      activeAgentId: "agent-b",
      isCurrentSource: true,
      event: { organ: "chat_sync", label: "assistant_reply" },
    }),
    false
  );

  // Stale closed/replaced EventSource delivering queued callback
  assert.equal(
    shouldAcceptBrainEvent({
      streamAgentId: "agent-a",
      activeAgentId: "agent-a",
      isCurrentSource: false,
      event: { organ: "chat_sync" },
    }),
    false
  );

  // Payload carries explicit agent_id that disagrees with activeAgentId
  assert.equal(
    shouldAcceptBrainEvent({
      streamAgentId: "agent-b",
      activeAgentId: "agent-b",
      isCurrentSource: true,
      event: { organ: "chat_sync", agent_id: "agent-a" },
    }),
    false
  );

  assert.equal(
    shouldAcceptBrainEvent({
      streamAgentId: "agent-b",
      activeAgentId: "agent-b",
      isCurrentSource: true,
      event: { organ: "chat_sync", agent_id: "agent-b" },
    }),
    true
  );
});

test("shouldAcceptAgentProgress guards native tool-progress updates by agent ID", () => {
  assert.equal(
    shouldAcceptAgentProgress({
      workingAgentId: "agent-a",
      activeAgentId: "agent-a",
      payload: { kind: "tool", label: "Reading file" },
    }),
    true
  );
  assert.equal(
    shouldAcceptAgentProgress({
      workingAgentId: "agent-a",
      activeAgentId: "agent-b",
      payload: { kind: "tool", label: "Reading file" },
    }),
    false
  );
  assert.equal(
    shouldAcceptAgentProgress({
      workingAgentId: "agent-b",
      activeAgentId: "agent-b",
      payload: { kind: "tool", label: "Reading file", agent_id: "agent-a" },
    }),
    false
  );
});

test("createAgentInFlightTracker isolates composer busy state per agent", () => {
  const tracker = createAgentInFlightTracker();
  assert.equal(tracker.isBusy("agent-a"), false);
  assert.equal(tracker.isBusy("agent-b"), false);

  tracker.start("agent-a");
  assert.equal(tracker.isBusy("agent-a"), true);
  assert.equal(tracker.isBusy("agent-b"), false);

  tracker.start("agent-b");
  assert.equal(tracker.isBusy("agent-a"), true);
  assert.equal(tracker.isBusy("agent-b"), true);

  // Agent A finishing must not clear Agent B's busy state
  tracker.finish("agent-a");
  assert.equal(tracker.isBusy("agent-a"), false);
  assert.equal(tracker.isBusy("agent-b"), true);

  tracker.finish("agent-b");
  assert.equal(tracker.isBusy("agent-b"), false);
});

test("desktop chat CSS clamps reply quote boxes and studio indicators to composer/bubble widths", () => {
  const inboxCss = readFileSync(join(WEB_DIR, "inbox.css"), "utf8");
  const appCss = readFileSync(join(WEB_DIR, "app.css"), "utf8");
  const settingsJs = readFileSync(join(HERE, "05-settings-hub.js"), "utf8");

  // DM composer stack (reply banner + studio sleeve) must match 42rem composer width, not 760px
  const dmComposerBlock = inboxCss.match(
    /#leftSidebar\.inbox-dm-stage\s*>\s*#localVoiceBar[\s\S]*?\}/
  )?.[0];
  assert.ok(dmComposerBlock, "expected DM composer stack width rule in web/inbox.css");
  assert.match(dmComposerBlock, /#chatReplyBanner/);
  assert.match(dmComposerBlock, /#liveStudioCard/);
  assert.match(dmComposerBlock, /max-width:\s*42rem/);
  assert.doesNotMatch(dmComposerBlock, /760px/);

  // Reply quote chips above chat bubbles and Backchannel reply banner must be width-clamped
  assert.match(appCss, /\.msg-reply-quote\s*\{[^}]*min-width:\s*0;[^}]*overflow:\s*hidden;/s);
  assert.match(appCss, /\.msg-bubble-row\s+\.msg-reply-quote\s*\{[^}]*max-width:\s*min\(84%,\s*340px\)/s);
  assert.match(appCss, /#bcReplyBanner,\s*\n#bcPendingImagePreview\s*\{[^}]*max-width:\s*42rem;/s);
  assert.match(appCss, /\.flow-studio-shell\s*\{[^}]*max-width:\s*42rem;/s);

  // Agent switcher must import ./feeds.js (not broken ./js/feeds.js) and disconnect stale SSE stream
  assert.match(settingsJs, /import\("\.\/feeds\.js"\)/);
  assert.match(settingsJs, /disconnectBrainStream/);
});

test("reusable edge-blur-fade helper drives DM top/bottom and Backchannel bottom fades", () => {
  const indexHtml = readFileSync(join(WEB_DIR, "index.html"), "utf8");
  const inboxCss = readFileSync(join(WEB_DIR, "inbox.css"), "utf8");

  // DM top drag strip and both DM/Backchannel bottom composer fades share .edge-blur-fade
  assert.match(
    indexHtml,
    /class="edge-blur-fade edge-blur-fade-top inbox-dm-top-drag"\s+data-tauri-drag-region\s+aria-hidden="true"/
  );
  assert.match(
    indexHtml,
    /class="chat-scroll-stage chat-scroll-stage-dm[^"]*"[\s\S]*?id="chatScroll"[\s\S]*?class="edge-blur-fade edge-blur-fade-bottom chat-composer-fade" aria-hidden="true"/
  );
  assert.match(
    indexHtml,
    /class="chat-scroll-stage chat-scroll-stage-bc[^"]*"[\s\S]*?id="bcMessagesScroll"[\s\S]*?class="edge-blur-fade edge-blur-fade-bottom chat-composer-fade" aria-hidden="true"/
  );

  // Reusable helper exposes configurable custom properties, four edge directions, and drag-region safety
  assert.match(
    inboxCss,
    /\.edge-blur-fade\s*\{[^}]*--edge-fade-color:\s*var\(--sc-bg\);[^}]*--edge-fade-size:[^;]+;[^}]*--edge-fade-blur:[^;]+;[^}]*pointer-events:\s*none;/s
  );
  assert.match(
    inboxCss,
    /\.edge-blur-fade\[data-tauri-drag-region\]\s*\{[^}]*pointer-events:\s*auto;/s
  );
  assert.match(inboxCss, /\.edge-blur-fade-top\s*\{[^}]*--edge-fade-dir:\s*to top;/s);
  assert.match(inboxCss, /\.edge-blur-fade-bottom\s*\{[^}]*--edge-fade-dir:\s*to bottom;/s);
  assert.match(inboxCss, /\.edge-blur-fade-left\s*\{[^}]*--edge-fade-dir:\s*to left;/s);
  assert.match(inboxCss, /\.edge-blur-fade-right\s*\{[^}]*--edge-fade-dir:\s*to right;/s);

  // Shared helper implements theme-aware color-mix gradient, masked backdrop blur, and reduced transparency fallback
  assert.match(
    inboxCss,
    /\.edge-blur-fade::after\s*\{[^}]*linear-gradient\(\s*var\(--edge-fade-dir\)[\s\S]*?color-mix\(in srgb,\s*var\(--edge-fade-color\)/s
  );
  assert.match(
    inboxCss,
    /\.edge-blur-fade::before\s*\{[^}]*backdrop-filter:\s*blur\(var\(--edge-fade-blur\)\)[\s\S]*?mask-image:\s*linear-gradient\(\s*var\(--edge-fade-dir\)/s
  );
  assert.match(
    inboxCss,
    /@media\s*\(prefers-reduced-transparency:\s*reduce\)\s*\{\s*\.edge-blur-fade::before\s*\{[^}]*backdrop-filter:\s*none;/s
  );

  // Consumers stay thin: no duplicate flat gradient on .inbox-dm-top-drag, padding matches composer fade height
  const topDragRule = inboxCss.match(/\.inbox-dm-top-drag\s*\{[^}]*\}/s)?.[0];
  assert.ok(topDragRule, "expected .inbox-dm-top-drag rule in web/inbox.css");
  assert.match(topDragRule, /--edge-fade-size:\s*var\(--sc-top-bar-h\)/);
  assert.doesNotMatch(topDragRule, /linear-gradient/);
  assert.match(inboxCss, /#chatScroll,\s*\n#bcMessagesScroll\s*\{[^}]*padding-bottom:\s*var\(--sc-composer-fade-h/s);
});

test("Backchannel top chrome + studio strip and Peer DM reuse .edge-blur-fade without duplicate fade helpers or hard borders", () => {
  const indexHtml = readFileSync(join(WEB_DIR, "index.html"), "utf8");
  const inboxCss = readFileSync(join(WEB_DIR, "inbox.css"), "utf8");
  const appCss = readFileSync(join(WEB_DIR, "app.css"), "utf8");
  const lightCss = readFileSync(join(WEB_DIR, "theme-light.css"), "utf8");

  // Single shared helper: no duplicate .chat-edge-fade rules
  assert.doesNotMatch(inboxCss, /\.chat-edge-fade\b/);
  assert.match(inboxCss, /\.edge-blur-fade\s*\{[^}]*--edge-fade-ramp:\s*100%;/s);

  // Backchannel embeds header + #bcActivityBar (#btnBcTasksPill + #bcStudioStrip) inside .bc-top-chrome backed by .edge-blur-fade-top without hard borders
  assert.match(
    indexHtml,
    /id="backchannelStageView"[^>]*class="[^"]*\brelative\b[^"]*"[\s\S]*?<div class="bc-top-chrome">\s*<div class="edge-blur-fade edge-blur-fade-top bc-top-fade" aria-hidden="true"><\/div>[\s\S]*?class="bc-stage-head[^"]*"[\s\S]*?id="bcActivityBar"[\s\S]*?id="btnBcTasksPill"[\s\S]*?id="bcStudioStrip"/
  );
  const bcHeadTag = indexHtml.match(/<div[^>]*class="bc-stage-head[^"]*"[^>]*>/);
  assert.ok(bcHeadTag, "bc-stage-head element must exist");
  assert.doesNotMatch(bcHeadTag[0], /\bborder-b\b/);
  assert.match(appCss, /\.bc-studio-strip\s*\{[^}]*border-bottom:\s*0;/s);
  assert.doesNotMatch(lightCss, /\.bc-studio-strip\s*\{[^}]*border-bottom-color/s);

  // Peer DM reuses .edge-blur-fade top and bottom without hard dividers
  assert.match(
    indexHtml,
    /id="peerDmStageView"[^>]*class="[^"]*\brelative\b[^"]*"[\s\S]*?<div class="peer-dm-top-chrome">\s*<div class="edge-blur-fade edge-blur-fade-top peer-dm-top-fade" aria-hidden="true"><\/div>[\s\S]*?id="peerDmScroll"[\s\S]*?class="edge-blur-fade edge-blur-fade-bottom chat-composer-fade" aria-hidden="true"/
  );

  // Top chrome fades override --edge-fade-ramp and studio strip expands Backchannel top inset
  assert.match(inboxCss, /\.bc-top-chrome\s*>\s*\.bc-top-fade,\s*\n\.peer-dm-top-chrome\s*>\s*\.peer-dm-top-fade\s*\{[^}]*--edge-fade-ramp:\s*var\(--sc-top-fade-ramp/s);
  assert.match(inboxCss, /#backchannelStageView:has\(#bcStudioStrip:not\(\.hidden\)\)/);
  assert.match(inboxCss, /#backchannelStageView\[data-studio-strip-active="true"\]/);
});

test("Backchannel top bar stays decluttered: Tasks-only right action, Clear history in Room Info, aligned header/strip geometry", () => {
  const indexHtml = readFileSync(join(WEB_DIR, "index.html"), "utf8");
  const appCss = readFileSync(join(WEB_DIR, "app.css"), "utf8");
  const inboxCss = readFileSync(join(WEB_DIR, "inbox.css"), "utf8");
  const lightCss = readFileSync(join(WEB_DIR, "theme-light.css"), "utf8");
  const chromeJs = readFileSync(join(WEB_DIR, "js/inbox/chrome.js"), "utf8");
  const apiJs = readFileSync(join(WEB_DIR, "js/inbox/api.js"), "utf8");
  const bcJs = readFileSync(join(WEB_DIR, "js/06-backchannel.js"), "utf8");
  const studioJs = readFileSync(join(WEB_DIR, "js/backchannel-studio.js"), "utf8");

  // Git status pill, `…` room overflow menu, and header agent avatar strip are completely removed
  assert.doesNotMatch(indexHtml, /id="bcWorkspacePillWrap"|id="btnBcWorkspacePill"/);
  assert.doesNotMatch(indexHtml, /id="bcRoomSettingsWrap"|id="btnBcRoomSettings"|id="bcRoomSettingsPopover"/);
  assert.doesNotMatch(indexHtml, /id="btnBcAutoToggle"|id="btnBcSpark"|id="bcRoomSettingsWorkspaces"|id="btnBcClear"/);
  assert.doesNotMatch(indexHtml, /id="bcParticipantsWrap"|id="bcParticipantsRow"|id="bcRosterPopover"/);
  assert.doesNotMatch(bcJs, /btnBcRoomSettings|bcRoomSettingsPopover|btnBcAutoToggle|btnBcSpark|btnBcClear|btnBcRoomInfo|subcore:bc-popover-open/);
  assert.doesNotMatch(studioJs, /bcParticipantsWrap|bcParticipantsRow|bcRosterPopover|btnBcRosterToggle|bc-idle-avatar-btn|bc-live-avatar-btn|bc-studio-avatar-compact|bc-roster-overflow-btn/);
  assert.doesNotMatch(inboxCss, /\.bc-stage-participants\b/);
  assert.doesNotMatch(appCss, /\.bc-settings-item\b|\.bc-idle-avatar-btn\b|\.bc-live-avatar-btn\b|\.bc-studio-avatar-compact\b|\.bc-roster-overflow-btn\b|\.bc-hide-mobile\b|\.bc-hide-desktop\b|@keyframes bcLivePulse\b/);
  assert.doesNotMatch(lightCss, /#btnBcWorkspacePill|#bcWorkspacePopover|#bcRoomSettingsPopover|#bcRosterPopover|\.bc-settings-item\b|\.bc-roster-overflow-btn\b/);

  // Centered header holds #bcRoomTitle; #bcActivityBar places the Tasks-only action on the left of #bcStudioStrip (centered when idle)
  const centerMatch = indexHtml.match(/<div[^>]*class="bc-stage-center[^>]*>([\s\S]*?)<\/div>\s*<\/div>\s*<div id="bcActivityBar"/);
  assert.ok(centerMatch, "bc-stage-center container must wrap room title");
  assert.match(centerMatch[1], /id="bcRoomTitle"/);
  assert.doesNotMatch(centerMatch[1], /id="btnBcTasksPill"/);
  const activityBarMatch = indexHtml.match(/<div id="bcActivityBar"[^>]*>([\s\S]*?)<\/div>\s*<\/div>\s*<div class="chat-scroll-stage/);
  assert.ok(activityBarMatch, "bcActivityBar container must wrap Tasks action and studio strip");
  assert.match(activityBarMatch[1], /class="bc-stage-actions[\s\S]*?id="btnBcTasksPill"[\s\S]*?id="bcStudioStrip"/);
  const actionsMatch = indexHtml.match(/<div class="bc-stage-actions[^>]*>([\s\S]*?)<\/div>/);
  assert.ok(actionsMatch, "bc-stage-actions container must exist");
  const actionButtons = actionsMatch[1].match(/<button\b/g) || [];
  assert.equal(actionButtons.length, 1, "bc-stage-actions must contain only the Tasks button");
  assert.match(actionsMatch[1], /id="btnBcTasksPill"[^>]*class="[^"]*\bbc-tasks-btn\b/);
  assert.match(indexHtml, /id="bcRoomTitle"[\s\S]*?title="Room Info \(⌘I\)"/);
  assert.match(chromeJs, /ftBtn\?\.classList\.toggle\("hidden",\s*isPeerDm\s*\|\|\s*isRoom\)/);
  assert.match(chromeJs, /infoBtn\?\.classList\.toggle\("hidden",\s*isPeerDm\s*\|\|\s*isRoom\)/);

  // Clear history lives inside the Room Info modal (#roomModal) opened by clicking the room name
  const roomModalSection = indexHtml.match(/<div id="roomModal"[\s\S]*?<\/form>/);
  assert.ok(roomModalSection, "roomModal must exist");
  assert.match(roomModalSection[0], /id="btnRoomModalClear"[^>]*>Clear history<\/button>/);
  assert.match(chromeJs, /btnRoomModalClear/);
  assert.match(chromeJs, /clearRoomHistory/);
  assert.match(apiJs, /export const clearRoomHistory/);

  // Centered 3-column desktop header, centered activity bar (Tasks left of studio cards), and per-card hue styling
  assert.match(inboxCss, /\.bc-stage-head\s*\{[^}]*display:\s*grid;[^}]*grid-template-columns:\s*1fr auto 1fr;[^}]*min-height:\s*var\(--sc-top-bar-h\);[^}]*padding:\s*8px 24px 4px !important;/s);
  assert.match(inboxCss, /\.bc-stage-center\s*\{[^}]*grid-column:\s*2;[^}]*justify-self:\s*center;/s);
  assert.match(inboxCss, /\.bc-room-title-btn\s*\{[^}]*height:\s*32px;[^}]*line-height:\s*32px;[^}]*max-width:/s);
  assert.match(appCss, /\.bc-activity-bar\s*\{[^}]*display:\s*flex;[^}]*align-items:\s*center;[^}]*justify-content:\s*center;/s);
  assert.match(appCss, /\.bc-studio-strip-track\s*\{[^}]*width:\s*fit-content;[^}]*max-width:\s*100%;/s);
  assert.match(appCss, /\.bc-studio-card\s*\{[^}]*max-width:\s*268px;/s);
  assert.match(appCss, /\.bc-studio-card\.is-single\s*\{[^}]*width:\s*340px;/s);

  // Mobile hides the secondary #bcRoomTitle since #appHeader already shows the room title
  assert.match(inboxCss, /@media \(max-width: 767px\)[\s\S]*#bcRoomTitle\s*\{\s*display:\s*none !important;/);

  // iOS Backchannel drops the old spark/prompt button and Room settings overflow menu too
  const iosChat = readFileSync(join(dirname(WEB_DIR), "ios/Subcore/ChatView.swift"), "utf8");
  const iosHub = readFileSync(join(dirname(WEB_DIR), "ios/Subcore/HubClient.swift"), "utf8");
  const iosRoomInfo = readFileSync(join(dirname(WEB_DIR), "ios/Subcore/BackchannelRoomInfoSheet.swift"), "utf8");
  const iosProj = readFileSync(join(dirname(WEB_DIR), "ios/Subcore.xcodeproj/project.pbxproj"), "utf8");
  assert.doesNotMatch(iosChat, /sparkBackchannel|isSparking|Prompt a reply|Prompting…|prompt a reply from the menu|Room settings|slider\.horizontal\.3/);
  assert.doesNotMatch(iosHub, /func sparkBackchannel|\/spark/);

  // iOS Room Info sheet supports room rename, member management, member rename, clear history, and delete room (no auto-reply toggle)
  assert.match(iosChat, /BackchannelRoomInfoSheet\(/);
  assert.match(iosProj, /BackchannelRoomInfoSheet\.swift in Sources/);
  assert.match(iosRoomInfo, /navigationTitle\("Room Info"\)/);
  assert.match(iosRoomInfo, /TextField\("Room name"/);
  assert.match(iosRoomInfo, /hub\.updateRoom\(/);
  assert.match(iosRoomInfo, /hub\.updateAgent\(/);
  assert.match(iosRoomInfo, /hub\.clearRoomHistory\(/);
  assert.match(iosRoomInfo, /hub\.deleteRoom\(/);
  assert.match(iosHub, /func clearRoomHistory\(roomId:/);
  assert.match(iosHub, /func deleteRoom\(roomId:/);
  assert.match(iosHub, /func updateAgent\(id:/);

  // Backchannel workspaces, spark, and auto-reply stay removed across Web, iOS, and Rust
  const settingsHubJs = readFileSync(join(WEB_DIR, "js/05-settings-hub.js"), "utf8");
  const iosInboxModels = readFileSync(join(dirname(WEB_DIR), "ios/Subcore/InboxModels.swift"), "utf8");
  const iosModels = readFileSync(join(dirname(WEB_DIR), "ios/Subcore/Models.swift"), "utf8");
  const serverModRs = readFileSync(join(dirname(WEB_DIR), "src-tauri/src/server/mod.rs"), "utf8");
  const roomsApiRs = readFileSync(join(dirname(WEB_DIR), "src-tauri/src/server/rooms_api.rs"), "utf8");
  const bcApiRs = readFileSync(join(dirname(WEB_DIR), "src-tauri/src/server/backchannel_api.rs"), "utf8");
  const relayRs = readFileSync(join(dirname(WEB_DIR), "src-tauri/src/server/hub_room_relay.rs"), "utf8");
  const roomsCoreRs = readFileSync(join(dirname(WEB_DIR), "src-tauri/src/core/rooms.rs"), "utf8");
  assert.doesNotMatch(indexHtml, /roomModalAutoWrap|roomModalAutoToggle|Auto-reply between agents/);
  assert.doesNotMatch(chromeJs, /roomAutoWrap|roomAutoToggle|auto_reply/);
  assert.doesNotMatch(settingsHubJs, /\bbcAutoReply\b/);
  assert.doesNotMatch(bcJs, /\bbcAutoReply\b|auto_reply/);
  assert.doesNotMatch(iosRoomInfo, /backchannelAutoReply|Auto-reply|autoReply/);
  assert.doesNotMatch(iosChat, /backchannelAutoReply/);
  assert.doesNotMatch(iosHub, /backchannelAutoReply|autoReply|auto_reply/);
  assert.doesNotMatch(iosInboxModels, /autoReply/);
  assert.doesNotMatch(iosModels, /autoReply/);
  assert.doesNotMatch(serverModRs, /api_rooms_spark|\/rooms\/\{id\}\/spark/);
  assert.doesNotMatch(roomsApiRs, /api_rooms_spark|spark_room_inner|RoomSparkPayload|collect_hub_workspaces|auto_reply/);
  assert.doesNotMatch(bcApiRs, /collect_hub_workspaces|WorkspaceActivity|inspect_git_workspace/);
  assert.doesNotMatch(relayRs, /auto_reply/);
  assert.doesNotMatch(roomsCoreRs, /\bpub auto_reply\b|default_auto_reply/);
});

test("docked Studio activity banner adapts cleanly to desktop light mode while preserving dark mode", () => {
  const indexHtml = readFileSync(join(WEB_DIR, "index.html"), "utf8");
  const appCss = readFileSync(join(WEB_DIR, "app.css"), "utf8");
  const lightCss = readFileSync(join(WEB_DIR, "theme-light.css"), "utf8");

  // #liveStudioCard must not be pinned to forced dark-canvas white text overrides in light mode
  assert.doesNotMatch(lightCss, /#liveStudioCard\b/);

  // #studioCardPhase should not hardcode dark text-shadow inline so light mode can override cleanly
  const phaseTag = indexHtml.match(/<div[^>]*id="studioCardPhase"[^>]*>/);
  assert.ok(phaseTag, "studioCardPhase element must exist");
  assert.doesNotMatch(phaseTag[0], /text-shadow/);
  assert.match(appCss, /#studioCardPhase\s*\{[^}]*text-shadow:/s);

  // Light theme must style the docked shell, frosted surface, veil, orb, badge, typography, and controls
  assert.match(lightCss, /:root\[data-theme="light"\]\s+\.flow-studio-shell\s*\{/);
  assert.match(lightCss, /:root\[data-theme="light"\]\s+\.flow-studio-card\s*\{/);
  assert.match(lightCss, /:root\[data-theme="light"\]\s+\.flow-studio-veil\s*\{/);
  assert.match(lightCss, /:root\[data-theme="light"\]\s+\.flow-studio-orb-slot\s*\{/);
  assert.match(lightCss, /:root\[data-theme="light"\]\s+#studioOrbAvatar\s*\{/);
  assert.match(lightCss, /:root\[data-theme="light"\]\s+#studioCardMeta\s*\{/);
  assert.match(lightCss, /:root\[data-theme="light"\]\s+#studioCardPhase\s*\{[^}]*text-shadow:/s);
  assert.match(lightCss, /:root\[data-theme="light"\]\s+#studioExpandBtn\s*\{/);
  assert.match(lightCss, /:root\[data-theme="light"\]\s+#studioStopBtn\s*\{/);
  assert.match(lightCss, /:root\[data-theme="light"\]\s+\.flow-step-pip\s*\{/);
});
