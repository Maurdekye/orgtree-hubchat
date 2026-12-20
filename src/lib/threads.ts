// Threads in the window (Hubchat 1.6.0, Mail hub 2.7.0; docs/threads.md): what the chat list shows of a contact's
// threads, the draft row "New thread…" opens, and what a thread's status reads. All of it is decided here, in
// functions with no DOM and no store, so tools/threads-list.test.ts, threads-draft.test.ts and threads-status.test.ts
// run them in Node; the components only draw what these return.
//
// ⚠ PURE: no imports but types and ./chatkey.ts, named with its extension: Node's own test runner loads this file
// directly and resolves nothing else.
import type { ChatSummary, Feed, Message, Thread } from "../api";
import { THREAD_NAME_MAX, chatKey, contactOf, isLeftover, slugify, threadOf } from "./chatkey.ts";

// ------------------------------------------------------------------ status

export const THREAD_CLOSED = "Closed";

/** `kind` is the label's class. */
export interface ThreadStatus { text: string; kind: "closed" }

/** What a thread's row and header read beside its name: **Closed** for a closed thread, and nothing for an open
 *  one. There is no Active, Inactive or Active now any more, in the list or in the header (user 2026-12-04
 *  13:34Z, alpha.1: "just remove the whole "active / active now" labels from threads generally, just keep the
 *  "last seen" info"; "doesn't make sense for threads with people"). What the other side reports of a thread
 *  (`listening`, `active_now`) is still received and kept; nothing shows it. The contact's own presence line
 *  ("last seen ...") stays where it was, on the contact. `t` null: no hub of ours holds the thread any more
 *  (history only), which reads as closed. */
/** The boxes that scroll a chat list, as `closest` finds the one around a draft row (ChatList.tsx: a note that
 *  would be cut off under the list's last contact is drawn above its row): `.clist` and `.scroll` in the desktop
 *  and web windows, `.scr-body` on Android (review 2026-12-04, @threads-neon HC-A2-5: Android's was missing, so
 *  the note was cut off there). */
export const DRAFT_NOTE_SCROLLERS = ".clist, .scroll, .scr-body";

/** HOW A SCREEN STACK LEAVES A CLOSED THREAD (Android; review 2026-12-04, @threads-neon HC-A2-6). A closed thread
 *  does not stay on screen: its chat gives way to its contact's main conversation. On a stack that must TAKE THE
 *  THREAD'S PLACE, never go on top of it: with the thread still underneath, Back returned to it, it gave way again,
 *  and the user was held in the main conversation for good.
 *   - `back`: the screen under the thread is already that main conversation, so the thread's screen just goes;
 *   - `replace`: the thread's screen becomes the main conversation's (`stack` is the stack to show);
 *   - `none`: the thread is not the screen on top (it was left meanwhile), so nothing moves. */
export function leaveClosedThread<S extends { s: string; p?: string }>(stack: readonly S[], thread: string, main: S):
  { did: "none" } | { did: "back" } | { did: "replace"; stack: S[] } {
  const top = stack[stack.length - 1], under = stack[stack.length - 2];
  if (!top || top.s !== "conv" || top.p !== thread) return { did: "none" };
  if (under && under.s === "conv" && under.p === main.p) return { did: "back" };
  return { did: "replace", stack: [...stack.slice(0, -1), main] };
}

export function threadStatus(t: Pick<Thread, "open"> | null | undefined): ThreadStatus | null {
  return !t || !t.open ? { text: THREAD_CLOSED, kind: "closed" } : null;
}

/** The thread a chat key names, as this device's hubs know it; undefined when none holds it (or it is a main
 *  conversation). */
export const findThread = (threads: readonly Thread[], key: string): Thread | undefined => threads.find((t) => t.key === key);

/** A chat's name where one line names it: the contact's name, and for a thread its name after a middle dot, as the
 *  core's notification title has it ("Acme · release-notes"). */
export function chatLabel(contactName: string, key: string): string {
  const t = threadOf(key);
  return t ? contactName + " · " + t : contactName;
}

/** The names of the threads this device knows with `contact`, open and closed, in the catalog's order. */
export const threadNames = (threads: readonly Thread[], contact: string): string[] => threads.filter((t) => t.contact === contact).map((t) => t.thread);

// ------------------------------------------------------------- what is said

/** A chat link, a notification or a `@thread:` chip names a thread this device does not have. */
export const THREAD_NOT_HERE = "That thread isn't on this device.";
/** Above the message box of a closed thread: sending stays possible, and the hub reopens the thread for it. */
export const THREAD_CLOSED_NOTE = "This thread is closed. Sending a message reopens it.";
/** In place of the message box of a thread none of our hubs holds any more (its hub was removed): the core's own
 *  refusal words, and what is left. */
export const THREAD_GONE_NOTE = "None of your hubs has this thread any more. Its messages stay on this device, and nothing can be sent in it.";
/** In place of the box of what is left of a removed thread (lib/chatkey.ts `isLeftover`). */
export const THREAD_LEFT_NOTE = "This thread was removed. What is here was never sent, and nothing can be sent from here: copy what you still need into another conversation.";

/** Why "New thread…" is off for a contact, or null when a thread can be made: one of the contact's hubs that this
 *  device has must list the hub feature `threads` (Mail hub 2.7.0). `listed`: this device's hubs that list the
 *  contact (none: the caller says the composer's own "isn't on any of the mail hubs" sentence instead). */
export function newThreadOff(listed: readonly { name: string; features?: readonly string[] | null }[]): string | null {
  if (listed.some((h) => (h.features || []).includes("threads"))) return null;
  const names = listed.map((h) => h.name).filter(Boolean);
  return names.length === 1 ? "Hub " + names[0] + " has no threads yet: it needs Mail hub 2.7.0 or later."
    : "None of the hubs that list this contact has threads yet: they need Mail hub 2.7.0 or later.";
}

/** Why a thread's picture cannot be edited now, or null when at least one connected hub holding the thread
 *  advertises `thread_pictures` (Mail hub 2.9.0+). */
export function threadPictureWhyNot(
  t: Pick<Thread, "hubs"> | null | undefined,
  hubs: readonly { url: string; name: string; state: string; features?: readonly string[] | null }[],
): string | null {
  if (!t || !t.hubs.length) return "None of your hubs has this thread any more.";
  const held = hubs.filter((h) => t.hubs.includes(h.url));
  const connected = held.filter((h) => h.state === "connected");
  if (!connected.length) return "None of your hubs that hold this thread is connected.";
  if (connected.some((h) => (h.features || []).includes("thread_pictures"))) return null;
  const names = connected.map((h) => h.name).filter(Boolean);
  return names.length === 1
    ? "Hub " + names[0] + " doesn't support thread pictures yet (needs Mail hub 2.9.0 or later)."
    : "None of the hubs holding this thread supports thread pictures yet (needs Mail hub 2.9.0 or later).";
}

/** Banner sentence in a thread whose holding hub(s) are all disconnected while Automatic mode offers a move.
 *  `downNames`: display names of the disconnected holding hubs (already resolved via `hubName`). */
export function threadMoveOfferText(downNames: readonly string[], waiting: boolean): string {
  const names = downNames.filter(Boolean);
  const plural = names.length > 1;
  const list = plural
    ? names.slice(0, -1).join(", ") + " and " + names[names.length - 1]
    : names[0] || "";
  if (waiting) {
    return `Messages in this thread wait: ${list || "its hub"} ${plural ? "aren't" : "isn't"} connected.`;
  }
  if (!list) return "This thread's hub isn't connected.";
  return `This thread's ${plural ? "hubs" : "hub"} (${list}) ${plural ? "aren't" : "isn't"} connected.`;
}

/** Effect dependency key for picture fetch hooks: changes whenever any hub's connection
 *  state or support for `feature` changes (for example, a live hub upgrade reprobe that
 *  keeps `state === "connected"`). */
export function pictureHubsKey(
  hubs: readonly { url: string; state: string; features?: readonly string[] | null }[] | null | undefined,
  feature: string,
): string {
  return hubs?.map((h) => h.url + ":" + h.state + ":" + ((h.features || []).includes(feature) ? "1" : "0")).join("|") ?? "";
}

// ---------------------------------------------------------------- the list

export type ChatFilter = "all" | "agents" | "people" | "systems" | "other" | "feeds";

/** A chat as the list draws it: the core's summary, or a made-up one before its first message is here. */
export interface ListChat {
  /** The chat's key: a contact's address, or `<address>/<thread>`. */
  peer: string;
  last: Message | null;
  unread: number;
  unread_coverage?: ChatSummary["unread_coverage"];
  needs_answer: number;
  first_question?: string | null;
}

/** One row of the chat list: a contact (its main conversation) or, indented under it, one of its threads; which of
 *  the two, its key says. A plain chat summary is a row too (what ChatRows was given before threads): everything
 *  added here is optional. */
export interface ListRow extends ListChat {
  /** A thread's row: what this device's hubs say of the thread (null: none holds it any more, history only). */
  thread?: Thread | null;
  /** A thread's row: the thread is closed, or history only. Such a row shows only while something in it waits, it
   *  is the chat on screen, or a search found it. */
  closed?: boolean;
  /** A contact's row whose threads can be folded: whether they are, and how many quiet ones that hides now. */
  fold?: { folded: boolean; hidden: number };
  /** A contact's row: what waits in its main conversation and in all its threads together, every message once
   *  (the collapsed list's badge). The row's own `unread` stays the main conversation's. */
  all?: Pick<ListChat, "unread" | "needs_answer" | "unread_coverage">;
  /** A feed's row (Mail hub feeds, design 5.1): the feed itself; `peer` is its key, `last` null (its last post is
   *  `feed.last`), and `unread` is 0 unless subscribed. */
  feed?: Feed;
  /** A feed's row: another feed row shows the same name, so this one names its hub (design 5.1 "Several hubs"). */
  hubShown?: boolean;
}

export interface ListInput {
  /** The core's chat list, newest first: a summary for each chat this device has messages of. */
  chats: readonly ChatSummary[];
  /** Every thread this device knows, open and closed, with or without messages here. */
  threads: readonly Thread[];
  /** The feeds of this device's list (B1's `Snap.feeds`: listed, or opened here), all hubs. */
  feeds?: readonly Feed[];
  /** The chat on screen (its key), or null. */
  open: string | null;
  /** The contacts whose quiet threads are folded away. */
  folded: ReadonlySet<string>;
  /** The contact a "New thread…" draft row is under: its row shows whatever the filter and the search say. */
  draft?: string | null;
  filter: ChatFilter;
  /** The search box. */
  q: string;
  /** A contact's name as the list shows it. */
  name: (contact: string) => string;
  /** Whether a contact is an agent (an org or a session). */
  agent: (contact: string) => boolean;
  /** Optional 4-way bucket for Mail hub 2.8.0+ client kinds ("agents" | "people" | "systems" | "other").
   *  Falls back to `agent(contact) ? "agents" : "people"` when omitted. */
  category?: (contact: string) => "agents" | "people" | "systems" | "other";
}

export interface ChatList {
  /** In the order they are drawn: each contact's row, then its thread rows. */
  rows: ListRow[];
  /** How many contacts the filter chips count (the search and the filter leave them as they are). */
  counts: { all: number; agents: number; people: number; systems: number; other: number; feeds: number };
}

interface Entry { name: string; key: string; info: Thread | null; chat: ChatSummary | null }
interface Group { contact: string; main: ChatSummary | null; threads: Map<string, Entry>; listed: boolean; rank: number }

const time = (s: string | null | undefined): number => { const t = s ? Date.parse(s) : NaN; return Number.isFinite(t) ? t : 0; };
const blank = (peer: string): ListChat => ({ peer, last: null, unread: 0, needs_answer: 0 });
const byText = (a: string, b: string) => (a < b ? -1 : a > b ? 1 : 0);

/** The chat list's rows (plan, "The list", "Folding", "Counts", "Search"; user 2026-12-03: "a contact's threads are
 *  collapsible, and all threads of a given contact are searchable").
 *
 *  ONLY OPEN THREADS ARE IN THE LIST (user 2026-12-04 13:44Z, alpha.1: "closed threads should just disappear"; "a
 *  thread should only be visible in hubchat if its open"). A closed thread, and one no hub of ours holds any more,
 *  has no row: not while it has unread mail, not while it is the chat on screen, not in a search; and what is in
 *  it is not counted on its contact's row. (This replaces "a closed thread stays while something in it waits" and
 *  "closed ones are searchable".) Its chat still opens by name: "New thread…" with a name that is taken opens that
 *  thread, and sending in it reopens it. The one row that is not an open thread is what is left of a REMOVED
 *  thread: it holds text that was never sent, and hiding it would lose that.
 *
 *  - A contact is in the list when the core lists one of its chats (it has messages here and its DM is not closed
 *    on this device), when one of its chats is on screen, or while its draft row is. Its row is its main
 *    conversation, also when that has no message yet.
 *  - Under it come its open threads. Newest activity first: a thread's newest message, or when it was made while
 *    it has none here.
 *  - Folding a contact hides only its quiet threads: one with unread mail or a waiting question, and the one on
 *    screen, stay.
 *  - Contacts are ordered by their newest activity in any of their chats, as the tray orders them.
 *  - The filter and the name search go by the contact. A search also matches the NAMES of open threads (with or
 *    without messages here, whatever their contact): a thread found shows under its contact though folded. Typed
 *    words match as the name they would become too ("Release notes" finds `release-notes`).
 *
 *  An OPEN thread the catalog names shows with its contact even when the core lists no chat with them (nothing was
 *  ever written: someone just made the thread). The one exception is a contact whose DM was closed on this device
 *  ("Close DM" hides the contact and its threads until mail comes): the catalog says which those are
 *  (`Thread.closed_dm`). */
export function chatList(i: ListInput): ChatList {
  // a thread has a row only while it is open; what is left of a removed thread always has one
  const visible = (t: Entry) => !!t.info?.open || isLeftover(t.name);
  const qq = i.q.trim().toLowerCase();
  const asName = qq ? slugify(qq) : "";
  const found = (thread: string) => !!qq && (thread.includes(qq) || (!!asName && thread.includes(asName)));
  // a feed on screen (its key starts with `#`, which no address has) is one of the feed rows below, never a contact
  const open = i.open && !i.open.startsWith("#") ? i.open : null;
  const onScreen = open ? contactOf(open) : null;

  const groups = new Map<string, Group>();
  const group = (contact: string): Group => {
    let g = groups.get(contact);
    if (!g) groups.set(contact, (g = { contact, main: null, threads: new Map(), listed: false, rank: Infinity }));
    return g;
  };
  const entry = (g: Group, name: string, key: string): Entry => {
    let t = g.threads.get(name);
    if (!t) g.threads.set(name, (t = { name, key, info: null, chat: null }));
    return t;
  };
  i.chats.forEach((c, at) => {
    const g = group(contactOf(c.peer)), t = threadOf(c.peer);
    g.rank = Math.min(g.rank, at);
    // a main conversation lists its contact; a thread's chat does once the thread is known to be open (below)
    if (t === null) { g.main = c; g.listed = true; } else entry(g, t, c.peer).chat = c;
  });
  for (const t of i.threads) {
    const g = group(t.contact);
    entry(g, t.thread, t.key).info = t;
    // an open thread shows with its contact even when no message was ever exchanged with them (a thread someone
    // just made). Only "Close DM" on this device hides a contact, and the core says so (`closed_dm`)
    if (t.open && !t.closed_dm) g.listed = true;
  }
  // a chat the core lists for a thread that has a row lists its contact too (a closed thread's chat does not)
  for (const g of groups.values()) if ([...g.threads.values()].some((t) => !!t.chat && visible(t))) g.listed = true;
  if (open) {
    const g = group(contactOf(open)), t = threadOf(open);
    g.listed = true;
    if (t !== null) entry(g, t, open);
  }
  if (i.draft) group(i.draft).listed = true;

  const counts = { all: 0, agents: 0, people: 0, systems: 0, other: 0, feeds: 0 };
  const shown: { contact: string; rank: number; activity: number; first: boolean; rows: ListRow[] }[] = [];
  for (const g of groups.values()) {
    const bucket = i.category ? i.category(g.contact) : i.agent(g.contact) ? "agents" : "people";
    if (g.listed) { counts.all++; counts[bucket]++; }
    const drafting = g.contact === i.draft;
    const kind = i.filter === "all" || i.filter === bucket;
    const named = !qq || i.name(g.contact).toLowerCase().includes(qq) || g.contact.includes(qq);
    const all = [...g.threads.values()].filter(visible);
    const hits = qq && (kind || drafting) ? all.filter((t) => found(t.name)) : [];
    // the contact's own rows, as the list has them with nothing searched
    const own = drafting || (g.listed && kind && named);
    if (!own && !hits.length) continue;

    const loud = (t: Entry) => (!!t.chat && (t.chat.unread > 0 || t.chat.needs_answer > 0)) || t.key === i.open;
    const folded = i.folded.has(g.contact);
    const base = own ? all : [];
    const rows = [...new Set([...(folded ? base.filter((t) => loud(t) || isLeftover(t.name)) : base), ...hits])];
    const when = (t: Entry) => (t.chat ? time(t.chat.last.created_at) : 0) || time(t.info?.created_at);
    rows.sort((a, b) => when(b) - when(a) || byText(a.name, b.name));

    let activity = g.main ? time(g.main.last.created_at) : 0;
    const sum: NonNullable<ListRow["all"]> = { unread: g.main?.unread || 0, needs_answer: g.main?.needs_answer || 0 };
    const includeCoverage = (chat: ChatSummary | null) => {
      if (chat?.unread_coverage === "incomplete") sum.unread_coverage = "incomplete";
      else if (chat?.unread_coverage === "provisional" && !sum.unread_coverage) sum.unread_coverage = "provisional";
    };
    includeCoverage(g.main);
    for (const t of all) {
      activity = Math.max(activity, t.chat ? time(t.chat.last.created_at) : t.info?.open ? time(t.info.created_at) : 0);
      if (t.chat) { includeCoverage(t.chat); sum.unread += t.chat.unread || 0; sum.needs_answer += t.chat.needs_answer || 0; }
    }
    const head: ListRow = { ...(g.main ?? blank(g.contact)), all: sum };
    if (base.length) head.fold = { folded, hidden: base.filter((t) => !rows.includes(t)).length };
    shown.push({
      contact: g.contact, rank: g.rank, activity,
      // a contact with nothing yet, opened (or given a draft row) just now, leads the list as a new chat always did
      first: activity === 0 && (g.contact === onScreen || drafting),
      rows: [head, ...rows.map((t): ListRow => ({ ...(t.chat ?? blank(t.key)), thread: t.info, closed: !t.info?.open }))],
    });
  }
  // Feeds (Mail hub feeds, design 5.1): a row each, among the contacts, by the feed's sort time, which the core keeps
  // (B1's `Feed.sort_at`): the time of its row's post, like a chat (a subscribed feed's newest; an inspected feed's
  // last one you were shown, so new posts move it only once you have seen them, and an open with nothing new moves
  // nothing: user 2026-12-19 14:23:38Z); the last visit only while no post is known. No unread count, so no dot, unless
  // subscribed. The same name on two feed rows (one slug on two hubs) makes each name its hub.
  const feeds = i.feeds ?? [];
  const label = (f: Feed) => (f.name || "#" + f.slug).toLowerCase();
  const labels = new Map<string, number>();
  for (const f of feeds) labels.set(label(f), (labels.get(label(f)) ?? 0) + 1);
  const qSlug = qq.startsWith("#") ? qq.slice(1) : qq;
  for (const f of feeds) {
    counts.all++; counts.feeds++;
    if (i.filter !== "all" && i.filter !== "feeds") continue;
    if (qq && !(f.name ?? "").toLowerCase().includes(qq) && !f.slug.includes(qSlug) && !(asName && f.slug.includes(asName))) continue;
    const subscribed = f.state === "subscribed";
    shown.push({
      // the feed on screen with nothing yet (K60: confirmed in the create step, not posted to) leads, as a new chat does
      contact: f.key, rank: Infinity, activity: time(f.sort_at), first: time(f.sort_at) === 0 && f.key === i.open,
      rows: [{ peer: f.key, last: null, unread: subscribed ? f.unread : 0, needs_answer: 0, feed: f, hubShown: (labels.get(label(f)) ?? 0) > 1 }],
    });
  }
  shown.sort((a, b) => Number(b.first) - Number(a.first) || b.activity - a.activity || a.rank - b.rank || byText(a.contact, b.contact));
  return { rows: shown.flatMap((s) => s.rows), counts };
}

/** Whether a list row is a feed's (Mail hub feeds). */
export const isFeedRow = (row: { feed?: unknown }): boolean => !!row.feed;

/** Whether a list row is a thread's (indented under its contact) and not a contact's. */
export const isThreadRow = (row: { peer: string }): boolean => !row.peer.startsWith("#") && threadOf(row.peer) !== null;

// ------------------------------------------------------------------ folding

/** Where the folded contacts are kept on this device: a JSON list of addresses, in localStorage. A contact not in
 *  it shows its threads. */
export const FOLD_KEY = "hubchat.threads.folded";

/** The folded contacts, from what was kept; anything that is not a list of addresses is none. */
export function readFolded(saved: string | null | undefined): ReadonlySet<string> {
  try {
    const list: unknown = JSON.parse(saved || "[]");
    return new Set(Array.isArray(list) ? list.filter((a): a is string => typeof a === "string" && !!a) : []);
  } catch { return new Set(); }
}
/** What is kept for them. */
export const writeFolded = (folded: ReadonlySet<string>): string => JSON.stringify([...folded].sort());
/** Fold (or unfold) one contact: the SAME set when that changes nothing. */
export function setFolded(folded: ReadonlySet<string>, contact: string, on: boolean): ReadonlySet<string> {
  if (folded.has(contact) === on) return folded;
  const next = new Set(folded);
  if (on) next.add(contact); else next.delete(contact);
  return next;
}

// ------------------------------------------------------------ the draft row

/** The draft row "New thread…" puts under a contact (user 2026-12-03 19:59Z: "the new thread appears inline in the
 *  threads list (indented below the contact's entry) with a place to enter a name for it as an unfinished draft.
 *  entering a name and clicking checkmark or hitting enter creates the thread"). Nothing goes to a hub before that. */
export interface ThreadDraft {
  contact: string;
  /** What was typed. */
  text: string;
  /** A hub is being asked: the field waits. */
  busy: boolean;
  /** Why nothing was made (a hub's refusal, no name), said under the field until the name is edited. */
  error: string | null;
  /** The hub's own word that a thread of this name is there with this contact, when this device had not heard of
   *  it: the row offers to open or reopen it. */
  exists: { thread: string; open: boolean; of?: string } | null;
}

/** What happens to the draft row. `asking`, `refused`, `exists` and `done` come from `submitDraft` and
 *  the hub's answer and name the draft they are about: one that was discarded or replaced meanwhile ignores them. */
export type DraftEvent =
  | { type: "start"; contact: string }
  | { type: "input"; text: string }
  | { type: "escape" }
  | { type: "blur" }
  /** A click, a tap or the keyboard took the cursor out of the draft row, to somewhere else in the window. */
  | { type: "outside" }
  | { type: "discard" }
  | { type: "asking"; contact: string }
  | { type: "refused"; contact: string; reason: string }
  /** `of`: which conversation that thread is (`Thread.of`), when it is known: a Reopen offered for it is for
   *  that one, never for a thread that takes the name later. */
  | { type: "exists"; contact: string; thread: string; open: boolean; of?: string }
  | { type: "done"; contact: string };

/** The draft row's state after an event. Escape discards it, and so does going elsewhere in the window (`outside`:
 *  a click or a tap off the row; user 2026-12-04 13:05Z: "clikcing off of pressing esc already closes it"), with or
 *  without text. `blur` is the field losing the cursor for any other reason (the whole window went to the
 *  background): an EMPTY draft goes, one with text stays. While a hub is asked nothing changes it. "New thread…"
 *  again on the same contact keeps what was typed. */
export function draftReduce(s: ThreadDraft | null, e: DraftEvent): ThreadDraft | null {
  if (e.type === "start") return s && s.contact === e.contact ? s : { contact: e.contact, text: "", busy: false, error: null, exists: null };
  if (!s) return null;
  switch (e.type) {
    case "input": return s.busy ? s : { ...s, text: e.text, error: null, exists: null };
    case "escape": case "discard": case "outside": return s.busy ? s : null;
    case "blur": return !s.busy && !s.text.trim() ? null : s;
    case "asking": return e.contact === s.contact ? { ...s, busy: true, error: null, exists: null } : s;
    case "refused": return e.contact === s.contact ? { ...s, busy: false, error: e.reason } : s;
    case "exists": return e.contact === s.contact ? { ...s, busy: false, error: null, exists: { thread: e.thread, open: e.open, ...(e.of !== undefined ? { of: e.of } : {}) } } : s;
    case "done": return e.contact === s.contact ? null : s;
  }
}

/** A key pressed in the draft row's field: Enter asks for the thread (as the row's checkmark does), Escape discards
 *  the row, any other key is the field's own. An Enter that ends an IME composition is the composition's. */
export function draftKey(key: string, composing = false): "submit" | "escape" | null {
  if (composing) return null;
  return key === "Enter" ? "submit" : key === "Escape" ? "escape" : null;
}

/** The rule of a thread's name. Not a standing line under the field: it shows only while what was typed holds
 *  something a name cannot have (user 2026-12-04 12:47Z, alpha.1: "remove this text on thread creation, only show
 *  an annotation that renders overtop when an invalid character is entered"). */
export const DRAFT_HINT = "Lowercase letters, numbers and “-”, up to " + THREAD_NAME_MAX + " characters.";
export const DRAFT_EMPTY = "Type a name for the thread.";
export const DRAFT_UNUSABLE = "Nothing of this name can be kept. Use letters a–z or numbers.";
export const DRAFT_ASKING = "Making the thread…";

export interface DraftView {
  /** The name the thread will get from what was typed; "" when nothing of it can be kept. */
  name: string;
  /** The line under the field. */
  note: string;
  /** That line is a complaint: the field shows it, as Onboarding's id field does. */
  bad: boolean;
  /** A thread of that name is there with this contact already: Enter opens it, nothing is made and nothing is said
   *  about it; the row's button shows an arrow in place of the checkmark (user 2026-12-04 13:26Z: "remove this
   *  annotation when naming an existing thread, and when attempting to create a thread with said existing name,
   *  just open the existing thread. and change the checkmark to an arrow (to denote "open")"). */
  exists: { thread: string; key: string; open: boolean; of?: string } | null;
  /** Enter and the row's button do something now: make the thread, or open the one that is there. */
  can: boolean;
}

/** What the draft row shows for what was typed, as it is typed: the name the thread will get when that differs
 *  from what was typed, that nothing of it can be kept, or that the name is taken with this contact (among the
 *  threads this device knows, open and closed, or by a hub's own word). */
export function draftView(d: ThreadDraft, threads: readonly Thread[]): DraftView {
  const typed = d.text.trim(), name = slugify(d.text);
  const known = name ? threads.find((t) => t.contact === d.contact && t.thread === name) : undefined;
  // (with the conversation it is, when known: from the list, else as the hub's answer gave it)
  const withOf = (of: string | undefined) => (of !== undefined ? { of } : {});
  const exists = known ? { thread: name, key: known.key, open: known.open, ...withOf(known.of) }
    : name && d.exists?.thread === name ? { thread: name, key: chatKey(d.contact, name), open: d.exists.open, ...withOf(d.exists.of) } : null;
  const can = !d.busy && !!name;
  if (d.busy) return { name, note: DRAFT_ASKING, bad: false, exists, can };
  if (d.error) return { name, note: d.error, bad: true, exists, can };
  // a name that is taken says nothing: Enter opens that thread
  if (exists) return { name, note: "", bad: false, exists, can };
  // nothing typed, or a name typed as it will be made: nothing is said
  if (!typed) return { name, note: "", bad: false, exists, can };
  if (!name) return { name, note: DRAFT_UNUSABLE, bad: true, exists, can };
  // something in it cannot be part of a name: the rule, and the name it will get
  return { name, note: name === typed ? "" : DRAFT_HINT + " It will be named " + name + ".", bad: false, exists, can };
}

/** What Enter, or the checkmark, came to. */
export type DraftResult =
  /** No name, or none that can be kept: no hub was asked. */
  | { did: "nothing" }
  /** The thread was made, or one of that name was there already: the draft row goes and this chat opens. */
  | { did: "open"; key: string }
  /** A hub said no (or none could be asked): the draft stays, with the reason. */
  | { did: "refused"; reason: string };

/** An error from the core is a string; anything else is stringified (lib/native.ts `errText`, which this file may
 *  not import). */
const why = (e: unknown): string => (typeof e === "string" ? e : e instanceof Error ? e.message : String(e));

/** Enter or the row's button. An empty or unusable name asks no hub. A name this device already knows with the
 *  contact makes nothing: that thread's chat opens, and when the thread is CLOSED it is reopened first, for both
 *  sides (user 2026-12-04 13:58Z: "the initial reopen after entering the threads name should open it immediately;
 *  if its visible on hubchat, its open, if its not open, it isnt visible"). `reopen` is the core's
 *  `setThreadOpen(.., true)` for exactly that conversation (`of`), never for a thread that takes the name
 *  meanwhile. Otherwise `create` (the core's `createThread`) is asked once: the thread it made opens, and so does
 *  the one it says was there already (`existed`), reopened first when it is closed. A refusal, of the create or of
 *  the reopen, keeps the draft with the reason. `tell` gets what the row is to show. */
export async function submitDraft(
  d: ThreadDraft,
  threads: readonly Thread[],
  create: (contact: string, thread: string) => Promise<{ thread: Thread; existed: boolean }>,
  tell: (e: DraftEvent) => void,
  reopen: (contact: string, thread: string, of?: string) => Promise<void>,
): Promise<DraftResult> {
  if (d.busy) return { did: "nothing" };
  const v = draftView(d, threads), contact = d.contact;
  if (!v.name) {
    tell({ type: "refused", contact, reason: d.text.trim() ? DRAFT_UNUSABLE : DRAFT_EMPTY });
    return { did: "nothing" };
  }
  if (v.exists) {
    if (!v.exists.open) {
      // closed: reopened before it opens, so nothing that shows is closed
      tell({ type: "asking", contact });
      try { await reopen(contact, v.exists.thread, v.exists.of); }
      catch (e) {
        const reason = why(e);
        tell({ type: "refused", contact, reason });
        return { did: "refused", reason };
      }
    }
    tell({ type: "done", contact });
    return { did: "open", key: v.exists.key };
  }
  tell({ type: "asking", contact });
  try {
    const r = await create(contact, v.name);
    // made now, or there already (this device had not heard of it): either way that thread opens, reopened first
    // when the one that was there is closed
    if (r.existed && !r.thread.open) await reopen(contact, r.thread.thread, r.thread.of);
    tell({ type: "done", contact });
    return { did: "open", key: r.thread.key };
  } catch (e) {
    const reason = why(e);
    tell({ type: "refused", contact, reason });
    return { did: "refused", reason };
  }
}

/** The OPEN threads of a contact that messages can be forwarded into, by name; with `q`, the ones it names (typed
 *  words match as the name they would become too, as the chat list's search does). */
export function forwardThreads(contact: string, threads: Thread[], q: string): Thread[] {
  const asName = q ? slugify(q) : "";
  return threads.filter((t) => t.contact === contact && t.open && !isLeftover(t.thread) && (!q || t.thread.includes(q) || (!!asName && t.thread.includes(asName))))
    .sort((a, b) => (a.thread < b.thread ? -1 : a.thread > b.thread ? 1 : 0));
}

/** The hubs a thread's message can go through: those of `hubs` that hold the thread (`held`, `Thread.hubs`), and
 *  among them the one the core says the next message takes (`via`: the hub the chat is pinned to, also while a
 *  message waits for it, else `SendRoute.next`), if it holds the thread. The
 *  size limit a thread's chat shows is one of these hubs', never another hub of the contact's. */
export function heldHubs<H extends { url: string }>(hubs: readonly H[], held: readonly string[], via?: string | null): { hubs: H[]; next: H | undefined } {
  const mine = hubs.filter((h) => held.includes(h.url));
  return { hubs: mine, next: via ? mine.find((h) => h.url === via) : undefined };
}
