// A hub event that changed nothing here draws nothing (docs/reads-per-event.md), and the dots of "is typing" stand still
// while nobody can see them. The real store and the real Conversation in jsdom.
import test from "node:test";
import assert from "node:assert/strict";
import { act, createRoot, done, document, h, src, window } from "./dom-harness.mjs";

const { api } = src("api.ts");
const { mockApi } = src("lib/mock.ts");
const store = src("lib/store.ts");
const { PlatformCtx } = src("components/ui.tsx");
const { Conversation } = src("components/Conversation.tsx");
const { SettingsSection } = src("components/Settings.tsx");

const ME = "alex.3be2c9", HUB = "https://office.invalid", A = "ana.111111", B = "ben.222222";
let world, hear = () => {};
const reset = () => {
  world = {
    state: { me: { id: "me", address: ME, name: "Alex", about: "" }, platform: "desktop", recovery_saved: true, hubs: [{ url: HUB, name: "Office", state: "connected", error: null, features: ["v2", "typing"], enabled: true }] },
    chats: [A, B].map((peer) => ({ peer, unread: 0, unread_coverage: "exact", needs_answer: 0, first_question: null, last: { id: "m-" + peer, peer, outgoing: false, body: "Hi", kind: null, state: "received", created_at: "2026-12-01T10:00:00.000Z", attachments: [], seen: true } })),
    directory: [A, B].map((address) => ({ address, kind: "person", org_name: "", username: address, blurb: "", online: false, hubs: [HUB] })),
  };
};
reset();
// a new object on every read, as the core sends them
const copy = (k) => async () => structuredClone(world[k]);
Object.assign(api, mockApi, {
  state: copy("state"), chats: copy("chats"), directory: copy("directory"), threads: async () => [], feeds: async () => [], transfers: async () => ({ rows: [], next: null }),
  chat: async () => [], onEvent: async (f) => { hear = f; return () => {}; }, setupStatus: async () => null, draft: async () => "", setDraft: async () => {}, uiState: async () => {}, picture: async () => null,
  localOrgtreeOrgs: async () => [], orgtreeLinks: async () => false,
});
const seen = [];
window.IntersectionObserver = globalThis.IntersectionObserver = class { constructor(f) { this.f = f; } observe(el) { seen.push({ el, tell: (on) => this.f([{ isIntersecting: on }]) }); } unobserve() {} disconnect() {} };
const root = createRoot(document.getElementById("root"));
const wait = (ms = 80) => act(async () => { await new Promise((r) => setTimeout(r, ms)); });
await act(async () => { await store.startStore(); });
test.after(async () => { await act(async () => { root.unmount(); }); done(); });

const says = async (events) => {
  let n = 0;
  const off = store.subscribeSnap(() => { n++; });
  for (const e of events) hear(e);
  await wait(120);
  off();
  return n;
};

test("events that changed nothing say nothing to the window", async () => {
  const before = store.getSnap();
  assert.equal(await says([{ type: "status" }, { type: "directory" }, { type: "chat", peer: A }, { type: "threads" }, { type: "feeds" }, { type: "hub", url: HUB }]), 0);
  assert.equal(store.getSnap(), before);
});

test("a contact that comes online changes that contact only, and a message that chat only", async () => {
  const { chats, directory } = store.getSnap();
  world.directory[0].online = true;
  assert.equal(await says([{ type: "directory" }]), 1, "only the directory");
  const now = store.getSnap();
  assert.equal(now.directory[0].online, true);
  assert.equal(now.byAddr.get(A).online, true);
  assert.equal(now.directory[1], directory[1], "the other contact is the object it was");
  assert.equal(now.chats, chats);
  world.chats[1].unread = 1;
  world.chats.reverse();
  await says([{ type: "incoming", peer: B }]);
  assert.deepEqual(store.getSnap().chats.map((c) => [c.peer, c.unread]), [[B, 1], [A, 0]], "a new order is a change");
  assert.equal(store.getSnap().chats[1], chats[0]);
  world.chats.pop();
  await says([{ type: "chat", peer: A }]);
  assert.deepEqual(store.getSnap().chats.map((c) => c.peer), [B], "a chat that went is gone");
});

test("the dots of a typing contact stand still out of view and in a hidden window", async () => {
  const n = () => {};
  await act(async () => { root.render(h(PlatformCtx.Provider, { value: "desktop" }, h(Conversation, { peer: B, onOpenAddr: n, onOpenFeed: n, onContact: n }))); });
  await wait();
  await act(async () => { hear({ type: "typing", peer: B }); });
  const row = document.querySelector(".typing-row"), still = () => row.classList.contains("still");
  assert.ok(row, "typing shows");
  const watch = seen.find((s) => s.el === row);
  assert.ok(watch, "its place on screen is watched");
  assert.equal(still(), false);
  await act(async () => { watch.tell(false); });
  assert.equal(still(), true, "scrolled out of view");
  await act(async () => { watch.tell(true); });
  assert.equal(still(), false);
  const hide = (v) => act(async () => { Object.defineProperty(document, "hidden", { configurable: true, value: v }); document.dispatchEvent(new window.Event("visibilitychange")); });
  await hide(true);
  assert.equal(still(), true, "window hidden");
  await hide(false);
  assert.equal(still(), false);
});

// The contacts are merged over our hubs, so a change on ONE hub, or to our own lockdown, can leave them as they were.
test("what the lists don't show is asked again after an event that left them as they were", async () => {
  let drawn = 0;
  const Next = () => { drawn++; return h("p", { id: "next" }, store.useSendRoute(A)?.next ?? "none"); };
  let route = { pinned: null, automatic: HUB, next: HUB, hubs: [{ url: HUB, online: true }] }, locked = [];
  api.sendRoute = async () => structuredClone(route);
  api.ownLockdown = async () => [...locked];
  await act(async () => { root.render(h(PlatformCtx.Provider, { value: "desktop" }, h(Next), h(SettingsSection, { tab: "privacy" }))); });
  await wait();
  const next = () => document.getElementById("next").textContent, lockdown = () => [...document.querySelectorAll("#root *")].some((e) => e.textContent.trim() === "Lockdown");
  assert.equal(next(), HUB);
  assert.equal(lockdown(), false);
  route = { ...route, automatic: "https://home.invalid", next: "https://home.invalid" };
  locked = ["Office"];
  assert.equal(await says([{ type: "directory" }]), 0, "the lists stay the same");
  assert.equal(next(), "https://home.invalid", "the hub picker's answer");
  assert.equal(lockdown(), true, "our own lockdown");
  drawn = 0;
  await says([{ type: "directory" }, { type: "status" }]);
  assert.equal(drawn, 0, "the same answer draws nothing");
  locked = [];
  await says([{ type: "directory" }]);
  assert.equal(lockdown(), false);
});
