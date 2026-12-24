// Headless real-module tests for mobile Attach button while soft keyboard is open
// (@ticket:orgtree/hubchat-mobile-tapping-attach-while-the-keyboard):
// - Real Composer.tsx + real CtxMenu.tsx + real lib/ctxmenu.ts + real lib/photo.ts
// - Simulates Android soft keyboard open (textarea focused, shrunk viewport),
//   tapping Attach (pointerdown/mousedown/mouseup/click), layout shift if blur
//   occurs mid-press, async IME hide firing window resize/blur/IME keydown,
//   scrim/Escape/item dismissal without touch click-through, and desktop popover
//   dismissal controls.
import test from "node:test";
import assert from "node:assert/strict";
import { createRequire } from "node:module";
import { existsSync, readFileSync } from "node:fs";
import vm from "node:vm";
import path from "node:path";

const require = createRequire(
  path.resolve(process.env.HUBCHAT_DEPENDENCY_ROOT || ".", "package.json"),
);
const ts = require("typescript");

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
    key: init.key ?? "",
    ctrlKey: !!init.ctrlKey,
    metaKey: !!init.metaKey,
    shiftKey: !!init.shiftKey,
    altKey: !!init.altKey,
    repeat: !!init.repeat,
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

function makeFakeDom({ innerWidth = 412, innerHeight = 480 } = {}) {
  const winListeners = new Map();
  const docListeners = new Map();
  let activeElement = null;
  let width = innerWidth;
  let height = innerHeight;

  function addListener(map, type, fn, opts) {
    const capture = typeof opts === "boolean" ? opts : Boolean(opts?.capture);
    if (!map.has(type)) map.set(type, []);
    const list = map.get(type);
    if (!list.some((x) => x.fn === fn && x.capture === capture)) {
      list.push({ fn, capture });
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
      entry.fn(ev);
    }
  }

  function makeNode(tag, props = {}) {
    const node = {
      nodeType: 1,
      tagName: tag.toUpperCase(),
      props,
      children: [],
      parentNode: null,
      style: {},
      value: props.value ?? "",
      selectionStart: 0,
      selectionEnd: 0,
      scrollHeight: 44,
      clientHeight: 44,
      scrollTop: 0,
      rect: { left: 16, top: height - 52, width: 44, height: 44, right: 60, bottom: height - 8 },
      ownerDocument: null,
      blurListeners: [],
      focusListeners: [],
      getBoundingClientRect() {
        return { ...this.rect };
      },
      contains(other) {
        if (!other) return false;
        if (other === this) return true;
        return this.children.some((c) => typeof c === "object" && c && c.contains?.(other));
      },
      focus() {
        if (activeElement === this) return;
        const prev = activeElement;
        activeElement = this;
        if (prev) {
          for (const fn of [...prev.blurListeners]) fn(makeEvent("blur", { target: prev, bubbles: false }));
        }
        for (const fn of [...this.focusListeners]) fn(makeEvent("focus", { target: this, bubbles: false }));
      },
      blur() {
        if (activeElement !== this) return;
        activeElement = null;
        for (const fn of [...this.blurListeners]) fn(makeEvent("blur", { target: this, bubbles: false }));
      },
      setSelectionRange(a, b) {
        this.selectionStart = a;
        this.selectionEnd = b;
      },
      querySelector() {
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
    get innerWidth() {
      return width;
    },
    set innerWidth(v) {
      width = v;
    },
    get innerHeight() {
      return height;
    },
    set innerHeight(v) {
      height = v;
    },
    document: doc,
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

  return { win, doc, body, makeNode, fireMap, winListeners, docListeners };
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
    } while (dirty && guard < 20);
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

function makeModuleLoader(dom, React, ReactDOM, opts = {}) {
  const cache = new Map();
  const sketchRequests = [];
  const pickFilesCalls = [];
  const takePhotoCalls = [];
  let platform = opts.platform ?? "android";
  let web = opts.web ?? false;
  let preparation = opts.preparation ?? null;

  const ctxmenuModPath = path.resolve("src/lib/ctxmenu.ts");
  const photoModPath = path.resolve("src/lib/photo.ts");
  const optionsDraftModPath = path.resolve("src/lib/optionsDraft.ts");
  const optionsComposerCompPath = path.resolve("src/components/OptionsComposer.tsx");
  const composerModPath = path.resolve("src/components/Composer.tsx");
  const ctxMenuCompPath = path.resolve("src/components/CtxMenu.tsx");

  const apiStub = {
    draft: async () => "",
    setDraft: async () => {},
    composing: async () => {},
    setDraftCaptures: async () => {},
    fileInfo: async (src) => ({ name: path.basename(src), bytes: 100 }),
    filePreview: async () => new ArrayBuffer(0),
    savePasted: async () => "/tmp/pasted.png",
    clipboardText: async () => null,
    clipboardImage: async () => null,
  };

  function resolveMock(fromFull, id) {
    if (id === "react") return React;
    if (id === "react-dom") return ReactDOM;
    const base = path.dirname(fromFull);
    for (const ext of ["", ".ts", ".tsx", ".js"]) {
      const cand = path.resolve(base, id + ext);
      if (
        cand === ctxmenuModPath ||
        cand === photoModPath ||
        cand === optionsDraftModPath ||
        cand === optionsComposerCompPath ||
        cand === composerModPath ||
        cand === ctxMenuCompPath
      ) {
        return loadReal(cand);
      }
    }
    if (id.endsWith("/api")) return { api: apiStub, isWeb: web, newId: () => "id-1" };
    if (id.endsWith("/icons")) {
      return {
        Icon: ({ name }) => React.createElement("span", { className: "ic", "data-ic": name }),
      };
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
        isImage: () => false,
        isPastedImage: () => false,
        MAX_PASTED_BYTES: 64 * 1024 * 1024,
        needsNativePaste: () => false,
        pastedFiles: () => [],
        pastedName: () => "pasted.png",
        thumbable: () => false,
        useFilePreview: () => null,
      };
    }
    if (id.endsWith("/native")) {
      return {
        errText: (e) => String(e),
        copyText: async () => {},
        pickFiles: async () => {
          pickFilesCalls.push(1);
          return [];
        },
        takePhoto: async () => {
          takePhotoCalls.push(1);
          return null;
        },
      };
    }
    if (id.endsWith("/toast")) return { toast: () => {} };
    if (id.endsWith("/peers")) {
      return {
        displayName: (c, fallback) => c?.username || fallback,
        kindOf: () => "person",
        limitFor: () => null,
        msgTime: () => 0,
        preview: (m) => m?.body || "",
      };
    }
    if (id.endsWith("/chatkey")) {
      return { contactOf: (p) => p, threadOf: () => null };
    }
    if (id.endsWith("/threads")) {
      return { findThread: () => null };
    }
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
        usePreparation: () => preparation,
        getPreparation: () => preparation,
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
    if (id.endsWith("/answers")) return { addReplies: () => {}, setReplies: () => {} };
    if (id.endsWith("/sketchAttach")) return { attachStep: () => {}, sketchLanded: () => {} };
    if (id.endsWith("/sketch")) {
      return {
        isSketchName: () => false,
        registerBox: () => () => {},
        requestSketch: (req) => sketchRequests.push(req),
      };
    }
    if (id === "./HubHelp") {
      return { useBackCloses: () => {} };
    }
    if (id === "./ui") {
      return {
        FeedAvatar: () => null,
        ThreadMark: () => null,
        KindGlyph: () => null,
        PeerAvatar: () => null,
        Switch: ({ on, disabled, label, onChange }) =>
          React.createElement("button", {
            type: "button",
            role: "switch",
            "aria-checked": !!on,
            "aria-label": label,
            disabled,
            onClick: () => !disabled && onChange?.(!on),
          }),
        useOs: () => (platform === "android" ? "android" : "windows"),
        usePlatform: () => platform,
        useWeb: () => web,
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
      require: (id) => resolveMock(fullPath, id),
      module: mod,
      exports: mod.exports,
      React,
      window: dom.win,
      document: dom.doc,
      navigator: opts.navigator ?? { userAgent: "" },
      get innerWidth() {
        return dom.win.innerWidth;
      },
      get innerHeight() {
        return dom.win.innerHeight;
      },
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
      File: class {},
      Blob: class {},
      URL: { createObjectURL: () => "blob:test" },
      performance: { now: () => 0 },
      queueMicrotask,
      setTimeout,
      clearTimeout,
      console,
      Promise,
      Set,
      Map,
      WeakSet,
      Object,
      Array,
      Date,
      Math,
      RegExp,
      JSON,
      Error,
      TextEncoder,
      Uint8Array,
      String,
      Number,
      Boolean,
    };
    vm.runInNewContext(js, sandbox, { filename: fullPath });
    cache.set(fullPath, mod.exports);
    return mod.exports;
  }

  const ctxmenu = loadReal(ctxmenuModPath);
  const { Composer } = loadReal(composerModPath);
  const { CtxMenu } = loadReal(ctxMenuCompPath);
  return {
    ctxmenu,
    Composer,
    CtxMenu,
    sketchRequests,
    pickFilesCalls,
    takePhotoCalls,
    setPlatform: (p) => { platform = p; },
    setPreparation: (p) => { preparation = p; },
  };
}

function mountApp(opts = {}) {
  const dom = makeFakeDom({ innerWidth: opts.innerWidth ?? 412, innerHeight: opts.innerHeight ?? 480 });
  const harness = makeReactHarness(dom);
  const mods = makeModuleLoader(dom, harness.React, harness.ReactDOM, opts);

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

  harness.mount(() =>
    harness.React.createElement(
      harness.React.Fragment,
      null,
      harness.React.createElement(mods.Composer, {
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
      harness.React.createElement(mods.CtxMenu, null),
    ),
  );

  const attachBtn = () =>
    findAll(harness.getTree(), (n) => n.tag === "button" && n.props["aria-label"] === "Attach")[0];
  const textarea = () => findAll(harness.getTree(), (n) => n.tag === "textarea")[0];
  const menu = () => findAll(harness.getTree(), (n) => n.props?.role === "menu")[0] ?? null;
  const scrim = () => findAll(harness.getTree(), (n) => n.props?.className === "sheet-scrim")[0] ?? null;
  const menuLabels = () =>
    findAll(menu(), (n) => n.props?.role === "menuitem").map((n) => textOf(n).trim());

  /** Dispatch a window-capture + target mousedown on a rendered host node. */
  function dispatchMouseDown(hostNode) {
    const ev = makeEvent("mousedown", { target: hostNode.domNode, currentTarget: hostNode.domNode });
    dom.fireMap(dom.winListeners, ev, true);
    harness.render();
    if (!ev.propagationStopped && typeof hostNode.props.onMouseDown === "function") {
      hostNode.props.onMouseDown(ev);
    }
    if (!ev.propagationStopped) {
      dom.fireMap(dom.winListeners, ev, false);
    }
    harness.render();
    // Realistic browser default action: unprevented mousedown on a button blurs textarea.
    if (!ev.defaultPrevented && dom.doc.activeElement === textarea()?.domNode) {
      textarea().domNode.blur();
      harness.render();
    }
    return ev;
  }

  function dispatchClick(hostNode) {
    if (hostNode.props.disabled) return null;
    const ev = makeEvent("click", { target: hostNode.domNode, currentTarget: hostNode.domNode });
    if (typeof hostNode.props.onClick === "function") {
      hostNode.props.onClick(ev);
    }
    harness.render();
    return ev;
  }

  function dispatchKeyDown(init) {
    const ev = makeEvent("keydown", { target: dom.doc.activeElement ?? dom.body, ...init });
    dom.win.dispatchEvent(ev);
    harness.render();
    return ev;
  }

  return {
    dom,
    harness,
    mods,
    attachBtn,
    textarea,
    menu,
    scrim,
    menuLabels,
    dispatchMouseDown,
    dispatchClick,
    dispatchKeyDown,
  };
}

test("Android touch tap on Attach with keyboard open keeps attachments menu open across IME resize", () => {
  const app = mountApp({ platform: "android", web: false, innerWidth: 412, innerHeight: 480 });
  const ta = app.textarea();
  const btn = app.attachBtn();
  assert.ok(ta && btn);

  // Soft keyboard is open: textarea focused, WebView shrunk to 480px by MainActivity.followKeyboard().
  let keyboardOpen = true;
  let pendingImeResize = false;
  ta.domNode.focus();
  ta.domNode.blurListeners.push(() => {
    if (keyboardOpen) {
      keyboardOpen = false;
      pendingImeResize = true;
    }
  });

  // Touch tap sequence: mousedown -> click (opens menu) -> Android IME hides and resizes WebView.
  app.dispatchMouseDown(btn);
  app.dispatchClick(btn);

  assert.ok(app.menu(), "attachments menu should mount on first tap");

  // MainActivity.followKeyboard() removes paddingBottom -> WebView grows from 480 to 820 -> window resize.
  assert.equal(pendingImeResize, true, "tapping Attach on mobile should dismiss the soft keyboard once the tap lands");
  app.dom.win.innerHeight = 820;
  app.dom.win.dispatchEvent(makeEvent("resize"));
  app.harness.render();

  assert.ok(app.menu(), "attachments bottom sheet must stay open after soft-keyboard dismissal resize");
  assert.equal(app.menu().props.className, "sheet contact-file-menu");
  assert.deepEqual(app.menuLabels(), ["Attach files", "Take a photo", "New Sketch", "Options"]);

  app.mods.ctxmenu.closeMenu();
  app.harness.unmount();
});

test("Android press on Attach keeps focus through mousedown so layout jump cannot swallow click", () => {
  const app = mountApp({ platform: "android", web: false, innerWidth: 412, innerHeight: 480 });
  const ta = app.textarea();
  const btn = app.attachBtn();

  // Simulate keyboard open at bottom of 480px viewport (Attach button sits at y = 428..472).
  let keyboardOpen = true;
  btn.domNode.rect = { left: 16, top: 428, width: 44, height: 44, right: 60, bottom: 472 };
  ta.domNode.focus();
  ta.domNode.blurListeners.push(() => {
    if (keyboardOpen) {
      keyboardOpen = false;
      app.dom.win.innerHeight = 820;
      // Composer drops to the bottom of the 820px viewport when keyboard hides.
      btn.domNode.rect = { left: 16, top: 768, width: 44, height: 44, right: 60, bottom: 812 };
      app.dom.win.dispatchEvent(makeEvent("resize"));
      app.harness.render();
    }
  });

  const tapY = 450;
  const md = app.dispatchMouseDown(btn);

  // If mousedown failed to call preventDefault(), textarea blurred mid-press and the button jumped away!
  assert.equal(md.defaultPrevented, true, "Attach button mousedown must call preventDefault() like Send");
  assert.equal(app.dom.doc.activeElement, ta.domNode, "textarea must stay focused until press completes");
  const r = btn.domNode.getBoundingClientRect();
  const hitOnRelease = tapY >= r.top && tapY <= r.bottom;
  assert.equal(hitOnRelease, true, "Attach button must stay under the finger until release");

  // Release hits button -> click runs -> menu opens, keyboard dismisses and resizes, menu stays open.
  if (hitOnRelease) app.dispatchClick(btn);
  assert.ok(app.menu(), "attachments menu must open on the first tap");
  assert.deepEqual(app.menuLabels(), ["Attach files", "Take a photo", "New Sketch", "Options"]);
  assert.equal(keyboardOpen, false, "keyboard dismisses once the sheet opens");

  app.mods.ctxmenu.closeMenu();
  app.harness.unmount();
});

test("Mobile Hubchat Web tab: tapping Attach with keyboard open dismisses keyboard and keeps sheet open across resize/blur", () => {
  const app = mountApp({
    platform: "android",
    web: true,
    innerWidth: 390,
    innerHeight: 460,
    navigator: { userAgent: "Mozilla/5.0 (iPhone; CPU iPhone OS 18_0 like Mac OS X) Mobile/15E148" },
  });
  const ta = app.textarea();
  const btn = app.attachBtn();
  ta.domNode.focus();

  const md = app.dispatchMouseDown(btn);
  assert.equal(md.defaultPrevented, true);
  app.dispatchClick(btn);
  assert.notEqual(app.dom.doc.activeElement, ta.domNode, "composer blurs on click so iOS overlay keyboard closes");

  app.dom.win.innerHeight = 844;
  app.dom.win.dispatchEvent(makeEvent("resize"));
  app.dom.win.dispatchEvent(makeEvent("blur"));
  app.harness.render();

  assert.ok(app.menu(), "mobile web attachments sheet must stay open after keyboard resize/blur");
  assert.deepEqual(app.menuLabels(), ["Attach files", "New Sketch", "Options"]);

  app.mods.ctxmenu.closeMenu();
  app.harness.unmount();
});

test("Android bottom sheet ignores IME composition teardown keys, window blur, wheel, and resize", () => {
  const app = mountApp({ platform: "android", web: false });
  app.dispatchClick(app.attachBtn());
  assert.ok(app.menu());

  app.dispatchKeyDown({ key: "Unidentified" });
  app.dispatchKeyDown({ key: "Process" });
  app.dispatchKeyDown({ key: "a", isComposing: true });
  app.dom.win.dispatchEvent(makeEvent("blur"));
  app.dom.win.dispatchEvent(makeEvent("wheel"));
  app.dom.win.dispatchEvent(makeEvent("resize"));
  app.harness.render();

  assert.ok(app.menu(), "Android sheet must not close on IME teardown keys, blur, wheel, or resize");

  app.mods.ctxmenu.closeMenu();
  app.harness.unmount();
});

test("Android bottom sheet dismisses cleanly via scrim click (not premature mousedown), item pick, Escape, and Back", () => {
  const app = mountApp({ platform: "android", web: false });

  // 1. Scrim absorbs mousedown without unmounting early (no click-through), closes on click.
  app.dispatchClick(app.attachBtn());
  const sc = app.scrim();
  assert.ok(sc, "Android sheet must render .sheet-scrim");
  app.dispatchMouseDown(sc);
  assert.ok(app.menu(), "scrim mousedown must not prematurely unmount Android sheet before click");
  app.dispatchClick(sc);
  assert.equal(app.menu(), null, "scrim click closes Android sheet");

  // 2. Picking New Sketch runs the action and closes the sheet.
  app.dispatchClick(app.attachBtn());
  const sketchBtn = findAll(app.menu(), (n) => n.props?.role === "menuitem" && textOf(n).includes("New Sketch"))[0];
  assert.ok(sketchBtn);
  app.dispatchClick(sketchBtn);
  assert.equal(app.menu(), null, "picking an item closes Android sheet");
  assert.equal(app.mods.sketchRequests.length, 1);

  // 3. Hardware Escape still closes Android sheet.
  app.dispatchClick(app.attachBtn());
  assert.ok(app.menu());
  app.dispatchKeyDown({ key: "Escape" });
  assert.equal(app.menu(), null, "Escape closes Android sheet");

  // 4. Android Back (closeMenu()) closes Android sheet.
  app.dispatchClick(app.attachBtn());
  assert.ok(app.menu());
  assert.equal(app.mods.ctxmenu.closeMenu(), true);
  app.harness.render();
  assert.equal(app.menu(), null, "closeMenu() closes Android sheet");

  app.harness.unmount();
});

test("Android non-composer CtxMenu sheet (e.g. picture/message menu) also survives keyboard resize", () => {
  const app = mountApp({ platform: "android", web: false, innerWidth: 412, innerHeight: 480 });
  app.mods.ctxmenu.openMenu(60, 220, [
    { label: "Copy", icon: "copy", run() {} },
    { label: "Download", icon: "download", run() {} },
  ]);
  app.harness.render();
  assert.ok(app.menu());

  app.dom.win.innerHeight = 820;
  app.dom.win.dispatchEvent(makeEvent("resize"));
  app.dom.win.dispatchEvent(makeEvent("blur"));
  app.harness.render();

  assert.ok(app.menu(), "any Android CtxMenu bottom sheet must survive keyboard resize/blur");
  assert.deepEqual(app.menuLabels(), ["Copy", "Download"]);

  app.mods.ctxmenu.closeMenu();
  app.harness.unmount();
});

test("Desktop control: Attach keeps textarea focused and popover still closes on outside mousedown, resize, blur, wheel, Escape", () => {
  const app = mountApp({ platform: "desktop", web: false, innerWidth: 1200, innerHeight: 800 });
  const ta = app.textarea();
  const btn = app.attachBtn();
  ta.domNode.focus();

  const md = app.dispatchMouseDown(btn);
  assert.equal(md.defaultPrevented, true, "desktop Attach mousedown keeps textarea focus");
  app.dispatchClick(btn);
  assert.equal(app.dom.doc.activeElement, ta.domNode, "desktop Attach click keeps textarea focused");
  assert.ok(app.menu());
  assert.equal(app.menu().props.className, "pop ctx");
  assert.equal(app.scrim(), null);
  assert.deepEqual(app.menuLabels(), ["Attach files", "New Sketch", "Options"]);

  // Resize closes desktop popover
  app.dom.win.dispatchEvent(makeEvent("resize"));
  app.harness.render();
  assert.equal(app.menu(), null, "resize still closes desktop popover");

  // Blur closes desktop popover
  app.dispatchClick(btn);
  assert.ok(app.menu());
  app.dom.win.dispatchEvent(makeEvent("blur"));
  app.harness.render();
  assert.equal(app.menu(), null, "blur still closes desktop popover");

  // Wheel closes desktop popover
  app.dispatchClick(btn);
  assert.ok(app.menu());
  app.dom.win.dispatchEvent(makeEvent("wheel"));
  app.harness.render();
  assert.equal(app.menu(), null, "wheel still closes desktop popover");

  // Outside mousedown closes desktop popover
  app.dispatchClick(btn);
  assert.ok(app.menu());
  const outsideEv = makeEvent("mousedown", { target: app.dom.body });
  app.dom.win.dispatchEvent(outsideEv);
  app.harness.render();
  assert.equal(app.menu(), null, "outside mousedown still closes desktop popover");

  // Escape closes desktop popover
  app.dispatchClick(btn);
  assert.ok(app.menu());
  app.dispatchKeyDown({ key: "Escape" });
  assert.equal(app.menu(), null, "Escape still closes desktop popover");

  app.harness.unmount();
});

test("Sending control: disabled Attach button does not open menu", () => {
  const app = mountApp({
    platform: "android",
    web: false,
    preparation: { phase: "preparing", total: 100, done: 20, name: "a.bin", message: { body: "", attachments: [] } },
  });
  const btn = app.attachBtn();
  assert.equal(btn.props.disabled, true);
  app.dispatchClick(btn);
  assert.equal(app.menu(), null);
  app.harness.unmount();
});
