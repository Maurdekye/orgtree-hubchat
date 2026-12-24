// Mounted App on the browser mock (src/lib/mock.ts) for the message box's thread list (`@thread:`, `#`;
// src/lib/threadMentions.ts): an org's chat is open, the mock holds threads with that org and with another one, and a
// step types into the real message box. Synthetic data only: no hub, network or real clipboard.
// ?platform=desktop|android. Driven by tools/thread-mentions-electron.cjs through tools/proof-thread-mentions.mjs.
import { createRoot } from "react-dom/client";
import App from "../src/App";
import { api } from "../src/api";
import { mockApi } from "../src/lib/mock";
import { setThemePref } from "../src/lib/theme";

declare global {
  interface Window {
    threadFixture?: { platform: string; type: (text: string) => Promise<string[]>; theme: (t: "dark" | "light") => Promise<void>; rows: () => string[] };
    threadFixtureError?: string;
  }
}
const sleep = (ms: number) => new Promise<void>((r) => setTimeout(r, ms));
const frame = () => new Promise<void>((r) => requestAnimationFrame(() => r()));
const until = async (f: () => boolean, ms: number) => { const t = performance.now(); while (performance.now() - t < ms) { if (f()) return true; await sleep(25); } return f(); };
const settle = async () => { for (let i = 0; i < 4; i++) await frame(); await sleep(300); };

const ORG = "orgtree.alex.7c41d2", OTHER = "research.alex.5b0e9a";

async function run() {
  const platform = new URLSearchParams(location.search).get("platform") === "android" ? "android" : "desktop";
  let pending: string | null = null;
  Object.assign(api, mockApi, { takePendingChat: async () => { const p = pending; pending = null; return p; } });
  if (platform === "desktop") document.hasFocus = () => true;
  localStorage.clear(); sessionStorage.clear();
  const me = (await api.state()).me?.address ?? "";
  for (const [contact, name] of [[ORG, "auth-fix"], [ORG, "billing"], [ORG, "old-invoice"], [OTHER, "reading-list"], [OTHER, "benchmarks"]] as const) await api.createThread(contact, name);
  await api.setThreadOpen(ORG, "old-invoice", false, undefined as never);
  // the org's main conversation opens the way a refresh restores a chat (desktop) or a tapped notification does (Android)
  if (platform === "desktop") sessionStorage.setItem("hubchat.refresh-state", JSON.stringify({ [JSON.stringify(["desktop", me, undefined])]: { chat: ORG, filter: "all", q: "" } }));
  createRoot(document.getElementById("root")!).render(<App />);
  await sleep(500);
  if (platform === "android") { pending = ORG; window.dispatchEvent(new Event("hc-pending")); }
  const box = () => document.querySelector<HTMLTextAreaElement>("textarea");
  if (!await until(() => !!box(), 6000)) throw Error("the message box did not appear");
  await settle();
  const rows = () => [...document.querySelectorAll<HTMLElement>(".mention-list .mention-item")].map((r) => (r.querySelector(".mention-name")?.textContent ?? "") + (r.classList.contains("thread") ? "" : r.classList.contains("feed") ? " (feed)" : " (contact)"));
  window.threadFixture = {
    platform, rows,
    theme: async (t) => { setThemePref(t); await settle(); },
    // as a person types: the value, the input event, the caret at the end, a key release
    type: async (text) => {
      const el = box()!;
      Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, "value")!.set!.call(el, text);
      el.dispatchEvent(new Event("input", { bubbles: true }));
      el.focus(); el.setSelectionRange(text.length, text.length);
      el.dispatchEvent(new Event("select", { bubbles: true }));
      el.dispatchEvent(new KeyboardEvent("keyup", { key: "ArrowLeft", bubbles: true }));
      await until(() => rows().length > 0, 3000);
      await settle();
      return rows();
    },
  };
}
run().catch((e) => { window.threadFixtureError = String(e?.stack || e); });
