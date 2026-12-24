// Mounted App on the browser mock (src/lib/mock.ts) for the message box's thread list (`@thread:`, `#`;
// src/lib/threadMentions.ts): an org's chat is open (or, with ?open=feed, a feed), the mock holds threads with that
// org, with another org and with a person, and the steps type into the real message box, pick with Enter or a click
// and send. Synthetic data only: no hub, network or real clipboard.
// ?platform=desktop|android. Driven by tools/thread-mentions-electron.cjs through tools/proof-thread-mentions.mjs.
import { createRoot } from "react-dom/client";
import App from "../src/App";
import { api } from "../src/api";
import { mockApi } from "../src/lib/mock";
import { setThemePref } from "../src/lib/theme";
import { feedKey } from "../src/lib/feedkey";
import { MOCK_FEEDS_HUB_ID } from "../src/lib/mockFeeds";

declare global {
  interface Window {
    threadFixture?: {
      platform: string; me: string; open: string;
      type: (text: string) => Promise<string[]>; theme: (t: "dark" | "light") => Promise<void>; rows: () => string[];
      press: (key: string) => Promise<string>; click: (name: string) => Promise<string>; value: () => string; sent: () => Promise<string>;
    };
    threadFixtureError?: string;
  }
}
const sleep = (ms: number) => new Promise<void>((r) => setTimeout(r, ms));
const frame = () => new Promise<void>((r) => requestAnimationFrame(() => r()));
const until = async (f: () => boolean, ms: number) => { const t = performance.now(); while (performance.now() - t < ms) { if (f()) return true; await sleep(25); } return f(); };
const settle = async () => { for (let i = 0; i < 4; i++) await frame(); await sleep(300); };

const ORG = "orgtree.alex.7c41d2", OTHER = "research.alex.5b0e9a", PERSON = "maya.e71f2b";

async function run() {
  const q = new URLSearchParams(location.search);
  const platform = q.get("platform") === "android" ? "android" : "desktop";
  const inFeed = q.get("open") === "feed";
  let pending: string | null = null;
  Object.assign(api, mockApi, { takePendingChat: async () => { const p = pending; pending = null; return p; } });
  if (platform === "desktop") document.hasFocus = () => true;
  localStorage.clear(); sessionStorage.clear();
  const me = (await api.state()).me?.address ?? "";
  // threads with the open chat's org, with another org, and with a person (which no `@thread:` form can name)
  for (const [contact, name] of [[ORG, "auth-fix"], [ORG, "billing"], [ORG, "phase-1"], [ORG, "old-invoice"], [OTHER, "reading-list"], [OTHER, "benchmarks"], [PERSON, "weekend"]] as const) await api.createThread(contact, name);
  await api.setThreadOpen(ORG, "old-invoice", false, undefined as never);
  // the chat opens the way a refresh restores one (desktop) or a tapped notification does (Android)
  const chat = inFeed ? feedKey(MOCK_FEEDS_HUB_ID, "shop-app") : ORG;
  if (platform === "desktop") sessionStorage.setItem("hubchat.refresh-state", JSON.stringify({ [JSON.stringify(["desktop", me, undefined])]: { chat, filter: "all", q: "" } }));
  createRoot(document.getElementById("root")!).render(<App />);
  await sleep(500);
  if (platform === "android") { pending = chat; window.dispatchEvent(new Event("hc-pending")); }
  const box = () => document.querySelector<HTMLTextAreaElement>("textarea");
  if (!await until(() => !!box(), 6000)) throw Error("the message box did not appear");
  await settle();
  const items = () => [...document.querySelectorAll<HTMLElement>(".mention-list .mention-item")];
  const rows = () => items().map((r) => (r.querySelector(".mention-name")?.textContent ?? "") + (r.classList.contains("thread") ? "" : r.classList.contains("feed") ? " (feed)" : " (contact)"));
  window.threadFixture = {
    platform, me, open: chat, rows,
    value: () => box()?.value ?? "",
    theme: async (t) => { setThemePref(t); await settle(); },
    // as a person types: the value, the input event, the caret at the end, a key release
    type: async (text) => {
      const el = box()!;
      Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, "value")!.set!.call(el, text);
      el.dispatchEvent(new Event("input", { bubbles: true }));
      el.focus(); el.setSelectionRange(text.length, text.length);
      el.dispatchEvent(new Event("select", { bubbles: true }));
      el.dispatchEvent(new KeyboardEvent("keyup", { key: "ArrowLeft", bubbles: true }));
      await until(() => rows().length > 0, 1500);
      await settle();
      return rows();
    },
    // a key in the message box (Enter picks the marked row, or sends when no list is open); the box's text after it
    press: async (key) => {
      box()!.dispatchEvent(new KeyboardEvent("keydown", { key, code: key, bubbles: true, cancelable: true }));
      await settle();
      return box()?.value ?? "";
    },
    // a click on the row of that name; the box's text after it
    click: async (name) => {
      const row = items().find((r) => r.querySelector(".mention-name")?.textContent === name);
      if (!row) throw Error("no row " + name);
      row.dispatchEvent(new MouseEvent("mousedown", { bubbles: true, cancelable: true }));
      row.click();
      await settle();
      return box()?.value ?? "";
    },
    // the open chat's newest messages as the core holds them, as text: what was really sent
    sent: async () => JSON.stringify(await (api.chat as (peer: string, o?: unknown) => Promise<unknown>)(chat, { limit: 6 })),
  };
}
run().catch((e) => { window.threadFixtureError = String(e?.stack || e); });
