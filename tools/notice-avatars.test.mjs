// The notifications' pictures on Windows, Linux and Web (docs/notification-pictures.md): which chats get one drawn
// ahead, and what the service worker finds for a push.
import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import vm from "node:vm";
import { done, src } from "./dom-harness.mjs";

const { noticeAvatars } = src("lib/noticeAvatars.ts");
test.after(() => done());

test("contacts, feeds and threads with their own picture; a thread without one has its contact's", () => {
  const pic = (n) => ({ revision: "r" + n, sha256: "h" + n });
  const byAddr = new Map([["pat.4d5e6f", { address: "pat.4d5e6f", kind: "person", org_name: "Pat", picture: pic(1) }], ["acme.111111", { address: "acme.111111", kind: "org", org_name: "Acme", picture: { revision: "r2", sha256: null } }],
    ["zoe.222222", { address: "zoe.222222", kind: "agent/x", org_name: "Zoe" }]]);
  const rows = noticeAvatars({ chats: [{ peer: "acme.111111/plain" }, { peer: "acme.111111" }], byAddr,
    feeds: [{ key: "#h/build", slug: "build", name: null, picture: pic(3) }], threads: [{ contact: "acme.111111", thread: "release", picture: pic(4) }, { contact: "acme.111111", thread: "plain", picture: null }] });
  assert.deepEqual(rows.map((r) => [r.peer, r.name, r.kind, r.picture]), [["acme.111111", "Acme", "org", null], ["pat.4d5e6f", "Pat", "person", "r1"], ["zoe.222222", "Zoe", "agent", null],
    ["#h/build", "#build", "feed", "r3"], ["acme.111111/release", "release", "thread", "r4"]]);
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
