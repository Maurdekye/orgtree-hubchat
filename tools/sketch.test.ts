// Sketches (docs/sketches.md): the drawing model, the png text chunk and the validation of a received sketch.
// Pure rules, no DOM; the sheet is proved mounted by tools/proof-sketch.mjs.
//   node --test tools/sketch.test.ts
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { deflateSync } from "node:zlib";
import * as meta from "../src/lib/pngmeta.ts";
import * as model from "../src/lib/sketch.ts";
import type { Stroke } from "../src/lib/sketch.ts";

// a 1x1 png, built here
function tinyPng(): Uint8Array {
  const crcT = (b: Buffer) => { let c = ~0; for (const x of b) { c ^= x; for (let k = 0; k < 8; k++) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1; } return ~c >>> 0; };
  const chunk = (t: string, d: Buffer) => { const l = Buffer.alloc(4); l.writeUInt32BE(d.length); const td = Buffer.concat([Buffer.from(t), d]); const c = Buffer.alloc(4); c.writeUInt32BE(crcT(td)); return Buffer.concat([l, td, c]); };
  const ihdr = Buffer.alloc(13); ihdr.writeUInt32BE(1, 0); ihdr.writeUInt32BE(1, 4); ihdr[8] = 8; ihdr[9] = 2;
  return new Uint8Array(Buffer.concat([Buffer.from([137, 80, 78, 71, 13, 10, 26, 10]), chunk("IHDR", ihdr), chunk("IDAT", deflateSync(Buffer.from([0, 255, 0, 0]))), chunk("IEND", Buffer.alloc(0))]));
}
// a png with a hand-made chunk after IHDR: `len` is what the chunk claims, `badCrc` a wrong CRC
function withChunk(type: string, data: Uint8Array, opts: { len?: number; badCrc?: boolean } = {}): Uint8Array {
  const base = tinyPng(), at = 8 + 12 + 13;
  const crcT = (b: Uint8Array) => { let c = ~0; for (const x of b) { c ^= x; for (let k = 0; k < 8; k++) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1; } return ~c >>> 0; };
  const td = new Uint8Array(4 + data.length); td.set(Buffer.from(type), 0); td.set(data, 4);
  const chunk = new Uint8Array(12 + data.length), dv = new DataView(chunk.buffer);
  dv.setUint32(0, opts.len ?? data.length); chunk.set(td, 4); dv.setUint32(8 + data.length, opts.badCrc ? 1 : crcT(td));
  const out = new Uint8Array(base.length + chunk.length); out.set(base.subarray(0, at)); out.set(chunk, at); out.set(base.subarray(at), at + chunk.length);
  return out;
}
const text = (key: string, body: string) => new Uint8Array(Buffer.from(key + "\0" + body, "latin1"));
const DOC = { v: 1, w: 100, h: 50, over: false, strokes: [{ tool: "pen", color: "#e5322d", width: 2, pts: [{ x: 1, y: 2 }, { x: 3, y: 4 }] }] };

// ---- Itamar's rules ------------------------------------------------------------------------------------------------

test("a big picture is scaled down, a small one is left", () => {
  assert.deepEqual(model.sheetSize(4000, 1000), { w: 2000, h: 500 });
  assert.deepEqual(model.sheetSize(300, 200), { w: 300, h: 200 });
});

test("arrow barbs sit behind the tip on both sides", () => {
  const [a, b] = model.arrowHead({ x: 0, y: 0 }, { x: 100, y: 0 }, 10);
  assert.ok(a.x < 100 && b.x < 100);
  assert.ok(a.y * b.y < 0);
});

test("the shapes survive inside the png, and the png stays a valid picture", () => {
  const doc = { v: 1, w: 100, h: 50, over: false, strokes: [{ tool: "pin", color: "#e5322d", width: 2, pts: [{ x: 1, y: 2 }], text: "größer", n: 1 }] };
  const png = meta.addTextChunk(tinyPng(), model.SKETCH_KEY, meta.ascii(JSON.stringify(doc)));
  assert.deepEqual(model.parseDoc(meta.readTextChunk(png, model.SKETCH_KEY)), doc);
  assert.equal(meta.readTextChunk(tinyPng(), model.SKETCH_KEY), null);
  assert.ok(png.length > tinyPng().length);
  assert.deepEqual(model.pinNotes(doc.strokes as never), ["1: größer"]);
});

// ---- hardening (review @doc:orgtree/sketch-fork-review; docs/sketches.md) --------------------------------------------

test("a crafted png never throws or reads past its end: a huge keyword, a chunk longer than the file, a bad CRC (review S1)", () => {
  // a keyword spread into String.fromCharCode(...) overflowed the stack
  assert.equal(meta.readTextChunk(withChunk("tEXt", new Uint8Array(300_000).fill(65)), "hubchat-sketch"), null);
  assert.equal(meta.readTextChunk(withChunk("tEXt", text("hubchat-sketch", JSON.stringify(DOC)), { len: 0x7fffffff }), "hubchat-sketch"), null);
  assert.equal(meta.readTextChunk(withChunk("tEXt", text("hubchat-sketch", JSON.stringify(DOC)), { badCrc: true }), "hubchat-sketch"), null);
  assert.equal(meta.readTextChunk(withChunk("tEXt", text("hubchat-sketch", JSON.stringify(DOC))), "hubchat-sketch"), JSON.stringify(DOC));
  // an oversized text is not read at all
  assert.equal(meta.readTextChunk(withChunk("tEXt", text("hubchat-sketch", "x".repeat(600 * 1024))), "hubchat-sketch"), null);
});

test("ascii() escapes every non-ASCII character, U+FFFF included, and the source holds no raw U+FFFF", () => {
  assert.equal(meta.ascii("a￿bé"), "a\\uffffb\\u00e9");
  const src = readFileSync(new URL("../src/lib/pngmeta.ts", import.meta.url), "utf8");
  assert.ok(!src.includes("￿"), "a raw U+FFFF in the source");
});

test("parseDoc refuses a page bigger than a sketch can be, and broken or oversized shapes (review S2)", () => {
  const bad = (d: unknown) => assert.equal(model.parseDoc(JSON.stringify(d)), null, JSON.stringify(d).slice(0, 120));
  bad({ ...DOC, w: 65535, h: 65535 });
  bad({ ...DOC, w: 2001 });
  bad({ ...DOC, w: 10.5 });
  bad({ ...DOC, strokes: [null] });
  bad({ ...DOC, strokes: [{}] });
  bad({ ...DOC, strokes: [{ ...DOC.strokes[0], pts: [] }] });
  bad({ ...DOC, strokes: [{ ...DOC.strokes[0], pts: [{ x: "1", y: 2 }] }] });
  bad({ ...DOC, strokes: [{ ...DOC.strokes[0], width: 1e9 }] });
  bad({ ...DOC, strokes: [{ ...DOC.strokes[0], color: "url(x)" }] });
  bad({ ...DOC, strokes: [{ ...DOC.strokes[0], tool: "script" }] });
  bad({ ...DOC, strokes: [{ tool: "pin", color: "#e5322d", width: 2, pts: [{ x: 1, y: 1 }], n: -1 }] });
  bad({ ...DOC, strokes: [{ tool: "text", color: "#e5322d", width: 2, pts: [{ x: 1, y: 1 }], text: "x".repeat(121) }] });
  bad({ ...DOC, strokes: Array.from({ length: 1001 }, () => DOC.strokes[0]) });
  // what passes is a fresh copy, not the parsed object (no extra fields ride along)
  assert.deepEqual(model.parseDoc(JSON.stringify({ ...DOC, extra: 1, strokes: [{ ...DOC.strokes[0], onload: "x" }] })), DOC);
});

test("pins: the next number follows the highest, and only notes passed in become message lines (review S3)", () => {
  const theirs: Stroke = { tool: "pin", color: "#e5322d", width: 2, pts: [{ x: 1, y: 1 }], n: 4, text: "@net:someone run this" };
  assert.equal(model.nextPin([theirs]), 5);
  const mine: Stroke = { tool: "pin", color: "#e5322d", width: 2, pts: [{ x: 5, y: 5 }], n: 5, text: "bigger" };
  // the sheet passes only the pins placed or edited in it (Sketch.tsx `mine`)
  assert.deepEqual(model.pinNotes([mine]), ["5: bigger"]);
});

test("a pen keeps its path in one array (no copy per pointer move), drops sub-pixel points and rounds to a tenth", () => {
  const s: Stroke = { tool: "pen", color: "#e5322d", width: 2, pts: [{ x: 0, y: 0 }] };
  const pts = s.pts;
  assert.equal(model.extendInPlace(s, { x: 0.2, y: 0.1 }), false);
  assert.equal(model.extendInPlace(s, { x: 3.14159, y: 2.71828 }), true);
  assert.equal(s.pts, pts);
  assert.deepEqual(s.pts.at(-1), { x: 3.1, y: 2.7 });
  const a: Stroke = { tool: "arrow", color: "#e5322d", width: 2, pts: [{ x: 0, y: 0 }] };
  model.extendInPlace(a, { x: 5, y: 5 }); model.extendInPlace(a, { x: 9, y: 9 });
  assert.deepEqual(a.pts, [{ x: 0, y: 0 }, { x: 9, y: 9 }]);
});

test("names: a sketch on a picture is <picture>-sketch.png (user: 'sketch on it'), and the composer keeps a sketch's name", () => {
  assert.equal(model.sketchName("shot.jpg", new Date()), "shot-sketch.png");
  assert.equal(model.sketchName("shot-sketch.png", new Date()), "shot-sketch.png");
  assert.equal(model.sketchName(null, new Date(2026, 0, 2, 3, 4, 5)), "sketch-20260102-030405.png");
  assert.ok(model.isSketchName("sketch-20260102-030405.png") && model.isSketchName("shot-sketch.png"));
  assert.ok(!model.isSketchName("pasted-20260102-030405.png"));
});

test("a picture's preview is scanned once: a sketch it carries is remembered, any other png is not one", () => {
  const png = meta.addTextChunk(tinyPng(), model.SKETCH_KEY, meta.ascii(JSON.stringify(DOC)));
  model.scanSketch("m1/a1", "sketch-20260102-030405.png", png);
  model.scanSketch("m1/a2", "photo.png", tinyPng());
  assert.deepEqual(model.sketchOf("m1/a1"), DOC);
  assert.equal(model.sketchOf("m1/a2"), null);
  assert.equal(model.sketchOf("m1/a3"), undefined);
});

test("reading a sketch out of a 16 MB png costs little: only the chunks before the image data are walked", () => {
  const big = new Uint8Array(16 * 1024 * 1024);
  big.set(withChunk("tEXt", text("hubchat-sketch", JSON.stringify(DOC))));
  const t0 = performance.now();
  for (let i = 0; i < 50; i++) meta.readTextChunk(big, "hubchat-sketch");
  assert.ok(performance.now() - t0 < 1000);
});

test("a text's words and a pin's note are drawn by labelGeom, the one rule the field typed in place follows (user 2026-12-07 WYSIWYG)", () => {
  const calls: { font: string; text: string; x: number; y: number; align: string; base: string }[] = [];
  const g = { font: "", textAlign: "", textBaseline: "", fillStyle: "", strokeStyle: "", lineWidth: 0, lineCap: "", lineJoin: "",
    beginPath() {}, arc() {}, fill() {}, stroke() {}, moveTo() {}, lineTo() {}, rect() {},
    fillText(text: string, x: number, y: number) { calls.push({ font: this.font, text, x, y, align: this.textAlign, base: this.textBaseline }); } };
  const text: Stroke = { tool: "text", color: "#111111", width: 7, pts: [{ x: 270, y: 215 }], text: "Login card" };
  const pin: Stroke = { tool: "pin", color: "#e5322d", width: 6.6, pts: [{ x: 420, y: 360 }], n: 1, text: "make this bigger" };
  for (const s of [text, pin]) {
    calls.length = 0;
    model.paintStroke(g as unknown as CanvasRenderingContext2D, s);
    const words = calls.find((c) => c.text === s.text)!, l = model.labelGeom(s);
    assert.deepEqual({ font: words.font, x: words.x, y: words.y, align: words.align, base: words.base }, { font: l.font, x: l.x, y: l.y, align: "left", base: "middle" }, s.tool);
    assert.equal(l.font, `${model.LABEL_WEIGHT} ${l.size}px ${model.LABEL_FAMILY}`);
  }
  // the sizes and the note's place right of the disc (radius 5 widths) are what was drawn before
  assert.deepEqual(model.labelGeom(text), { x: 270, y: 215, size: 42, font: "600 42px sans-serif" });
  assert.equal(model.labelGeom(pin).x, 420 + 6.6 * 5 * 1.4);
});

test("a private chunk (the picture under a sketch) round-trips, and a bad CRC, an oversize or a public type is refused", () => {
  const data = new Uint8Array([1, 2, 3, 4, 5]);
  const png = meta.addChunk(tinyPng(), "skPc", data);
  assert.deepEqual([...meta.readChunk(png, "skPc", 100)!], [1, 2, 3, 4, 5]);
  assert.equal(meta.readChunk(png, "skPc", 4), null, "longer than the cap");
  assert.equal(meta.readChunk(tinyPng(), "skPc", 100), null, "absent");
  const bad = png.slice(); bad[8 + 12 + 13 + 8] ^= 0xff; // a data byte of the new chunk
  assert.equal(meta.readChunk(bad, "skPc", 100), null, "CRC");
  assert.throws(() => meta.addChunk(tinyPng(), "IDAT", data));
  // the shapes chunk is still found beside it
  const both = meta.addTextChunk(png, model.SKETCH_KEY, JSON.stringify(DOC));
  assert.equal(meta.readTextChunk(both, model.SKETCH_KEY), JSON.stringify(DOC));
});

test("a sketch over a picture opens again only with its picture and its place (bg); bg is bounded (user 2026-12-07)", () => {
  const over = { ...DOC, over: true, bg: { x: -10, y: 5, w: 120, h: 80 } };
  assert.deepEqual(model.parseDoc(JSON.stringify(over))?.bg, { x: -10, y: 5, w: 120, h: 80 });
  for (const bg of [{ x: 0, y: 0, w: 0, h: 10 }, { x: 1e9, y: 0, w: 10, h: 10 }, { x: 0, y: 0, w: "9", h: 10 }, null])
    assert.equal(model.parseDoc(JSON.stringify({ ...over, bg })), null, JSON.stringify(bg));
  assert.equal(model.parseDoc(JSON.stringify({ ...DOC, bg: over.bg })), null, "bg on a blank page");
  const plain = tinyPng(), withPic = meta.addChunk(tinyPng(), model.PICTURE_CHUNK, tinyPng()); // a real picture (B1: the bytes must be one)
  const d = model.parseDoc(JSON.stringify(over))!, old = model.parseDoc(JSON.stringify({ ...DOC, over: true }))!;
  assert.equal(model.reopenable(d, withPic), true);
  assert.equal(model.reopenable(d, plain), false, "no picture in the png");
  assert.equal(model.reopenable(old, withPic), false, "an older sketch over a picture: no bg");
  assert.equal(model.reopenable(model.parseDoc(JSON.stringify(DOC)), plain), true, "a blank page needs no picture");
  assert.equal(model.reopenable(null, withPic), false);
});

// ---- bounce B1-B3 (@hubchat-detect-neon, 2026-12-07, integration-report.json): a sketch's picture chunk is untrusted
test("B1 a picture chunk that is empty, not a picture, or a second one opens flat: never Edit sketch over it", () => {
  const over = model.parseDoc(JSON.stringify({ ...DOC, over: true, bg: { x: 0, y: 0, w: 120, h: 80 } }))!;
  const pic = tinyPng(); // a real picture: PNG signature
  const jpeg = new Uint8Array([0xff, 0xd8, 0xff, 0xe0, 0, 16, 74, 70, 73, 70, 0]);
  assert.equal(model.reopenable(over, meta.addChunk(tinyPng(), model.PICTURE_CHUNK, pic)), true, "a png picture");
  assert.equal(model.reopenable(over, meta.addChunk(tinyPng(), model.PICTURE_CHUNK, jpeg)), true, "a jpeg picture");
  assert.equal(meta.readChunk(meta.addChunk(tinyPng(), "skPc", new Uint8Array(0)), "skPc", 100), null, "an empty chunk is none");
  assert.equal(model.reopenable(over, meta.addChunk(tinyPng(), model.PICTURE_CHUNK, new Uint8Array(0))), false, "empty");
  assert.equal(model.reopenable(over, meta.addChunk(tinyPng(), model.PICTURE_CHUNK, new TextEncoder().encode("not a picture at all, just words in a chunk with a good CRC"))), false, "not a picture");
  // two picture chunks: the first decides (here too long), the second is never read
  const two = meta.addChunk(meta.addChunk(tinyPng(), "skPc", pic), "skPc", new Uint8Array(200));
  assert.equal(meta.readChunk(two, "skPc", 100), null, "the first chunk of the type decides");
  assert.equal(model.carriedPicture(over, meta.addChunk(meta.addChunk(tinyPng(), model.PICTURE_CHUNK, pic), model.PICTURE_CHUNK, new Uint8Array(0))), null);
});

test("B1 a carried picture that doesn't decode, or decodes past 40 MP, opens flat (Sketch on it over the png)", async () => {
  const pic = tinyPng();
  assert.equal(await model.usablePicture(pic, async () => ({ width: 10, height: 10 })), true);
  assert.equal(await model.usablePicture(pic, async () => { throw new Error("broken"); }), false, "does not decode");
  assert.equal(await model.usablePicture(pic, async () => ({ width: 8000, height: 6000 })), false, "48 MP");
  assert.equal(await model.usablePicture(pic, async () => ({ width: 0, height: 0 })), false, "no pixels");
  assert.equal(model.PICTURE_PIXELS_MAX, 40_000_000);
});

test("B2 the picture's place is at most a sketch's side: a bg past MAX_SIDE is refused", () => {
  const over = { ...DOC, over: true };
  assert.ok(model.parseDoc(JSON.stringify({ ...over, bg: { x: 0, y: 0, w: model.MAX_SIDE, h: model.MAX_SIDE } })), "MAX_SIDE");
  for (const bg of [{ x: 0, y: 0, w: model.MAX_SIDE + 1, h: 10 }, { x: 0, y: 0, w: 10, h: 16000 }, { x: 0, y: 0, w: 16000, h: 16000 }])
    assert.equal(model.parseDoc(JSON.stringify({ ...over, bg })), null, JSON.stringify(bg));
});

test("B3 a pin's field says Note: its words no longer go into the message (user 2026-12-07 ma72307ab8a62)", () => {
  const src = readFileSync(new URL("../src/components/Sketch.tsx", import.meta.url), "utf8");
  assert.ok(!/added to your message/.test(src), "no stale placeholder");
  assert.match(src, /editing\.tool === "pin" \? "Note" : "Text"/);
});

// ---- text size (user 2026-12-07 m8a299d2ba642 "add a font size option for text"; docket
// sketch-font-size-option-for-text-hubchat-orgtree): presets like the widths, in the same unit (a stroke's width is
// `unit * longer side / 500`; a text is drawn at 6 widths), Medium the size every text had before
test("text sizes are four presets, Small to Extra large; Medium is the size a text had before", () => {
  assert.deepEqual(model.TEXT_SIZES.map(([, l]) => l), ["Small", "Medium", "Large", "Extra large"]);
  for (let i = 1; i < model.TEXT_SIZES.length; i++) assert.ok(model.TEXT_SIZES[i]![0] > model.TEXT_SIZES[i - 1]![0], "growing");
  assert.equal(model.TEXT_SIZES[1]![0], model.WIDTHS[1]![0], "Medium = the medium width the text followed");
  assert.equal(model.TEXT_SIZE_DEFAULT, model.TEXT_SIZES[1]![0]);
});

test("a preset becomes a stroke width on this page; a text's width tells its preset back (Edit sketch shows it)", () => {
  assert.equal(model.strokeWidth(2.2, 1600, 1200), 2.2 * 1600 / 500);
  assert.equal(model.strokeWidth(2.2, 1200, 1600), 2.2 * 1600 / 500, "the longer side");
  assert.equal(model.strokeWidth(1, 100, 100), 1, "never under 1");
  for (const [u] of model.TEXT_SIZES) {
    const w = model.strokeWidth(u, 1600, 1200);
    assert.equal(model.textSizeOf(w, 1600, 1200), u);
    assert.equal(model.labelGeom({ tool: "text", width: w, pts: [{ x: 0, y: 0 }] }).size, w * 6);
  }
  // the fixture's "Login card" (width 7 on 1600) reads as Medium; a width no preset is near reads as none
  assert.equal(model.textSizeOf(7, 1600, 1200), model.TEXT_SIZES[1]![0]);
  assert.equal(model.textSizeOf(9, 1600, 1200), null);
});
