// Headless real-module tests for mobile Sketch / Sketch-on-it Attach lifecycle
// (@ticket:orgtree/hubchat-mobile-the-sketch-screen-stays-on-attach):
// - Real Sketch.tsx (SketchHost + Sketch) + real lib/sketch.ts + real lib/pngmeta.ts
//   + real lib/sketchInput.ts + real lib/sketchOpen.ts + real components/HubHelp.tsx
//   + real components/Composer.tsx.
// - Covers:
//   1. Bounded attach timeout when api.savePasted / IPC stalls (clears "Attaching…",
//      shows error, keeps sheet open, allows Back/Cancel, ignores late resolve so no
//      ghost attachment appears).
//   2. Bounded attach timeout when canvas.toBlob stalls (recovers and permits retry).
//   3. Rapid double-tap on Attach before React re-renders only exports/attaches once.
//   4. SketchHost unique per-request identity (same peer + mode never inherits stuck
//      busy/"Attaching…" state) and success clears busy before onClose even if host
//      defers unmount.
//   5. Android openSketch from ImageViewer prevents double-tap double history.back()
//      and cleans up its popstate listener if history.back() skips popstate.
//   6. Android Attach does not summon keyboard (focus hidden textarea behind .sketch-scr)
//      while Desktop preserves composer focus after attach.
//   7. Tapping Attach while editing a pin note keeps focus on mousedown and includes
//      the typed note in the exported PNG's hubchat-sketch chunk.
//   8. Export / IPC rejection shows error, clears "Attaching…", stays open, and lets
//      the user retry or back out.
import test from "node:test";
import assert from "node:assert/strict";
import { createRequire } from "node:module";
import { readFileSync } from "node:fs";
import { deflateSync } from "node:zlib";
import vm from "node:vm";
import path from "node:path";

const require = createRequire(
  path.resolve(process.env.HUBCHAT_DEPENDENCY_ROOT || ".", "package.json"),
);
const ts = require("typescript");

function makeTinyPng() {
  const crcT = (b) => {
    let c = ~0;
    for (const x of b) {
      c ^= x;
      for (let k = 0; k < 8; k++) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1;
    }
    return ~c >>> 0;
  };
  const chunk = (t, d) => {
    const l = Buffer.alloc(4);
    l.writeUInt32BE(d.length);
    const td = Buffer.concat([Buffer.from(t), d]);
    const c = Buffer.alloc(4);
    c.writeUInt32BE(crcT(td));
    return Buffer.concat([l, td, c]);
  };
  const ihdr = Buffer.alloc(13);
  ihdr.writeUInt32BE(1, 0);
  ihdr.writeUInt32BE(1, 4);
  ihdr[8] = 8;
  ihdr[9] = 2;
  return new Uint8Array(
    Buffer.concat([
      Buffer.from([137, 80, 78, 71, 13, 10, 26, 10]),
      chunk("IHDR", ihdr),
      chunk("IDAT", deflateSync(Buffer.from([0, 255, 0, 0]))),
      chunk("IEND", Buffer.alloc(0)),
    ]),
  );
}

const TINY_PNG = makeTinyPng();

function makeEvent(type, init = {}) {
  let defaultPrevented = false;
  let propagationStopped = false;
  let immediateStopped = false;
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
    key: init.key ?? "",
    ctrlKey: !!init.ctrlKey,
    metaKey: !!init.metaKey,
    shiftKey: !!init.shiftKey,
    altKey: !!init.altKey,
    repeat: !!init.repeat,
    state: init.state,
    isComposing: !!init.isComposing,
    nativeEvent: { isComposing: !!init.isComposing },
    get defaultPrevented() {
      return defaultPrevented;
    },
    get propagationStopped() {
      return propagationStopped;
    },
    get immediateStopped() {
      return immediateStopped;
    },
    preventDefault() {
      if (this.cancelable) defaultPrevented = true;
    },
    stopPropagation() {
      propagationStopped = true;
    },
    stopImmediatePropagation() {
      immediateStopped = true;
      propagationStopped = true;
    },
  };
}

class FakeBlob {
  constructor(parts = [], opts = {}) {
    const chunks = [];
    for (const p of parts) {
      if (p instanceof Uint8Array) chunks.push(p);
      else if (p instanceof ArrayBuffer) chunks.push(new Uint8Array(p));
      else if (ArrayBuffer.isView(p)) chunks.push(new Uint8Array(p.buffer, p.byteOffset, p.byteLength));
      else if (p instanceof FakeBlob) chunks.push(p._bytes);
      else if (typeof p === "string") chunks.push(new TextEncoder().encode(p));
    }
    let total = 0;
    for (const c of chunks) total += c.length;
    const out = new Uint8Array(total);
    let off = 0;
    for (const c of chunks) {
      out.set(c, off);
      off += c.length;
    }
    this._bytes = out;
    this.size = out.length;
    this.type = opts.type || "";
  }
  async arrayBuffer() {
    return this._bytes.slice().buffer;
  }
}

class FakeFile extends FakeBlob {
  constructor(parts, name, opts = {}) {
    super(parts, opts);
    this.name = name;
    this.lastModified = Date.now();
  }
}

function makeFakeClock() {
  let now = 1000;
  let nextId = 1;
  const timers = new Map();

  function setTimer(fn, ms = 0, ...args) {
    const id = nextId++;
    timers.set(id, { id, at: now + Math.max(0, Number(ms) || 0), fn, args });
    return id;
  }
  function clearTimer(id) {
    timers.delete(id);
  }
  async function flushMicrotasks(rounds = 24) {
    for (let i = 0; i < rounds; i++) {
      await Promise.resolve();
    }
    await new Promise((r) => setImmediate(r));
  }
  async function advance(ms) {
    const target = now + ms;
    let guard = 0;
    while (guard++ < 500) {
      await flushMicrotasks(12);
      let due = null;
      for (const t of timers.values()) {
        if (t.at <= target && (!due || t.at < due.at || (t.at === due.at && t.id < due.id))) {
          due = t;
        }
      }
      if (!due) break;
      timers.delete(due.id);
      now = Math.max(now, due.at);
      due.fn(...due.args);
    }
    now = target;
    await flushMicrotasks(24);
  }
  return {
    get now() {
      return now;
    },
    setTimer,
    clearTimer,
    flushMicrotasks,
    advance,
    /** The phone sleeps: the time goes on, timers stand still. */
    sleep(ms, overdue) {
      now += ms;
      if (!overdue) for (const t of timers.values()) t.at += ms;
    },
    pendingCount: () => timers.size,
  };
}

function makeFakeDom(clock, { innerWidth = 412, innerHeight = 820, skipHistoryBackPop = false } = {}) {
  const winListeners = new Map();
  const docListeners = new Map();
  let activeElement = null;
  const focusLog = [];
  let toBlobMode = "ok"; // "ok" | "hang" | "null"
  let toBlobCount = 0;
  const blobUrls = new Map();
  let urlSeq = 0;

  function addListener(map, type, fn, opts) {
    const capture = typeof opts === "boolean" ? opts : Boolean(opts?.capture);
    const once = typeof opts === "object" && opts ? Boolean(opts.once) : false;
    if (!map.has(type)) map.set(type, []);
    const list = map.get(type);
    if (!list.some((x) => x.fn === fn && x.capture === capture)) {
      list.push({ fn, capture, once });
    }
  }
  function removeListener(map, type, fn, opts) {
    const capture = typeof opts === "boolean" ? opts : Boolean(opts?.capture);
    const list = map.get(type);
    if (!list) return;
    const idx = list.findIndex((x) => x.fn === fn && x.capture === capture);
    if (idx >= 0) list.splice(idx, 1);
  }
  function fireMap(map, ev, wantCapture) {
    const list = [...(map.get(ev.type) || [])];
    for (const entry of list) {
      if (entry.capture !== wantCapture) continue;
      if (ev.immediateStopped) break;
      if (entry.once) {
        const cur = map.get(ev.type);
        const idx = cur ? cur.indexOf(entry) : -1;
        if (idx >= 0) cur.splice(idx, 1);
      }
      entry.fn(ev);
    }
  }

  // History stack supporting pushState, replaceState, and async back() -> popstate
  const histEntries = [{ hc: 1 }, { hc: 2 }];
  let histIndex = 1;
  let backCalls = 0;
  let skipPop = skipHistoryBackPop;
  const history = {
    get length() {
      return histEntries.length;
    },
    get state() {
      return histEntries[histIndex] ?? null;
    },
    pushState(state) {
      histEntries.splice(histIndex + 1);
      histEntries.push(state);
      histIndex = histEntries.length - 1;
    },
    replaceState(state) {
      histEntries[histIndex] = state;
    },
    back() {
      backCalls += 1;
      if (skipPop) return;
      if (histIndex > 0) {
        histIndex -= 1;
        const st = histEntries[histIndex];
        clock.setTimer(() => {
          win.dispatchEvent(makeEvent("popstate", { state: st, bubbles: false, cancelable: false }));
        }, 1);
      }
    },
  };

  function make2dCtx() {
    return {
      fillStyle: "",
      strokeStyle: "",
      lineWidth: 1,
      lineCap: "butt",
      lineJoin: "miter",
      font: "",
      textAlign: "left",
      textBaseline: "alphabetic",
      scale() {},
      fillRect() {},
      clearRect() {},
      drawImage() {},
      beginPath() {},
      rect() {},
      arc() {},
      moveTo() {},
      lineTo() {},
      fill() {},
      stroke() {},
      fillText() {},
      measureText(t) {
        return { width: (t || "").length * 10 };
      },
    };
  }

  function makeNode(tag, props = {}) {
    const listeners = new Map();
    const node = {
      nodeType: 1,
      tagName: tag.toUpperCase(),
      props,
      children: [],
      parentNode: null,
      style: {},
      dataset: {},
      classList: {
        contains: (c) => String(node.props.className || "").split(/\s+/).includes(c),
      },
      value: props.value ?? "",
      width: Number(props.width) || 300,
      height: Number(props.height) || 150,
      clientWidth: 380,
      clientHeight: 540,
      scrollHeight: 44,
      scrollTop: 0,
      selectionStart: 0,
      selectionEnd: 0,
      rect: { left: 0, top: 0, width: 380, height: 540, right: 380, bottom: 540 },
      ownerDocument: null,
      getBoundingClientRect() {
        return { ...this.rect };
      },
      getContext(kind) {
        return kind === "2d" ? make2dCtx() : null;
      },
      toBlob(cb, type = "image/png") {
        toBlobCount += 1;
        if (toBlobMode === "hang") return;
        if (toBlobMode === "null") {
          clock.setTimer(() => cb(null), 0);
          return;
        }
        clock.setTimer(() => cb(new FakeBlob([TINY_PNG], { type })), 0);
      },
      setPointerCapture() {},
      addEventListener(t, fn, opts) {
        addListener(listeners, t, fn, opts);
      },
      removeEventListener(t, fn, opts) {
        removeListener(listeners, t, fn, opts);
      },
      contains(other) {
        if (!other) return false;
        if (other === this) return true;
        return this.children.some((c) => typeof c === "object" && c && c.contains?.(other));
      },
      focus() {
        focusLog.push({ tag: this.tagName, ariaLabel: this.props?.["aria-label"] || null, t: clock.now });
        activeElement = this;
      },
      blur() {
        if (activeElement === this) activeElement = null;
      },
      setSelectionRange(a, b) {
        this.selectionStart = a;
        this.selectionEnd = b;
      },
      querySelector() {
        return null;
      },
      closest() {
        return null;
      },
    };
    return node;
  }

  const body = makeNode("body");
  const doc = {
    body,
    visibilityState: "visible",
    get activeElement() {
      return activeElement;
    },
    hasFocus: () => true,
    createElement(tag) {
      const el = makeNode(tag);
      el.ownerDocument = doc;
      return el;
    },
    addEventListener(type, fn, opts) {
      addListener(docListeners, type, fn, opts);
    },
    removeEventListener(type, fn, opts) {
      removeListener(docListeners, type, fn, opts);
    },
    querySelector() {
      return null;
    },
    dispatchEvent(ev) {
      ev.target = ev.target ?? body;
      fireMap(winListeners, ev, true);
      if (!ev.propagationStopped) fireMap(docListeners, ev, true);
      if (!ev.propagationStopped) fireMap(docListeners, ev, false);
      if (!ev.propagationStopped) fireMap(winListeners, ev, false);
      return !ev.defaultPrevented;
    },
  };
  body.ownerDocument = doc;

  const win = {
    innerWidth,
    innerHeight,
    document: doc,
    history,
    getSelection: () => null,
    addEventListener(type, fn, opts) {
      addListener(winListeners, type, fn, opts);
    },
    removeEventListener(type, fn, opts) {
      removeListener(winListeners, type, fn, opts);
    },
    dispatchEvent(ev) {
      const event = typeof ev === "string" ? makeEvent(ev) : ev;
      event.target = event.target ?? win;
      event.currentTarget = win;
      fireMap(winListeners, event, true);
      if (!event.propagationStopped) fireMap(winListeners, event, false);
      return !event.defaultPrevented;
    },
    listenerCount(type) {
      return (winListeners.get(type) || []).length;
    },
  };
  doc.defaultView = win;

  const FakeURL = {
    createObjectURL(blob) {
      const u = `blob:test/${++urlSeq}`;
      blobUrls.set(u, blob);
      return u;
    },
    revokeObjectURL(u) {
      blobUrls.delete(u);
    },
  };

  class FakeImage {
    constructor() {
      this.src = "";
      this.naturalWidth = 1200;
      this.naturalHeight = 900;
    }
    async decode() {
      return undefined;
    }
  }

  return {
    win,
    doc,
    body,
    history,
    FakeURL,
    FakeImage,
    makeNode,
    fireMap,
    winListeners,
    focusLog,
    blobUrls,
    get backCalls() {
      return backCalls;
    },
    resetBackCalls() {
      backCalls = 0;
    },
    setSkipPop(v) {
      skipPop = v;
    },
    setToBlobMode(m) {
      toBlobMode = m;
    },
    get toBlobCount() {
      return toBlobCount;
    },
  };
}

function makeReactHarness(dom) {
  const Fragment = Symbol.for("react.fragment");
  const Portal = Symbol.for("react.portal");
  let activeFiber = null;
  const pendingEffects = [];
  let dirty = false;

  function depsChanged(prev, next) {
    if (!prev || !next) return true;
    if (prev.length !== next.length) return true;
    for (let i = 0; i < prev.length; i++) {
      if (!Object.is(prev[i], next[i])) return true;
    }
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
        if (Array.isArray(c)) {
          for (const x of c) push(x);
        } else if (c !== null && c !== undefined && c !== false && c !== true) {
          flat.push(c);
        }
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
          if (!Object.is(f.states[i], next)) {
            f.states[i] = next;
            dirty = true;
          }
        },
      ];
    },
    useRef(init) {
      const f = activeFiber;
      const i = f.hookIdx++;
      if (!(i in f.states)) f.states[i] = { current: init };
      return f.states[i];
    },
    useMemo(fn, deps) {
      const f = activeFiber;
      const i = f.hookIdx++;
      const prev = f.states[i];
      if (!prev || depsChanged(prev.deps, deps)) {
        const val = fn();
        f.states[i] = { val, deps };
        return val;
      }
      return prev.val;
    },
    useCallback(fn, deps) {
      return React.useMemo(() => fn, deps);
    },
    useImperativeHandle(ref, create) {
      if (ref && typeof ref === "object") ref.current = create();
    },
    useEffect(fn, deps) {
      const f = activeFiber;
      const i = f.hookIdx++;
      const prev = f.effects[i];
      if (!prev || depsChanged(prev.deps, deps)) {
        pendingEffects.push({ fiber: f, idx: i, fn, deps, prev });
      }
    },
    useLayoutEffect(fn, deps) {
      React.useEffect(fn, deps);
    },
    useSyncExternalStore(subscribe, getSnapshot) {
      const f = activeFiber;
      const i = f.hookIdx++;
      const val = getSnapshot();
      const prev = f.states[i];
      if (!prev || prev.subscribe !== subscribe) {
        if (prev?.unsub) prev.unsub();
        const unsub = subscribe(() => {
          dirty = true;
        });
        f.states[i] = { subscribe, unsub, val };
      } else {
        prev.val = val;
      }
      return val;
    },
  };

  const ReactDOM = {
    createPortal(children) {
      return { type: Portal, key: null, props: { children } };
    },
  };

  const fibers = new Map();
  const hostNodes = new Map();

  function cleanupFiber(f) {
    for (const eff of Object.values(f.effects)) {
      if (typeof eff?.cleanup === "function") eff.cleanup();
    }
    for (const st of Object.values(f.states)) {
      if (st && typeof st.unsub === "function") st.unsub();
    }
    f.effects = {};
    f.states = {};
  }

  function renderNode(el, pathKey, seenFibers, seenHosts) {
    if (el === null || el === undefined || typeof el === "boolean") return null;
    if (typeof el === "string" || typeof el === "number") return String(el);
    if (Array.isArray(el)) {
      return el.map((c, i) => renderNode(c, `${pathKey}[${i}]`, seenFibers, seenHosts));
    }
    if (el.type === Fragment || el.type === Portal) {
      return renderNode(el.props.children, `${pathKey}.f`, seenFibers, seenHosts);
    }
    if (typeof el.type === "function") {
      const fKey = `${pathKey}:${el.type.name || "anon"}:${el.key ?? ""}`;
      seenFibers.add(fKey);
      let f = fibers.get(fKey);
      if (!f) {
        f = { states: {}, effects: {}, hookIdx: 0 };
        fibers.set(fKey, f);
      }
      f.hookIdx = 0;
      const prev = activeFiber;
      activeFiber = f;
      let out;
      try {
        out = el.type(el.props);
      } finally {
        activeFiber = prev;
      }
      return renderNode(out, fKey, seenFibers, seenHosts);
    }
    const hKey = `${pathKey}<${el.type}>:${el.key ?? ""}`;
    seenHosts.add(hKey);
    let domNode = hostNodes.get(hKey);
    if (!domNode) {
      domNode = dom.makeNode(el.type, el.props);
      domNode.ownerDocument = dom.doc;
      hostNodes.set(hKey, domNode);
    } else {
      domNode.props = el.props;
      if ("value" in el.props && el.props.value !== undefined) domNode.value = el.props.value;
      if ("width" in el.props && el.props.width !== undefined) domNode.width = Number(el.props.width);
      if ("height" in el.props && el.props.height !== undefined) domNode.height = Number(el.props.height);
    }
    if (el.props.ref && typeof el.props.ref === "object") {
      el.props.ref.current = domNode;
    }
    const kids = renderNode(el.props.children, hKey, seenFibers, seenHosts);
    const flatKids = (Array.isArray(kids) ? kids.flat(Infinity) : [kids]).filter(
      (c) => c !== null && c !== undefined,
    );
    domNode.children = flatKids.map((k) => {
      if (k && typeof k === "object" && k.domNode) {
        k.domNode.parentNode = domNode;
        return k.domNode;
      }
      return k;
    });
    return { tag: el.type, props: el.props, domNode, children: flatKids };
  }

  let rootRender = null;
  let tree = null;

  function flushEffects() {
    while (pendingEffects.length) {
      const eff = pendingEffects.shift();
      if (typeof eff.prev?.cleanup === "function") eff.prev.cleanup();
      const cleanup = eff.fn();
      eff.fiber.effects[eff.idx] = { deps: eff.deps, cleanup };
    }
  }

  function render() {
    let guard = 0;
    do {
      dirty = false;
      const seenFibers = new Set();
      const seenHosts = new Set();
      tree = renderNode(rootRender(), "root", seenFibers, seenHosts);
      for (const [k, f] of [...fibers.entries()]) {
        if (!seenFibers.has(k)) {
          cleanupFiber(f);
          fibers.delete(k);
        }
      }
      for (const [k, node] of [...hostNodes.entries()]) {
        if (!seenHosts.has(k)) {
          if (dom.doc.activeElement === node) node.blur();
          hostNodes.delete(k);
        }
      }
      flushEffects();
      guard += 1;
    } while (dirty && guard < 25);
    return tree;
  }

  function mount(fn) {
    rootRender = fn;
    return render();
  }

  function unmount() {
    for (const f of fibers.values()) cleanupFiber(f);
    fibers.clear();
    hostNodes.clear();
    tree = null;
  }

  return { React, ReactDOM, mount, render, unmount, getTree: () => tree };
}

function findAll(node, pred, out = []) {
  if (!node || typeof node !== "object") return out;
  if (Array.isArray(node)) {
    for (const x of node) findAll(x, pred, out);
    return out;
  }
  if (pred(node)) out.push(node);
  if (Array.isArray(node.children)) {
    for (const c of node.children) findAll(c, pred, out);
  }
  return out;
}

function textOf(node) {
  if (node === null || node === undefined) return "";
  if (typeof node === "string" || typeof node === "number") return String(node);
  if (Array.isArray(node)) return node.map(textOf).join("");
  return textOf(node.children);
}

function makeEnv(opts = {}) {
  const clock = makeFakeClock();
  const dom = makeFakeDom(clock, opts);
  const harness = makeReactHarness(dom);
  const cache = new Map();
  let platform = opts.platform ?? "android";
  const savedFiles = [];
  const repliesAdded = [];
  const toasts = [];
  let closeImageCalls = 0;
  let saveCounter = 0;

  const notes = [];
  const apiStub = {
    sketchNote: async (...a) => { notes.push(a); },
    draft: async () => "",
    setDraft: async () => {},
    composing: async () => {},
    setDraftCaptures: async () => {},
    fileInfo: async (src) => {
      const rec = savedFiles.find((f) => f.path === src);
      return { name: rec?.name ?? path.basename(src), bytes: rec?.data?.length ?? 100 };
    },
    filePreview: async () => TINY_PNG.slice().buffer,
    savePasted: async (name, data) => {
      const p = `/data/pasted/${++saveCounter}-${name}`;
      savedFiles.push({ path: p, name, data: new Uint8Array(data) });
      return p;
    },
    clipboardText: async () => null,
    clipboardImage: async () => null,
    ...(opts.apiOverrides || {}),
  };

  const realPaths = new Set([
    path.resolve("src/lib/pngmeta.ts"),
    path.resolve("src/lib/sketch.ts"),
    path.resolve("src/lib/sketchAttach.ts"),
    path.resolve("src/lib/sketchInput.ts"),
    path.resolve("src/lib/sketchOpen.ts"),
    path.resolve("src/lib/photo.ts"),
    path.resolve("src/lib/ctxmenu.ts"),
    path.resolve("src/lib/optionsDraft.ts"),
    path.resolve("src/components/HubHelp.tsx"),
    path.resolve("src/components/OptionsComposer.tsx"),
    path.resolve("src/components/pinchmath.ts"),
    path.resolve("src/components/Sketch.tsx"),
    path.resolve("src/components/Composer.tsx"),
  ]);

  function resolveMod(fromFull, id) {
    if (id === "react") return harness.React;
    if (id === "react-dom") return harness.ReactDOM;
    if (id === "react-dom/client") return { createRoot: () => ({ render() {}, unmount() {} }) };
    if (id.endsWith(".css")) return {};
    if (id === "./Guide") return { openGuide: () => {} };
    const base = path.dirname(fromFull);
    for (const ext of ["", ".ts", ".tsx", ".js"]) {
      const cand = path.resolve(base, id + ext);
      if (realPaths.has(cand)) return loadReal(cand);
    }
    if (id.endsWith("/api")) return { api: apiStub, androidApp: () => platform === "android", isWeb: false, newId: () => "id-1" };
    if (id.endsWith("/icons")) {
      return { Icon: ({ name }) => harness.React.createElement("span", { className: "ic", "data-ic": name }) };
    }
    if (id.endsWith("/format")) {
      return {
        bytes: (n) => `${n} B`,
        fileTitle: (n) => n,
        isLong: () => false,
        MAX_FILES: 10,
        num: (n) => String(n),
        utf8Len: (s) => Buffer.byteLength(s || "", "utf8"),
      };
    }
    if (id.endsWith("/images")) {
      return {
        imageType: () => "image/png",
        isImage: (n) => /\.(png|jpe?g|gif|webp)$/i.test(n || ""),
        isPastedImage: () => false,
        MAX_PASTED_BYTES: 64 * 1024 * 1024,
        needsNativePaste: () => false,
        pastedFiles: () => [],
        pastedName: () => "pasted.png",
        thumbable: () => true,
        useFilePreview: () => "blob:thumb",
        previewBlob: async () => new FakeBlob([TINY_PNG], { type: "image/png" }),
        closeImage: () => {
          closeImageCalls += 1;
        },
      };
    }
    if (id.endsWith("/native")) {
      return {
        errText: (e) => (typeof e === "string" ? e : e instanceof Error ? e.message : String(e)),
        copyText: async () => {},
        openLink: async () => {},
        pickFiles: async () => [],
        takePhoto: async () => null,
      };
    }
    if (id.endsWith("/toast")) return { toast: (m, ms) => toasts.push(ms ? [m, ms] : m) };
    if (id.endsWith("/peers")) {
      return {
        displayName: (c, fallback) => c?.username || fallback,
        kindOf: () => "person",
        limitFor: () => null,
        msgTime: () => 0,
        preview: (m) => m?.body || "",
      };
    }
    if (id.endsWith("/chatkey")) return { contactOf: (p) => p, threadOf: () => null };
    if (id.endsWith("/threads")) return { findThread: () => null };
    if (id.endsWith("/mentions")) {
      return {
        activeMentionToken: () => null,
        completeMentionText: (t) => ({ text: t, caret: t.length }),
        extractMentionRecency: () => new Map(),
        filterMentionContacts: () => [],
        mentionContacts: () => [],
        MENU_STEP: 20,
        useAccountMentions: () => new Map(),
      };
    }
    if (id.endsWith("/replies")) return { foldAt: () => 3 };
    if (id.endsWith("/questions")) return { cardOf: () => null };
    if (id.endsWith("/store")) {
      const snap = {
        directory: [],
        chats: [],
        byAddr: new Map(),
        threads: [],
        state: { me: { address: "me.111111" }, hubs: [] },
      };
      return {
        noteDraft: () => {},
        usePreparation: () => null,
        getPreparation: () => null,
        submitOutgoing: () => {},
        clearPreparation: () => {},
        getSnap: () => snap,
        useSnap: () => snap,
        usePendingRestore: () => null,
        registerUnsentBox: () => () => {},
        takeRestore: () => {},
        holdsDraft: () => false,
      };
    }
    if (id.endsWith("/answers")) {
      return {
        addReplies: (peer, ids) => repliesAdded.push({ peer, ids: Array.from(ids) }),
        setReplies: () => {},
      };
    }
    if (id === "./ui") {
      return {
        FeedAvatar: () => null,
        ThreadMark: () => null,
        KindGlyph: () => null,
        PeerAvatar: () => null,
        Switch: ({ on, disabled, label, onChange }) =>
          harness.React.createElement("button", {
            type: "button",
            role: "switch",
            "aria-checked": !!on,
            "aria-label": label,
            disabled,
            onClick: () => !disabled && onChange?.(!on),
          }),
        Modal: ({ className, children }) => harness.React.createElement("div", { className: "modal " + (className || "") }, children),
        ModalHead: ({ title, children }) => harness.React.createElement("div", { className: "modal-h" }, title, children),
        PlatformCtx: { Provider: ({ children }) => children },
        useIsWindowsDesktop: () => false,
        useOs: () => (platform === "android" ? "android" : "windows"),
        usePlatform: () => platform,
        useWeb: () => false,
      };
    }
    if (id.endsWith("/refresh")) {
      return {
        refreshKey: (...parts) => parts.join(":"),
        useRestoredRefreshState: () => null,
        useRefreshState: () => {},
      };
    }
    if (id.endsWith("/threadMentions")) {
      // threads in the composer's mention list; these tests open chats only, and type no @thread: or #
      return { threadMentionToken: () => null, hashThreadQuery: (q) => q, threadMentionCatalog: () => [], filterThreadMentions: () => [], hashMentionList: () => [] };
    }
    if (id.endsWith("/localOrgtree")) {
      // this PC's orgs (an org's own slug in a thread mention); none here
      return { useLocalOrgtree: () => ({ orgs: [] }) };
    }
    if (id.endsWith("/feedRefs")) {
      // B2's feed mentions in the composer; these tests open chats only, and type no # or @feed:
      return { feedMentionToken: () => null, feedListQueries: (tok, plain) => ({ query: plain, search: null }), rankFeedMentions: () => [], completeFeedMention: () => null };
    }
    if (id.endsWith("/pictures")) {
      // a feed row's picture in the mention list (B2)
      return { useFeedPicture: () => null };
    }
    if (id.endsWith("/feedview")) {
      // a feed's composer words (Feeds B3); these tests open chats only
      return { feedPlaceholder: (slug) => "Message #" + slug, feedFilesNote: (hub) => "Everyone on " + hub + " can open files you post here." };
    }
    if (id.endsWith("/VoiceNote")) {
      // the voice note button; these tests record nothing
      return { VoiceNote: () => null };
    }
    if (id.endsWith("/enterKey")) {
      return { sendsOnEnter: () => false, useEnterKey: () => "send" };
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
      module: mod,
      exports: mod.exports,
      React: harness.React,
      window: dom.win,
      document: dom.doc,
      history: dom.history,
      navigator: { userAgent: platform === "android" ? "Mozilla/5.0 (Linux; Android 15) AppleWebKit/537.36" : "Mozilla/5.0 (Windows NT 10.0)" },
      URL: dom.FakeURL,
      Image: dom.FakeImage,
      File: FakeFile,
      Blob: FakeBlob,
      AbortController,
      AbortSignal,
      ResizeObserver: class {
        constructor(cb) {
          this.cb = cb;
        }
        observe() {}
        disconnect() {}
      },
      getComputedStyle: () => ({ paddingLeft: "0", paddingRight: "0", paddingTop: "0", paddingBottom: "0" }),
      requestAnimationFrame: (fn) => (opts.frameAfter ? clock.setTimer(fn, opts.frameAfter) : clock.setTimer(fn, 16)),
      cancelAnimationFrame: (id) => clock.clearTimer(id),
      fetch: async (url) => ({
        blob: async () => dom.blobUrls.get(url) ?? new FakeBlob([TINY_PNG], { type: "image/png" }),
      }),
      createImageBitmap: async () => ({ width: 100, height: 100, close() {} }),
      HTMLElement: Object,
      HTMLInputElement: class {},
      HTMLTextAreaElement: class {},
      Element: Object,
      Node: Object,
      Event: class {},
      MouseEvent: class {},
      KeyboardEvent: class {},
      ClipboardEvent: class {},
      DataTransfer: class {},
      TextDecoder,
      TextEncoder,
      Uint8Array,
      Uint32Array,
      DataView,
      ArrayBuffer,
      performance: { now: () => clock.now },
      queueMicrotask,
      setTimeout: clock.setTimer,
      clearTimeout: clock.clearTimer,
      console,
      Promise,
      Set,
      Map,
      WeakMap,
      WeakSet,
      Object,
      Array,
      Date: class extends Date { static now() { return clock.now; } },
      Math,
      RegExp,
      JSON,
      Error,
      String,
      Number,
      Boolean,
    };
    vm.runInNewContext(js, sandbox, { filename: fullPath });
    cache.set(fullPath, mod.exports);
    return mod.exports;
  }

  const pngmeta = loadReal(path.resolve("src/lib/pngmeta.ts"));
  const sketchModel = loadReal(path.resolve("src/lib/sketch.ts"));
  const sketchOpen = loadReal(path.resolve("src/lib/sketchOpen.ts"));
  const { SketchHost, Sketch } = loadReal(path.resolve("src/components/Sketch.tsx"));
  const { Composer } = loadReal(path.resolve("src/components/Composer.tsx"));

  const CONTACT = {
    address: "maya.e71f2b",
    kind: "person",
    org_name: "",
    username: "Maya",
    blurb: "",
    online: true,
    last_seen: null,
    hubs: [],
  };

  function mountHost(renderCustom) {
    harness.mount(
      renderCustom ??
        (() =>
          harness.React.createElement(
            harness.React.Fragment,
            null,
            harness.React.createElement(Composer, {
              peer: CONTACT.address,
              c: CONTACT,
              hubs: [],
              msgs: [],
              replies: [],
              picked: [],
              cardState: () => "settled",
              pos: new Map(),
              onRemoveReply() {},
              onUnpick() {},
              onCancelReply() {},
              onSent() {},
            }),
            harness.React.createElement(SketchHost, null),
          )),
    );
  }

  const sketchScreen = () =>
    findAll(harness.getTree(), (n) => String(n.props?.className || "").includes("sketch-scr") || String(n.props?.className || "").includes("modal sketch"))[0] ?? null;
  const attachBtn = () =>
    findAll(sketchScreen(), (n) => n.tag === "button" && String(n.props?.className || "").includes("primary"))[0] ?? null;
  const cancelBtn = () =>
    findAll(sketchScreen(), (n) => n.tag === "button" && String(n.props?.className || "").includes("ghost"))[0] ?? null;
  const errBanner = () =>
    findAll(sketchScreen(), (n) => String(n.props?.className || "").includes("sk-err"))[0] ?? null;
  const canvasTop = () =>
    findAll(sketchScreen(), (n) => n.tag === "canvas" && String(n.props?.className || "").includes("sk-top"))[0] ?? null;
  const thumbs = () =>
    findAll(harness.getTree(), (n) => String(n.props?.className || "").includes("attthumb"));

  function drawStroke() {
    const c = canvasTop();
    assert.ok(c, "sketch canvas must be mounted");
    const target = c.domNode;
    c.props.onPointerDown(makeEvent("pointerdown", { target, currentTarget: target, clientX: 40, clientY: 40, pointerId: 1, pointerType: "touch", button: 0 }));
    c.props.onPointerMove(makeEvent("pointermove", { target, currentTarget: target, clientX: 160, clientY: 160, pointerId: 1, pointerType: "touch", button: 0 }));
    c.props.onPointerUp(makeEvent("pointerup", { target, currentTarget: target, clientX: 160, clientY: 160, pointerId: 1, pointerType: "touch", button: 0 }));
    harness.render();
  }

  return {
    clock,
    dom,
    harness,
    apiStub,
    pngmeta,
    sketchModel,
    sketchOpen,
    SketchHost,
    Sketch,
    Composer,
    CONTACT,
    savedFiles,
    notes,
    repliesAdded,
    toasts,
    get closeImageCalls() {
      return closeImageCalls;
    },
    mountHost,
    sketchScreen,
    attachBtn,
    cancelBtn,
    errBanner,
    canvasTop,
    thumbs,
    drawStroke,
  };
}

test("stalled api.savePasted never leaves Sketch stuck on Attaching… forever and ignores late completion", async () => {
  let resolveHungSave;
  const env = makeEnv({
    platform: "android",
    apiOverrides: {
      savePasted: () => new Promise((res) => { resolveHungSave = res; }),
    },
  });
  env.mountHost();

  env.sketchModel.requestSketch({
    peer: env.CONTACT.address,
    mode: "over",
    url: env.dom.FakeURL.createObjectURL(new FakeBlob([TINY_PNG], { type: "image/png" })),
    name: "photo.jpg",
    reply: "m-photo-1",
  });
  env.harness.render();
  await env.clock.flushMicrotasks();
  env.harness.render();
  env.drawStroke();

  const btn = env.attachBtn();
  assert.equal(textOf(btn), "Attach");
  btn.props.onClick();
  env.harness.render();
  await env.clock.advance(500);
  env.harness.render();

  assert.equal(textOf(env.attachBtn()), "Attaching…");
  assert.ok(resolveHungSave, "savePasted should have been invoked");

  // Advance well past any reasonable bounded attach timeout (60 virtual seconds)
  await env.clock.advance(60_000);
  env.harness.render();

  assert.ok(env.sketchScreen(), "sketch screen must stay open on timeout");
  assert.equal(textOf(env.attachBtn()), "Attach", "button must leave Attaching… after bounded timeout");
  assert.equal(env.attachBtn().props.disabled, false, "Attach must be retryable after timeout");
  assert.ok(env.errBanner() && /timed out/i.test(textOf(env.errBanner())), "must display timeout error");

  // Late completion of the timed-out IPC must NOT attach a ghost copy or close the sheet
  resolveHungSave("/data/pasted/late-ghost.png");
  await env.clock.advance(100);
  env.harness.render();
  assert.equal(env.thumbs().length, 0, "late timed-out savePasted must not attach a ghost copy");
  assert.ok(env.sketchScreen(), "late timed-out savePasted must not close the open sheet");

  // User can now back out / cancel cleanly (twice for dirty confirmation)
  env.cancelBtn().props.onClick();
  env.harness.render();
  env.cancelBtn().props.onClick();
  env.harness.render();
  assert.equal(Boolean(env.sketchScreen()), false, "Cancel must close sketch after timeout recovery");
});

test("stalled canvas.toBlob times out cleanly, keeps sheet open, and succeeds on retry", async () => {
  const env = makeEnv({ platform: "android" });
  env.mountHost();

  env.sketchModel.requestSketch({
    peer: env.CONTACT.address,
    mode: "over",
    url: env.dom.FakeURL.createObjectURL(new FakeBlob([TINY_PNG], { type: "image/png" })),
    name: "screenshot.png",
    reply: "m-shot-1",
  });
  env.harness.render();
  await env.clock.flushMicrotasks();
  env.harness.render();
  env.drawStroke();

  env.dom.setToBlobMode("hang");
  env.attachBtn().props.onClick();
  env.harness.render();
  assert.equal(textOf(env.attachBtn()), "Attaching…");

  await env.clock.advance(60_000);
  env.harness.render();
  assert.ok(env.sketchScreen(), "sheet stays open after toBlob timeout");
  assert.equal(textOf(env.attachBtn()), "Attach", "busy cleared after toBlob timeout");
  assert.ok(env.errBanner(), "error banner shown after toBlob timeout");

  // Retry succeeds once toBlob responds normally
  env.dom.setToBlobMode("ok");
  env.attachBtn().props.onClick();
  env.harness.render();
  await env.clock.advance(50);
  env.harness.render();

  assert.equal(Boolean(env.sketchScreen()), false, "sheet closes on retry success");
  assert.equal(env.thumbs().length, 1, "sketch is attached once on retry success");
});

test("rapid double-tap on Attach before re-render only exports and attaches once", async () => {
  let saveCalls = 0;
  const env = makeEnv({
    platform: "android",
    apiOverrides: {
      savePasted: async (name, data) => {
        saveCalls += 1;
        return `/data/pasted/${saveCalls}-${name}`;
      },
      fileInfo: async (src) => ({ name: path.basename(src), bytes: 1234 }),
    },
  });
  env.mountHost();

  env.sketchModel.requestSketch({ peer: env.CONTACT.address, mode: "blank" });
  env.harness.render();
  env.drawStroke();

  const btn = env.attachBtn();
  // Two clicks in the same turn before React commits busy=true
  btn.props.onClick();
  btn.props.onClick();
  env.harness.render();
  await env.clock.advance(50);
  env.harness.render();

  assert.equal(saveCalls, 1, "savePasted must be called only once on rapid double-tap");
  assert.equal(env.thumbs().length, 1, "only one attachment may be added");
  assert.equal(Boolean(env.sketchScreen()), false, "sketch screen closes cleanly");
});

test("SketchHost isolates per-request state on same peer+mode and clears Attaching… before onClose", async () => {
  let resolveFirstSave;
  let callN = 0;
  const env = makeEnv({
    platform: "android",
    apiOverrides: {
      savePasted: (name) => {
        callN += 1;
        if (callN === 1) return new Promise((res) => { resolveFirstSave = res; });
        return Promise.resolve(`/data/pasted/${callN}-${name}`);
      },
      fileInfo: async (src) => ({ name: path.basename(src), bytes: 420 }),
    },
  });
  env.mountHost();

  // Open Sketch-on-it #1, draw, tap Attach -> now busy ("Attaching…")
  env.sketchModel.requestSketch({
    peer: env.CONTACT.address,
    mode: "over",
    url: env.dom.FakeURL.createObjectURL(new FakeBlob([TINY_PNG], { type: "image/png" })),
    name: "first.png",
    reply: "m-1",
  });
  env.harness.render();
  await env.clock.flushMicrotasks();
  env.harness.render();
  env.drawStroke();
  env.attachBtn().props.onClick();
  env.harness.render();
  await env.clock.advance(10);
  env.harness.render();
  assert.equal(textOf(env.attachBtn()), "Attaching…");

  // Open Sketch-on-it #2 for the SAME peer and mode without an intervening null commit
  env.sketchModel.requestSketch({
    peer: env.CONTACT.address,
    mode: "over",
    url: env.dom.FakeURL.createObjectURL(new FakeBlob([TINY_PNG], { type: "image/png" })),
    name: "second.png",
    reply: "m-2",
  });
  env.harness.render();
  await env.clock.flushMicrotasks();
  env.harness.render();
  assert.equal(textOf(env.attachBtn()), "Attach", "fresh request for same peer+mode must never inherit stuck Attaching…");

  // Resolving the superseded #1 save must not attach or close #2
  resolveFirstSave("/data/pasted/stale-1.png");
  await env.clock.advance(20);
  env.harness.render();
  assert.ok(env.sketchScreen(), "superseded #1 completion must not close #2");
  assert.equal(env.thumbs().length, 0, "superseded #1 completion must not attach");

  // Direct Sketch component with deferred onClose: busy must still clear on success
  let closeCalls = 0;
  const env2 = makeEnv({ platform: "android" });
  env2.mountHost(() =>
    env2.harness.React.createElement(
      env2.harness.React.Fragment,
      null,
      env2.harness.React.createElement(env2.Composer, {
        peer: env2.CONTACT.address,
        c: env2.CONTACT,
        hubs: [],
        msgs: [],
        replies: [],
        picked: [],
        cardState: () => "settled",
        pos: new Map(),
        onRemoveReply() {},
        onUnpick() {},
        onCancelReply() {},
        onSent() {},
      }),
      env2.harness.React.createElement(env2.Sketch, {
        req: { peer: env2.CONTACT.address, mode: "blank" },
        onClose: () => {
          closeCalls += 1;
        },
      }),
    ),
  );
  env2.drawStroke();
  env2.attachBtn().props.onClick();
  env2.harness.render();
  await env2.clock.advance(50);
  env2.harness.render();
  assert.equal(closeCalls, 1, "onClose must be called on success");
  assert.equal(env2.thumbs().length, 1, "sketch attached");
  assert.equal(textOf(env2.attachBtn()), "Attach", "busy must reset even if parent defers unmount");
});

test("Android openSketch guards double-tap before popstate and falls back cleanly if popstate is skipped", async () => {
  const env = makeEnv({ platform: "android" });
  env.mountHost();

  const msg = { id: "m-img-1", peer: env.CONTACT.address };
  const att = { local_id: "a-1", name: "pic.jpg", bytes: TINY_PNG.length };
  // Push viewer history entry as AttImage does
  env.dom.history.pushState({ hc: 2, hcImage: "m-img-1/a-1" }, "");
  const leave = { close: () => env.dom.history.back(), android: true };

  // Two rapid taps before async popstate fires
  const p1 = env.sketchOpen.openSketch(msg, att, leave);
  await env.clock.flushMicrotasks();
  const p2 = env.sketchOpen.openSketch(msg, att, leave);
  await Promise.all([p1, p2]);

  assert.equal(env.dom.backCalls, 1, "double-tap before popstate must call history.back() only once");

  await env.clock.advance(20);
  env.harness.render();
  assert.ok(env.sketchScreen(), "sketch opens after single popstate");
  assert.equal(env.dom.history.state?.hc, 2, "conversation history depth must be preserved");

  // Close sketch cleanly
  env.sketchModel.requestSketch(null);
  env.harness.render();
  await env.clock.advance(20);

  // Now simulate Android WebView skipping popstate on history.back()
  const popListenersBefore = env.dom.win.listenerCount("popstate");
  env.dom.setSkipPop(true);
  env.dom.resetBackCalls();
  await env.sketchOpen.openSketch(msg, att, leave);
  await env.clock.advance(400);
  env.harness.render();

  assert.ok(env.sketchScreen(), "sketch must still open via fallback when popstate is skipped");
  assert.equal(env.closeImageCalls, 1, "fallback must close ImageViewer so it is not left open");
  // Unmount sketch and verify no dangling sketchOpen popstate listener remains
  // (advance past useBackCloses's 1000 ms eat-listener expiry since skipPop suppressed popstate)
  env.sketchModel.requestSketch(null);
  env.harness.render();
  await env.clock.advance(1100);
  assert.equal(env.dom.win.listenerCount("popstate"), popListenersBefore, "no leaked popstate listener");
});

test("Android Attach does not focus composer textarea behind closing sketch; Desktop keeps focus unchanged", async () => {
  // Android
  const androidEnv = makeEnv({ platform: "android" });
  androidEnv.mountHost();
  androidEnv.sketchModel.requestSketch({
    peer: androidEnv.CONTACT.address,
    mode: "over",
    url: androidEnv.dom.FakeURL.createObjectURL(new FakeBlob([TINY_PNG], { type: "image/png" })),
    name: "photo.jpg",
    reply: "m-r1",
  });
  androidEnv.harness.render();
  await androidEnv.clock.flushMicrotasks();
  androidEnv.harness.render();
  androidEnv.drawStroke();
  androidEnv.dom.focusLog.length = 0;

  androidEnv.attachBtn().props.onClick();
  androidEnv.harness.render();
  await androidEnv.clock.advance(50);
  androidEnv.harness.render();

  assert.equal(Boolean(androidEnv.sketchScreen()), false, "Android sketch closes after attach");
  assert.equal(androidEnv.thumbs().length, 1, "Android sketch attaches");
  assert.deepEqual(androidEnv.repliesAdded, [{ peer: androidEnv.CONTACT.address, ids: ["m-r1"] }]);
  assert.equal(
    androidEnv.dom.focusLog.filter((f) => f.tag === "TEXTAREA").length,
    0,
    "Android must not focus hidden composer textarea while closing Sketch",
  );

  // Desktop: unchanged — textarea IS focused on attach
  const desktopEnv = makeEnv({ platform: "desktop" });
  desktopEnv.mountHost();
  desktopEnv.sketchModel.requestSketch({
    peer: desktopEnv.CONTACT.address,
    mode: "over",
    url: desktopEnv.dom.FakeURL.createObjectURL(new FakeBlob([TINY_PNG], { type: "image/png" })),
    name: "photo.jpg",
    reply: "m-r2",
  });
  desktopEnv.harness.render();
  await desktopEnv.clock.flushMicrotasks();
  desktopEnv.harness.render();
  desktopEnv.drawStroke();
  desktopEnv.dom.focusLog.length = 0;

  desktopEnv.attachBtn().props.onClick();
  desktopEnv.harness.render();
  await desktopEnv.clock.advance(50);
  desktopEnv.harness.render();

  assert.equal(Boolean(desktopEnv.sketchScreen()), false, "Desktop sketch modal closes after attach");
  assert.equal(desktopEnv.thumbs().length, 1, "Desktop sketch attaches");
  assert.equal(
    desktopEnv.dom.focusLog.filter((f) => f.tag === "TEXTAREA").length,
    1,
    "Desktop must keep focusing the composer textarea on attach",
  );
});

test("tapping Attach while editing a pin note keeps focus on mousedown and exports the note in the PNG", async () => {
  const env = makeEnv({ platform: "android" });
  env.mountHost();

  env.sketchModel.requestSketch({
    peer: env.CONTACT.address,
    mode: "over",
    url: env.dom.FakeURL.createObjectURL(new FakeBlob([TINY_PNG], { type: "image/png" })),
    name: "screen.png",
    reply: "m-pin-1",
  });
  env.harness.render();
  await env.clock.flushMicrotasks();
  env.harness.render();

  // Switch to Pin tool via Android picker
  const toolPicker = findAll(env.sketchScreen(), (n) => n.tag === "button" && n.props["aria-label"] === "Tool")[0];
  toolPicker.props.onClick();
  env.harness.render();
  const pinOpt = findAll(env.sketchScreen(), (n) => n.tag === "button" && n.props["aria-label"] === "Pin")[0];
  pinOpt.props.onClick();
  env.harness.render();

  // Tap canvas to place pin #1 (enters inline editing mode)
  const c = env.canvasTop();
  c.props.onPointerDown(makeEvent("pointerdown", { target: c.domNode, currentTarget: c.domNode, clientX: 120, clientY: 140, pointerId: 2, pointerType: "touch", button: 0 }));
  c.props.onPointerUp(makeEvent("pointerup", { target: c.domNode, currentTarget: c.domNode, clientX: 120, clientY: 140, pointerId: 2, pointerType: "touch", button: 0 }));
  env.harness.render();

  // Type pin note WITHOUT pressing Enter
  const inlineInput = findAll(env.sketchScreen(), (n) => n.tag === "input" && String(n.props?.className || "").includes("sk-inline-in"))[0];
  assert.ok(inlineInput, "inline pin note field must be open");
  inlineInput.props.onChange({ target: { value: "fix overlap" } });
  env.harness.render();

  // Press Attach: mousedown must preventDefault so IME doesn't blur/shift the footer mid-tap
  const btn = env.attachBtn();
  assert.equal(btn.props.disabled, false, "Attach must be enabled while editing a pin");
  const mdEv = makeEvent("mousedown", { target: btn.domNode, currentTarget: btn.domNode });
  if (typeof btn.props.onMouseDown === "function") btn.props.onMouseDown(mdEv);
  assert.equal(mdEv.defaultPrevented, true, "Attach mousedown must preventDefault while inline field is open");

  btn.props.onClick();
  env.harness.render();
  await env.clock.advance(50);
  env.harness.render();

  assert.equal(Boolean(env.sketchScreen()), false, "sketch closes cleanly after attaching active pin edit");
  assert.equal(env.savedFiles.length, 1, "one PNG saved");
  const rawDoc = env.pngmeta.readTextChunk(env.savedFiles[0].data, env.sketchModel.SKETCH_KEY);
  const parsed = env.sketchModel.parseDoc(rawDoc);
  assert.ok(parsed, "exported PNG must carry valid hubchat-sketch chunk");
  assert.equal(parsed.strokes.length, 1, "active pin edit must be included in exported PNG");
  assert.equal(parsed.strokes[0].tool, "pin");
  assert.equal(parsed.strokes[0].text, "fix overlap");
});

test("savePasted failure shows error, clears Attaching…, keeps sheet open, and allows retry", async () => {
  let failOnce = true;
  const env = makeEnv({
    platform: "android",
    apiOverrides: {
      savePasted: async (name, data) => {
        if (failOnce) {
          failOnce = false;
          throw new Error("disk full");
        }
        const p = `/data/pasted/ok-${name}`;
        env.savedFiles.push({ path: p, name, data: new Uint8Array(data) });
        return p;
      },
    },
  });
  env.mountHost();

  env.sketchModel.requestSketch({ peer: env.CONTACT.address, mode: "blank" });
  env.harness.render();
  env.drawStroke();

  env.attachBtn().props.onClick();
  env.harness.render();
  await env.clock.advance(50);
  env.harness.render();

  assert.ok(env.sketchScreen(), "sheet stays open on failure");
  assert.equal(textOf(env.attachBtn()), "Attach", "busy clears on failure");
  assert.match(textOf(env.errBanner()), /disk full/i);
  assert.equal(env.thumbs().length, 0);

  // Retry succeeds
  env.attachBtn().props.onClick();
  env.harness.render();
  await env.clock.advance(50);
  env.harness.render();

  assert.equal(Boolean(env.sketchScreen()), false, "sheet closes on retry success");
  assert.equal(env.thumbs().length, 1, "sketch attaches on retry");
});

// ---- Attach that never hears of its own end (user 2026-12-23 mb00582b7bcd9: "sits on attaching... forever, but if i
// back out the attachment is there already"). What gets lost on the phone isn't known: here the box's answer does.
function loseTheAnswer(env) {
  const take = env.sketchModel.sketchTaker(env.CONTACT.address);
  env.sketchModel.registerBox(env.CONTACT.address, (...a) => { void take(...a); return new Promise(() => {}); });
}
async function startAttach(env) {
  env.sketchModel.requestSketch({ peer: env.CONTACT.address, mode: "blank" });
  env.harness.render();
  env.drawStroke();
  env.attachBtn().props.onClick();
  env.harness.render();
}

test("the sheet closes once the message box shows the picture, though its own answer is lost, and leaves one line", async () => {
  const env = makeEnv({ platform: "android" });
  env.mountHost();
  loseTheAnswer(env);
  await startAttach(env);
  await env.clock.advance(50);
  env.harness.render();
  await env.clock.advance(50);
  env.harness.render();
  assert.equal(env.thumbs().length, 1);
  assert.equal(Boolean(env.sketchScreen()), false, "no Attaching… over a picture that is there");
  assert.equal(env.notes.length, 1);
  const [what, step, ms, hidden] = env.notes[0];
  assert.deepEqual([what, step, hidden, ms < 1000], ["rescued", "shown", false, true]);
  await env.clock.advance(30_000);
  env.harness.render();
  assert.deepEqual([env.thumbs().length, env.notes.length], [1, 1], "nothing follows");
  assert.deepEqual(env.toasts, [["Your picture is attached. The drawing screen had got stuck (step: shown).", 10_000]], "a phone keeps no log: the user is told");
});

test("an Attach that ends by itself leaves no line", async () => {
  const env = makeEnv({ platform: "android" });
  env.mountHost();
  await startAttach(env);
  await env.clock.advance(50);
  env.harness.render();
  await env.clock.advance(30_000);
  env.harness.render();
  assert.deepEqual([Boolean(env.sketchScreen()), env.thumbs().length, env.notes.length, env.toasts.length], [false, 1, 0, 0]);
});

for (const [name, wake] of [
  ["coming back to the app", (env) => env.dom.doc.dispatchEvent(makeEvent("visibilitychange"))],
  ["a touch", (env) => env.dom.win.dispatchEvent(makeEvent("pointerdown"))],
  ["Back", (env) => env.dom.history.back()],
]) {
  test(`the 20 s limit counts while the app sleeps: ${name} ends a stalled Attach`, async () => {
    let finish;
    const env = makeEnv({ platform: "android", apiOverrides: { savePasted: () => new Promise((r) => { finish = r; }) } });
    env.mountHost();
    await startAttach(env);
    await env.clock.advance(50);
    env.clock.sleep(60_000);
    wake(env);
    await env.clock.advance(2_500);
    env.harness.render();
    assert.equal(textOf(env.attachBtn()), "Attach");
    assert.match(textOf(env.errBanner()), /timed out\. Try again\. \(step: save\)/);
    assert.deepEqual(env.toasts, [], "nothing was attached");
    assert.deepEqual(env.notes.map((n) => n.slice(0, 2)), [["timed out", "save"]]);
    finish("/data/pasted/late.png");
    await env.clock.advance(100);
    env.harness.render();
    assert.equal(env.thumbs().length, 0, "what comes later isn't attached");
  });
}

test("what finished while the app slept is taken, not refused at the limit", async () => {
  let finish;
  const env = makeEnv({ platform: "android", apiOverrides: { savePasted: () => new Promise((r) => { finish = r; }) } });
  env.mountHost();
  await startAttach(env);
  await env.clock.advance(50);
  env.clock.sleep(60_000);
  env.dom.doc.dispatchEvent(makeEvent("visibilitychange"));
  await env.clock.advance(300);
  finish("/data/pasted/late.png");
  await env.clock.advance(300);
  env.harness.render();
  assert.deepEqual([Boolean(env.sketchScreen()), env.thumbs().length, env.notes.length], [false, 1, 0]);
});

test("a failure after the picture is in the box doesn't leave the sheet open to attach it again", async () => {
  const env = makeEnv({ platform: "android" });
  env.mountHost();
  const take = env.sketchModel.sketchTaker(env.CONTACT.address);
  env.sketchModel.registerBox(env.CONTACT.address, async (...a) => { await take(...a); throw new Error("no answer"); });
  await startAttach(env);
  await env.clock.advance(50);
  env.harness.render();
  await env.clock.advance(50);
  env.harness.render();
  assert.deepEqual([Boolean(env.sketchScreen()), env.thumbs().length], [false, 1]);
  assert.deepEqual(env.notes.map((n) => n.slice(0, 2)), [["rescued", "failed"]]);
});

test("a desktop keeps a log: a rescue there says nothing on the screen", async () => {
  const env = makeEnv({ platform: "windows" });
  env.mountHost();
  loseTheAnswer(env);
  await startAttach(env);
  await env.clock.advance(50);
  env.harness.render();
  await env.clock.advance(50);
  assert.deepEqual([env.notes.length, env.toasts.length], [1, 0]);
});

test("a closed sheet whose screen isn't drawn again leaves a line, and tells the user with the next frame", async () => {
  const env = makeEnv({ platform: "android", frameAfter: 9_000 });
  env.mountHost();
  await startAttach(env);
  await env.clock.advance(50);
  env.harness.render();
  await env.clock.advance(5_000);
  assert.deepEqual([Boolean(env.sketchScreen()), env.notes.map((n) => n.slice(0, 2))], [false, [["not drawn", "taken"]]]);
  assert.deepEqual(env.toasts, []);
  await env.clock.advance(5_000);
  assert.deepEqual(env.toasts, [["Your picture is attached. The drawing screen had got stuck (step: not drawn).", 10_000]]);
});

test("an app that slept right after Attach isn't taken for a stuck screen", async () => {
  const env = makeEnv({ platform: "android", frameAfter: 3_100 });
  env.mountHost();
  await startAttach(env);
  await env.clock.advance(50);
  env.harness.render();
  assert.equal(Boolean(env.sketchScreen()), false);
  env.clock.sleep(60_000, "timers are due at once");
  await env.clock.advance(20_000);
  assert.deepEqual([env.notes, env.toasts], [[], []]);
});
