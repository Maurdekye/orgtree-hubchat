// A contact's hub chips (@ticket:orgtree/hubchat-collapse-a-contact-s-hub-chips-when-it-i; user 2026-12-19
// m093c9b4426d8): up to two known hubs show as chips; three or more show the first and a "+N" for the rest.
//   node --test tools/hubchips.test.ts
import test from "node:test";
import assert from "node:assert/strict";
import { hubChips } from "../src/lib/hubchips.ts";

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
