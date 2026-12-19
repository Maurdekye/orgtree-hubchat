// A contact's hub chips (@ticket:orgtree/hubchat-collapse-a-contact-s-hub-chips-when-it-i; user 2026-12-19
// m093c9b4426d8): up to two known hubs show as chips; three or more show the first and a "+N" for the rest.
//   node --test tools/hubchips.test.ts
import test from "node:test";
import assert from "node:assert/strict";
import * as hc from "../src/lib/hubchips.ts";

const { hubChips } = hc;
const hub = (url: string, name: string, state = "connected") => ({ url, name, state }) as never;
const HUBS = [hub("https://a", "alpha"), hub("https://b", "beta", "offline"), hub("https://c", "gamma"), hub("https://d", "delta")];

test("one or two known hubs: every chip, nothing folded", () => {
  assert.deepEqual(hubChips(["https://a"], HUBS), { shown: [{ url: "https://a", name: "alpha", connected: true }], more: [] });
  const two = hubChips(["https://b", "https://a"], HUBS);
  assert.deepEqual(two.shown.map((h) => h.name), ["beta", "alpha"], "in the contact's order, as today");
  assert.equal(two.shown[0].connected, false, "a hub not connected is marked");
  assert.deepEqual(two.more, []);
});

test("three or more known hubs: the first chip, the rest behind +N", () => {
  const four = hubChips(["https://a", "https://b", "https://c", "https://d"], HUBS);
  assert.deepEqual(four.shown.map((h) => h.name), ["alpha"]);
  assert.deepEqual(four.more.map((h) => h.name), ["beta", "gamma", "delta"], "N = 3, in order");
  assert.equal(four.more[0].connected, false);
});

test("a hub the app doesn't know is skipped and not counted", () => {
  const r = hubChips(["https://x", "https://a", "https://y", "https://c"], HUBS);
  assert.deepEqual(r.shown.map((h) => h.name), ["alpha", "gamma"], "two known hubs: both chips, no +N");
  assert.deepEqual(r.more, []);
  assert.deepEqual(hubChips(["https://x"], HUBS), { shown: [], more: [] });
});

test("count mode folds every known hub behind +N (N = total hubs) and none hides all chips", () => {
  const fn = hubChips as unknown as (u: readonly string[], h: typeof HUBS, m?: string) => { shown: { name: string; connected: boolean }[]; more: { name: string; connected: boolean }[] };
  const fourCount = fn(["https://a", "https://b", "https://c", "https://d"], HUBS, "count");
  assert.deepEqual(fourCount.shown, [], "count mode shows no named hub chip");
  assert.deepEqual(fourCount.more.map((h) => h.name), ["alpha", "beta", "gamma", "delta"], "all 4 known hubs sit behind +4 in order");
  assert.equal(fourCount.more[1].connected, false, "disconnected hub stays marked");
  const oneCount = fn(["https://a"], HUBS, "count");
  assert.deepEqual(oneCount.shown, []);
  assert.deepEqual(oneCount.more.map((h) => h.name), ["alpha"], "1 known hub folds behind +1");
  assert.deepEqual(fn(["https://a", "https://b", "https://c", "https://d"], HUBS, "none"), { shown: [], more: [] }, "none mode hides all chips");
  assert.deepEqual(fn(["https://x"], HUBS, "count"), { shown: [], more: [] }, "unknown hubs stay uncounted");
});

test("hubChipsFit picks normal, count (+N), or none from leftover space after the display name", () => {
  const fit = (hc as Record<string, unknown>).hubChipsFit as ((o: { room: number; count: number; normalMin: number; countMin: number }) => string) | undefined;
  assert.equal(typeof fit, "function", "hubChipsFit must be exported from src/lib/hubchips.ts");
  assert.equal(fit!({ room: 110, count: 4, normalMin: 103, countMin: 31 }), "normal");
  assert.equal(fit!({ room: 103, count: 4, normalMin: 103, countMin: 31 }), "normal");
  assert.equal(fit!({ room: 102, count: 4, normalMin: 103, countMin: 31 }), "count", "too small for first chip + +3 collapses to +4");
  assert.equal(fit!({ room: 31, count: 4, normalMin: 103, countMin: 31 }), "count");
  assert.equal(fit!({ room: 30, count: 4, normalMin: 103, countMin: 31 }), "none", "when even +4 doesn't fit, hide chips completely");
  assert.equal(fit!({ room: -10, count: 4, normalMin: 103, countMin: 31 }), "none");
  assert.equal(fit!({ room: 50, count: 1, normalMin: 68, countMin: 31 }), "count", "1 hub collapses to +1 when chip min doesn't fit");
  assert.equal(fit!({ room: 20, count: 1, normalMin: 68, countMin: 31 }), "none");
  assert.equal(fit!({ room: 200, count: 0, normalMin: 0, countMin: 0 }), "none", "zero known hubs always hides");
});
