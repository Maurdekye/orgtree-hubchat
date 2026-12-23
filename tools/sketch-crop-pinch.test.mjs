// Headless real-module tests for Hubchat mobile sketch two-finger pinch-to-zoom under Pan & Crop
// (@ticket:orgtree/hubchat-mobile-sketch-pinch-to-zoom-while-the-cr; USER 2026-12-15 mbf02c0bbdd14):
// - Real Sketch.tsx + real lib/sketchInput.ts + real components/pinchmath.ts + real lib/sketch.ts
//   + real src/styles/sketch.css.
// - Verifies:
//   1. Two-finger pinch with Pan & Crop selected zooms .sk-sheet around the pinch midpoint,
//      two-finger drag pans, zoom clamps to [MIN_SCALE=1, MAX_SCALE=6], pre-pinch wiggle &
//      one-finger lift leave content/Undo untouched.
//   2. One-finger drag under Pan & Crop still pans content and drags crop handles (with Undo).
//   3. Other tools (Pen) stay unchanged (no pinch zoom, no accidental second stroke), while
//      switching from Pan & Crop to Pen preserves the zoomed view.
//   4. Page/WebView zoom protection: sketch.css touch-action: none + overflow: hidden on .sk-page,
//      resetPageZoom on open & close, and two-finger touchstart/touchmove cancel default.
import test from "node:test";
import assert from "node:assert/strict";
import { createRequire } from "node:module";
import { readFileSync } from "node:fs";
import vm from "node:vm";
import path from "node:path";

const require = createRequire(
  path.resolve(process.env.HUBCHAT_DEPENDENCY_ROOT || ".", "package.json"),
);
const ts = require("typescript");

function parseTransform(tr) {
  if (!tr || tr === "none") return { scale: 1, x: 0, y: 0 };
  const tm = /translate\(\s*([-\d.]+)px\s*,\s*([-\d.]+)px\s*\)/.exec(tr);
  const sm = /scale\(\s*([-\d.]+)\s*\)/.exec(tr);
  return {
    x: tm ? Number(tm[1]) : 0,
    y: tm ? Number(tm[2]) : 0,
    scale: sm ? Number(sm[1]) : 1,
  };
}

function makeEvent(type, init = {}) {
  let defaultPrevented = false;
  let propagationStopped = false;
  return {
    type,
    bubbles: init.bubbles ?? true,
    cancelable: init.cancelable ?? true,
    target: init.target ?? null,
    currentTarget: init.currentTarget ?? null,
    clientX: init.clientX ?? 0,
    clientY: init.clientY ?? 0,
    button: init.button ?? 0,
    pointerId: init.pointerId ?? 1,
    pointerType: init.pointerType ?? "touch",
    touches: init.touches ?? [],
    changedTouches: init.changedTouches ?? [],
    get defaultPrevented() { return defaultPrevented; },
    get propagationStopped() { return propagationStopped; },
    preventDefault() { if (this.cancelable) defaultPrevented = true; },
    stopPropagation() { propagationStopped = true; },
  };
}

function makeEnv({ platform = "android", roomW = 360, roomH = 480 } = {}) {
  let now = 1000;
  let rafId = 0;
  const rafQueue = [];
  const winListeners = new Map();
  const META_INIT = "width=device-width, initial-scale=1.0, viewport-fit=cover";
  let metaContent = META_INIT;
  const metaWrites = [];
  const viewportMeta = {
    getAttribute: (n) => (n === "content" ? metaContent : null),
    setAttribute: (n, v) => { if (n === "content") { metaContent = v; metaWrites.push(v); } },
  };

  function addListener(map, t, fn) {
    if (!map.has(t)) map.set(t, []);
    const list = map.get(t);
    if (!list.includes(fn)) list.push(fn);
  }
  function removeListener(map, t, fn) {
    const list = map.get(t);
    if (!list) return;
    const i = list.indexOf(fn);
    if (i >= 0) list.splice(i, 1);
  }

  function make2dCtx() {
    return {
      fillStyle: "", strokeStyle: "", lineWidth: 1, lineCap: "butt", lineJoin: "miter",
      font: "", textAlign: "left", textBaseline: "alphabetic",
      scale() {}, fillRect() {}, clearRect() {}, drawImage() {},
      beginPath() {}, rect() {}, arc() {}, moveTo() {}, lineTo() {},
      fill() {}, stroke() {}, fillText() {},
      measureText(t) { return { width: (t || "").length * 10 }; },
    };
  }

  const pageCenter = { x: 200, y: 320 };
  function sheetRectFor(node) {
    // Walk up or use own style width/height/transform to reflect CSS transform accurately
    const w = Number(node.props?.style?.width) || roomW;
    const h = Number(node.props?.style?.height) || roomH;
    const { scale, x, y } = parseTransform(node.props?.style?.transform);
    const rw = w * scale;
    const rh = h * scale;
    const left = pageCenter.x + x - rw / 2;
    const top = pageCenter.y + y - rh / 2;
    return { left, top, width: rw, height: rh, right: left + rw, bottom: top + rh, x: left, y: top };
  }

  function makeNode(tag, props = {}) {
    const listeners = new Map();
    const node = {
      nodeType: 1,
      tagName: tag.toUpperCase(),
      props,
      children: [],
      parentNode: null,
      listeners,
      listenerOptions: new Map(),
      dataset: {},
      classList: {
        contains: (c) => String(node.props?.className || "").split(/\s+/).includes(c),
      },
      width: Number(props.width) || 1200,
      height: Number(props.height) || 1600,
      clientWidth: roomW,
      clientHeight: roomH,
      get offsetWidth() { return Number(node.props?.style?.width) || 0; },
      get offsetHeight() { return Number(node.props?.style?.height) || 0; },
      getBoundingClientRect() {
        const cls = String(this.props?.className || "");
        if (cls.includes("sk-sheet")) return sheetRectFor(this);
        if (cls.includes("sk-top") && this.parentNode) return sheetRectFor(this.parentNode);
        if (cls.includes("sk-page")) {
          const left = pageCenter.x - roomW / 2;
          const top = pageCenter.y - roomH / 2;
          return { left, top, width: roomW, height: roomH, right: left + roomW, bottom: top + roomH, x: left, y: top };
        }
        return { left: 0, top: 0, width: 22, height: 22, right: 22, bottom: 22, x: 0, y: 0 };
      },
      getContext(kind) { return kind === "2d" ? make2dCtx() : null; },
      setPointerCapture() {},
      addEventListener(t, fn, o) { addListener(listeners, t, fn); node.listenerOptions.set(t, o); },
      removeEventListener(t, fn) { removeListener(listeners, t, fn); },
      dispatchDom(ev) {
        ev.currentTarget = this;
        const list = [...(listeners.get(ev.type) || [])];
        for (const fn of list) fn(ev);
        if (ev.bubbles && !ev.propagationStopped && this.parentNode) {
          this.parentNode.dispatchDom(ev);
        }
      },
      closest(sel) {
        let cur = this;
        while (cur) {
          const cls = String(cur.props?.className || "").split(/\s+/);
          if (sel.startsWith(".") && cls.includes(sel.slice(1))) return cur;
          cur = cur.parentNode;
        }
        return null;
      },
    };
    if (props["data-handle"]) node.dataset.handle = props["data-handle"];
    return node;
  }

  const win = {
    innerWidth: platform === "android" ? 390 : 1000,
    innerHeight: 720,
    addEventListener(t, fn) { addListener(winListeners, t, fn); },
    removeEventListener(t, fn) { removeListener(winListeners, t, fn); },
    dispatchWindow(ev) {
      ev.currentTarget = win;
      for (const fn of [...(winListeners.get(ev.type) || [])]) fn(ev);
    },
    requestAnimationFrame(cb) { rafQueue.push(cb); return ++rafId; },
    setTimeout(cb) { rafQueue.push(cb); return ++rafId; },
  };
  const doc = {
    defaultView: win,
    querySelector(sel) { return sel === "meta[name=viewport]" ? viewportMeta : null; },
    createElement(tag) { return makeNode(tag); },
  };
  win.document = doc;

  // Minimal React harness
  const Fragment = Symbol.for("react.fragment");
  let activeFiber = null;
  const pendingEffects = [];
  let dirty = false;
  const fibers = new Map();
  const hostNodes = new Map();

  function depsChanged(prev, next) {
    if (!prev || !next || prev.length !== next.length) return true;
    for (let i = 0; i < prev.length; i++) if (!Object.is(prev[i], next[i])) return true;
    return false;
  }
  const React = {
    Fragment,
    createElement(type, props, ...children) {
      const p = props ? { ...props } : {};
      const key = p.key !== undefined ? p.key : null;
      delete p.key;
      const flat = [];
      const push = (c) => {
        if (Array.isArray(c)) for (const x of c) push(x);
        else if (c !== null && c !== undefined && c !== false && c !== true) flat.push(c);
      };
      push(children);
      p.children = flat.length === 1 ? flat[0] : flat;
      return { type, key, props: p };
    },
    useState(init) {
      const f = activeFiber;
      const i = f.hookIdx++;
      if (!(i in f.states)) f.states[i] = typeof init === "function" ? init() : init;
      return [
        f.states[i],
        (v) => {
          const next = typeof v === "function" ? v(f.states[i]) : v;
          if (!Object.is(f.states[i], next)) { f.states[i] = next; dirty = true; }
        },
      ];
    },
    useRef(init) {
      const f = activeFiber;
      const i = f.hookIdx++;
      if (!(i in f.states)) f.states[i] = { current: init };
      return f.states[i];
    },
    useEffect(fn, deps) {
      const f = activeFiber;
      const i = f.hookIdx++;
      const prev = f.effects[i];
      if (!prev || depsChanged(prev.deps, deps)) pendingEffects.push({ fiber: f, idx: i, fn, deps, prev });
    },
    useLayoutEffect(fn, deps) { React.useEffect(fn, deps); },
    useSyncExternalStore(sub, get) {
      const f = activeFiber;
      const i = f.hookIdx++;
      const val = get();
      const prev = f.states[i];
      if (!prev || prev.sub !== sub) {
        prev?.unsub?.();
        f.states[i] = { sub, unsub: sub(() => { dirty = true; }), val };
      } else prev.val = val;
      return val;
    },
  };

  function cleanupFiber(f) {
    for (const e of Object.values(f.effects)) if (typeof e?.cleanup === "function") e.cleanup();
    for (const s of Object.values(f.states)) if (typeof s?.unsub === "function") s.unsub();
    f.effects = {}; f.states = {};
  }
  function renderNode(el, pathKey, seenF, seenH) {
    if (el === null || el === undefined || typeof el === "boolean") return null;
    if (typeof el === "string" || typeof el === "number") return String(el);
    if (Array.isArray(el)) return el.map((c, i) => renderNode(c, `${pathKey}[${i}]`, seenF, seenH));
    if (el.type === Fragment) return renderNode(el.props.children, `${pathKey}.f`, seenF, seenH);
    if (typeof el.type === "function") {
      const fk = `${pathKey}:${el.type.name || "anon"}:${el.key ?? ""}`;
      seenF.add(fk);
      let f = fibers.get(fk);
      if (!f) { f = { states: {}, effects: {}, hookIdx: 0 }; fibers.set(fk, f); }
      f.hookIdx = 0;
      const prev = activeFiber; activeFiber = f;
      let out;
      try { out = el.type(el.props); } finally { activeFiber = prev; }
      return renderNode(out, fk, seenF, seenH);
    }
    const hk = `${pathKey}<${el.type}>:${el.key ?? ""}`;
    seenH.add(hk);
    let domNode = hostNodes.get(hk);
    if (!domNode) { domNode = makeNode(el.type, el.props); hostNodes.set(hk, domNode); }
    else {
      domNode.props = el.props;
      if (el.props["data-handle"]) domNode.dataset.handle = el.props["data-handle"];
      if ("width" in el.props && el.props.width !== undefined) domNode.width = Number(el.props.width);
      if ("height" in el.props && el.props.height !== undefined) domNode.height = Number(el.props.height);
    }
    if (el.props.ref && typeof el.props.ref === "object") el.props.ref.current = domNode;
    const kids = renderNode(el.props.children, hk, seenF, seenH);
    const flatKids = (Array.isArray(kids) ? kids.flat(Infinity) : [kids]).filter((c) => c !== null && c !== undefined);
    domNode.children = flatKids.map((k) => {
      if (k && typeof k === "object" && k.domNode) { k.domNode.parentNode = domNode; return k.domNode; }
      return k;
    });
    return { tag: el.type, props: el.props, domNode, children: flatKids };
  }

  let rootRender = null;
  let tree = null;
  function flushEffects() {
    while (pendingEffects.length) {
      const e = pendingEffects.shift();
      if (typeof e.prev?.cleanup === "function") e.prev.cleanup();
      e.fiber.effects[e.idx] = { deps: e.deps, cleanup: e.fn() };
    }
  }
  function render() {
    let guard = 0;
    do {
      dirty = false;
      const sf = new Set(), sh = new Set();
      tree = renderNode(rootRender(), "root", sf, sh);
      for (const [k, f] of [...fibers.entries()]) if (!sf.has(k)) { cleanupFiber(f); fibers.delete(k); }
      for (const k of [...hostNodes.keys()]) if (!sh.has(k)) hostNodes.delete(k);
      flushEffects();
    } while (dirty && ++guard < 25);
    return tree;
  }
  function unmount() {
    for (const f of fibers.values()) cleanupFiber(f);
    fibers.clear(); hostNodes.clear(); tree = null;
  }
  function flushRafs() {
    let guard = 0;
    while (rafQueue.length && ++guard < 20) rafQueue.shift()();
  }

  const cache = new Map();
  const realPaths = new Set([
    path.resolve("src/lib/pngmeta.ts"),
    path.resolve("src/lib/sketch.ts"),
    path.resolve("src/lib/sketchInput.ts"),
    path.resolve("src/components/pinchmath.ts"),
    path.resolve("src/components/Sketch.tsx"),
  ]);
  function resolveMod(fromFull, id) {
    if (id === "react") return React;
    if (id.endsWith(".css")) return {};
    const base = path.dirname(fromFull);
    for (const ext of ["", ".ts", ".tsx", ".js"]) {
      const cand = path.resolve(base, id + ext);
      if (realPaths.has(cand)) return loadReal(cand);
    }
    if (id.endsWith("/sketchAttach")) return {}; // these tests never press Attach
    if (id.endsWith("/native")) return { errText: (e) => String(e) };
    if (id.endsWith("/icons")) return { Icon: ({ name }) => React.createElement("span", { "data-ic": name }) };
    if (id === "./HubHelp") return { useBackCloses: () => {} };
    if (id === "./ui") {
      return {
        Modal: ({ className, children }) => React.createElement("div", { className: "modal " + (className || "") }, children),
        ModalHead: ({ title, children }) => React.createElement("div", { className: "modal-h" }, title, children),
        usePlatform: () => platform,
      };
    }
    throw new Error(`unexpected import ${id} from ${fromFull}`);
  }
  function loadReal(fullPath) {
    if (cache.has(fullPath)) return cache.get(fullPath);
    const src = readFileSync(fullPath, "utf8");
    const js = ts.transpileModule(src, {
      fileName: fullPath,
      compilerOptions: {
        module: ts.ModuleKind.CommonJS,
        target: ts.ScriptTarget.ES2022,
        jsx: fullPath.endsWith(".tsx") ? ts.JsxEmit.React : undefined,
      },
    }).outputText;
    const mod = { exports: {} };
    cache.set(fullPath, mod.exports);
    const sandbox = {
      require: (id) => resolveMod(fullPath, id),
      module: mod, exports: mod.exports, React,
      window: win, document: doc,
      ResizeObserver: class { observe() {} disconnect() {} },
      getComputedStyle: () => ({ paddingLeft: "0", paddingRight: "0", paddingTop: "0", paddingBottom: "0" }),
      requestAnimationFrame: (cb) => win.requestAnimationFrame(cb),
      cancelAnimationFrame: () => {},
      Element: Object, HTMLElement: Object, HTMLInputElement: class {}, HTMLTextAreaElement: class {},
      performance: { now: () => now },
      setTimeout: (cb) => win.setTimeout(cb), clearTimeout: () => {},
      AbortController, AbortSignal, TextEncoder, TextDecoder, Uint8Array, Uint32Array, DataView, ArrayBuffer,
      console, Promise, Set, Map, WeakMap, WeakSet, Object, Array, Date, Math, RegExp, JSON, Error, String, Number, Boolean,
    };
    vm.runInNewContext(js, sandbox, { filename: fullPath });
    cache.set(fullPath, mod.exports);
    return mod.exports;
  }

  const pinchmath = loadReal(path.resolve("src/components/pinchmath.ts"));
  const { Sketch } = loadReal(path.resolve("src/components/Sketch.tsx"));

  function findAll(node, pred, out = []) {
    if (!node || typeof node !== "object") return out;
    if (Array.isArray(node)) { for (const x of node) findAll(x, pred, out); return out; }
    if (pred(node)) out.push(node);
    if (Array.isArray(node.children)) for (const c of node.children) findAll(c, pred, out);
    return out;
  }
  const byClass = (cls) => findAll(tree, (n) => String(n.props?.className || "").split(/\s+/).includes(cls))[0] ?? null;
  const byAria = (label) => findAll(tree, (n) => n.props?.["aria-label"] === label)[0] ?? null;

  function firePointer(el, type, init) {
    const ev = makeEvent(type, { target: el.domNode, currentTarget: el.domNode, ...init });
    const prop =
      type === "pointerdown" ? "onPointerDown" :
      type === "pointermove" ? "onPointerMove" :
      type === "pointerup" ? "onPointerUp" :
      type === "pointercancel" ? "onPointerCancel" :
      type === "lostpointercapture" ? "onLostPointerCapture" : null;
    if (prop && typeof el.props?.[prop] === "function") el.props[prop](ev);
    if (!ev.propagationStopped) {
      // Bubble through React tree if parent has handler
      let cur = el.domNode.parentNode;
      while (cur && !ev.propagationStopped) {
        if (prop && typeof cur.props?.[prop] === "function") {
          ev.currentTarget = cur;
          cur.props[prop](ev);
        }
        cur = cur.parentNode;
      }
    }
    render();
    return ev;
  }

  function mount(req = { peer: "kim.19ac02", mode: "blank" }) {
    rootRender = () => React.createElement(Sketch, { req, onClose: () => {} });
    render();
  }
  function selectTool(label) {
    if (platform === "android") {
      byAria("Tool").props.onClick();
      render();
    }
    byAria(label).props.onClick();
    render();
  }

  return {
    pinchmath, mount, render, unmount, flushRafs, selectTool, firePointer,
    byClass, byAria, win, metaWrites, getMeta: () => metaContent, META_INIT,
    advanceTime: (ms) => { now += ms; },
  };
}

test("RED mounted Sketch: two-finger pinch under Pan & Crop zooms around midpoint, pans on drag, clamps 1..6, leaves Undo disabled", () => {
  const env = makeEnv({ platform: "android", roomW: 360, roomH: 480 });
  env.mount();
  env.selectTool("Pan and crop");

  const top = () => env.byClass("sk-top");
  const sheet = () => env.byClass("sk-sheet");
  const undoBtn = () => env.byAria("Undo");

  assert.deepEqual(parseTransform(sheet().props?.style?.transform), { scale: 1, x: 0, y: 0 });
  assert.equal(undoBtn().props.disabled, true);

  // Sheet unscaled center is (200, 320), fit is 360x480.
  // Midpoint at (265, 260) -> offset (+65, -60) from center.
  // Finger 1 lands at (240, 260) and wiggles +5px before Finger 2 lands at (285, 260) -> start midpoint (265, 260), d0 = 40
  env.firePointer(top(), "pointerdown", { pointerId: 1, pointerType: "touch", clientX: 240, clientY: 260 });
  env.firePointer(top(), "pointermove", { pointerId: 1, pointerType: "touch", clientX: 245, clientY: 260 });
  env.firePointer(top(), "pointerdown", { pointerId: 2, pointerType: "touch", clientX: 285, clientY: 260 });

  // Spread 2x around (265, 260): (225, 260) & (305, 260) -> d1 = 80, scale = 2, x = -65, y = +60
  env.firePointer(top(), "pointermove", { pointerId: 1, pointerType: "touch", clientX: 225, clientY: 260 });
  env.firePointer(top(), "pointermove", { pointerId: 2, pointerType: "touch", clientX: 305, clientY: 260 });
  const v1 = parseTransform(sheet().props?.style?.transform);
  assert.equal(v1.scale, 2, "2x spread zooms sketch view to 2x");
  assert.equal(v1.x, -65, "pinch midpoint stays fixed horizontally");
  assert.equal(v1.y, 60, "pinch midpoint stays fixed vertically");
  assert.equal(undoBtn().props.disabled, true, "pre-pinch wiggle cancelled with no Undo step");

  // Two-finger drag right +20, up -15 while holding 2x spread
  env.firePointer(top(), "pointermove", { pointerId: 1, pointerType: "touch", clientX: 245, clientY: 245 });
  env.firePointer(top(), "pointermove", { pointerId: 2, pointerType: "touch", clientX: 325, clientY: 245 });
  const v2 = parseTransform(sheet().props?.style?.transform);
  assert.equal(v2.scale, 2);
  assert.equal(v2.x, -45, "two-finger drag pans horizontally");
  assert.equal(v2.y, 45, "two-finger drag pans vertically");

  // Over-spread clamps at MAX_SCALE (6)
  env.firePointer(top(), "pointermove", { pointerId: 1, pointerType: "touch", clientX: 0, clientY: 245 });
  env.firePointer(top(), "pointermove", { pointerId: 2, pointerType: "touch", clientX: 400, clientY: 245 });
  assert.equal(parseTransform(sheet().props?.style?.transform).scale, env.pinchmath.MAX_SCALE);

  // Lift Finger 2, wiggle Finger 1 -> MUST NOT pan content or enable Undo
  env.firePointer(top(), "pointerup", { pointerId: 2, pointerType: "touch", clientX: 400, clientY: 245 });
  env.firePointer(top(), "pointermove", { pointerId: 1, pointerType: "touch", clientX: 45, clientY: 290 });
  env.firePointer(top(), "pointerup", { pointerId: 1, pointerType: "touch", clientX: 45, clientY: 290 });
  assert.equal(undoBtn().props.disabled, true, "lifting one finger after pinch never triggers stray 1-finger pan");

  // Pinch shut clamps cleanly back to MIN_SCALE (1) / HOME
  env.firePointer(top(), "pointerdown", { pointerId: 3, pointerType: "touch", clientX: 100, clientY: 320 });
  env.firePointer(top(), "pointerdown", { pointerId: 4, pointerType: "touch", clientX: 300, clientY: 320 });
  env.firePointer(top(), "pointermove", { pointerId: 3, pointerType: "touch", clientX: 195, clientY: 320 });
  env.firePointer(top(), "pointermove", { pointerId: 4, pointerType: "touch", clientX: 205, clientY: 320 });
  assert.deepEqual(parseTransform(sheet().props?.style?.transform), { scale: env.pinchmath.MIN_SCALE, x: 0, y: 0 });
  env.firePointer(top(), "pointerup", { pointerId: 3, pointerType: "touch", clientX: 195, clientY: 320 });
  env.firePointer(top(), "pointerup", { pointerId: 4, pointerType: "touch", clientX: 205, clientY: 320 });
  env.unmount();
});

test("RED mounted Sketch: 1-finger crop & pan stay intact, Pen pinch does not zoom or draw extra stroke, zoom persists across tool switch", () => {
  const env = makeEnv({ platform: "android", roomW: 360, roomH: 480 });
  env.mount();
  const top = () => env.byClass("sk-top");
  const sheet = () => env.byClass("sk-sheet");
  const undoBtn = () => env.byAria("Undo");

  // On Pen (default tool): two-finger pinch MUST NOT zoom and MUST NOT create a second stroke
  env.firePointer(top(), "pointerdown", { pointerId: 1, pointerType: "touch", clientX: 140, clientY: 320 });
  env.firePointer(top(), "pointerdown", { pointerId: 2, pointerType: "touch", clientX: 260, clientY: 320 });
  env.firePointer(top(), "pointermove", { pointerId: 1, pointerType: "touch", clientX: 100, clientY: 320 });
  env.firePointer(top(), "pointermove", { pointerId: 2, pointerType: "touch", clientX: 300, clientY: 320 });
  assert.equal(parseTransform(sheet().props?.style?.transform).scale, 1, "Pen tool never pinch-zooms");
  env.firePointer(top(), "pointerup", { pointerId: 2, pointerType: "touch", clientX: 300, clientY: 320 });
  env.firePointer(top(), "pointerup", { pointerId: 1, pointerType: "touch", clientX: 100, clientY: 320 });
  // Exactly one stroke was committed -> one Undo disables Undo again
  assert.equal(undoBtn().props.disabled, false);
  undoBtn().props.onClick();
  env.render();
  assert.equal(undoBtn().props.disabled, true, "second finger under Pen created no extra stroke");

  // Switch to Pan & Crop: 1-finger drag on canvas pans content (enables Undo)
  env.selectTool("Pan and crop");
  env.firePointer(top(), "pointerdown", { pointerId: 3, pointerType: "touch", clientX: 180, clientY: 300 });
  env.firePointer(top(), "pointermove", { pointerId: 3, pointerType: "touch", clientX: 220, clientY: 340 });
  env.firePointer(top(), "pointerup", { pointerId: 3, pointerType: "touch", clientX: 220, clientY: 340 });
  assert.equal(undoBtn().props.disabled, false, "1-finger drag under Pan & Crop still pans content");
  undoBtn().props.onClick();
  env.render();
  assert.equal(undoBtn().props.disabled, true);

  // 1-finger drag on east crop handle still shrinks page width
  const w0 = top().props.width;
  const east = env.byAria("Crop edge e");
  env.firePointer(east, "pointerdown", { pointerId: 4, pointerType: "touch", clientX: 380, clientY: 320 });
  env.firePointer(east, "pointermove", { pointerId: 4, pointerType: "touch", clientX: 320, clientY: 320 });
  env.firePointer(east, "pointerup", { pointerId: 4, pointerType: "touch", clientX: 320, clientY: 320 });
  assert.ok(top().props.width < w0, "1-finger crop handle drag still shrinks page width");
  undoBtn().props.onClick();
  env.render();
  assert.equal(top().props.width, w0);

  // Pinch zoom in under Pan & Crop, then switch to Pen: zoom stays at 2x so user can draw zoomed in
  env.firePointer(top(), "pointerdown", { pointerId: 5, pointerType: "touch", clientX: 180, clientY: 320 });
  env.firePointer(top(), "pointerdown", { pointerId: 6, pointerType: "touch", clientX: 220, clientY: 320 });
  env.firePointer(top(), "pointermove", { pointerId: 5, pointerType: "touch", clientX: 160, clientY: 320 });
  env.firePointer(top(), "pointermove", { pointerId: 6, pointerType: "touch", clientX: 240, clientY: 320 });
  env.firePointer(top(), "pointerup", { pointerId: 5, pointerType: "touch", clientX: 160, clientY: 320 });
  env.firePointer(top(), "pointerup", { pointerId: 6, pointerType: "touch", clientX: 240, clientY: 320 });
  assert.equal(parseTransform(sheet().props?.style?.transform).scale, 2);
  env.selectTool("Pen");
  assert.equal(parseTransform(sheet().props?.style?.transform).scale, 2, "zoom persists when switching to Pen");
  env.unmount();
});

test("RED page/WebView zoom guard: sketch.css locks .sk-page touch-action & overflow, resetPageZoom runs on open/close, 2-finger touch cancels default", () => {
  const css = readFileSync(path.resolve("src/styles/sketch.css"), "utf8");
  assert.match(css, /\.sk-page\s*\{[^}]*touch-action:\s*none/, ".sk-page must block WebView touch zoom");
  assert.match(css, /\.sk-page\s*\{[^}]*overflow:\s*hidden/, ".sk-page must clip zoomed sheet so toolbar/footer stay usable");

  const env = makeEnv({ platform: "android" });
  env.mount();
  assert.ok(env.metaWrites.some((c) => /minimum-scale=1,\s*maximum-scale=1/.test(c)), "opening Sketch calls resetPageZoom");
  env.flushRafs();
  assert.equal(env.getMeta(), env.META_INIT, "viewport meta restored after open reset");

  // Even after Chromium touch pointers are seen, a 2-finger touchstart/touchmove on .sk-page cancels default
  const top = env.byClass("sk-top");
  const page = env.byClass("sk-page");
  env.firePointer(top, "pointerdown", { pointerId: 1, pointerType: "touch", clientX: 150, clientY: 300 });
  const t1 = { identifier: 0, clientX: 150, clientY: 300 };
  const t2 = { identifier: 1, clientX: 250, clientY: 300 };
  const ts = makeEvent("touchstart", { target: page.domNode, touches: [t1, t2], changedTouches: [t2] });
  page.domNode.dispatchDom(ts);
  assert.equal(ts.defaultPrevented, true, "two-finger touchstart on .sk-page cancels default");
  const tm = makeEvent("touchmove", { target: page.domNode, touches: [t1, t2], changedTouches: [t1, t2] });
  page.domNode.dispatchDom(tm);
  assert.equal(tm.defaultPrevented, true, "two-finger touchmove on .sk-page cancels default");
  // one finger's too: Android would take the stroke's end for a scroll still coasting and swallow the next tap
  const one = makeEvent("touchmove", { target: page.domNode, touches: [t1], changedTouches: [t1] });
  page.domNode.dispatchDom(one);
  assert.equal(one.defaultPrevented, true, "a stroke is never the start of a scroll");

  env.metaWrites.length = 0;
  env.unmount();
  assert.ok(env.metaWrites.some((c) => /minimum-scale=1,\s*maximum-scale=1/.test(c)), "closing Sketch calls resetPageZoom");
  env.flushRafs();
  assert.equal(env.getMeta(), env.META_INIT, "viewport meta restored after close reset");
});

// Desktop wheel under Pan & Crop (@ticket:orgtree/hubchat-sketches-mouse-wheel-zooms-the-image-in-c;
// USER 2026-12-19 m3bf69896f016): real WheelEvent-shaped events dispatched on the page's own DOM listener.
function wheelOn(node, init) {
  const ev = makeEvent("wheel", { target: node, ...init });
  ev.deltaX = 0;
  ev.deltaY = init.deltaY;
  ev.deltaMode = init.deltaMode ?? 0;
  ev.ctrlKey = init.ctrlKey ?? false;
  node.dispatchDom(ev);
  return ev;
}

test("RED mounted Sketch (desktop): the wheel over the image under Pan & Crop zooms about the cursor and keeps the page still", () => {
  const env = makeEnv({ platform: "desktop", roomW: 360, roomH: 480 });
  env.mount();
  const top = () => env.byClass("sk-top");
  const sheet = () => env.byClass("sk-sheet");
  const page = () => env.byClass("sk-page");
  const view = () => parseTransform(sheet().props?.style?.transform);
  const near = (a, b, what) => assert.ok(Math.abs(a - b) < 1e-6, `${what}: ${a} vs ${b}`);

  // outside Pan & Crop (Pen) the wheel is left alone
  const pen = wheelOn(top().domNode, { clientX: 265, clientY: 260, deltaY: -100 });
  env.render();
  assert.equal(pen.defaultPrevented, false, "under Pen the wheel isn't touched");
  assert.deepEqual(view(), { scale: 1, x: 0, y: 0 });

  env.selectTool("Pan and crop");
  assert.equal(page().domNode.listenerOptions.get("wheel")?.passive, false, "a passive listener can't keep the page still");

  // one notch up at (265, 260): (+65, -60) from the sheet's centre (200, 320) stays put
  const up = wheelOn(top().domNode, { clientX: 265, clientY: 260, deltaY: -100 });
  env.render();
  assert.equal(up.defaultPrevented, true, "the wheel over the image doesn't scroll the page or the chat");
  const r = Math.exp(1 / 3);
  const v1 = view();
  near(v1.scale, r, "one notch up zooms in by the image viewer's step");
  near(v1.x, 65 - 65 * r, "the point under the cursor stays put horizontally");
  near(v1.y, -60 + 60 * r, "the point under the cursor stays put vertically");

  // a trackpad pinch (ctrl+wheel, fine deltas) zooms a little further, about the same point
  const pinch = wheelOn(top().domNode, { clientX: 265, clientY: 260, deltaY: -4, ctrlKey: true });
  env.render();
  assert.equal(pinch.defaultPrevented, true);
  const v2 = view();
  assert.ok(v2.scale > v1.scale && v2.scale < v1.scale * 1.05, `a small step: ${v2.scale}`);
  near((265 - 200 - v2.x) / v2.scale, (265 - 200 - v1.x) / v1.scale, "the pinch keeps the point too");

  // clamped at both ends, as the two-finger pinch is
  for (let i = 0; i < 30; i++) { wheelOn(top().domNode, { clientX: 265, clientY: 260, deltaY: -100 }); env.render(); }
  assert.equal(view().scale, env.pinchmath.MAX_SCALE);
  for (let i = 0; i < 30; i++) { wheelOn(top().domNode, { clientX: 265, clientY: 260, deltaY: 100 }); env.render(); }
  assert.deepEqual(view(), { scale: 1, x: 0, y: 0 });

  // the zoom is the view the pinch uses: it stays when the tool changes, and the wheel then is the page's again
  wheelOn(top().domNode, { clientX: 200, clientY: 320, deltaY: -100 });
  env.render();
  env.selectTool("Pen");
  near(view().scale, r, "switching tools keeps the zoomed view");
  const after = wheelOn(top().domNode, { clientX: 200, clientY: 320, deltaY: -100 });
  env.render();
  assert.equal(after.defaultPrevented, false);
  near(view().scale, r, "under Pen the wheel doesn't zoom");
  env.unmount();
});
