// What was on screen is read, also when it came while the chat was being marked read, or when a busy window
// still owed the marking as a feed was left
// (ticket hubchat-an-unread-number-can-stay-although-every). The real useReadTracking and FeedView in jsdom.
import test from "node:test";
import assert from "node:assert/strict";
import { act, createRoot, done, document, h, src, window } from "./dom-harness.mjs";

const { api } = src("api.ts");
const { mockApi } = src("lib/mock.ts");
const { mockFeeds, MOCK_FEEDS_HUB_ID } = src("lib/mockFeeds.ts");
const { feedKey } = src("lib/feedkey.ts");
const store = src("lib/store.ts");
const { useReadTracking } = src("lib/visibility.ts");
const { PlatformCtx } = src("components/ui.tsx");
const { FeedView } = src("components/FeedView.tsx");

const HUB = "https://office.invalid", ME = "alex.3be2c9", A = "ana.111111", T = "ana.111111/plan";
const hubs = [{ url: HUB, name: "Office", state: "connected", error: null, features: ["v2", "threads", "feeds"], version: "2.13.0", enabled: true, hub_id: MOCK_FEEDS_HUB_ID }];
let unread = {}, asked = [], marks = [], hear = () => {}, shown = [];
const m = mockFeeds({ params: new URLSearchParams(), office: HUB, now: () => Date.now(), me: () => ME, hubs: () => hubs, emit: (e) => hear(e), wait: async () => {}, toast() {} });
Object.assign(api, mockApi, m.api, {
  state: async () => ({ me: { id: "me", address: ME, name: "Alex", about: "" }, hubs, platform: "desktop", recovery_saved: true }),
  chats: async () => [A, T].map((peer) => ({ peer, unread: unread[peer] ?? 0, unread_coverage: "exact", needs_answer: 0, first_question: null, last: { id: "m-" + peer, peer, outgoing: false, body: "Hi", kind: null, state: "received", created_at: "2026-12-01T10:00:00.000Z", attachments: [] } })),
  threads: async () => [], directory: async () => [], transfers: async () => ({ rows: [], next: null }), onEvent: async (f) => { hear = f; return () => {}; }, setupStatus: async () => null,
  draft: async () => "", setDraft: async () => {}, uiState: async () => {}, picture: async () => null, localOrgtreeOrgs: async () => [], orgtreeLinks: async () => false, feedMediaUrl: () => "",
  markRead: (peer) => { asked.push(peer); return new Promise((r) => { marks.push(r); }); },
  // its two newest posts came just now
  feedTimeline: async (key) => { const t = structuredClone(await m.api.feedTimeline(key)); t.posts.slice(-2).forEach((p) => { p.unread = true; }); return t; },
  feedShown: async (_key, ids) => { shown.push(...ids); },
});
const watchers = [], see = () => watchers.forEach((f) => f());
window.IntersectionObserver = globalThis.IntersectionObserver = class { constructor(f) { this.els = []; watchers.push(() => this.els.length && f(this.els.map((target) => ({ target, isIntersecting: true })))); } observe(el) { this.els.push(el); } unobserve() {} disconnect() { this.els = []; } };
const root = createRoot(document.getElementById("root"));
const wait = (ms = 80) => act(async () => { await new Promise((r) => setTimeout(r, ms)); });
await act(async () => { await store.startStore(); await store.refreshAll(); });
test.after(async () => { await act(async () => { root.unmount(); }); done(); });
const Reader = ({ peer, reading = true }) => { useReadTracking(peer, true, reading); return null; };
const show = async (peer, reading) => { await act(async () => { root.render(peer && h(Reader, { peer, reading })); }); await wait(20); };
const now = async (peer, n) => { unread[peer] = n; hear({ type: "chat", peer }); await wait(); };
const answered = async () => { marks.shift()(); await wait(20); };
test.beforeEach(async () => { await show(null); unread = {}; asked = []; marks = []; await now(A, 0); });

for (const peer of [A, T]) test(`${peer}: a message that loads while the chat is being marked read is marked too`, async () => {
  await show(peer);
  assert.deepEqual(asked, [peer]);
  await now(peer, 1);
  assert.deepEqual(asked, [peer], "one at a time");
  await answered();
  assert.deepEqual(asked, [peer, peer]);
  await now(peer, 0); await answered();
  assert.deepEqual(asked, [peer, peer], "and that was all");
});

test("a chat opened while another is being marked read is marked at once", async () => {
  await show(A);
  await show(T);
  assert.deepEqual(asked, [A, T]);
});

test("a message that comes while the window is in the background stays unread", async () => {
  await show(A);
  await show(A, false);
  await now(A, 1);
  await answered();
  assert.deepEqual(asked, [A]);
  await show(A);
  assert.deepEqual(asked, [A, A], "until the window is read again");
});

test("a message that comes just before the window is no longer read stays unread", async () => {
  await show(A);
  await now(A, 1);
  await show(A, false);
  await answered();
  assert.deepEqual(asked, [A]);
});

test("a feed left early: posts are read when they were on screen long enough, also if the window was too busy to say so", async () => {
  const key = feedKey(MOCK_FEEDS_HUB_ID, "shop-app"), n = () => {};
  const visit = async (reading, onScreen) => {
    await act(async () => { root.render(h(PlatformCtx.Provider, { value: "desktop" }, h(FeedView, { key: reading + "-" + onScreen, feedKey: key, reading, onLeave: n, onOpenAddr: n, onOpenFeed: n, onFeedInfo: n }))); });
    await wait(400);
    const ids = (await api.feedTimeline(key)).posts.filter((p) => p.unread).map((p) => p.id);
    assert.ok(ids.length);
    shown = [];
    await act(async () => { see(); });
    // busy: no timer runs until the feed is left
    const until = performance.now() + onScreen; while (performance.now() < until);
    await act(async () => { root.render(null); });
    await wait();
    return ids.sort();
  };
  await api.feedOpen(key); await wait(300);
  await visit(true, 20);
  assert.deepEqual(shown, [], "a glance isn't reading");
  await visit(false, 300);
  assert.deepEqual(shown, [], "nor is a window nobody reads");
  assert.deepEqual(await visit(true, 300), shown.sort());
});
