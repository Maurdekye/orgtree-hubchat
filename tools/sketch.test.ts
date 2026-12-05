import { test } from "node:test";
import assert from "node:assert/strict";
import { arrowHead, extend, sheetSize, sketchName, type Stroke } from "../src/lib/sketch.ts";

test("a big picture is scaled down, a small one is left", () => {
  assert.deepEqual(sheetSize(4000, 1000), { w: 2000, h: 500 });
  assert.deepEqual(sheetSize(300, 200), { w: 300, h: 200 });
});

test("a pen keeps its path, a shape its two ends", () => {
  const s: Stroke = { tool: "pen", color: "#000", width: 2, pts: [{ x: 0, y: 0 }, { x: 1, y: 1 }] };
  assert.equal(extend(s, { x: 2, y: 2 }).pts.length, 3);
  assert.deepEqual(extend({ ...s, tool: "arrow" }, { x: 2, y: 2 }).pts, [{ x: 0, y: 0 }, { x: 2, y: 2 }]);
});

test("arrow barbs sit behind the tip on both sides", () => {
  const [a, b] = arrowHead({ x: 0, y: 0 }, { x: 100, y: 0 }, 10);
  assert.ok(a.x < 100 && b.x < 100);
  assert.ok(a.y * b.y < 0);
});

test("names", () => {
  assert.equal(sketchName("shot-drawn.jpg", new Date()), "shot-drawn.png");
  assert.equal(sketchName(null, new Date(2026, 0, 2, 3, 4, 5)), "sketch-20260102-030405.png");
});
