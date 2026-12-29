// The notifications' pictures on Windows, Linux and Web (docs/notification-pictures.md): which chats get one drawn
// ahead, and what the service worker finds for a push.
import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import vm from "node:vm";
import { done, src } from "./dom-harness.mjs";

const { noticeAvatars, noticeAvatarKeeper, plainThreads } = src("lib/noticeAvatars.ts");
test.after(() => done());

test("contacts, feeds and threads with their own picture; a thread without one has its contact's", () => {
  const pic = (n) => ({ revision: "r" + n, sha256: "h" + n });
  const byAddr = new Map([["pat.4d5e6f", { address: "pat.4d5e6f", kind: "person", org_name: "Pat", picture: pic(1) }], ["acme.111111", { address: "acme.111111", kind: "org", org_name: "Acme", picture: { revision: "r2", sha256: null } }],
    ["zoe.222222", { address: "zoe.222222", kind: "agent/x", org_name: "Zoe" }]]);
  const rows = noticeAvatars({ chats: [{ peer: "acme.111111/plain" }, { peer: "acme.111111" }], byAddr,
    feeds: [{ key: "#h/build", slug: "build", name: null, picture: pic(3) }], threads: [{ contact: "acme.111111", thread: "release", picture: pic(4) }, { contact: "acme.111111", thread: "plain", picture: null }] });
  assert.deepEqual(rows.map((r) => [r.peer, r.name, r.kind, r.picture]), [["acme.111111", "Acme", "org", null],
    ["#h/build", "#build", "feed", "r3"], ["acme.111111/release", "release", "thread", "r4"], ["pat.4d5e6f", "Pat", "person", "r1"], ["zoe.222222", "Zoe", "agent", null]]);
  assert.deepEqual(rows.map((r) => !!r.later), [false, false, false, true, true], "people without a chat come last, slowly");
});

/** A keeper over `disk`, with what it drew. `away`: pictures that can't be loaded. */
function keeperOn(disk, away = new Set()) {
  const drew = [], store = { kept: async () => ({ ...disk }), keep: async (_o, peer, _png, from) => { disk[peer] = from; }, drop: async (_o, peer) => { delete disk[peer]; } };
  const k = noticeAvatarKeeper(store, async () => {}, async (a) => { drew.push(a.peer); return away.has(a.peer) ? { png: a.kind === "thread" ? null : "initials", whole: false } : { png: "png", whole: true }; });
  return { drew, k, run: async (rows, { look = "dark", hubs = "h1", plain = [] } = {}) => { drew.length = 0; k.want({ owner: "me.123456", look, hubs, rows, plain }); await new Promise((r) => setTimeout(r, 20)); return [...drew]; } };
}
const row = (peer, picture = null, name = peer, kind = "person") => ({ peer, name, kind, picture });

test("a start draws only what is new; a name, picture or theme that changed is drawn again", async () => {
  const disk = {};
  assert.deepEqual(await keeperOn(disk).run([row("a"), row("b", "r1")]), ["a", "b"]);
  const again = keeperOn(disk);
  assert.deepEqual(await again.run([row("a"), row("b", "r1"), row("c")]), ["c"]);
  assert.deepEqual(await again.run([row("a", null, "Ann"), row("b", "r2"), row("c")]), ["a", "b"]);
  assert.deepEqual(await again.run([row("c")], { look: "light" }), ["c"]);
  again.k.forget(); for (const p in disk) delete disk[p];
  assert.deepEqual(await again.run([row("c")], { look: "light" }), ["c"], "signed out and in again");
});

test("a picture that can't be loaded is tried again with other hubs and after a start, and only once more when it came", async () => {
  const disk = {}, away = new Set(["b"]), k = keeperOn(disk, away), rows = [row("b", "r1")];
  assert.deepEqual(await k.run(rows), ["b"]);
  assert.deepEqual(await k.run(rows), []);
  assert.deepEqual(await k.run(rows, { hubs: "h2" }), ["b"]);
  assert.deepEqual(await keeperOn(disk, away).run(rows, { hubs: "h2" }), ["b"]);
  away.clear();
  assert.deepEqual(await k.run(rows, { hubs: "h3" }), ["b"]);
  assert.deepEqual(await k.run(rows, { hubs: "h4" }), []);
});

test("a thread's picture that was removed goes, so its notifications show its contact's", async () => {
  const disk = {}, t = { contact: "acme.111111", thread: "release", picture: { revision: "r4", sha256: "h4" } };
  await keeperOn(disk).run(noticeAvatars({ chats: [], byAddr: new Map(), feeds: [], threads: [t] }));
  assert.deepEqual(Object.keys(disk), ["acme.111111/release"]);
  const without = { threads: [{ ...t, picture: { revision: "r5", sha256: null } }] };
  await keeperOn(disk).run([], { plain: plainThreads(without) });
  assert.deepEqual(disk, {});
});

test("signing out while one is drawn keeps nothing after it", async () => {
  const kept = [], store = { kept: async () => ({}), keep: async (_o, peer) => { kept.push(peer); }, drop: async () => {} };
  const k = noticeAvatarKeeper(store, async () => {}, async (a) => { if (a.peer === "b") k.forget(); return { png: "png", whole: true }; });
  k.want({ owner: "me.123456", look: "dark", hubs: "", rows: [row("a"), row("b"), row("c")], plain: [] });
  await new Promise((r) => setTimeout(r, 20));
  assert.deepEqual(kept, ["a"]);
});

const SCOPE = "https://chat.example/app/";
const source = readFileSync(new URL("../web/sw.template.js", import.meta.url), "utf8").replace("__VERSION__", "1").replace("__BUILD__", "t").replace("__FILES__", "[]");
/** The icon of a push that opens `navigate`, with these pictures kept. */
async function icon(kept, navigate) {
  const on = {}; let shown;
  const caches = { open: async () => ({ match: async (url) => { const k = Object.keys(kept).find((p) => url === SCOPE + "notice-avatar/" + encodeURIComponent(p)); return k && { text: async () => kept[k] }; } }) };
  const self = { addEventListener: (n, f) => { on[n] = f; }, registration: { scope: SCOPE, showNotification: async (_t, o) => { shown = o; } }, navigator: {} };
  vm.runInNewContext(source, { self, URL, caches, decodeURIComponent, encodeURIComponent });
  let wait; on.push({ data: { json: () => ({ web_push: 8030, notification: { title: "Pat", body: "Hi", navigate: SCOPE + navigate, tag: "x" } }) }, waitUntil: (p) => { wait = p; } });
  await wait;
  return shown.icon;
}

test("a push shows the chat's picture: a thread's own, else its contact's, a feed's, else the app's", async () => {
  const P = (n) => "data:image/png;base64," + n, kept = { "pat.4d5e6f": P("pat"), "acme.111111": P("acme"), "acme.111111/release": P("release"), "#96f6/build": P("build"), "bad.333333": "<svg>" };
  assert.equal(await icon(kept, "#/chat/pat.4d5e6f"), P("pat"));
  assert.equal(await icon(kept, "#/chat/acme.111111/release"), P("release"));
  assert.equal(await icon(kept, "#/chat/acme.111111/plain"), P("acme"));
  assert.equal(await icon(kept, "#/feed/96f6/build"), P("build"));
  for (const none of ["#/chat/new.444444", "#/chat/bad.333333", "", "#/chat/%"]) assert.equal(await icon(kept, none), SCOPE + "icons/icon-192.png", none);
});
