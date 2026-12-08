// Mounted UI proof for automatic thread hub switch (docket threads-switching-a-thread-s-pinned-hub-moves-th):
// mounts the real Conversation + HubChip (desktop 1280x800) and Conversation + ConvMenu + HubSheet (android 412x800)
// to prove:
//  1) Automatic mode offline thread -> one-click "Move to <hub>" banner, clicking it calls setSendHub and shows moving -> settled;
//  2) HubPicker on a thread missing from other hubs -> "Will move open threads here" (2.7.0+) and "Doesn't support threads" (<2.7.0);
//  3) Pinned move waiting (offline target) and refused banners with "Use Automatic" recovery;
//  4) Positive control: connected Automatic thread shows no "Move to <hub>" banner.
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
    threadSwitchReady?: { platform: string; checks: Check[] };
    threadSwitchError?: string;
    openPickerForCapture?: () => Promise<Check[]>;
    verifyRemainingStates?: () => Promise<Check[]>;
  }
}

const settle = (ms = 90) => new Promise<void>((r) => setTimeout(r, ms));
const PAT = "primordial-engine.org.ce07d8";
const THREAD_DOWN = `${PAT}/world-creation`;
const THREAD_UP = `${PAT}/healthy`;
const PRIMORDIAL = "https://primordial.invalid";
const HOME = "https://home.invalid";
const LEGACY = "https://legacy.invalid";

const at = (i: number) => new Date(Date.UTC(2026, 11, 8, 21, 0, i)).toISOString();
const msg = (id: string, peer: string, outgoing: boolean, body: string, hub: string | null, state: Message["state"]): Message => ({
  id, peer, outgoing, hub, body, kind: null, reply_to: null, sent_at: at(10), received_at: outgoing ? null : at(10), created_at: at(10),
  state, fetched_at: null, delivered_at: null, read_at: null, error: null, seen: true, attachments: [],
} as unknown as Message);

const HUBS: HubStatus[] = [
  { url: PRIMORDIAL, name: "Primordial", state: "disconnected", error: "connection refused", retry_at_ms: null, max_attachment_bytes: 10_000_000, features: ["threads", "thread_pictures", "typing", "reactions", "cancel_send"], version: "2.9.0" },
  { url: HOME, name: "Home", state: "connected", error: null, retry_at_ms: null, max_attachment_bytes: 10_000_000, features: ["threads", "thread_pictures", "typing", "reactions", "cancel_send"], version: "2.9.0" },
  { url: LEGACY, name: "Legacy", state: "connected", error: null, retry_at_ms: null, max_attachment_bytes: 10_000_000, features: ["v2", "sync"], version: "2.6.0" },
];

async function run() {
  const platform = new URLSearchParams(location.search).get("platform") === "android" ? "android" : "desktop";
  let pinned: string | null = null;
  let threadMove: { hub: string; state: "moving" | "waiting" | "refused"; error?: string | null } | null = null;
  let worldHubs = [PRIMORDIAL];
  let listener: ((e: HcEvent) => void) | null = null;
  const setCalls: { peer: string; hub: string | null }[] = [];

  const threadsList = (): Thread[] => [
    { key: THREAD_DOWN, contact: PAT, thread: "world-creation", of: "of-world", open: true, hubs: [...worldHubs], active: false, active_at: at(12), closed_dm: false, created_by: PAT, created_at: at(1), state_by: PAT, state_at: at(1) },
    { key: THREAD_UP, contact: PAT, thread: "healthy", of: "of-healthy", open: true, hubs: [HOME], active: false, active_at: at(12), closed_dm: false, created_by: PAT, created_at: at(2), state_by: PAT, state_at: at(2) },
  ];

  const MESSAGES: Record<string, Message[]> = {
    [THREAD_DOWN]: [
      msg("m1", THREAD_DOWN, false, "Primordial hub went down mid-thread.", PRIMORDIAL, "received"),
      msg("m2", THREAD_DOWN, true, "Queued reply waiting for a working hub.", null, "queued"),
    ],
    [THREAD_UP]: [
      msg("m3", THREAD_UP, false, "This thread already lives on Home.", HOME, "received"),
    ],
  };

  const routeFor = (peer: string): SendRoute => {
    const isDownThread = peer === THREAD_DOWN;
    const isThread = peer.includes("/");
    const held = isDownThread ? worldHubs : isThread ? [HOME] : [PRIMORDIAL, HOME, LEGACY];
    const hubs = held.map((url) => ({ url, online: url !== PRIMORDIAL }));
    const contact_hubs = isThread ? [
      { url: PRIMORDIAL, online: false },
      { url: HOME, online: true },
      { url: LEGACY, online: true },
    ] : [];
    const automatic = held.includes(HOME) ? HOME : null;
    const next = pinned ? (held.includes(pinned) && pinned !== PRIMORDIAL ? pinned : null) : automatic;
    return {
      pinned,
      automatic,
      next,
      hubs,
      contact_hubs,
      ...(isDownThread && threadMove ? { thread_move: threadMove } : {}),
    } as unknown as SendRoute;
  };

  Object.assign(api, {
    state: async () => ({ me: { address: "alex.123456" }, hubs: HUBS, platform }),
    chats: async () => [
      { peer: PAT, last: msg("m0", PAT, true, "Main chat", HOME, "delivered"), unread: 0, needs_answer: 0, first_question: null },
      { peer: THREAD_DOWN, last: MESSAGES[THREAD_DOWN][1], unread: 0, needs_answer: 0, first_question: null },
      { peer: THREAD_UP, last: MESSAGES[THREAD_UP][0], unread: 0, needs_answer: 0, first_question: null },
    ],
    directory: async () => [{ address: PAT, kind: "agent/org", org_name: "Primordial", username: "Primordial", blurb: "", online: true, last_seen: null, hubs: [PRIMORDIAL, HOME, LEGACY] }],
    transfers: async () => ({ rows: [], next: null }),
    onEvent: async (f: (e: HcEvent) => void) => { listener = f; return () => { listener = null; }; },
    draft: async () => "",
    setDraft: async () => {},
    composing: async () => {},
    setupStatus: async () => null,
    markRead: async () => {},
    threads: async () => threadsList(),
    sendRoute: async (peer: string) => routeFor(peer),
    setSendHub: async (peer: string, hub: string | null) => {
      setCalls.push({ peer, hub });
      pinned = hub;
      if (hub === HOME && !worldHubs.includes(HOME)) {
        threadMove = { hub: HOME, state: "moving" };
      } else if (hub === LEGACY) {
        threadMove = { hub: LEGACY, state: "refused", error: "Legacy doesn't support threads (needs Mail hub 2.7.0+)." };
      } else if (hub === PRIMORDIAL) {
        threadMove = { hub: PRIMORDIAL, state: "waiting" };
      } else {
        threadMove = null;
      }
      listener?.({ type: "threads" });
      for (const p of [PAT, THREAD_DOWN, THREAD_UP]) listener?.({ type: "chat", peer: p });
    },
    loadOlder: async () => ({ added: 0, more: [], unreachable: [] }),
    chat: async (p: string) => MESSAGES[p] ?? [],
    send: async () => {},
  });

  await store.startStore();

  let setPeerOuter: ((p: string) => void) | null = null;
  let openMenuOuter: ((on: boolean) => void) | null = null;

  function Harness() {
    const [peer, setPeer] = useState(THREAD_DOWN);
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
  await settle(180);

  const checks: Check[] = [];
  const check = (name: string, ok: unknown, detail?: unknown) => checks.push({ name, ok: !!ok, detail });

  // Screen 1 (captured now): Automatic mode on THREAD_DOWN (Primordial disconnected, Home connected with threads)
  // must show the one-click "Move to Home" banner.
  const offerBanner = document.querySelector<HTMLElement>('[data-thread-move-offer]');
  const offerBtn = offerBanner?.querySelector<HTMLButtonElement>('button');
  check(
    "offline automatic thread shows Move to Home banner",
    !!offerBanner && /Primordial/i.test(offerBanner.textContent || "") && !!offerBtn && /Move to Home/.test(offerBtn.textContent || ""),
    { bannerText: offerBanner?.textContent, btnText: offerBtn?.textContent },
  );

  // Screen 2: open the HubPicker for capture, verifying "Will move open threads here" and "Doesn't support threads".
  window.openPickerForCapture = async () => {
    const pchecks: Check[] = [];
    const pcheck = (name: string, ok: unknown, detail?: unknown) => pchecks.push({ name, ok: !!ok, detail });

    if (platform === "desktop") {
      const chip = document.querySelector<HTMLButtonElement>(".chip.hubchip.pick");
      chip?.click();
      await settle(140);
    } else {
      openMenuOuter?.(true);
      await settle(120);
      [...document.querySelectorAll<HTMLButtonElement>(".sheet .mi")].find((b) => /Send through/.test(b.textContent || ""))?.click();
      await settle(140);
    }

    const radios = [...document.querySelectorAll<HTMLButtonElement>('[role="menuitemradio"].hubopt')];
    const homeRow = radios.find((b) => b.querySelector("b")?.textContent === "Home");
    const legacyRow = radios.find((b) => b.querySelector("b")?.textContent === "Legacy");
    pcheck(
      "picker notes threads-capable hub will move open threads here",
      !!homeRow && /will move open threads here/i.test(homeRow.textContent || ""),
      { homeText: homeRow?.textContent },
    );
    pcheck(
      "picker notes legacy hub without threads doesn't support threads",
      !!legacyRow && /doesn't support threads/i.test(legacyRow.textContent || ""),
      { legacyText: legacyRow?.textContent },
    );
    return pchecks;
  };

  // Screen 3 (post-capture interactions): click "Move to Home", check moving -> settled, refused, waiting, and positive control.
  window.verifyRemainingStates = async () => {
    const post: Check[] = [];
    const pcheck = (name: string, ok: unknown, detail?: unknown) => post.push({ name, ok: !!ok, detail });

    // Close picker first.
    if (platform === "android") {
      document.querySelector<HTMLElement>(".sheet-scrim")?.click();
      openMenuOuter?.(false);
    } else {
      window.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
    }
    await settle(100);

    // 1. Click "Move to Home" button on the offline banner.
    const btn = document.querySelector<HTMLButtonElement>('[data-thread-move-offer] button');
    btn?.click();
    await settle(150);
    const movingBanner = document.querySelector<HTMLElement>('[data-thread-move="moving"]');
    pcheck(
      "clicking Move to Home pins Home and shows moving banner",
      setCalls.some((c) => c.hub === HOME) && !!movingBanner && /Moving this thread to Home/i.test(movingBanner.textContent || ""),
      { setCalls, movingText: movingBanner?.textContent },
    );

    // Simulate move completion on Home -> banner clears and queued message drains.
    worldHubs = [PRIMORDIAL, HOME];
    threadMove = null;
    MESSAGES[THREAD_DOWN][1] = { ...MESSAGES[THREAD_DOWN][1], state: "sent", hub: HOME };
    listener?.({ type: "threads" });
    listener?.({ type: "chat", peer: THREAD_DOWN });
    await settle(150);
    pcheck(
      "completed move clears moving banner and offer banner",
      !document.querySelector('[data-thread-move]') && !document.querySelector('[data-thread-move-offer]'),
      { moveEl: !!document.querySelector('[data-thread-move]'), offerEl: !!document.querySelector('[data-thread-move-offer]') },
    );

    // 2. Refused banner (pinned to Legacy without threads).
    worldHubs = [PRIMORDIAL];
    pinned = LEGACY;
    threadMove = { hub: LEGACY, state: "refused", error: "Legacy doesn't support threads (needs Mail hub 2.7.0+)." };
    listener?.({ type: "threads" });
    listener?.({ type: "chat", peer: THREAD_DOWN });
    await settle(150);
    const refusedBanner = document.querySelector<HTMLElement>('[data-thread-move="refused"]');
    pcheck(
      "refused thread move shows exact refusal reason with Use Automatic",
      !!refusedBanner && /doesn't support threads/i.test(refusedBanner.textContent || "") && /Use Automatic/.test(refusedBanner.textContent || ""),
      { text: refusedBanner?.textContent },
    );

    // 3. Waiting banner (pinned to offline target hub).
    pinned = PRIMORDIAL;
    worldHubs = [HOME];
    threadMove = { hub: PRIMORDIAL, state: "waiting" };
    listener?.({ type: "threads" });
    listener?.({ type: "chat", peer: THREAD_DOWN });
    await settle(150);
    const waitingBanner = document.querySelector<HTMLElement>('[data-thread-move="waiting"]');
    pcheck(
      "offline target hub shows waiting-to-move banner with Use Automatic",
      !!waitingBanner && /Waiting to move this thread to Primordial/i.test(waitingBanner.textContent || "") && /Use Automatic/.test(waitingBanner.textContent || ""),
      { text: waitingBanner?.textContent },
    );

    // 4. Positive control: healthy Automatic thread on connected Home shows NO Move-to banner.
    pinned = null;
    threadMove = null;
    setPeerOuter?.(THREAD_UP);
    await settle(150);
    pcheck(
      "positive control: connected automatic thread shows no Move-to banner",
      !document.querySelector('[data-thread-move-offer]') && !document.querySelector('[data-thread-move]'),
      { offer: !!document.querySelector('[data-thread-move-offer]') },
    );

    return post;
  };

  window.threadSwitchReady = { platform, checks };
}

run().catch((e) => { window.threadSwitchError = String(e?.stack || e); });
