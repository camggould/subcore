import test from "node:test";
import assert from "node:assert/strict";
import { extractActionCards, stripActionCardTokensForSnippet, actionChipStyle, createActionChip } from "./action-cards.js";
import { inferArtifactLinkLabel, isRichCardAction, normalizeActionDetails, normalizeActionLinks, normalizeCardActions, resolveCardActions } from "./rich-cards.js";

function createFakeDom() {
  class El {
    constructor(tag) {
      this.tagName = tag.toUpperCase(); this.className = ""; this.children = [];
      this.dataset = {}; this.attrs = {}; this.listeners = {}; this.hidden = false;
      this.disabled = false; this.textContent = ""; this.innerHTML = "";
      this.style = { vars: {}, setProperty: (k, v) => { this.style.vars[k] = v; } };
      const cls = new Set();
      this.classList = {
        toggle: (c, f) => (f === undefined ? (cls.has(c) ? cls.delete(c) : cls.add(c)) : f ? cls.add(c) : cls.delete(c)),
        contains: (c) => cls.has(c),
      };
    }
    appendChild(c) { this.children.push(c); return c; }
    insertBefore(c, ref) {
      const idx = this.children.indexOf(ref);
      if (idx === -1) this.children.push(c);
      else this.children.splice(idx, 0, c);
      return c;
    }
    setAttribute(k, v) { this.attrs[k] = String(v); }
    removeAttribute(k) { delete this.attrs[k]; }
    getAttribute(k) { return this.attrs[k] ?? null; }
    addEventListener(t, fn) { (this.listeners[t] ||= []).push(fn); }
    async click(ev = {}) {
      for (const fn of this.listeners.click || []) await fn(ev);
    }
    findAll(c, acc = []) {
      const classes = new Set(this.className.split(/\s+/).filter(Boolean));
      if (classes.has(c) || this.classList.contains(c)) acc.push(this);
      for (const ch of this.children) ch.findAll(c, acc);
      return acc;
    }
  }
  return { createElement: (tag) => new El(tag) };
}

test("extractActionCards parses nested links/details and upgrades legacy Tailscale OTA & kickoff lines", () => {
  const raw =
    'Shipped.\n\n[[action_card:{"kind":"studio_complete","title":"Rich Deploy Cards","subtitle":"Verified","url":"https://github.com/org/repo/pull/63","links":[{"label":"PR #63","url":"https://github.com/org/repo/pull/63","primary":true},{"label":"preview","url":"/sandbox/preview/index.html"}],"details":["Step 1: Audited","Step 2: Tested"]}]]';
  const { cleaned, actions } = extractActionCards(raw);
  assert.equal(cleaned, "Shipped.");
  assert.equal(actions.length, 1);
  assert.equal(actions[0].links[0].label, "PR #63");
  assert.deepEqual(actions[0].details, ["Step 1: Audited", "Step 2: Tested"]);

  const ota = extractActionCards("iOS build `65fe00e` ready over Tailscale OTA — install here: https://ota.example.test/releases/65fe00e");
  assert.equal(ota.cleaned, "");
  assert.equal(ota.actions.length, 1);
  assert.equal(ota.actions[0].kind, "device_deploy");
  assert.equal(ota.actions[0].title, "iOS Update Ready");
  assert.equal(ota.actions[0].links[0].label, "Install Update");
  assert.equal(ota.actions[0].links[0].primary, true);
  assert.equal(ota.actions[0].links[0].url, "https://ota.example.test/releases/65fe00e");

  const kickoff = extractActionCards("Pushing now.\n\n*(Building & installing merged `main` iOS `65fe00e` onto your paired iPhone — I'll let you know when it lands.)*");
  assert.equal(kickoff.cleaned, "Pushing now.");
  assert.equal(kickoff.actions[0].title, "Deploying iOS App");
});

test("inferArtifactLinkLabel and normalizeActionLinks sanitize and deduplicate links", () => {
  assert.equal(inferArtifactLinkLabel("https://github.com/org/repo/pull/42"), "PR #42");
  assert.equal(inferArtifactLinkLabel("https://github.com/org/repo/issues/9"), "Issue #9");
  assert.equal(inferArtifactLinkLabel("https://github.com/org/repo/commit/1234567890abcdef"), "Commit 1234567");
  assert.equal(inferArtifactLinkLabel("/sandbox/organism/index.html"), "organism preview");
  assert.equal(inferArtifactLinkLabel("/sandbox/ui-preview/index.html"), "ui-preview");
  assert.equal(inferArtifactLinkLabel("https://www.demo.example.com/app"), "demo.example.com");

  const links = normalizeActionLinks(
    [
      { label: "Install Update", url: "https://ota.example.test/r/1", primary: true },
      { label: "Bad", url: "javascript:alert(1)", primary: true },
      { label: "ProtoRel", url: "//evil.example.test/x" },
      { label: "Dup", url: "https://ota.example.test/r/1" },
      { label: "", url: "/sandbox/demo/index.html", primary: true },
    ],
    null,
    (p) => `/api/proxy${p}`
  );
  assert.equal(links.length, 2);
  assert.equal(links[0].primary, true);
  assert.equal(links[1].href, "/api/proxy/sandbox/demo/index.html");
  assert.equal(links[1].primary, false);
  assert.equal(links[1].isSandboxPreview, true);
  assert.equal(normalizeActionLinks(null, "https://github.com/org/repo/pull/88")[0].label, "PR #88");
});

test("isRichCardAction, snippets, and expandable DOM card behavior", () => {
  assert.equal(isRichCardAction({ kind: "device_deploy", title: "iOS Update Ready" }), true);
  assert.equal(isRichCardAction({ kind: "studio_complete", title: "Done" }), true);
  assert.equal(isRichCardAction({ kind: "music_play", title: "Track" }), false);
  assert.equal(isRichCardAction({ kind: "custom", title: "Info", details: ["Line 1"] }), true);
  assert.equal(stripActionCardTokensForSnippet('[[action_card:{"kind":"device_deploy","title":"iOS Update Ready"}]]'), "iOS Update Ready");
  assert.deepEqual(normalizeActionDetails("Line A\n\nLine B"), ["Line A", "Line B"]);
  assert.ok(actionChipStyle("device_deploy").svg.includes("<svg"));

  const prevDoc = globalThis.document;
  globalThis.document = createFakeDom();
  try {
    let openedPath = null;
    const card = createActionChip(
      {
        kind: "studio_complete", title: "Layout Polish", subtitle: "All checks green",
        links: [{ label: "PR #70", url: "https://github.com/org/repo/pull/70", primary: true }, { label: "preview", url: "/sandbox/preview/index.html" }],
        details: ["Step 1: Built card", "Step 2: Verified gate"],
      },
      { openSandboxDrawer: (path) => { openedPath = path; } }
    );
    const [toggle] = card.findAll("rich-chat-card-toggle");
    const [details] = card.findAll("rich-chat-card-details");
    assert.equal(details.hidden, true);
    toggle.click();
    assert.equal(details.hidden, false);
    assert.equal(toggle.getAttribute("aria-expanded"), "true");
    const links = card.findAll("rich-chat-card-link");
    assert.equal(links[0].className.includes("is-primary"), true);
    let prevented = false;
    links[1].click({ preventDefault: () => { prevented = true; } });
    assert.equal(prevented, true);
    assert.equal(openedPath, "/sandbox/preview/index.html");
  } finally {
    globalThis.document = prevDoc;
  }
});

test("cooldown skipped cards normalize allowlisted actions, infer legacy fallback, and post force rebuild", async () => {
  const raw =
    '[[action_card:{"kind":"device_deploy_error","title":"Rebuild Skipped","subtitle":"Rebuild cooldown active (142s remaining) to prevent restart loops.","actions":[{"id":"force_rebuild","label":"Rebuild anyway","primary":true,"reason":"Apply PR #74"},{"id":"arbitrary_exec","label":"Nope"}]}]]';
  const { actions } = extractActionCards(raw);
  assert.equal(actions.length, 1);
  assert.deepEqual(actions[0].actions, [
    { id: "force_rebuild", label: "Rebuild anyway", primary: true, reason: "Apply PR #74" },
  ]);
  assert.deepEqual(normalizeCardActions([{ id: "unknown" }]), []);

  // Legacy persisted cooldown card (no explicit actions field) still gets Rebuild anyway
  const legacyLocal = resolveCardActions({
    kind: "device_deploy_error",
    title: "Rebuild Skipped",
    subtitle: "Rebuild cooldown active (90s remaining) to prevent restart loops.",
  });
  assert.equal(legacyLocal.length, 1);
  assert.equal(legacyLocal[0].id, "force_rebuild");
  assert.equal(legacyLocal[0].label, "Rebuild anyway");

  const legacyIos = resolveCardActions({
    kind: "device_deploy_error",
    title: "iOS Deploy Skipped",
    subtitle: "iOS deploy cooldown active (45s remaining).",
  });
  assert.equal(legacyIos.length, 1);
  assert.equal(legacyIos[0].id, "force_ios_deploy");
  assert.equal(legacyIos[0].label, "Deploy anyway");

  // Non-cooldown errors must NOT receive a Force Rebuild button
  assert.deepEqual(
    resolveCardActions({
      kind: "device_deploy_error",
      title: "Rebuild Skipped",
      subtitle: "Local repo has uncommitted tracked changes — commit or stash them before rebuilding.",
    }),
    []
  );

  const prevDoc = globalThis.document;
  globalThis.document = createFakeDom();
  try {
    const calls = [];
    let startedId = null;
    const card = createActionChip(actions[0], {
      resolveUrl: (p) => `http://127.0.0.1:8080${p}`,
      fetch: async (url, init) => {
        calls.push({ url, init });
        return {
          ok: true,
          status: 200,
          json: async () => ({ ok: true, started: true, target_sha: "abc1234" }),
        };
      },
      onCardActionStarted: (id) => { startedId = id; },
    });
    const [btn] = card.findAll("rich-chat-card-action");
    assert.ok(btn, "expected Rebuild anyway action button");
    assert.equal(btn.dataset.cardAction, "force_rebuild");
    await btn.click();
    assert.equal(calls.length, 1);
    assert.equal(calls[0].url, "http://127.0.0.1:8080/api/app/local-build/rebuild");
    assert.equal(calls[0].init.method, "POST");
    assert.deepEqual(JSON.parse(calls[0].init.body), {
      force: true,
      bypass_cooldown: true,
      reason: "Apply PR #74",
    });
    assert.equal(btn.disabled, true);
    assert.equal(btn.classList.contains("is-done"), true);
    assert.equal(btn.findAll("rich-chat-card-link-label")[0].textContent, "Rebuilding…");
    assert.equal(startedId, "force_rebuild");

    // Failed force-rebuild re-enables button and shows inline error status
    const failCard = createActionChip({
      kind: "device_deploy_error",
      title: "Rebuild Skipped",
      subtitle: "Rebuild cooldown active (60s remaining) to prevent restart loops.",
    }, {
      fetch: async () => ({
        ok: false,
        status: 400,
        text: async () => "Local repo has uncommitted tracked changes",
      }),
    });
    const [failBtn] = failCard.findAll("rich-chat-card-action");
    await failBtn.click();
    assert.equal(failBtn.disabled, false);
    assert.equal(failBtn.findAll("rich-chat-card-link-label")[0].textContent, "Rebuild anyway");
    const [statusEl] = failCard.findAll("rich-chat-card-action-status");
    assert.ok(statusEl);
    assert.equal(statusEl.classList.contains("is-error"), true);
    assert.equal(statusEl.textContent, "Local repo has uncommitted tracked changes");
  } finally {
    globalThis.document = prevDoc;
  }
});
