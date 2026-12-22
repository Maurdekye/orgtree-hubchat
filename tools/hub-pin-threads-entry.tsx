// Hub pinning covers threads (docket hub-pinning-covers-threads-a-contact-s-pinned-hu, user 2026-12-07):
// mounts the real Conversation + HubChip (desktop 1280x800) and Conversation + ConvMenu + HubSheet (android 412x800)
// inside a thread whose contact is pinned in the main chat, verifies the inherited pin label and contact-wide note,
// holds the picker open for capture, and then verifies changing/unpinning from the thread and single-hub threads.
import { useState } from "react";
import { createRoot } from "react-dom/client";
import { api, type HcEvent, type HubStatus, type Message, type SendRoute, type Thread } from "../src/api";
import { ConvMenu } from "../src/components/Android";
import { Conversation } from "../src/components/Conversation";
import { PlatformCtx } from "../src/components/ui";
import * as store from "../src/lib/store";

type Check = { name: string; ok: boolean; detail?: unknown };
declare global {
  interface Window {
    hubPinReady?: { platform: string; checks: Check[] };
    hubPinError?: string;
    verifyHubPinInteractions?: () => Promise<Check[]>;
  }
}

const settle = (ms = 80) => new Promise<void>((r) => setTimeout(r, ms));
const PAT = "pat.abcdef";
const THREAD_BOTH = `${PAT}/design`;
const THREAD_ONE = `${PAT}/only-home`;
const OFFICE = "https://office.invalid";
const HOME = "https://home.invalid";

const at = (i: number) => new Date(Date.UTC(2026, 11, 7, 11, 0, i)).toISOString();
const msg = (id: string, peer: string, outgoing: boolean, body: string, hub: string): Message => ({
  id, peer, outgoing, hub, body, kind: null, reply_to: null, sent_at: at(10), received_at: at(10), created_at: at(10),
  state: outgoing ? "delivered" : "received", fetched_at: null, delivered_at: at(10), read_at: null, error: null, seen: true, attachments: [],
} as unknown as Message);

const HUBS: HubStatus[] = [
  { url: OFFICE, name: "Office", state: "connected", error: null, retry_at_ms: null, max_attachment_bytes: 10_000_000, features: ["threads", "typing", "reactions", "cancel_send"], version: "2.9.0" },
  { url: HOME, name: "Home", state: "connected", error: null, retry_at_ms: null, max_attachment_bytes: 10_000_000, features: ["threads", "typing", "reactions", "cancel_send"], version: "2.9.0" },
];

const THREADS: Thread[] = [
  { key: THREAD_BOTH, contact: PAT, thread: "design", of: "of-design", open: true, hubs: [OFFICE, HOME], listening: null, active_now: false, active_at: at(12), closed_dm: false, created_at: at(1), state_at: at(1) },
  { key: THREAD_ONE, contact: PAT, thread: "only-home", of: "of-one", open: true, hubs: [HOME], listening: null, active_now: false, active_at: at(12), closed_dm: false, created_at: at(2), state_at: at(2) },
];

const MESSAGES: Record<string, Message[]> = {
  [THREAD_BOTH]: [
    msg("m1", THREAD_BOTH, false, "Can you send the revised icon specs in this thread?", HOME),
    msg("m2", THREAD_BOTH, true, "On it — routing everything through Home while pinned.", HOME),
  ],
  [THREAD_ONE]: [
    msg("m3", THREAD_ONE, false, "This thread only exists on Home.", HOME),
  ],
};

async function run() {
  const platform = new URLSearchParams(location.search).get("platform") === "android" ? "android" : "desktop";
  let pinned: string | null = HOME;
  let listener: ((e: HcEvent) => void) | null = null;
  const setCalls: { peer: string; hub: string | null }[] = [];

  const routeFor = (peer: string): SendRoute => {
    const isOne = peer === THREAD_ONE;
    const isThread = peer.includes("/");
    const hubs = isOne
      ? [{ url: HOME, online: true }]
      : [{ url: OFFICE, online: true }, { url: HOME, online: true }];
    const contact_hubs = isThread ? [{ url: OFFICE, online: true }, { url: HOME, online: true }] : [];
    const automatic = isOne ? HOME : OFFICE;
    const next = pinned ? (hubs.some((h) => h.url === pinned) ? pinned : null) : automatic;
    return { pinned, automatic, next, hubs, contact_hubs } as unknown as SendRoute;
  };

  Object.assign(api, {
    state: async () => ({ me: { address: "alex.123456" }, hubs: HUBS, platform }),
    chats: async () => [
      { peer: PAT, last: msg("m0", PAT, true, "Main chat", HOME), unread: 0, needs_answer: 0, first_question: null },
      { peer: THREAD_BOTH, last: MESSAGES[THREAD_BOTH][1], unread: 0, needs_answer: 0, first_question: null },
      { peer: THREAD_ONE, last: MESSAGES[THREAD_ONE][0], unread: 0, needs_answer: 0, first_question: null },
    ],
    directory: async () => [{ address: PAT, kind: "person", org_name: "", username: "Pat", blurb: "", online: true, last_seen: null, hubs: [OFFICE, HOME] }],
    transfers: async () => ({ rows: [], next: null }),
    onEvent: async (f: (e: HcEvent) => void) => { listener = f; return () => { listener = null; }; },
    draft: async () => "",
    setDraft: async () => {},
    composing: async () => {},
    setupStatus: async () => null,
    markRead: async () => {},
    threads: async () => THREADS,
    sendRoute: async (peer: string) => routeFor(peer),
    setSendHub: async (peer: string, hub: string | null) => {
      setCalls.push({ peer, hub });
      pinned = hub;
      for (const p of [PAT, THREAD_BOTH, THREAD_ONE]) listener?.({ type: "chat", peer: p });
    },
    loadOlder: async () => ({ added: 0, more: [], unreachable: [] }),
    chat: async (p: string) => MESSAGES[p] ?? [],
    send: async () => {},
  });

  await store.startStore();

  let setPeerOuter: ((p: string) => void) | null = null;
  let openMenuOuter: ((on: boolean) => void) | null = null;

  function Harness() {
    const [peer, setPeer] = useState(THREAD_BOTH);
    const [menuOpen, setMenuOpen] = useState(false);
    setPeerOuter = setPeer;
    openMenuOuter = setMenuOpen;
    return (
      <PlatformCtx.Provider value={platform}>
        <div style={{ position: "relative", flex: 1, display: "flex", flexDirection: "column", height: "100%", overflow: "hidden" }}>
          <Conversation
            peer={peer}
            onBack={() => {}}
            onInfo={() => {}}
            onOpenAddr={() => {}}
            onMenu={platform === "android" ? () => setMenuOpen(true) : undefined}
          />
          {platform === "android" && menuOpen ? (
            <ConvMenu peer={peer} onContact={() => {}} onClose={() => setMenuOpen(false)} onCloseDm={() => setMenuOpen(false)} />
          ) : null}
        </div>
      </PlatformCtx.Provider>
    );
  }

  createRoot(document.getElementById("root")!).render(<Harness />);
  await settle(160);

  const checks: Check[] = [];
  const check = (name: string, ok: unknown, detail?: unknown) => checks.push({ name, ok: !!ok, detail });

  // Open the hub picker inside thread `pat.abcdef/design` with Home inherited from main chat's pin.
  if (platform === "desktop") {
    const chip = document.querySelector<HTMLButtonElement>(".chip.hubchip.pick");
    check("desktop thread header shows interactive pinned hub chip", !!chip && chip.classList.contains("pinned") && /via Home · priority/.test(chip.textContent || ""), { text: chip?.textContent, cls: chip?.className });
    chip?.click();
    await settle(120);
  } else {
    const more = document.querySelector<HTMLButtonElement>('button[aria-label="More"]');
    more?.click();
    await settle(120);
    const sendThrough = [...document.querySelectorAll<HTMLButtonElement>(".sheet .mi")].find((b) => /Send through/.test(b.textContent || ""));
    check("android thread menu offers Send through with inherited pin", !!sendThrough && /Home · priority/.test(sendThrough.textContent || ""), { text: sendThrough?.textContent });
    sendThrough?.click();
    await settle(120);
  }

  const menu = document.querySelector<HTMLElement>('[role="menu"][aria-label="Send through"]');
  const radios = [...document.querySelectorAll<HTMLButtonElement>('[role="menuitemradio"].hubopt')];
  const homeRow = radios.find((b) => /\bHome\b/.test(b.querySelector("b")?.textContent || ""));
  const officeRow = radios.find((b) => /\bOffice\b/.test(b.querySelector("b")?.textContent || ""));
  const noteText = menu?.querySelector(".hubnote")?.textContent || "";

  check("thread hub picker opens with shared HubPicker component", !!menu && radios.length >= 3, { count: radios.length });
  check("inherited pinned hub is selected (checked)", homeRow?.getAttribute("aria-checked") === "true" && officeRow?.getAttribute("aria-checked") === "false", {
    homeChecked: homeRow?.getAttribute("aria-checked"),
    officeChecked: officeRow?.getAttribute("aria-checked"),
  });
  check("selected hub in thread is labelled as following the main chat's pin", /priority, as in the main chat/i.test(homeRow?.textContent || ""), { homeText: homeRow?.textContent });
  check("thread picker explains pin applies to main chat and all threads", /main chat and all threads/i.test(noteText), { noteText });

  // Leave picker open for screenshot capture; post-capture interactions verify changing pin and single-hub threads.
  window.verifyHubPinInteractions = async () => {
    const post: Check[] = [];
    const pcheck = (name: string, ok: unknown, detail?: unknown) => post.push({ name, ok: !!ok, detail });

    // 1. Pick Office inside the thread -> updates contact pin for main chat and threads.
    officeRow?.click();
    await settle(120);
    pcheck("choosing a hub inside a thread updates the contact pin", setCalls.some((c) => c.hub === OFFICE) && routeFor(PAT).pinned === OFFICE && routeFor(THREAD_BOTH).pinned === OFFICE, { setCalls, mainPinned: routeFor(PAT).pinned });

    // 2. Reopen picker and pick Automatic -> unpins contact across main chat and threads.
    if (platform === "desktop") {
      document.querySelector<HTMLButtonElement>(".chip.hubchip.pick")?.click();
    } else {
      openMenuOuter?.(true);
      await settle(80);
      [...document.querySelectorAll<HTMLButtonElement>(".sheet .mi")].find((b) => /Send through/.test(b.textContent || ""))?.click();
    }
    await settle(100);
    const autoRow = [...document.querySelectorAll<HTMLButtonElement>('[role="menuitemradio"].hubopt')].find((b) => b.querySelector("b")?.textContent === "Automatic");
    autoRow?.click();
    await settle(120);
    pcheck("choosing Automatic inside a thread unpins main chat and threads", setCalls.some((c) => c.hub === null) && routeFor(PAT).pinned === null && routeFor(THREAD_BOTH).pinned === null, { setCalls, mainPinned: routeFor(PAT).pinned });

    // 3. Single-hub thread (`only-home`, held only on Home while contact is on Office + Home, pinned to Home):
    // picker must remain interactive, show Home checked as following main chat's pin, and note Office doesn't hold thread.
    pinned = HOME;
    setPeerOuter?.(THREAD_ONE);
    await settle(140);
    if (platform === "desktop") {
      const chip = document.querySelector<HTMLButtonElement>(".chip.hubchip.pick");
      pcheck("single-hub thread still offers hub picker for multi-hub pinned contact", !!chip, { text: chip?.textContent });
      chip?.click();
    } else {
      openMenuOuter?.(true);
      await settle(100);
      const sendThrough = [...document.querySelectorAll<HTMLButtonElement>(".sheet .mi")].find((b) => /Send through/.test(b.textContent || ""));
      pcheck("single-hub thread still offers Send through on Android", !!sendThrough, { text: sendThrough?.textContent });
      sendThrough?.click();
    }
    await settle(120);
    const oneRadios = [...document.querySelectorAll<HTMLButtonElement>('[role="menuitemradio"].hubopt')];
    const oneHome = oneRadios.find((b) => b.querySelector("b")?.textContent === "Home");
    const oneOffice = oneRadios.find((b) => b.querySelector("b")?.textContent === "Office");
    pcheck("single-hub thread picker shows inherited pin and notes other hub will move open threads",
      oneHome?.getAttribute("aria-checked") === "true" && /priority, as in the main chat/i.test(oneHome?.textContent || "") && /will move open threads here/i.test(oneOffice?.textContent || ""),
      { homeText: oneHome?.textContent, officeText: oneOffice?.textContent });

    // Close picker cleanly before verifying reaction pin-wait state.
    if (platform === "android") {
      document.querySelector<HTMLElement>(".sheet-scrim")?.click();
      openMenuOuter?.(false);
    } else {
      window.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
    }
    await settle(60);

    // 4. Queued reaction on an off-pin message shows visible waiting state (pending badge + pinwait banner with Use Automatic).
    const baseMsgs = MESSAGES[THREAD_BOTH];
    MESSAGES[THREAD_BOTH] = [
      {
        ...baseMsgs[0],
        hub: OFFICE,
        reactions: [{ by: "alex.123456", emoji: "👍", at: at(11) }],
        pending_reactions: [{ emoji: "👍", op: "add", not_on_pinned_hub: true }],
      } as unknown as Message,
      baseMsgs[1],
    ];
    pinned = HOME;
    setPeerOuter?.(THREAD_BOTH);
    await settle(160);
    const pendingBadge = document.querySelector<HTMLButtonElement>('.react-badge.pending[data-pending="add"]');
    const pinWait = document.querySelector<HTMLElement>('.sysnote[data-pinwait="1"]');
    pcheck("queued reaction waiting on pinned hub shows pending reaction badge",
      !!pendingBadge && /waiting/i.test(pendingBadge.title || ""),
      { found: !!pendingBadge, title: pendingBadge?.title, cls: pendingBadge?.className });
    pcheck("queued reaction waiting on pinned hub shows pinwait banner with Use Automatic",
      !!pinWait && /reaction waits/i.test(pinWait.textContent || "") && /Use Automatic/.test(pinWait.textContent || ""),
      { text: pinWait?.textContent });
    pinWait?.querySelector<HTMLButtonElement>("button.link")?.click();
    await settle(140);
    pcheck("clicking Use Automatic in reaction pinwait banner unpins contact",
      pinned === null && !document.querySelector('.sysnote[data-pinwait="1"]'),
      { pinned, bannerStillShown: !!document.querySelector('.sysnote[data-pinwait="1"]') });
    MESSAGES[THREAD_BOTH] = baseMsgs;

    return post;
  };

  window.hubPinReady = { platform, checks };
}

run().catch((e) => { window.hubPinError = String(e?.stack || e); });
