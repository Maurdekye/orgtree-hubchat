// A message's Info tab lists every message that replies to it, and each one jumps to its reply (docket
// hubchat-message-info-tab-link-to-every-message-t, user 2026-12-11: "in the info tab of hubchat for a message, if a
// message is replied to, show links to all the messages replying to it"). Mounts the real Conversation and the real
// MessageInfoBody side by side (desktop) or stacked (android), wired the way Desktop's InfoPanel and Android's
// message-info screen wire them: a reply's link asks the chat to show that message.
import { useState } from "react";
import { createRoot } from "react-dom/client";
import { api, type HcEvent, type HubStatus, type Message } from "../src/api";
import { Conversation } from "../src/components/Conversation";
import { MessageInfoBody } from "../src/components/MessageInfo";
import { PlatformCtx } from "../src/components/ui";
import { useMessage } from "../src/lib/visibility";
import * as store from "../src/lib/store";
import { repliesTo } from "../src/lib/replies";

type Check = { name: string; ok: boolean; detail?: unknown };
declare global {
  interface Window { infoRepliesReady?: { platform: string; checks: Check[] }; infoRepliesError?: string; infoRepliesAfter?: () => Promise<Check[]> }
}

const settle = (ms = 80) => new Promise<void>((r) => setTimeout(r, ms));
const PEER = "sam.abcdef";
const HUB = "https://office.invalid";
let n = 0;
const at = (i: number) => new Date(Date.UTC(2026, 11, 11, 10, 0, i)).toISOString();
const msg = (id: string, outgoing: boolean, body: string, reply: Partial<Message> = {}): Message => {
  const i = n++;
  return { id, peer: PEER, outgoing, hub: HUB, body, kind: null, reply_to: null, sent_at: at(i), received_at: at(i), created_at: at(i),
    state: outgoing ? "read" : "received", fetched_at: null, delivered_at: at(i), read_at: at(i), error: null, seen: true, attachments: [], ...reply } as unknown as Message;
};

// two replies to the original near the top: a multi-reply that names it second and is kept just after its FIRST
// message, so it sits BEFORE the original in the chat (bounce m16dc241a3ff3: the store orders a multi-reply after
// its first message only), and a plain reply after it; then enough chat that both are out of sight when the chat
// opens at its newest message
const OTHER = msg("other", false, "And the bridge spans too.");
const R2 = msg("r2", true, "Both look right to me now.", { reply_to: "other", replies: ["other", "orig"] });
const ORIGINAL = msg("orig", false, "Can you check the river widths on the new plan?");
const R1 = msg("r1", true, "Checked: the river is 28 m wide everywhere.", { reply_to: "orig" });
// 60: the first reply lies more than one 50-message page back from the newest (bounce m3dbb5dd605ed)
const FILLER = Array.from({ length: 60 }, (_, i) => msg("f" + i, i % 2 === 0, "Unrelated line " + (i + 1) + " about the city layout."));
let MESSAGES: Message[] = [OTHER, R2, ORIGINAL, R1, ...FILLER];
const HUBS = [{ url: HUB, name: "office", state: "connected", error: null, retry_at_ms: null, max_attachment_bytes: 10_000_000,
  features: ["threads", "typing", "reactions", "cancel_send"], version: "2.9.0" }] as unknown as HubStatus[];

async function run() {
  const platform = new URLSearchParams(location.search).get("platform") === "android" ? "android" : "desktop";
  let listener: ((e: HcEvent) => void) | null = null;
  const changed = () => listener?.({ type: "chat", peer: PEER } as HcEvent);
  Object.assign(api, {
    state: async () => ({ me: { address: "alex.123456" }, hubs: HUBS, platform }),
    chats: async () => [{ peer: PEER, last: MESSAGES[MESSAGES.length - 1], unread: 0, needs_answer: 0, first_question: null }],
    directory: async () => [{ address: PEER, kind: "person", org_name: "", username: "Sam", blurb: "", online: true, last_seen: null, hubs: [HUB] }],
    transfers: async () => ({ rows: [], next: null }),
    onEvent: async (f: (e: HcEvent) => void) => { listener = f; return () => { listener = null; }; },
    draft: async () => "", setDraft: async () => {}, composing: async () => {}, setupStatus: async () => null, markRead: async () => {},
    threads: async () => [], cardAnswers: async () => [],
    sendRoute: async () => ({ pinned: null, automatic: HUB, next: HUB, hubs: [{ url: HUB, online: true }], contact_hubs: [] }),
    loadOlder: async () => ({ added: 0, more: [], unreachable: [] }),
    // the core's pages (Store::chat): the newest `limit` (default 50) before `before`, none older than `from`
    chat: async (_p: string, o: { before?: Message | null; from?: Message | null; limit?: number } = {}) => {
      const end = o.before ? MESSAGES.findIndex((x) => x.id === o.before!.id) : MESSAGES.length;
      const start = o.from ? Math.max(0, MESSAGES.findIndex((x) => x.id === o.from!.id)) : 0;
      return MESSAGES.slice(Math.max(start, end - (o.limit ?? 50)), end);
    },
    // the core's replies_to: by the link (reply_to or a multi-reply's list), in chat order
    replies: async (_p: string, id: string) => repliesTo(id, MESSAGES),
    message: async (id: string) => MESSAGES.find((x) => x.id === id) ?? null,
    send: async () => {},
  });
  await store.startStore();

  function Info({ id, onShow }: { id: string; onShow: (id: string) => void }) {
    const m = useMessage(id, PEER);
    return m ? <MessageInfoBody m={m} onShowReply={onShow} /> : null;
  }
  let setInfoOuter: ((id: string) => void) | null = null;
  function Harness() {
    const [show, setShow] = useState<{ id: string } | null>(null);
    const [info, setInfo] = useState("orig");
    setInfoOuter = setInfo;
    const conv = <Conversation peer={PEER} showMessage={show} onBack={() => {}} onInfo={() => {}} onOpenAddr={() => {}} />;
    const panel = <div className={platform === "desktop" ? "info-body scroll" : "scr-body"} data-harness-info="1" style={{ overflow: "auto" }}><Info id={info} onShow={(id) => setShow({ id })} /></div>;
    return (
      <PlatformCtx.Provider value={platform}>
        {platform === "desktop"
          ? <div style={{ display: "flex", height: "100%" }}>
              <div style={{ flex: 1, display: "flex", flexDirection: "column", minWidth: 0 }}>{conv}</div>
              <aside className="info" style={{ width: 340 }}>{panel}</aside>
            </div>
          : <div style={{ display: "flex", flexDirection: "column", height: "100%" }}>
              <div style={{ height: 330, display: "flex", flexDirection: "column", borderBottom: "1px solid var(--line)" }}>{panel}</div>
              <div style={{ flex: 1, display: "flex", flexDirection: "column", minHeight: 0, position: "relative" }}>{conv}</div>
            </div>}
      </PlatformCtx.Provider>
    );
  }
  createRoot(document.getElementById("root")!).render(<Harness />);
  await settle(400);

  const checks: Check[] = [];
  const check = (name: string, ok: unknown, detail?: unknown) => checks.push({ name, ok: !!ok, detail });
  const links = () => [...document.querySelectorAll<HTMLElement>('[data-harness-info] [data-replies-info] .quote[role="button"]')];
  const texts = () => links().map((l) => l.textContent || "");
  check("the Info tab has a Replies section", !!document.querySelector("[data-harness-info] [data-replies-info]"), { html: document.querySelector("[data-harness-info]")?.textContent?.slice(0, 300) });
  check("the first reply lies more than one 50-message page back", MESSAGES.length - MESSAGES.findIndex((x) => x.id === "r1") > 50, MESSAGES.length);
  check("the multi-reply sits before the message it answers second", MESSAGES.findIndex((x) => x.id === "r2") < MESSAGES.findIndex((x) => x.id === "orig"), null);
  check("it links both replies, the multi-reply among them, in chat order",
    texts().length === 2 && /Both look right/.test(texts()[0]) && /river is 28 m/.test(texts()[1]), texts());
  const inView = (id: string) => {
    const el = document.getElementById("m-" + id);
    const feed = el?.closest(".msgs, .scroll, .feed") as HTMLElement | null;
    if (!el) return false;
    const r = el.getBoundingClientRect(), v = (feed ?? document.documentElement).getBoundingClientRect();
    return r.bottom > v.top && r.top < v.bottom;
  };
  check("before the click, the first reply is out of sight", !inView("r1"), null);
  links().find((l) => /river is 28 m/.test(l.textContent || ""))?.click();
  await settle(500);
  const r1 = document.getElementById("m-r1");
  check("clicking the plain reply's link brings that reply into view and flashes it", !!r1 && inView("r1") && r1.classList.contains("flash"), { cls: r1?.className, inView: inView("r1") });

  window.infoRepliesAfter = async () => {
    const post: Check[] = [];
    const pcheck = (name: string, ok: unknown, detail?: unknown) => post.push({ name, ok: !!ok, detail });
    // a new reply arrives: the list follows
    MESSAGES = [...MESSAGES, msg("r3", false, "One more note on the river.", { reply_to: "orig" })];
    changed(); await settle(300);
    pcheck("a reply that arrives later joins the list", texts().length === 3 && /One more note/.test(texts()[2]), texts());
    // a reply taken back (unsent): it leaves the list
    MESSAGES = MESSAGES.filter((x) => x.id !== "r1");
    changed(); await settle(300);
    pcheck("a reply taken back leaves the list", texts().length === 2 && !texts().some((t) => /river is 28 m/.test(t)) && /Both look right/.test(texts()[0]), texts());
    // a message nobody replied to: no Replies section at all
    setInfoOuter?.("f3"); await settle(300);
    pcheck("a message with no replies shows no Replies section", !!document.querySelector("[data-harness-info] .info-sec, [data-harness-info] .kv") && !document.querySelector("[data-harness-info] [data-replies-info]"), null);
    return post;
  };
  window.infoRepliesReady = { platform, checks };
}

run().catch((e) => { window.infoRepliesError = String(e?.stack || e); });
