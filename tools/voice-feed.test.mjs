// Voice notes in a feed (user 2026-12-25 mc7e6d8474323; docs/voice-notes.md): the real FeedView in jsdom, with a recorder
// that needs no microphone and the browser mock's feeds (src/lib/mockFeeds.ts) behind `feedSend`, as the core answers it.
import test from "node:test";
import assert from "node:assert/strict";
import { act, createRoot, done, document, h, src, window } from "./dom-harness.mjs";

const { api } = src("api.ts");
const { mockApi } = src("lib/mock.ts");
const { mockFeeds, MOCK_FEEDS_HUB_ID } = src("lib/mockFeeds.ts");
const { feedKey } = src("lib/feedkey.ts");
const { feedRowView } = src("lib/feedList.ts");
const store = src("lib/store.ts");
const voice = src("lib/voice.ts");
const { PlatformCtx } = src("components/ui.tsx");
const { FeedView } = src("components/FeedView.tsx");

window.HTMLMediaElement.prototype.pause = window.HTMLMediaElement.prototype.load = function () {};
window.HTMLMediaElement.prototype.canPlayType = () => "probably";
globalThis.URL.createObjectURL = () => "blob:clip"; globalThis.URL.revokeObjectURL = () => {};
window.HTMLElement.prototype.getClientRects = function () { return this.closest("[hidden]") ? [] : [{}]; };
const NAME = "voice-note-1766484000000.webm";
let limits = [];
voice.recordVoice = (limit, started, finish) => { limits.push(limit); started(); return { stop: () => finish({ blob: new Blob(["sound"]), name: NAME, seconds: 2 }), dispose() {} }; };

const HUB = "https://office.invalid", SMALL = "https://small.invalid", ME = "alex.3be2c9";
const SHOP = feedKey(MOCK_FEEDS_HUB_ID, "shop-app"), NOTES = feedKey(MOCK_FEEDS_HUB_ID, "release-notes");
const hub = (url, name, max, more = {}) => ({ url, name, state: "connected", error: null, features: ["v2", "threads", "feeds"], version: "2.12.0", enabled: true, hub_id: name, max_attachment_bytes: max, ...more });
const hubs = [hub(HUB, "Office", 2_000_000, { hub_id: MOCK_FEEDS_HUB_ID }), hub(SMALL, "Small", 10)];
let hear = () => {}, sent = [], chatSent = [], fail = null, hold = null, m;
Object.assign(api, mockApi);
const world = () => {
  m = mockFeeds({ params: new URLSearchParams(), office: HUB, now: () => Date.now(), me: () => ME, hubs: () => hubs, emit: (e) => hear(e), wait: async () => {}, toast() {} });
  Object.assign(api, m.api, {
    state: async () => ({ me: { id: "me", address: ME, name: "Alex", about: "" }, hubs, platform: "desktop", recovery_saved: true }),
    chats: async () => [], threads: async () => [], directory: async () => [], onEvent: async (f) => { hear = f; return () => {}; }, setupStatus: async () => null,
    draft: async () => "", setDraft: async () => {}, uiState: async () => {}, picture: async () => null, localOrgtreeOrgs: async () => [], orgtreeLinks: async () => false,
    savePasted: async (name) => { if (hold) await hold; return "saved/" + name; }, send: async (x) => { chatSent.push(x); },
    feedMediaUrl: (key, id, file) => "http://hcmedia.localhost/" + file,
    feedSend: async (p) => { sent.push(p); if (fail) throw fail; return m.api.feedSend(p); },
  });
};
world();
const root = createRoot(document.getElementById("root"));
const wait = (ms = 30) => act(async () => { await new Promise((r) => setTimeout(r, ms)); });
await act(async () => { await store.startStore(); await store.refreshAll(); });
const n = () => {};
const show = async (key, platform = "desktop") => {
  await act(async () => { root.render(h(PlatformCtx.Provider, { value: platform }, h(FeedView, { key: key + platform, feedKey: key, reading: true, onLeave: n, onOpenAddr: n, onOpenFeed: n, onFeedInfo: n }))); });
  await wait(80);
};
const by = (label) => document.querySelector(`.composer [aria-label="${label}"]`);
const click = async (label) => { const b = by(label); assert.ok(b && !b.disabled, "can press " + label); await act(async () => { b.dispatchEvent(new window.MouseEvent("click", { bubbles: true, cancelable: true, detail: 0 })); }); await wait(); };
const type = (text) => act(async () => { const t = document.querySelector(".composer textarea"); Object.getOwnPropertyDescriptor(window.HTMLTextAreaElement.prototype, "value").set.call(t, text); t.dispatchEvent(new window.Event("input", { bubbles: true })); });
const record = async () => { await click("Record voice note"); await click("Stop recording"); assert.ok(by("Send voice note"), "a preview"); };
const replyTo = async (id) => { await act(async () => { document.querySelector(`#m-${id} [title="Reply"]`).click(); }); await wait(); assert.ok(document.querySelector(".replybar"), "replying"); };

test.beforeEach(async () => {
  await act(async () => { root.render(null); });
  voice.unsent.clear(); sent = []; chatSent = []; limits = []; fail = hold = null;
  world(); await act(async () => { await store.refreshAll(); });
});
test.after(async () => { await act(async () => { root.unmount(); }); done(); });

for (const platform of ["desktop", "android"]) {
  test(`${platform}: a voice note is posted to the feed and plays there`, async () => {
    await show(SHOP, platform);
    await type("Hi");
    assert.equal(document.querySelector(".voice").hidden, true, "no button beside text");
    await type("");
    assert.equal(document.querySelector(".feed-files-note"), null);
    await record();
    assert.equal(document.querySelector(".feed-files-note").textContent, "Everyone on Office can open files you post here.", "said before it is sent");
    assert.deepEqual(limits, [2_000_000], "the feed's own hub's limit");
    await click("Send voice note");
    await wait(80);
    assert.equal(chatSent.length, 0);
    assert.equal(sent.length, 1);
    const { id, ...post } = sent[0];
    assert.ok(id);
    assert.deepEqual(post, { key: SHOP, body: "", reply_to: null, attachments: [{ name: NAME, bytes: 5, source: "saved/" + NAME }] });
    assert.ok(by("Record voice note"), "ready for the next one");
    assert.equal(document.querySelector(".feed-files-note"), null);
    assert.equal(document.querySelectorAll(".timeline .voice-player").length, 1, "the compact player");
    const row = feedRowView((await api.feeds()).find((f) => f.key === SHOP), (a) => a);
    assert.deepEqual([row.sender, row.text], ["You", "Voice note"]);
  });
}

// Android's long press selects text that comes under the finger, and that ends the hold.
test("nothing is added to the message box while the button is held", async () => {
  await show(SHOP, "android");
  const root = document.querySelector(".voice");
  root.setPointerCapture = () => {};
  const point = async (target, type) => { await act(async () => { target.dispatchEvent(new window.PointerEvent(type, { bubbles: true, cancelable: true, pointerId: 1, isPrimary: true, button: 0 })); }); await wait(350); };
  const meta = document.querySelector(".comp-meta").innerHTML;
  await point(by("Record voice note"), "pointerdown");
  assert.match(root.textContent, /Release to preview/);
  assert.equal(document.querySelector(".comp-meta").innerHTML, meta);
  await point(root, "pointerup");
  assert.ok(by("Send voice note"), "a preview");
  assert.ok(document.querySelector(".feed-files-note"), "said before it is sent");
});

test("Alt+R records in a feed", async () => {
  await show(SHOP);
  await act(async () => { document.body.dispatchEvent(new window.KeyboardEvent("keydown", { key: "r", code: "KeyR", altKey: true, bubbles: true, cancelable: true })); });
  await wait();
  assert.ok(by("Stop recording"));
});

test("it answers the post being replied to; a refused one keeps the recording and is one post", async () => {
  await show(SHOP);
  await replyTo("shp9");
  await record();
  fail = new Error("The disk is full.");
  await click("Send voice note");
  assert.match(document.querySelector(".voice-error").textContent, /disk is full/);
  assert.ok(document.querySelector(".replybar"), "the reply stays");
  fail = null;
  await click("Send voice note");
  await wait(80);
  assert.deepEqual(sent.map((p) => p.reply_to), ["shp9", "shp9"]);
  assert.equal(sent[0].id, sent[1].id);
  assert.equal(document.querySelector(".replybar"), null, "and is then cleared");
  assert.equal(document.querySelectorAll(".timeline .voice-player").length, 1);
  await record();
  await click("Send voice note");
  assert.equal(sent[2].reply_to, null);
});

test("a preview waits in its feed; one sent as another feed opens touches nothing there", async () => {
  await show(SHOP);
  await record();
  await show(NOTES);
  assert.equal(by("Send voice note"), null);
  assert.equal(document.querySelector(".feed-files-note"), null, "nothing waits in this one");
  await show(SHOP);
  assert.ok(document.querySelector(".feed-files-note"));
  let go; hold = new Promise((r) => { go = r; });
  await click("Send voice note");
  await show(NOTES);
  await replyTo("rep9");
  go(); await wait(80);
  assert.deepEqual([sent.length, sent[0].key], [1, SHOP]);
  assert.ok(document.querySelector(".replybar"), "the other feed's reply stays");
});

test("a reply picked while the note is on its way stays for the next post", async () => {
  await show(SHOP);
  await record();
  let go; hold = new Promise((r) => { go = r; });
  await click("Send voice note");
  await replyTo("shp9");
  go(); await wait(80);
  assert.equal(sent[0].reply_to, null);
  assert.ok(document.querySelector(".replybar"));
});

test("a post over the limit of the feed's hub is refused before it is sent", async () => {
  await show(SHOP);
  await type("x".repeat(2_000_001));
  assert.match(document.querySelector(".comp-meta").textContent, /Hub Office takes up to/);
  assert.equal(by("Send").disabled, true);
});

test("a feed that takes no posts has no control", async () => {
  const feeds = api.feeds;
  api.feeds = async () => (await feeds()).map((f) => ({ ...f, gone: true }));
  await act(async () => { await store.refreshAll(); });
  await show(SHOP);
  assert.equal(document.querySelector(".voice"), null);
});
