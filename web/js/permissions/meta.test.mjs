import test from "node:test";
import assert from "node:assert/strict";
import { buildPendingSignature, escapePermHtml, formatAgentLabel, formatPendingBadge, validateRuleDraft } from "./meta.js";

test("escapePermHtml escapes HTML metacharacters", () => {
  assert.equal(escapePermHtml(`<script>"a"&'b'</script>`), "&lt;script&gt;&quot;a&quot;&amp;&#39;b&#39;&lt;/script&gt;");
});

test("formatAgentLabel prefers explicit agent_name then roster lookup", () => {
  assert.equal(formatAgentLabel({ agent_id: "a1", agent_name: "Alpha" }, []), "Alpha");
  assert.equal(formatAgentLabel({ agent_id: "a2" }, [{ id: "a2", name: "Beta" }]), "Beta");
  assert.equal(formatAgentLabel({ agent_id: "a3" }, []), "a3");
  assert.equal(formatAgentLabel({}, []), "Agent");
});

test("buildPendingSignature detects changes and handles empty lists", () => {
  const a = buildPendingSignature([{ id: "p1", agent_id: "a1", agent_name: "Alpha", reason: "Run" }]);
  const b = buildPendingSignature([{ id: "p1", agent_id: "a1", agent_name: "Alpha", reason: "Run now" }]);
  assert.notEqual(a, b);
  assert.equal(buildPendingSignature([]), "");
});

test("formatPendingBadge formats counts cleanly", () => {
  assert.equal(formatPendingBadge(0), "");
  assert.equal(formatPendingBadge(3), "3");
  assert.equal(formatPendingBadge(120), "99+");
});

test("validateRuleDraft enforces scope, non-empty target, and absolute paths", () => {
  assert.equal(validateRuleDraft({ scope: "bogus", target: "x" }).ok, false);
  assert.equal(validateRuleDraft({ scope: "tool", target: "   " }).ok, false);
  assert.equal(validateRuleDraft({ scope: "path", target: "relative/dir" }).ok, false);
  assert.deepEqual(validateRuleDraft({ scope: "network", target: " crates.io " }), { ok: true, scope: "network", target: "crates.io" });
});
