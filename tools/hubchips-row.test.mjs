// Mounted renderer node test for contact-row name-first hub-chip layout (Directory.tsx ContactRow + HubChips.tsx +
// lib/hubchips.ts): verifies that display names win over hub chips across desktop Feed info / narrow Directory and
// Android narrow rows — collapsing chips to "+N" (N = total hubs, hoverable/tappable for the full hub list) and then
// hiding chips completely before the display name truncates.
//   node --test tools/hubchips-row.test.mjs
import test from "node:test";
import assert from "node:assert/strict";
import { createRequire } from "node:module";
import { existsSync, readFileSync } from "node:fs";
import path from "node:path";
import vm from "node:vm";

const repoRoot = process.cwd();
const hubDepRoot =
  process.env.HUBCHAT_DEPENDENCY_ROOT ||
  (existsSync(path.join(repoRoot, "node_modules")) ? repoRoot : "S:/orgtree/orgtree/.worktrees/orgtree-hubchat");
const domDepRoot =
  process.env.HUBCHAT_DOM_DEPENDENCY_ROOT ||
  (existsSync(path.join(repoRoot, "node_modules/jsdom")) ? repoRoot : "S:/orgtree/orgtree");

const hubReq = createRequire(path.resolve(hubDepRoot, "package.json"));
const domReq = createRequire(path.resolve(domDepRoot, "package.json"));
const ts = hubReq("typescript");
const { JSDOM } = domReq("jsdom");

const dom = new JSDOM('<!doctype html><html><body><div id="root"></div></body></html>', {
  url: "http://scratch.invalid/",
  pretendToBeVisual: true,
});
const { window } = dom;
const { document } = window;

// Track ResizeObserver instances so tests can resize a row and trigger synchronous observers.
const observers = new Set();
class MockResizeObserver {
  constructor(cb) {
    this._cb = cb;
    this._targets = new Set();
    observers.add(this);
  }
  observe(el) {
    this._targets.add(el);
  }
  unobserve(el) {
    this._targets.delete(el);
  }
  disconnect() {
    this._targets.clear();
    observers.delete(this);
  }
  fire() {
    if (this._targets.size) this._cb([...this._targets].map((target) => ({ target })), this);
  }
}
window.ResizeObserver = MockResizeObserver;

// Realistic font-metric simulator matching Hubchat's desktop/Android fonts (Cascadia Mono 11px ~6.45px/ch,
// Segoe UI 14px 600 ~6.8px/char, 12px presence ~5.4px/char).
function measureTextPx(text, font) {
  const s = String(text ?? "");
  const sizeM = /(\d+(?:\.\d+)?)px/.exec(String(font || ""));
  const px = sizeM ? parseFloat(sizeM[1]) : 14;
  const mono = /mono|consolas|courier|cascadia/i.test(String(font || ""));
  const factor = mono ? 0.586 : /600|700|bold/i.test(String(font || "")) ? 0.486 : 0.455;
  return s.length * px * factor;
}

const origGetContext = window.HTMLCanvasElement.prototype.getContext;
window.HTMLCanvasElement.prototype.getContext = function (type, ...args) {
  if (type === "2d") {
    const ctx = {
      font: '14px "Segoe UI", sans-serif',
      measureText(str) {
        return { width: measureTextPx(str, ctx.font) };
      },
    };
    return ctx;
  }
  return origGetContext ? origGetContext.call(this, type, ...args) : null;
};

// Per-row simulated layout metrics, shared with element getters so real DOM measurements read the simulated width.
let currentPlatform = "desktop";
const rowWidths = new WeakMap();

function findRow(el) {
  let cur = el;
  while (cur && cur.nodeType === 1) {
    if (cur.classList?.contains("dir-row")) return cur;
    cur = cur.parentElement;
  }
  return null;
}

function rowWidthOf(el) {
  const row = findRow(el);
  return row && rowWidths.has(row) ? rowWidths.get(row) : 311;
}

function chipMinWidth(text, platform) {
  const chars = [...text];
  const chrome = 18; // 8px*2 padding + 1px*2 border
  const ch = measureTextPx("0", '11px "Cascadia Mono", Consolas, monospace');
  if (text.startsWith("+")) {
    const w = chrome + measureTextPx(text, '11px "Cascadia Mono", Consolas, monospace');
    return platform === "android" ? Math.max(32, w) : w;
  }
  if (chars.length <= 6) return chrome + measureTextPx(text, '11px "Cascadia Mono", Consolas, monospace');
  return chrome + measureTextPx(chars.slice(0, 5).join(""), '11px "Cascadia Mono", Consolas, monospace') + ch + 11;
}

function nameWidthOf(nm, platform) {
  const font = platform === "android" ? '600 15.5px "Segoe UI", sans-serif' : '600 14px "Segoe UI", sans-serif';
  return measureTextPx(nm.textContent || "", font);
}

function presenceNaturalWidth(rEl, platform) {
  const font = platform === "android" ? '12.5px "Segoe UI", sans-serif' : '12px "Segoe UI", sans-serif';
  return measureTextPx(rEl.textContent || "", font);
}

function elemWidth(el) {
  if (!el || el.nodeType !== 1) return 0;
  const cls = el.classList;
  const plat = currentPlatform;
  if (cls.contains("dir-row")) return rowWidthOf(el);
  if (cls.contains("av")) return plat === "android" ? 44 : 40;
  if (cls.contains("pick-mark")) return 22;
  if (cls.contains("crow-kind")) return plat === "android" ? 15 : 14;
  if (cls.contains("nm")) return nameWidthOf(el, plat);
  if (cls.contains("r")) return presenceNaturalWidth(el, plat);
  if (cls.contains("t")) {
    const row = findRow(el);
    if (!row) return 0;
    const rw = rowWidthOf(row);
    const pad = plat === "android" ? 40 : 20;
    const gap = plat === "android" ? 14 : 12;
    const av = plat === "android" ? 44 : 40;
    const hasPick = !!row.querySelector(".pick-mark");
    const rEl = row.querySelector(".r");
    const rNat = rEl ? presenceNaturalWidth(rEl, plat) : 0;
    const rUsed = Math.min(rNat, plat === "android" ? 88 : 80);
    if (plat === "android") {
      const gaps = hasPick ? 3 : 2;
      return Math.max(0, rw - pad - av - rUsed - (hasPick ? 22 : 0) - gaps * gap);
    }
    const via = row.querySelector(".via");
    const viaMin = via ? viaMinWidth(via, plat) : 0;
    const gaps = (via ? 3 : 2) + (hasPick ? 1 : 0);
    return Math.max(0, rw - pad - av - rUsed - (hasPick ? 22 : 0) - viaMin - gaps * gap);
  }
  if (cls.contains("via")) {
    if (plat === "android") {
      const t = el.parentElement;
      return t ? elemWidth(t) : 0;
    }
    return viaMinWidth(el, plat);
  }
  if (cls.contains("hubchip")) return chipMinWidth(el.textContent || "", plat);
  return 0;
}

function viaMinWidth(via, platform) {
  const named = [...via.querySelectorAll(".hubchip:not(.more)")];
  const more = via.querySelector(".hubchip.more");
  if (!named.length && !more) return 0;
  if (!named.length && more) return chipMinWidth(more.textContent || "", platform);
  if (named.length === 1 && !more) return chipMinWidth(named[0].textContent || "", platform);
  if (named.length === 2 && !more) {
    return Math.max(chipMinWidth(named[0].textContent || "", platform), chipMinWidth(named[1].textContent || "", platform));
  }
  return chipMinWidth(named[0].textContent || "", platform) + 4 + chipMinWidth(more.textContent || "", platform);
}

Object.defineProperties(window.HTMLElement.prototype, {
  clientWidth: { configurable: true, get() { return Math.round(elemWidth(this)); } },
  offsetWidth: { configurable: true, get() { return Math.round(elemWidth(this)); } },
  scrollWidth: { configurable: true, get() { return Math.ceil(elemWidth(this)); } },
});
window.HTMLElement.prototype.getBoundingClientRect = function () {
  const w = elemWidth(this);
  return { left: 10, top: 10, right: 10 + w, bottom: 32, width: w, height: 22, x: 10, y: 10, toJSON() { return this; } };
};
window.Range.prototype.getBoundingClientRect = function () {
  const c = this.commonAncestorContainer;
  const el = c?.nodeType === 1 ? c : c?.parentElement;
  const w = el ? elemWidth(el) : 0;
  return { left: 0, top: 0, right: w, bottom: 18, width: w, height: 18, x: 0, y: 0, toJSON() { return this; } };
};

const origGetComputedStyle = window.getComputedStyle.bind(window);
window.getComputedStyle = function (el, pseudo) {
  const base = origGetComputedStyle(el, pseudo);
  const cls = el?.classList;
  const plat = currentPlatform;
  const overrides = {};
  if (cls?.contains("dir-row")) {
    overrides.paddingLeft = plat === "android" ? "20px" : "10px";
    overrides.paddingRight = plat === "android" ? "20px" : "10px";
    overrides.columnGap = plat === "android" ? "14px" : "12px";
  } else if (cls?.contains("t1")) {
    overrides.columnGap = plat === "android" ? "6px" : "8px";
    overrides.font = plat === "android" ? '600 15.5px "Segoe UI", sans-serif' : '600 14px "Segoe UI", sans-serif';
  } else if (cls?.contains("nm")) {
    overrides.font = plat === "android" ? '600 15.5px "Segoe UI", sans-serif' : '600 14px "Segoe UI", sans-serif';
  } else if (cls?.contains("t2")) {
    overrides.fontFamily = '"Cascadia Mono", Consolas, monospace';
    overrides.fontSize = plat === "android" ? "12.5px" : "12px";
  } else if (cls?.contains("r")) {
    overrides.font = plat === "android" ? '12.5px "Segoe UI", sans-serif' : '12px "Segoe UI", sans-serif';
    overrides.fontSize = plat === "android" ? "12.5px" : "12px";
  } else if (cls?.contains("via")) {
    overrides.columnGap = "4px";
  }
  return new Proxy(base, {
    get(target, prop) {
      if (prop in overrides) return overrides[prop];
      if (prop === "getPropertyValue") {
        return (k) => (k === "--mono" ? '"Cascadia Mono", Consolas, monospace' : target.getPropertyValue(k));
      }
      const v = target[prop];
      return typeof v === "function" ? v.bind(target) : v;
    },
  });
};

for (const k of [
  "window", "document", "navigator", "Element", "HTMLElement", "SVGElement",
  "Node", "Event", "MouseEvent", "KeyboardEvent", "FocusEvent", "Range",
  "ResizeObserver", "getComputedStyle", "requestAnimationFrame", "cancelAnimationFrame",
  "HTMLCanvasElement",
]) {
  if (window[k] !== undefined) {
    Object.defineProperty(globalThis, k, { value: window[k], configurable: true, writable: true });
  }
}

const React = hubReq("react");
const ReactDOM = hubReq("react-dom");
const ReactDOMClient = hubReq("react-dom/client");
const jsxRuntime = hubReq("react/jsx-runtime");
globalThis.IS_REACT_ACT_ENVIRONMENT = true;
const { act } = React;

// Transpile and load REAL Directory.tsx, HubChips.tsx, lib/hubchips.ts, lib/peers.ts (and pure deps).
const moduleCache = new Map();
const PlatformCtx = React.createContext("desktop");

function resolveLocal(fromFile, spec) {
  const base = path.resolve(path.dirname(fromFile), spec);
  for (const cand of [base, base + ".ts", base + ".tsx", base + ".js", base + ".mjs"]) {
    if (existsSync(cand)) return cand;
  }
  return null;
}

const realSrcRoots = new Set([
  path.resolve(repoRoot, "src/components/Directory.tsx"),
  path.resolve(repoRoot, "src/components/HubChips.tsx"),
  path.resolve(repoRoot, "src/lib/hubchips.ts"),
  path.resolve(repoRoot, "src/lib/useHubChipsFit.ts"),
  path.resolve(repoRoot, "src/lib/peers.ts"),
  path.resolve(repoRoot, "src/lib/sendLimit.ts"),
  path.resolve(repoRoot, "src/lib/lastseen.ts"),
  path.resolve(repoRoot, "src/lib/lockdown.ts"),
  path.resolve(repoRoot, "src/lib/kinds.ts"),
  path.resolve(repoRoot, "src/lib/format.ts"),
]);

function makeStubs() {
  const Icon = ({ name }) => React.createElement("svg", { className: "ic", "data-icon": name });
  return {
    api: { api: {} },
    icons: { Icon },
    directoryFeeds: { dirFeedRows: () => [], feedsCountLine: () => "", mergeFeedHits: (a) => a, unansweredFeedHubs: () => [] },
    store: { useSnap: () => ({ directory: [], feeds: [], state: { hubs: [] } }) },
    HubHelp: { useBackCloses: () => {}, HubHelpLink: () => null },
    HubsAway: { HubsAway: () => null },
    ChatList: { chatMenu: () => {} },
    NewChat: { FeedHitRow: () => null, openFeedHit: () => {} },
    threads: { heldHubs: () => ({ next: null, hubs: [] }) },
    images: { isImage: () => false },
    media: { isVoiceNote: () => false, VOICE_NOTE: "Voice note" },
    md: { plain: (s) => s },
    feedRefs: { feedsAsText: (s) => s },
    translation: { translatedText: (s) => s },
    forward: { forwardPreview: () => "" },
    secureHubs: { tokenRequiredStatusText: () => "" },
    ui: {
      PlatformCtx,
      usePlatform: () => React.useContext(PlatformCtx),
      Addr: ({ a }) => React.createElement("span", { className: "addr" }, a),
      KindGlyph: ({ kind }) =>
        kind === "person" ? null : React.createElement("span", { className: "crow-kind k-" + kind }, React.createElement(Icon, { name: kind })),
      PeerAvatar: ({ size }) => React.createElement("span", { className: "av s" + size }),
      pressKeys: (fn) => (e) => { if (e.key === "Enter" || e.key === " ") fn(); },
      Modal: ({ children }) => React.createElement("div", { className: "modal" }, children),
      ModalHead: () => null,
      useSeenTick: () => {},
    },
  };
}
const stubs = makeStubs();

function loadModule(filePath) {
  const abs = path.resolve(filePath);
  if (moduleCache.has(abs)) return moduleCache.get(abs);
  const src = readFileSync(abs, "utf8");
  const { outputText } = ts.transpileModule(src, {
    fileName: abs,
    compilerOptions: {
      module: ts.ModuleKind.CommonJS,
      target: ts.ScriptTarget.ES2022,
      jsx: ts.JsxEmit.ReactJSX,
      esModuleInterop: true,
    },
  });
  const mod = { exports: {} };
  moduleCache.set(abs, mod.exports);
  const localReq = (spec) => {
    if (spec === "react") return React;
    if (spec === "react-dom") return ReactDOM;
    if (spec === "react/jsx-runtime") return jsxRuntime;
    const resolved = resolveLocal(abs, spec);
    if (resolved && realSrcRoots.has(resolved)) return loadModule(resolved);
    const stem = path.basename(spec).replace(/\.(?:tsx?|mjs|js)$/, "");
    if (stem in stubs) return stubs[stem];
    throw new Error(`Unexpected import ${spec} from ${abs}`);
  };
  vm.runInThisContext(`(function(exports, require, module, __filename, __dirname){\n${outputText}\n})`, { filename: abs })(
    mod.exports,
    localReq,
    mod,
    abs,
    path.dirname(abs),
  );
  moduleCache.set(abs, mod.exports);
  return mod.exports;
}

const { ContactRow } = loadModule(path.join(repoRoot, "src/components/Directory.tsx"));

const H = [
  "wss://riverbend-net.invalid",
  "wss://meadowlark-hub.invalid",
  "wss://pine-hub.invalid",
  "wss://aspen-public.invalid",
];
const HUBS = [
  { url: H[0], name: "riverbend-net", state: "connected", features: ["v2", "last_active"] },
  { url: H[1], name: "meadowlark-hub", state: "connected", features: ["v2", "last_active"] },
  { url: H[2], name: "pine-hub", state: "offline", features: ["v2", "last_active"] },
  { url: H[3], name: "Aspen Public Hub", state: "connected", features: ["v2", "last_active"] },
];

const now = Date.now();
const mkContact = (address, name, kind, on, extra = {}) => ({
  address,
  kind,
  org_name: kind === "org" ? name : "",
  username: kind === "org" ? "" : name,
  blurb: "",
  online: true,
  busy: false,
  active: false,
  active_at: null,
  active_hub: H[0],
  last_seen: null,
  hubs: on,
  picture: null,
  ...extra,
});

function mountRow({ contact, platform = "desktop", rowWidth = 311, pick, onOpen = () => {} }) {
  currentPlatform = platform;
  const host = document.createElement("div");
  document.body.appendChild(host);
  const root = ReactDOMClient.createRoot(host);
  const render = () =>
    act(() => {
      root.render(
        React.createElement(
          PlatformCtx.Provider,
          { value: platform },
          React.createElement(ContactRow, { c: contact, hubs: HUBS, onOpen, pick }),
        ),
      );
    });
  render();
  const row = host.querySelector(".dir-row");
  assert.ok(row, "ContactRow rendered .dir-row");
  rowWidths.set(row, rowWidth);
  act(() => {
    for (const o of [...observers]) o.fire();
  });
  return {
    host,
    row,
    resize(newWidth) {
      rowWidths.set(row, newWidth);
      act(() => {
        for (const o of [...observers]) o.fire();
      });
    },
    chips() {
      return [...row.querySelectorAll(".via .hubchip:not(.more)")].map((e) => e.textContent);
    },
    more() {
      return row.querySelector(".via .hubchip.more");
    },
    hasVia() {
      return !!row.querySelector(".via");
    },
    // Compute the exact horizontal space left for .nm after reserving rendered .via (including its flex gap), avatar,
    // presence column, and kind glyph — verifying that rendered chips never steal width from the display name.
    nameBudget() {
      const pad = platform === "android" ? 40 : 20;
      const gap = platform === "android" ? 14 : 12;
      const av = platform === "android" ? 44 : 40;
      const glyph = row.querySelector(".crow-kind") ? (platform === "android" ? 15 + 6 : 14 + 8) : 0;
      const rEl = row.querySelector(".r");
      const rUsed = Math.min(presenceNaturalWidth(rEl, platform), platform === "android" ? 88 : 80);
      const via = row.querySelector(".via");
      const viaMin = platform === "desktop" && via ? viaMinWidth(via, platform) : 0;
      const gaps = (platform === "desktop" && via ? 3 : 2) + (pick ? 1 : 0);
      const pickW = pick ? 22 : 0;
      return rowWidthOf(row) - pad - av - rUsed - pickW - viaMin - gaps * gap - glyph;
    },
    naturalName() {
      return nameWidthOf(row.querySelector(".t1 .nm"), platform);
    },
    unmount() {
      act(() => root.unmount());
      host.remove();
    },
  };
}

test("screenshot width (~210 px name+chips+presence): 9-char name with 4 hubs keeps full name and collapses chips to +4 or hidden", () => {
  // 311 px Feed info row (291 px inner - 40 avatar - 36 gaps = 215 px for name+chips+presence; ~135 px for name+chips
  // beside "online · last seen 5 min ago"), plus a 210 px name+chips case with 4 hubs.
  const c = mkContact("northstar.445566", "Northstar", "org", H, {
    active_at: new Date(now - 5 * 60_000).toISOString(),
  });
  const opened = [];
  const m = mountRow({ contact: c, platform: "desktop", rowWidth: 311, onOpen: (a) => opened.push(a) });
  try {
    assert.equal(m.row.querySelector(".t1 .nm")?.textContent, "Northstar");
    assert.deepEqual(m.chips(), [], "named hub chip must yield so 9-char name stays whole");
    const more = m.more();
    assert.ok(more === null || more.textContent === "+4", `expected +4 or hidden, got ${more?.textContent}`);
    assert.ok(m.nameBudget() >= m.naturalName(), `name budget ${m.nameBudget()} must fit full name ${m.naturalName()}`);
    if (more) {
      act(() => {
        more.dispatchEvent(new window.MouseEvent("mouseover", { bubbles: true, relatedTarget: document.body }));
      });
      const items = [...document.querySelectorAll(".hubs-pop .hubs-all li")].map((li) => ({
        name: li.querySelector(".hn")?.textContent,
        stale: li.classList.contains("stale"),
      }));
      assert.deepEqual(items, [
        { name: "riverbend-net", stale: false },
        { name: "meadowlark-hub", stale: false },
        { name: "pine-hub", stale: true },
        { name: "Aspen Public Hub", stale: false },
      ], "hovering +4 shows all 4 hubs in order with offline hub marked");
      act(() => { more.click(); });
      assert.deepEqual(opened, [], "clicking +4 must not open the chat");
      act(() => {
        more.dispatchEvent(new window.MouseEvent("mouseout", { bubbles: true, relatedTarget: document.body }));
      });
    }
  } finally {
    m.unmount();
  }

  // Exact ~210 px name+chips+presence area (rowWidth 290, short "online" -> ~169 px name+chips) with a 9-char org
  // name and 4 hubs: normal (first chip + +3 ~103 px) + name+glyph (~83 px) = 186 px > 169 px -> must collapse to +4!
  const cShortPres = mkContact("northstar.445566", "Northstar", "org", H);
  const m2 = mountRow({ contact: cShortPres, platform: "desktop", rowWidth: 280 });
  try {
    assert.deepEqual(m2.chips(), [], "at ~160 px name+chips, first chip + +3 does not fit beside full 9-char name");
    assert.equal(m2.more()?.textContent, "+4", "collapses to +4 (total hubs)");
    assert.ok(m2.nameBudget() >= m2.naturalName(), "9-char name fits in full beside +4");
  } finally {
    m2.unmount();
  }
});

test("screenshot width: 9-char name with 1 hub keeps full name when 1st chip minimum doesn't fit", () => {
  const c = mkContact("aldervale.112233", "Aldervale", "org", [H[0]], {
    active_at: new Date(now - 5 * 3600_000).toISOString(),
  });
  const m = mountRow({ contact: c, platform: "desktop", rowWidth: 311 });
  try {
    assert.deepEqual(m.chips(), [], "1st chip minimum (68 px) must not cut 9-char name");
    const more = m.more();
    assert.ok(more === null || more.textContent === "+1", `expected +1 or hidden, got ${more?.textContent}`);
    assert.ok(m.nameBudget() >= m.naturalName(), `name budget ${m.nameBudget()} must fit full name ${m.naturalName()}`);
  } finally {
    m.unmount();
  }
});

test("long name with 4 hubs: hides chips completely so name gets full no-chips width before truncating", () => {
  const c = mkContact("riverbend.778899", "Riverbend With A Rather Long Display Name", "person", H);
  const m = mountRow({ contact: c, platform: "desktop", rowWidth: 311 });
  try {
    assert.equal(m.hasVia(), false, ".via must be removed from flow when even +4 doesn't fit");
    assert.deepEqual(m.chips(), []);
    assert.equal(m.more(), null);
    // Exact no-chips budget: 311 - 20 pad - 40 avatar - 24 (2 gaps) - 32.7 ("online") = 194.3 px
    const expectedNoChips = 311 - 20 - 40 - 24 - presenceNaturalWidth(m.row.querySelector(".r"), "desktop");
    assert.ok(Math.abs(m.nameBudget() - expectedNoChips) < 0.1, `name budget ${m.nameBudget()} must equal no-chips budget ${expectedNoChips}`);
  } finally {
    m.unmount();
  }
});

test("control: 1 hub, 2 hubs, and wide Directory with 4 hubs keep normal chips as in 7b790df", () => {
  const one = mkContact("maya.111111", "Maya Lin", "person", [H[0]], { blurb: "Designs things" });
  const two = mkContact("pat.222222", "Pat Two-Hubs", "person", [H[0], H[1]]);
  const four = mkContact("northstar.445566", "Northstar", "org", H);

  const m1 = mountRow({ contact: one, platform: "desktop", rowWidth: 311 });
  const m2 = mountRow({ contact: two, platform: "desktop", rowWidth: 311 });
  const m4 = mountRow({ contact: four, platform: "desktop", rowWidth: 780 });
  try {
    assert.deepEqual(m1.chips(), ["riverbend-net"]);
    assert.equal(m1.more(), null);
    assert.deepEqual(m2.chips(), ["riverbend-net", "meadowlark-hub"]);
    assert.equal(m2.more(), null);
    assert.deepEqual(m4.chips(), ["riverbend-net"]);
    assert.equal(m4.more()?.textContent, "+3");
  } finally {
    m1.unmount();
    m2.unmount();
    m4.unmount();
  }
});

test("Android narrow row: collapses 4 hubs to +4 (tap opens sheet without toggling pick), hides when even +4 doesn't fit", () => {
  const four = mkContact("northstar.445566", "Northstar", "org", H, {
    active_at: new Date(now - 5 * 60_000).toISOString(),
  });
  const picked = [];
  // At 310 px with pick-mark (22 px) and wrapped presence (88 px), .t width = 310 - 40 - 44 - 88 - 22 - 42 = 74 px
  // (< 104 px needed for first chip + +3, >= 32 px needed for +4) -> must show "+4".
  const m = mountRow({ contact: four, platform: "android", rowWidth: 310, pick: { on: false }, onOpen: (a) => picked.push(a) });
  try {
    assert.deepEqual(m.chips(), [], "narrow Android .via must not wrap/overflow first chip + +3");
    const more = m.more();
    assert.equal(more?.textContent, "+4");
    act(() => { more.click(); });
    const items = [...document.querySelectorAll(".hubs-sheet .hubs-all li .hn")].map((e) => e.textContent);
    assert.deepEqual(items, ["riverbend-net", "meadowlark-hub", "pine-hub", "Aspen Public Hub"]);
    assert.deepEqual(picked, [], "tapping +4 must not toggle Forward pick");
    // Shrink to ultra-narrow width where even +4 (32 px) doesn't fit (.t = 24 px) -> hide chips completely.
    m.resize(260);
    assert.equal(m.hasVia(), false, "when even +4 doesn't fit on Android, hide chips");
  } finally {
    m.unmount();
  }
});

test("widening a collapsed row via ResizeObserver restores normal chips without getting stuck", () => {
  const c = mkContact("northstar.445566", "Northstar", "org", H, {
    active_at: new Date(now - 5 * 60_000).toISOString(),
  });
  const m = mountRow({ contact: c, platform: "desktop", rowWidth: 210 });
  try {
    assert.equal(m.hasVia(), false, "very narrow row hides chips completely");
    m.resize(311);
    assert.deepEqual(m.chips(), []);
    assert.equal(m.more()?.textContent, "+4", "medium row shows +4");
    m.resize(780);
    assert.deepEqual(m.chips(), ["riverbend-net"], "wide row restores first chip");
    assert.equal(m.more()?.textContent, "+3", "wide row restores +3");
  } finally {
    m.unmount();
  }
});
