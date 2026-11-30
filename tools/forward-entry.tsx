// Mounted App, synthetic API only: forwarding messages to other chats (Hubchat 1.4.6; USER 2026-11-29 mb59e62f8fe56,
// rulings m350d24bf7543; docs/question-cards.md "A forwarded message"). The bubble's Forwarded line (the original
// author only when this device knows them), Forward in a message's menu, beside it and on the selection bar, the
// Forward to picker (the chat list's rows, picked; a file downloaded first or left out is said before Send; a
// contact who cannot be messaged is off, with the chat's own words), one call per message and chat in order with
// the note after them, and Message info's Forwarded section. Right-click, Ctrl+click and the long-press are DOM
// events dispatched in this page; nothing reaches the clipboard. ?platform=desktop|android
import { createRoot } from "react-dom/client";
import App from "../src/App";
import { api, type Contact, type HcEvent, type Message } from "../src/api";
import { mockApi } from "../src/lib/mock";

type Check = { name: string; ok: boolean; detail?: unknown };
declare global {
  interface Window {
    forwardFixture?: { checks: Check[]; platform: string; step: (name: string) => Promise<unknown> };
    forwardFixtureError?: string;
  }
}
const sleep = (ms: number) => new Promise<void>((r) => setTimeout(r, ms));
const until = async (f: () => boolean, ms: number) => { const t = performance.now(); while (performance.now() - t < ms) { if (f()) return true; await sleep(25); } return f(); };
const KIM = "kim.19ac02", LEE = "lee.55d0e1", ADA = "ada.7c1d2e", ZED = "zed.000001", BO = "bo.5b10c7", ME = "scratch.abcdef", HUB = "wss://hub-a.invalid";
const MANY = Array.from({ length: 12 }, (_, i) => "crew" + String(i + 1).padStart(2, "0") + ".c0ffee");
/** someone no hub of this device lists: a forward from them names nobody */
const STRANGER = "nobody.404404";
Object.defineProperty(navigator, "clipboard", { configurable: true, value: {
  write: async () => {}, writeText: async () => {},
  read: async () => { throw new Error("stub: no reading"); }, readText: async () => { throw new Error("stub: no reading"); },
} });

async function run() {
  const platform = new URLSearchParams(location.search).get("platform") === "android" ? "android" : "desktop";
  const checks: Check[] = [];
  const check = (name: string, ok: unknown, detail?: unknown) => { checks.push({ name, ok: !!ok, ...(ok ? {} : { detail }) }); };
  const person = (address: string, username: string, extra: Partial<Contact> = {}) => ({ address, kind: "person", org_name: "", username, blurb: "", online: true, busy: false,
    last_seen: null, hubs: [HUB], picture: null, ...extra }) as unknown as Contact;
  // Zed is in lockdown and does not list us; Bo blocked us: neither can be messaged
  const directory: Contact[] = [person(KIM, "Kim"), person(LEE, "Lee"), person(ADA, "Ada", { blurb: "Release notes" }), person(ZED, "Zed", { locked: "closed" }), person(BO, "Bo", { blocked_by: true }),
    // twelve more on the hub: a forward goes to more than ten chats at once (USER 2026-11-30 mfad42ee7fd6e)
    ...MANY.map((a, i) => person(a, "Crew " + String(i + 1).padStart(2, "0")))];
  let clock = 1700000000000;
  const msg = (id: string, peer: string, body: string, outgoing = false, extra: Partial<Message> = {}): Message => ({ id, peer, outgoing, hub: HUB, body, kind: null,
    reply_to: null, created_at: new Date(clock += 60000).toISOString(), sent_at: new Date(clock).toISOString(), received_at: new Date(clock).toISOString(), state: outgoing ? "delivered" : "received",
    fetched_at: null, delivered_at: null, read_at: null, error: null, seen: true, attachments: [], ...extra } as Message);
  const file = (local_id: string, name: string, bytes: number, local_path: string | null, state = "remote") =>
    ({ local_id, hub_id: "h-" + local_id, name, bytes, source: null, local_path, state, error: null });
  const chats: Record<string, Message[]> = {
    [LEE]: [msg("l-1", LEE, "See you tomorrow.")],
    [KIM]: [
      msg("k-1", KIM, "The export finished: **214 rows**, no errors."),
      msg("k-2", KIM, "Here are the files.", false, { attachments: [file("a-here", "chart.png", 5000, "C:/dl/chart.png", "done"), file("a-hub", "raw.csv", 90000, null), file("a-gone", "old.zip", 700, null, "expired")] as Message["attachments"] }),
      msg("k-fwd-lee", KIM, "Lee wrote this last week.", false, { forward: { at: "2026-11-20T08:00:00Z", from: LEE } } as Partial<Message>),
      msg("k-fwd-anon", KIM, "From someone you do not know.", false, { forward: { at: "2026-11-21T09:30:00Z" } } as Partial<Message>),
      msg("k-fwd-own", KIM, "My own older note.", false, { forward: { at: "2026-11-22T10:00:00Z", from: KIM } } as Partial<Message>),
      msg("k-mine", KIM, "Thanks, I will read them tonight.", true),
      msg("k-failed", KIM, "This one never left.", true, { state: "failed", error: "refused" }),
    ],
  };
  const find = (id: string) => Object.values(chats).flat().find((m) => m.id === id);
  const calls: string[] = [];
  /** each forwarded message the core made: its new id and its chat */
  const forwarded: { id: string; peer: string }[] = [];
  /** set to make the next forwards to that chat fail */
  let refuse: string | null = null;
  let emit: ((e: HcEvent) => void) | null = null;
  const tell = (e: HcEvent) => { emit?.(e); };
  const going = (m: Message) => m.attachments.filter((a) => a.state !== "expired");
  Object.assign(api, mockApi, {
    state: async () => ({ ...await mockApi.state(), me: { id: "scratch", address: ME, name: "Scratch", about: "" }, hubs: [{ url: HUB, name: "Hub A", state: "connected", error: null, retry_at_ms: null, max_attachment_bytes: 1 << 30, features: ["v2", "typing", "meta"] }] }),
    directory: async () => directory.map((c) => ({ ...c })),
    chats: async () => Object.entries(chats).map(([peer, list]) => ({ peer, last: list.at(-1), unread: 0 }))
      .sort((a, b) => (b.last!.created_at > a.last!.created_at ? 1 : -1)),
    chat: async (peer: string) => (chats[peer] ?? []).map((m) => ({ ...m })),
    message: async (id: string) => find(id) ?? null,
    picture: async () => null,
    attachmentPreview: async () => { throw new Error("no preview in this fixture"); },
    transfers: async () => ({ rows: [], next: null }),
    onEvent: async (f: (e: HcEvent) => void) => { emit = f; return () => { emit = null; }; },
    openDm: async () => {}, markRead: async () => {}, draft: async () => "", setDraft: async () => {}, draftAnswers: async () => ({ replies: [], picks: {} }),
    setupStatus: async () => null,
    sendRoute: async () => ({ pinned: null, automatic: HUB, next: HUB, hubs: [] }),
    loadOlder: async () => ({ added: 0, more: [], unreachable: [] }),
    // as the core answers (crates/hubchat-core/src/engine_forward.rs)
    forwardCheck: async (ids: string[]) => { calls.push("check " + ids.join(",")); return ids.map((id) => {
      const m = find(id);
      if (!m) return { id, refused: "This message is no longer here.", bytes: 0, files: [] };
      return { id, refused: m.outgoing && m.state === "failed" ? "A message that was not sent cannot be forwarded." : null,
        bytes: 19 + m.body.length + going(m).reduce((n, a) => n + a.bytes, 0),
        files: m.attachments.map((a) => ({ name: a.name, bytes: a.bytes, state: a.state === "expired" ? "gone" : a.local_path ? "here" : "hub" })) };
    }); },
    forward: async (id: string, peer: string, source: string) => {
      calls.push("forward " + peer + " " + source);
      if (peer === refuse) throw new Error("hub Hub A refused the message");
      forwarded.push({ id, peer });
      const m = find(source)!;
      const from = (m as Message & { forward?: { from?: string } }).forward ? (m as Message & { forward?: { from?: string } }).forward!.from : m.outgoing ? ME : m.peer;
      (chats[peer] ??= []).push(msg(id, peer, m.body, true, { forward: { at: m.sent_at ?? m.created_at, ...(from ? { from } : {}) }, attachments: going(m).map((a) => ({ ...a, local_id: id + a.local_id })) } as Partial<Message>));
      tell({ type: "chat", peer });
    },
    send: async (n: { id: string; peer: string; body: string }) => {
      calls.push("send " + n.peer + " " + n.body);
      (chats[n.peer] ??= []).push(msg(n.id, n.peer, n.body, true));
      tell({ type: "chat", peer: n.peer });
    },
  });
  localStorage.clear(); sessionStorage.clear();
  createRoot(document.getElementById("root")!).render(<App />);
  await sleep(300);
  const settle = () => sleep(250);
  const text = (e: Element | null | undefined) => (e?.textContent ?? "").replace(/\s+/g, " ").trim();
  const row = (name: string) => [...document.querySelectorAll<HTMLElement>(".crow")].find((e) => e.querySelector(".crow-name")?.textContent === name);
  const bubble = (id: string) => document.querySelector<HTMLElement>(`.msg[data-id="${id}"] .bubble`);
  const head = (id: string) => document.querySelector<HTMLElement>(`.msg[data-id="${id}"] .fwd-head`);
  const menuEl = () => document.querySelector<HTMLElement>(platform === "desktop" ? ".pop.ctx" : ".sheet.contact-file-menu");
  const labels = () => [...(menuEl()?.querySelectorAll(".mi") ?? [])].map((b) => b.textContent?.trim() ?? "");
  const ctx = async (el: Element | null) => {
    const r = el?.getBoundingClientRect();
    el?.dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, cancelable: true, clientX: (r?.left ?? 0) + Math.min(40, (r?.width ?? 0) / 2),
      clientY: (r?.top ?? 0) + (r?.height ?? 0) / 2, button: 2 }));
    await settle();
  };
  const escape = async () => { (document.activeElement ?? document.body).dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true, cancelable: true })); await settle(); };
  const pressEvents = (el: Element, type: string, x: number, y: number) =>
    el.dispatchEvent(new PointerEvent(type, { bubbles: true, cancelable: true, pointerId: 7, pointerType: "touch", isPrimary: true, clientX: x, clientY: y }));
  const longPress = async (el: Element | null) => {
    if (!el) return;
    const r = el.getBoundingClientRect(), x = r.left + Math.min(40, r.width / 2), y = r.top + r.height / 2;
    pressEvents(el, "pointerdown", x, y); await sleep(600); pressEvents(el, "pointerup", x, y);
    // the click a finger's lift makes: the view takes it as the end of the press, not as a tap
    el.dispatchEvent(new MouseEvent("click", { bubbles: true, cancelable: true })); await settle();
  };
  /** add a message to the selection: Ctrl+click (desktop), long-press then taps (Android) */
  const select = async (id: string) => {
    const b = bubble(id); if (!b) return;
    if (platform === "desktop") { b.dispatchEvent(new MouseEvent("click", { bubbles: true, cancelable: true, ctrlKey: true })); await settle(); }
    else if (!document.querySelector(".appbar.select")) await longPress(b);
    else { b.dispatchEvent(new MouseEvent("click", { bubbles: true, cancelable: true })); await settle(); }
  };
  const selectedCount = () => text(document.querySelector(platform === "desktop" ? ".selbar .sb-n" : ".appbar.select .title"));
  const barForward = () => (platform === "desktop"
    ? [...document.querySelectorAll<HTMLElement>(".selbar button")].find((b) => text(b) === "Forward")
    : document.querySelector<HTMLElement>('.appbar.select [aria-label="Forward"]')) ?? null;
  const picker = () => document.querySelector<HTMLElement>(platform === "desktop" ? ".modal.fwd1" : ".scr .fwd-foot")?.closest<HTMLElement>(platform === "desktop" ? ".modal.fwd1" : ".scr") ?? null;
  const prow = (address: string) => picker()?.querySelector<HTMLElement>(`.nc-row.pick[data-pick="${address}"]`) ?? null;
  const sendBtn = () => picker()?.querySelector<HTMLButtonElement>(".fwd-send") ?? null;
  const type = async (el: HTMLTextAreaElement | HTMLInputElement | null, value: string) => {
    if (!el) return;
    const set = Object.getOwnPropertyDescriptor(el instanceof HTMLTextAreaElement ? HTMLTextAreaElement.prototype : HTMLInputElement.prototype, "value")!.set!;
    set.call(el, value); el.dispatchEvent(new Event("input", { bubbles: true })); await settle();
  };
  const openChat = async (name: string, wait: string) => {
    // Android: Back until the chat list shows (a forward opens its chat over the one it came from)
    for (let i = 0; platform === "android" && !row(name) && i < 4; i++) { history.back(); await until(() => !!row(name), 1500); await settle(); }
    row(name)?.click(); await until(() => !!bubble(wait), 4000); await sleep(400);
  };
  /** what a contact row shows, measured: height, hub chips, presence words, the text column, a check */
  const rowFacts = (r: HTMLElement | null | undefined) => ({ h: Math.round((r?.getBoundingClientRect().height ?? 0) * 10) / 10,
    chips: r?.querySelectorAll(".via .hubchip").length ?? 0, presence: text(r?.querySelector(".r") ?? null),
    t: text(r?.querySelector(".t .t1") ?? null) + " | " + text(r?.querySelector(".t .t2") ?? null), mark: !!r?.querySelector(".pick-mark .ic") });
  const ncRow = (name: string) => [...document.querySelectorAll<HTMLElement>(".nc-row:not(.pick)")].find((e) => text(e.querySelector(".t1")) === name) ?? null;
  let newchatRow: ReturnType<typeof rowFacts> | null = null;
  const toasts = () => text(document.querySelector(platform === "desktop" ? ".toasts" : ".snack"));

  await until(() => !!row("Kim"), 3000);
  // the chat list, before any chat opens: Kim's last message is one that failed, Lee's is plain
  check("POSITIVE CONTROL: the chat list shows both chats", !!row("Kim") && !!row("Lee"), { rows: [...document.querySelectorAll(".crow-name")].map((e) => e.textContent) });
  await openChat("Kim", "k-mine");

  const steps: Record<string, () => Promise<unknown>> = {
    // a forwarded bubble says so; the author shows only when this device knows them
    "header": async () => {
      const lee = head("k-fwd-lee"), anon = head("k-fwd-anon"), own = head("k-fwd-own");
      check("a forward from a contact reads Forwarded from <name>, the name a link to them", text(lee) === "Forwarded from Lee" && lee?.querySelector("a.addr")?.getAttribute("data-slug") === LEE,
        { text: text(lee), slug: lee?.querySelector("a.addr")?.getAttribute("data-slug") });
      check("a forward whose author this device does not know reads Forwarded, and names nobody", text(anon) === "Forwarded" && !anon?.querySelector("a") && !document.body.innerHTML.includes(STRANGER), { text: text(anon) });
      check("a forward of the sender's own message reads Forwarded", text(own) === "Forwarded" && !own?.querySelector("a"), { text: text(own) });
      check("POSITIVE CONTROL: an ordinary message has no Forwarded line", !head("k-1") && !!bubble("k-1"), { head: !!head("k-1") });
      const shown = text(bubble("k-fwd-lee")?.querySelector(".mtext") ?? null);
      check("the text shows without any plain first line", shown.startsWith("Lee wrote this last week."), { shown });
      return { lee: text(lee), anon: text(anon), own: text(own) };
    },
    // The layout around the chat re-renders (its menu opens and closes, the info panel toggles): no message row may
    // re-render for it. The rows are memoized, and a Forward callback that changed with the layout would redraw
    // every one of them (a long chat lags: docket hubchat-on-the-steam-frame-lag-when-the-open-cha).
    "layout": async () => {
      const w = window as unknown as { __memoMiss?: Record<string, number>; __memoLog?: string[] };
      w.__memoMiss = {}; w.__memoLog = [];
      const btn = () => document.querySelector<HTMLElement>(platform === "desktop" ? '.conv-head [aria-label="Contact info"]' : '.appbar [aria-label="More"]');
      const shown = () => !!document.querySelector(platform === "desktop" ? "aside.info" : ".sheet");
      btn()?.click(); const opened = await until(shown, 2000); await settle();
      const whileOpen = { ...(w.__memoMiss ?? {}) }, selOpen = document.querySelectorAll(".msg.sel").length;
      if (platform === "desktop") btn()?.click(); else document.querySelector<HTMLElement>(".sheet-scrim")?.click();
      const closed = await until(() => !shown(), 2000); await settle();
      const miss = { ...(w.__memoMiss ?? {}) }, values = [...(w.__memoLog ?? [])];
      check("POSITIVE CONTROL: the layout around the chat changed and changed back", opened && closed, { opened, closed });
      check("a layout change re-renders no message row", Object.keys(miss).length === 0, { miss, whileOpen, selOpen, selAfter: document.querySelectorAll(".msg.sel").length, values });
      return { miss };
    },
    // Forward where Reply is: the menu and (desktop) the buttons beside the bubble
    "menu": async () => {
      if (platform === "desktop") {
        await ctx(bubble("k-1"));
        const l = labels();
        check("a message's menu offers Forward right after Reply", l.indexOf("Forward") === l.indexOf("Reply") + 1 && l.includes("Reply"), { labels: l });
        await escape();
        await ctx(bubble("k-failed"));
        const f = labels();
        check("a message that was not sent has no Forward", f.includes("Reply") && !f.includes("Forward"), { labels: f });
        await escape();
        const hover = [...document.querySelectorAll<HTMLElement>('.msg[data-id="k-1"] .msg-actions button')].map((b) => b.title);
        check("beside the bubble: Reply, Forward, Copy text, Message info", JSON.stringify(hover) === JSON.stringify(["Reply", "Forward", "Copy text", "Message info"]), { hover });
        const failedHover = [...document.querySelectorAll<HTMLElement>('.msg[data-id="k-failed"] .msg-actions button')].map((b) => b.title);
        check("no Forward beside a message that was not sent", !failedHover.includes("Forward") && failedHover.includes("Reply"), { failedHover });
      } else {
        // Android has no message menu: Forward is on the selection bar (next step)
        check("POSITIVE CONTROL: Android shows no hover buttons", !document.querySelector(".msg-actions"), {});
      }
      return null;
    },
    // for the picture: the menu open on a message (desktop)
    "menu-open": async () => { if (platform === "desktop") await ctx(bubble("k-1")); return labels(); },
    "menu-close": async () => { if (platform === "desktop") await escape(); return null; },
    "select": async () => {
      await select("k-2"); await select("k-1");
      const n = selectedCount(), fwd = barForward();
      check("two messages are selected", n === "2 selected", { n });
      check("the selection bar offers Forward beside Reply", !!fwd, { buttons: [...document.querySelectorAll(platform === "desktop" ? ".selbar button" : ".appbar.select button")].map((b) => text(b) || b.getAttribute("aria-label")) });
      return { n };
    },
    "picker": async () => {
      barForward()?.click();
      const open = await until(() => !!picker() && !!prow(LEE), 3000); await settle();
      check("Forward opens Forward to", open && /Forward to/.test(text(picker()?.querySelector(platform === "desktop" ? ".modal-h h3" : ".appbar .title"))), { open, title: text(picker()?.querySelector(".modal-h h3, .appbar .title")) });
      check("the core is asked first, with the messages in the order they were written", calls[0] === "check k-1,k-2", { calls });
      const secs = [...(picker()?.querySelectorAll(".nc-sec") ?? [])].map((e) => text(e));
      const order = [...(picker()?.querySelectorAll<HTMLElement>(".nc-row.pick") ?? [])].map((r) => r.dataset.pick);
      check("open chats first, then the others on your hubs", JSON.stringify(secs) === JSON.stringify(["Chats", "On your hubs"]) && order.indexOf(LEE) < order.indexOf(ADA) && order.includes(KIM) && order.includes(ZED) && order.includes(BO), { secs, order });
      const why = (a: string) => text(prow(a)?.querySelector(".pick-why") ?? null);
      check("the chat the messages are in cannot be picked, and says why", prow(KIM)?.classList.contains("off") && why(KIM) === "These messages are already in this chat", { cls: prow(KIM)?.className, why: why(KIM) });
      check("a contact in lockdown is off, with the chat's own words", prow(ZED)?.classList.contains("off") && /in lockdown/.test(why(ZED)), { why: why(ZED) });
      check("a contact who blocked you is off, with the chat's own words", prow(BO)?.classList.contains("off") && /blocked by @Bo/.test(why(BO)), { why: why(BO) });
      const foot = text(picker()?.querySelector(".fwd-foot") ?? null);
      check("what is forwarded is named", /^2 messages · Kim: The export finished/.test(text(picker()?.querySelector(".fwd-what") ?? null)), { what: text(picker()?.querySelector(".fwd-what") ?? null) });
      check("a file that is only on a hub is downloaded first, and it says so", /1 file is not on this device yet and is downloaded first: raw\.csv/.test(foot), { foot });
      check("a file that is nowhere any more is left out, and it says so", /1 file is no longer available and will not be forwarded: old\.zip/.test(foot), { foot });
      check("nothing is picked: Send is off", sendBtn()?.disabled === true && text(sendBtn()) === "Forward", { disabled: sendBtn()?.disabled, label: text(sendBtn()) });
      return { secs, order };
    },
    "pick": async () => {
      prow(LEE)?.click(); await settle(); prow(ADA)?.click(); await settle();
      prow(KIM)?.click(); await settle(); prow(ZED)?.click(); await settle();
      const on = [...(picker()?.querySelectorAll<HTMLElement>(".nc-row.pick.on") ?? [])].map((r) => r.dataset.pick);
      check("two chats are picked; a press on a row that is off picks nothing", JSON.stringify(on) === JSON.stringify([LEE, ADA]), { on });
      check("a picked row is a checked checkbox with a check mark", prow(LEE)?.getAttribute("aria-checked") === "true" && !!prow(LEE)?.querySelector(".pick-mark .ic") && prow(ZED)?.getAttribute("aria-disabled") === "true", { checked: prow(LEE)?.getAttribute("aria-checked") });
      await type(picker()?.querySelector<HTMLTextAreaElement>(".fwd-note") ?? null, "Both of these are for the release notes.");
      check("Send says how many messages go to how many chats", sendBtn()?.disabled === false && text(sendBtn()) === "Forward 2 messages to 2 chats", { disabled: sendBtn()?.disabled, label: text(sendBtn()) });
      return { on };
    },
    "send": async () => {
      const before = calls.length;
      sendBtn()?.click();
      const closed = await until(() => !picker(), 4000); await settle();
      const made = calls.slice(before);
      check("each message goes to each chat in order, the note after them as a message of its own", JSON.stringify(made) === JSON.stringify([
        "forward " + LEE + " k-1", "forward " + LEE + " k-2", "send " + LEE + " Both of these are for the release notes.",
        "forward " + ADA + " k-1", "forward " + ADA + " k-2", "send " + ADA + " Both of these are for the release notes."]), { made });
      check("Forward to closes and says what went", closed && /2 messages forwarded to 2 chats/.test(toasts()), { closed, toast: toasts() });
      // USER 2026-11-30 m532a18ff0027 (via the coordinator): the first chat picked opens, at the forward
      const firstLee = forwarded.find((m) => m.peer === LEE)?.id;
      const shown = await until(() => !!document.querySelector(".msg.flash"), 3000);
      const flashed = [...document.querySelectorAll<HTMLElement>(".msg.flash")].map((m) => m.dataset.id);
      const peerShown = text(document.querySelector(platform === "desktop" ? ".conv-head .name" : ".appbar:not(.select)"));
      check("the first chat picked opens, at the first message forwarded to it", shown && !!firstLee && JSON.stringify(flashed) === JSON.stringify([firstLee]) && /Lee/.test(peerShown) && !!bubble(firstLee),
        { shown, flashed, firstLee, peerShown });
      if (platform === "android") await until(() => !!bubble("k-mine"), 3000);
      check("the selection is gone", !document.querySelector(platform === "desktop" ? ".selbar" : ".appbar.select"), {});
      return { made };
    },
    // where they went: the user's own forwarded bubbles, then the note
    "arrived": async () => {
      await openChat("Lee", "l-1");
      await until(() => document.querySelectorAll(".msg.out").length >= 3, 3000); await settle();
      const out = [...document.querySelectorAll<HTMLElement>(".msg.out")];
      const heads = out.map((m) => text(m.querySelector(".fwd-head")));
      check("the user's own forwarded bubbles name who wrote the original; the note is an ordinary message", JSON.stringify(heads) === JSON.stringify(["Forwarded from Kim", "Forwarded from Kim", ""]), { heads });
      check("the forwarded text is the original's", /The export finished: 214 rows, no errors\./.test(text(out[0]?.querySelector(".mtext") ?? null)) && /Both of these are for the release notes\./.test(text(out[2])), { first: text(out[0]), last: text(out[2]) });
      const names = [...(out[1]?.querySelectorAll(".att-n") ?? [])].map((e) => text(e)).sort();
      check("the files that could go went, the one that was gone did not", JSON.stringify(names) === JSON.stringify(["chart.png", "raw.csv"]), { names });
      if (platform === "android") { history.back(); await until(() => !!row("Ada"), 3000); await settle(); }
      const adaRow = text(row("Ada")?.querySelector(".crow-prev") ?? null);
      check("the chat list shows the new chat with its last message", /Both of these are for the release notes/.test(adaRow), { adaRow });
      return { heads };
    },
    // a received forward as the last message of a chat: the list says so first
    "preview": async () => {
      chats[LEE]!.push(msg("l-fwd", LEE, "Kim asked me to pass this on.", false, { forward: { at: "2026-11-23T11:00:00Z", from: KIM } } as Partial<Message>));
      tell({ type: "incoming", peer: LEE, id: "l-fwd", preview: "Forwarded: Kim asked me to pass this on." }); tell({ type: "chat", peer: LEE });
      const said = await until(() => /^Forwarded: Kim asked me to pass this on\./.test(text(row("Lee")?.querySelector(".crow-prev .t") ?? null)), 3000);
      check("the chat list says Forwarded: before a forwarded message's text", said, { prev: text(row("Lee")?.querySelector(".crow-prev") ?? null) });
      return null;
    },
    "info": async () => {
      await openChat("Kim", "k-mine");
      if (platform === "desktop") {
        await ctx(bubble("k-fwd-lee"));
        [...(menuEl()?.querySelectorAll<HTMLElement>(".mi") ?? [])].find((b) => text(b) === "Message info")?.click();
      } else {
        await longPress(bubble("k-fwd-lee"));
        document.querySelector<HTMLElement>('.appbar.select [aria-label="Message info"]')?.click();
      }
      const shown = await until(() => !!document.querySelector("[data-forward-info]"), 3000); await settle();
      const sec = text(document.querySelector("[data-forward-info]"));
      check("Message info says who wrote a forward's original and that nobody checked it", shown && /Written by\s*Lee \(@net:lee\.55d0e1\)/.test(sec) && /as stated by the sender/.test(sec), { sec });
      return { sec };
    },
    "info-close": async () => {
      if (platform === "desktop") await escape(); else { history.back(); await until(() => !!bubble("k-mine"), 3000); await settle(); }
      return null;
    },
    // one message from its own entry; a hub that refuses keeps the picker open with the note
    "refused": async () => {
      if (!bubble("k-mine")) await openChat("Kim", "k-mine");
      if (platform === "desktop") {
        await ctx(bubble("k-mine"));
        [...(menuEl()?.querySelectorAll<HTMLElement>(".mi") ?? [])].find((b) => text(b) === "Forward")?.click();
      } else {
        await longPress(bubble("k-mine"));
        barForward()?.click();
      }
      const open = await until(() => !!picker() && !!prow(ADA), 3000); await settle();
      check("one message is forwarded from its own entry", open && /^1 message · You: Thanks, I will read them tonight\./.test(text(picker()?.querySelector(".fwd-what") ?? null)), { open, what: text(picker()?.querySelector(".fwd-what") ?? null) });
      prow(ADA)?.click(); await settle();
      check("one message to one chat: Forward to 1 chat", text(sendBtn()) === "Forward to 1 chat", { label: text(sendBtn()) });
      await type(picker()?.querySelector<HTMLTextAreaElement>(".fwd-note") ?? null, "Keep this note.");
      refuse = ADA;
      sendBtn()?.click();
      const said = await until(() => !!picker()?.querySelector(".fwd-line.bad"), 3000); await settle();
      check("a forward that fails stays where it is: no chat opens", !!picker() && !document.querySelector(".msg.flash"), { flash: !!document.querySelector(".msg.flash") });
      check("a forward that fails says so and keeps Forward to open with the note", said && !!picker() && /Not forwarded: Ada: .*refused/.test(text(picker()?.querySelector(".fwd-line.bad") ?? null))
        && picker()?.querySelector<HTMLTextAreaElement>(".fwd-note")?.value === "Keep this note.", { line: text(picker()?.querySelector(".fwd-line.bad") ?? null) });
      refuse = null;
      return null;
    },
    "refused-close": async () => {
      const open = !!picker();
      // leave only what is open: without Forward to there is nothing to go back from
      if (open) { if (platform === "desktop") await escape(); else { history.back(); await settle(); } }
      const left = await until(() => !picker(), 2000);
      check("POSITIVE CONTROL: Forward to can be left without sending", left && !!bubble("k-mine"), { open, left });
      return null;
    },
    // Ctrl+Enter (Command+Enter) sends from the note or from the list, as Send does; plain Enter does not; with
    // nothing picked it does nothing (USER 2026-11-30 m25a965cc0984)
    "keys": async () => {
      // back to the chat, whether or not the forward went: a key that did nothing leaves the picker open
      const leave = async () => {
        if (picker()) { if (platform === "desktop") await escape(); else { history.back(); await settle(); } await until(() => !picker(), 2000); }
        if (platform === "android") await until(() => !!bubble("k-mine"), 3000);
      };
      const key = (el: Element | null | undefined, init: KeyboardEventInit) => { (el ?? document.body).dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", code: "Enter", bubbles: true, cancelable: true, ...init })); return settle(); };
      const openPicker = async () => {
        if (!bubble("k-mine")) await openChat("Kim", "k-mine");
        if (platform === "desktop") { await ctx(bubble("k-mine")); [...(menuEl()?.querySelectorAll<HTMLElement>(".mi") ?? [])].find((b) => text(b) === "Forward")?.click(); }
        else { await longPress(bubble("k-mine")); barForward()?.click(); }
        return until(() => !!picker() && !!prow(ADA), 3000);
      };
      const opened = await openPicker(); await settle();
      const before = calls.length;
      const search = picker()?.querySelector<HTMLInputElement>("input[aria-label='Search chats and contacts']");
      const note = () => picker()?.querySelector<HTMLTextAreaElement>(".fwd-note") ?? null;
      await key(search, { ctrlKey: true });
      check("POSITIVE CONTROL: the picker is open for one message", opened, { opened });
      check("Ctrl+Enter with nothing picked sends nothing and leaves Forward to open", calls.length === before && !!picker(), { calls: calls.slice(before) });
      prow(ADA)?.click(); await settle();
      await type(note(), "Sent with the keyboard.");
      await key(note(), {});
      check("plain Enter in the note sends nothing", calls.length === before && !!picker(), { calls: calls.slice(before) });
      // twice in one go, before the first has started anything: one forward (integ-sol-c bounce m36ce8494c46c)
      note()?.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", code: "Enter", bubbles: true, cancelable: true, ctrlKey: true }));
      await key(note(), { ctrlKey: true });
      const closed = await until(() => !picker(), 4000); await settle();
      check("Ctrl+Enter in the note forwards once, as Send does, even pressed twice at once", closed && JSON.stringify(calls.slice(before)) === JSON.stringify(["forward " + ADA + " k-mine", "send " + ADA + " Sent with the keyboard."]), { closed, calls: calls.slice(before) });
      await leave();
      const reopened = await openPicker(); await settle();
      const mid = calls.length;
      prow(LEE)?.click(); await settle();
      await key(prow(LEE), { metaKey: true });
      const closed2 = await until(() => !picker(), 4000); await settle();
      check("Command+Enter on a row of the list forwards too", reopened && closed2 && JSON.stringify(calls.slice(mid)) === JSON.stringify(["forward " + LEE + " k-mine"]), { reopened, closed2, calls: calls.slice(mid) });
      await leave();
      return null;
    },
    // Forward to's rows are New chat's rows: the same height, avatar, name, hub chips and presence; a picked row adds
    // its check beside them (USER 2026-11-30 mfad42ee7fd6e; integ-sol-c bounce m36ce8494c46c)
    "rows-newchat": async () => {
      if (platform === "android" && !document.querySelector(".fab")) { history.back(); await until(() => !!document.querySelector(".fab"), 3000); await settle(); }
      (document.querySelector<HTMLElement>(platform === "desktop" ? '.icon-btn[aria-label="New chat"]' : '.fab[aria-label="New chat"]'))?.click();
      const open = await until(() => !!ncRow("Ada"), 3000); await settle();
      newchatRow = rowFacts(ncRow("Ada"));
      check("POSITIVE CONTROL: New chat lists Ada with her hub chip and presence", open && newchatRow.chips === 1 && !!newchatRow.presence, { open, newchatRow });
      return newchatRow;
    },
    "rows-forward": async () => {
      if (platform === "desktop") await escape(); else { history.back(); await settle(); }
      await until(() => !document.querySelector(".nc-row:not(.pick)"), 2000);
      if (platform === "android") await until(() => !!bubble("k-mine") || !!row("Kim"), 3000);
      if (!bubble("k-mine")) await openChat("Kim", "k-mine");
      if (platform === "desktop") { await ctx(bubble("k-mine")); [...(menuEl()?.querySelectorAll<HTMLElement>(".mi") ?? [])].find((b) => text(b) === "Forward")?.click(); }
      else { await longPress(bubble("k-mine")); barForward()?.click(); }
      await until(() => !!picker() && !!prow(ADA), 3000); await settle();
      const off = rowFacts(prow(LEE));
      prow(LEE)?.click(); await settle();
      const fw = rowFacts(prow(ADA)), on = rowFacts(prow(LEE));
      check("Forward to's row is New chat's: same height, hub chips and presence", !!newchatRow && Math.abs(fw.h - newchatRow.h) <= 0.5 && fw.chips === newchatRow.chips && fw.presence === newchatRow.presence && fw.t === newchatRow.t, { fw, newchatRow });
      check("a picked row keeps its chips and presence and adds its check", on.chips === 1 && !!on.presence && on.mark && Math.abs(on.h - off.h) <= 0.5, { on, off });
      return { fw, on };
    },
    "rows-close": async () => {
      if (picker()) { if (platform === "desktop") await escape(); else { history.back(); await settle(); } await until(() => !picker(), 2000); }
      if (platform === "android") await until(() => !!bubble("k-mine"), 3000);
      return null;
    },
    // no cap on the chats: twelve are picked and each gets the message (USER 2026-11-30 mfad42ee7fd6e)
    "many": async () => {
      if (!bubble("k-mine")) await openChat("Kim", "k-mine");
      if (platform === "desktop") { await ctx(bubble("k-mine")); [...(menuEl()?.querySelectorAll<HTMLElement>(".mi") ?? [])].find((b) => text(b) === "Forward")?.click(); }
      else { await longPress(bubble("k-mine")); barForward()?.click(); }
      await until(() => !!picker() && !!prow(MANY[0]), 3000); await settle();
      for (const a of MANY) { prow(a)?.click(); await sleep(30); }
      await settle();
      const on = [...(picker()?.querySelectorAll<HTMLElement>(".nc-row.pick.on") ?? [])].map((r) => r.dataset.pick);
      check("twelve chats can be picked, with no limit said", on.length === 12 && !/at most/.test(toasts()), { on: on.length, toast: toasts() });
      check("Send names all twelve", text(sendBtn()) === "Forward to 12 chats", { label: text(sendBtn()) });
      const before = calls.length;
      sendBtn()?.click();
      const closed = await until(() => !picker(), 6000); await settle();
      const made = calls.slice(before);
      check("the message goes to each of the twelve chats", closed && JSON.stringify(made) === JSON.stringify(MANY.map((a) => "forward " + a + " k-mine")), { closed, made });
      if (platform === "android") await until(() => !!bubble("k-mine"), 3000);
      return { picked: on.length };
    },
  };
  window.forwardFixture = { checks, platform, step: async (name) => { const f = steps[name]; if (!f) throw Error("no step " + name); return f(); } };
}
run().catch((e) => { window.forwardFixtureError = String(e?.stack || e); });
