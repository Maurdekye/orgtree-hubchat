// Bubbles show a small version of a large picture (src/lib/smallPicture.ts); everything else keeps the original.
import test from "node:test";
import assert from "node:assert/strict";
import { act, h as createElement, createRoot, document, done, src, window } from "./dom-harness.mjs";
const { mayMove, smallSize } = src("lib/smallPicture.ts");
const { usePreview, previewBlob } = src("lib/images.ts");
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

test("the bubble shows the small one, the viewer and the sketch the original; one decode at a time", async () => {
  let open = 0, most = 0, fetched = 0;
  const made = new Map(), revoked = [], order = [];
  globalThis.createImageBitmap = async (b) => { order.push((await b.text()).slice(9)); most = Math.max(most, ++open); await new Promise((r) => setTimeout(r, 2)); return { width: 3840, height: 2160, close: () => { open--; } }; };
  URL.createObjectURL = (b) => { const u = "blob:" + made.size; made.set(u, b); return u; };
  URL.revokeObjectURL = (u) => revoked.push(u);
  const P = window.HTMLCanvasElement.prototype;
  P.getContext = () => ({ drawImage() {} });
  P.toBlob = function (f) { f(new Blob([`small ${this.width}x${this.height}`])); };
  api.attachmentPreview = async (id) => { fetched++; return new TextEncoder().encode("original " + id).buffer; };
  const pic = (i) => [{ id: "m" + i, peer: "p", attachments: [] }, { local_id: "a", name: "x.png", bytes: 9, state: "done" }];
  const shown = {};
  const Pic = ({ i, small }) => { const [m, a] = pic(i); shown[(small ? "s" : "o") + i] = usePreview(m, a, small).url; return null; };
  const root = createRoot(document.getElementById("root"));
  const n = [...Array(12).keys()];
  await act(async () => { root.render([...n.map((i) => createElement(Pic, { key: i, i, small: true })), createElement(Pic, { key: "v", i: 11 })]); });
  await act(async () => { await new Promise((r) => setTimeout(r, 200)); });
  const text = (u) => made.get(u).text();
  for (const i of n) { assert.equal(await text(shown["s" + i]), "small 720x405"); assert.ok(!revoked.includes(shown["s" + i])); }
  assert.equal(await text(shown.o11), "original m11");
  assert.equal(most, 1);
  assert.equal(order[1], "m11", "the newest message's picture does not wait for the older ones");
  assert.equal(open, 0);
  assert.equal(fetched, 12, "the viewer uses the bytes the bubble fetched");
  assert.equal(revoked.length, 4, "only the latest 8 originals are kept");
  assert.equal(await (await previewBlob(...pic(0))).text(), "original m0");
  await act(async () => root.unmount());
});
