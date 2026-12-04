// Threads in the window (Hubchat 1.6.0, Mail hub 2.7.0; docs/threads.md): what the chat list shows of a contact's
// threads, the draft row "New thread…" opens, and what a thread's status reads. All of it is decided here, in
// functions with no DOM and no store, so tools/threads-list.test.ts, threads-draft.test.ts and threads-status.test.ts
// run them in Node; the components only draw what these return.
//
// ⚠ PURE: no imports but types and ./chatkey.ts, named with its extension: Node's own test runner loads this file
// directly and resolves nothing else.
import type { ChatSummary, Message, Thread } from "../api";
import { THREAD_NAME_MAX, chatKey, contactOf, isLeftover, slugify, threadOf } from "./chatkey.ts";

// ------------------------------------------------------------------ status

export const THREAD_ACTIVE = "Active";
export const THREAD_INACTIVE = "Inactive";
export const THREAD_ACTIVE_NOW = "Active now";
export const THREAD_INACTIVE_NOW = "Inactive · active now";
export const THREAD_CLOSED = "Closed";

/** `kind` is the label's class: `now` for a turn that runs. */
export interface ThreadStatus { text: string; kind: "active" | "inactive" | "now" | "closed" }

/** What a thread's row and header read beside its name (plan 4.5). Closed: only that, and no status. Open: Active
 *  while the other side takes a new message in it and Inactive while it does not, when it says so at all (an org on
 *  Orgtree 4.9; a person and an org that reports nothing have no word); "Active now" in place of Active while its
 *  agent is in a turn, and "Inactive · active now" for a turn still running on a thread that no longer listens.
 *  `t` null: no hub of ours holds the thread any more (history only), which reads as closed. The contact's presence
 *  dot is not this: it stays on the contact. */
export function threadStatus(t: Pick<Thread, "open" | "listening" | "active_now"> | null | undefined): ThreadStatus | null {
  if (!t || !t.open) return { text: THREAD_CLOSED, kind: "closed" };
  if (t.listening === true) return t.active_now ? { text: THREAD_ACTIVE_NOW, kind: "now" } : { text: THREAD_ACTIVE, kind: "active" };
  if (t.listening === false) return t.active_now ? { text: THREAD_INACTIVE_NOW, kind: "now" } : { text: THREAD_INACTIVE, kind: "inactive" };
  return null;
}

/** What a thread's ROW in the chat list reads beside its name (user 2026-12-04 12:48Z, alpha.1: "remove the
 *  "active" and "active now" annotations from the thread in the chats list, keep them only in the thread's
 *  header"). Closed and Inactive stay: they say why a thread is quiet. A turn that still runs on a thread that
 *  no longer listens reads Inactive here, with its "active now" left to the header. */
export function rowStatus(t: Pick<Thread, "open" | "listening" | "active_now"> | null | undefined): ThreadStatus | null {
  const st = threadStatus(t);
  if (!st || st.kind === "closed" || st.kind === "inactive") return st;
  return t?.listening === false ? { text: THREAD_INACTIVE, kind: "inactive" } : null;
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

// ---------------------------------------------------------------- the list

export type ChatFilter = "all" | "agents" | "people";

/** A chat as the list draws it: the core's summary, or a made-up one before its first message is here. */
export interface ListChat {
  /** The chat's key: a contact's address, or `<address>/<thread>`. */
  peer: string;
  last: Message | null;
  unread: number;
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
  all?: { unread: number; needs_answer: number };
}

export interface ListInput {
  /** The core's chat list, newest first: a summary for each chat this device has messages of. */
  chats: readonly ChatSummary[];
  /** Every thread this device knows, open and closed, with or without messages here. */
  threads: readonly Thread[];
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
}

export interface ChatList {
  /** In the order they are drawn: each contact's row, then its thread rows. */
  rows: ListRow[];
  /** How many contacts the filter chips count (the search and the filter leave them as they are). */
  counts: { all: number; agents: number; people: number };
}

interface Entry { name: string; key: string; info: Thread | null; chat: ChatSummary | null }
interface Group { contact: string; main: ChatSummary | null; threads: Map<string, Entry>; listed: boolean; rank: number }

const time = (s: string | null | undefined): number => { const t = s ? Date.parse(s) : NaN; return Number.isFinite(t) ? t : 0; };
const blank = (peer: string): ListChat => ({ peer, last: null, unread: 0, needs_answer: 0 });
const byText = (a: string, b: string) => (a < b ? -1 : a > b ? 1 : 0);

/** The chat list's rows (plan, "The list", "Folding", "Counts", "Search"; user 2026-12-03: "a contact's threads are
 *  collapsible, and all threads of a given contact are searchable (incl. closed ones)").
 *
 *  - A contact is in the list when the core lists one of its chats (it has messages here and its DM is not closed
 *    on this device), when one of its chats is on screen, or while its draft row is. Its row is its main
 *    conversation, also when that has no message yet.
 *  - Under it come its threads: every open one, and a closed one (or one no hub holds any more) only while it has
 *    unread mail or a waiting question, or is the chat on screen. Newest activity first: a thread's newest message,
 *    or when it was made while it has none here.
 *  - Folding a contact hides only its quiet threads: one with unread mail or a waiting question, and the one on
 *    screen, stay.
 *  - Contacts are ordered by their newest activity in any of their chats, as the tray orders them.
 *  - The filter and the name search go by the contact. A search also matches thread NAMES, of every thread this
 *    device knows (open and closed, with or without messages here, whatever its contact): a thread found shows
 *    under its contact though folded or closed. Typed words match as the name they would become too ("Release
 *    notes" finds `release-notes`).
 *
 *  An OPEN thread the catalog names shows with its contact even when the core lists no chat with them (nothing was
 *  ever written: someone just made the thread). The one exception is a contact whose DM was closed on this device
 *  ("Close DM" hides the contact and its threads until mail comes): the catalog says which those are
 *  (`Thread.closed_dm`). A closed thread with no chat still shows only in a search. */
export function chatList(i: ListInput): ChatList {
  const qq = i.q.trim().toLowerCase();
  const asName = qq ? slugify(qq) : "";
  const found = (thread: string) => !!qq && (thread.includes(qq) || (!!asName && thread.includes(asName)));
  const onScreen = i.open ? contactOf(i.open) : null;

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
    g.listed = true;
    g.rank = Math.min(g.rank, at);
    if (t === null) g.main = c; else entry(g, t, c.peer).chat = c;
  });
  for (const t of i.threads) {
    const g = group(t.contact);
    entry(g, t.thread, t.key).info = t;
    // an open thread shows with its contact even when no message was ever exchanged with them (a thread someone
    // just made). Only "Close DM" on this device hides a contact, and the core says so (`closed_dm`)
    if (t.open && !t.closed_dm) g.listed = true;
  }
  if (i.open) {
    const g = group(contactOf(i.open)), t = threadOf(i.open);
    g.listed = true;
    if (t !== null) entry(g, t, i.open);
  }
  if (i.draft) group(i.draft).listed = true;

  const counts = { all: 0, agents: 0, people: 0 };
  const shown: { contact: string; rank: number; activity: number; first: boolean; rows: ListRow[] }[] = [];
  for (const g of groups.values()) {
    const agent = i.agent(g.contact);
    if (g.listed) { counts.all++; if (agent) counts.agents++; else counts.people++; }
    const drafting = g.contact === i.draft;
    const kind = i.filter === "all" || (i.filter === "agents") === agent;
    const named = !qq || i.name(g.contact).toLowerCase().includes(qq) || g.contact.includes(qq);
    const all = [...g.threads.values()];
    const hits = qq && (kind || drafting) ? all.filter((t) => found(t.name)) : [];
    // the contact's own rows, as the list has them with nothing searched
    const own = drafting || (g.listed && kind && named);
    if (!own && !hits.length) continue;

    const loud = (t: Entry) => (!!t.chat && (t.chat.unread > 0 || t.chat.needs_answer > 0)) || t.key === i.open;
    // what is left of a removed thread always stays: it holds text that was never sent
    const stays = (t: Entry) => !!t.info?.open || loud(t) || isLeftover(t.name);
    const folded = i.folded.has(g.contact);
    const base = own ? all.filter(stays) : [];
    const rows = [...new Set([...(folded ? base.filter((t) => loud(t) || isLeftover(t.name)) : base), ...hits])];
    const when = (t: Entry) => (t.chat ? time(t.chat.last.created_at) : 0) || time(t.info?.created_at);
    rows.sort((a, b) => when(b) - when(a) || byText(a.name, b.name));

    let activity = g.main ? time(g.main.last.created_at) : 0;
    const sum = { unread: g.main?.unread || 0, needs_answer: g.main?.needs_answer || 0 };
    for (const t of all) {
      activity = Math.max(activity, t.chat ? time(t.chat.last.created_at) : t.info?.open ? time(t.info.created_at) : 0);
      if (t.chat) { sum.unread += t.chat.unread || 0; sum.needs_answer += t.chat.needs_answer || 0; }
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
  shown.sort((a, b) => Number(b.first) - Number(a.first) || b.activity - a.activity || a.rank - b.rank || byText(a.contact, b.contact));
  return { rows: shown.flatMap((s) => s.rows), counts };
}

/** Whether a list row is a thread's (indented under its contact) and not a contact's. */
export const isThreadRow = (row: { peer: string }): boolean => threadOf(row.peer) !== null;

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
 *  `openExisting` and name the draft they are about: one that was discarded or replaced meanwhile ignores them. */
export type DraftEvent =
  | { type: "start"; contact: string }
  | { type: "input"; text: string }
  | { type: "escape" }
  | { type: "blur" }
  | { type: "discard" }
  | { type: "asking"; contact: string }
  | { type: "refused"; contact: string; reason: string }
  /** `of`: which conversation that thread is (`Thread.of`), when it is known: a Reopen offered for it is for
   *  that one, never for a thread that takes the name later. */
  | { type: "exists"; contact: string; thread: string; open: boolean; of?: string }
  | { type: "done"; contact: string };

/** The draft row's state after an event. Escape and the row's × discard it; leaving an EMPTY field discards it,
 *  leaving one with text keeps it (an unfinished draft); while a hub is asked nothing changes it. "New thread…"
 *  again on the same contact keeps what was typed. */
export function draftReduce(s: ThreadDraft | null, e: DraftEvent): ThreadDraft | null {
  if (e.type === "start") return s && s.contact === e.contact ? s : { contact: e.contact, text: "", busy: false, error: null, exists: null };
  if (!s) return null;
  switch (e.type) {
    case "input": return s.busy ? s : { ...s, text: e.text, error: null, exists: null };
    case "escape": case "discard": return s.busy ? s : null;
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
  /** A thread of that name is there with this contact already: the row offers Open, or Reopen when it is closed. */
  exists: { thread: string; key: string; open: boolean; of?: string } | null;
  /** Enter and the checkmark would ask a hub now. */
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
  const can = !d.busy && !!name && !exists;
  if (d.busy) return { name, note: DRAFT_ASKING, bad: false, exists, can };
  if (d.error) return { name, note: d.error, bad: true, exists, can };
  if (exists) return { name, note: "A thread named " + name + (exists.open ? " already exists." : " exists and is closed."), bad: false, exists, can };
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
  /** A thread of that name is there with this contact: nothing was made, the row offers it. */
  | { did: "exists"; key: string; open: boolean }
  /** The thread was made (or, from `openExisting`, is open): the draft row goes and this chat opens. */
  | { did: "open"; key: string }
  /** A hub said no (or none could be asked): the draft stays, with the reason. */
  | { did: "refused"; reason: string };

/** An error from the core is a string; anything else is stringified (lib/native.ts `errText`, which this file may
 *  not import). */
const why = (e: unknown): string => (typeof e === "string" ? e : e instanceof Error ? e.message : String(e));

/** Enter or the checkmark on the draft row. An empty or unusable name asks no hub; neither does a name this device
 *  already knows with the contact. Otherwise `create` (the core's `createThread`) is asked once: its `existed`
 *  offers the thread instead, its refusal keeps the draft with the reason. `tell` gets what the row is to show. */
export async function submitDraft(
  d: ThreadDraft,
  threads: readonly Thread[],
  create: (contact: string, thread: string) => Promise<{ thread: Thread; existed: boolean }>,
  tell: (e: DraftEvent) => void,
): Promise<DraftResult> {
  if (d.busy) return { did: "nothing" };
  const v = draftView(d, threads), contact = d.contact;
  if (!v.name) {
    tell({ type: "refused", contact, reason: d.text.trim() ? DRAFT_UNUSABLE : DRAFT_EMPTY });
    return { did: "nothing" };
  }
  if (v.exists) {
    tell({ type: "exists", contact, thread: v.exists.thread, open: v.exists.open, ...(v.exists.of !== undefined ? { of: v.exists.of } : {}) });
    return { did: "exists", key: v.exists.key, open: v.exists.open };
  }
  tell({ type: "asking", contact });
  try {
    const r = await create(contact, v.name);
    if (r.existed) {
      tell({ type: "exists", contact, thread: r.thread.thread, open: r.thread.open, ...(r.thread.of !== undefined ? { of: r.thread.of } : {}) });
      return { did: "exists", key: r.thread.key, open: r.thread.open };
    }
    tell({ type: "done", contact });
    return { did: "open", key: r.thread.key };
  } catch (e) {
    const reason = why(e);
    tell({ type: "refused", contact, reason });
    return { did: "refused", reason };
  }
}

/** The draft row's Open or Reopen, for a name that is taken: an open thread opens as it is; a closed one is
 *  reopened first, for both sides (`setOpen` is the core's `setThreadOpen`), and a refusal keeps the draft. */
export async function openExisting(
  d: ThreadDraft,
  exists: { thread: string; key: string; open: boolean },
  setOpen: (contact: string, thread: string, open: boolean) => Promise<void>,
  tell: (e: DraftEvent) => void,
): Promise<DraftResult> {
  if (d.busy) return { did: "nothing" };
  const contact = d.contact;
  if (!exists.open) {
    tell({ type: "asking", contact });
    try { await setOpen(contact, exists.thread, true); }
    catch (e) {
      const reason = why(e);
      tell({ type: "refused", contact, reason });
      return { did: "refused", reason };
    }
  }
  tell({ type: "done", contact });
  return { did: "open", key: exists.key };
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
