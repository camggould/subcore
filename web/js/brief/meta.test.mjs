import test from "node:test";
import assert from "node:assert/strict";

import {
  buildBriefSignature,
  escBriefHtml,
  formatBriefBadge,
  formatBriefSummaryLine,
  formatBriefTime,
  safeExternalUrl,
  sliceSection,
} from "./meta.js";

test("formatBriefBadge clamps and hides zero", () => {
  assert.equal(formatBriefBadge(0), "");
  assert.equal(formatBriefBadge(-2), "");
  assert.equal(formatBriefBadge(4), "4");
  assert.equal(formatBriefBadge(140), "99+");
});

test("formatBriefSummaryLine formats concise human counts", () => {
  assert.equal(formatBriefSummaryLine({}), "All caught up");
  assert.equal(formatBriefSummaryLine({ decisions: 1, shipped: 3 }), "1 decision · 3 shipped");
  assert.equal(formatBriefSummaryLine({ decisions: 2, notes: 1 }), "2 decisions · 1 note");
  assert.equal(formatBriefSummaryLine({ live: 2 }), "2 working");
});

test("safeExternalUrl accepts only http/https", () => {
  assert.equal(safeExternalUrl("https://github.com/org/repo/pull/12"), "https://github.com/org/repo/pull/12");
  assert.equal(safeExternalUrl("http://localhost:8080/test"), "http://localhost:8080/test");
  assert.equal(safeExternalUrl("javascript:alert(1)"), null);
  assert.equal(safeExternalUrl("file:///etc/passwd"), null);
  assert.equal(safeExternalUrl(""), null);
});

test("sliceSection respects default calm density slice", () => {
  const items = [1, 2, 3, 4, 5, 6, 7];
  assert.deepEqual(sliceSection(items, false, 5), { visible: [1, 2, 3, 4, 5], hiddenCount: 2 });
  assert.deepEqual(sliceSection(items, true, 5), { visible: items, hiddenCount: 0 });
});

test("formatBriefTime produces compact relative stamps", () => {
  const now = Date.UTC(2026, 11, 17, 12, 0, 0);
  assert.equal(formatBriefTime(new Date(now - 20_000).toISOString(), now), "now");
  assert.equal(formatBriefTime(new Date(now - 15 * 60_000).toISOString(), now), "15m");
  assert.equal(formatBriefTime(new Date(now - 3 * 3600_000).toISOString(), now), "3h");
  assert.equal(formatBriefTime(new Date(now - 2 * 86400_000).toISOString(), now), "2d");
});

test("escBriefHtml escapes markup safely and signature detects changes", () => {
  assert.equal(escBriefHtml(`<a href="x">&`), "&lt;a href=&quot;x&quot;&gt;&amp;");
  const s1 = buildBriefSignature({ unread_count: 1, counts: { decisions: 1 }, decisions: [{ id: "pr:1" }] });
  const s2 = buildBriefSignature({ unread_count: 0, counts: { decisions: 0 }, decisions: [] });
  assert.notEqual(s1, s2);
});
