import test from "node:test";
import assert from "node:assert/strict";
import { chatElementVisual, parseChatElements, summarizeMessageForReply, resolveReplyPreviewDisplay, renderReplyPreviewLine } from "./chat-elements.js";
import { createActionChip } from "./action-cards.js";

function createFakeDom() {
  const mk = (tag) => ({
    tagName: tag.toUpperCase(), className: "", textContent: "", _innerHTML: "",
    style: { setProperty(k, v) { this[k] = v; } }, dataset: {}, attrs: {}, children: [],
    set innerHTML(v) { this._innerHTML = String(v); }, get innerHTML() { return this._innerHTML; },
    appendChild(c) { this.children.push(c); return c; },
    replaceChildren(...n) { this.children = [...n]; this.textContent = ""; this._innerHTML = ""; },
    setAttribute(k, v) { this.attrs[k] = String(v); }, getAttribute(k) { return this.attrs[k]; },
    addEventListener() {},
    findAll(cls) {
      const out = this.className.split(/\s+/).includes(cls) ? [this] : [];
      for (const c of this.children) out.push(...c.findAll(cls));
      return out;
    },
  });
  return { createElement: mk };
}

test("parseChatElements produces one shared descriptor for full rendering and reply previews", () => {
  const raw = '[[action_card:{"details":["Step 1: Audited","Step 2: Verified"],"kind":"studio_complete","links":[{"label":"PR #77","url":"https://github.com/org/repo/pull/77","primary":true}],"subtitle":"All checks green","title":"Rich Reply Previews"}]]';
  const parsed = parseChatElements(raw, { role: "assistant" });
  assert.equal(parsed.cleaned, "");
  assert.equal(parsed.elements.length, 1);
  assert.deepEqual([parsed.elements[0].kind, parsed.elements[0].icon, parsed.elements[0].title, parsed.elements[0].blurb], ["studio_complete", "check", "Rich Reply Previews", "All checks green"]);
  assert.deepEqual(parsed.elements[0].visual, chatElementVisual("studio_complete"));

  const summary = summarizeMessageForReply(raw);
  assert.deepEqual([summary.kind, summary.icon, summary.title, summary.blurb, summary.snippet], ["studio_complete", "check", "Rich Reply Previews", "All checks green", "Rich Reply Previews — All checks green"]);

  const rf = summarizeMessageForReply('```action_card\n{"kind":"device_deploy","title":"iOS Update Ready","subtitle":"Build 65fe00e"}\n```');
  assert.deepEqual([rf.kind, rf.icon, rf.title, rf.blurb], ["device_deploy", "deploy", "iOS Update Ready", "Build 65fe00e"]);
});

test("embeds, media, peer DMs, custom tags, and truncated legacy snippets resolve cleanly", () => {
  const rBsky = summarizeMessageForReply('[[bsky_post:{"handle":"artist.bsky.social","text":"Testing a new synth patch tonight"}]]');
  assert.deepEqual([rBsky.kind, rBsky.icon, rBsky.title, rBsky.blurb], ["bluesky_post", "bluesky", "@artist.bsky.social", "Testing a new synth patch tonight"]);

  const rStory = summarizeMessageForReply('[[story_reply:{"title":"Morning Run","caption":"5k in the rain"}]]');
  assert.deepEqual([rStory.kind, rStory.icon, rStory.title], ["story_reply", "story", "Morning Run"]);

  const rCap = summarizeMessageForReply("[[image:/gallery/shot-1.png]]\nCheck this frame");
  assert.deepEqual([rCap.kind, rCap.icon, rCap.title, rCap.snippet], ["image", "photo", null, "Check this frame"]);

  const rSvg = summarizeMessageForReply('<svg viewBox="0 0 10 10"><circle cx="5" cy="5" r="4"/></svg>');
  assert.deepEqual([rSvg.kind, rSvg.icon, rSvg.title], ["graphic", "graphic", "Graphic"]);

  const rCustom = summarizeMessageForReply('[[custom_widget:{"icon":"schedule","title":"Deploy Queue","subtitle":"2 pending"}]]');
  assert.deepEqual([rCustom.kind, rCustom.icon, rCustom.title, rCustom.blurb], ["card", "schedule", "Deploy Queue", "2 pending"]);

  const truncated = resolveReplyPreviewDisplay({ id: 99, sender: "assistant", snippet: '[[action_card:{"details":["Step 1: Audited reply previews across web and iOS","Step 2: Verif' });
  assert.deepEqual([truncated.kind, truncated.title], ["action", "Action card"]);
});

test("card renderer and reply preview renderer share one descriptor and visual contract", () => {
  const prevDoc = globalThis.document;
  globalThis.document = createFakeDom();
  try {
    const parsed = parseChatElements('[[action_card:{"kind":"music_play","title":"Midnight City","subtitle":"M83"}]]', { role: "assistant" });
    const chip = createActionChip(parsed.elements[0]);
    const [chipIcon] = chip.findAll("action-card-icon");
    const [chipTitle] = chip.findAll("action-card-title");
    assert.equal(chipTitle.textContent, "Midnight City");

    const previewHost = globalThis.document.createElement("div");
    renderReplyPreviewLine(previewHost, {
      id: 7, sender: "assistant",
      kind: parsed.elements[0].kind, icon: parsed.elements[0].icon,
      title: parsed.elements[0].title, blurb: parsed.elements[0].blurb,
      snippet: "Midnight City — M83",
    });
    const [previewIcon] = previewHost.findAll("reply-preview-icon");
    const [previewTitle] = previewHost.findAll("reply-preview-title");
    const [previewBlurb] = previewHost.findAll("reply-preview-blurb");
    assert.equal(previewIcon.innerHTML, chipIcon.innerHTML);
    assert.equal(previewTitle.textContent, "Midnight City");
    assert.equal(previewBlurb.textContent, "M83");
  } finally {
    globalThis.document = prevDoc;
  }
});
