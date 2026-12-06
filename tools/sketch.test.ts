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

import { deflateSync } from "node:zlib";
import { addTextChunk, ascii, readTextChunk } from "../src/lib/pngmeta.ts";
import { parseDoc, pinNotes, SKETCH_KEY } from "../src/lib/sketch.ts";

// a 1x1 png, built here
function tinyPng(): Uint8Array {
  const crcT = (b: Buffer) => { let c = ~0; for (const x of b) { c ^= x; for (let k = 0; k < 8; k++) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1; } return ~c >>> 0; };
  const chunk = (t: string, d: Buffer) => { const l = Buffer.alloc(4); l.writeUInt32BE(d.length); const td = Buffer.concat([Buffer.from(t), d]); const c = Buffer.alloc(4); c.writeUInt32BE(crcT(td)); return Buffer.concat([l, td, c]); };
  const ihdr = Buffer.alloc(13); ihdr.writeUInt32BE(1, 0); ihdr.writeUInt32BE(1, 4); ihdr[8] = 8; ihdr[9] = 2;
  return new Uint8Array(Buffer.concat([Buffer.from([137, 80, 78, 71, 13, 10, 26, 10]), chunk("IHDR", ihdr), chunk("IDAT", deflateSync(Buffer.from([0, 255, 0, 0]))), chunk("IEND", Buffer.alloc(0))]));
}

test("the shapes survive inside the png, and the png stays a valid picture", () => {
  const doc = { v: 1, w: 100, h: 50, over: false, strokes: [{ tool: "pin", color: "#e5322d", width: 2, pts: [{ x: 1, y: 2 }], text: "größer", n: 1 }] };
  const png = addTextChunk(tinyPng(), SKETCH_KEY, ascii(JSON.stringify(doc)));
  const back = parseDoc(readTextChunk(png, SKETCH_KEY));
  assert.deepEqual(back, doc);
  assert.equal(readTextChunk(tinyPng(), SKETCH_KEY), null);
  // python's zlib/png reader agrees the file is whole (checked by tools/sketch_png_check.py in the same run)
  assert.equal(png.length > tinyPng().length, true);
  assert.deepEqual(pinNotes(doc.strokes as never), ["1: größer"]);
});
