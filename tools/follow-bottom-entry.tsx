// Mounted App, synthetic API only: the conversation follows its newest message and never sticks
// (docs/follow-bottom.md; Orgtree docket implement-unified-follow-bottom-feed-scrolling-i; user 2026-12-08 "fixes
// this problem once and for all", "make sure those fixes dont make it too sticky"). No hub, network, media or
// clipboard: the reader's input is sent as the events an engine sends (wheel, touch with its coordinates, mouse,
// keys) followed by the view's own move and scroll event. ?platform=desktop|android. Driven by
// tools/follow-bottom-electron.cjs through tools/proof-follow-bottom.mjs; the fixture's chats and their gates
// come from @client-kinds-neon's parked harness (branch client-kinds-neon/stick-to-bottom-hubchat).
import { createRoot } from "react-dom/client";
import App from "../src/App";
import { api, type Contact, type Message } from "../src/api";
import { mockApi } from "../src/lib/mock";
import { keyboardInsets } from "./keyboard-insets";

type Check = { name: string; ok: boolean; detail?: unknown };
declare global {
  interface Window {
    followFixture?: { checks: Check[]; platform: string; steps: string[]; step: (name: string) => Promise<unknown>; engine: { wheel: number } };
    followFixtureError?: string;
    __copied?: string[];
  }
}
const sleep = (ms: number) => new Promise<void>((r) => setTimeout(r, ms));
const frame = () => new Promise<void>((r) => requestAnimationFrame(() => r()));
const frames = async (n = 4) => { for (let i = 0; i < n; i++) await frame(); };
// how long a chat may take to open or a message to show (a loaded machine at scale 2.625 took over 3 s once)
const WAIT = 10000;
const until = async (f: () => boolean, ms: number) => { const t = performance.now(); while (performance.now() - t < ms) { if (f()) return true; await sleep(20); } return f(); };

const KIM = "kim.19ac02"; // a long chat: the arena of most steps
const SAM = "sam.22ef04"; // two messages, one unread: it fits its view
const QUT = "qut.44ab08"; // read, and its last message is a waiting question
const SHR = "shr.55cd10"; // barely overflows, with older history on the hub
const OLD = "old.66ef12"; // 130 messages: older pages
const LEE = "lee.33bd01"; // two messages: a chat that fits, and the one to switch away to
const PIC = "pic.77aa14"; // 40 messages, the fifth a picture that loads late
const END = "end.88bb16"; // 30 messages: the one step that adds many more looks for a rest past the end here
const ME = "scratch.abcdef", HUB = "wss://hub-a.invalid";

async function png(w: number, h: number, hue: number): Promise<ArrayBuffer> {
  const c = document.createElement("canvas"); c.width = w; c.height = h;
  const g = c.getContext("2d")!; g.fillStyle = `hsl(${hue} 60% 45%)`; g.fillRect(0, 0, w, h); g.fillStyle = "#fd3"; g.fillRect(w / 4, h / 4, w / 2, h / 6);
  return await new Promise<ArrayBuffer>((ok) => c.toBlob((b) => void b!.arrayBuffer().then(ok), "image/png"));
}

async function run() {
  const platform = new URLSearchParams(location.search).get("platform") === "android" ? "android" : "desktop";
  const checks: Check[] = [];
  const check = (name: string, ok: unknown, detail?: unknown) => { checks.push({ name, ok: !!ok, ...(ok ? {} : { detail }) }); };
  const tall = await png(800, 1100, 210);
  const contact = (address: string, username: string) => ({ address, kind: "person", org_name: "", username, blurb: "", online: true, busy: false, last_seen: null, hubs: [HUB], picture: null } as unknown as Contact);
  let clock = 0, seq = 0;
  const mk = (peer: string, id: string, outgoing: boolean, body: string, extra: Partial<Message> = {}): Message => ({
    id, peer, outgoing, hub: HUB, body, kind: null, reply_to: null, created_at: new Date(1700000000000 + (clock++) * 60000).toISOString(), sent_at: null, received_at: null,
    state: outgoing ? "sent" : "received", fetched_at: null, delivered_at: null, read_at: null, error: null, seen: true, attachments: [], ...extra,
  } as unknown as Message);
  const att = (id: string) => [{ local_id: "att-" + id, hub_id: "h-" + id, name: "photo.png", bytes: tall.byteLength, source: null, local_path: null, state: "remote", error: null }];
  const line = "a line of chat text that wraps on a narrow window. ";
  const kim: Message[] = Array.from({ length: 34 }, (_, i) => mk(KIM, "k" + i, i % 3 === 0, `Kim ${i}: ` + line.repeat(1 + (i % 3))));
  kim.push(mk(KIM, "k-quote", false, "Answering the one before last.", { reply_to: "k33" } as Partial<Message>)); // its quote is of a message in the last screen
  kim.push(mk(KIM, "k-far", false, "And answering an old one.", { reply_to: "k3" } as Partial<Message>));
  const sam: Message[] = [mk(SAM, "s0", false, "Old greeting"), mk(SAM, "s1", false, "One unread message in a short chat", { seen: false })];
  const qut: Message[] = Array.from({ length: 24 }, (_, i) => mk(QUT, "q" + i, i % 2 === 0, `Qut ${i}: ` + line.repeat(2)));
  qut.push(mk(QUT, "q-ask", false, "Ship it now?", { kind: "question", question: { options: ["Yes", "Hold"], multiple: false } } as Partial<Message>));
  const shr: Message[] = Array.from({ length: platform === "desktop" ? 13 : 12 }, (_, i) => mk(SHR, "h" + i, i % 2 === 0, `Short chat message ${i} with enough height to barely overflow`));
  const old: Message[] = Array.from({ length: 130 }, (_, i) => mk(OLD, "o" + i, i % 4 === 0, `Old ${i}: ` + line.repeat(1 + (i % 2))));
  const lee: Message[] = [mk(LEE, "l0", false, "hi"), mk(LEE, "l1", true, "hello")];
  const pic: Message[] = Array.from({ length: 40 }, (_, i) => mk(PIC, "p" + i, i % 3 === 0, `Pic ${i}: ` + line.repeat(1 + (i % 3))));
  pic[4] = mk(PIC, "p4", false, "", { attachments: att("p4") } as Partial<Message>); // a picture far up, loading late
  const end: Message[] = Array.from({ length: 30 }, (_, i) => mk(END, "e" + i, i % 3 === 0, `End ${i}: ` + line.repeat(1 + (i % 2))));
  const chats: Record<string, Message[]> = { [KIM]: kim, [SAM]: sam, [QUT]: qut, [SHR]: shr, [OLD]: old, [LEE]: lee, [PIC]: pic, [END]: end };
  const unread: Record<string, number> = { [SAM]: 1 };
  let asking = true, emit: ((e: unknown) => void) | null = null;
  const listeners: ((e: unknown) => void)[] = [];
  // gates: a picture's bytes and SHR's older page come when the step lets them
  const gates = new Map<string, { wait: Promise<void>; open: () => void }>();
  const gate = (id: string) => { let open!: () => void; const wait = new Promise<void>((r) => { open = r; }); gates.set(id, { wait, open }); return open; };
  gate("att-p4");
  let olderAsked = false, olderOpen: (() => void) | null = null, olderLeft = true;
  Object.assign(api, mockApi, {
    state: async () => ({ ...await mockApi.state(), me: { id: "scratch", address: ME, name: "Scratch", about: "" }, hubs: [{ url: HUB, name: "Hub A", state: "connected", error: null, retry_at_ms: null, max_attachment_bytes: 1 << 30, features: ["v2", "typing"] }], platform, recovery_saved: true, file_background_hint: null }),
    directory: async () => [contact(KIM, "Kim"), contact(SAM, "Sam"), contact(QUT, "Qut"), contact(SHR, "Shr"), contact(OLD, "Old"), contact(LEE, "Lee"), contact(PIC, "Pic"), contact(END, "End")],
    chats: async () => [KIM, SAM, QUT, SHR, OLD, LEE, PIC, END].map((peer) => ({ peer, last: chats[peer]![chats[peer]!.length - 1], unread: unread[peer] ?? 0, needs_answer: peer === QUT && asking ? 1 : 0, first_question: peer === QUT && asking ? "q-ask" : null })),
    chat: async (peer: string, o: { limit?: number; before?: Message | null; from?: Message | null } = {}) => {
      let l = chats[peer] ?? [];
      const at = (m?: Message | null) => (m ? l.findIndex((x) => x.id === m.id) : -1);
      if (o.before) l = l.slice(0, Math.max(0, at(o.before))); else if (o.from) l = l.slice(Math.max(0, at(o.from)));
      if (o.limit) l = l.slice(-o.limit);
      return l.map((m) => ({ ...m }));
    },
    message: async (id: string) => Object.values(chats).flat().find((m) => m.id === id) ?? null,
    attachmentPreview: async (_message: string, local: string) => { const g = gates.get(local); if (g) await g.wait; return tall.slice(0); },
    picture: async () => null, transfers: async () => ({ rows: [], next: null }),
    // every listener: the store's, and since B2 (48b8d31) each message's feed chips (FeedMention) listen too
    onEvent: async (f: (e: unknown) => void) => { const all = listeners; all.push(f); emit = (e) => all.forEach((l) => l(e)); return () => {}; },
    openDm: async () => {}, draft: async () => "", setDraft: async () => {}, draftAnswers: async () => ({ replies: [], picks: {} }), setupStatus: async () => null, composing: async () => {},
    markRead: async (peer: string) => { if (!unread[peer]) return; unread[peer] = 0; chats[peer] = chats[peer]!.map((m) => ({ ...m, seen: true })); emit?.({ type: "chat", peer }); },
    filePreview: async () => { await gates.get("draft-preview")?.wait; return tall.slice(0); },
    sendRoute: async () => ({ pinned: null, automatic: HUB, next: HUB, hubs: [] }),
    send: async (m: { id: string; peer: string; body: string }) => { chats[m.peer]!.push(mk(m.peer, m.id, true, m.body)); if (m.peer === QUT) asking = false; emit?.({ type: "chat", peer: m.peer }); },
    loadOlder: async (peer: string) => { if (peer === SHR && olderLeft) { olderAsked = true; await new Promise<void>((r) => { olderOpen = r; }); olderLeft = false; } return { added: 0, more: [], unreachable: [] }; },
  });
  localStorage.clear(); sessionStorage.clear();
  createRoot(document.getElementById("root")!).render(<App />);
  await sleep(300);

  const row = (name: string) => [...document.querySelectorAll<HTMLElement>(".crow")].find((e) => e.querySelector(".crow-name")?.textContent === name);
  const back = () => (document.querySelector('.appbar [aria-label="Back"]') as HTMLElement | null)?.click();
  const tl = () => document.querySelector<HTMLElement>(".timeline")!;
  const max = () => tl().scrollHeight - tl().clientHeight;
  const gap = () => max() - tl().scrollTop;
  const r2 = (n: number) => Math.round(n * 100) / 100;
  // Opening a chat from another one. On Android the way goes back to the list first. The corner arrow shows the list
  // at once and steps the history back a moment later (Android.tsx `back`); a row clicked before that step has landed
  // opens its chat, and the late step closes it again or cancels the opening (seen in about one run in ten, never
  // by hand). The step has landed when its popstate comes: history.state alone says nothing, the app writes it
  // itself a frame after the click.
  const stepBack = async () => {
    const depth = (history.state as { hc?: number } | null)?.hc ?? 1;
    const landed = depth > 1 && history.length > 1
      ? new Promise<void>((done) => { const on = () => { window.removeEventListener("popstate", on); done(); }; window.addEventListener("popstate", on); setTimeout(on, 5000); })
      : Promise.resolve();
    back();
    await landed; await frames(2);
  };
  const open = async (name: string, waitId: string) => {
    if (platform === "android") for (let i = 0; i < 3 && !row(name); i++) { await stepBack(); await until(() => !!row(name), 4000); }
    if (!row(name)) throw Error("no chat row " + name);
    row(name)!.click();
    if (!await until(() => !!document.getElementById("m-" + waitId) && !!document.querySelector(".timeline"), WAIT)) throw Error("the chat " + name + " did not open: " + JSON.stringify({ timeline: !!document.querySelector(".timeline"), messages: document.querySelectorAll(".timeline [id^='m-']").length, rows: document.querySelectorAll(".crow").length, history: history.state }));
    await frames(5); await sleep(60);
  };
  const arrive = async (peer: string, body: string, extra: Partial<Message> = {}) => {
    const id = "inc-" + (++seq);
    chats[peer]!.push(mk(peer, id, false, body, extra));
    emit?.({ type: "incoming", peer, id, preview: body });
    await until(() => !!document.getElementById("m-" + id), WAIT);
    await frames(6); await sleep(50);
    return id;
  };
  const inView = (id: string) => { const m = document.getElementById("m-" + id); if (!m) return false; const r = m.getBoundingClientRect(), v = tl().getBoundingClientRect(); return r.top >= v.top - 2 && r.bottom <= v.bottom + 2; };
  const offOf = (id: string) => { const m = document.getElementById("m-" + id); return m ? m.getBoundingClientRect().top - tl().getBoundingClientRect().top : NaN; };
  const jumpShown = () => { const b = document.querySelector<HTMLElement>(".tl-wrap .jump"); return !!b && !b.classList.contains("hide"); };
  const jumpCount = () => document.querySelector<HTMLElement>(".tl-wrap .jump .badge")?.textContent ?? "";
  // the chat, opened again from another one: at its end, every earlier gesture over
  const fresh = async (name: string, lastId: string, away: [string, string] = ["Lee", "l1"]) => { await sleep(1400); await open(away[0], away[1]); await open(name, lastId); await frames(4); return tl(); };
  const kimLast = () => kim[kim.length - 1]!.id;

  // ---- the reader's input, as an engine reports it (no OS input)
  const touch = (type: string, y: number) => {
    const ev = new Event(type, { bubbles: true, cancelable: true }) as Event & { touches?: unknown[]; changedTouches?: unknown[] };
    const pt = { identifier: 1, clientX: 200, clientY: y };
    ev.touches = type === "touchend" || type === "touchcancel" ? [] : [pt]; ev.changedTouches = [pt];
    tl().dispatchEvent(ev);
  };
  const wheel = (dy: number, on: Element = tl()) => on.dispatchEvent(new WheelEvent("wheel", { bubbles: true, cancelable: true, deltaY: dy }));
  /** the view's own move and its scroll event */
  const moved = async (to: number) => { const el = tl(); el.scrollTop = to; el.dispatchEvent(new Event("scroll")); await frame(); };
  /** the platform's own way to scroll there: a finger on the phone, the wheel on the desktop */
  const go = async (to: number) => {
    const dir = to < tl().scrollTop ? -1 : 1;
    if (platform === "android") { touch("touchstart", 400); touch("touchmove", 400 - dir * 12); await moved(to); touch("touchend", 400 - dir * 12); }
    else { wheel(dir * 100); await moved(to); }
    await frames(3);
  };
  const draft = async (text: string) => {
    const ta = document.querySelector<HTMLTextAreaElement>(".composer textarea")!;
    Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, "value")!.set!.call(ta, text);
    ta.dispatchEvent(new Event("input", { bubbles: true })); await frames(3);
  };
  const type = async (text: string) => {
    await draft(text);
    document.querySelector<HTMLButtonElement>(".sendbtn")!.click(); await frames(6); await sleep(120);
  };
  await until(() => !!row("Kim"), WAIT);

  /** until a position has stood still for a dozen frames (an engine's own smooth scroll has ended) */
  const settled = async (el: HTMLElement) => { let last = el.scrollTop; for (let i = 0, still = 0; i < 180 && still < 12; i++) { await frame(); const now = el.scrollTop; if (now === last) still++; else { still = 0; last = now; } } };
  // What this engine does on its own with a script-made wheel event. Chromium ignores it. WebKit scrolls the
  // element by it, smoothly over a dozen frames (measured in WebKitGTK 2.50.4: 100 px of wheel moves a plain
  // scroller 100 px at page zoom 1, 80 px at 1.25; not one with pointer-events: none). Measured here on a plain
  // scroller that has no follow module, so a step can tell the engine's own move from the feed's.
  const engine = { wheel: 0 };
  {
    const box = document.createElement("div"), inner = document.createElement("div");
    box.style.cssText = "position:fixed;left:0;top:0;width:120px;height:100px;overflow-y:auto;opacity:0";
    inner.style.height = "3000px"; box.appendChild(inner); document.body.appendChild(box);
    box.scrollTop = 1500; await frames(2);
    const at = box.scrollTop;
    box.dispatchEvent(new WheelEvent("wheel", { bubbles: true, cancelable: true, deltaY: -100 }));
    await settled(box);
    engine.wheel = r2(box.scrollTop - at);
    box.remove();
  }

  const steps: Record<string, () => Promise<unknown>> = {
    // ---------------------------------------------------------------------------------- follow must hold
    "composer-resize": async () => {
      // Use a text-only history with a fixed last row, separate from Kim's image and rounding tests.
      const el = await fresh("Old", "o129");
      const ta = document.querySelector<HTMLTextAreaElement>(".composer textarea")!;
      ta.focus({ preventScroll: true });
      const start = el.clientHeight;
      const results: Record<string, unknown> = {};
      const pinned = async (name: string, resized: boolean) => {
        const fits = Math.abs(el.getBoundingClientRect().bottom - el.parentElement!.getBoundingClientRect().bottom) <= 1;
        const state = { height: el.clientHeight, gap: r2(gap()), mode: el.dataset.follow, newest: inView("o129"), fits };
        results[name] = state;
        const ok = resized && state.mode === "following" && Math.abs(state.gap) <= 2 && state.newest && state.fits;
        check("composer follows through " + name, ok, state);
        // A failure in one edit must not cause every later case to fail too.
        if (!ok) { document.querySelector<HTMLButtonElement>(".tl-wrap .jump")!.click(); await frames(3); }
      };
      const attach = async () => {
        const release = gate("draft-preview");
        const ev = new Event("paste", { bubbles: true, cancelable: true });
        Object.defineProperty(ev, "clipboardData", { value: { types: ["Files"], files: [new File([tall], "draft.png", { type: "image/png" })] } });
        ta.dispatchEvent(ev);
        if (!await until(() => !!document.querySelector(".attrow .attthumb .ph"), WAIT)) throw Error("no pending draft thumbnail");
        await frames(3);
        return async () => {
          release();
          if (!await until(() => !!document.querySelector<HTMLImageElement>(".attrow .attthumb img")?.naturalWidth, WAIT)) throw Error("draft thumbnail did not load");
          await frames(3);
        };
      };
      const remove = async () => { document.querySelector<HTMLButtonElement>('.attrow .attthumb button[title="Remove"]')!.click(); await frames(3); };
      await pinned("opening a long chat", max() > 500);
      await draft("one\ntwo");
      const two = el.clientHeight;
      await pinned("a second line", two < start);
      await draft("one\ntwo!");
      await pinned("an edit at the same multiline height", el.clientHeight === two);
      const preview = await attach();
      const strip = el.clientHeight;
      await pinned("adding an attachment", strip < two);
      await draft("one\ntwo!\nthree");
      await pinned("another line while the preview loads", el.clientHeight < strip);
      await preview();
      await pinned("a late thumbnail", el.clientHeight < strip);
      await draft("another line\n".repeat(18));
      await pinned("a draft past the height limit", ta.scrollHeight > ta.clientHeight);
      const capped = el.clientHeight;
      await remove();
      await pinned("removing the attachment", el.clientHeight > capped);
      await draft("");
      await pinned("clearing the draft", el.clientHeight === start);
      await go(max() - 260); await settled(el);
      const top = el.scrollTop;
      const stay = (name: string) => check("composer keeps the reading position " + name, el.dataset.follow === "reading" && Math.abs(el.scrollTop - top) <= 1, { top, now: el.scrollTop, mode: el.dataset.follow });
      await draft("one\ntwo\nthree"); await draft("one\ntwo\nthree\nfour");
      stay("while typing");
      const late = await attach();
      stay("with an attachment");
      await late(); await remove(); await draft("");
      stay("after the preview and clearing");
      return results;
    },
    "return-short": async () => {
      const out: Record<string, unknown> = {};
      // 1.5: a device pixel or two at every scale (the old rule followed again only under 1 px)
      for (const [name, short] of [["a move down that stops a pixel or two short of the end (a rounding gap) follows the next message", 1.5], ["a move down that stops 12 px short, inside the blank bottom padding, follows the next message", 12]] as const) {
        await fresh("Kim", kimLast());
        await go(Math.max(0, max() - 300)); await sleep(1300);
        await go(max() - short);
        const before = r2(gap());
        const id = await arrive(KIM, "After stopping short: " + line.repeat(6));
        out[short + "px"] = { before, after: r2(gap()), shown: inView(id) };
        check(name, gap() <= 2 && inView(id) && before >= 1 && Math.abs(before - short) <= 1.5, out[short + "px"]);
      }
      return out;
    },
    "open-unread-short": async () => {
      await open("Lee", "l1"); await open("Sam", "s1");
      const fits = max();
      let last = "s1";
      for (let i = 0; i < 18; i++) last = await arrive(SAM, `Sam ${i}: ` + line.repeat(4));
      check("a chat that fits its view, opened with an unread message, follows once messages overflow it", fits <= 2 && gap() <= 2 && inView(last), { fits, gap: r2(gap()), shown: inView(last) });
      return { fits, gap: r2(gap()) };
    },
    "open-on-question": async () => {
      await open("Lee", "l1"); await open("Qut", "q-ask"); await sleep(700);
      const at = r2(gap());
      const id = await arrive(QUT, "More on that question: " + line.repeat(5));
      check("a chat opened on its waiting question, which is its last message, follows the next message", gap() <= 2 && inView(id), { gapAtOpen: at, gap: r2(gap()), shown: inView(id) });
      return { at, gap: r2(gap()) };
    },
    "send-after-jump": async () => {
      await fresh("Kim", kimLast());
      // the reader asks for a quote's original, far up, then answers
      document.querySelector<HTMLElement>("#m-k-far .quote")!.click();
      await sleep(900);
      const jumped = { top: r2(tl().scrollTop), gap: r2(gap()), shown: inView("k3") };
      await type("Answering after the jump");
      const id = await arrive(KIM, "A reply to that: " + line.repeat(6));
      check("sending after a jump to a quoted message goes to the newest and follows the reply", jumped.shown && jumped.gap > 300 && gap() <= 2 && inView(id), { jumped, gap: r2(gap()), shown: inView(id) });
      return jumped;
    },
    "placeholder": async () => {
      await fresh("Kim", kimLast());
      const id = "inc-" + (++seq), open = gate("att-" + id);
      chats[KIM]!.push(mk(KIM, id, false, "", { attachments: att(id) } as Partial<Message>));
      emit?.({ type: "incoming", peer: KIM, id, preview: "photo" });
      await until(() => !!document.querySelector(`#m-${id} .att-img`), WAIT); await frames(3);
      const box = document.querySelector<HTMLElement>(`#m-${id} .att-img`)!;
      const waiting = Math.round(box.getBoundingClientRect().height);
      let least = waiting;
      const mo = new MutationObserver(() => { const img = box.querySelector("img"); if (img && (!img.complete || img.naturalWidth === 0)) least = Math.min(least, Math.round(box.getBoundingClientRect().height)); });
      mo.observe(box, { childList: true, attributes: true, subtree: true });
      open();
      await until(() => { const img = box.querySelector("img"); return !!img && img.complete && img.naturalWidth > 0 && !box.classList.contains("wait"); }, 5000);
      mo.disconnect(); await frames(5);
      const shown = Math.round(box.getBoundingClientRect().height);
      check("a picture's placeholder keeps its height until the picture has loaded, and the chat stays at its end", waiting >= 140 && least >= 140 && shown >= 200 && gap() <= 2, { waiting, least, shown, gap: r2(gap()) });
      return { waiting, least, shown };
    },
    // MainActivity pads the WebView when the keyboard opens. Shrink the real phone layout by that amount
    // here so its flex children and ResizeObserver run, without depending on the host's software keyboard.
    "android-keyboard": async () => {
      const el = await fresh("Kim", kimLast());
      const screen = el.closest<HTMLElement>(".screen")!;
      for (const result of await keyboardInsets(el)) {
        check("keyboard open and close keep the last message visible: " + result.order, result.ok, result);
      }
      const before = el.clientHeight, bottom = screen.style.bottom;
      const keyboard = async (open: boolean) => { screen.style.bottom = open ? "200px" : bottom; await frames(4); };
      try {
        await go(max() - 120);
        await go(max() - 10);
        const returned = r2(gap());
        await keyboard(true);
        const opened = r2(gap()), less = before - el.clientHeight;
        await keyboard(false);
        const closed = r2(gap());
        check("a new swipe back into the padding, then keyboard open and close, keeps the newest message",
          Math.abs(returned - 10) <= 2 && Math.abs(less - 200) <= 2 && opened <= 2 && closed <= 2 && el.dataset.follow === "following",
          { returned, less, opened, closed, mode: el.dataset.follow });
        touch("touchstart", 300); touch("touchmove", 280);
        await keyboard(true);
        const held = r2(gap());
        touch("touchend", 280); await frames(4);
        const lifted = r2(gap());
        check("keyboard opening under a push at the end waits for lift and then catches up", held >= 198 && lifted <= 2, { held, lifted });
        return { returned, less, opened, closed, held, lifted };
      } finally { await keyboard(false); }
    },
    "typing-ends-under-a-tap": async () => {
      await fresh("Kim", kimLast());
      emit?.({ type: "typing", peer: KIM });
      await until(() => !!document.querySelector(".typing-row"), WAIT); await frames(4);
      const withRow = r2(gap());
      // a tap on a message while they type: the finger drifts 3 px and scrolls nothing
      if (platform === "android") { touch("touchstart", 300); touch("touchmove", 303); }
      else tl().dispatchEvent(new MouseEvent("mousedown", { bubbles: true, button: 0 }));
      const id = "inc-" + (++seq);
      chats[KIM]!.push(mk(KIM, id, false, "What they were typing: " + line.repeat(12)));
      emit?.({ type: "incoming", peer: KIM, id, preview: "reply" }); // the typing row goes first, then the message comes
      await frames(2);
      if (platform === "android") touch("touchend", 303); else document.dispatchEvent(new MouseEvent("mouseup", { bubbles: true, button: 0 }));
      await until(() => !!document.getElementById("m-" + id), WAIT); await sleep(500); await frames(4);
      check("the typing row ending under a tap, then a tall message: the chat is at the message", withRow <= 2 && gap() <= 2 && inView(id), { withRow, gap: r2(gap()), shown: inView(id) });
      return { withRow, gap: r2(gap()) };
    },
    // A finger resting on the typing row when the row goes: the engine sends the finger's end to the row, which is
    // no longer in the page, so it never reaches the timeline by itself.
    "touch-on-a-row-that-goes": async () => {
      await fresh("Kim", kimLast());
      emit?.({ type: "typing", peer: KIM });
      await until(() => !!document.querySelector(".typing-row"), WAIT); await frames(4);
      const row = document.querySelector<HTMLElement>(".typing-row")!;
      const on = (type: string) => { const ev = new Event(type, { bubbles: true, cancelable: true }) as Event & { touches?: unknown[]; changedTouches?: unknown[]; targetTouches?: unknown[] }; const pt = { identifier: 3, clientX: 60, clientY: 700 }; ev.touches = type === "touchstart" ? [pt] : []; ev.targetTouches = ev.touches; ev.changedTouches = [pt]; row.dispatchEvent(ev); };
      on("touchstart");
      const id = "inc-" + (++seq);
      chats[KIM]!.push(mk(KIM, id, false, "What they were typing: " + line.repeat(6)));
      emit?.({ type: "incoming", peer: KIM, id, preview: "reply" });
      await until(() => !!document.getElementById("m-" + id), WAIT); await frames(3);
      const gone = !row.isConnected, held = r2(gap());
      on("touchend");
      await sleep(500); await frames(4);
      const next = await arrive(KIM, "And one more: " + line.repeat(3));
      check("a finger resting on the typing row when it goes away: its lift is still seen, and the chat follows", gone && gap() <= 2 && inView(next), { gone, held, gap: r2(gap()), shown: inView(next) });
      return { gone, held, gap: r2(gap()) };
    },
    "older-while-following": async () => {
      await open("Lee", "l1"); olderAsked = false; olderLeft = true; olderOpen = null;
      await open("Shr", shr[shr.length - 1]!.id);
      const top = tl().scrollTop, max0 = max();
      const direct = tl().querySelectorAll(".tl-inner > [id^='m-']").length;
      tl().dispatchEvent(new Event("scroll"));
      await until(() => olderAsked, WAIT);
      const id = await arrive(SHR, "While the older page is on its way: " + line.repeat(6));
      const during = r2(gap()), shown = inView(id), max1 = max();
      olderOpen?.(); await frames(6);
      check("a short chat: an older page on its way does not pull the view off the newest message", olderAsked && top < 400 && max0 > 20 && during <= 2 && gap() <= 2 && shown, { olderAsked, top, max0, max1, direct, during, after: r2(gap()), shown });
      return { during, top, max0, max1, direct };
    },
    "fits-up": async () => {
      await open("Kim", kimLast()); await open("Lee", "l1");
      const fits = max();
      wheel(-100); if (platform === "desktop") tl().dispatchEvent(new KeyboardEvent("keydown", { key: "ArrowUp", bubbles: true }));
      if (platform === "android") { touch("touchstart", 300); touch("touchmove", 340); touch("touchend", 340); }
      let last = "l1";
      for (let i = 0; i < 16; i++) last = await arrive(LEE, `Lee ${i}: ` + line.repeat(4));
      await sleep(1500); await frames(4);
      check("a wheel, a key and a drag toward older messages on a chat that fits release nothing: it follows once it overflows", fits <= 2 && gap() <= 2 && inView(last) && !jumpShown(), { fits, gap: r2(gap()), shown: inView(last), jump: jumpShown() });
      return { fits, gap: r2(gap()) };
    },
    // ---------------------------------------------------------------------------------------- never sticky
    "wheel-notch": async () => {
      const el = await fresh("Kim", kimLast());
      await arrive(KIM, "An arrival first.");
      const at = el.scrollTop;
      // received. The view has moved only as far as this engine moves it for a script-made wheel event
      // (`engine.wheel`: nothing in Chromium, the wheel's own distance in WebKit); the page moves it below.
      wheel(-100);
      const a = await arrive(KIM, "Arrives between the wheel and its scroll: " + line.repeat(4));
      await settled(el);
      const held = r2(el.scrollTop - at), followed = inView(a);
      await moved(at - 100);
      await arrive(KIM, "Another: " + line.repeat(3)); await arrive(KIM, "And another.");
      await sleep(1600);
      const b = await arrive(KIM, "After every window has lapsed: " + line.repeat(5));
      // the arrival between the wheel and its scroll moved nothing: the view is where the engine's own handling of
      // the event left it, to the pixel, and never nearer the newest message
      check("one wheel notch up stays up through arrivals, from the moment the wheel is received", Math.abs(held - engine.wheel) <= 1 && held <= 1 && !followed && Math.abs(el.scrollTop - (at - 100)) <= 1 && !inView(b), { held, engineWheel: engine.wheel, followed, moved: r2(el.scrollTop - at), a: inView(a), b: inView(b) });
      return { held, engineWheel: engine.wheel };
    },
    "tiny-touch": async () => {
      const out: Record<string, unknown> = {};
      let ok = true;
      for (const px of [1, 3]) {
        const el = await fresh("Kim", kimLast());
        // `rest`: how far past the end its whole-number sizes give the view rests here (0 at scale 1; up to 1 px
        // at a fractional scale or zoom, where the engine rounds the position and the two sizes each on its own)
        const at = el.scrollTop, rest = r2(at - max());
        touch("touchstart", 400); touch("touchmove", 404); await moved(at - px);
        const by = r2(el.scrollTop - at), mode = el.dataset.follow ?? null; // what the engine made of the move
        await arrive(KIM, "While the finger is down: " + line.repeat(4));
        touch("touchend", 404);
        await arrive(KIM, "Right after it lifts."); await sleep(1600);
        await arrive(KIM, "After every window has lapsed: " + line.repeat(5));
        const end = r2(el.scrollTop - at);
        out[px + "px"] = end; out[px + "px detail"] = { rest, by, mode };
        // the engine moved the view up (by about `px`: a fractional scale rounds it), and it is still exactly there
        if (!(by < 0 && Math.abs(by + px) <= 0.6 && Math.abs(end - by) <= 0.6)) ok = false;
      }
      check("a touch that moves the view 1 px or 3 px up stays there through arrivals", ok, out);
      return out;
    },
    // At a fractional scale or zoom the engine rounds the position and the two sizes each on its own, so the view
    // can rest up to 1 px PAST the end its whole-number sizes give (scrollTop > scrollHeight - clientHeight). The
    // smallest move up from such a rest ends at or above that whole-number end, and it is a move like any other.
    // (WebKitGTK 2.50 at page zoom 1.25 rests exactly 1 px past for some content heights: a 1 px move went unseen.)
    // Every arrival changes the content's height and with it how the end rounds: the step looks for such a height,
    // in a chat of its own (the others keep their length).
    "past-the-end": async () => {
      const el = await fresh("End", "e29");
      let rest = r2(el.scrollTop - max()), tries = 0;
      for (; tries < 16 && rest < 0.3; tries++) { await arrive(END, "Line " + tries + (tries % 3 === 1 ? ": " + line : tries % 3 === 2 ? ": " + line.repeat(3) : ".")); rest = r2(el.scrollTop - max()); }
      const name = "a finger's smallest move up from a rest past the whole-number end (a fractional scale or zoom) stays there through arrivals";
      if (rest < 0.3) { check(name, true); return { found: false, rest, tries }; } // this scale never rests past its end: nothing to show
      const at = el.scrollTop;
      touch("touchstart", 400); touch("touchmove", 404);
      // down to the whole-number end itself, or the nearest position above it that the engine has
      let by = 0;
      for (const want of [rest, 1, 2, 3]) { if (by < 0) break; await moved(at - want); by = r2(el.scrollTop - at); }
      const mode = el.dataset.follow ?? null;
      await arrive(END, "While the finger is down: " + line.repeat(4));
      touch("touchend", 404);
      await arrive(END, "Right after it lifts."); await sleep(1600);
      const last = await arrive(END, "After every window has lapsed: " + line.repeat(5));
      const stayed = r2(el.scrollTop - at);
      check(name, by < 0 && by >= -3 && Math.abs(stayed - by) <= 0.6 && !inView(last), { rest, tries, by, mode, end: stayed, shown: inView(last) });
      return { found: true, rest, tries, by, end: stayed };
    },
    "slow-drag": async () => {
      const el = await fresh("Kim", kimLast());
      const at = el.scrollTop;
      touch("touchstart", 400);
      for (let i = 1; i <= 30; i++) { touch("touchmove", 400 + i); await moved(at - i); if (i % 10 === 0) await arrive(KIM, "During the slow drag " + i); }
      touch("touchend", 430); await sleep(1600);
      await arrive(KIM, "After the drag: " + line.repeat(4));
      check("a slow drag up, 1 px per event with arrivals between, moves the chat up and keeps it there", Math.abs(el.scrollTop - (at - 30)) <= 1, { moved: r2(el.scrollTop - at) });
      return r2(el.scrollTop - at);
    },
    "wobble": async () => {
      const el = await fresh("Kim", kimLast());
      const at = el.scrollTop;
      touch("touchstart", 400); touch("touchmove", 406); await moved(at - 5); touch("touchmove", 405); await moved(at - 4); touch("touchend", 405);
      await arrive(KIM, "After the wobble: " + line.repeat(4)); await sleep(1600); await arrive(KIM, "And later.");
      check("up 5 px, then a wobble down 1 px in the same touch: still reading", Math.abs(el.scrollTop - (at - 4)) <= 1, { moved: r2(el.scrollTop - at) });
      return r2(el.scrollTop - at);
    },
    "scrollbar": async () => {
      const el = await fresh("Kim", kimLast());
      const at = el.scrollTop;
      el.dispatchEvent(new MouseEvent("mousedown", { bubbles: true, button: 0 })); // a press on the scrollbar's thumb
      await moved(at - 20);
      await sleep(2200); // a slow drag
      await arrive(KIM, "During the thumb drag: " + line.repeat(4));
      document.dispatchEvent(new MouseEvent("mouseup", { bubbles: true, button: 0 }));
      await sleep(1600); await arrive(KIM, "After the thumb drag.");
      check("the scrollbar thumb dragged 20 px up, slowly, stays there through arrivals", Math.abs(el.scrollTop - (at - 20)) <= 1, { moved: r2(el.scrollTop - at) });
      return r2(el.scrollTop - at);
    },
    "lost-release": async () => {
      const el = await fresh("Kim", kimLast());
      el.dispatchEvent(new MouseEvent("mousedown", { bubbles: true, button: 0 })); // a press on the scrollbar, say
      await arrive(KIM, "While the button is down: " + line.repeat(4));
      const during = r2(gap());
      // its release is never reported; the mouse then moves with no button down
      document.dispatchEvent(new PointerEvent("pointermove", { bubbles: true, pointerType: "mouse", buttons: 0 }));
      await frames(4);
      const id = await arrive(KIM, "After the mouse moved with no button down: " + line.repeat(4));
      check("a mouse press whose release is never reported: the next mouse move shows no button down, and the chat goes on following", gap() <= 2 && inView(id), { during, gap: r2(gap()), shown: inView(id) });
      return { during, gap: r2(gap()) };
    },
    "no-input-up": async () => {
      const el = await fresh("Kim", kimLast());
      const at = el.scrollTop;
      await moved(at - 30); // find in page, autoscroll, an accessibility tool: no input event comes with it
      await arrive(KIM, "After the move nobody announced: " + line.repeat(5)); await sleep(1600); await arrive(KIM, "And later.");
      check("a move up of 30 px that no input explains stays up (find in page, autoscroll, accessibility)", Math.abs(el.scrollTop - (at - 30)) <= 1, { moved: r2(el.scrollTop - at) });
      return r2(el.scrollTop - at);
    },
    "nudge-while-typing": async () => {
      const el = await fresh("Kim", kimLast());
      emit?.({ type: "typing", peer: KIM });
      await until(() => !!document.querySelector(".typing-row"), WAIT); await frames(4);
      const at = el.scrollTop;
      await go(at - 20); await sleep(1700);
      emit?.({ type: "typing", peer: KIM }); await frames(2);
      const id = await arrive(KIM, "What they typed: " + line.repeat(6));
      await frames(4);
      check("a nudge up while the typing row shows stays up when the row ends and the message arrives; the jump control shows and counts it", Math.abs(el.scrollTop - (at - 20)) <= 29 && !inView(id) && gap() > 20 && jumpShown() && jumpCount() === "1", { moved: r2(el.scrollTop - at), gap: r2(gap()), shown: inView(id), jump: jumpShown(), count: jumpCount() });
      return { moved: r2(el.scrollTop - at), jump: jumpShown(), count: jumpCount() };
    },
    "jump-in-the-last-screen": async () => {
      const el = await fresh("Kim", kimLast());
      document.querySelector<HTMLElement>("#m-k-quote .quote")!.click(); // its original is in the last screen
      await sleep(900);
      const at = el.scrollTop, off = offOf("k33");
      const id = await arrive(KIM, "Arrives while the quote is being read: " + line.repeat(6)); await arrive(KIM, "And one more.");
      check("a jump to a quoted message in the last screen holds it there: messages arriving below do not move it, and the jump control shows", inView("k33") && Math.abs(offOf("k33") - off) <= 2 && Math.abs(el.scrollTop - at) <= 2 && !inView(id) && jumpShown(), { at: r2(at), now: r2(el.scrollTop), off: r2(off), offNow: r2(offOf("k33")), jump: jumpShown() });
      document.querySelector<HTMLElement>(".tl-wrap .jump")!.click(); await frames(4);
      const after = await arrive(KIM, "After the jump control.");
      check("the jump control goes to the newest message and follows again", gap() <= 2 && inView(after) && !jumpShown(), { gap: r2(gap()), jump: jumpShown() });
      return { at: r2(at) };
    },
    // the keyboard's way through the messages (desktop): Shift+Tab from the message box steps to older messages, Tab
    // to newer ones and past the newest back to the box
    "keyboard-steps": async () => {
      const el = await fresh("Kim", kimLast());
      const tab = (on: Element, shift: boolean) => on.dispatchEvent(new KeyboardEvent("keydown", { key: "Tab", shiftKey: shift, bubbles: true, cancelable: true }));
      const lit = () => !!document.querySelector(".msg.hl");
      const box = document.querySelector<HTMLTextAreaElement>(".composer textarea")!;
      box.focus(); tab(box, true); await frames(2);
      const first = lit(), at = el.scrollTop;
      for (let i = 0; i < 14; i++) { tab(el, true); await frames(2); }
      const up = r2(el.scrollTop - at);
      await arrive(KIM, "While stepping through the messages: " + line.repeat(4));
      const held = r2(el.scrollTop - at);
      for (let i = 0; i < 40 && lit(); i++) { tab(el, false); await frames(2); }
      const back = { gap: r2(gap()), lit: lit() };
      const id = await arrive(KIM, "After stepping back down: " + line.repeat(4));
      check("Shift+Tab up through the messages reads there; Tab back down past the newest message follows again", first && up < -40 && Math.abs(held - up) <= 1 && !back.lit && back.gap <= 32 && gap() <= 2 && inView(id), { first, up, held, back, gap: r2(gap()), shown: inView(id) });
      return { up, held, back, gap: r2(gap()) };
    },
    "picture-above-a-reader": async () => {
      const el = await fresh("Pic", "p39");
      await go(Math.max(0, max() - 500)); await sleep(1500);
      const rowId = [...el.querySelectorAll<HTMLElement>("[id^='m-']")].find((r) => r.getBoundingClientRect().top >= el.getBoundingClientRect().top + 40)!.id.slice(2);
      const off = offOf(rowId), box = document.querySelector<HTMLElement>("#m-p4 .att-img");
      const above = !!box && box.getBoundingClientRect().bottom < el.getBoundingClientRect().top;
      const h0 = box ? Math.round(box.getBoundingClientRect().height) : -1;
      const at = el.scrollTop;
      gates.get("att-p4")!.open();
      await until(() => { const img = document.querySelector<HTMLImageElement>("#m-p4 .att-img img"); return !!img && img.complete && img.naturalWidth > 0 && !!box && !box.classList.contains("wait"); }, 5000);
      await frames(6);
      const h1 = box ? Math.round(box.getBoundingClientRect().height) : -1;
      check("a picture above a reader that loads late does not move the row they read", above && h1 - h0 >= 40 && Math.abs(offOf(rowId) - off) <= 2, { above, h0, h1, off: r2(off), offNow: r2(offOf(rowId)), top: r2(at), topNow: r2(el.scrollTop) });
      return { grew: h1 - h0, drift: r2(offOf(rowId) - off) };
    },
    "older-page-while-reading": async () => {
      const el = await fresh("Old", "o129", ["Kim", kimLast()]);
      const rows0 = el.querySelectorAll("[id^='m-']").length;
      await go(350); // near the top: the next older page is asked for, and lands while the reader is there
      const rowId = [...el.querySelectorAll<HTMLElement>("[id^='m-']")].find((r) => r.getBoundingClientRect().top >= el.getBoundingClientRect().top + 20)!.id.slice(2);
      const off = offOf(rowId);
      await until(() => el.querySelectorAll("[id^='m-']").length > rows0, 4000); await frames(6);
      const rows1 = el.querySelectorAll("[id^='m-']").length;
      check("an older page landing above a reader leaves the row they read where it was", rows1 > rows0 && Math.abs(offOf(rowId) - off) <= 2 && el.scrollTop > 400, { rows0, rows1, off: r2(off), offNow: r2(offOf(rowId)), top: r2(el.scrollTop) });
      return { rows0, rows1, drift: r2(offOf(rowId) - off) };
    },
    // The measurement the zero dead band rests on: the end written 1,000 times with no input and no layout change
    // must never show as a move (an engine re-rounding the position at a fractional scale would look like one).
    "idle-writes": async () => {
      const el = await fresh("Kim", kimLast());
      await sleep(400);
      // The opening position may be a fraction short of the browser's exact stop. Measure
      // that approach separately so only writes from the stop itself measure idle drift.
      const landing = { top: el.scrollTop, max: max(), gap: r2(gap()), mode: el.dataset.follow, newest: inView(kimLast()) };
      el.scrollTop = el.scrollHeight;
      const stop = el.scrollTop;
      const approach = stop - landing.top;
      check("the chat opens following at the end before the idle writes", landing.mode === "following" &&
        landing.newest && Math.abs(landing.gap) <= 2 && approach >= 0 && approach <= 2, { landing, stop, approach });
      const tops = new Set<number>([stop]);
      let changes = 0, events = 0, last = stop;
      const on = () => { events++; };
      el.addEventListener("scroll", on);
      const see = () => { const t = el.scrollTop; tops.add(t); if (t !== last) { changes++; last = t; } };
      for (let i = 0; i < 1000; i++) { el.scrollTop = el.scrollHeight; see(); if (i % 40 === 39) { await frame(); see(); } }
      await frames(4); see();
      el.removeEventListener("scroll", on);
      const idle = { landing, stop, approach, changes, events, tops: [...tops].slice(0, 6), max: max(), mode: el.dataset.follow };
      const id = await arrive(KIM, "After a thousand writes: " + line.repeat(4));
      check("the end written 1,000 times with no input and no layout change: the position never changes, and the chat still follows",
        changes === 0 && idle.mode === "following" && idle.max === landing.max && Math.abs(gap()) <= 2 && inView(id),
        { ...idle, afterArrival: { max: max(), gap: r2(gap()) }, dpr: window.devicePixelRatio });
      return idle;
    },
    // Settings > Developer > Copy scroll log (desktop): numbers and fixed words, none of this fixture's text
    "scroll-log": async () => {
      window.dispatchEvent(new KeyboardEvent("keydown", { key: "F1", bubbles: true }));
      await until(() => !!document.getElementById("settab-developer"), WAIT);
      document.getElementById("settab-developer")?.click(); await frames(4);
      const btn = document.querySelector<HTMLElement>("[data-scroll-log]");
      window.__copied = []; btn?.click(); await sleep(150);
      const text = (window.__copied ?? [])[0] ?? "";
      let rep: { spec?: number; log?: Array<Record<string, unknown>>; dpr?: number; view?: number[] } = {};
      try { rep = JSON.parse(text); } catch { /* not copied */ }
      const words = ["Kim", "kim.", "Sam", "Qut", "scratch", "chat text", "inc-", "k33", "hub-a"];
      const clean = !!text && words.every((w) => !text.includes(w));
      const shaped = Array.isArray(rep.log) && rep.log.length > 20 && rep.log.length <= 200 && rep.log.every((e) => typeof e.t === "number" && typeof e.y === "number" && typeof e.e === "string" && /^[a-z0-9 .-]*$/.test(String(e.n ?? "")));
      check("Settings > Developer > Copy scroll log copies the last scroll steps as numbers and fixed words, with nothing of the chats in it", !!btn && clean && shaped && typeof rep.dpr === "number" && rep.view?.length === 2, { button: !!btn, chars: text.length, clean, shaped, lines: rep.log?.length ?? 0 });
      document.querySelector<HTMLElement>(".modal [aria-label='Close'], .modal .icon-btn[title^='Close']")?.click(); await frames(3);
      return { chars: text.length, lines: rep.log?.length ?? 0 };
    },
  };
  const order = ["return-short", "open-unread-short", "open-on-question", "send-after-jump", "placeholder", "typing-ends-under-a-tap", "touch-on-a-row-that-goes", "older-while-following", "fits-up",
    "wheel-notch", "tiny-touch", "past-the-end", "slow-drag", "wobble", ...(platform === "desktop" ? ["scrollbar", "lost-release"] : []), "no-input-up", "nudge-while-typing", "jump-in-the-last-screen", ...(platform === "desktop" ? ["keyboard-steps"] : []), "picture-above-a-reader", "older-page-while-reading", "idle-writes",
    ...(platform === "desktop" ? ["scroll-log"] : ["android-keyboard"]), "composer-resize"];
  // the driver's own part: it moves the view with the browser's real wheel scrolling between these
  steps["real-prepare"] = async () => { await fresh("Kim", kimLast()); return r2(gap()); };
  steps["real-arrive"] = async () => arrive(KIM, "While the real wheel has the view: " + line.repeat(4));
  const report = (json: string) => {
    const r = JSON.parse(json) as { kind: string; ran: boolean; movedUp?: boolean; stayed?: boolean; returned?: boolean; follows?: boolean; tinyMoved?: boolean; tinyStayed?: boolean; tinyBy?: number; driftScrolled?: boolean; driftFollows?: boolean; tapFollows?: boolean; pushFollows?: boolean };
    const by = r.kind === "touch" ? "a real finger (the browser's own touch scrolling)" : "a real wheel (the browser's own scrolling)";
    if (!r.ran) { check(by + ": ran", false, r); return; }
    check(by + ": a move up moves the view up, and it stays there through arrivals", r.movedUp && r.stayed, r);
    check(by + ": back down to the end, the next message is followed", r.returned && r.follows, r);
    check(by + ": pushing on toward newer messages at the very end leaves the chat following", r.pushFollows, r);
    if (r.kind !== "touch") return;
    check(by + ": the smallest move up the engine reports (a few pixels at most) stays there through arrivals", r.tinyMoved && r.tinyStayed && (r.tinyBy ?? 99) <= 6, r);
    check(by + ": a tap that drifts 5 px and scrolls nothing leaves the chat following", !r.driftScrolled && r.driftFollows, r);
    check(by + ": a clean tap on the chat at its end leaves it following", r.tapFollows, r);
  };
  // a step that throws has not measured anything: that is a failed check of its own, never a silent skip
  const safe = async (name: string) => {
    const f = steps[name]; if (!f) throw Error("no step " + name);
    try { return await f(); } catch (e) { const why = String((e as Error)?.stack || e).slice(0, 600); check('the step "' + name + '" ran to its end', false, why); return { threw: why }; }
  };
  window.followFixture = { checks, platform, steps: order, engine, step: async (name) => (name.startsWith("real-report:") ? report(name.slice(12)) : safe(name)) };
}
run().catch((e) => { window.followFixtureError = String(e?.stack || e); });
