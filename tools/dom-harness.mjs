// The app's own modules in jsdom, transpiled in memory, for tests that mount real components (message-actions, voice-note):
// no bundler, no network, and a clipboard that only records. A test stubs `api` before it starts the store.
import { createRequire } from "node:module";
import { existsSync, readFileSync, statSync } from "node:fs";
import path from "node:path";
import vm from "node:vm";

const root0 = process.cwd();
const hubReq = createRequire(path.resolve(process.env.HUBCHAT_DEPENDENCY_ROOT || "S:/orgtree/orgtree/.worktrees/orgtree-hubchat", "package.json"));
const domReq = createRequire(path.resolve(process.env.HUBCHAT_DOM_DEPENDENCY_ROOT || "S:/orgtree/orgtree", "package.json"));
const ts = hubReq("typescript");
export const { window } = new (domReq("jsdom").JSDOM)('<!doctype html><html><body><div id="root"></div></body></html>', { url: "http://scratch.invalid/", pretendToBeVisual: true });
export const { document } = window;
export class PointerEvent extends window.MouseEvent {
  constructor(type, init = {}) { super(type, init); this.pointerId = 1; this.pointerType = init.pointerType ?? "touch"; this.isPrimary = true; }
}
class Observer { observe() {} unobserve() {} disconnect() {} }
Object.assign(window, { PointerEvent, ResizeObserver: Observer, IntersectionObserver: Observer, matchMedia: () => ({ matches: false, addEventListener() {}, removeEventListener() {} }) });
window.HTMLElement.prototype.scrollIntoView = window.HTMLElement.prototype.scrollTo = function () {};
export const copied = [];
Object.defineProperty(window.navigator, "clipboard", { configurable: true, value: { writeText: async (t) => { copied.push(t); } } });
for (const k of ["window", "document", "navigator", "Element", "HTMLElement", "SVGElement", "HTMLInputElement", "HTMLTextAreaElement", "HTMLMediaElement", "Node", "localStorage", "sessionStorage", "location", "history", "Event", "MouseEvent",
  "PointerEvent", "KeyboardEvent", "CustomEvent", "ResizeObserver", "IntersectionObserver", "MutationObserver", "getComputedStyle", "requestAnimationFrame", "cancelAnimationFrame", "matchMedia"]) {
  Object.defineProperty(globalThis, k, { value: k === "getComputedStyle" ? window[k].bind(window) : window[k], configurable: true, writable: true });
}
Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true, innerWidth: 1000, innerHeight: 800 });

// the app's timers must not keep the test alive
export const timers = new Set();
const track = (set) => (...a) => { const t = set(...a); t.unref?.(); timers.add(t); return t; };
const cache = new Map();
function load(file) {
  const key = path.resolve(file);
  if (cache.has(key)) return cache.get(key).exports;
  if (/\.json$/i.test(key)) {
    const data = JSON.parse(readFileSync(key, "utf8"));
    const mod = { exports: { __esModule: true, default: data, ...data } };
    cache.set(key, mod);
    return mod.exports;
  }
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
export const src = (p) => load(path.join(root0, "src", p));
export const React = hubReq("react");
export const { act, createElement: h } = React;
export const { createRoot } = hubReq("react-dom/client");
/** Lets the test process end: the app's timers go. */
export const done = () => { for (const t of timers) { clearTimeout(t); clearInterval(t); } window.close(); };
