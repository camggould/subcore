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

test("DM and Backchannel chat scroll viewports render a theme-aware blur/gradient fade above the composer", () => {
  const indexHtml = readFileSync(join(WEB_DIR, "index.html"), "utf8");
  const inboxCss = readFileSync(join(WEB_DIR, "inbox.css"), "utf8");

  // Both DM (#chatScroll) and Backchannel (#bcMessagesScroll) are wrapped in .chat-scroll-stage with .chat-composer-fade
  assert.match(
    indexHtml,
    /class="chat-scroll-stage chat-scroll-stage-dm[^"]*"[\s\S]*?id="chatScroll"[\s\S]*?class="chat-composer-fade" aria-hidden="true"/
  );
  assert.match(
    indexHtml,
    /class="chat-scroll-stage chat-scroll-stage-bc[^"]*"[\s\S]*?id="bcMessagesScroll"[\s\S]*?class="chat-composer-fade" aria-hidden="true"/
  );

  // Fade overlay is non-interactive, theme-aware via --sc-bg, uses masked backdrop blur, and respects reduced transparency
  assert.match(inboxCss, /\.chat-composer-fade\s*\{[^}]*pointer-events:\s*none;/s);
  assert.match(inboxCss, /\.chat-composer-fade::after\s*\{[^}]*var\(--sc-bg\)/s);
  assert.match(inboxCss, /\.chat-composer-fade::before\s*\{[^}]*backdrop-filter:\s*blur\(/s);
  assert.match(inboxCss, /\.chat-composer-fade::before\s*\{[^}]*mask-image:\s*linear-gradient\(/s);
  assert.match(inboxCss, /@media\s*\(prefers-reduced-transparency:\s*reduce\)/);
  assert.match(inboxCss, /#chatScroll,\s*\n#bcMessagesScroll\s*\{[^}]*padding-bottom:\s*var\(--sc-composer-fade-h/s);
});
