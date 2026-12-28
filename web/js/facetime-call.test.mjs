import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { computeLumaGrid8x8FromRgba, isFaceTimeVideoActive } from "./facetime-call.js";

const WEB_DIR = join(dirname(fileURLToPath(import.meta.url)), "..");

test("computeLumaGrid8x8FromRgba separates bright and dark quadrants accurately", () => {
  const w = 16, h = 16, rgba = new Uint8ClampedArray(w * h * 4);
  for (let y = 0; y < h; y++) {
    for (let x = 0; x < w; x++) {
      const i = (y * w + x) * 4, v = y < 8 ? 255 : 0;
      rgba[i] = v; rgba[i + 1] = v; rgba[i + 2] = v; rgba[i + 3] = 255;
    }
  }
  const grid = computeLumaGrid8x8FromRgba(rgba, w, h);
  assert.equal(grid.length, 64);
  assert.ok(grid[0] > 0.99 && grid[63] < 0.01);
  assert.equal(isFaceTimeVideoActive(), false);
});

test("FaceTime video and snapshot controls are wired in web shell", () => {
  const html = readFileSync(join(WEB_DIR, "index.html"), "utf8");
  for (const id of ["faceTimePreviewWrap", "faceTimeVideo", "btnVoiceCamera", "btnVoiceSnapshot"]) {
    assert.ok(html.includes(`id="${id}"`), `Missing #${id} in web/index.html`);
  }
  assert.ok(html.includes('src="./js/facetime-call.js"'));
});
