import test from "node:test";
import assert from "node:assert/strict";
import {
  collectMentionParticipants,
  findMentionMatches,
  formatComposerMentionsHtml,
  formatMentionsInHtml,
  getMentionParticipants,
  sanitizeMentionAccent,
  setMentionContext,
} from "./mentions.js";

const SAMPLE_PARTICIPANTS = [
  { id: "alpha", name: "Nova", accent: "#38bdf8" },
  { id: "alpha-prime", name: "Nova Prime", accent: "#a78bfa" },
  { id: "beta", name: "Atlas", accent: "#34d399" },
];

test("sanitizeMentionAccent validates hex colors and blocks injection", () => {
  assert.equal(sanitizeMentionAccent("#38bdf8"), "#38bdf8");
  assert.equal(sanitizeMentionAccent("#abc"), "#abc");
  assert.equal(sanitizeMentionAccent("red; background:url(x)"), "#38bdf8");
  assert.equal(sanitizeMentionAccent(""), "#38bdf8");
});

test("collectMentionParticipants merges room, registry, active agent, and configured user dynamically", () => {
  const list = collectMentionParticipants({
    roomParticipants: [{ id: "alpha", name: "Nova", accent: "#f59e0b" }],
    agents: [
      { id: "alpha", name: "Nova", accent: "#38bdf8" },
      { id: "beta", name: "Atlas", accent: "#34d399" },
    ],
    activeAgent: { id: "beta", name: "Atlas", accent: "#34d399" },
    userName: "Jordan",
  });
  assert.equal(list.length, 3);
  assert.equal(list[0].name, "Nova");
  assert.equal(list[0].accent, "#f59e0b"); // room participant takes precedence
  assert.equal(list[1].name, "Atlas");
  assert.equal(list[2].name, "Jordan");
  assert.equal(list[2].kind, "user");

  // Generic placeholder user names are skipped.
  const withoutGeneric = collectMentionParticipants({
    agents: [{ id: "beta", name: "Atlas", accent: "#34d399" }],
    userName: "User",
  });
  assert.equal(withoutGeneric.length, 1);
});

test("findMentionMatches respects word boundaries, longest-first, case-insensitivity, and IDs", () => {
  const hits = findMentionMatches(
    "Hey @nova prime, ask @Atlas and @alpha — skip mail@nova.dev and @novalist, keep (@Nova)!",
    SAMPLE_PARTICIPANTS
  );
  assert.deepEqual(
    hits.map((h) => [h.raw, h.participant.id]),
    [
      ["@nova prime", "alpha-prime"],
      ["@Atlas", "beta"],
      ["@alpha", "alpha"],
      ["@Nova", "alpha"],
    ]
  );
});

test("formatMentionsInHtml styles agent bubbles and skips code, pre, links, attributes, and existing chips", () => {
  const html =
    '<p title="@Nova">Ping @nova and @Atlas, check <code>@Nova</code>, ' +
    '<pre><code>@Atlas</code></pre>, and <a href="https://example.com/@Nova">@Nova</a>.</p>';
  const formatted = formatMentionsInHtml(html, SAMPLE_PARTICIPANTS, { isUserBubble: false });

  assert.match(formatted, /^<p title="@Nova">Ping /);
  assert.match(
    formatted,
    /<span class="mention-chip bc-mention-chip" style="--mention-accent:#38bdf8;" data-mention-id="alpha">@Nova<\/span>/
  );
  assert.match(
    formatted,
    /<span class="mention-chip bc-mention-chip" style="--mention-accent:#34d399;" data-mention-id="beta">@Atlas<\/span>/
  );
  assert.ok(formatted.includes("<code>@Nova</code>"));
  assert.ok(formatted.includes("<pre><code>@Atlas</code></pre>"));
  assert.ok(formatted.includes('<a href="https://example.com/@Nova">@Nova</a>'));

  // Idempotent when called a second time.
  assert.equal(
    formatMentionsInHtml(formatted, SAMPLE_PARTICIPANTS, { isUserBubble: false }),
    formatted
  );
});

test("formatMentionsInHtml applies user-bubble class for outgoing messages", () => {
  const formatted = formatMentionsInHtml("Hey @Atlas look here", SAMPLE_PARTICIPANTS, {
    isUserBubble: true,
  });
  assert.match(
    formatted,
    /<span class="mention-chip bc-mention-chip mention-chip-user bc-mention-chip-user" style="--mention-accent:#34d399;" data-mention-id="beta">@Atlas<\/span>/
  );
});

test("formatComposerMentionsHtml preserves exact user casing/length and trailing newlines", () => {
  const plain = formatComposerMentionsHtml("No mentions here", SAMPLE_PARTICIPANTS);
  assert.equal(plain.hasMentions, false);
  assert.equal(plain.html, "");

  const styled = formatComposerMentionsHtml("hi @nova & @ATLAS\n", SAMPLE_PARTICIPANTS);
  assert.equal(styled.hasMentions, true);
  assert.equal(
    styled.html,
    'hi <mark class="mention-composer-token" style="--mention-accent:#38bdf8;">@nova</mark> &amp; ' +
      '<mark class="mention-composer-token" style="--mention-accent:#34d399;">@ATLAS</mark>\n\u200b'
  );
});

test("setMentionContext shares dynamic participants cleanly with extra overrides", () => {
  setMentionContext({
    agents: [{ id: "beta", name: "Atlas", accent: "#34d399" }],
    userName: "Jordan",
  });
  const list = getMentionParticipants([{ id: "gamma", name: "Echo", accent: "#fb7185" }]);
  assert.deepEqual(
    list.map((p) => p.name),
    ["Echo", "Atlas", "Jordan"]
  );
  setMentionContext({ roomParticipants: [], agents: [], activeAgent: null, userName: "" });
});
