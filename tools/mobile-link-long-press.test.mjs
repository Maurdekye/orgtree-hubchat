// Light real-module jsdom tests for mobile long-press menus on links in messages
// (@ticket:orgtree/hubchat-mobile-long-pressing-a-link-does-nothing):
// - Mounts REAL Android, Conversation, MessageView, CtxMenu, lib/ctxmenu, lib/md,
//   lib/orgtreeRefs, lib/attachmentActions, lib/mentions, and lib/store in jsdom
//   using in-memory TypeScript transpilation (zero bundler, zero network, stubbed clipboard/open).
// - Covers web URLs (a.md-a), Orgtree mention chips (a.oref: agent, bare node, ticket,
//   doc, mail, own thread), contact mentions (a.addr, incl. ForwardHeader & Android.tsx
//   onContactInfo wiring), file links/cards (.att-file, incl. under .att-media & expired),
//   lift-click suppression (including scrim stray pointerup), touch hold (450ms) + drag cancel,
//   MessageInfo preview, mobile.css anti-callout/anti-selection rules, and plain-text / desktop controls.
import test from "node:test";
import assert from "node:assert/strict";
import { createRequire } from "node:module";
import { existsSync, readFileSync } from "node:fs";
import path from "node:path";
import vm from "node:vm";

const repoRoot = process.cwd();
const hubDepRoot = process.env.HUBCHAT_DEPENDENCY_ROOT || "S:/orgtree/orgtree/.worktrees/orgtree-hubchat";
const domDepRoot = process.env.HUBCHAT_DOM_DEPENDENCY_ROOT || "S:/orgtree/orgtree";

const hubReq = createRequire(path.resolve(hubDepRoot, "package.json"));
const domReq = createRequire(path.resolve(domDepRoot, "package.json"));
const ts = hubReq("typescript");
const { JSDOM } = domReq("jsdom");

// Track all Node timers spawned by loaded app modules (e.g. Android.tsx startUpdateChecks 6h
// interval, startTailnetWatch 5s interval, toast 2.6s timers) and unref intervals so they can
// NEVER keep the Node event loop alive past test teardown.
const realSetInterval = globalThis.setInterval;
const realClearInterval = globalThis.clearInterval;
const realSetTimeout = globalThis.setTimeout;
const realClearTimeout = globalThis.clearTimeout;
const activeIntervals = new Set();
const activeTimeouts = new Set();

function trackedSetInterval(fn, ms, ...args) {
  const handle = realSetInterval(fn, ms, ...args);
  if (typeof handle?.unref === "function") handle.unref();
  activeIntervals.add(handle);
  return handle;
}
function trackedClearInterval(handle) {
  activeIntervals.delete(handle);
  return realClearInterval(handle);
}
function trackedSetTimeout(fn, ms, ...args) {
  const handle = realSetTimeout((...cbArgs) => {
    activeTimeouts.delete(handle);
    fn(...cbArgs);
  }, ms, ...args);
  if (typeof handle?.unref === "function") handle.unref();
  activeTimeouts.add(handle);
  return handle;
}
function trackedClearTimeout(handle) {
  activeTimeouts.delete(handle);
  return realClearTimeout(handle);
}
function clearAllTrackedTimers() {
  for (const h of [...activeIntervals]) realClearInterval(h);
  activeIntervals.clear();
  for (const h of [...activeTimeouts]) realClearTimeout(h);
  activeTimeouts.clear();
}

// Boot one jsdom window before loading React / app modules so React binds to this DOM.
const dom = new JSDOM('<!doctype html><html><body><div id="root"></div></body></html>', {
  url: "http://scratch.invalid/",
  pretendToBeVisual: true,
});
const { window } = dom;
const { document } = window;

// Polyfill PointerEvent on jsdom if missing (jsdom 25 omits PointerEvent).
if (typeof window.PointerEvent === "undefined") {
  class PolyfillPointerEvent extends window.MouseEvent {
    constructor(type, init = {}) {
      super(type, init);
      this.pointerId = init.pointerId ?? 1;
      this.pointerType = init.pointerType ?? "touch";
      this.isPrimary = init.isPrimary ?? true;
    }
  }
  Object.defineProperty(window, "PointerEvent", { value: PolyfillPointerEvent, configurable: true });
}
if (typeof window.ResizeObserver === "undefined") {
  window.ResizeObserver = class {
    observe() {}
    unobserve() {}
    disconnect() {}
  };
}
if (typeof window.IntersectionObserver === "undefined") {
  window.IntersectionObserver = class {
    observe() {}
    unobserve() {}
    disconnect() {}
  };
}
if (typeof window.matchMedia === "undefined") {
  window.matchMedia = () => ({ matches: false, media: "", addEventListener() {}, removeEventListener() {}, addListener() {}, removeListener() {} });
}
window.HTMLElement.prototype.scrollIntoView = function () {};
window.HTMLElement.prototype.scrollTo = function () {};

for (const k of [
  "window", "document", "navigator", "Element", "HTMLElement", "SVGElement",
  "HTMLInputElement", "HTMLTextAreaElement", "Node", "localStorage", "sessionStorage",
  "location", "history", "Event", "MouseEvent", "PointerEvent", "KeyboardEvent",
  "ClipboardEvent", "CustomEvent", "ResizeObserver", "IntersectionObserver",
  "MutationObserver", "getComputedStyle", "requestAnimationFrame", "cancelAnimationFrame",
  "matchMedia",
]) {
  if (window[k] !== undefined) {
    Object.defineProperty(globalThis, k, {
      value: k === "getComputedStyle" ? window[k].bind(window) : window[k],
      configurable: true,
      writable: true,
    });
  }
}
globalThis.innerWidth = 412;
globalThis.innerHeight = 800;
globalThis.IS_REACT_ACT_ENVIRONMENT = true;

// Recording stubs for external side effects (real clipboard & real browser are never touched).
const copied = [];
const openedUrls = [];
const openedAttachments = [];
const downloaded = [];
const retried = [];
const removedAttachments = [];
const openedOrgtree = [];

Object.defineProperty(window.navigator, "clipboard", {
  configurable: true,
  value: { writeText: async (text) => { copied.push(text); } },
});
window.open = (url) => { openedUrls.push(String(url)); return null; };

// In-memory TypeScript/TSX CommonJS module loader for real src/ modules.
const moduleCache = new Map();
const EXTENSIONS = [".ts", ".tsx", ".js", ".jsx", ".mjs", ".cjs"];

function resolveLocal(fromFile, spec) {
  const base = path.resolve(path.dirname(fromFile), spec);
  if (existsSync(base) && !base.endsWith(path.sep)) {
    try { if (readFileSync(base)) return base; } catch {}
  }
  for (const ext of EXTENSIONS) {
    if (existsSync(base + ext)) return base + ext;
  }
  for (const ext of EXTENSIONS) {
    const idx = path.join(base, "index" + ext);
    if (existsSync(idx)) return idx;
  }
  return null;
}

function loadModule(absPath) {
  const key = path.resolve(absPath);
  if (moduleCache.has(key)) return moduleCache.get(key).exports;
  if (/\.(css|md|svg|png|woff2|ttf)(\?.*)?$/i.test(key)) {
    const mod = { exports: "" };
    moduleCache.set(key, mod);
    return mod.exports;
  }
  const mod = { exports: {} };
  moduleCache.set(key, mod);

  const src = readFileSync(key, "utf8");
  const { outputText } = ts.transpileModule(src, {
    fileName: key,
    compilerOptions: {
      module: ts.ModuleKind.CommonJS,
      target: ts.ScriptTarget.ES2022,
      jsx: ts.JsxEmit.ReactJSX,
      esModuleInterop: true,
      allowSyntheticDefaultImports: true,
    },
  });

  const localRequire = (spec) => {
    const cleanSpec = spec.split("?")[0];
    if (/\.(css|md|svg|png|woff2|ttf)$/i.test(cleanSpec)) return "";
    if (cleanSpec.startsWith(".") || cleanSpec.startsWith("/")) {
      const target = resolveLocal(key, cleanSpec);
      if (!target) throw new Error(`Cannot resolve ${spec} from ${key}`);
      return loadModule(target);
    }
    if (cleanSpec === "qrcode") return hubReq("qrcode/lib/browser.js");
    if (cleanSpec === "dompurify") {
      const createDOMPurify = hubReq("dompurify");
      const inst = typeof createDOMPurify === "function" ? createDOMPurify(window) : createDOMPurify;
      return { __esModule: true, default: inst };
    }
    if (cleanSpec === "katex/contrib/copy-tex") return {};
    if (cleanSpec === "@tauri-apps/api/core") return { invoke: async () => null };
    if (cleanSpec.startsWith("@tauri-apps/")) return {};
    try { return hubReq(cleanSpec); } catch { return domReq(cleanSpec); }
  };

  // Inject tracked timer bindings into app modules so module-level setInterval/setTimeout
  // (e.g. updates.ts 6h interval, tailnet.ts 5s interval) are unref'd and cleared in after().
  const fn = vm.runInThisContext(
    `(function(exports, require, module, __filename, __dirname, setInterval, clearInterval, setTimeout, clearTimeout) {\n${outputText}\n})`,
    { filename: key },
  );
  fn(
    mod.exports, localRequire, mod, key, path.dirname(key),
    trackedSetInterval, trackedClearInterval, trackedSetTimeout, trackedClearTimeout,
  );
  return mod.exports;
}

const React = hubReq("react");
const { act, createElement: h } = React;
const { createRoot } = hubReq("react-dom/client");

// Intercept native openAttachment (keep real openLink + copyText so openLink hits window.open and copyText hits clipboard).
const nativeMod = loadModule(path.join(repoRoot, "src/lib/native.ts"));
const realOpenAttachment = nativeMod.openAttachment;
nativeMod.openAttachment = async (msgId, localId, reveal) => {
  openedAttachments.push({ msgId, localId, reveal });
};

const { api } = loadModule(path.join(repoRoot, "src/api.ts"));
const store = loadModule(path.join(repoRoot, "src/lib/store.ts"));
const { closeMenu, menuIsOpen } = loadModule(path.join(repoRoot, "src/lib/ctxmenu.ts"));
const { CtxMenu } = loadModule(path.join(repoRoot, "src/components/CtxMenu.tsx"));
const { PlatformCtx, Toasts } = loadModule(path.join(repoRoot, "src/components/ui.tsx"));
const { Conversation } = loadModule(path.join(repoRoot, "src/components/Conversation.tsx"));
const { MessageView } = loadModule(path.join(repoRoot, "src/components/MessageView.tsx"));
const { Android } = loadModule(path.join(repoRoot, "src/components/Android.tsx"));

const HUB = "https://fixture.invalid";
const ME = "me.123456";
const MAYA = "maya.e71f2b";
const ORG = "alpha.4f2a9c";
const GHOST = "ghost.000000";
const OWN_THREAD = "design-review";
const THREAD_KEY = `${ORG}/${OWN_THREAD}`;

const hubs = [{
  url: HUB,
  name: "office",
  state: "connected",
  error: null,
  retry_at_ms: null,
  max_attachment_bytes: 1e9,
  features: ["v2", "threads"],
}];

const directory = [
  { address: MAYA, kind: "person", org_name: "", username: "maya", blurb: "", online: true, last_seen: null, hubs: [HUB] },
  { address: ORG, kind: "org", org_name: "Alpha Works", username: "", blurb: "", online: true, last_seen: null, hubs: [HUB] },
];

const threads = [
  { key: THREAD_KEY, contact: ORG, thread: OWN_THREAD, open: true, of: "tok-1", hubs: [HUB], unread: 0, picture: null },
];

const localOrgs = [{ slug: "alpha", name: "Alpha Works", address: ORG }];

const mkMsg = (id, peer, body, extra = {}) => ({
  id,
  peer,
  outgoing: false,
  body,
  hub: HUB,
  kind: null,
  reply_to: null,
  created_at: "2026-12-14T08:00:00.000Z",
  sent_at: null,
  received_at: null,
  state: "received",
  attachments: [],
  error: null,
  seen: true,
  fetched_at: null,
  delivered_at: null,
  read_at: null,
  ...extra,
});

const remoteFileAtt = {
  local_id: "att-remote-pdf",
  hub_id: "hub-pdf-1",
  name: "spec.pdf",
  bytes: 4096,
  source: null,
  local_path: null,
  state: "remote",
  error: null,
  download: null,
};

const localFileAtt = {
  local_id: "att-local-txt",
  hub_id: "hub-txt-1",
  name: "notes.txt",
  bytes: 512,
  source: null,
  local_path: "C:/fake/notes.txt",
  state: "done",
  error: null,
  download: null,
};

const expiredFileAtt = {
  local_id: "att-expired-zip",
  hub_id: "hub-zip-1",
  name: "old.zip",
  bytes: 2048,
  source: null,
  local_path: null,
  state: "expired",
  error: null,
  download: null,
};

const failedUploadAtt = {
  local_id: "att-failed-up",
  hub_id: null,
  name: "draft.csv",
  bytes: 128,
  source: "C:/fake/draft.csv",
  local_path: null,
  state: "failed",
  error: "offline",
  download: null,
};

const mediaFileAtt = {
  local_id: "att-media-mp4",
  hub_id: "hub-mp4-1",
  name: "clip.mp4",
  bytes: 102400,
  source: null,
  local_path: null,
  state: "remote",
  error: null,
  download: null,
};

const sampleMessages = [
  mkMsg(
    "m-links",
    ORG,
    [
      "Bare URL https://example.com/bare and [labeled link](https://example.com/labeled) and ![photo alt](https://example.com/pic.png).",
      "Chips: @agent:alpha/bot @bot @ticket:alpha/fix-login @doc:alpha/plan @mail:alpha/org/m1 @thread:alpha/me.123456/design-review.",
      "Mentions: @maya and @net:ghost.000000.",
    ].join("\n"),
    { created_at: "2026-12-14T08:01:00.000Z" },
  ),
  mkMsg("m-fwd", ORG, "Forwarded body", {
    created_at: "2026-12-14T08:02:00.000Z",
    forward: { from: MAYA, at: "2026-12-14T07:50:00.000Z" },
  }),
  mkMsg("m-files", ORG, "Attached files", {
    created_at: "2026-12-14T08:03:00.000Z",
    attachments: [remoteFileAtt, localFileAtt, expiredFileAtt],
  }),
  mkMsg("m-failed-up", ORG, "Failed upload", {
    created_at: "2026-12-14T08:04:00.000Z",
    outgoing: true,
    state: "failed",
    attachments: [failedUploadAtt],
  }),
  mkMsg("m-media", ORG, "", {
    created_at: "2026-12-14T08:05:00.000Z",
    attachments: [mediaFileAtt],
  }),
  mkMsg("m-plain", ORG, "Just ordinary plain words without any links.", {
    created_at: "2026-12-14T08:06:00.000Z",
  }),
];

let currentPlatform = "android";
const chatsByPeer = {
  [ORG]: sampleMessages,
  [MAYA]: [mkMsg("m-maya", MAYA, "Hello from Maya")],
  [THREAD_KEY]: [mkMsg("m-th", THREAD_KEY, "Thread message")],
};

Object.assign(api, {
  state: async () => ({
    me: { id: "me", address: ME, name: "Me", about: "" },
    hubs,
    platform: currentPlatform,
    recovery_saved: true,
    file_background_hint: null,
  }),
  chats: async () => [
    { peer: ORG, last: sampleMessages[sampleMessages.length - 1], unread: 0 },
    { peer: MAYA, last: chatsByPeer[MAYA][0], unread: 0 },
  ],
  threads: async () => threads,
  feeds: async () => [],
  directory: async () => directory,
  transfers: async () => ({ rows: [], next: null }),
  onEvent: async () => () => {},
  draft: async () => "",
  setDraft: async () => {},
  draftAnswers: async () => ({ replies: [], picks: {} }),
  cardAnswers: async () => [],
  setupStatus: async () => null,
  sendRoute: async () => ({ pinned: null, automatic: HUB, next: HUB, hubs: [{ url: HUB, ok: true }] }),
  loadOlder: async () => ({ added: 0, more: [], unreachable: [] }),
  chat: async (peer) => chatsByPeer[peer] ?? [],
  message: async (id) => sampleMessages.find((m) => m.id === id) ?? null,
  replies: async () => [],
  openDm: async () => {},
  markRead: async () => {},
  takePendingChat: async () => null,
  takePendingLink: async () => null,
  onPendingLink: async () => () => {},
  picture: async () => null,
  attachmentPreview: async () => null,
  setForeground: async () => {},
  setActiveChat: async () => {},
  contactFiles: async () => [],
  appUpdateCheck: async () => null,
  vpnActive: async () => null,
  localNetworkPermission: async () => "not_needed",
  isLocalNetworkTarget: async () => false,
  download: async (msgId, localId) => { downloaded.push({ msgId, localId }); },
  retry: async (msgId) => { retried.push(msgId); },
  removeAttachment: async (msgId, localId) => { removedAttachments.push({ msgId, localId }); },
  cancelTransfer: async () => {},
  mediaUrl: () => "http://fixture.invalid/media.mp4",
  localOrgtreeOrgs: async () => (currentPlatform === "desktop" ? localOrgs : []),
  orgtreeLinks: async () => currentPlatform === "desktop",
  openOrgtreeLink: async (org, token) => { openedOrgtree.push({ org, token }); },
});

await act(async () => { await store.startStore(); });
await act(async () => { await store.refreshAll(); });

const root = createRoot(document.getElementById("root"));
const noop = () => {};
const wait = (ms = 30) => act(async () => { await new Promise((r) => realSetTimeout(r, ms)); });
const settle = async () => { for (let i = 0; i < 4; i++) await act(async () => { await Promise.resolve(); }); };

const menuItems = () => [...document.querySelectorAll('[role="menuitem"]')];
const menuLabels = () => menuItems().map((e) => e.textContent.trim());
const pickItem = (label) => menuItems().find((e) => e.textContent.trim() === label);
const toastText = () => document.querySelector(".snack")?.textContent ?? "";

function resetRecorders() {
  copied.length = 0;
  openedUrls.length = 0;
  openedAttachments.length = 0;
  downloaded.length = 0;
  retried.length = 0;
  removedAttachments.length = 0;
  openedOrgtree.length = 0;
  window.getSelection()?.removeAllRanges?.();
}

async function fireContextMenu(el) {
  let notPrevented = true;
  await act(async () => {
    notPrevented = el.dispatchEvent(new window.MouseEvent("contextmenu", {
      bubbles: true,
      cancelable: true,
      clientX: 120,
      clientY: 220,
    }));
  });
  await settle();
  return !notPrevented;
}

async function fireTouchHold(el, holdMs = 500, { moveX = 0, moveY = 0, emitClick = false, emitContextMenu = false } = {}) {
  await act(async () => {
    el.dispatchEvent(new window.PointerEvent("pointerdown", {
      bubbles: true, cancelable: true, pointerId: 1, pointerType: "touch", isPrimary: true, clientX: 120, clientY: 220,
    }));
  });
  if (moveX || moveY) {
    await wait(80);
    await act(async () => {
      el.dispatchEvent(new window.PointerEvent("pointermove", {
        bubbles: true, cancelable: true, pointerId: 1, pointerType: "touch", isPrimary: true, clientX: 120 + moveX, clientY: 220 + moveY,
      }));
    });
  }
  await wait(holdMs);
  if (emitContextMenu) {
    await fireContextMenu(el);
  }
  await act(async () => {
    el.dispatchEvent(new window.PointerEvent("pointerup", {
      bubbles: true, cancelable: true, pointerId: 1, pointerType: "touch", isPrimary: true, clientX: 120 + moveX, clientY: 220 + moveY,
    }));
  });
  if (emitClick) {
    await act(async () => {
      if (typeof el.click === "function") el.click();
      else el.dispatchEvent(new window.MouseEvent("click", { bubbles: true, cancelable: true, clientX: 120 + moveX, clientY: 220 + moveY }));
      await Promise.resolve();
    });
  }
  await settle();
}

async function mountConversation(platform = "android", extraProps = {}) {
  currentPlatform = platform;
  await act(async () => { await store.refreshAll(); });
  const openedAddrs = [];
  const openedInfos = [];
  await act(async () => {
    root.render(
      h(
        PlatformCtx.Provider,
        { value: platform },
        h(Conversation, {
          key: `${platform}-${Math.random()}`,
          peer: ORG,
          onBack: noop,
          onInfo: noop,
          onOpenAddr: (a) => openedAddrs.push(a),
          onContactInfo: (a) => openedInfos.push(a),
          onContact: noop,
          onMenu: noop,
          ...extraProps,
        }),
        h(CtxMenu),
        h(Toasts),
      ),
    );
  });
  await wait(60);
  return { openedAddrs, openedInfos };
}

test.afterEach(async () => {
  await act(async () => { closeMenu(); });
});

test.after(async () => {
  try {
    await act(async () => { closeMenu(); root.unmount(); });
  } finally {
    nativeMod.openAttachment = realOpenAttachment;
    clearAllTrackedTimers();
    dom.window.close();
  }
});

test("a long-press beside a file, a link or a mention opens none of their menus, where Android aims it at them", async () => {
  await mountConversation("android");
  // the finger goes down on the text; the browser then sends contextmenu to the nearest thing that can be pressed
  const press = async (down, aimed) => {
    await act(async () => { down.dispatchEvent(new window.PointerEvent("pointerdown", { bubbles: true, cancelable: true, pointerId: 1, pointerType: "touch", isPrimary: true, clientX: 120, clientY: 220 })); });
    const stopped = await fireContextMenu(aimed);
    await act(async () => { down.dispatchEvent(new window.PointerEvent("pointerup", { bubbles: true, cancelable: true, pointerId: 1, pointerType: "touch", isPrimary: true, clientX: 120, clientY: 220 })); });
    const open = menuItems().length > 0;
    await act(async () => { closeMenu(); });
    return { stopped, open };
  };
  const file = document.querySelector("#m-m-files .att-file"), link = document.querySelector("#m-m-links a.md-a"), chip = document.querySelector("#m-m-links a.addr");
  for (const [beside, target] of [[document.querySelector("#m-m-files .mtext"), file], [document.querySelector("#m-m-links .mtext"), link], [document.querySelector("#m-m-links .mtext"), chip]]) {
    assert.deepEqual(await press(beside, target), { stopped: false, open: false }, "beside " + target.className);
    assert.deepEqual(await press(target, target), { stopped: true, open: true }, "on " + target.className);
  }
  // the finger on the file, the event on the text around it: still the file's menu
  assert.equal((await press(file, document.querySelector("#m-m-files .mtext"))).open, true);
});

test("§1 mobile long-press on web URLs (bare, labeled, markdown image-link) opens Open link / Copy link without following or selecting message", async () => {
  resetRecorders();
  await mountConversation("android");

  const links = [...document.querySelectorAll('#m-m-links a.md-a')];
  assert.equal(links.length, 3, "bare URL, labeled link, and markdown image link render as a.md-a");

  for (const [label, el, expectedUrl] of [
    ["bare URL", links[0], "https://example.com/bare"],
    ["labeled link", links[1], "https://example.com/labeled"],
    ["image link", links[2], "https://example.com/pic.png"],
  ]) {
    resetRecorders();
    const prevented = await fireContextMenu(el);
    assert.equal(prevented, true, `${label}: contextmenu is claimed`);
    assert.ok(document.querySelector(".sheet.contact-file-menu"), `${label}: opens Android bottom sheet`);
    assert.deepEqual(menuLabels(), ["Open link", "Copy link"], `${label}: exact desktop link menu entries`);
    assert.equal(document.querySelector(".appbar.select"), null, `${label}: does not open message selection bar`);
    assert.equal(window.getSelection()?.toString() || "", "", `${label}: does not select text`);
    assert.deepEqual(openedUrls, [], `${label}: long-press does not follow the link`);

    // Trailing click on finger lift while sheet is open must NOT follow the link.
    await act(async () => { el.click(); await Promise.resolve(); });
    await settle();
    assert.deepEqual(openedUrls, [], `${label}: trailing lift click after long-press does not follow link`);

    // Copy link copies exact URL and toasts "Link copied".
    await act(async () => { pickItem("Copy link").click(); await Promise.resolve(); });
    await wait(20);
    assert.deepEqual(copied, [expectedUrl], `${label}: Copy link copies exact URL`);
    assert.match(toastText(), /Link copied/, `${label}: Copy link toasts "Link copied"`);
    assert.equal(menuIsOpen(), false, `${label}: sheet closes after Copy link`);

    // Open link opens exact URL.
    await fireContextMenu(el);
    await act(async () => { pickItem("Open link").click(); await Promise.resolve(); });
    await settle();
    assert.deepEqual(openedUrls, [expectedUrl], `${label}: Open link opens exact URL`);
  }

  // Touch-only hold (450ms, no native contextmenu) + trailing click.
  resetRecorders();
  await fireTouchHold(links[0], 500, { emitClick: true, emitContextMenu: false });
  assert.ok(document.querySelector(".sheet.contact-file-menu"), "touch hold opens bottom sheet on web URL");
  assert.deepEqual(menuLabels(), ["Open link", "Copy link"], "touch hold shows Open link / Copy link");
  assert.deepEqual(openedUrls, [], "touch hold + lift click does not follow link");
  assert.equal(document.querySelector(".appbar.select"), null, "touch hold on link does not select message");

  // Finger lift over newly mounted scrim (pointerup + click on scrim without prior pointerdown) must NOT dismiss sheet.
  const scrimAfterHold = document.querySelector(".sheet-scrim");
  assert.ok(scrimAfterHold, "scrim mounted");
  await act(async () => {
    scrimAfterHold.dispatchEvent(new window.PointerEvent("pointerup", { bubbles: true, cancelable: true, pointerId: 1, pointerType: "touch", isPrimary: true }));
    scrimAfterHold.click();
    await Promise.resolve();
  });
  await settle();
  assert.equal(menuIsOpen(), true, "stray lift over scrim without prior pointerdown keeps sheet open");

  // Touch hold + trailing native contextmenu does not close/flicker sheet or follow link.
  await act(async () => { closeMenu(); });
  resetRecorders();
  await fireTouchHold(links[1], 500, { emitClick: true, emitContextMenu: true });
  assert.equal(menuIsOpen(), true, "sheet stays open when native contextmenu arrives after touch timer");
  assert.deepEqual(menuLabels(), ["Open link", "Copy link"]);
  assert.deepEqual(openedUrls, [], "no navigation when both timer and contextmenu fire");

  // Early native contextmenu (<450ms) while finger stays down >700ms before lift still suppresses lift-click.
  await act(async () => { closeMenu(); });
  resetRecorders();
  await act(async () => {
    links[0].dispatchEvent(new window.PointerEvent("pointerdown", {
      bubbles: true, cancelable: true, pointerId: 1, pointerType: "touch", isPrimary: true, clientX: 120, clientY: 220,
    }));
  });
  await wait(200);
  await fireContextMenu(links[0]);
  assert.equal(menuIsOpen(), true, "early native contextmenu opens sheet");
  await wait(760);
  await act(async () => {
    links[0].dispatchEvent(new window.PointerEvent("pointerup", {
      bubbles: true, cancelable: true, pointerId: 1, pointerType: "touch", isPrimary: true, clientX: 120, clientY: 220,
    }));
    links[0].click();
    await Promise.resolve();
  });
  await settle();
  assert.deepEqual(openedUrls, [], "delayed lift after early native contextmenu does not follow link");

  // Genuine tap on scrim (pointerdown + pointerup + click) dismisses sheet, allowing immediate normal tap right after.
  const scrimTap = document.querySelector(".sheet-scrim");
  await act(async () => {
    scrimTap.dispatchEvent(new window.PointerEvent("pointerdown", { bubbles: true, cancelable: true, pointerId: 2, pointerType: "touch", isPrimary: true }));
    scrimTap.dispatchEvent(new window.PointerEvent("pointerup", { bubbles: true, cancelable: true, pointerId: 2, pointerType: "touch", isPrimary: true }));
    scrimTap.click();
    await Promise.resolve();
  });
  await settle();
  assert.equal(menuIsOpen(), false, "genuine tap on scrim dismisses sheet");

  // Normal short tap follows link and opens no menu.
  resetRecorders();
  await fireTouchHold(links[0], 50, { emitClick: true });
  assert.equal(menuIsOpen(), false, "short tap opens no sheet");
  assert.deepEqual(openedUrls, ["https://example.com/bare"], "short tap follows link normally");

  // Dragging > 8 px cancels touch long-press (preserves scrolling).
  resetRecorders();
  await fireTouchHold(links[0], 500, { moveY: 24, emitClick: false });
  assert.equal(menuIsOpen(), false, "vertical drag cancels touch long-press");
  assert.equal(document.querySelector(".appbar.select"), null, "drag does not select message");

  // Even while a message is already selected, long-pressing a link opens link sheet without altering selection.
  const plainText = document.querySelector("#m-m-plain .mtext") || document.querySelector("#m-m-plain .bubble");
  await fireTouchHold(plainText, 500, { emitClick: false });
  assert.equal(document.querySelector(".appbar.select .title")?.textContent, "1 selected", "setup: plain message selected");
  resetRecorders();
  await fireTouchHold(links[0], 500, { emitClick: true });
  assert.deepEqual(menuLabels(), ["Open link", "Copy link"], "link long-press opens sheet while selection active");
  assert.equal(document.querySelector(".appbar.select .title")?.textContent, "1 selected", "link long-press does not alter message selection");
  assert.deepEqual(openedUrls, [], "link lift click suppressed while selection active");
  await act(async () => { closeMenu(); });
});

test("§2 mobile long-press on Orgtree mention chips (agent, bare node, ticket, doc, mail, own thread) opens chip menu without following or selecting message", async () => {
  resetRecorders();
  const { openedAddrs } = await mountConversation("android");

  const chips = [...document.querySelectorAll('#m-m-links a.oref')];
  const findChip = (token) => chips.find((c) => c.dataset.oref === token || c.textContent.trim() === token);

  for (const [kind, token] of [
    ["agent chip", "@agent:alpha/bot"],
    ["bare node chip", "@bot"],
    ["ticket chip", "@ticket:alpha/fix-login"],
    ["doc chip", "@doc:alpha/plan"],
    ["mail chip", "@mail:alpha/org/m1"],
  ]) {
    const el = findChip(token);
    assert.ok(el, `${kind} (${token}) rendered`);
    resetRecorders();

    // Test touch hold on the inner SVG mark too (SVGElement, not HTMLElement).
    const beforeToast = toastText();
    const svgTarget = el.querySelector("svg.omark") || el;
    await fireTouchHold(svgTarget, 500, { emitClick: true });
    assert.ok(document.querySelector(".sheet.contact-file-menu"), `${kind}: touch hold opens sheet`);
    assert.deepEqual(menuLabels(), ["Copy mention"], `${kind}: Android chip menu offers Copy mention`);
    assert.equal(document.querySelector(".appbar.select"), null, `${kind}: does not select message`);
    assert.equal(toastText(), beforeToast, `${kind}: lift click after long-press does not fire normal tap toast`);
    assert.doesNotMatch(toastText(), /Opens in Orgtree/, `${kind}: no Orgtree tap hint toast on long-press`);

    await act(async () => { pickItem("Copy mention").click(); await Promise.resolve(); });
    await wait(20);
    assert.deepEqual(copied, [token], `${kind}: copies exact token`);
  }

  // Own @thread: chip opens ["Open thread", "Copy mention"] and does not navigate on lift click.
  const threadChip = findChip(`@thread:alpha/${ME}/${OWN_THREAD}`);
  assert.ok(threadChip, "own @thread: chip rendered");
  resetRecorders();
  await fireTouchHold(threadChip, 500, { emitClick: true });
  assert.deepEqual(menuLabels(), ["Open thread", "Copy mention"], "own @thread: chip matches desktop menu");
  assert.deepEqual(openedAddrs, [], "long-press + lift click on @thread: chip does not open thread");
  assert.equal(document.querySelector(".appbar.select"), null, "long-press on @thread: chip does not select message");

  await act(async () => { pickItem("Open thread").click(); await Promise.resolve(); });
  await settle();
  assert.deepEqual(openedAddrs, [THREAD_KEY], "Open thread opens the thread chat");

  // Normal tap on own @thread: chip still opens thread and shows no menu.
  openedAddrs.length = 0;
  await fireTouchHold(threadChip, 50, { emitClick: true });
  assert.equal(menuIsOpen(), false, "short tap opens no menu");
  assert.deepEqual(openedAddrs, [THREAD_KEY], "short tap on own @thread: chip still opens thread");
});

test("§3 real mounted <Android> conversation wires Contact info on contact mentions (body & ForwardHeader) and suppresses lift-click", async () => {
  resetRecorders();
  currentPlatform = "android";
  await act(async () => { await store.refreshAll(); });

  await act(async () => {
    root.render(
      h(PlatformCtx.Provider, { value: "android" }, h(Android), h(CtxMenu)),
    );
  });
  await wait(80);

  // Open the Alpha Works conversation from the real Android Chats screen.
  const orgRow = [...document.querySelectorAll(".crow")].find((r) => r.textContent.includes("Alpha Works"));
  assert.ok(orgRow, "Alpha Works row present in Android Chats");
  await act(async () => { orgRow.click(); await Promise.resolve(); });
  await wait(80);

  // In-text reachable contact mention (@maya): native contextmenu first (exposes missing onContactInfo on base)
  const mayaLink = document.querySelector('#m-m-links a.addr[data-slug="maya.e71f2b"]');
  assert.ok(mayaLink, "@maya link rendered inside real Android Conversation");
  await fireContextMenu(mayaLink);
  assert.deepEqual(
    menuLabels(),
    ["Open chat", "Contact info", "Copy mention"],
    "real Android Conversation contextmenu offers Open chat, Contact info, and Copy mention for reachable contact mention",
  );
  await act(async () => { closeMenu(); });

  // Touch hold + lift click on @maya opens same menu and suppresses lift click.
  await fireTouchHold(mayaLink, 500, { emitClick: true });
  assert.deepEqual(
    menuLabels(),
    ["Open chat", "Contact info", "Copy mention"],
    "real Android Conversation touch hold offers Open chat, Contact info, and Copy mention for reachable contact mention",
  );
  assert.equal(document.querySelector(".appbar.select"), null, "long-press on @maya does not select message");
  assert.ok(document.querySelector(".appbar .who .n")?.textContent?.includes("Alpha Works"), "lift click did not navigate away from Alpha Works");

  // Tapping Contact info navigates to Maya's Contact info screen.
  await act(async () => { pickItem("Contact info").click(); await Promise.resolve(); });
  await wait(80);
  assert.ok(document.querySelector(".hero .name")?.textContent?.includes("maya") || document.body.textContent.includes(MAYA), "Contact info opened for Maya");

  // Back to conversation, test unreachable mention (@net:ghost.000000) and ForwardHeader a.addr.
  await act(async () => { document.querySelector('.appbar [aria-label="Back"]').click(); await Promise.resolve(); });
  await wait(80);
  const ghostLink = document.querySelector(`#m-m-links a.addr[data-slug="${GHOST}"]`);
  assert.ok(ghostLink, "unreachable @net:ghost link rendered");
  await fireContextMenu(ghostLink);
  assert.deepEqual(menuLabels(), ["Copy mention"], "unreachable mention offers only Copy mention");
  await act(async () => { closeMenu(); });

  const fwdLink = document.querySelector('#m-m-fwd .fwd-head a.addr');
  assert.ok(fwdLink, "ForwardHeader a.addr rendered");
  await fireTouchHold(fwdLink, 500, { emitClick: true });
  assert.deepEqual(menuLabels(), ["Open chat", "Contact info", "Copy mention"], "ForwardHeader contact link opens same contact menu");
  await act(async () => { closeMenu(); });
});

test("§4 mobile long-press on file links/cards (.att-file standalone, under .att-media, & expired) opens desktop-equivalent attachment menu without downloading/opening on lift", async () => {
  resetRecorders();
  await mountConversation("android");

  // Remote downloadable file card
  const remoteCard = document.querySelector('#m-m-files .att-file[data-att="att-remote-pdf"]');
  assert.ok(remoteCard, "remote .att-file rendered");
  await fireContextMenu(remoteCard);
  assert.ok(document.querySelector(".sheet.contact-file-menu"), "remote file opens Android bottom sheet");
  assert.deepEqual(menuLabels(), ["Download"], "remote file offers Download");
  assert.equal(document.querySelector(".appbar.select"), null, "long-press on file does not select message");
  assert.deepEqual(downloaded, [], "long-press alone does not start download");

  // Trailing lift click on .att-file must NOT trigger FileCard's click/download.
  await act(async () => { remoteCard.click(); await Promise.resolve(); });
  await settle();
  assert.deepEqual(downloaded, [], "lift click on .att-file while sheet is open does not trigger download");

  // Tapping Download inside the sheet runs api.download.
  await act(async () => { pickItem("Download").click(); await Promise.resolve(); });
  await settle();
  assert.deepEqual(downloaded, [{ msgId: "m-files", localId: "att-remote-pdf" }], "Download entry triggers api.download");

  // Normal tap on remote .att-file still triggers download and opens no menu.
  resetRecorders();
  await fireTouchHold(remoteCard, 50, { emitClick: true });
  assert.equal(menuIsOpen(), false, "short tap on .att-file opens no sheet");
  assert.deepEqual(downloaded, [{ msgId: "m-files", localId: "att-remote-pdf" }], "short tap on remote .att-file downloads normally");

  // Local saved file card (touch hold 450ms + lift click) -> Open (omits desktop-only Show in folder)
  resetRecorders();
  const localCard = document.querySelector('#m-m-files .att-file[data-att="att-local-txt"]');
  assert.ok(localCard, "local .att-file rendered");
  await fireTouchHold(localCard.querySelector(".att-n") || localCard, 500, { emitClick: true });
  assert.deepEqual(menuLabels(), ["Open"], "local file on Android offers Open (no desktop Show in folder)");
  assert.deepEqual(openedAttachments, [], "lift click does not open attachment");
  await act(async () => { pickItem("Open").click(); await Promise.resolve(); });
  await settle();
  assert.deepEqual(openedAttachments, [{ msgId: "m-files", localId: "att-local-txt", reveal: false }], "Open entry opens attachment");

  // Expired file card has no available attachment actions -> opens no empty sheet and does not claim contextmenu.
  const expiredCard = document.querySelector('#m-m-files .att-file[data-att="att-expired-zip"]');
  assert.ok(expiredCard, "expired .att-file rendered");
  const expiredPrevented = await fireContextMenu(expiredCard);
  assert.equal(expiredPrevented, false, "expired file with no actions does not claim contextmenu");
  assert.equal(menuIsOpen(), false, "expired file opens no empty sheet");

  // Failed upload file card -> Retry upload & Remove file; inner Remove file button excluded from long-press
  resetRecorders();
  const failedCard = document.querySelector('#m-m-failed-up .att-file[data-att="att-failed-up"]');
  assert.ok(failedCard, "failed upload .att-file rendered");
  await fireContextMenu(failedCard.querySelector(".att-n") || failedCard);
  assert.deepEqual(menuLabels(), ["Retry upload", "Remove file"], "failed upload offers Retry upload and Remove file");
  await act(async () => { closeMenu(); });

  const removeBtn = failedCard.querySelector("button.link");
  assert.ok(removeBtn, "inner Remove file button present");
  const removePrevented = await fireContextMenu(removeBtn);
  assert.equal(removePrevented, false, "inner button inside .att-file is not intercepted as file menu");
  assert.equal(menuIsOpen(), false);

  // File card under .att-media gets file menu; <video> itself does not.
  const mediaFileCard = document.querySelector('#m-m-media .att-file[data-att="att-media-mp4"]');
  assert.ok(mediaFileCard, ".att-file under .att-media rendered");
  await fireContextMenu(mediaFileCard);
  assert.deepEqual(menuLabels(), ["Download"], "file card under .att-media opens Download sheet");
  await act(async () => { closeMenu(); });

  const videoEl = document.querySelector("#m-m-media video");
  if (videoEl) {
    const vidPrevented = await fireContextMenu(videoEl);
    assert.equal(vidPrevented, false, "video player controls are not intercepted on Android");
    assert.equal(menuIsOpen(), false);
  }
});

test("§5 mobile.css disables callout/selection on message links & MessageInfo preview supports web link long-press", async () => {
  const mobileCss = readFileSync(path.join(repoRoot, "src/styles/mobile.css"), "utf8");
  assert.match(mobileCss, /a\.md-a[\s\S]*-webkit-touch-callout:\s*none/, "mobile.css sets -webkit-touch-callout: none on a.md-a");
  assert.match(mobileCss, /a\.oref[\s\S]*-webkit-touch-callout:\s*none/, "mobile.css sets -webkit-touch-callout: none on a.oref");
  assert.match(mobileCss, /a\.addr[\s\S]*-webkit-touch-callout:\s*none/, "mobile.css sets -webkit-touch-callout: none on a.addr");
  assert.match(mobileCss, /\.att-file[\s\S]*-webkit-touch-callout:\s*none/, "mobile.css sets -webkit-touch-callout: none on .att-file");

  // MessageInfo preview (mentionOpen={false})
  resetRecorders();
  currentPlatform = "android";
  await act(async () => {
    root.render(
      h(
        PlatformCtx.Provider,
        { value: "android" },
        h(MessageView, {
          m: sampleMessages[0],
          first: true,
          peerName: "Alpha Works",
          peerKind: "org",
          quoted: undefined,
          hover: false,
          mentionOpen: false,
          onReply: noop,
          onInfo: noop,
          onDelete: noop,
          onJump: noop,
          onOpenAddr: noop,
        }),
        h(CtxMenu),
        h(Toasts),
      ),
    );
  });
  await wait(40);
  const urlEl = document.querySelector("a.md-a");
  await fireTouchHold(urlEl, 500, { emitClick: true });
  assert.deepEqual(menuLabels(), ["Open link", "Copy link"], "MessageInfo preview offers Open link / Copy link on mobile long-press");
  assert.deepEqual(openedUrls, [], "lift click suppressed in MessageInfo preview");
  await act(async () => { closeMenu(); });
});

test("§6 controls: plain message text long-press still selects message on Android, and desktop right-click is unchanged", async () => {
  resetRecorders();
  await mountConversation("android");

  // Android plain text: contextmenu not claimed and opens no sheet (CT2).
  const plainText = document.querySelector("#m-m-plain .mtext") || document.querySelector("#m-m-plain .bubble");
  assert.ok(plainText, "plain message rendered");
  const prevented = await fireContextMenu(plainText);
  assert.equal(prevented, false, "plain message text contextmenu is not claimed on Android");
  assert.equal(menuIsOpen(), false, "plain message text opens no CtxMenu sheet");

  // Android plain text: 450ms touch hold still enters message selection mode.
  await fireTouchHold(plainText, 500, { emitClick: false });
  assert.equal(document.querySelector(".appbar.select .title")?.textContent, "1 selected", "plain message long-press still selects message");
  assert.equal(menuIsOpen(), false, "plain message selection does not open CtxMenu");

  // Desktop control: right-click on web URL & remote file still shows desktop popover + message actions.
  await mountConversation("desktop");
  const deskLink = document.querySelector("#m-m-links a.md-a");
  await fireContextMenu(deskLink);
  assert.ok(document.querySelector(".pop.ctx"), "desktop opens popover menu");
  assert.deepEqual(menuLabels().slice(0, 3), ["Open link", "Copy link", "Reply"], "desktop link menu leads with Open link, Copy link, Reply");
  await act(async () => { closeMenu(); });

  const deskFile = document.querySelector('#m-m-files .att-file[data-att="att-remote-pdf"]');
  await fireContextMenu(deskFile);
  assert.deepEqual(menuLabels().slice(0, 2), ["Download", "Reply"], "desktop remote file menu leads with Download, Reply");
  await act(async () => { closeMenu(); });
});

test("§7 real Android WebView 450-575ms lift: implicit-capture lift click on scrim or sheet item is shielded, next tap works immediately", async () => {
  resetRecorders();
  await mountConversation("android");

  const link = document.querySelector('#m-m-links a.md-a');
  assert.ok(link, "web URL rendered");

  // 1. Hold 500ms -> sheet mounts at 450ms -> pointerup fires on link (implicit touch capture, NOT scrim)
  //    -> synthesized lift click hit-tests directly onto div.sheet-scrim (no prior pointerdown/up on scrim).
  await act(async () => {
    link.dispatchEvent(new window.PointerEvent("pointerdown", {
      bubbles: true, cancelable: true, pointerId: 1, pointerType: "touch", isPrimary: true, clientX: 120, clientY: 220,
    }));
  });
  await wait(500);
  assert.equal(menuIsOpen(), true, "sheet opens at 450ms");
  const scrim1 = document.querySelector(".sheet-scrim");
  assert.ok(scrim1, "scrim mounted");
  await act(async () => {
    link.dispatchEvent(new window.PointerEvent("pointerup", {
      bubbles: true, cancelable: true, pointerId: 1, pointerType: "touch", isPrimary: true, clientX: 120, clientY: 220,
    }));
    scrim1.dispatchEvent(new window.MouseEvent("click", {
      bubbles: true, cancelable: true, detail: 1, clientX: 120, clientY: 220,
    }));
    await Promise.resolve();
  });
  await settle();
  assert.equal(menuIsOpen(), true, "implicit-capture lift click hitting .sheet-scrim must keep sheet open");
  assert.deepEqual(openedUrls, [], "lift click on scrim does not follow link");

  // 2. Same 500ms hold when link sits near bottom of viewport -> synthesized lift click lands directly on a .sheet menu item.
  await act(async () => { closeMenu(); });
  resetRecorders();
  await act(async () => {
    link.dispatchEvent(new window.PointerEvent("pointerdown", {
      bubbles: true, cancelable: true, pointerId: 2, pointerType: "touch", isPrimary: true, clientX: 120, clientY: 720,
    }));
  });
  await wait(500);
  const openBtn = pickItem("Open link");
  assert.ok(openBtn, "Open link item mounted");
  await act(async () => {
    link.dispatchEvent(new window.PointerEvent("pointerup", {
      bubbles: true, cancelable: true, pointerId: 2, pointerType: "touch", isPrimary: true, clientX: 120, clientY: 720,
    }));
    openBtn.dispatchEvent(new window.MouseEvent("click", {
      bubbles: true, cancelable: true, detail: 1, clientX: 120, clientY: 720,
    }));
    await Promise.resolve();
  });
  await settle();
  assert.equal(menuIsOpen(), true, "implicit-capture lift click hitting .sheet menu item must keep sheet open");
  assert.deepEqual(openedUrls, [], "implicit-capture lift click hitting Open link must NOT open URL");

  // 3. Multi-touch while holding: secondary finger down/up does not disarm primary hold's lift-click shield.
  await act(async () => { closeMenu(); });
  resetRecorders();
  await act(async () => {
    link.dispatchEvent(new window.PointerEvent("pointerdown", {
      bubbles: true, cancelable: true, pointerId: 3, pointerType: "touch", isPrimary: true, clientX: 120, clientY: 220,
    }));
  });
  await wait(500);
  const scrim3 = document.querySelector(".sheet-scrim");
  assert.ok(scrim3, "scrim mounted for multi-touch check");
  await act(async () => {
    document.body.dispatchEvent(new window.PointerEvent("pointerdown", {
      bubbles: true, cancelable: true, pointerId: 4, pointerType: "touch", isPrimary: false, clientX: 300, clientY: 400,
    }));
    document.body.dispatchEvent(new window.PointerEvent("pointerup", {
      bubbles: true, cancelable: true, pointerId: 4, pointerType: "touch", isPrimary: false, clientX: 300, clientY: 400,
    }));
    link.dispatchEvent(new window.PointerEvent("pointerup", {
      bubbles: true, cancelable: true, pointerId: 3, pointerType: "touch", isPrimary: true, clientX: 120, clientY: 220,
    }));
    scrim3.dispatchEvent(new window.MouseEvent("click", {
      bubbles: true, cancelable: true, detail: 1, clientX: 120, clientY: 220,
    }));
    await Promise.resolve();
  });
  await settle();
  assert.equal(menuIsOpen(), true, "secondary finger activity while holding must not disarm primary lift shield");

  // 4. After a 700ms hold where WebView emitted contextmenu (no lift click), an immediate genuine tap
  //    (pointerdown -> pointerup -> click within 20ms) on Copy link works on the very first tap.
  await act(async () => { closeMenu(); });
  resetRecorders();
  await act(async () => {
    link.dispatchEvent(new window.PointerEvent("pointerdown", {
      bubbles: true, cancelable: true, pointerId: 5, pointerType: "touch", isPrimary: true, clientX: 120, clientY: 220,
    }));
  });
  await wait(500);
  const scrim4 = document.querySelector(".sheet-scrim");
  await fireContextMenu(scrim4);
  await act(async () => {
    link.dispatchEvent(new window.PointerEvent("pointerup", {
      bubbles: true, cancelable: true, pointerId: 5, pointerType: "touch", isPrimary: true, clientX: 120, clientY: 220,
    }));
  });
  await wait(20);
  const copyBtn = pickItem("Copy link");
  assert.ok(copyBtn, "Copy link item present");
  await act(async () => {
    copyBtn.dispatchEvent(new window.PointerEvent("pointerdown", {
      bubbles: true, cancelable: true, pointerId: 6, pointerType: "touch", isPrimary: true, clientX: 120, clientY: 740,
    }));
    copyBtn.dispatchEvent(new window.PointerEvent("pointerup", {
      bubbles: true, cancelable: true, pointerId: 6, pointerType: "touch", isPrimary: true, clientX: 120, clientY: 740,
    }));
    copyBtn.dispatchEvent(new window.MouseEvent("click", {
      bubbles: true, cancelable: true, detail: 1, clientX: 120, clientY: 740,
    }));
    await Promise.resolve();
  });
  await wait(20);
  assert.equal(menuIsOpen(), false, "immediate genuine tap on Copy link executes and closes sheet");
  assert.deepEqual(copied, ["https://example.com/bare"], "immediate genuine tap copies exact URL");

  // 5. mobile.css disables text selection on .sheet-scrim and .sheet.
  const mobileCss = readFileSync(path.join(repoRoot, "src/styles/mobile.css"), "utf8");
  assert.match(mobileCss, /\.sheet-scrim\s*\{[^}]*user-select:\s*none/, "mobile.css sets user-select: none on .sheet-scrim");
  assert.match(mobileCss, /\.sheet\s*\{[^}]*user-select:\s*none/, "mobile.css sets user-select: none on .sheet");
});
