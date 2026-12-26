// Bubbles show a small version of a large picture (src/lib/smallPicture.ts); everything else keeps the original.
import test from "node:test";
import assert from "node:assert/strict";
import { act, h as createElement, createRoot, document, done, src, window } from "./dom-harness.mjs";
const { keepsDecoded, mayMove, readsBack, smallPicture, smallSize } = src("lib/smallPicture.ts");
const { drawnAlready, useBubble, usePreview, previewBlob } = src("lib/images.ts");
const { api } = src("api.ts");
test.after(() => done());

test("the size covers the bubble on the screen, and a small picture stays as it is", () => {
  assert.deepEqual(smallSize(3840, 2160, 1), { w: 720, h: 405 });
  assert.deepEqual(smallSize(3840, 2160, 2.6), { w: 1080, h: 608 });
  assert.deepEqual(smallSize(3000, 4000, 1), { w: 480, h: 640 });
  assert.equal(smallSize(720, 405, 1), null);
  assert.equal(smallSize(1280, 700, 1), null);   // under a megapixel
  assert.equal(smallSize(1500, 1300, 4), null);  // would save nothing
});

test("a very wide or tall picture keeps its shape", () => {
  for (const [w, h] of [[20000, 200], [200, 20000], [1300, 9000]]) {
    const s = smallSize(w, h, 1);
    assert.ok(Math.min(s.w, s.h) >= 64);
    assert.ok(Math.abs(s.w / s.h / (w / h) - 1) < 0.01, `${w}x${h} -> ${s.w}x${s.h}`);
  }
});

const bytes = (...p) => Uint8Array.from(p.flatMap((x) => (typeof x === "string" ? [...x].map((c) => c.charCodeAt(0)) : x)));
const chunk = (name, data = []) => [[0, 0, 0, data.length], name, data, [0, 0, 0, 0]];
const PNG = [[137], "PNG", [13, 10, 26, 10]];
test("animations are recognized", () => {
  assert.equal(mayMove(bytes("GIF89a", [0, 0])), true);
  assert.equal(mayMove(bytes("RIFF", [0, 0, 0, 0], "WEBPVP8X", [10, 0, 0, 0, 2])), true);
  assert.equal(mayMove(bytes("RIFF", [0, 0, 0, 0], "WEBPVP8X", [10, 0, 0, 0, 16])), false);
  assert.equal(mayMove(bytes("RIFF", [0, 0, 0, 0], "WEBPVP8L", [2, 2, 2, 2, 2])), false);
  assert.equal(mayMove(bytes(...PNG, ...chunk("IHDR", [1, 2, 3]), ...chunk("acTL", [1]), ...chunk("IDAT"))), true);
  assert.equal(mayMove(bytes(...PNG, ...chunk("IHDR", [1, 2, 3]), ...chunk("IDAT"), ...chunk("acTL"))), false);
  assert.equal(mayMove(bytes([255, 216, 255], "Exif")), false);
  assert.equal(mayMove(new Uint8Array(0)), false);
});

test("only where the web view keeps pictures decoded", () => {
  assert.equal(keepsDecoded("Mozilla/5.0 (X11; Linux aarch64) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.0 Safari/605.1.15"), true);
  assert.equal(keepsDecoded("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/143.0.0.0 Safari/537.36 Edg/143.0.0.0"), false);
  assert.equal(keepsDecoded("Mozilla/5.0 (X11; Linux x86_64; rv:140.0) Gecko/20100101 Firefox/140.0"), false);
});

const P = window.HTMLCanvasElement.prototype;
const made = new Map(), revoked = [], order = [], types = [];
let open = 0, most = 0, fetched = 0, honest = true;
globalThis.createImageBitmap = async (b) => { order.push((await b.text()).slice(9)); most = Math.max(most, ++open); await new Promise((r) => setTimeout(r, 2)); return { width: 3840, height: 2160, close: () => { open--; } }; };
URL.createObjectURL = (b) => { const u = "blob:" + made.size; made.set(u, b); return u; };
URL.revokeObjectURL = (u) => revoked.push(u);
globalThis.Image = class { naturalWidth = 3840; naturalHeight = 2160; set src(_) { setTimeout(() => this.onload()); } };
P.getContext = function () {
  const row = [];
  return { drawImage() {}, set fillStyle(v) { row.push(/\d+,\d+,\d+/.exec(v)[0].split(",").map(Number)); }, fillRect() {},
    getImageData: () => ({ data: Uint8ClampedArray.from({ length: 1024 }, (_, i) => (honest ? [...row[(i >> 2) % 16], 255][i % 4] : 255)) }) };
};
P.toBlob = function (f, type) { types.push(type); f(new Blob([`small ${this.width}x${this.height}`])); };
api.attachmentPreview = async (id) => { fetched++; return new TextEncoder().encode("original " + id).buffer; };
const pic = (i) => [{ id: "m" + i, peer: "p", attachments: [] }, { local_id: "a", name: "x.png", bytes: 9, state: "done" }];
const shown = {};
const Pic = ({ i, near }) => { shown[i] = useBubble(...pic(i), near); return null; };
const Whole = ({ i }) => { shown["o" + i] = usePreview(...pic(i)).url; return null; };
const settle = () => act(async () => { await new Promise((r) => setTimeout(r, 200)); });
const text = (u) => made.get(u).text();

test("a bubble near the screen shows the small one, the viewer and the sketch the original; one decode at a time", async () => {
  const root = createRoot(document.getElementById("root"));
  const n = [...Array(12).keys()];
  const draw = (near) => act(async () => { root.render([...n.map((i) => createElement(Pic, { key: i, i, near: near(i) })), createElement(Whole, { key: "v", i: 11 })]); });
  await draw((i) => i > 5); await settle();
  for (const i of n) assert.deepEqual(shown[i].size, { w: 3840, h: 2160 });
  for (const i of n.slice(6)) { assert.equal(await text(shown[i].url), "small 720x405"); assert.ok(!revoked.includes(shown[i].url)); }
  for (const i of n.slice(0, 6)) assert.equal(shown[i].url, null, "away from the screen it only has its size");
  assert.equal(order.length, 6);
  assert.equal(order[1], "m11", "the newest message's picture does not wait for the older ones");
  assert.equal(await text(shown.o11), "original m11");
  assert.equal(most, 1);
  assert.equal(open, 0);
  assert.equal(fetched, 12, "the viewer uses the bytes the bubble fetched");
  assert.equal(drawnAlready(...pic(3)), null);
  assert.equal(drawnAlready(...pic(8)), shown[8].url + " 0.1875x", "the viewer shows the small one at the original's size");
  await draw(() => true); await settle();
  assert.equal(await text(shown[3].url), "small 720x405");
  const had = shown[3].url;
  await draw((i) => i !== 3); await settle();
  assert.equal(shown[3].url, had, "once drawn it stays");
  assert.equal(await (await previewBlob(...pic(0))).text(), "original m0");
  await act(async () => root.unmount());
});

test("see-through parts stay whatever the name says: a photo is told by its bytes", async () => {
  types.length = 0;
  await smallPicture(new Blob([bytes(...PNG)], { type: "image/jpeg" }), { w: 9, h: 9 });
  await smallPicture(new Blob([bytes([255, 216, 255])], { type: "image/png" }), { w: 9, h: 9 });
  assert.deepEqual(types, ["image/png", "image/jpeg"]);
});

test("a browser that answers a drawn picture with white or noise is found out", () => {
  honest = true;
  assert.equal(readsBack(), true);
  honest = false;
  assert.equal(readsBack(), false);
  honest = true;
});
