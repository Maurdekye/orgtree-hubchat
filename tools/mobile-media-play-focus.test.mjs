// Headless real-module jsdom tests for Hubchat mobile audio/video embed play focus & keep-alive
// (@ticket:orgtree/hubchat-mobile-pressing-play-on-an-audio-video-e):
// - Mounts REAL Conversation, MessageView, AttMedia, Composer, and lib/attMediaLifecycle in jsdom.
// - Part 1 (focus & keyboard isolation):
//   1. Tapping play/pause/seek/volume/fullscreen on <video> or <audio> clears stale composer textarea
//      focus on pointerdown/touchstart when the soft keyboard is closed so Android WebView never pops
//      the keyboard on GestureTap, and never calls textarea.focus().
//   2. When the soft keyboard IS already open (data-hc-ime="1" / data-keyboard="open"), tapping
//      <video>/<audio> does not blur mid-press on pointerdown (preventing layout jump from swallowing
//      the tap), and blurs on click/play once the tap lands.
//   3. Android swipe-to-reply / horizontal seek drag and selection taps on <video>, <audio>, and
//      .att-media never trigger reply() or focus the composer, while .att-file long-press still works.
//   4. Sending media on Android with the keyboard closed does not focus the composer textarea
//      (while keeping focus when the user was typing and preserving Desktop focus).
// - Part 2 (off-screen playing keep-alive):
//   5. Actively playing <video> and <audio> embeds stay mounted and keep src/playback when
//      IntersectionObserver reports isIntersecting: false (keyboard or scroll pushes them off screen).
//   6. Pausing or ending playback while off screen unloads src after debounce; scrolling back reloads
//      paused without autoplaying.
//   7. document.hidden and unmounting (chat switch / Conversation TRIM_AT -> TRIM_KEEP) still stop
//      and release a playing embed immediately.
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

const dom = new JSDOM('<!doctype html><html><body><div id="root"></div></body></html>', {
  url: "http://scratch.invalid/",
  pretendToBeVisual: true,
});
const { window } = dom;
const { document } = window;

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
if (typeof window.TouchEvent === "undefined") {
  class PolyfillTouchEvent extends window.UIEvent {
    constructor(type, init = {}) {
      super(type, init);
    }
  }
  Object.defineProperty(window, "TouchEvent", { value: PolyfillTouchEvent, configurable: true });
}
if (typeof window.ResizeObserver === "undefined") {
  window.ResizeObserver = class {
    observe() {}
    unobserve() {}
    disconnect() {}
  };
}

// Controllable IntersectionObserver registry so tests can push any .att-media card off/on screen.
const ioEntries = new Map();
window.IntersectionObserver = class FakeIntersectionObserver {
  constructor(cb) {
    this.cb = cb;
    this.targets = new Set();
  }
  observe(el) {
    this.targets.add(el);
    ioEntries.set(el, this);
    // Start visible on mount.
    this.cb([{ target: el, isIntersecting: true }]);
  }
  unobserve(el) {
    this.targets.delete(el);
    if (ioEntries.get(el) === this) ioEntries.delete(el);
  }
  disconnect() {
    for (const el of this.targets) {
      if (ioEntries.get(el) === this) ioEntries.delete(el);
    }
    this.targets.clear();
  }
  emit(el, isIntersecting) {
    this.cb([{ target: el, isIntersecting }]);
  }
};

function setCardInView(card, isIntersecting) {
  const obs = ioEntries.get(card);
  assert.ok(obs, "card must be observed by IntersectionObserver");
  obs.emit(card, isIntersecting);
}

// Instrument HTMLMediaElement so jsdom <video>/<audio> support play/pause/ended/load/canPlayType.
const mediaState = new WeakMap();
function getMediaRec(el) {
  let rec = mediaState.get(el);
  if (!rec) {
    rec = { paused: true, ended: false, pauseCalls: 0, loadCalls: 0, playCalls: 0 };
    mediaState.set(el, rec);
  }
  return rec;
}
window.HTMLMediaElement.prototype.canPlayType = function () {
  return "probably";
};
Object.defineProperty(window.HTMLMediaElement.prototype, "paused", {
  configurable: true,
  get() { return getMediaRec(this).paused; },
});
Object.defineProperty(window.HTMLMediaElement.prototype, "ended", {
  configurable: true,
  get() { return getMediaRec(this).ended; },
});
window.HTMLMediaElement.prototype.play = function () {
  const rec = getMediaRec(this);
  rec.playCalls += 1;
  rec.paused = false;
  rec.ended = false;
  this.dispatchEvent(new window.Event("play"));
  this.dispatchEvent(new window.Event("playing"));
  return Promise.resolve();
};
window.HTMLMediaElement.prototype.pause = function () {
  const rec = getMediaRec(this);
  rec.pauseCalls += 1;
  if (!rec.paused) {
    rec.paused = true;
    this.dispatchEvent(new window.Event("pause"));
  }
};
window.HTMLMediaElement.prototype.load = function () {
  const rec = getMediaRec(this);
  rec.loadCalls += 1;
  if (!this.hasAttribute("src")) {
    rec.paused = true;
  }
};

if (typeof window.matchMedia === "undefined") {
  window.matchMedia = () => ({ matches: false, media: "", addEventListener() {}, removeEventListener() {}, addListener() {}, removeListener() {} });
}
window.HTMLElement.prototype.scrollIntoView = function () {};
window.HTMLElement.prototype.scrollTo = function () {};

for (const k of [
  "window", "document", "navigator", "Element", "HTMLElement", "SVGElement",
  "HTMLInputElement", "HTMLTextAreaElement", "HTMLMediaElement", "HTMLVideoElement",
  "HTMLAudioElement", "Node", "localStorage", "sessionStorage",
  "location", "history", "Event", "UIEvent", "MouseEvent", "PointerEvent", "TouchEvent",
  "KeyboardEvent", "ClipboardEvent", "CustomEvent", "ResizeObserver", "IntersectionObserver",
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

Object.defineProperty(window.navigator, "clipboard", {
  configurable: true,
  value: { writeText: async () => {} },
});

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

const apiMod = loadModule(path.join(repoRoot, "src/api.ts"));
const { mockApi } = loadModule(path.join(repoRoot, "src/lib/mock.ts"));
const storeMod = loadModule(path.join(repoRoot, "src/lib/store.ts"));
const uiMod = loadModule(path.join(repoRoot, "src/components/ui.tsx"));
const { Conversation } = loadModule(path.join(repoRoot, "src/components/Conversation.tsx"));
const { CtxMenu } = loadModule(path.join(repoRoot, "src/components/CtxMenu.tsx"));
const { OFFSCREEN_RELEASE_MS } = loadModule(path.join(repoRoot, "src/lib/attMediaLifecycle.ts"));

const HUB_URL = "wss://hub-a.invalid";
const ME = "me.111111";
const PAT = "pat.222222";
const CONTACT = {
  address: PAT,
  kind: "person",
  org_name: "",
  username: "Pat",
  blurb: "",
  online: true,
  last_seen: null,
  hubs: [HUB_URL],
  picture: null,
};
const HUB = {
  url: HUB_URL,
  name: "Hub A",
  state: "connected",
  error: null,
  retry_at_ms: null,
  max_attachment_bytes: 1 << 30,
  features: ["v2"],
};

const MEDIA_MSGS = [
  {
    id: "m-video",
    peer: PAT,
    outgoing: false,
    hub: HUB_URL,
    body: "Watch this clip",
    kind: null,
    reply_to: null,
    created_at: "2026-12-15T12:00:00.000Z",
    sent_at: null,
    received_at: "2026-12-15T12:00:01.000Z",
    state: "received",
    fetched_at: null,
    delivered_at: null,
    read_at: null,
    error: null,
    seen: true,
    attachments: [{
      local_id: "att-vid",
      hub_id: "hub-vid",
      name: "clip.mp4",
      bytes: 1024 * 512,
      source: null,
      local_path: null,
      state: "remote",
      error: null,
      download: null,
    }],
  },
  {
    id: "m-audio",
    peer: PAT,
    outgoing: false,
    hub: HUB_URL,
    body: "Listen to this note",
    kind: null,
    reply_to: null,
    created_at: "2026-12-15T12:01:00.000Z",
    sent_at: null,
    received_at: "2026-12-15T12:01:01.000Z",
    state: "received",
    fetched_at: null,
    delivered_at: null,
    read_at: null,
    error: null,
    seen: true,
    attachments: [{
      local_id: "att-aud",
      hub_id: "hub-aud",
      name: "voice.mp3",
      bytes: 1024 * 128,
      source: null,
      local_path: null,
      state: "remote",
      error: null,
      download: null,
    }],
  },
];

let currentPlatform = "android";
let currentMsgs = MEDIA_MSGS;

Object.assign(apiMod.api, mockApi, {
  state: async () => ({
    ...(await mockApi.state()),
    me: { id: "me", address: ME, name: "Me", about: "" },
    hubs: [HUB],
    platform: currentPlatform,
    recovery_saved: true,
    file_background_hint: null,
  }),
  directory: async () => [CONTACT],
  chats: async () => [{ peer: PAT, last: currentMsgs[currentMsgs.length - 1], unread: 0 }],
  chat: async () => currentMsgs,
  message: async (id) => currentMsgs.find((m) => m.id === id) ?? null,
  picture: async () => null,
  transfers: async () => ({ rows: [], next: null }),
  onEvent: async () => () => {},
  openDm: async () => {},
  markRead: async () => {},
  draft: async () => "",
  setDraft: async () => {},
  setDraftCaptures: async () => {},
  draftAnswers: async () => ({ replies: [], picks: {} }),
  setDraftAnswers: async () => {},
  cardAnswers: async () => [],
  setupStatus: async () => null,
  sendRoute: async () => ({ pinned: null, automatic: HUB_URL, next: HUB_URL, hubs: [] }),
  loadOlder: async () => ({ added: 0, more: [], unreachable: [] }),
  composing: async () => {},
  send: async (req) => ({
    id: "sent-" + Date.now(),
    peer: req.peer,
    outgoing: true,
    hub: HUB_URL,
    body: req.body || "",
    kind: req.kind ?? null,
    reply_to: req.reply_to ?? null,
    created_at: new Date().toISOString(),
    sent_at: new Date().toISOString(),
    received_at: null,
    state: "sent",
    fetched_at: null,
    delivered_at: null,
    read_at: null,
    error: null,
    seen: true,
    attachments: [],
  }),
  mediaUrl: (m, lid) => `http://hcmedia.localhost/${encodeURIComponent(m)}%2F${encodeURIComponent(lid)}`,
});

const sleep = (ms) => new Promise((r) => realSetTimeout(r, ms));

let root = null;
async function mountConversation(platform = "android", msgs = MEDIA_MSGS) {
  currentPlatform = platform;
  currentMsgs = msgs;
  delete document.documentElement.dataset.hcIme;
  delete document.documentElement.dataset.keyboard;
  if (root) {
    await act(async () => { root.unmount(); });
  }
  await storeMod.startStore();
  const host = document.getElementById("root");
  host.innerHTML = "";
  root = createRoot(host);
  await act(async () => {
    root.render(
      h(uiMod.WebCtx.Provider, { value: false },
        h(uiMod.PlatformCtx.Provider, { value: platform },
          h(uiMod.OsCtx.Provider, { value: platform === "android" ? "android" : "windows" },
            h(Conversation, {
              peer: PAT,
              onBack() {},
              onInfo() {},
              onOpenAddr() {},
              onContact() {},
            }),
            h(CtxMenu, null),
          ),
        ),
      ),
    );
  });
  await act(async () => { await sleep(30); });
  return {
    textarea: () => document.querySelector(".composer textarea"),
    sendBtn: () => document.querySelector(".composer .sendbtn"),
    videoCard: () => document.querySelector('.att-media[data-att="att-vid"]'),
    audioCard: () => document.querySelector('.att-media[data-att="att-aud"]'),
    videoEl: () => document.querySelector('.att-media[data-att="att-vid"] video'),
    audioEl: () => document.querySelector('.att-media[data-att="att-aud"] audio'),
  };
}

test.after(async () => {
  if (root) {
    await act(async () => { root.unmount(); });
    root = null;
  }
  clearAllTrackedTimers();
});

test("Part 1a: tapping play on audio or video blurs stale composer focus BEFORE click when keyboard is closed", async () => {
  const view = await mountConversation("android");
  const ta = view.textarea();
  const video = view.videoEl();
  const audio = view.audioEl();
  assert.ok(ta && video && audio, "composer textarea, video, and audio must mount");

  for (const [label, media] of [["video", video], ["audio", audio]]) {
    // Simulate stale focus left on composer textarea after dismissing Android soft keyboard (hcIme unset).
    ta.focus();
    assert.equal(document.activeElement, ta, `${label}: setup puts stale focus on composer textarea`);

    let focusCalls = 0;
    const origFocus = ta.focus.bind(ta);
    ta.focus = (...args) => { focusCalls++; return origFocus(...args); };

    try {
      await act(async () => {
        media.dispatchEvent(new window.TouchEvent("touchstart", { bubbles: true, cancelable: true }));
        media.dispatchEvent(new window.PointerEvent("pointerdown", { bubbles: true, cancelable: true, pointerType: "touch" }));
      });
      assert.notEqual(
        document.activeElement,
        ta,
        `${label}: stale composer focus must clear on touchstart/pointerdown before Android GestureTap opens keyboard`,
      );

      await act(async () => {
        media.dispatchEvent(new window.PointerEvent("pointerup", { bubbles: true, cancelable: true, pointerType: "touch" }));
        media.dispatchEvent(new window.MouseEvent("click", { bubbles: true, cancelable: true }));
        await media.play();
      });
      assert.notEqual(document.activeElement, ta, `${label}: composer stays unfocused after play`);
      assert.equal(focusCalls, 0, `${label}: tapping play must never call composer.focus()`);
    } finally {
      ta.focus = origFocus;
    }
  }
});

test("Part 1b: when soft keyboard IS open, tapping media does not blur mid-press on pointerdown, and blurs on click/play", async () => {
  const view = await mountConversation("android");
  const ta = view.textarea();
  const audio = view.audioEl();
  assert.ok(ta && audio);

  document.documentElement.dataset.hcIme = "1";
  ta.focus();
  assert.equal(document.activeElement, ta);

  await act(async () => {
    audio.dispatchEvent(new window.TouchEvent("touchstart", { bubbles: true, cancelable: true }));
    audio.dispatchEvent(new window.PointerEvent("pointerdown", { bubbles: true, cancelable: true, pointerType: "touch" }));
  });
  assert.equal(
    document.activeElement,
    ta,
    "must not blur mid-press while Android IME is open so layout shift cannot swallow the play tap",
  );

  await act(async () => {
    audio.dispatchEvent(new window.PointerEvent("pointerup", { bubbles: true, cancelable: true, pointerType: "touch" }));
    audio.dispatchEvent(new window.MouseEvent("click", { bubbles: true, cancelable: true }));
    await audio.play();
  });
  assert.notEqual(document.activeElement, ta, "must blur composer once play tap lands");
  delete document.documentElement.dataset.hcIme;
});

test("Part 1c: horizontal seek drag on .att-media / video / audio never triggers Android swipe-to-reply composer focus", async () => {
  const view = await mountConversation("android");
  const ta = view.textarea();
  const card = view.audioCard();
  const audio = view.audioEl();
  const video = view.videoEl();
  assert.ok(ta && card && audio && video);

  ta.blur();
  let focusCalls = 0;
  const origFocus = ta.focus.bind(ta);
  ta.focus = (...args) => { focusCalls++; return origFocus(...args); };

  try {
    for (const target of [audio, video, card]) {
      await act(async () => {
        target.dispatchEvent(new window.PointerEvent("pointerdown", { bubbles: true, cancelable: true, clientX: 20, clientY: 100, pointerType: "touch" }));
        target.dispatchEvent(new window.PointerEvent("pointermove", { bubbles: true, cancelable: true, clientX: 110, clientY: 100, pointerType: "touch" }));
        target.dispatchEvent(new window.PointerEvent("pointerup", { bubbles: true, cancelable: true, clientX: 110, clientY: 100, pointerType: "touch" }));
      });
    }
    assert.equal(focusCalls, 0, "dragging horizontally on .att-media, audio, or video must not trigger swipe-to-reply focus");
    assert.equal(document.querySelector(".replybar"), null, "no reply bar opened from media drag");
  } finally {
    ta.focus = origFocus;
  }
});

test("Part 1d: desktop tapping play also clears composer focus without focusing composer", async () => {
  const view = await mountConversation("desktop");
  const ta = view.textarea();
  const video = view.videoEl();
  assert.ok(ta && video);

  ta.focus();
  await act(async () => {
    video.dispatchEvent(new window.PointerEvent("pointerdown", { bubbles: true, cancelable: true, pointerType: "mouse" }));
    video.dispatchEvent(new window.MouseEvent("click", { bubbles: true, cancelable: true }));
    await video.play();
  });
  assert.notEqual(document.activeElement, ta, "desktop media control click clears composer focus");
});

test("Part 2a: mounted playing <video> and <audio> stay alive when pushed off screen by keyboard or scroll", async () => {
  const view = await mountConversation("android");
  const vCard = view.videoCard();
  const aCard = view.audioCard();
  const video = view.videoEl();
  const audio = view.audioEl();
  assert.ok(vCard && aCard && video && audio);
  assert.ok(video.getAttribute("src"), "video loaded initial src while on screen");
  assert.ok(audio.getAttribute("src"), "audio loaded initial src while on screen");

  // Start playing both embeds.
  await act(async () => {
    await video.play();
    await audio.play();
  });
  const vRec = getMediaRec(video);
  const aRec = getMediaRec(audio);
  const vPauseBefore = vRec.pauseCalls;
  const aPauseBefore = aRec.pauseCalls;

  // Keyboard or scroll pushes both cards off screen.
  await act(async () => {
    setCardInView(vCard, false);
    setCardInView(aCard, false);
  });
  // Wait comfortably past OFFSCREEN_RELEASE_MS (250ms).
  await act(async () => { await sleep(OFFSCREEN_RELEASE_MS + 180); });

  assert.equal(video.paused, false, "playing video must keep playing when pushed off screen");
  assert.ok(video.getAttribute("src"), "playing video must retain src off screen");
  assert.equal(vRec.pauseCalls, vPauseBefore, "playing video must not have pause() called off screen");

  assert.equal(audio.paused, false, "playing audio must keep playing when pushed off screen");
  assert.ok(audio.getAttribute("src"), "playing audio must retain src off screen");
  assert.equal(aRec.pauseCalls, aPauseBefore, "playing audio must not have pause() called off screen");

  // Pause video while off screen, and end audio while off screen -> both unload cleanly after debounce.
  await act(async () => {
    video.pause();
    aRec.ended = true;
    audio.dispatchEvent(new window.Event("ended"));
  });
  await act(async () => { await sleep(OFFSCREEN_RELEASE_MS + 120); });

  assert.equal(video.getAttribute("src"), null, "paused off-screen video unloads src after debounce");
  assert.equal(audio.getAttribute("src"), null, "ended off-screen audio unloads src after debounce");

  // Scroll both back into view -> src reloads paused (never autoplays).
  await act(async () => {
    setCardInView(vCard, true);
    setCardInView(aCard, true);
  });
  assert.ok(video.getAttribute("src"), "video reloads src when scrolled back into view");
  assert.equal(video.paused, true, "reloaded video stays paused");
  assert.ok(audio.getAttribute("src"), "audio reloads src when scrolled back into view");
  assert.equal(audio.paused, true, "reloaded audio stays paused");
});

test("Part 2b: playing embed still releases immediately on document.hidden and on unmount (chat switch / far trim)", async () => {
  const view = await mountConversation("android");
  const aCard = view.audioCard();
  const audio = view.audioEl();
  assert.ok(aCard && audio);

  await act(async () => {
    await audio.play();
    setCardInView(aCard, false);
  });
  assert.ok(audio.getAttribute("src"), "playing audio stays alive off screen");

  // App goes to background / window hidden -> immediate release.
  Object.defineProperty(document, "hidden", { configurable: true, get: () => true });
  await act(async () => {
    document.dispatchEvent(new window.Event("visibilitychange"));
  });
  assert.equal(audio.getAttribute("src"), null, "document.hidden immediately unloads playing embed");
  assert.equal(audio.paused, true, "document.hidden immediately pauses playing embed");

  // Restore visible, return on screen, start playing again, scroll off screen, then unmount chat.
  delete document.hidden;
  await act(async () => {
    document.dispatchEvent(new window.Event("visibilitychange"));
    setCardInView(aCard, true);
  });
  await act(async () => {
    await audio.play();
    setCardInView(aCard, false);
  });
  assert.ok(audio.getAttribute("src"), "playing audio stays alive off screen again");

  await act(async () => {
    root.unmount();
    root = null;
  });
  assert.equal(audio.getAttribute("src"), null, "unmounting conversation immediately releases playing embed");
  assert.equal(audio.paused, true, "unmounting conversation immediately pauses playing embed");
});

test("Part 1e: Android Send with unfocused composer does not summon composer focus, while active typing and Desktop keep focus", async () => {
  // Android: composer textarea is NOT focused (e.g. user picked a reply/attachment with keyboard closed)
  const view = await mountConversation("android");
  const ta = view.textarea();
  const sendBtn = view.sendBtn();
  assert.ok(ta && sendBtn);

  // Set draft text programmatically without focusing composer (simulates sending a non-typed draft / attachment).
  const setter = Object.getOwnPropertyDescriptor(window.HTMLTextAreaElement.prototype, "value").set;
  await act(async () => {
    setter.call(ta, "clip ready");
    ta.dispatchEvent(new window.Event("input", { bubbles: true }));
  });
  ta.blur();
  assert.notEqual(document.activeElement, ta);

  let focusCalls = 0;
  const origFocus = ta.focus.bind(ta);
  ta.focus = (...args) => { focusCalls++; return origFocus(...args); };
  try {
    await act(async () => {
      sendBtn.click();
    });
    assert.equal(focusCalls, 0, "Android Send while composer was unfocused must not summon keyboard focus");
  } finally {
    ta.focus = origFocus;
  }

  // Android: when textarea WAS already focused (user actively typing), Send keeps focus.
  await act(async () => {
    ta.focus();
    setter.call(ta, "typed message");
    ta.dispatchEvent(new window.Event("input", { bubbles: true }));
  });
  await act(async () => {
    sendBtn.click();
  });
  assert.equal(document.activeElement, ta, "Android Send while typing keeps composer focus");

  // Desktop: Send always returns focus to composer.
  const desk = await mountConversation("desktop");
  const dTa = desk.textarea();
  const dSend = desk.sendBtn();
  await act(async () => {
    setter.call(dTa, "desktop msg");
    dTa.dispatchEvent(new window.Event("input", { bubbles: true }));
  });
  dTa.blur();
  await act(async () => {
    dSend.click();
  });
  assert.equal(document.activeElement, dTa, "Desktop Send keeps focusing composer");
});
