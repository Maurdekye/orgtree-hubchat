// Headless tests for Android 17 (API 37+) Local Network Protection:
// - AndroidManifest.xml / build.gradle.kts / MainActivity.kt / ConnectionService.kt / android.rs wiring
// - Real renderer component behavior across all 4 permission states
//   ("not_needed" | "granted" | "can_ask" | "denied_permanently") in:
//   HubBanner, HubAdder, SetupFlow, HubReview, JoinLink, Settings > Hubs, and HubHelp
// - Contextual prompt only (never on cold start), Tailscale exclusion, and
//   auto-retry on resume (visibilitychange + hc-resume).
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

const read = (rel) => readFileSync(path.resolve(rel), "utf8");

function makeEventTarget() {
  const map = new Map();
  return {
    addEventListener(type, fn) {
      if (!map.has(type)) map.set(type, new Set());
      map.get(type).add(fn);
    },
    removeEventListener(type, fn) {
      map.get(type)?.delete(fn);
    },
    dispatchEvent(ev) {
      const type = typeof ev === "string" ? ev : ev.type;
      for (const fn of [...(map.get(type) || [])]) fn(ev);
    },
  };
}

function makeReactHarness() {
  const Fragment = Symbol.for("react.fragment");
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
      if (!(i in f.refs)) f.refs[i] = { current: init };
      return f.refs[i];
    },
    useEffect(fn, deps) {
      const f = activeFiber;
      const i = f.effectIdx++;
      const prev = f.effects[i];
      if (!prev || depsChanged(prev.deps, deps)) {
        pendingEffects.push({ fiber: f, idx: i, fn, deps });
      }
    },
    useCallback(fn) {
      return fn;
    },
    useMemo(fn) {
      return fn();
    },
    useId() {
      return "hc-id";
    },
    useSyncExternalStore(sub, getSnap) {
      const f = activeFiber;
      const i = f.subIdx++;
      if (!f.subs[i]) {
        const unsub = sub(() => {
          dirty = true;
        });
        f.subs[i] = unsub;
      }
      return getSnap();
    },
    createContext(def) {
      return {
        _default: def,
        Provider: ({ children }) => children,
      };
    },
    useContext(ctx) {
      return ctx._default;
    },
  };

  function makeFiber(type, key) {
    return {
      type,
      key,
      states: [],
      refs: [],
      effects: [],
      subs: [],
      children: new Map(),
      hookIdx: 0,
      effectIdx: 0,
      subIdx: 0,
    };
  }

  function cleanupFiber(fiber) {
    for (const ch of fiber.children.values()) cleanupFiber(ch);
    for (const ef of fiber.effects) {
      if (ef && typeof ef.cleanup === "function") ef.cleanup();
    }
    for (const unsub of fiber.subs) {
      if (typeof unsub === "function") unsub();
    }
    fiber.children.clear();
  }

  function renderTree(rootFiber, element) {
    function visit(node, parentFiber, slotKey) {
      if (node === null || node === undefined || typeof node !== "object") return node;
      if (Array.isArray(node)) {
        return node.map((child, idx) => visit(child, parentFiber, `${slotKey}[${idx}]`));
      }
      if (node.type === Fragment) {
        return {
          ...node,
          props: {
            ...node.props,
            children: visit(node.props?.children, parentFiber, `${slotKey}:frag`),
          },
        };
      }
      if (typeof node.type === "function") {
        const childId = `${slotKey}:${node.type.name || "anon"}:${node.key ?? ""}`;
        let fiber = parentFiber.children.get(childId);
        if (!fiber || fiber.type !== node.type || fiber.key !== (node.key ?? null)) {
          if (fiber) cleanupFiber(fiber);
          fiber = makeFiber(node.type, node.key ?? null);
          parentFiber.children.set(childId, fiber);
        }
        parentFiber._seen.add(childId);
        fiber.hookIdx = 0;
        fiber.effectIdx = 0;
        fiber.subIdx = 0;
        fiber._seen = new Set();
        const prev = activeFiber;
        activeFiber = fiber;
        let out;
        try {
          out = node.type(node.props);
        } finally {
          activeFiber = prev;
        }
        const rendered = visit(out, fiber, "root");
        for (const [k, ch] of [...fiber.children.entries()]) {
          if (!fiber._seen.has(k)) {
            cleanupFiber(ch);
            fiber.children.delete(k);
          }
        }
        return rendered;
      }
      return {
        ...node,
        props: {
          ...node.props,
          children: visit(node.props?.children, parentFiber, `${slotKey}:${String(node.type)}`),
        },
      };
    }
    rootFiber._seen = new Set();
    const tree = visit(element, rootFiber, "top");
    for (const [k, ch] of [...rootFiber.children.entries()]) {
      if (!rootFiber._seen.has(k)) {
        cleanupFiber(ch);
        rootFiber.children.delete(k);
      }
    }
    return tree;
  }

  function flushEffects() {
    while (pendingEffects.length) {
      const batch = pendingEffects.splice(0, pendingEffects.length);
      for (const ef of batch) {
        const prev = ef.fiber.effects[ef.idx];
        if (prev && typeof prev.cleanup === "function") prev.cleanup();
        const cleanup = ef.fn();
        ef.fiber.effects[ef.idx] = { deps: ef.deps, cleanup };
      }
    }
  }

  async function mount(renderFn) {
    const root = makeFiber("ROOT", null);
    let tree = renderTree(root, renderFn());
    flushEffects();
    const flush = async (rounds = 8) => {
      for (let i = 0; i < rounds; i++) {
        await new Promise((r) => setTimeout(r, 0));
        if (dirty || pendingEffects.length) {
          dirty = false;
          tree = renderTree(root, renderFn());
          flushEffects();
        }
      }
      tree = renderTree(root, renderFn());
      flushEffects();
      return tree;
    };
    await flush();
    return {
      get tree() {
        return tree;
      },
      rerender() {
        tree = renderTree(root, renderFn());
        flushEffects();
        return tree;
      },
      flush,
      unmount() {
        cleanupFiber(root);
      },
    };
  }

  return { React, mount };
}

function collectNodes(node, pred, out = []) {
  if (!node || typeof node !== "object") return out;
  if (Array.isArray(node)) {
    for (const x of node) collectNodes(x, pred, out);
    return out;
  }
  if (pred(node)) out.push(node);
  if (node.props && node.props.children !== undefined) {
    collectNodes(node.props.children, pred, out);
  }
  return out;
}

function textOf(node) {
  if (node === null || node === undefined || typeof node === "boolean") return "";
  if (typeof node === "string" || typeof node === "number") return String(node);
  if (Array.isArray(node)) return node.map(textOf).join("");
  if (typeof node === "object" && node.props && node.props.children !== undefined) {
    return textOf(node.props.children);
  }
  return "";
}

function findButton(tree, label) {
  const buttons = collectNodes(tree, (n) => n.type === "button");
  return buttons.find((b) => textOf(b).trim() === label || textOf(b).includes(label)) || null;
}

function createEnv(options = {}) {
  const { React, mount } = makeReactHarness();
  const docTarget = makeEventTarget();
  const winTarget = makeEventTarget();
  const storage = new Map();
  const localStorage = {
    getItem: (k) => (storage.has(k) ? storage.get(k) : null),
    setItem: (k, v) => storage.set(k, String(v)),
    removeItem: (k) => storage.delete(k),
  };
  const sessionStorage = {
    getItem: () => null,
    setItem: () => {},
    removeItem: () => {},
  };
  const doc = {
    visibilityState: "visible",
    hasFocus: () => true,
    ...docTarget,
  };
  const win = {
    ...winTarget,
    location: { search: "" },
  };
  const history = {
    state: { hc: 1 },
    pushState(s) {
      this.state = s;
    },
    back() {},
  };
  const platform = options.platform ?? "android";
  const toasts = [];
  let snap = options.snap ?? {
    ready: true,
    onboarding: false,
    error: null,
    state: {
      me: { id: "alex", address: "alex.111111", name: "Alex", about: "" },
      recovery_saved: true,
      read_receipts: true,
      status: "auto",
      language: "",
      notifications: { enabled: true, preview: true, sound: true },
      stay_connected: true,
      push: null,
      file_background_hint: null,
      device_name: "Pixel",
      device_maker: "Samsung",
      hubs: [],
      platform,
      os: platform === "android" ? "android" : "windows",
      shell: "tauri",
      key_lost: null,
      key_restored: false,
    },
    chats: [],
    byAddr: new Map(),
  };
  const snapSubs = new Set();
  const setSnap = (next) => {
    snap = next;
    for (const f of snapSubs) f();
  };

  const calls = {
    localNetworkPermission: 0,
    requestLocalNetworkPermission: 0,
    isLocalNetworkTarget: [],
    probeHub: [],
    probeLinkHubs: [],
    setupCheck: [],
    linkStart: [],
    openApp: [],
    retryNow: 0,
    addHub: [],
  };

  let perm = options.perm ?? "not_needed";
  let vpn = options.vpnActive !== undefined ? options.vpnActive : false;
  const pendingLinkCbs = new Set();
  const requestImpl = options.onRequest ?? (async () => perm);
  const localMap = options.localTargets ?? ((input) => {
    const s = String(input || "").toLowerCase();
    if (s.includes("100.") || s.includes(".ts.net") || s.includes("fd7a:115c:a1e0:") || s.includes("work-wsl")) {
      return false;
    }
    return (
      s.includes("192.168.") ||
      s.includes("10.") ||
      s.includes("172.16.") ||
      s.includes("169.254.") ||
      s.includes("fd12:") ||
      s.includes(".local") ||
      s.includes("star.neoja.com")
    );
  });

  const api = {
    localNetworkPermission: async () => {
      calls.localNetworkPermission++;
      return perm;
    },
    requestLocalNetworkPermission: async () => {
      calls.requestLocalNetworkPermission++;
      const next = await requestImpl();
      perm = next;
      return next;
    },
    isLocalNetworkTarget: async (input) => {
      calls.isLocalNetworkTarget.push(input);
      return Boolean(localMap(input));
    },
    probeHub: async (input) => {
      calls.probeHub.push(input);
      if (options.probeHub) return options.probeHub(input);
      return {
        result: "connected",
        url: input.includes("://") ? input : `http://${input}`,
        name: "Home Hub",
        max_attachment_bytes: 25 * 1024 * 1024,
        features: ["v2"],
        version: "2.9.0",
      };
    },
    probeLinkHubs: async (hubs, name) => {
      calls.probeLinkHubs.push({ hubs, name });
      if (options.probeLinkHubs) return options.probeLinkHubs(hubs, name);
      return {
        result: "connected",
        url: hubs[0],
        name: name || "Home Hub",
        max_attachment_bytes: 25 * 1024 * 1024,
        features: ["v2"],
        version: "2.9.0",
      };
    },
    addHub: async (input) => {
      calls.addHub.push(input);
      return input.includes("://") ? input : `http://${input}`;
    },
    retryNow: async () => {
      calls.retryNow++;
    },
    openApp: async (what) => {
      calls.openApp.push(what);
      return options.openAppResult ?? true;
    },
    vpnActive: async () => vpn,
    appInstalled: async () => options.appInstalled ?? true,
    parseLink: async (input) => {
      if (options.parseLink) return options.parseLink(input);
      const u = new URL(input);
      const hub = u.searchParams.get("hub");
      const hubs = u.searchParams.getAll("h");
      return {
        code: u.searchParams.get("code") || "AAAA-BBBB-CCCC-DDDD",
        hub,
        hubs: hubs.length ? hubs : hub ? [hub] : [],
        hub_name: u.searchParams.get("hubname") || "Home",
        role: u.searchParams.get("role") || "give",
      };
    },
    parseSetup: async (input) => {
      if (options.parseSetup) return options.parseSetup(input);
      const u = new URL(input);
      return {
        link: {
          hub: u.searchParams.get("hub"),
          org: u.searchParams.get("org") || "org.111111",
          orgname: u.searchParams.get("orgname") || "My Org",
          pc: u.searchParams.get("pc") || "home-pc",
          ts: u.searchParams.get("ts"),
          code: u.searchParams.get("code") || "ABCD-EFGH",
          net: u.searchParams.get("net") || "wifi",
          hubname: u.searchParams.get("hubname") || "home-pc",
        },
        error: null,
      };
    },
    setupCheck: async (hub, hubname) => {
      calls.setupCheck.push({ hub, hubname });
      if (options.setupCheck) return options.setupCheck(hub, hubname);
      return { reachable: true, name: hubname, error: null };
    },
    setupStart: async () => "org.111111",
    checkId: async () => ({ ok: true, error: null, max_len: 24 }),
    createIdentity: async () => "alex.111111",
    onLink: async () => () => {},
    linkStart: async (hub, name, code, hubs) => {
      calls.linkStart.push({ hub, name, code, hubs });
      return { code: code || "AAAA-BBBB-CCCC-DDDD", qr: "", hub };
    },
    linkCancel: async () => {},
    linkDiscard: async () => {},
    linkConfirm: async () => "alex.111111",
    setHubEnabled: async () => {},
    removeHub: async () => {},
    keyRestoredSeen: async () => {},
    setNotifications: async () => {},
    recoveryWords: async () => [],
    devices: async () => ({ this_device: "d1", devices: [] }),
    blocked: async () => [],
    ownLockdown: async () => [],
    logInfo: async () => ({
      active: false, verbose: false, default_verbose: false, pinned: false,
      dir: "", fallback: false, files: 0, bytes: 0, max_bytes: 0, retention_days: 7,
    }),
  };

  const moduleCache = new Map();
  const baseMocks = {
    react: React,
    "react-dom": { createPortal: (node) => node },
    "../api": { api, isWeb: false, isTauri: true },
    "./api": { api, isWeb: false, isTauri: true },
    "../lib/icons": {
      Icon: ({ name }) => React.createElement("i", { "data-icon": name }),
      Logo: () => null,
    },
    "./icons": {
      Icon: ({ name }) => React.createElement("i", { "data-icon": name }),
      Logo: () => null,
    },
    "../lib/native": {
      appVersion: async () => "1.7.5",
      autostart: { get: async () => false, set: async (v) => v },
      exitOnClose: { get: async () => false, set: async (v) => v },
      errText: (e) => (e instanceof Error ? e.message : String(e)),
      copyText: async () => {},
      openLink: async () => {},
      scanQr: async () => null,
      baseName: (s) => String(s || ""),
      pickKeyFile: async () => null,
      serverName: async () => "",
      suggestedHubs: async () => ({ listed: false, addresses: [] }),
    },
    "./native": {
      errText: (e) => (e instanceof Error ? e.message : String(e)),
      copyText: async () => {},
      openLink: async () => {},
      scanQr: async () => null,
    },
    "../lib/format": { bytes: (n) => `${n} B` },
    "../lib/peers": {
      displayName: (c) => c?.name || c?.address || "",
      hubVersion: () => "2.9.0",
      hubCls: (h) => h.state,
      hubStatusText: (h) => h.state,
      hubSummary: () => ({ text: "" }),
      splitAddr: (a) => [String(a || ""), ""],
    },
    "../lib/lockdown": { ownLockdownText: () => "" },
    "../lib/chatlink": { chatLink: (a) => a, chatLinkTarget: () => null },
    "../lib/followbottom": { scrollReport: () => "" },
    "./Block": { blockNeedsUpdate: () => false, canBlock: () => false, unblock: async () => {} },
    "../lib/signOut": {
      signOutText: () => "",
      stoppedText: () => ({ title: "", body: "", busy: "", retry: "" }),
      unreachedText: () => "",
    },
    "../lib/recoveryFile": {
      RECOVERY_FILE_ERROR: "Invalid recovery file",
      RECOVERY_FILE_LIMIT: 65536,
      recoveryFileWords: (s) => s,
    },
    "../lib/visibility": {
      usePendingLink: (cb) => {
        const ref = React.useRef(cb);
        ref.current = cb;
        React.useEffect(() => {
          const fn = (input) => ref.current(input);
          pendingLinkCbs.add(fn);
          return () => { pendingLinkCbs.delete(fn); };
        }, []);
      },
    },
    "../lib/mismatchFlow": { FINISH_IDENTITY_NOTICE: "", isMismatchRefusal: () => false },
    "../assets/desktop-footer-qr.png": "",
    "../assets/desktop-footer-qr.json": { x: 0, y: 0, w: 10, h: 10 },
    "../lib/theme": { setThemePref: () => {}, useThemePref: () => "system" },
    "../lib/enterKey": { setEnterKey: () => {}, useEnterKey: () => "send" },
    "../lib/translation": { LANGUAGES: [], languageName: (s) => s, translationCaption: () => ({ disabled: false, text: "" }) },
    "./PictureEditor": { PictureEditor: () => null },
    "./Changelog": { Changelog: () => null },
    "./Transfers": { TransfersPanel: () => null },
    "./StatusPicker": { pickStatus: () => {} },
    "../lib/store": {
      getSnap: () => snap,
      subscribeSnap: (f) => {
        snapSubs.add(f);
        return () => snapSubs.delete(f);
      },
      useSnap: () => React.useSyncExternalStore((f) => {
        snapSubs.add(f);
        return () => snapSubs.delete(f);
      }, () => snap),
      refreshState: async () => {},
      refreshAll: async () => {},
      refreshDirectory: async () => {},
      reloadAfterSwitch: async () => {},
      setOnboarding: () => {},
    },
    "./store": {
      getSnap: () => snap,
      subscribeSnap: (f) => {
        snapSubs.add(f);
        return () => snapSubs.delete(f);
      },
      useSnap: () => React.useSyncExternalStore((f) => {
        snapSubs.add(f);
        return () => snapSubs.delete(f);
      }, () => snap),
      refreshState: async () => {},
      refreshAll: async () => {},
      refreshDirectory: async () => {},
      reloadAfterSwitch: async () => {},
      setOnboarding: () => {},
    },
    "../lib/toast": { toast: (m) => toasts.push(m) },
    "./toast": { toast: (m) => toasts.push(m) },
    "../lib/updates": {
      ALLOW_TEXT: ["Allow", "text"],
      allowInstalls: () => {},
      installUpdate: async () => {},
      useCheckState: () => ({ k: "idle" }),
      useInstallStep: () => ({ k: "idle" }),
      useUpdate: () => null,
      useAutoChecks: () => true,
      setAutoChecks: () => {},
      checkForUpdate: async () => null,
    },
    "./HubHelp": {
      HubHelp: () => null,
      HubHelpLink: ({ label }) => React.createElement("button", { className: "link" }, label || "Help"),
      useBackCloses: () => {},
    },
    "./ui": {
      Addr: ({ a }) => React.createElement("span", null, a),
      Avatar: () => null,
      Confirm: ({ children }) => React.createElement("div", null, children),
      Modal: ({ children }) => React.createElement("div", { className: "modal" }, children),
      ModalHead: ({ title }) => React.createElement("div", { className: "modal-h" }, title),
      NoteCard: ({ children }) => React.createElement("div", { className: "note-card" }, children),
      QR: () => null,
      Switch: ({ on, onChange, label }) =>
        React.createElement("input", { type: "checkbox", checked: on, "aria-label": label, onChange: (e) => onChange(e.target.checked) }),
      pressKeys: (fn) => () => fn(),
      useDialogFocus: () => {},
      defaultDeviceName: () => "Android phone",
      useDeviceWord: () => (platform === "android" ? "phone" : "PC"),
      useIsWindowsDesktop: () => platform === "desktop",
      useNow: () => Date.now(),
      useOs: () => (platform === "android" ? "android" : "windows"),
      usePlatform: () => platform,
      useWeb: () => false,
    },
    "../lib/setup": {
      endSetup: () => {},
      hasActiveSetup: () => false,
      openAfterSetup: () => {},
      scanSetup: async () => {},
      updateHubchat: async () => {},
      openOther: async (w) => {
        await api.openApp(w);
      },
      wantLinkInstead: () => {},
      isSetupLink: () => false,
      startSetup: () => {},
      useLinkInstead: () => {},
    },
    "./Onboarding": { idFromName: (s) => s.toLowerCase() || "me" },
    "../lib/join": { endJoin: () => {}, routeLink: async () => ({ k: "join", p: {} }), startJoin: () => {} },
    "../lib/recovery": { copyWords: async () => {}, downloadWords: async () => {} },
    "./LinkDevice": {
      Acts: ({ children }) => React.createElement("div", { className: "acts" }, children),
      Lead: ({ children }) => React.createElement("p", { className: "lead" }, children),
      LinkDeviceModal: () => null,
      formatCode: (s) => s,
    },
    "./Guide": { openGuide: () => {}, closeGuide: () => {}, GuideBody: () => null },
  };

  function load(relPath) {
    const full = path.resolve(relPath);
    if (moduleCache.has(full)) return moduleCache.get(full).exports;
    const src = readFileSync(full, "utf8");
    const isTsx = full.endsWith(".tsx");
    const js = ts.transpileModule(src, {
      fileName: full,
      compilerOptions: {
        module: ts.ModuleKind.CommonJS,
        target: ts.ScriptTarget.ES2022,
        jsx: isTsx ? ts.JsxEmit.React : undefined,
      },
    }).outputText;
    const mod = { exports: {} };
    moduleCache.set(full, mod);
    const ctx = {
      React,
      require: (id) => {
        if (id.endsWith(".css")) return {};
        if (id in baseMocks) return baseMocks[id];
        const base = path.dirname(full);
        for (const ext of ["", ".ts", ".tsx", ".js"]) {
          const p = path.resolve(base, id + ext);
          if (existsSync(p)) {
            return load(path.relative(process.cwd(), p));
          }
        }
        throw new Error(`unexpected dependency in ${relPath}: ${id}`);
      },
      module: mod,
      exports: mod.exports,
      console,
      Error,
      Promise,
      Set,
      Map,
      Date,
      Math,
      Object,
      Array,
      RegExp,
      JSON,
      URL,
      Event: class Event {
        constructor(type) {
          this.type = type;
        }
      },
      setTimeout,
      clearTimeout,
      setInterval: () => 0,
      clearInterval: () => {},
      document: doc,
      window: win,
      history,
      localStorage,
      sessionStorage,
      navigator: { userAgent: platform === "android" ? "Mozilla/5.0 (Linux; Android 17)" : "Mozilla/5.0" },
    };
    vm.runInNewContext(js, ctx);
    return mod.exports;
  }

  return {
    React,
    mount,
    load,
    calls,
    toasts,
    doc,
    win,
    setPerm(next) {
      perm = next;
    },
    setVpnActive(next) {
      vpn = next;
    },
    deliverPendingLink(input) {
      for (const fn of [...pendingLinkCbs]) fn(input);
    },
    setSnap,
    resumeViaVisibility() {
      doc.visibilityState = "visible";
      doc.dispatchEvent({ type: "visibilitychange" });
    },
    resumeViaNative() {
      win.dispatchEvent({ type: "hc-resume" });
    },
  };
}

// ---------------------------------------------------------------------------
// 1. Android manifest, Kotlin, JNI, and docs contracts
// ---------------------------------------------------------------------------

test("Android manifest declares ACCESS_LOCAL_NETWORK while keeping targetSdk = 37", () => {
  const manifest = read("src-tauri/gen/android/app/src/main/AndroidManifest.xml");
  assert.match(manifest, /android\.permission\.ACCESS_LOCAL_NETWORK/);
  const gradle = read("src-tauri/gen/android/app/build.gradle.kts");
  assert.match(gradle, /compileSdk\s*=\s*37/);
  assert.match(gradle, /targetSdk\s*=\s*37/);
});

test("Kotlin bridge wires API 37+ LocalNetworkPermission, MainActivity launcher, hc-resume, and openApp(app_settings)", () => {
  const ktDir = "src-tauri/gen/android/app/src/main/java/dev/orgtree/hubchat/";
  assert.ok(existsSync(path.resolve(ktDir + "LocalNetworkPermission.kt")), "LocalNetworkPermission.kt exists");
  const lnKt = read(ktDir + "LocalNetworkPermission.kt");
  assert.match(lnKt, /ACCESS_LOCAL_NETWORK/);
  assert.match(lnKt, /LocalNetworkPermissionPolicy/);

  const mainKt = read(ktDir + "MainActivity.kt");
  assert.match(mainKt, /localNetworkPermissionLauncher|requestLocalNetworkPermission/);
  assert.match(mainKt, /LocalNetworkPermission\.onPermissionResult/);
  assert.match(mainKt, /hc-resume/);
  assert.ok(
    !mainKt.slice(mainKt.indexOf("override fun onCreate"), mainKt.indexOf("private fun followKeyboard")).includes("ACCESS_LOCAL_NETWORK"),
    "MainActivity.onCreate must never prompt for ACCESS_LOCAL_NETWORK at cold start",
  );

  const svcKt = read(ktDir + "ConnectionService.kt");
  assert.match(svcKt, /fun localNetworkPermission\(\)/);
  assert.match(svcKt, /fun requestLocalNetworkPermission\(requestId: String\)/);
  assert.match(svcKt, /external fun localNetworkPermissionResult/);
  assert.match(svcKt, /"app_settings"/);
  assert.match(svcKt, /ACTION_APPLICATION_DETAILS_SETTINGS/);
});

test("Rust Android JNI and Tauri commands expose local network permission and target classifier", () => {
  const androidRs = read("src-tauri/src/android.rs");
  assert.match(androidRs, /localNetworkPermission/);
  assert.match(androidRs, /requestLocalNetworkPermission/);
  assert.match(androidRs, /localNetworkPermissionResult/);

  const commandsRs = read("src-tauri/src/commands.rs");
  assert.match(commandsRs, /pub fn hc_local_network_permission/);
  assert.match(commandsRs, /pub async fn hc_request_local_network_permission/);
  assert.match(commandsRs, /pub async fn hc_is_local_network_target/);

  const webShell = read("crates/hubchat-web/src/shell.rs");
  assert.match(webShell, /"hc_local_network_permission"/);
  assert.match(webShell, /"hc_request_local_network_permission"/);
  assert.match(webShell, /"hc_is_local_network_target"/);
});

// ---------------------------------------------------------------------------
// 2. Cold-start non-prompting & HubBanner states
// ---------------------------------------------------------------------------

test("HubBanner handles not_needed, granted, can_ask, denied_permanently, Tailscale exclusion, cold start, and resume auto-retry", async () => {
  assert.ok(existsSync(path.resolve("src/lib/localNetwork.ts")), "src/lib/localNetwork.ts exists");

  const lanHub = {
    url: "http://192.168.1.200:7378",
    name: "Home LAN",
    state: "disconnected",
    error: "hub unreachable",
    retry_at_ms: Date.now() + 15000,
    max_attachment_bytes: 25 * 1024 * 1024,
    features: [],
  };
  const tsHub = {
    url: "http://work-wsl:7378",
    name: "Work WSL",
    state: "disconnected",
    error: "hub unreachable",
    retry_at_ms: Date.now() + 15000,
    max_attachment_bytes: 25 * 1024 * 1024,
    features: [],
  };

  // (a) not_needed -> ordinary unreachable banner
  {
    const env = createEnv({ perm: "not_needed" });
    env.setSnap({ ready: true, state: { ...createBaseState("android"), hubs: [lanHub] } });
    const ln = env.load("src/lib/localNetwork.ts");
    ln.startLocalNetworkWatch();
    const { HubBanner } = env.load("src/components/Banners.tsx");
    const m = await env.mount(() => env.React.createElement(HubBanner, null));
    const strip = collectNodes(m.tree, (n) => n.props?.role === "region")[0];
    assert.ok(strip, "HubBanner renders");
    assert.notEqual(strip.props["data-why"], "local-network");
    assert.equal(env.calls.requestLocalNetworkPermission, 0, "cold start never prompts");
    m.unmount();
  }

  // (b) granted -> ordinary unreachable banner
  {
    const env = createEnv({ perm: "granted" });
    env.setSnap({ ready: true, state: { ...createBaseState("android"), hubs: [lanHub] } });
    env.load("src/lib/localNetwork.ts").startLocalNetworkWatch();
    const { HubBanner } = env.load("src/components/Banners.tsx");
    const m = await env.mount(() => env.React.createElement(HubBanner, null));
    const strip = collectNodes(m.tree, (n) => n.props?.role === "region")[0];
    assert.notEqual(strip.props["data-why"], "local-network");
    assert.equal(env.calls.requestLocalNetworkPermission, 0);
    m.unmount();
  }

  // (c) can_ask on disconnected LAN hub -> local-network strip with Allow -> requests & retries on grant
  {
    const env = createEnv({
      perm: "can_ask",
      onRequest: async () => "granted",
    });
    env.setSnap({ ready: true, state: { ...createBaseState("android"), hubs: [lanHub] } });
    env.load("src/lib/localNetwork.ts").startLocalNetworkWatch();
    const { HubBanner } = env.load("src/components/Banners.tsx");
    const m = await env.mount(() => env.React.createElement(HubBanner, null));
    assert.equal(env.calls.requestLocalNetworkPermission, 0, "cold start never auto-prompts");
    const strip = collectNodes(m.tree, (n) => n.props?.["data-why"] === "local-network")[0];
    assert.ok(strip, "shows data-why=local-network strip");
    assert.match(textOf(strip), /Allow local network access/i);
    assert.match(textOf(strip), /Home LAN/);
    const allowBtn = findButton(strip, "Allow");
    assert.ok(allowBtn, "Allow button present");
    allowBtn.props.onClick();
    await m.flush();
    assert.equal(env.calls.requestLocalNetworkPermission, 1);
    assert.equal(env.calls.retryNow, 1, "grant immediately calls retryNow()");
    m.unmount();
  }

  // (d) denied_permanently on disconnected LAN hub -> Open settings + auto-retry on resume
  {
    const env = createEnv({ perm: "denied_permanently" });
    env.setSnap({ ready: true, state: { ...createBaseState("android"), hubs: [lanHub] } });
    env.load("src/lib/localNetwork.ts").startLocalNetworkWatch();
    const { HubBanner } = env.load("src/components/Banners.tsx");
    const m = await env.mount(() => env.React.createElement(HubBanner, null));
    const strip = collectNodes(m.tree, (n) => n.props?.["data-why"] === "local-network")[0];
    assert.ok(strip, "shows data-why=local-network strip on permanent denial");
    assert.match(textOf(strip), /Local network access is off/i);
    assert.match(textOf(strip), /Nearby devices/i);
    const settingsBtn = findButton(strip, "Open settings");
    assert.ok(settingsBtn, "Open settings button present");
    settingsBtn.props.onClick();
    await m.flush();
    assert.deepEqual(env.calls.openApp, ["app_settings"]);
    assert.equal(env.calls.retryNow, 0);

    // User enables Nearby devices in Android Settings and returns -> hc-resume triggers retryNow()
    env.setPerm("granted");
    env.resumeViaNative();
    await m.flush();
    assert.equal(env.calls.retryNow, 1, "resume after enabling permission auto-retries");
    m.unmount();
  }

  // (e) Tailscale hub disconnected while can_ask -> NEVER shows local-network strip
  {
    const env = createEnv({ perm: "can_ask", vpnActive: false });
    env.setSnap({ ready: true, state: { ...createBaseState("android"), hubs: [tsHub] } });
    env.load("src/lib/localNetwork.ts").startLocalNetworkWatch();
    const { HubBanner } = env.load("src/components/Banners.tsx");
    const m = await env.mount(() => env.React.createElement(HubBanner, null));
    const lnStrip = collectNodes(m.tree, (n) => n.props?.["data-why"] === "local-network");
    assert.equal(lnStrip.length, 0, "Tailscale hub must never trigger local-network banner");
    assert.equal(env.calls.requestLocalNetworkPermission, 0);
    m.unmount();
  }
});

// ---------------------------------------------------------------------------
// 3. HubAdder contextual prompt, soft/permanent denial cards, and resume auto-retry
// ---------------------------------------------------------------------------

test("HubAdder prompts in context for LAN/split-DNS hubs, renders soft & permanent denial cards, and auto-retries on resume", async () => {
  // (a) can_ask -> user grants in dialog -> connects in one flow
  {
    const env = createEnv({
      perm: "can_ask",
      onRequest: async () => "granted",
    });
    const { HubAdder } = env.load("src/components/HubAdder.tsx");
    const m = await env.mount(() =>
      env.React.createElement(HubAdder, { existing: [], initial: "star.neoja.com:7378" }),
    );
    assert.equal(env.calls.requestLocalNetworkPermission, 0, "does not prompt before Check");
    findButton(m.tree, "Check").props.onClick();
    await m.flush();
    assert.equal(env.calls.requestLocalNetworkPermission, 1, "requests permission in context on Check");
    assert.deepEqual(env.calls.probeHub, ["star.neoja.com:7378"], "probes immediately after grant");
    assert.match(textOf(m.tree), /Connected to Home Hub/);
    m.unmount();
  }

  // (b) soft denial (returns can_ask) -> shows Local network access needed card without probing; Allow re-prompts
  {
    let step = 0;
    const env = createEnv({
      perm: "can_ask",
      onRequest: async () => (++step === 1 ? "can_ask" : "granted"),
    });
    const { HubAdder } = env.load("src/components/HubAdder.tsx");
    const m = await env.mount(() =>
      env.React.createElement(HubAdder, { existing: [], initial: "http://192.168.1.200:7378" }),
    );
    findButton(m.tree, "Check").props.onClick();
    await m.flush();
    assert.equal(env.calls.probeHub.length, 0, "does not wait on blackholed SYN after denial");
    const txt = textOf(m.tree);
    assert.match(txt, /Local network access needed/);
    assert.match(txt, /Nearby devices/);
    assert.ok(findButton(m.tree, "Allow local network"), "Allow local network button shown");
    assert.ok(findButton(m.tree, "Try again"), "Try again button shown");
    assert.ok(findButton(m.tree, "Add anyway and keep trying"), "Add anyway button preserved");

    // Clicking Allow local network re-prompts and probes on grant
    findButton(m.tree, "Allow local network").props.onClick();
    await m.flush();
    assert.equal(env.calls.requestLocalNetworkPermission, 2);
    assert.deepEqual(env.calls.probeHub, ["http://192.168.1.200:7378"]);
    assert.match(textOf(m.tree), /Connected to Home Hub/);
    m.unmount();
  }

  // (c) permanent denial -> shows Local network access is off card + Open app settings + auto-retry on resume
  {
    const env = createEnv({ perm: "denied_permanently" });
    const { HubAdder } = env.load("src/components/HubAdder.tsx");
    const m = await env.mount(() =>
      env.React.createElement(HubAdder, { existing: [], initial: "192.168.1.200:7378" }),
    );
    findButton(m.tree, "Check").props.onClick();
    await m.flush();
    assert.equal(env.calls.requestLocalNetworkPermission, 0, "never calls request when permanently denied");
    assert.equal(env.calls.probeHub.length, 0);
    const txt = textOf(m.tree);
    assert.match(txt, /Local network access is off/);
    assert.match(txt, /Settings › Apps › Hubchat › Permissions › Nearby devices/);
    const openBtn = findButton(m.tree, "Open app settings");
    assert.ok(openBtn, "Open app settings button shown");
    openBtn.props.onClick();
    await m.flush();
    assert.deepEqual(env.calls.openApp, ["app_settings"]);

    // Returning from Settings with permission enabled auto-retries Check!
    env.setPerm("granted");
    env.resumeViaVisibility();
    await m.flush();
    assert.deepEqual(env.calls.probeHub, ["192.168.1.200:7378"], "auto-retries probe on resume");
    assert.match(textOf(m.tree), /Connected to Home Hub/);
    m.unmount();
  }

  // (d) Tailscale target while can_ask -> NEVER prompts, probes directly
  {
    const env = createEnv({ perm: "can_ask" });
    const { HubAdder } = env.load("src/components/HubAdder.tsx");
    const m = await env.mount(() =>
      env.React.createElement(HubAdder, { existing: [], initial: "http://work-wsl:7378" }),
    );
    findButton(m.tree, "Check").props.onClick();
    await m.flush();
    assert.equal(env.calls.requestLocalNetworkPermission, 0, "Tailscale hub never triggers local-network prompt");
    assert.deepEqual(env.calls.probeHub, ["http://work-wsl:7378"]);
    m.unmount();
  }
});

// ---------------------------------------------------------------------------
// 4. SetupFlow (net=wifi & resolved LAN) + HubReview + JoinLink + Settings > Hubs
// ---------------------------------------------------------------------------

test("SetupFlow requests permission for wifi/LAN hubs, shows soft/permanent cards, auto-retries on resume, and skips Tailscale", async () => {
  const wifiUrl = "hubchat://setup?v=1&hub=" + encodeURIComponent("http://192.168.1.200:7371") +
    "&org=org.1&orgname=MyOrg&pc=home-pc&code=ABCD-EFGH&net=wifi&hubname=home-pc";
  const tsUrl = "hubchat://setup?v=1&hub=" + encodeURIComponent("http://100.101.102.103:7371") +
    "&org=org.1&orgname=MyOrg&pc=home-pc&ts=a@b.c&code=ABCD-EFGH&net=tailscale&hubname=home-pc";

  // Soft denial -> Allow local network -> setupCheck runs
  {
    let step = 0;
    const env = createEnv({
      perm: "can_ask",
      onRequest: async () => (++step === 1 ? "can_ask" : "granted"),
    });
    const { SetupFlow } = env.load("src/components/SetupFlow.tsx");
    const m = await env.mount(() =>
      env.React.createElement(SetupFlow, { req: { n: 1, input: wifiUrl } }),
    );
    assert.equal(env.calls.requestLocalNetworkPermission, 1);
    assert.equal(env.calls.setupCheck.length, 0);
    assert.match(textOf(m.tree), /Local network access needed/);
    findButton(m.tree, "Allow local network").props.onClick();
    await m.flush();
    assert.equal(env.calls.requestLocalNetworkPermission, 2);
    assert.equal(env.calls.setupCheck.length, 1);
    m.unmount();
  }

  // Permanent denial -> Open app settings -> resume auto-retries setupCheck
  {
    const env = createEnv({ perm: "denied_permanently" });
    const { SetupFlow } = env.load("src/components/SetupFlow.tsx");
    const m = await env.mount(() =>
      env.React.createElement(SetupFlow, { req: { n: 2, input: wifiUrl } }),
    );
    assert.equal(env.calls.setupCheck.length, 0);
    assert.match(textOf(m.tree), /Local network access is off/);
    findButton(m.tree, "Open app settings").props.onClick();
    await m.flush();
    assert.deepEqual(env.calls.openApp, ["app_settings"]);
    env.setPerm("granted");
    env.resumeViaNative();
    await m.flush();
    assert.equal(env.calls.setupCheck.length, 1, "SetupFlow auto-retries on resume");
    m.unmount();
  }

  // Tailscale setup -> never prompts for local network
  {
    const env = createEnv({ perm: "can_ask" });
    const { SetupFlow } = env.load("src/components/SetupFlow.tsx");
    const m = await env.mount(() =>
      env.React.createElement(SetupFlow, { req: { n: 3, input: tsUrl } }),
    );
    assert.equal(env.calls.requestLocalNetworkPermission, 0);
    assert.equal(env.calls.setupCheck.length, 1);
    m.unmount();
  }
});

test("HubReview surfaces local-network card for unreachable LAN rows and rechecks on grant/resume", async () => {
  const env = createEnv({
    perm: "denied_permanently",
  });
  const { HubReview, useHubReview } = env.load("src/components/HubReview.tsx");
  const Wrapper = () => {
    const rev = useHubReview([
      {
        theirs: "http://192.168.1.200:7378",
        address: "http://192.168.1.200:7378",
        candidates: ["http://192.168.1.200:7378"],
        name: null,
        error: "hub unreachable",
        reachable: false,
      },
    ]);
    return env.React.createElement(HubReview, { rev });
  };
  const m = await env.mount(() => env.React.createElement(Wrapper, null));
  assert.match(textOf(m.tree), /Local network access is off/);
  assert.ok(findButton(m.tree, "Open app settings"));

  env.setPerm("granted");
  env.resumeViaVisibility();
  await m.flush();
  assert.equal(env.calls.probeHub.length, 1, "HubReview auto-rechecks unreachable LAN row on resume");
  m.unmount();
});

test("JoinLink prompts for LAN-only link hubs, shows denial card, and auto-retries on resume", async () => {
  const env = createEnv({
    perm: "can_ask",
    onRequest: async () => "denied_permanently",
  });
  const { JoinFlow } = env.load("src/components/JoinLink.tsx");
  const m = await env.mount(() =>
    env.React.createElement(JoinFlow, {
      req: { n: 1, code: "AAAA-BBBB-CCCC-DDDD", hub: "http://192.168.1.200:7371", hubs: ["http://192.168.1.200:7371"], hubName: "Home" },
    }),
  );
  assert.equal(env.calls.requestLocalNetworkPermission, 1);
  assert.equal(env.calls.probeLinkHubs.length, 0);
  assert.match(textOf(m.tree), /Local network access is off/);
  assert.ok(findButton(m.tree, "Open app settings"));

  env.setPerm("granted");
  env.resumeViaNative();
  await m.flush();
  assert.equal(env.calls.probeLinkHubs.length, 1, "JoinFlow auto-retries probeLinkHubs on resume");
  m.unmount();
});

test("Settings > Hubs shows Allow / Open settings on disconnected LAN hub rows on Android", async () => {
  const lanHub = {
    url: "http://192.168.1.200:7378",
    name: "Home LAN",
    state: "disconnected",
    error: "hub unreachable",
    retry_at_ms: Date.now() + 10000,
    max_attachment_bytes: 25 * 1024 * 1024,
    features: [],
  };

  // can_ask -> Allow button in HubRow
  {
    const env = createEnv({ perm: "can_ask", onRequest: async () => "granted" });
    env.setSnap({ ready: true, state: { ...createBaseState("android"), hubs: [lanHub] }, chats: [], byAddr: new Map() });
    env.load("src/lib/localNetwork.ts").startLocalNetworkWatch();
    const { SettingsSection } = env.load("src/components/Settings.tsx");
    const m = await env.mount(() => env.React.createElement(SettingsSection, { tab: "hubs" }));
    const allowBtn = findButton(m.tree, "Allow");
    assert.ok(allowBtn, "Settings > Hubs HubRow offers Allow when can_ask");
    allowBtn.props.onClick();
    await m.flush();
    assert.equal(env.calls.requestLocalNetworkPermission, 1);
    assert.equal(env.calls.retryNow, 1);
    m.unmount();
  }

  // denied_permanently -> Open settings button in HubRow
  {
    const env = createEnv({ perm: "denied_permanently" });
    env.setSnap({ ready: true, state: { ...createBaseState("android"), hubs: [lanHub] }, chats: [], byAddr: new Map() });
    env.load("src/lib/localNetwork.ts").startLocalNetworkWatch();
    const { SettingsSection } = env.load("src/components/Settings.tsx");
    const m = await env.mount(() => env.React.createElement(SettingsSection, { tab: "hubs" }));
    const btn = findButton(m.tree, "Open settings");
    assert.ok(btn, "Settings > Hubs HubRow offers Open settings when denied_permanently");
    btn.props.onClick();
    await m.flush();
    assert.deepEqual(env.calls.openApp, ["app_settings"]);
    m.unmount();
  }
});

// ---------------------------------------------------------------------------
// 5. Active VPN preservation across JoinFlow, SetupFlow, HubAdder, Onboarding
// ---------------------------------------------------------------------------

test("JoinFlow preserves VPN probes for RFC1918 hubs under denied permission and blocks without VPN", async () => {
  const lanReq = {
    n: 10,
    code: "AAAA-BBBB-CCCC-DDDD",
    hub: "http://192.168.1.200:7371",
    hubs: ["http://192.168.1.200:7371"],
    hubName: "Home",
  };

  // (a) Active VPN + permanent LAN denial + reachable RFC1918 hub -> probes once, starts link, no permission card
  {
    const env = createEnv({ perm: "denied_permanently", vpnActive: true });
    const { JoinFlow } = env.load("src/components/JoinLink.tsx");
    const m = await env.mount(() => env.React.createElement(JoinFlow, { req: lanReq }));
    assert.equal(env.calls.probeLinkHubs.length, 1, "active VPN probes reachable RFC1918 hub");
    assert.equal(env.calls.linkStart.length, 1, "JoinFlow advances to linkStart over active VPN");
    assert.equal(env.calls.requestLocalNetworkPermission, 0, "no permission prompt when VPN succeeds");
    assert.doesNotMatch(textOf(m.tree), /Local network access is off/);
    m.unmount();
  }

  // (b) Active VPN + can_ask + reachable RFC1918 hub -> probes once without prompting
  {
    const env = createEnv({ perm: "can_ask", vpnActive: true });
    const { JoinFlow } = env.load("src/components/JoinLink.tsx");
    const m = await env.mount(() => env.React.createElement(JoinFlow, { req: lanReq }));
    assert.equal(env.calls.probeLinkHubs.length, 1);
    assert.equal(env.calls.requestLocalNetworkPermission, 0, "no needless prompt when VPN probe connects");
    assert.equal(env.calls.linkStart.length, 1);
    m.unmount();
  }

  // (c) Active VPN + permanent denial + initially unreachable RFC1918 hub -> shows card after probe; Try again re-probes when VPN connects
  {
    let reachable = false;
    const env = createEnv({
      perm: "denied_permanently",
      vpnActive: true,
      probeLinkHubs: async (hubs, name) =>
        reachable
          ? { result: "connected", url: hubs[0], name: name || "Home", max_attachment_bytes: 1024, features: ["v2"], version: "2.9.0" }
          : { result: "unreachable", url: hubs[0], error: "hub unreachable" },
    });
    const { JoinFlow } = env.load("src/components/JoinLink.tsx");
    const m = await env.mount(() => env.React.createElement(JoinFlow, { req: lanReq }));
    assert.equal(env.calls.probeLinkHubs.length, 1, "probes once while VPN is active");
    assert.match(textOf(m.tree), /Local network access is off/);

    reachable = true;
    findButton(m.tree, "Try again").props.onClick();
    await m.flush();
    assert.equal(env.calls.probeLinkHubs.length, 2, "Try again re-probes while VPN is active");
    assert.equal(env.calls.linkStart.length, 1, "advances to linkStart once VPN route answers");
    m.unmount();
  }

  // (d) Control: no VPN + permanent denial -> 0 probes initially and after Try again; grant + resume probes once
  {
    const env = createEnv({ perm: "denied_permanently", vpnActive: false });
    const { JoinFlow } = env.load("src/components/JoinLink.tsx");
    const m = await env.mount(() => env.React.createElement(JoinFlow, { req: lanReq }));
    assert.equal(env.calls.probeLinkHubs.length, 0, "no VPN + permanent denial skips probe");
    assert.match(textOf(m.tree), /Local network access is off/);

    findButton(m.tree, "Try again").props.onClick();
    await m.flush();
    assert.equal(env.calls.probeLinkHubs.length, 0, "Try again without VPN still skips probe");

    env.setPerm("granted");
    env.resumeViaNative();
    await m.flush();
    assert.equal(env.calls.probeLinkHubs.length, 1, "grant + resume probes once");
    assert.equal(env.calls.linkStart.length, 1);
    m.unmount();
  }
});

test("SetupFlow preserves VPN probes for RFC1918 hubs under denied permission and blocks without VPN", async () => {
  const wifiUrl =
    "hubchat://setup?v=1&hub=" +
    encodeURIComponent("http://192.168.1.200:7371") +
    "&org=org.1&orgname=MyOrg&pc=home-pc&code=ABCD-EFGH&net=wifi&hubname=home-pc";

  // (a) Active VPN + permanent LAN denial + reachable RFC1918 hub -> calls setupCheck once, no permission card
  {
    const env = createEnv({ perm: "denied_permanently", vpnActive: true });
    const { SetupFlow } = env.load("src/components/SetupFlow.tsx");
    const m = await env.mount(() => env.React.createElement(SetupFlow, { req: { n: 20, input: wifiUrl } }));
    assert.equal(env.calls.setupCheck.length, 1, "active VPN runs setupCheck on RFC1918 hub");
    assert.equal(env.calls.requestLocalNetworkPermission, 0);
    assert.doesNotMatch(textOf(m.tree), /Local network access is off/);
    assert.match(textOf(m.tree), /Found home-pc/);
    m.unmount();
  }

  // (b) Active VPN + can_ask + reachable RFC1918 hub -> setupCheck once without prompting
  {
    const env = createEnv({ perm: "can_ask", vpnActive: true });
    const { SetupFlow } = env.load("src/components/SetupFlow.tsx");
    const m = await env.mount(() => env.React.createElement(SetupFlow, { req: { n: 21, input: wifiUrl } }));
    assert.equal(env.calls.setupCheck.length, 1);
    assert.equal(env.calls.requestLocalNetworkPermission, 0, "no needless prompt when VPN setupCheck succeeds");
    assert.match(textOf(m.tree), /Found home-pc/);
    m.unmount();
  }

  // (c) Active VPN + permanent denial + initially unreachable -> card shown; Try again probes and succeeds when VPN answers
  {
    let reachable = false;
    const env = createEnv({
      perm: "denied_permanently",
      vpnActive: true,
      setupCheck: async (_hub, hubname) =>
        reachable ? { reachable: true, name: hubname, error: null } : { reachable: false, name: null, error: "hub unreachable" },
    });
    const { SetupFlow } = env.load("src/components/SetupFlow.tsx");
    const m = await env.mount(() => env.React.createElement(SetupFlow, { req: { n: 22, input: wifiUrl } }));
    assert.equal(env.calls.setupCheck.length, 1);
    assert.match(textOf(m.tree), /Local network access is off/);

    reachable = true;
    findButton(m.tree, "Try again").props.onClick();
    await m.flush();
    assert.equal(env.calls.setupCheck.length, 2, "Try again re-runs setupCheck while VPN is active");
    assert.match(textOf(m.tree), /Found home-pc/);
    m.unmount();
  }

  // (d) Control: no VPN + permanent denial -> 0 setupCheck initially and after Try again; grant + resume succeeds
  {
    const env = createEnv({ perm: "denied_permanently", vpnActive: false });
    const { SetupFlow } = env.load("src/components/SetupFlow.tsx");
    const m = await env.mount(() => env.React.createElement(SetupFlow, { req: { n: 23, input: wifiUrl } }));
    assert.equal(env.calls.setupCheck.length, 0);
    assert.match(textOf(m.tree), /Local network access is off/);

    findButton(m.tree, "Try again").props.onClick();
    await m.flush();
    assert.equal(env.calls.setupCheck.length, 0, "Try again without VPN skips setupCheck");

    env.setPerm("granted");
    env.resumeViaNative();
    await m.flush();
    assert.equal(env.calls.setupCheck.length, 1);
    assert.match(textOf(m.tree), /Found home-pc/);
    m.unmount();
  }
});

test("HubAdder preserves VPN probes for RFC1918 hubs under denied permission and prompts after failed VPN probe", async () => {
  // (a) Active VPN + permanent denial + reachable RFC1918 -> Check probes once and connects directly
  {
    const env = createEnv({ perm: "denied_permanently", vpnActive: true });
    const { HubAdder } = env.load("src/components/HubAdder.tsx");
    const m = await env.mount(() =>
      env.React.createElement(HubAdder, { existing: [], initial: "http://192.168.1.200:7378" }),
    );
    findButton(m.tree, "Check").props.onClick();
    await m.flush();
    assert.deepEqual(env.calls.probeHub, ["http://192.168.1.200:7378"], "Check probes directly over active VPN");
    assert.equal(env.calls.requestLocalNetworkPermission, 0);
    assert.match(textOf(m.tree), /Connected to Home Hub/);
    m.unmount();
  }

  // (b) Active VPN (e.g. Tailscale) + can_ask + Wi-Fi LAN hub unreachable over VPN -> probes once, prompts, re-probes on grant
  {
    let granted = false;
    const env = createEnv({
      perm: "can_ask",
      vpnActive: true,
      onRequest: async () => {
        granted = true;
        return "granted";
      },
      probeHub: async (input) =>
        granted
          ? { result: "connected", url: input, name: "Home LAN", max_attachment_bytes: 1024, features: ["v2"], version: "2.9.0" }
          : { result: "unreachable", url: input, error: "hub unreachable" },
    });
    const { HubAdder } = env.load("src/components/HubAdder.tsx");
    const m = await env.mount(() =>
      env.React.createElement(HubAdder, { existing: [], initial: "http://192.168.1.200:7378" }),
    );
    findButton(m.tree, "Check").props.onClick();
    await m.flush();
    assert.equal(env.calls.requestLocalNetworkPermission, 1, "prompts after failed VPN probe");
    assert.equal(env.calls.probeHub.length, 2, "probes once over VPN, then re-probes after grant");
    assert.match(textOf(m.tree), /Connected to Home LAN/);
    m.unmount();
  }

  // (c) No VPN + permanent denial -> 0 probes; turning VPN on and clicking Try again probes and connects
  {
    const env = createEnv({ perm: "denied_permanently", vpnActive: false });
    const { HubAdder } = env.load("src/components/HubAdder.tsx");
    const m = await env.mount(() =>
      env.React.createElement(HubAdder, { existing: [], initial: "http://192.168.1.200:7378" }),
    );
    findButton(m.tree, "Check").props.onClick();
    await m.flush();
    assert.equal(env.calls.probeHub.length, 0);
    assert.match(textOf(m.tree), /Local network access is off/);

    findButton(m.tree, "Try again").props.onClick();
    await m.flush();
    assert.equal(env.calls.probeHub.length, 0, "Try again without VPN does not probe");

    env.setVpnActive(true);
    findButton(m.tree, "Try again").props.onClick();
    await m.flush();
    assert.equal(env.calls.probeHub.length, 1, "Try again with VPN active probes once");
    assert.match(textOf(m.tree), /Connected to Home Hub/);
    m.unmount();
  }
});

test("Onboarding join link preserves VPN probes for RFC1918 hubs under denied permission and shows card without VPN", async () => {
  const linkUrl =
    "hubchat://link?code=AAAA-BBBB-CCCC-DDDD&hub=" +
    encodeURIComponent("http://192.168.1.200:7371") +
    "&role=give";

  // (a) Active VPN + permanent denial + reachable RFC1918 -> probes once and enters LinkWait (linkStart)
  {
    const env = createEnv({ perm: "denied_permanently", vpnActive: true });
    env.setSnap({ ready: true, state: { ...createBaseState("android"), me: null }, chats: [], byAddr: new Map() });
    const { Onboarding } = env.load("src/components/Onboarding.tsx");
    const m = await env.mount(() => env.React.createElement(Onboarding, null));
    env.deliverPendingLink(linkUrl);
    await m.flush();
    assert.equal(env.calls.probeLinkHubs.length, 1, "Onboarding probes RFC1918 link hub over active VPN");
    assert.equal(env.calls.linkStart.length, 1, "Onboarding advances to LinkWait over active VPN");
    assert.doesNotMatch(textOf(m.tree), /Local network access is off/);
    m.unmount();
  }

  // (b) No VPN + permanent denial -> 0 probes initially and on Try again; shows card; grant + resume probes once
  {
    const env = createEnv({ perm: "denied_permanently", vpnActive: false });
    env.setSnap({ ready: true, state: { ...createBaseState("android"), me: null }, chats: [], byAddr: new Map() });
    const { Onboarding } = env.load("src/components/Onboarding.tsx");
    const m = await env.mount(() => env.React.createElement(Onboarding, null));
    env.deliverPendingLink(linkUrl);
    await m.flush();
    assert.equal(env.calls.probeLinkHubs.length, 0, "no VPN + permanent denial skips probe in Onboarding");
    assert.match(textOf(m.tree), /Local network access is off/);

    findButton(m.tree, "Try again").props.onClick();
    await m.flush();
    assert.equal(env.calls.probeLinkHubs.length, 0, "Try again without VPN skips probe in Onboarding");

    env.setPerm("granted");
    env.resumeViaNative();
    await m.flush();
    assert.equal(env.calls.probeLinkHubs.length, 1, "grant + resume probes once in Onboarding");
    assert.equal(env.calls.linkStart.length, 1);
    m.unmount();
  }

  // (c) Active VPN + permanent denial + initially unreachable -> probes once, shows card; Try again succeeds when VPN answers
  {
    let reachable = false;
    const env = createEnv({
      perm: "denied_permanently",
      vpnActive: true,
      probeLinkHubs: async (hubs, name) =>
        reachable
          ? { result: "connected", url: hubs[0], name: name || "Home", max_attachment_bytes: 1024, features: ["v2"], version: "2.9.0" }
          : { result: "unreachable", url: hubs[0], error: "hub unreachable" },
    });
    env.setSnap({ ready: true, state: { ...createBaseState("android"), me: null }, chats: [], byAddr: new Map() });
    const { Onboarding } = env.load("src/components/Onboarding.tsx");
    const m = await env.mount(() => env.React.createElement(Onboarding, null));
    env.deliverPendingLink(linkUrl);
    await m.flush();
    assert.equal(env.calls.probeLinkHubs.length, 1);
    assert.match(textOf(m.tree), /Local network access is off/);

    reachable = true;
    findButton(m.tree, "Try again").props.onClick();
    await m.flush();
    assert.equal(env.calls.probeLinkHubs.length, 2, "Try again re-probes over active VPN in Onboarding");
    assert.equal(env.calls.linkStart.length, 1);
    m.unmount();
  }
});

// ---------------------------------------------------------------------------
// 6. Help & Setup docs contract
// ---------------------------------------------------------------------------

test("HubHelp and docs/setup.md document Android 17 Nearby devices / local network permission", () => {
  const helpSrc = read("src/components/HubHelp.tsx");
  assert.match(helpSrc, /Android 17/i);
  assert.match(helpSrc, /Nearby devices/i);

  const setupDoc = read("docs/setup.md");
  assert.match(setupDoc, /Android 17/i);
  assert.match(setupDoc, /Nearby devices/i);
});

function createBaseState(platform) {
  return {
    me: { id: "alex", address: "alex.111111", name: "Alex", about: "" },
    recovery_saved: true,
    read_receipts: true,
    status: "auto",
    language: "",
    notifications: { enabled: true, preview: true, sound: true },
    stay_connected: true,
    push: null,
    file_background_hint: null,
    device_name: "Pixel",
    device_maker: "Samsung",
    hubs: [],
    platform,
    os: platform === "android" ? "android" : "windows",
    shell: "tauri",
    key_lost: null,
    key_restored: false,
  };
}
