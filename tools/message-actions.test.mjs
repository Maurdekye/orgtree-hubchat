// A post in a feed offers what a chat's message offers (user 2026-12-23 m71649c570f90): the real Conversation and FeedView
// side by side in jsdom, the same message in both, and what each one's hover bar, right-click menu, selection and long
// press name. A new action that only one of them gets fails here; what a feed leaves out on purpose is in APART.
// The modules are the app's own, transpiled in memory (as tools/mobile-link-long-press.test.mjs); the core is a stub.
import test from "node:test";
import assert from "node:assert/strict";
import { createRequire } from "node:module";
import { existsSync, readFileSync, statSync } from "node:fs";
import path from "node:path";
import vm from "node:vm";

const root0 = process.cwd();
const hubReq = createRequire(path.resolve(process.env.HUBCHAT_DEPENDENCY_ROOT || "S:/orgtree/orgtree/.worktrees/orgtree-hubchat", "package.json"));
const domReq = createRequire(path.resolve(process.env.HUBCHAT_DOM_DEPENDENCY_ROOT || "S:/orgtree/orgtree", "package.json"));
const ts = hubReq("typescript");
const { window } = new (domReq("jsdom").JSDOM)('<!doctype html><html><body><div id="root"></div></body></html>', { url: "http://scratch.invalid/", pretendToBeVisual: true });
const { document } = window;
class PointerEvent extends window.MouseEvent {
  constructor(type, init = {}) { super(type, init); this.pointerId = 1; this.pointerType = init.pointerType ?? "touch"; this.isPrimary = true; }
}
class Observer { observe() {} unobserve() {} disconnect() {} }
Object.assign(window, { PointerEvent, ResizeObserver: Observer, IntersectionObserver: Observer, matchMedia: () => ({ matches: false, addEventListener() {}, removeEventListener() {} }) });
window.HTMLElement.prototype.scrollIntoView = window.HTMLElement.prototype.scrollTo = function () {};
const copied = [];
Object.defineProperty(window.navigator, "clipboard", { configurable: true, value: { writeText: async (t) => { copied.push(t); } } });
for (const k of ["window", "document", "navigator", "Element", "HTMLElement", "SVGElement", "HTMLInputElement", "HTMLTextAreaElement", "Node", "localStorage", "sessionStorage", "location", "history", "Event", "MouseEvent",
  "PointerEvent", "KeyboardEvent", "CustomEvent", "ResizeObserver", "IntersectionObserver", "MutationObserver", "getComputedStyle", "requestAnimationFrame", "cancelAnimationFrame", "matchMedia"]) {
  Object.defineProperty(globalThis, k, { value: k === "getComputedStyle" ? window[k].bind(window) : window[k], configurable: true, writable: true });
}
Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true, innerWidth: 1000, innerHeight: 800 });

// the app's timers must not keep the test alive
const timers = new Set();
const track = (set) => (...a) => { const t = set(...a); t.unref?.(); timers.add(t); return t; };
const cache = new Map();
function load(file) {
  const key = path.resolve(file);
  if (cache.has(key)) return cache.get(key).exports;
  const mod = { exports: {} };
  cache.set(key, mod);
  const { outputText } = ts.transpileModule(readFileSync(key, "utf8"), { fileName: key, compilerOptions: { module: ts.ModuleKind.CommonJS, target: ts.ScriptTarget.ES2022, jsx: ts.JsxEmit.ReactJSX, esModuleInterop: true } });
  const need = (spec) => {
    const s = spec.split("?")[0];
    if (/\.(css|md|svg|png|woff2|ttf)$/i.test(s)) return "";
    if (s.startsWith(".")) {
      const base = path.resolve(path.dirname(key), s);
      const hit = ["", ".ts", ".tsx", ".js", "/index.ts", "/index.tsx"].map((x) => base + x).find((x) => existsSync(x) && statSync(x).isFile());
      if (!hit) throw new Error(`cannot resolve ${spec} from ${key}`);
      return load(hit);
    }
    if (s === "qrcode") return hubReq("qrcode/lib/browser.js");
    if (s === "dompurify") { const d = hubReq("dompurify"); return { __esModule: true, default: typeof d === "function" ? d(window) : d }; }
    if (s === "katex/contrib/copy-tex") return {};
    if (s === "@tauri-apps/api/core") return { invoke: async () => null };
    if (s.startsWith("@tauri-apps/")) return {};
    try { return hubReq(s); } catch { return domReq(s); }
  };
  vm.runInThisContext(`(function(exports, require, module, setInterval, setTimeout) {\n${outputText}\n})`, { filename: key })(mod.exports, need, mod, track(setInterval), track(setTimeout));
  return mod.exports;
}
const src = (p) => load(path.join(root0, "src", p));
const React = hubReq("react");
const { act, createElement: h } = React;
const { createRoot } = hubReq("react-dom/client");
const { api } = src("api.ts");
const store = src("lib/store.ts");
const { closeMenu } = src("lib/ctxmenu.ts");
const { CtxMenu } = src("components/CtxMenu.tsx");
const { PlatformCtx, Toasts } = src("components/ui.tsx");
const { Conversation } = src("components/Conversation.tsx");
const { FeedView } = src("components/FeedView.tsx");

// ------------------------------------------------------------ the same three messages, in a chat and in a feed
const HUB = "https://fixture.invalid", HUB_ID = "5b9ba8a9-39a9-4498-82d0-fb8dce805301", ME = "me.123456", SAM = "sam.a1b2c3", KEY = `#${HUB_ID}/build`;
const FEATURES = ["reactions", "feeds", "cancel_send", "message_copies_v1", "threads"];
const at = (n) => `2026-12-23T08:0${n}:00.000Z`;
const TEXT = ["First words", "Second words", "My own words"];
const message = (n) => ({ id: "m" + n, peer: SAM, outgoing: n === 2, hub: HUB, hubs: [HUB], body: TEXT[n], kind: null, reply_to: null, sent_at: at(n), received_at: at(n), created_at: at(n),
  state: n === 2 ? "sent" : "received", fetched_at: null, delivered_at: null, read_at: null, error: null, seen: true, attachments: [], reactions: [], pending_reactions: [] });
const post = (n, more = {}) => ({ id: "m" + n, key: KEY, seq: String(n + 1), from: n === 2 ? ME : SAM, author_ref: "r", outgoing: n === 2, at: at(n), body: TEXT[n], reply_to: null, files: [], reactions: [], removed: false, unread: false, was_unread: false, ...more });
let posts = [];
const feed = { key: KEY, hub: HUB, hub_id: HUB_ID, slug: "build", name: null, picture: null, state: "subscribed", mention: "@feed:build", unread: 0, last: null, gone: false, unavailable: null, listed: true, references_only: false };
let platform = "android";
const calls = [];
Object.assign(api, {
  state: async () => ({ me: { id: "me", address: ME, name: "Me", about: "" }, hubs: [{ url: HUB, name: "Studio", state: "connected", features: FEATURES, version: "2.12.0", enabled: true }], platform, recovery_saved: true }),
  chats: async () => [{ peer: SAM, last: message(2), unread: 0 }], threads: async () => [], feeds: async () => [feed], feedRow: async () => feed,
  directory: async () => [{ address: SAM, kind: "person", org_name: "", username: "Sam", blurb: "", online: true, last_seen: null, hubs: [HUB], features: ["cancel_send"] }],
  feedTimeline: async () => ({ key: KEY, posts, older: 0, unread_behind: 0, loading: false, error: null }), feedOpen: async () => {}, feedViewing: async () => {}, feedShown: async () => {},
  transfers: async () => ({ rows: [], next: null }), onEvent: async () => () => {}, draft: async () => "", setDraft: async () => {}, draftAnswers: async () => ({ replies: [], picks: {} }), setDraftAnswers: async () => {}, cardAnswers: async () => [],
  setupStatus: async () => null, sendRoute: async () => ({ pinned: null, automatic: HUB, next: HUB, hubs: [{ url: HUB, ok: true }] }), loadOlder: async () => ({ added: 0, more: [], unreachable: [] }),
  chat: async () => [message(0), message(1), message(2)], message: async () => null, replies: async () => [], markRead: async () => {}, uiState: async () => {}, picture: async () => null, localOrgtreeOrgs: async () => [], orgtreeLinks: async () => false,
  react: async (id, emoji, op) => { calls.push(["react", id, emoji, op]); }, feedReact: async (_k, id, emoji, op) => { calls.push(["react", id, emoji, op]); },
  feedRemovePost: async (_k, id) => { calls.push(["remove", id]); }, feedBody: async () => "The whole long text",
});
const root = createRoot(document.getElementById("root"));
const wait = (ms = 30) => act(async () => { await new Promise((r) => setTimeout(r, ms)); });
await act(async () => { await store.startStore(); });

async function mount(kind, on) {
  platform = on;
  calls.length = copied.length = 0;
  await act(async () => { await store.refreshAll(); });
  const shared = { key: kind + on + Math.random(), onBack() {}, onOpenAddr() {}, onContactInfo() {}, onMenu() {}, onForward() {}, onInfo() {} };
  const view = kind === "chat" ? h(Conversation, { ...shared, peer: SAM, onContact() {} }) : h(FeedView, { ...shared, feedKey: KEY, reading: false, onLeave() {}, onOpenFeed() {}, onFeedInfo() {} });
  await act(async () => { root.render(h(PlatformCtx.Provider, { value: on }, view, h(CtxMenu), h(Toasts))); });
  await wait(60);
  assert.ok(document.getElementById("m-m1"), kind + " shows its messages");
}
const bubble = (n) => document.querySelector(`#m-m${n} .bubble`);
const fire = (el, type, init = {}) => act(async () => { const E = type.startsWith("pointer") ? PointerEvent : type.startsWith("key") ? window.KeyboardEvent : window.MouseEvent; el.dispatchEvent(new E(type, { bubbles: true, cancelable: true, clientX: 100, clientY: 200, ...init })); });
const click = (label) => { const b = [...document.querySelectorAll("button")].find((x) => (x.getAttribute("aria-label") || x.title || x.textContent.trim()) === label); assert.ok(b, "a button " + label); return fire(b, "click"); };
const names = (sel) => [...document.querySelectorAll(sel)].map((b) => b.getAttribute("aria-label") || b.title || b.textContent.trim());
async function longPress(n) { await fire(bubble(n), "pointerdown"); await wait(500); await fire(bubble(n), "pointerup"); await fire(bubble(n), "click"); }
async function swipe(n, dx = 80) { await fire(bubble(n), "pointerdown"); await fire(bubble(n), "pointermove", { clientX: 130 }); await fire(bubble(n), "pointermove", { clientX: 100 + dx }); await fire(bubble(n), "pointerup"); }

/** Everything a person is offered for message `n`. */
async function offered(kind, on, n) {
  await mount(kind, on);
  if (on === "android") {
    await longPress(n);
    return [...names(".appbar.select button"), ...names(".react-strip button")];
  }
  const out = names(`#m-m${n} .msg-actions button`).map((x) => "hover " + x);
  await click("React");
  out.push(...names(".react-pop button, .react-picker button, .react-pick, .react-more").map((x) => "picker " + x));
  await fire(bubble(n), "contextmenu");
  out.push(...names("[role=menu] button").map((x) => "menu " + x));
  await act(async () => { closeMenu(); });
  await fire(bubble(n), "click", { ctrlKey: true });
  out.push(...names(".selbar button").map((x) => "selected " + x));
  return out;
}
// what differs on purpose (docs/feeds.md, "What can be done with a post"); anything else is the same
const APART = {
  chatOnly: /Unsend|Forward|Message info/, // Forward and Message info: not in a feed yet
  feedOnly: /Message privately|Remove for everyone/,
};

test.beforeEach(() => { posts = [post(0), post(1), post(2)]; });
test.after(async () => { await act(async () => { closeMenu(); root.unmount(); }); for (const t of timers) { clearTimeout(t); clearInterval(t); } window.close(); });

for (const on of ["android", "desktop"]) {
  for (const [n, whose] of [[1, "another's"], [2, "your own"]]) {
    test(`${on}: ${whose} post offers what a chat's message does`, async () => {
      const chat = await offered("chat", on, n), feeds = await offered("feed", on, n);
      assert.ok(chat.length > 8, "the chat offers its actions: " + chat);
      assert.deepEqual(chat.filter((x) => !APART.chatOnly.test(x)), feeds.filter((x) => !APART.feedOnly.test(x)));
      if (n === 2) assert.ok(feeds.some((x) => x.endsWith("Remove for everyone")), "your own post can be removed: " + feeds);
    });
  }
}

test("android: swiping a post to the right answers it, a short swipe doesn't", async () => {
  await mount("feed", "android");
  await swipe(1, 40);
  assert.equal(document.querySelector(".replybar"), null);
  await swipe(1);
  assert.match(document.querySelector(".replybar")?.textContent ?? "", /Replying to Sam.*Second words/, "it names who wrote the post");
});

test("android: a selected post is reacted to, copied whole and removed", async () => {
  posts = [post(0), post(1, { body: "The whole", body_bytes: 19 }), post(2), post(3 - 0, { id: "gone", at: at(3), from: SAM, outgoing: false, removed: true, body: "" })];
  await mount("feed", "android");
  await longPress(1);
  await click("React with 👍");
  assert.deepEqual(calls, [["react", "m1", "👍", "add"]]);
  assert.equal(document.querySelector(".appbar.select"), null, "the selection goes");
  await longPress(1);
  await click("Copy");
  await wait();
  assert.deepEqual(copied, ["The whole long text"], "a long post is copied whole");
  await longPress(2);
  await click("Remove for everyone");
  assert.deepEqual(calls[1], ["remove", "m2"]);
  // a removed post has nothing to do
  const gone = document.querySelector("#m-gone .bubble");
  await fire(gone, "pointerdown"); await wait(500); await fire(gone, "pointerup");
  assert.equal(document.querySelector(".appbar.select"), null);
});

test("a post answers one other: Reply goes when several are selected, in a chat it stays", async () => {
  for (const kind of ["chat", "feed"]) {
    await mount(kind, "android");
    await longPress(0);
    await fire(bubble(1), "click");
    assert.match(document.querySelector(".appbar.select").textContent, /2 selected/);
    assert.equal(names(".appbar.select button").includes("Reply"), kind === "chat", kind);
  }
});

test("desktop: Shift+Tab walks a feed's posts and R answers one", async () => {
  await mount("feed", "desktop");
  const key = (el, k, more = {}) => fire(el, "keydown", { key: k, ...more });
  await key(document.querySelector(".composer textarea"), "Tab", { shiftKey: true });
  assert.ok(document.querySelector("#m-m2.hl"), "the newest post is highlighted");
  const tl = document.querySelector(".timeline");
  assert.equal(document.activeElement, tl);
  await key(tl, "Tab", { shiftKey: true });
  assert.ok(document.querySelector("#m-m1.hl"));
  await key(tl, "r");
  assert.match(document.querySelector(".replybar")?.textContent ?? "", /Second words/);
  await key(document.querySelector(".composer textarea"), "Escape");
  assert.equal(document.querySelector(".replybar"), null, "Escape drops the reply");
});

test("a phone's Subscribe is an icon button with its name, a desktop's keeps its word", async () => {
  for (const [state, label] of [["inspected", "Subscribe"], ["subscribed", "Subscribed"]]) {
    feed.state = state;
    await mount("feed", "android");
    const b = document.querySelector(".feed-sub");
    assert.deepEqual([b.textContent, b.getAttribute("aria-label"), b.classList.contains("icon-btn"), b.classList.contains("on")], ["", label, true, state === "subscribed"]);
    await mount("feed", "desktop");
    assert.equal(document.querySelector(".feed-sub").textContent, label);
  }
  feed.state = "subscribed";
});
