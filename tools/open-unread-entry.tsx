// Mounted App, synthetic API only: a chat that got new messages while another chat was open opens, from the chat
// list, at those messages (docket hubchat-opening-a-chat-from-the-chat-list-after-a, USER 2026-12-01 21:36Z
// mcd6d38223584 "if a new message arrives in a chat i dont have focused and i click on it, it should show the
// message"). Kim has a question card waiting far up its history; Max has none. No hub, network or real clipboard.
// ?platform=desktop|android
import { createRoot } from "react-dom/client";
import App from "../src/App";
import { api, type Contact, type Message } from "../src/api";
import { mockApi } from "../src/lib/mock";

type Check = { name: string; ok: boolean; detail?: unknown };
declare global {
  interface Window {
    unreadFixture?: { checks: Check[]; platform: string; step: (name: string) => Promise<unknown> };
    unreadFixtureError?: string;
  }
}
const sleep = (ms: number) => new Promise<void>((r) => setTimeout(r, ms));
const frame = () => new Promise<void>((r) => requestAnimationFrame(() => r()));
const until = async (f: () => boolean, ms: number) => { const t = performance.now(); while (performance.now() - t < ms) { if (f()) return true; await sleep(25); } return f(); };
const KIM = "kim.19ac02", LEE = "lee.33bd01", MAX = "max.5e0f11", ZOE = "zoe.7a2c40", ME = "scratch.abcdef";
const HUB = "wss://hub-a.invalid";

async function run() {
  const platform = new URLSearchParams(location.search).get("platform") === "android" ? "android" : "desktop";
  const checks: Check[] = [];
  const check = (name: string, ok: unknown, detail?: unknown) => { checks.push({ name, ok: !!ok, ...(ok ? {} : { detail }) }); };
  const contact = (address: string, username: string) => ({ address, kind: "person", org_name: "", username, blurb: "", online: true, busy: false, last_seen: null, hubs: [HUB], picture: null } as unknown as Contact);
  let clock = 0;
  const msg = (peer: string, id: string, outgoing: boolean, body: string, extra: Partial<Message> = {}): Message => ({ id, peer, outgoing, hub: HUB, body, kind: null, reply_to: null,
    created_at: new Date(1700000000000 + (clock++) * 60000).toISOString(), sent_at: null, received_at: null, state: "received", fetched_at: null, delivered_at: null, read_at: null,
    error: null, seen: true, attachments: [], ...extra } as unknown as Message);
  const history = (peer: string, p: string, question: boolean, n = 30, at = 4) => {
    const l: Message[] = [];
    for (let i = 0; i < n; i++) {
      if (question && i === at) l.push(msg(peer, p + "-q", false, "Which channel should rc4 go to?", { kind: "question", question: { options: ["Beta", "Stable"], multiple: false } } as Partial<Message>));
      else l.push(msg(peer, p + i, i % 3 === 0, `Message ${i}: ` + "a line of chat text that wraps on a narrow window. ".repeat(1 + (i % 3))));
    }
    return l;
  };
  const chats: Record<string, Message[]> = { [KIM]: history(KIM, "k", true), [MAX]: history(MAX, "x", false), [LEE]: [msg(LEE, "l0", false, "hi"), msg(LEE, "l1", true, "hello")],
    // Zoe: a long history (older pages load as the top comes near), a question waiting near the top of the newest page
    [ZOE]: history(ZOE, "z", true, 130, 84) };
  const unread: Record<string, number> = { [KIM]: 0, [MAX]: 0, [LEE]: 0, [ZOE]: 0 };
  // Kim's card stays unanswered throughout (nothing replies to it)
  const pending = (peer: string) => (peer === KIM ? { needs_answer: 1, first_question: "k-q" } : peer === ZOE ? { needs_answer: 1, first_question: "z-q" } : { needs_answer: 0, first_question: null });
  let emit: ((e: unknown) => void) | null = null;
  const listeners: ((e: unknown) => void)[] = [];
  Object.assign(api, mockApi, {
    state: async () => ({ ...await mockApi.state(), me: { id: "scratch", address: ME, name: "Scratch", about: "" }, hubs: [{ url: HUB, name: "Hub A", state: "connected", error: null, retry_at_ms: null, max_attachment_bytes: 1 << 30, features: ["v2"] }], platform, recovery_saved: true, file_background_hint: null }),
    directory: async () => [contact(KIM, "Kim"), contact(LEE, "Lee"), contact(MAX, "Max"), contact(ZOE, "Zoe")],
    chats: async () => [KIM, MAX, LEE, ZOE].map((peer) => ({ peer, last: chats[peer]!.at(-1), unread: unread[peer], ...pending(peer) })),
    // pages as the core gives them: the newest `limit`, those before `before`, or everything from `from` on
    chat: async (peer: string, o: { limit?: number; before?: Message | null; from?: Message | null } = {}) => {
      let l = chats[peer] ?? [];
      const at = (m?: Message | null) => (m ? l.findIndex((x) => x.id === m.id) : -1);
      if (o.before) l = l.slice(0, Math.max(0, at(o.before)));
      else if (o.from) l = l.slice(Math.max(0, at(o.from)));
      if (o.limit) l = l.slice(-o.limit);
      return l.map((m) => ({ ...m }));
    },
    message: async (id: string) => Object.values(chats).flat().find((m) => m.id === id) ?? null,
    picture: async () => null,
    transfers: async () => ({ rows: [], next: null }),
    // every listener: the store's, and since B2 (48b8d31) each message's feed chips (FeedMention) listen too
    onEvent: async (f: (e: unknown) => void) => { const all = listeners; all.push(f); emit = (e) => all.forEach((l) => l(e)); return () => {}; },
    openDm: async () => {}, draft: async () => "", setDraft: async () => {}, draftAnswers: async () => ({ replies: [], picks: {} }),
    // opening a chat reads it, as the core does
    markRead: async (peer: string) => { if (!unread[peer]) return; unread[peer] = 0; chats[peer] = chats[peer]!.map((m) => ({ ...m, seen: true })); emit?.({ type: "chat", peer }); },
    setupStatus: async () => null,
    sendRoute: async () => ({ pinned: null, automatic: HUB, next: HUB, hubs: [] }),
    loadOlder: async () => ({ added: 0, more: [], unreachable: [] }),
  });
  localStorage.clear(); sessionStorage.clear();
  createRoot(document.getElementById("root")!).render(<App />);
  await sleep(300);
  const row = (name: string) => [...document.querySelectorAll<HTMLElement>(".crow")].find((e) => e.querySelector(".crow-name")?.textContent === name);
  const back = () => (document.querySelector('.appbar [aria-label="Back"]') as HTMLElement | null)?.click();
  const tl = () => document.querySelector<HTMLElement>(".timeline");
  const open = async (name: string, id: string) => {
    if (platform === "android") for (let i = 0; i < 3 && !row(name); i++) { back(); await until(() => !!row(name), 1500); }
    row(name)?.click();
    await until(() => !!document.querySelector(`.msg[data-id="${id}"]`), 3000);
    for (let i = 0; i < 4; i++) await frame();
    await sleep(700); // a jump's smooth scroll ends
  };
  // where a message's row sits in the timeline's visible box
  const place = (id: string) => {
    const el = document.getElementById("m-" + id), t = tl();
    if (!el || !t) return { shown: false, missing: true };
    const r = el.getBoundingClientRect(), v = t.getBoundingClientRect();
    return { shown: r.top >= v.top - 1 && r.bottom <= v.bottom + 1, top: Math.round(r.top - v.top), bottom: Math.round(r.bottom - v.top), view: Math.round(v.height) };
  };
  // a new incoming message in a chat that isn't open: the chat list shows it unread
  const arrive = async (peer: string, id: string, body: string) => {
    chats[peer]!.push(msg(peer, id, false, body, { seen: false }));
    unread[peer] = (unread[peer] ?? 0) + 1;
    emit?.({ type: "incoming", peer, id, preview: body });
    await until(() => !!row(peer === KIM ? "Kim" : "Max")?.classList.contains("unread"), 3000);
    await sleep(100);
  };
  // read on this or another device (the offscreen window may not count as in use, so it may not read by itself)
  const readAll = async (peer: string, name: string) => {
    unread[peer] = 0; chats[peer] = chats[peer]!.map((m) => ({ ...m, seen: true })); emit?.({ type: "chat", peer });
    await until(() => !row(name)?.classList.contains("unread"), 3000);
  };
  await until(() => !!row("Kim"), 3000);

  const steps: Record<string, () => Promise<unknown>> = {
    // the user's case: Kim (an agent-like chat with a question waiting far up) gets a new message while Lee is open
    "question-chat": async () => {
      await open("Lee", "l1");
      await arrive(KIM, "k-new", "the new message you were told about");
      await open("Kim", "k-new");
      const p = place("k-new"), mark = !!document.querySelector(".newmark");
      check("a chat with a question waiting opens at its new message", p.shown && mark, { place: p, mark, question: place("k-q") });
      return p;
    },
    // control: the same without a question waiting
    "plain-chat": async () => {
      await open("Lee", "l1");
      await arrive(MAX, "x-new", "a new message for a plain chat");
      await open("Max", "x-new");
      const p = place("x-new");
      check("control: a chat with no question waiting opens at its new message", p.shown, p);
      return p;
    },
    // several new messages: the first is in view, and the newest too while they fit
    "several": async () => {
      await open("Lee", "l1");
      await readAll(KIM, "Kim");
      for (const i of [1, 2, 3]) await arrive(KIM, "k-new" + i, `new message ${i}`);
      await open("Kim", "k-new3");
      const first = place("k-new1"), last = place("k-new3");
      check("several new messages: the first and the newest are in view", first.shown && last.shown, { first, last });
      return { first, last };
    },
    // control: once read, a click on a chat with a question waiting still shows the question (Hubchat 1.3.7)
    "question-only": async () => {
      await open("Lee", "l1");
      await readAll(KIM, "Kim");
      await open("Kim", "k-q");
      const flashed = !!document.querySelector("#m-k-q.flash");
      await sleep(500);
      const p = place("k-q");
      check("a read chat with a question waiting opens with the whole question in view, highlighted", p.shown && flashed, { place: p, flashed });
      return p;
    },
    // the same in a long chat: older pages load during the jump (docket hubchat-desktop-jumping-to-a-waiting-question-ca,
    // the card was left ~59 px above the top on desktop)
    "question-long": async () => {
      await open("Lee", "l1");
      await open("Zoe", "z-q");
      const flashed = !!document.querySelector("#m-z-q.flash");
      await sleep(500);
      const p = place("z-q");
      check("a long chat with a question waiting opens with the whole question in view, highlighted", p.shown && flashed, { place: p, flashed });
      return p;
    },
  };
  window.unreadFixture = { checks, platform, step: async (name) => { const f = steps[name]; if (!f) throw Error("no step " + name); return f(); } };
}
run().catch((e) => { window.unreadFixtureError = String(e?.stack || e); });
