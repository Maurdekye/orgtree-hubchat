// The "Send through" hub picker's text stays inside it (docket hubchat-send-through-hub-pin-menu-text-runs-off-t,
// user 2026-12-08 on the Frame: "some text runs off the side in the hub pin selection menu"). Mounts the real
// Conversation + HubChip (desktop, wide and narrow) and Conversation + ConvMenu + HubSheet (android) in a thread of a
// contact with a long name whose second hub doesn't hold the thread (both long subtitle kinds), opens the picker and
// measures every line of its text against the picker's box and the window's edge.
import { useState } from "react";
import { createRoot } from "react-dom/client";
import { api, type HubStatus, type Message, type SendRoute, type Thread } from "../src/api";
import { ConvMenu } from "../src/components/Android";
import { Conversation } from "../src/components/Conversation";
import { PlatformCtx } from "../src/components/ui";
import * as store from "../src/lib/store";

type Check = { name: string; ok: boolean; detail?: unknown };
declare global {
  interface Window { hubWrapReady?: { platform: string; checks: Check[] }; hubWrapError?: string }
}

const settle = (ms = 80) => new Promise<void>((r) => setTimeout(r, ms));
const WHO = "Northwind Research Collective Engine";
const PEER = "northwind.abcdef";
const THREAD = `${PEER}/world-creation`;
const OFFICE = "https://office.invalid";
const LONG = "https://long.invalid";
const at = (i: number) => new Date(Date.UTC(2026, 11, 8, 11, 0, i)).toISOString();
const msg = (id: string, peer: string, outgoing: boolean, body: string, hub: string): Message => ({
  id, peer, outgoing, hub, body, kind: null, reply_to: null, sent_at: at(10), received_at: at(10), created_at: at(10),
  state: outgoing ? "delivered" : "received", fetched_at: null, delivered_at: at(10), read_at: null, error: null, seen: true, attachments: [],
} as unknown as Message);
const hub = (url: string, name: string) => ({ url, name, state: "connected", error: null, retry_at_ms: null, max_attachment_bytes: 10_000_000,
  features: ["threads", "typing", "reactions", "cancel_send"], version: "2.9.0" } as unknown as HubStatus);
// a name with no place to break: it has to wrap rather than push the picker wider
const HUBS: HubStatus[] = [hub(OFFICE, "office-hub"), hub(LONG, "northwind-research-collective-primary-hub-2026")];

async function run() {
  const platform = new URLSearchParams(location.search).get("platform") === "android" ? "android" : "desktop";
  // the thread is held on the office hub only; the contact is on both; Automatic picks office
  const routeFor = (peer: string): SendRoute => ({
    pinned: null, automatic: OFFICE, next: OFFICE,
    hubs: peer.includes("/") ? [{ url: OFFICE, online: true }] : [{ url: OFFICE, online: true }, { url: LONG, online: true }],
    contact_hubs: peer.includes("/") ? [{ url: OFFICE, online: true }, { url: LONG, online: true }] : [],
  } as unknown as SendRoute);
  const thread = { key: THREAD, contact: PEER, thread: "world-creation", of: "of-wc", open: true, hubs: [OFFICE], listening: null,
    active_now: false, active_at: at(12), closed_dm: false, created_at: at(1), state_at: at(1) } as unknown as Thread;
  const messages = [msg("m1", THREAD, false, "Done: the city is laid out.", OFFICE), msg("m2", THREAD, true, "Make it daytime.", OFFICE)];
  Object.assign(api, {
    state: async () => ({ me: { address: "alex.123456" }, hubs: HUBS, platform }),
    chats: async () => [
      { peer: PEER, last: msg("m0", PEER, true, "Main chat", OFFICE), unread: 0, needs_answer: 0, first_question: null },
      { peer: THREAD, last: messages[1], unread: 0, needs_answer: 0, first_question: null },
    ],
    directory: async () => [{ address: PEER, kind: "person", org_name: "", username: WHO, blurb: "", online: true, last_seen: null, hubs: [OFFICE, LONG] }],
    transfers: async () => ({ rows: [], next: null }),
    onEvent: async () => () => {},
    draft: async () => "", setDraft: async () => {}, composing: async () => {}, setupStatus: async () => null, markRead: async () => {},
    threads: async () => [thread],
    sendRoute: async (peer: string) => routeFor(peer),
    setSendHub: async () => {},
    loadOlder: async () => ({ added: 0, more: [], unreachable: [] }),
    chat: async (p: string) => (p === THREAD ? messages : []),
    send: async () => {},
  });
  await store.startStore();

  function Harness() {
    const [menu, setMenu] = useState(false);
    return (
      <PlatformCtx.Provider value={platform}>
        <div style={{ position: "relative", flex: 1, display: "flex", flexDirection: "column", height: "100%", overflow: "hidden" }}>
          <Conversation peer={THREAD} onBack={() => {}} onInfo={() => {}} onOpenAddr={() => {}} onMenu={platform === "android" ? () => setMenu(true) : undefined} />
          {platform === "android" && menu ? <ConvMenu peer={THREAD} onContact={() => {}} onClose={() => setMenu(false)} onCloseDm={() => setMenu(false)} /> : null}
        </div>
      </PlatformCtx.Provider>
    );
  }
  createRoot(document.getElementById("root")!).render(<Harness />);
  await settle(200);

  const checks: Check[] = [];
  const check = (name: string, ok: unknown, detail?: unknown) => checks.push({ name, ok: !!ok, detail });
  if (platform === "desktop") {
    const chip = document.querySelector<HTMLButtonElement>(".chip.hubchip.pick");
    const r = chip?.getBoundingClientRect();
    check("the header's via chip is shown", !!chip && !!r && r.width > 0 && getComputedStyle(chip).visibility === "visible", { text: chip?.textContent });
    chip?.click();
  } else {
    document.querySelector<HTMLButtonElement>('button[aria-label="More"]')?.click();
    await settle(120);
    [...document.querySelectorAll<HTMLButtonElement>(".sheet .mi")].find((b) => /Send through/.test(b.textContent || ""))?.click();
  }
  await settle(200);
  const menu = document.querySelector<HTMLElement>('[role="menu"][aria-label="Send through"]');
  const text = menu?.textContent || "";
  check("the picker is open with both long subtitles",
    !!menu && text.includes("Applies to the main chat and all threads with " + WHO) && /Doesn't hold this thread · .+ is online here/.test(text), { text });
  if (menu) {
    const box = menu.getBoundingClientRect();
    const cs = getComputedStyle(menu);
    const inner = { left: box.left + parseFloat(cs.borderLeftWidth), right: box.right - parseFloat(cs.borderRightWidth) };
    check("the picker stays inside the window", box.left >= 0 && box.right <= innerWidth + 0.5, { left: box.left, right: box.right, innerWidth });
    // every line box of every text in the picker, against the picker's inner edges
    const outside: { text: string; left: number; right: number }[] = [];
    const walk = document.createTreeWalker(menu, NodeFilter.SHOW_TEXT);
    for (let n = walk.nextNode(); n; n = walk.nextNode()) {
      if (!n.textContent?.trim()) continue;
      const range = document.createRange();
      range.selectNodeContents(n);
      for (const r of range.getClientRects()) {
        if (r.right > inner.right + 0.5 || r.left < inner.left - 0.5) outside.push({ text: n.textContent.slice(0, 60), left: Math.round(r.left), right: Math.round(r.right) });
      }
    }
    check("every line of the picker's text stays inside it", outside.length === 0, { picker: { left: Math.round(inner.left), right: Math.round(inner.right) }, outside });
    const note = menu.querySelector<HTMLElement>(".hubnote");
    const lh = note ? parseFloat(getComputedStyle(note).lineHeight) || parseFloat(getComputedStyle(note).fontSize) * 1.35 : 0;
    check("the long note wraps onto more than one line", !!note && note.getBoundingClientRect().height > lh * 1.5, { height: note?.getBoundingClientRect().height, lineHeight: lh });
  }
  window.hubWrapReady = { platform, checks };
}

run().catch((e) => { window.hubWrapError = String(e?.stack || e); });
