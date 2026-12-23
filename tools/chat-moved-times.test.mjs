// A message's time can move earlier while a chat syncs (it arrives with this device's clock, then gets its hub's time:
// store.rs, created_at=MIN(…)). The open chat's re-read must then neither show a message twice (seen on 2026-12-23: two
// hubs, right after signing in) nor leave one out. The app's own useMessages in jsdom, on a stand-in for the core's query.
import test from "node:test";
import assert from "node:assert/strict";
import { act, createRoot, done, document, h, src } from "./dom-harness.mjs";

const { api } = src("api.ts");
const { useMessages } = src("lib/store.ts");
const PEER = "sam.a1b2c3";
let rows = [], held = null, hook;
const row = (id, n) => ({ id, peer: PEER, body: id, created_at: "2026-12-23T08:00:0" + n + ".000Z", outgoing: false });
const cmp = (a, b) => (a.created_at + a.id < b.created_at + b.id ? -1 : 1);
// store.rs `chat`: before (exclusive), from (inclusive, never above the row's own present time)
const read = ({ before, from, limit = 50 } = {}) => {
  const key = (m) => m.created_at + m.id;
  let v = [...rows].sort(cmp);
  if (before) v = v.filter((m) => key(m) < key(before));
  if (from) { const now = rows.find((m) => m.id === from.id); const at = now && key(now) < key(from) ? now : from; v = v.filter((m) => key(m) >= key(at)); }
  return v.slice(-limit).map((m) => ({ ...m }));
};
api.chat = async (_p, o) => { const gate = held?.(o); if (gate) await gate; return read(o); };
api.loadOlder = async () => ({ added: 0, more: [], unreachable: [] });

function Chat() { hook = useMessages(PEER); return h("div", null, hook.msgs.map((m) => h("p", { key: m.id }, m.id))); }
const shown = () => [...document.querySelectorAll("p")].map((p) => p.textContent);
const settle = () => act(async () => { await new Promise((r) => setTimeout(r, 20)); });
const defer = () => { let go; const p = new Promise((r) => { go = r; }); return { p, go }; };
let root;
async function open(first) {
  rows = first; held = null;
  root = createRoot(document.getElementById("root"));
  await act(async () => { root.render(h(Chat)); });
  await settle();
}
test.afterEach(async () => { await act(async () => { root.unmount(); }); });
test.after(done);

test("a message whose time moves while an older page lands is shown once", async () => {
  await open([row("beta", 5)]);
  const older = defer(), again = defer();
  held = (o) => (o.before ? older.p : again.p);
  let page;
  await act(async () => { page = hook.loadOlder(); hook.reload(); });
  rows = [row("alpha", 4), row("beta", 5)];
  await act(async () => { older.go(); await page; });
  assert.deepEqual(shown(), ["alpha", "beta"]);
  rows = [row("beta", 3), row("alpha", 4)];
  again.go();
  await settle();
  assert.deepEqual(shown(), ["beta", "alpha"]);
  // the next message used to leave the doubled one on the page for good
  held = null; rows = [...rows, row("next", 6)];
  await act(async () => { hook.reload(); });
  await settle();
  assert.deepEqual(shown(), ["beta", "alpha", "next"]);
});

test("a message that comes in before the first one shown is shown, though the chat's start was reached", async () => {
  await open([row("alpha", 5)]);
  await act(async () => { await hook.loadOlder(); });
  assert.equal(hook.more, false, "nothing older");
  rows = [row("beta", 4), row("alpha", 5)];
  await act(async () => { hook.reload(); });
  await settle();
  assert.deepEqual(shown(), ["beta", "alpha"]);
});

test("a message already on screen stays when its time moves before the first one's, with older ones left to load", async () => {
  await open([row("alpha", 5), row("beta", 6), row("gamma", 7)]);
  assert.equal(hook.more, true);
  rows = [row("old", 1), row("beta", 3), row("alpha", 4), row("gamma", 7)];
  await act(async () => { hook.reload(); });
  await settle();
  assert.deepEqual(shown(), ["beta", "alpha", "gamma"], "nothing on screen is lost, and nothing older comes along");
  // one deleted meanwhile does go
  rows = [row("old", 1), row("beta", 3), row("gamma", 7)];
  await act(async () => { hook.reload(); });
  await settle();
  assert.deepEqual(shown(), ["beta", "gamma"]);
});

test("in a long chat a message whose time moves before the re-read window stays", async () => {
  const long = Array.from({ length: 260 }, (_, i) => ({ ...row("m" + String(i).padStart(3, "0"), 0), created_at: `2026-12-23T08:${String(10 + Math.floor(i / 60))}:${String(i % 60).padStart(2, "0")}.000Z` }));
  await open(long);
  while (hook.more) await act(async () => { await hook.loadOlder(); });
  assert.equal(shown().length, 260);
  const asked = [];
  held = (o) => { asked.push(o); };
  await act(async () => { hook.refresh(); });
  await settle();
  assert.deepEqual(asked, [{ limit: 200 }], "an ordinary change reads the window only");
  rows = rows.map((m) => (m.id === "m100" ? { ...m, created_at: long[10].created_at } : m));
  await act(async () => { hook.refresh(); });
  await settle();
  assert.equal(shown().length, 260);
  assert.equal(shown().indexOf("m100"), 11, "where its time puts it");
  rows = rows.filter((m) => m.id !== "m200");
  await act(async () => { hook.refresh(); });
  await settle();
  assert.equal(shown().includes("m200"), false, "a deleted one goes");
});

test("while older messages are left to load, a re-read keeps to the range shown", async () => {
  await open([row("alpha", 5)]);
  rows = [row("old", 1), row("alpha", 5)];
  await act(async () => { hook.reload(); });
  await settle();
  assert.deepEqual(shown(), ["alpha"]);
});
