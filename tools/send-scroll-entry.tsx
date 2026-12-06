// Sending lands on the sent message (docket hubchat-on-the-frame-sending-a-message-jumps-the, user 2026-12-06
// 20:17Z: "when i send a new message in hubchat on the frame it jumps up about 300 px instead of jumping to the
// message i sent", in one thread with another org). An older page that brings nothing new (its rows are all
// shown already: a row sync moved earlier, a hub clock ahead of ours) must not leave the older-page anchor
// standing, or every later change of the list puts the view back where that page was asked for.
import { createRoot } from "react-dom/client";
import { api, type Message } from "../src/api";
import { Conversation } from "../src/components/Conversation";
import { PlatformCtx } from "../src/components/ui";
import * as store from "../src/lib/store";

declare global { interface Window { sendScrollResult?: { platform: string; checks: { name: string; ok: boolean; detail?: unknown }[] }; sendScrollError?: string; sendScrollProgress?: string } }
const settle = (ms = 80) => new Promise<void>((r) => setTimeout(r, ms));
const peer = "pat.abcdef";
const at = (i: number) => new Date(Date.UTC(2026, 11, 6, 18, 0, i)).toISOString();
const msg = (i: number, outgoing: boolean, body: string): Message => ({
  id: "m" + i, peer, outgoing, hub: "h1", body, kind: null, reply_to: null, sent_at: at(i), received_at: at(i), created_at: at(i),
  state: outgoing ? "sent" : "received", fetched_at: null, delivered_at: null, read_at: null, error: null, seen: true, attachments: [],
} as unknown as Message);

async function run() {
  const platform = new URLSearchParams(location.search).get("platform") === "android" ? "android" : "desktop";
  const rows: Message[] = Array.from({ length: 30 }, (_, i) => msg(i + 1, i % 3 === 0, `Message ${i + 1}: the world map needs another pass over the northern coast and its rivers.`));
  let olderAsks = 0, hubAsks = 0, sentId = ""; const calls: string[] = [];
  Object.assign(api, {
    state: async () => ({ me: { address: "scratch.123456" }, hubs: [], platform }),
    chats: async () => [], directory: async () => [], transfers: async () => ({ rows: [], next: null }),
    onEvent: async () => () => {}, draft: async () => "", setDraft: async () => {}, composing: async () => {},
    setupStatus: async () => null, sendRoute: async () => ({ pinned: null, automatic: null, next: null, hubs: [] }),
    markRead: async () => {},
    threads: async () => [],
    // the hubs have nothing older
    loadOlder: async () => { hubAsks++; return { added: 0, more: [], unreachable: [] }; },
    // an older page that brings only rows already shown
    chat: async (_p: string, o: { before?: unknown; from?: unknown; limit?: number } = {}) => {
      calls.push(JSON.stringify({ b: !!o.before, f: !!o.from, l: o.limit }));
      if (o.before) { olderAsks++; return rows.slice(0, 10); }
      return o.limit ? rows.slice(-o.limit) : rows.slice();
    },
    send: async (m: { id: string; body: string }) => { sentId = m.id; rows.push({ ...msg(rows.length + 1, true, m.body), id: m.id }); },
  });
  await store.startStore();
  createRoot(document.getElementById("root")!).render(<PlatformCtx.Provider value={platform}><Conversation peer={peer} onBack={() => {}} onInfo={() => {}} onOpenAddr={() => {}} /></PlatformCtx.Provider>);
  await settle(); await settle(); await settle();
  window.sendScrollProgress = "mounted";
  const checks: { name: string; ok: boolean; detail?: unknown }[] = [];
  const check = (name: string, ok: unknown, detail?: unknown) => checks.push({ name, ok: !!ok, detail });
  const tl = document.querySelector<HTMLElement>(".timeline")!;
  const gap = () => Math.round(tl.scrollHeight - tl.scrollTop - tl.clientHeight);
  check("the chat opens at the bottom, and scrolls", gap() <= 1 && tl.scrollHeight > tl.clientHeight + 400, { gap: gap(), h: tl.scrollHeight, ch: tl.clientHeight });
  // up to the top: the older page is asked for, and brings nothing new
  // the user's wheel, then the view at the top (a hidden window may paint no frame: the scroll event is sent here)
  const scrolls: number[] = []; tl.addEventListener("scroll", () => scrolls.push(Math.round(tl.scrollTop)));
  tl.dispatchEvent(new WheelEvent("wheel", { deltaY: -2000, bubbles: true })); tl.scrollTop = 0; tl.dispatchEvent(new Event("scroll")); await settle(); await settle(); await settle();
  check("the older page was asked for and brought nothing new", olderAsks >= 1 && hubAsks >= 1 && document.querySelectorAll(".tl-inner > [id^='m-'], .timeline > div > [id^='m-']").length === 30, { olderAsks, hubAsks, top: Math.round(tl.scrollTop), rows: document.querySelectorAll("[id^='m-']").length, calls, scrolls });
  // back down to the newest message
  tl.dispatchEvent(new WheelEvent("wheel", { deltaY: 4000, bubbles: true })); tl.scrollTop = tl.scrollHeight; tl.dispatchEvent(new Event("scroll")); await settle(); await settle(); await settle();
  check("back at the bottom", gap() <= 1, { gap: gap() });
  // send
  const ta = document.querySelector("textarea")!;
  Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, "value")!.set!.call(ta, "Sent from the Frame");
  ta.dispatchEvent(new Event("input", { bubbles: true })); await settle();
  document.querySelector<HTMLButtonElement>(".sendbtn")!.click();
  await settle(); await settle(); await settle(); await settle();
  window.sendScrollProgress = "sent";
  const sent = document.getElementById("m-" + sentId);
  const r = sent?.getBoundingClientRect(), v = tl.getBoundingClientRect();
  check("the sent message is in the list", sent?.textContent?.includes("Sent from the Frame"));
  check("the view ends at the sent message (the bottom)", gap() <= 1, { gap: gap(), scrollTop: Math.round(tl.scrollTop) });
  check("the sent message is in view", !!r && r.bottom <= v.bottom + 1 && r.top >= v.top - 1, r && { top: Math.round(r.top - v.top), bottom: Math.round(r.bottom - v.top), view: Math.round(v.height) });
  const box = ta.getBoundingClientRect();
  check("the message box is on screen below it", box.height > 0 && box.bottom <= innerHeight && (!r || box.top >= r.bottom), { box: [Math.round(box.top), Math.round(box.bottom)], vh: innerHeight });
  window.sendScrollResult = { platform, checks };
}
run().catch((e) => { window.sendScrollError = String(e?.stack || e); });
