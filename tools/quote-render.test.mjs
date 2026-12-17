// A quote's text is rendered again when the feeds change, and not when a draft changes (lead m8645c42c5b42): the
// quote's plain-text fallback reads the feeds (B2, `preview(m, feeds)`), and a subscription to the whole store
// snapshot re-rendered every mounted quote on every keystroke (the composer's `noteDraft`), which long-chat measured
// at 5000 rows. Mounts the REAL MessageView and store in jsdom. The bundle counts `preview` calls through a wrapper
// added at build time (the product file is unchanged); every call during these steps comes from the quote.
//   node --test tools/quote-render.test.mjs   (HUBCHAT_DEPENDENCY_ROOT, HUBCHAT_DOM_DEPENDENCY_ROOT as the other
//   mounted tests; nothing is written to disk)
import test from "node:test";
import assert from "node:assert/strict";
import { createRequire } from "node:module";
import { readFileSync } from "node:fs";
import path from "node:path";

const repo = process.cwd();
const hubRoot = process.env.HUBCHAT_DEPENDENCY_ROOT || "S:/orgtree/orgtree/.worktrees/orgtree-hubchat";
const domRoot = process.env.HUBCHAT_DOM_DEPENDENCY_ROOT || "S:/orgtree/orgtree";
const hub = createRequire(path.join(hubRoot, "package.json"));
const dom = createRequire(path.join(domRoot, "package.json"));
const esbuild = dom("esbuild");

const PREVIEW = "export function preview(";
const counting = {
  name: "count-preview",
  setup(b) {
    b.onLoad({ filter: /[/\\]src[/\\]lib[/\\]peers\.ts$/ }, (a) => {
      const s = readFileSync(a.path, "utf8");
      assert.equal(s.split(PREVIEW).length, 2, "peers.ts has one exported preview()");
      const wrapped = s.replace(PREVIEW, "export function preview(...args: Parameters<typeof previewCounted>): string {\n"
        + "  (globalThis as any).__previewCalls = ((globalThis as any).__previewCalls ?? 0) + 1;\n  return previewCounted(...args);\n}\nfunction previewCounted(");
      return { contents: wrapped, loader: "ts" };
    });
  },
};
const deps = {
  name: "existing-dependencies",
  setup(b) {
    b.onResolve({ filter: /^[^./][^:]*/ }, (a) => {
      if (a.kind === "url-token") return undefined;
      const n = a.path === "qrcode" ? "qrcode/lib/browser.js" : a.path;
      try { return { path: hub.resolve(n) }; } catch { return { path: dom.resolve(n) }; }
    });
  },
};

const built = await esbuild.build({
  entryPoints: [path.join(repo, "tools/quote-render-entry.tsx")], bundle: true, write: false, format: "esm", platform: "browser",
  jsx: "automatic", outdir: "out", loader: { ".md": "text", ".css": "empty", ".svg": "text", ".png": "dataurl", ".woff2": "empty", ".woff": "empty", ".ttf": "empty" },
  plugins: [counting, deps], logLevel: "silent",
});
await esbuild.stop();
const js = built.outputFiles.find((f) => f.path.endsWith(".js")).text;

const { JSDOM } = dom("jsdom");
const win = new JSDOM('<div id="root"></div>', { url: "http://scratch.invalid" }).window;
for (const key of ["window", "document", "navigator", "HTMLElement", "Element", "Node", "localStorage", "sessionStorage", "location", "Event", "MouseEvent", "KeyboardEvent", "MutationObserver"])
  Object.defineProperty(globalThis, key, { value: win[key], configurable: true });
globalThis.getComputedStyle = win.getComputedStyle.bind(win);
globalThis.matchMedia = () => ({ matches: false, addEventListener() {}, removeEventListener() {}, addListener() {}, removeListener() {} });
globalThis.IS_REACT_ACT_ENVIRONMENT = true;
globalThis.requestAnimationFrame = (f) => setTimeout(f, 0);
globalThis.cancelAnimationFrame = clearTimeout;
// the app's own intervals and timeouts (the store's watchers) never keep this process alive after the test
for (const k of ["setInterval", "setTimeout"]) {
  const real = globalThis[k];
  globalThis[k] = (...a) => { const h = real(...a); h?.unref?.(); return h; };
}
// and the message channels the bundle opened (six MessagePorts were what still held it, measured) let it go at the end
test.after(() => {
  win.close();
  for (const h of process._getActiveHandles()) if (h?.constructor?.name === "MessagePort") h.unref?.();
});
const { api, store, MessageView, PlatformCtx, act, createElement, createRoot } = await import("data:text/javascript;base64," + Buffer.from(js).toString("base64"));

const ME = "scratch.abcdef", PEER = "casey.123456";
const msg = (id, extra) => ({ id, peer: PEER, outgoing: false, hub: null, body: "", kind: null, reply_to: null, created_at: "2026-12-17T12:00:00Z",
  sent_at: "2026-12-17T12:00:00Z", received_at: "2026-12-17T12:00:01Z", state: "received", fetched_at: null, delivered_at: null, read_at: null,
  error: null, seen: true, attachments: [], ...extra });
const quoted = msg("q1", { body: "the quoted line @feed:0123abcd/build" });
const reply = msg("r1", { body: "a reply", reply_to: "q1" });
const feed = (name) => ({ key: "#0123abcd0123abcd/build", hub_id: "0123abcd0123abcd", slug: "build", name, state: "inspecting", unread: 0, sort_at: null, last: null });
let feeds = [feed("Build")];
const noop = () => {};
Object.assign(api, {
  state: async () => ({ me: { id: "scratch", address: ME, name: "Me", about: "" }, hubs: [], platform: "desktop" }),
  feeds: async () => feeds,
});

const calls = () => globalThis.__previewCalls ?? 0;
const root = createRoot(document.getElementById("root"));

test("a quote renders its text once, again when the feeds change, and not when a draft changes", async () => {
  await act(async () => { await store.refreshState(); await store.refreshFeeds(); });
  await act(async () => {
    root.render(createElement(PlatformCtx.Provider, { value: "desktop" }, createElement(MessageView, {
      m: reply, first: true, peerName: "Casey", peerKind: "person", quoted, hover: false,
      onReply: noop, onInfo: noop, onDelete: noop, onJump: noop, onOpenAddr: noop,
    })));
  });
  const q = () => document.querySelector(".q-txt")?.textContent ?? "";
  assert.match(q(), /the quoted line/, "the quote is on screen (control)");
  assert.ok(calls() > 0, "the quote's text came from preview() (control: the wrapper counts)");

  let before = calls();
  await act(async () => { store.noteDraft(PEER, "typing a"); store.noteDraft(PEER, "typing ab"); store.noteDraft(PEER, "typing abc"); });
  assert.equal(store.getSnap().drafts[PEER], "typing abc", "the drafts changed (control)");
  assert.equal(calls() - before, 0, "three keystrokes of a draft render no quote again");

  before = calls();
  feeds = [feed("Build updates")];
  await act(async () => { await store.refreshFeeds(); });
  assert.ok(calls() - before > 0, "a change of the feeds renders the quote again");
  assert.match(q(), /Build updates/, "the quote shows the feed's new name");

  await act(async () => { root.unmount(); });
});
