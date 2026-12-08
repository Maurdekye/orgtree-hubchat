// Copy thread mention proof entry (docket copy-thread-mention-context-menu-entry-in-hubcha):
// mounts the real ChatRows, Conversation, ConvMenu, CtxMenu and ToastProbe in offscreen Electron
// (desktop 1280x800 and android 412x800) with a recording clipboard stub (real OS clipboard never touched).
import { useState } from "react";
import { createRoot } from "react-dom/client";
import { api, type HcEvent, type HubStatus, type Message, type SendRoute, type Thread } from "../src/api";
import { ConvMenu } from "../src/components/Android";
import { ChatRows, useFilteredChats } from "../src/components/ChatList";
import { Conversation } from "../src/components/Conversation";
import { CtxMenu } from "../src/components/CtxMenu";
import { PlatformCtx } from "../src/components/ui";
import { closeMenu } from "../src/lib/ctxmenu";
import { parseOref } from "../src/lib/orgtreeRefs";
import * as store from "../src/lib/store";
import { useToasts } from "../src/lib/toast";

type Check = { name: string; ok: boolean; detail?: unknown };
declare global {
  interface Window {
    ctmReady?: { platform: string; checks: Check[] };
    ctmError?: string;
    ctmShowHeaderMenu?: () => Promise<void>;
  }
}

const settle = (ms = 60) => new Promise<void>((r) => setTimeout(r, ms));
const ME = "pat.3f9c2a";
const HUB = "https://office.invalid";
const RENAMED_LOCAL = "old-name.someone.4d5e6f";
const REMOTE_ORG = "old-remote.other.aa11bb";
const FALLBACK_ORG = "primordial-engine.ncola_k8bx.ce07d8";
const MAYA = "maya.e71f2b";

const T_LOCAL = `${RENAMED_LOCAL}/world-creation`;
const T_REMOTE = `${REMOTE_ORG}/world-creation`;
const T_FALLBACK = `${FALLBACK_ORG}/world-creation`;
const T_PERSON = `${MAYA}/weekend-trip`;
const T_LEFTOVER = `${RENAMED_LOCAL}/gone-thread~1`;

const at = (i: number) => new Date(Date.UTC(2026, 11, 8, 19, 0, i)).toISOString();
const msg = (id: string, peer: string, outgoing: boolean, body: string): Message => ({
  id, peer, outgoing, hub: HUB, body, kind: null, reply_to: null, sent_at: at(10), received_at: at(10), created_at: at(10),
  state: outgoing ? "delivered" : "received", fetched_at: null, delivered_at: at(10), read_at: null, error: null, seen: true, attachments: [],
} as unknown as Message);

const HUBS: HubStatus[] = [
  { url: HUB, name: "Office", state: "connected", error: null, retry_at_ms: null, max_attachment_bytes: 10_000_000, features: ["threads", "typing", "reactions", "cancel_send", "thread_pictures"], version: "2.9.0" },
];

const THREADS: Thread[] = [
  { key: T_LOCAL, contact: RENAMED_LOCAL, thread: "world-creation", of: "of-local", open: true, hubs: [HUB], listening: null, active_now: false, active_at: at(20), closed_dm: false, created_at: at(5), state_at: at(5) },
  { key: T_REMOTE, contact: REMOTE_ORG, thread: "world-creation", of: "of-remote", open: true, hubs: [HUB], listening: null, active_now: false, active_at: at(19), closed_dm: false, created_at: at(4), state_at: at(4) },
  { key: T_FALLBACK, contact: FALLBACK_ORG, thread: "world-creation", of: "of-fallback", open: true, hubs: [HUB], listening: null, active_now: false, active_at: at(18), closed_dm: false, created_at: at(3), state_at: at(3) },
  { key: T_PERSON, contact: MAYA, thread: "weekend-trip", of: "of-person", open: true, hubs: [HUB], listening: null, active_now: false, active_at: at(17), closed_dm: false, created_at: at(2), state_at: at(2) },
];

const MESSAGES: Record<string, Message[]> = {
  [T_LOCAL]: [
    msg("m1", T_LOCAL, false, "Tracking the world-creation work in @thread:gamma/pat.3f9c2a/world-creation."),
  ],
  [T_REMOTE]: [
    msg("m2", T_REMOTE, false, "Remote org thread check."),
  ],
  [T_FALLBACK]: [
    msg("m3", T_FALLBACK, false, "See @thread:primordial-engine/pat.3f9c2a/world-creation for details."),
  ],
  [T_PERSON]: [
    msg("m4", T_PERSON, false, "Packing list for Saturday."),
  ],
  [MAYA]: [
    msg("m5", MAYA, false, "Hey there!"),
  ],
  [T_LEFTOVER]: [
    msg("m6", T_LEFTOVER, true, "Unsent note in removed thread"),
  ],
};

function ToastProbe() {
  const list = useToasts();
  return <div id="toasts" style={{ position: "fixed", bottom: 8, right: 8, fontSize: 12, opacity: 0.75 }}>{list.map((t) => t.text).join("|")}</div>;
}

function LiveChatList({ selected, onOpen }: { selected: string | null; onOpen: (key: string) => void }) {
  const { rows } = useFilteredChats("all", "", selected);
  return <ChatRows rows={rows} selected={selected} onOpen={onOpen} onInfo={() => {}} onCloseDm={() => {}} />;
}

async function run() {
  const platform = new URLSearchParams(location.search).get("platform") === "android" ? "android" : "desktop";

  // Recording clipboard stub: never touches the real OS clipboard.
  const copied: string[] = [];
  Object.defineProperty(navigator, "clipboard", {
    value: { writeText: async (text: string) => { copied.push(text); } },
    configurable: true,
  });
  document.execCommand = () => false;

  const orgtreeOpened: [string, string | null][] = [];
  const navOpened: string[] = [];

  const localOrgs = [
    { slug: "gamma", name: "Gamma Lab", address: RENAMED_LOCAL },
    { slug: "alpha-tower", name: "Alpha There", address: REMOTE_ORG, remote_slug: "alpha" },
  ];

  const routeFor = (): SendRoute => ({
    pinned: null, automatic: HUB, next: HUB,
    hubs: [{ url: HUB, online: true }],
    contact_hubs: [{ url: HUB, online: true }],
  } as unknown as SendRoute);

  Object.assign(api, {
    state: async () => ({ me: { id: "me", address: ME, name: "Pat", about: "" }, hubs: HUBS, platform, recovery_saved: true, file_background_hint: null }),
    chats: async () => [
      { peer: RENAMED_LOCAL, last: msg("c1", RENAMED_LOCAL, false, "Main Gamma chat"), unread: 0, needs_answer: 0, first_question: null },
      { peer: T_LOCAL, last: MESSAGES[T_LOCAL][0], unread: 0, needs_answer: 0, first_question: null },
      { peer: T_LEFTOVER, last: MESSAGES[T_LEFTOVER][0], unread: 0, needs_answer: 0, first_question: null },
      { peer: REMOTE_ORG, last: msg("c2", REMOTE_ORG, false, "Main Alpha There chat"), unread: 0, needs_answer: 0, first_question: null },
      { peer: T_REMOTE, last: MESSAGES[T_REMOTE][0], unread: 0, needs_answer: 0, first_question: null },
      { peer: FALLBACK_ORG, last: msg("c3", FALLBACK_ORG, false, "Main Primordial chat"), unread: 0, needs_answer: 0, first_question: null },
      { peer: T_FALLBACK, last: MESSAGES[T_FALLBACK][0], unread: 0, needs_answer: 0, first_question: null },
      { peer: MAYA, last: MESSAGES[MAYA][0], unread: 0, needs_answer: 0, first_question: null },
      { peer: T_PERSON, last: MESSAGES[T_PERSON][0], unread: 0, needs_answer: 0, first_question: null },
    ],
    directory: async () => [
      { address: RENAMED_LOCAL, kind: "org", org_name: "Gamma Lab", username: "", blurb: "", online: true, last_seen: null, hubs: [HUB] },
      { address: REMOTE_ORG, kind: "agent/org", org_name: "Alpha There", username: "", blurb: "", online: true, last_seen: null, hubs: [HUB] },
      { address: FALLBACK_ORG, kind: "org", org_name: "Primordial Engine", username: "", blurb: "", online: true, last_seen: null, hubs: [HUB] },
      { address: MAYA, kind: "person", org_name: "", username: "Maya", blurb: "", online: true, last_seen: null, hubs: [HUB] },
    ],
    transfers: async () => ({ rows: [], next: null }),
    onEvent: async (_f: (e: HcEvent) => void) => () => {},
    draft: async () => "",
    setDraft: async () => {},
    composing: async () => {},
    setupStatus: async () => null,
    markRead: async () => {},
    threads: async () => THREADS,
    sendRoute: async () => routeFor(),
    loadOlder: async () => ({ added: 0, more: [], unreachable: [] }),
    chat: async (p: string) => MESSAGES[p] ?? [],
    send: async () => {},
    picture: async () => null,
    threadPicture: async () => null,
    localOrgtreeOrgs: async () => (platform === "desktop" ? localOrgs : []),
    orgtreeLinks: async () => platform === "desktop",
    openOrgtreeLink: async (org: string, token: string | null) => { orgtreeOpened.push([org, token]); },
  });

  await store.startStore();

  let setPeerOuter: ((p: string) => void) | null = null;
  let setViewOuter: ((v: "list" | "conv") => void) | null = null;
  let setConvMenuOuter: ((on: boolean) => void) | null = null;

  function Harness() {
    const [peer, setPeer] = useState(platform === "desktop" ? T_LOCAL : T_FALLBACK);
    const [view, setView] = useState<"list" | "conv">("list");
    const [convMenu, setConvMenu] = useState(false);
    setPeerOuter = setPeer;
    setViewOuter = setView;
    setConvMenuOuter = setConvMenu;
    return (
      <PlatformCtx.Provider value={platform}>
        {platform === "desktop" ? (
          <div style={{ display: "flex", height: "100%", width: "100%", overflow: "hidden" }}>
            <aside className="clist scroll" style={{ width: 320, borderRight: "1px solid var(--line)", overflowY: "auto", flexShrink: 0 }}>
              <LiveChatList selected={peer} onOpen={(k) => { navOpened.push(k); setPeer(k); }} />
            </aside>
            <div style={{ flex: 1, display: "flex", flexDirection: "column", minWidth: 0, height: "100%" }}>
              <Conversation
                peer={peer}
                onBack={() => {}}
                onInfo={() => {}}
                onOpenAddr={(a) => { navOpened.push(a); }}
                onContact={() => {}}
                onCloseDm={() => {}}
              />
            </div>
          </div>
        ) : (
          <div style={{ position: "relative", height: "100%", width: "100%", display: "flex", flexDirection: "column", overflow: "hidden" }}>
            {view === "list" ? (
              <div className="scr-body" style={{ flex: 1, overflowY: "auto" }}>
                <LiveChatList selected={null} onOpen={(k) => { navOpened.push(k); setPeer(k); }} />
              </div>
            ) : (
              <>
                <Conversation
                  peer={peer}
                  onBack={() => {}}
                  onInfo={() => {}}
                  onOpenAddr={(a) => { navOpened.push(a); }}
                  onContact={() => {}}
                  onMenu={() => setConvMenu(true)}
                  onCloseDm={() => {}}
                />
                {convMenu ? (
                  <ConvMenu peer={peer} onContact={() => {}} onClose={() => setConvMenu(false)} onCloseDm={() => {}} />
                ) : null}
              </>
            )}
          </div>
        )}
        <CtxMenu />
        <ToastProbe />
      </PlatformCtx.Provider>
    );
  }

  createRoot(document.getElementById("root")!).render(<Harness />);
  await settle(160);

  const items = () => [...document.querySelectorAll<HTMLButtonElement>('[role="menuitem"]')];
  const labels = () => items().map((e) => e.textContent?.trim() ?? "");
  const pick = (label: string) => items().find((e) => (e.textContent?.trim() ?? "") === label);
  const lastToast = () => (document.getElementById("toasts")?.textContent ?? "").split("|").filter(Boolean).pop() ?? "";
  const ctxClick = async (el: Element | null) => {
    if (!el) throw Error("missing target element for contextmenu");
    const r = el.getBoundingClientRect();
    el.dispatchEvent(new MouseEvent("contextmenu", {
      bubbles: true, cancelable: true,
      clientX: Math.max(16, Math.round(r.left + Math.min(80, r.width / 2))),
      clientY: Math.max(16, Math.round(r.top + r.height / 2)),
    }));
    await settle(60);
  };
  const clickItem = async (label: string) => {
    const btn = pick(label);
    if (!btn) return false;
    btn.click();
    await settle(60);
    return true;
  };
  const reset = async () => { closeMenu(); copied.length = 0; await settle(40); };

  const checks: Check[] = [];
  const check = (name: string, ok: boolean, detail?: unknown) => checks.push({ name, ok: !!ok, detail });

  if (platform === "desktop") {
    // D1: Renamed local org thread row in ChatRows
    await reset();
    await ctxClick(document.querySelector(`.crow[data-chat="${T_LOCAL}"]`));
    const d1Labels = labels();
    const d1CopyIdx = d1Labels.indexOf("Copy mention");
    const d1LinkIdx = d1Labels.indexOf("Copy link");
    const d1Adj = d1CopyIdx >= 0 && d1LinkIdx >= 0 && Math.abs(d1CopyIdx - d1LinkIdx) === 1;
    await clickItem("Copy mention");
    const d1Want = `@thread:gamma/${ME}/world-creation`;
    const d1Parsed = copied[0] ? parseOref(copied[0]) : null;
    check("D1 renamed local org thread row offers Copy mention next to Copy link and copies authoritative local slug",
      d1Adj && copied.length === 1 && copied[0] === d1Want && lastToast() === "Mention copied" && d1Parsed?.org === "gamma" && d1Parsed?.id === "world-creation",
      { d1Labels, copied: [...copied], toast: lastToast() });

    // D2: Remote org thread row uses remote_slug, never alias or stale address prefix
    await reset();
    await ctxClick(document.querySelector(`.crow[data-chat="${T_REMOTE}"]`));
    const d2Labels = labels();
    await clickItem("Copy mention");
    const d2Want = `@thread:alpha/${ME}/world-creation`;
    check("D2 remote org thread row copies remote.slug (alpha), not local alias (alpha-tower) or address prefix",
      d2Labels.includes("Copy mention") && copied.length === 1 && copied[0] === d2Want && lastToast() === "Mention copied" && !!parseOref(copied[0]),
      { d2Labels, copied: [...copied], toast: lastToast() });

    // D3: Non-local org thread row falls back to orgOfAddress
    await reset();
    await ctxClick(document.querySelector(`.crow[data-chat="${T_FALLBACK}"]`));
    const d3Labels = labels();
    await clickItem("Copy mention");
    const d3Want = `@thread:primordial-engine/${ME}/world-creation`;
    check("D3 non-local org thread row falls back to orgOfAddress and round-trips through parseOref",
      d3Labels.includes("Copy mention") && copied.length === 1 && copied[0] === d3Want && lastToast() === "Mention copied" && parseOref(copied[0])?.org === "primordial-engine",
      { d3Labels, copied: [...copied], toast: lastToast() });

    // D4: Person-to-person thread row keeps Copy link, gets NO Copy mention
    await reset();
    await ctxClick(document.querySelector(`.crow[data-chat="${T_PERSON}"]`));
    const d4Labels = labels();
    check("D4 person-to-person thread row keeps Copy link and omits Copy mention",
      d4Labels.includes("Copy link") && !d4Labels.includes("Copy mention"),
      { d4Labels });

    // D5: Leftover org thread row omits both Copy mention and Copy link
    await reset();
    await ctxClick(document.querySelector(`.crow[data-chat="${T_LEFTOVER}"]`));
    const d5Labels = labels();
    check("D5 leftover org thread row omits Copy mention and Copy link",
      !d5Labels.includes("Copy mention") && !d5Labels.includes("Copy link"),
      { d5Labels });

    // D6: Desktop thread header (.conv-head .who and .tname) for renamed local org
    await reset();
    setPeerOuter?.(T_LOCAL);
    await settle(120);
    await ctxClick(document.querySelector(".conv-head .who"));
    const d6Labels = labels();
    const d6Count = d6Labels.filter((l) => l === "Copy mention").length;
    const d6Adj = d6Count === 1 && d6Labels.includes("Copy link") && Math.abs(d6Labels.indexOf("Copy mention") - d6Labels.indexOf("Copy link")) === 1;
    await clickItem("Copy mention");
    const d6CopiedMention = [...copied];
    const d6ToastMention = lastToast();
    copied.length = 0;
    await ctxClick(document.querySelector(".conv-head .tname"));
    const d6ChipLabels = labels();
    await clickItem("Copy link");
    const d6CopiedLink = [...copied];
    check("D6 desktop org thread header menu has single Copy mention next to Copy link and copies @thread: mention + link",
      d6Adj && JSON.stringify(d6ChipLabels) === JSON.stringify(d6Labels)
      && d6CopiedMention[0] === d1Want && d6ToastMention === "Mention copied"
      && d6CopiedLink[0] === `hubchat://chat?to=${RENAMED_LOCAL}&thread=world-creation` && lastToast() === "Link copied",
      { d6Labels, d6CopiedMention, d6ToastMention, d6CopiedLink, toast: lastToast() });

    // D7: Desktop person-to-person thread header keeps Copy link and omits Copy mention
    await reset();
    setPeerOuter?.(T_PERSON);
    await settle(100);
    await ctxClick(document.querySelector(".conv-head .who"));
    const d7Labels = labels();
    check("D7 desktop person-to-person thread header keeps Copy link and omits Copy mention",
      d7Labels.includes("Copy link") && !d7Labels.includes("Copy mention"),
      { d7Labels });

    // D8: Control — Desktop main chat header keeps Copy mention (@net:<contact>) and has no Copy link
    await reset();
    setPeerOuter?.(MAYA);
    await settle(100);
    await ctxClick(document.querySelector(".conv-head .who"));
    const d8Labels = labels();
    await clickItem("Copy mention");
    check("D8 control: desktop main chat header keeps Copy mention (@net:<contact>) without Copy link",
      d8Labels.includes("Copy mention") && !d8Labels.includes("Copy link") && copied[0] === `@net:${MAYA}` && lastToast() === "Mention copied",
      { d8Labels, copied: [...copied], toast: lastToast() });

    // D9: Round-trip in MessageView: pasted @thread:gamma/... chip inside renamed local org chat opens in Hubchat
    await reset();
    setPeerOuter?.(T_LOCAL);
    await settle(120);
    navOpened.length = 0;
    orgtreeOpened.length = 0;
    const chip = document.querySelector<HTMLAnchorElement>(`a.oref.k-thread[data-oref="${d1Want}"]`);
    const chipOpenClass = !!chip && chip.classList.contains("on");
    if (chip) { chip.click(); await settle(60); }
    check("D9 renamed local org @thread: mention round-trips in MessageView as clickable own-thread chip",
      chipOpenClass && navOpened.includes(T_LOCAL) && orgtreeOpened.length === 0,
      { chipFound: !!chip, chipClass: chip?.className ?? null, chipTitle: chip?.title ?? null, navOpened: [...navOpened], orgtreeOpened: [...orgtreeOpened] });

    // Hold desktop thread-list menu open on Gamma Lab / world-creation for screenshot 1 (`desktop-list.png`)
    await reset();
    await ctxClick(document.querySelector(`.crow[data-chat="${T_LOCAL}"]`));
    window.ctmShowHeaderMenu = async () => {
      await reset();
      await ctxClick(document.querySelector(".conv-head .who"));
      await settle(60);
    };
  } else {
    // Android (412x800)
    // A1: Long-press org thread row opens bottom sheet with Copy mention next to Copy link
    await reset();
    await ctxClick(document.querySelector(`.crow[data-chat="${T_FALLBACK}"]`));
    const a1Sheet = !!document.querySelector(".sheet.contact-file-menu");
    const a1Labels = labels();
    const a1Adj = a1Labels.includes("Copy mention") && a1Labels.includes("Copy link") && Math.abs(a1Labels.indexOf("Copy mention") - a1Labels.indexOf("Copy link")) === 1;
    await clickItem("Copy mention");
    const a1Want = `@thread:primordial-engine/${ME}/world-creation`;
    check("A1 android org thread long-press sheet has Copy mention next to Copy link and copies fallback @thread: mention",
      a1Sheet && a1Adj && copied[0] === a1Want && lastToast() === "Mention copied" && !!parseOref(copied[0]),
      { a1Sheet, a1Labels, copied: [...copied], toast: lastToast() });

    // A2: Long-press person thread row keeps Copy link and omits Copy mention
    await reset();
    await ctxClick(document.querySelector(`.crow[data-chat="${T_PERSON}"]`));
    const a2Labels = labels();
    check("A2 android person thread long-press sheet keeps Copy link and omits Copy mention",
      a2Labels.includes("Copy link") && !a2Labels.includes("Copy mention"),
      { a2Labels });

    // A3: Long-press leftover org thread row omits both Copy mention and Copy link
    await reset();
    await ctxClick(document.querySelector(`.crow[data-chat="${T_LEFTOVER}"]`));
    const a3Labels = labels();
    check("A3 android leftover thread long-press sheet omits Copy mention and Copy link",
      !a3Labels.includes("Copy mention") && !a3Labels.includes("Copy link"),
      { a3Labels });

    // A4: Android ConvMenu (⋮ sheet) on org thread has single Copy mention next to Copy link
    await reset();
    setPeerOuter?.(T_FALLBACK);
    setViewOuter?.("conv");
    setConvMenuOuter?.(true);
    await settle(120);
    const a4Labels = labels();
    const a4Count = a4Labels.filter((l) => l === "Copy mention").length;
    const a4Adj = a4Count === 1 && a4Labels.includes("Copy link") && Math.abs(a4Labels.indexOf("Copy mention") - a4Labels.indexOf("Copy link")) === 1;
    await clickItem("Copy mention");
    const a4Mention = [...copied];
    const a4MentionToast = lastToast();
    copied.length = 0;
    setConvMenuOuter?.(true);
    await settle(80);
    await clickItem("Copy link");
    const a4Link = [...copied];
    check("A4 android ConvMenu on org thread has single Copy mention next to Copy link and copies mention + link",
      a4Adj && a4Mention[0] === a1Want && a4MentionToast === "Mention copied"
      && a4Link[0] === `hubchat://chat?to=${FALLBACK_ORG}&thread=world-creation` && lastToast() === "Link copied",
      { a4Labels, a4Mention, a4MentionToast, a4Link, toast: lastToast() });

    // A5: Android ConvMenu on person thread keeps Copy link and omits Copy mention
    await reset();
    setPeerOuter?.(T_PERSON);
    setConvMenuOuter?.(true);
    await settle(100);
    const a5Labels = labels();
    check("A5 android ConvMenu on person thread keeps Copy link and omits Copy mention",
      a5Labels.includes("Copy link") && !a5Labels.includes("Copy mention"),
      { a5Labels });

    // A6: Control — Android ConvMenu on main chat keeps Copy mention (@net:<contact>) without Copy link
    await reset();
    setPeerOuter?.(MAYA);
    setConvMenuOuter?.(true);
    await settle(100);
    const a6Labels = labels();
    await clickItem("Copy mention");
    check("A6 control: android ConvMenu on main chat keeps Copy mention (@net:<contact>) without Copy link",
      a6Labels.includes("Copy mention") && !a6Labels.includes("Copy link") && copied[0] === `@net:${MAYA}` && lastToast() === "Mention copied",
      { a6Labels, copied: [...copied], toast: lastToast() });

    // Hold Android thread-list long-press sheet open for screenshot 1 (`android-list.png`)
    setConvMenuOuter?.(false);
    setViewOuter?.("list");
    await settle(100);
    await ctxClick(document.querySelector(`.crow[data-chat="${T_FALLBACK}"]`));
    window.ctmShowHeaderMenu = async () => {
      closeMenu();
      setPeerOuter?.(T_FALLBACK);
      setViewOuter?.("conv");
      setConvMenuOuter?.(true);
      await settle(100);
    };
  }

  window.ctmReady = { platform, checks };
}

run().catch((e) => {
  window.ctmError = e instanceof Error ? e.stack || e.message : String(e);
});
