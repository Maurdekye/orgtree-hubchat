// The UI's data layer: one small external store holding what the core reports
// (state, chat list, directory) plus in-memory transfer progress. It loads
// once and re-reads only what an `hc` event says changed; transfer progress
// is kept apart so a progress tick re-renders only the file card it concerns.
import { useCallback, useEffect, useMemo, useRef, useState, useSyncExternalStore } from "react";
import { typingTracker } from "./typing";
export { TYPING_WINDOW_MS } from "./typing";
import { draftAnswersFromMessage, forgetDraftAnswers, holdsAnswers, replaceDraftAnswers } from "./answers";
import { forgetSketches } from "./sketch";
import { api, type ChatSummary, type Contact, type Feed, type FeedTimeline, type HcEvent, type HubStatus, type Message, type NewOutgoing, type OlderPage, type SendRoute, type State, type Thread, type TransferView } from "../api";
import {
  beginSendDraftCaptures,
  clearAllOutgoingDraftCaptures,
  clearFailedDraftCaptures,
  completeSendDraftCaptures,
  failSendDraftCaptures,
  flushDraftCaptureSync,
} from "./photo";
import { errText } from "./native";
import { shownThread, threadOf } from "./chatkey";
import { toast } from "./toast";
import { focusGained, joinRead, mergeWindow, missesOne, readPlan, readRange, reuseSame, sameRows, WINDOW } from "./chatwindow";
import { Outgoing, withLocal } from "./outgoing";

export interface Snap {
  ready: boolean;
  /** Set when the core could not be read at all. */
  error: string | null;
  state: State | null;
  chats: ChatSummary[];
  directory: Contact[];
  /** address -> contact, rebuilt with the directory. */
  byAddr: Map<string, Contact>;
  /** Onboarding stays up until its last step, even after the identity exists. */
  onboarding: boolean;
  /** Drafts typed this session (chat-list "Draft:" previews). */
  drafts: Record<string, string>;
  /** The chat list has loaded once for this identity (`chats` is real). */
  chatsReady: boolean;
  /** Every thread this device knows (Mail hub 2.7.0; docs/threads.md): open and closed, merged over the hubs that
   *  hold it. The SAME list until a re-read finds something changed (`refreshThreads`). */
  threads: Thread[];
  /** `threads` has loaded once for this identity: only then does a thread's chat key that is not in it mean a thread
   *  none of our hubs holds any more (history only), and not one that has not been read yet. */
  threadsReady: boolean;
  /** Every feed in this device's list (Mail hub 2.11.0 feeds; team model feeds-data-model.md rev 2), all hubs. The SAME
   *  list until a re-read finds something changed (`refreshFeeds`). */
  feeds: Feed[];
  /** `feeds` has loaded once for this identity. */
  feedsReady: boolean;
}

let snap: Snap = { ready: false, error: null, state: null, chats: [], directory: [], byAddr: new Map(), onboarding: false, drafts: {}, chatsReady: false, threads: [], threadsReady: false, feeds: [], feedsReady: false };
const subs = new Set<() => void>();
function set(p: Partial<Snap>) { snap = { ...snap, ...p }; subs.forEach((f) => f()); }
const subscribe = (f: () => void) => { subs.add(f); return () => { subs.delete(f); }; };

export const getSnap = () => snap;
/** Every change, outside React (lib/tailnet.ts watches the hubs). */
export const subscribeSnap = subscribe;
export function useSnap(): Snap { return useSyncExternalStore(subscribe, getSnap); }

// ------------------------------------------------------------------ loads
// Most hub events change nothing in most of these lists, and whatever reads the store draws itself again when it
// changes: a re-read that brings the same keeps the objects it had, and says nothing when all of them are the same.
const same = (a: unknown, b: unknown) => a === b || JSON.stringify(a) === JSON.stringify(b);
/** `fresh`, with every row that says what it said before kept as the object already shown; the list itself when all do. */
export function keepSame<T>(shown: T[], fresh: T[], key: (row: T) => string): T[] {
  const old = new Map(shown.map((r) => [key(r), r]));
  const rows = fresh.map((r) => { const was = old.get(key(r)); return was !== undefined && same(was, r) ? was : r; });
  return rows.length === shown.length && rows.every((r, i) => r === shown[i]) ? shown : rows;
}

const rereadSubs = new Set<() => void>();
const reread = () => rereadSubs.forEach((f) => f());
/** An answer of the core about something the lists don't show, asked again after every re-read of the state or the
 *  contacts, also one that brought the same: a contact's status on ONE of our hubs, or our own lockdown, comes with
 *  those events and may leave the lists as they were. The same answer keeps its object, so nothing is drawn again.
 *  `about` and `also`: asked at once when they change. Null until the first answer; a failed ask
 *  keeps the last one. */
export function useAsked<T>(about: string, ask: () => Promise<T>, also: unknown = null): T | null {
  const [r, setR] = useState<{ about: string; answer: T } | null>(null);
  const had = useRef(r);
  const asking = useRef(ask);
  asking.current = ask;
  useEffect(() => {
    let last = 0;
    const again = () => {
      const n = ++last;
      asking.current().then((answer) => {
        if (n !== last || (had.current?.about === about && same(had.current.answer, answer))) return;
        setR(had.current = { about, answer });
      },
        (e) => console.warn(about, e));
    };
    again();
    rereadSubs.add(again);
    return () => { last = -1; rereadSubs.delete(again); };
  }, [about, also]);
  return r?.about === about ? r.answer : null;
}

export async function refreshState(): Promise<void> {
  try {
    const state = await api.state();
    reread();
    if (snap.error === null && same(state, snap.state)) return;
    set({ state, error: null });
  } catch (e) { set({ error: errText(e) }); }
}
export async function refreshChats(): Promise<void> {
  if (!snap.state?.me) return;
  try {
    const chats = keepSame(snap.chats, await api.chats(), (c) => c.peer);
    if (!snap.chatsReady || chats !== snap.chats) set({ chats, chatsReady: true });
  } catch (e) { console.warn("hc_chats", e); }
  void releaseGone();
}
/** A thread went: what this window still shows for it as a local row, and the core now keeps under what is left of
 *  that thread, is shown there and not under a thread that took the name (known issue 6; lib/outgoing.ts
 *  `dropMoved`). Asked whenever the threads or the chats were read again; with no such row it asks the core nothing.
 *  The core keeps a row when it holds that message under another chat, or, for a send it rejected (never stored),
 *  when what is left of the thread holds a message of ours with the same text: the draft saved before the send,
 *  which the core parks there when it dissolves the thread (`store_threads.rs dissolve`). */
function releaseGone(): Promise<string[]> {
  if (!snap.threadsReady) return Promise.resolve([]);
  const threads = snap.threads;
  return outgoing.dropMoved(
    (m) => !!m.of && !!threadOf(m.peer) && threads.find((t) => t.key === m.peer)?.of !== m.of,
    async (m) => {
      const stored = await api.message(m.id);
      if (stored) return stored.peer !== m.peer;
      const left = m.peer + "~";
      for (const c of await api.chats()) {
        if (!c.peer.startsWith(left)) continue;
        if ((await api.chat(c.peer, { limit: 50 })).some((x) => x.outgoing && x.body === m.body)) return true;
      }
      return false;
    },
  ).then((went) => {
    for (const id of went) void clearFailedDraftCaptures(id, syncDraftCaptures);
    return went;
  });
}
export async function refreshDirectory(): Promise<void> {
  if (!snap.state?.me) return;
  try {
    const directory = keepSame(snap.directory, await api.directory(), (c) => c.address);
    reread();
    if (directory === snap.directory) return;
    set({ directory, byAddr: new Map(directory.map((c) => [c.address, c])) });
  } catch (e) { console.warn("hc_directory", e); }
}
/** The threads (docs/threads.md). A re-read that found nothing changed keeps the list it had: the chat list, a
 *  thread's header and every message row with a `@thread:` chip are built from it, and a hub event re-reads it. */
export async function refreshThreads(): Promise<void> {
  if (!snap.state?.me) return;
  try {
    const threads = await api.threads();
    if (snap.threadsReady && JSON.stringify(threads) === JSON.stringify(snap.threads)) return;
    set({ threads, threadsReady: true });
    void releaseGone();
  } catch (e) { console.warn("hc_threads", e); }
}
/** The feeds (feeds-data-model.md). A re-read that found nothing changed keeps the list it had. */
export async function refreshFeeds(): Promise<void> {
  if (!snap.state?.me) return;
  try {
    const feeds = await api.feeds();
    if (snap.feedsReady && JSON.stringify(feeds) === JSON.stringify(snap.feeds)) return;
    set({ feeds, feedsReady: true });
  } catch (e) { console.warn("hc_feeds", e); }
}
export async function refreshAll(): Promise<void> {
  await refreshState();
  await Promise.all([refreshChats(), refreshDirectory(), refreshTransfers(), refreshThreads(), refreshFeeds()]);
}

/** Coalesce bursts of events into one re-read per kind. */
const pending = { state: false, chats: false, dir: false, transfers: false, threads: false, feeds: false };
let timer: ReturnType<typeof setTimeout> | null = null;
function schedule(k: keyof typeof pending) {
  pending[k] = true;
  if (timer) return;
  timer = setTimeout(() => {
    timer = null;
    const p = { ...pending }; pending.state = pending.chats = pending.dir = pending.transfers = pending.threads = pending.feeds = false;
    if (p.state) void refreshState();
    if (p.chats) void refreshChats();
    if (p.dir) void refreshDirectory();
    if (p.transfers) void refreshTransfers();
    if (p.threads) void refreshThreads();
    if (p.feeds) void refreshFeeds();
  }, 40);
}

// ------------------------------------------------------- per-chat changes
const chatSubs = new Map<string, Set<(full: boolean) => void>>();
const dropSubs = new Map<string, Set<(id: string) => void>>();
/** `f(full)`: `full` when rows may have joined anywhere in the chat, not only
 *  among its newest (a hub connected later filled it in). */
export function onChatChange(peer: string, f: (full: boolean) => void): () => void {
  let s = chatSubs.get(peer); if (!s) chatSubs.set(peer, (s = new Set()));
  s.add(f);
  return () => { s!.delete(f); };
}
function onDropMessage(peer: string, f: (id: string) => void): () => void {
  let s = dropSubs.get(peer); if (!s) dropSubs.set(peer, (s = new Set()));
  s.add(f);
  return () => { s!.delete(f); };
}
/** Immediately drop an unsent message from any mounted timeline for `peer`
 *  before restoring its question picks into the composer (avoids a 1-frame
 *  `isSettled` race while `api.chat` re-reads). */
export function dropMessageLocal(peer: string, id: string) {
  dropSubs.get(peer)?.forEach((f) => f(id));
}
function chatChanged(peer: string, full = false) { chatSubs.get(peer)?.forEach((f) => f(full)); }

// ------------------------------------------------------- per-feed changes
const feedSubs = new Map<string, Set<(full: boolean, stale: boolean) => void>>();
/** `f(full, stale)` on every `feed` event for `key` (a feed's window: feeds-data-model.md). `stale` (K66 V5.3): the
 *  core's hole signal, the copy isn't current and the core stopped following the feed (FeedView asks feedOpen). */
export function onFeedChange(key: string, f: (full: boolean, stale: boolean) => void): () => void {
  let s = feedSubs.get(key); if (!s) feedSubs.set(key, (s = new Set()));
  s.add(f);
  return () => { s!.delete(f); };
}
function feedChanged(key: string, full = false, stale = false) { feedSubs.get(key)?.forEach((f) => f(full, stale)); }
/** The open windows' rows (`useFeedRow`) read again on a `feeds`, `feed_gone`, `hub` or `attached` event, whether or
 *  not the list it brings changed. */
const feedRowSubs = new Set<() => void>();
function feedRowsChanged() { feedRowSubs.forEach((f) => f()); }
/** A hub's state changed (`hub`) or every hub's is read again (`attached`): an open feed window whose last load failed
 *  asks again (K62, added 08:13Z; FeedView). */
const hubSubs = new Set<() => void>();
export function onHubChange(f: () => void): () => void {
  hubSubs.add(f);
  return () => { hubSubs.delete(f); };
}

/** A feed's window as the core holds it (`api.feedTimeline`), re-read on every `feed` event for its key. Null until the
 *  first read for this key answers (the same null every render: AGENTS.md 2026-10-16), and for no key. An answer that
 *  changed nothing keeps the object it had. Reading it asks no hub and marks nothing: opening the window
 *  (`api.feedOpen`) and the loads are the caller's. */
export function useFeedTimeline(key: string | null): FeedTimeline | null {
  const [t, setT] = useState<{ key: string; tl: FeedTimeline } | null>(null);
  const [tick, setTick] = useState(0);
  useEffect(() => key ? onFeedChange(key, () => setTick((n) => n + 1)) : undefined, [key]);
  useEffect(() => {
    if (!key) return;
    let live = true;
    const owner = getSnap().state?.me?.address ?? null;
    api.feedTimeline(key).then((tl) => {
      if (!live || (getSnap().state?.me?.address ?? null) !== owner) return;
      setT((had) => had?.key === key && JSON.stringify(had.tl) === JSON.stringify(tl) ? had : { key, tl });
    }, (e) => console.warn("hc_feed_timeline", e));
    return () => { live = false; };
  }, [key, tick]);
  return key && t?.key === key ? t.tl : null;
}

/** The open window's feed (K20: a window can be open on a feed your list doesn't hold): the list's row while the list
 *  has one; otherwise the core's row (`api.feedRow`) while it is `pending_create` (confirmed in the create step, not
 *  posted to yet); otherwise null. The core's row is kept and read again also while the list holds the feed: on the
 *  key, a `feed` event for it, and `feeds`, `feed_gone`, `hub`, `attached`. So a pending feed whose queued first post
 *  is discarded (the list lets go of it) goes straight back to its pending row and never reads null in between (its
 *  window stays open), and a feed that exists and leaves the list reads null at once (its window is left: FeedView's
 *  onLeave, FeedInfo's onClose). A pending row that stops being pending (the hub took the first post) is let go only
 *  after the list is read again, so the window doesn't read null before the list holds the new feed. Only the newest
 *  read's answer counts, and only for the key and account it was asked for. */
export function useFeedRow(key: string | null): Feed | null {
  const listed = useSyncExternalStore(subscribe, () => (key ? snap.feeds.find((x) => x.key === key) ?? null : null));
  // the core's row for `key`, kept only while pending_create (else null)
  const [kept, setKept] = useState<{ key: string; row: Feed | null } | null>(null);
  const keptNow = useRef(kept);
  const [tick, setTick] = useState(0);
  const asked = useRef(0);
  useEffect(() => {
    if (!key) return;
    const bump = () => setTick((n) => n + 1);
    const off = onFeedChange(key, bump);
    feedRowSubs.add(bump);
    return () => { off(); feedRowSubs.delete(bump); };
  }, [key]);
  useEffect(() => {
    if (!key) return;
    const n = ++asked.current;
    const owner = getSnap().state?.me?.address ?? null;
    const same = () => n === asked.current && (getSnap().state?.me?.address ?? null) === owner;
    api.feedRow(key).then(async (row) => {
      if (!same()) return;
      const next = row?.pending_create ? row : null;
      // a pending row that stops being pending (the hub took the first post): the list holds the feed now or is about
      // to; read it before letting go, so the window never reads null in between (it would be left)
      if (!next && keptNow.current?.key === key && keptNow.current.row) { await refreshFeeds(); if (!same()) return; }
      const had = keptNow.current;
      const v = had?.key === key && JSON.stringify(had.row) === JSON.stringify(next) ? had : { key, row: next };
      keptNow.current = v; setKept(v);
    }, (e) => console.warn("hc_feed_row", e));
  }, [key, tick]);
  if (!key) return null;
  if (listed) return listed;
  return kept?.key === key ? kept.row : null;
}

// Narrow reads for components drawn once per row (a feed's sender line): each renders again only when what it shows
// changes, not on every change of the snapshot (a keystroke sets the drafts: rows that re-rendered per key lagged,
// user 2026-11-23). Each hands out the SAME value until its part is re-read.
const NO_HUB_STATUS: HubStatus[] = [];
/** One contact of the address book; undefined for an address it doesn't hold. */
export function useContact(address: string): Contact | undefined { return useSyncExternalStore(subscribe, () => snap.byAddr.get(address)); }
/** The hubs as the state has them (`State.hubs`). */
export function useHubs(): HubStatus[] { return useSyncExternalStore(subscribe, () => snap.state?.hubs ?? NO_HUB_STATUS); }
/** The feeds of the list (`Snap.feeds`), for a quote's plain-text fallback: `set` keeps the array while anything else changes. */
export function useFeeds(): Feed[] { return useSyncExternalStore(subscribe, () => snap.feeds); }

/** Where a chat's messages go (the hub picker), re-read when the chat, the
 *  hubs or the directory change. */
export function useSendRoute(peer: string): SendRoute | null {
  const threads = useSnap().threads;
  const [tick, setTick] = useState(0);
  useEffect(() => onChatChange(peer, () => setTick((t) => t + 1)), [peer]);
  return useAsked("hc_send_route " + peer, () => api.sendRoute(peer), useMemo(() => [threads, tick], [threads, tick]));
}

/** History comes a page at a time (lazy history, user 23:46Z). */
export const PAGE = 50;

interface Paged { peer: string | null; msgs: Message[]; loaded: boolean; more: boolean; unreachable: string[]; error: string }
// Before a chat's messages load, every render must hand out the SAME empty
// lists: a new [] each time changes every memo and effect keyed on them, and
// an effect that then sets state re-renders forever. After a tap or Back that
// loop runs as microtasks, so the load that would end it never arrives and the
// page freezes (Android Back from Contact info, hubchat-opus 2026-10-16).
const NO_MESSAGES: Message[] = [];
const NO_HUBS: string[] = [];

/** A chat's messages: the newest `page` first, older pages on request
 *  (`loadOlder`), and on every change the core reports a re-read of the
 *  range already shown plus anything new. */
export function useMessages(peer: string | null, page = PAGE) {
  const [data, setData] = useState<Paged>({ peer: null, msgs: [], loaded: false, more: false, unreachable: [], error: "" });
  const [tick, setTick] = useState(0);
  const [loadingOlder, setLoadingOlder] = useState(false);
  const locals = useSyncExternalStore(subscribeLocal, () => outgoing.rows(peer ?? ""));
  const cur = useRef(data);
  cur.current = data;
  const busy = useRef(false);
  // A chat change re-reads only the newest WINDOW rows once more are loaded;
  // opening the chat, `reload()` and a page change re-read the whole range.
  const windowed = useRef(false);
  const forceFull = useRef(false);
  useEffect(() => {
    if (!peer) return;
    let live = true;
    const d = cur.current;
    const oldest = d.peer === peer && d.msgs.length ? d.msgs[0] : null;
    let win = d.peer === peer && readPlan({ windowed: windowed.current, forceFull: forceFull.current }, d.msgs.length) === "window";
    windowed.current = forceFull.current = false;
    // at the chat's start the read has no lower end: a message that syncs late can belong before the first one shown
    const shownNow = () => (cur.current.peer === peer ? cur.current.msgs : []);
    const whole = () => (oldest && d.more
      ? readRange(shownNow, oldest, () => api.chat(peer, { from: oldest, limit: 5000 }), (n) => api.chat(peer, { limit: Math.min(5000, n) }))
      : api.chat(peer, { limit: oldest ? 5000 : page }));
    // a row gone from the window may only have moved before it: then the whole range is read
    (win ? api.chat(peer, { limit: WINDOW }).then((near) => {
      if (near.length < WINDOW || !missesOne(shownNow(), near[0], near)) return near;
      win = false;
      return whole();
    }) : whole()).then((msgs) => {
      if (!live) return;
      setData((prev) => {
        if (prev.peer === peer) msgs = reuseSame(prev.msgs, msgs);
        // a re-read that changed nothing keeps the state: no render, and the
        // view isn't pulled back to the bottom in the middle of a jump
        const same = (next: Message[]): Paged => (prev.loaded && !prev.error && sameRows(prev.msgs, next) ? prev : { ...prev, msgs: next, loaded: true, error: "" });
        if (win && prev.peer === peer) return same(mergeWindow(prev.msgs, msgs));
        // fewer than a page: the hubs may still hold older ones (lazy history)
        if (!oldest || prev.peer !== peer) return { peer, msgs, loaded: true, more: true, unreachable: [], error: "" };
        // an older page that arrived meanwhile stays
        return same(joinRead(prev.msgs, oldest, msgs));
      });
    }, (e) => {
      console.warn("hc_chat", e);
      // say so (Contact info Files shows it with a Retry); what was loaded stays
      if (live) setData((prev) => (prev.peer === peer ? { ...prev, error: errText(e) } : { peer, msgs: [], loaded: false, more: false, unreachable: [], error: errText(e) }));
    });
    return () => { live = false; };
  }, [peer, tick, page]);
  useEffect(() => (peer ? onChatChange(peer, (full) => { if (full) forceFull.current = true; else windowed.current = true; setTick((t) => t + 1); }) : undefined), [peer]);
  useEffect(() => (peer ? onDropMessage(peer, (id) => {
    setData((prev) => (prev.peer === peer && prev.msgs.some((m) => m.id === id)
      ? { ...prev, msgs: prev.msgs.filter((m) => m.id !== id) }
      : prev));
  }) : undefined), [peer]);
  // Gaining focus (window or app) re-reads the open chat in full, once per gain.
  useEffect(() => {
    if (!peer) return;
    const active = () => document.hasFocus() && document.visibilityState === "visible";
    let was = active();
    const f = () => {
      const now = active();
      if (focusGained(was, now)) { forceFull.current = true; setTick((t) => t + 1); }
      was = now;
    };
    window.addEventListener("focus", f); window.addEventListener("blur", f);
    document.addEventListener("visibilitychange", f);
    return () => { window.removeEventListener("focus", f); window.removeEventListener("blur", f); document.removeEventListener("visibilitychange", f); };
  }, [peer]);
  /** The next older page (before `from`, else before the oldest shown);
   *  resolves to its messages (none: the start). Past what this device
   *  holds, it asks the hubs for their next older page (lazy history). */
  const loadOlder = useCallback(async (from?: Message): Promise<Message[]> => {
    const d = cur.current;
    // a hub that couldn't be reached may be back: worth asking again
    if (!peer || d.peer !== peer || (!from && !d.more && !d.unreachable.length) || busy.current) return [];
    busy.current = true;
    setLoadingOlder(true);
    try {
      const before = from ?? d.msgs[0] ?? null;
      let older = await api.chat(peer, { before, limit: page });
      let hubs: OlderPage | null = null;
      if (older.length < page) {
        hubs = await api.loadOlder(peer);
        // Read again also when they brought nothing new: messages this device
        // already had were held back until the hubs' history was known.
        older = await api.chat(peer, { before, limit: page });
      }
      setData((prev) => (prev.peer !== peer ? prev : {
        ...prev,
        msgs: [...older.filter((m) => !prev.msgs.some((x) => x.id === m.id)), ...prev.msgs],
        more: older.length >= page || !!hubs?.more.length,
        unreachable: hubs ? hubs.unreachable : prev.unreachable,
      }));
      return older;
    } catch (e) {
      console.warn("hc_chat", e);
      return [];
    } finally {
      busy.current = false;
      setLoadingOlder(false);
    }
  }, [peer, page]);
  const same = data.peer === peer;
  // a read that returns a just-sent message drops its local row (the stored one is drawn in its place)
  useEffect(() => { if (peer && same) outgoing.settle(peer, data.msgs.map((m) => m.id)); }, [peer, same, data.msgs, locals]);
  // Everything below is the SAME value until it changes: every row of the
  // open chat is memoised on props built from these, so a new list or a new
  // callback on each render re-renders the whole loaded history (user
  // 2026-11-23: a chat with a long history lagged on every keystroke).
  const stored = same ? data.msgs : NO_MESSAGES;
  const shown = useMemo(() => withLocal(stored, locals), [stored, locals]);
  const reload = useCallback(() => { forceFull.current = true; setTick((t) => t + 1); }, []);
  const refresh = useCallback(() => { windowed.current = true; setTick((t) => t + 1); }, []);
  // keep only the newest `keep` loaded rows; older ones load again on scroll
  const trim = useCallback((keep: number) => setData((prev) => (prev.peer === peer && prev.msgs.length > keep
    ? { ...prev, msgs: prev.msgs.slice(prev.msgs.length - keep), more: true } : prev)), [peer]);
  const retryOlder = useCallback(() => setData((prev) => (prev.peer === peer && prev.unreachable.length ? { ...prev, more: true } : prev)), [peer]);
  return {
    msgs: shown,
    loaded: same && data.loaded,
    /** Why the last read failed ("" when it did not). */
    error: same ? data.error : "",
    /** After a delete: the whole loaded range is read again. */
    reload,
    /** After a send: the newest rows only (the new message is at the tail). */
    refresh,
    /** Older messages exist beyond what is shown. */
    more: same && data.more,
    /** Hubs whose older messages aren't loaded because they can't be reached. */
    unreachable: same ? data.unreachable : NO_HUBS,
    /** A hub that couldn't be reached is back: go on loading from it. */
    retryOlder,
    /** Back at the newest message: drop all but the newest `keep` rows. */
    trim,
    loadingOlder,
    loadOlder,
  };
}

/** Every message of several chats at once, each read whole (Contact info's Files: a contact's threads, beside its
 *  main conversation, which `useMessages` reads; docs/threads.md). No chat: nothing is asked and it is loaded, with
 *  the SAME empty list. A change in any of them reads them again. */
export function useChatsMessages(keys: readonly string[], limit: number): { msgs: Message[]; loaded: boolean; error: string; reload: () => void } {
  const id = keys.join("\n");
  const [data, setData] = useState<{ id: string; msgs: Message[]; loaded: boolean; error: string }>({ id: "", msgs: NO_MESSAGES, loaded: true, error: "" });
  const [tick, setTick] = useState(0);
  useEffect(() => {
    const list = id ? id.split("\n") : [];
    if (!list.length) return;
    let live = true;
    Promise.all(list.map((k) => api.chat(k, { limit }))).then((all) => {
      if (live) setData({ id, msgs: all.flat(), loaded: true, error: "" });
    }, (e) => {
      console.warn("hc_chat", e);
      // say so (the Files list shows it with a Retry); what was read stays
      if (live) setData((d) => (d.id === id ? { ...d, error: errText(e) } : { id, msgs: NO_MESSAGES, loaded: false, error: errText(e) }));
    });
    const un = list.map((k) => onChatChange(k, () => setTick((t) => t + 1)));
    return () => { live = false; un.forEach((f) => f()); };
  }, [id, tick, limit]);
  const reload = useCallback(() => setTick((t) => t + 1), []);
  if (!id) return { msgs: NO_MESSAGES, loaded: true, error: "", reload };
  const same = data.id === id;
  return { msgs: same ? data.msgs : NO_MESSAGES, loaded: same && data.loaded, error: same ? data.error : "", reload };
}

// -------------------------------------------------------------- transfers
export interface Progress { done: number; total: number; upload: boolean; message_id: string }
const transfers = new Map<string, Progress>();
const tsubs = new Set<() => void>();
export function useTransfer(localId: string): Progress | undefined {
  return useSyncExternalStore((f) => { tsubs.add(f); return () => { tsubs.delete(f); }; }, () => transfers.get(localId));
}

/** Durable unfinished transfers, enriched by checkpoint/wire events. */
export interface Active extends Progress {
  created_at: string;
  local_id: string;
  name: string | null;
  peer: string | null;
  state: string;
  error: string | null;
}
const active = new Map<string, Active>();
let activeList: Active[] = [];
const asubs = new Set<() => void>();
function activeChanged() { activeList = [...active.values()].sort((a, b) => a.created_at.localeCompare(b.created_at) || a.message_id.localeCompare(b.message_id) || a.local_id.localeCompare(b.local_id)); asubs.forEach((f) => f()); }
export function useActiveTransfers(): Active[] {
  return useSyncExternalStore((f) => { asubs.add(f); return () => { asubs.delete(f); }; }, () => activeList);
}
let loadingTransfers = false;
let transfersDirty = false;
/** Reconstruct after startup or state changes; network ticks never refetch chats. */
export async function refreshTransfers(): Promise<void> {
  if (loadingTransfers) { transfersDirty = true; return; }
  loadingTransfers = true;
  try {
    do {
      transfersDirty = false;
      const snapshot = new Map<string, TransferView>();
      let after: string | null = null;
      do {
        const page = await api.transfers(after);
        for (const row of page.rows) snapshot.set(row.local_id, row);
        if (page.next && page.next === after) throw Error("Transfer page did not advance");
        after = page.next;
      } while (after);
      active.clear();
      for (const row of snapshot.values()) {
        const live = transfers.get(row.local_id);
        const moving = row.state === "running" || row.state === "uploading";
        const done = moving && live?.upload === row.upload ? live.done : row.done;
        if (!moving) transfers.delete(row.local_id);
        active.set(row.local_id, {...row, done});
      }
      for (const id of transfers.keys()) if (!snapshot.has(id)) transfers.delete(id);
      activeChanged(); tsubs.forEach(f => f());
    } while (transfersDirty);
  } catch (e) { console.warn("hc_transfers", e); }
  finally { loadingTransfers = false; }
}
function noteTransfer(e: Extract<HcEvent, { type: "transfer" }>) {
  const prev = active.get(e.local_id);
  if (prev) {
    active.set(e.local_id, {...prev, done:e.done, total:e.total});
    activeChanged();
  } else schedule("transfers");
}
/** State, not a timeout or a 100% byte count, decides when a row disappears. */
export async function cancelTransfer(localId: string): Promise<void> {
  await api.cancelTransfer(localId);
  await refreshTransfers();
}

// Local preparation survives navigation between chats. No message is admitted
// until the core has safely copied all files; progress is not a send receipt.
export interface Preparation {
  message: NewOutgoing;
  /** Answer-only sends leave this separate text/files draft in the composer. */
  retainedDraft?: Pick<NewOutgoing, "body" | "attachments">;
  phase: "preparing" | "queued" | "failed";
  done: number;
  total: number;
  name: string;
  error: string | null;
}
const preparations = new Map<string, Preparation>();
// Which identity the preparations belong to: reloadAfterSwitch moves this on.
let generation = 0;
const psubs = new Set<() => void>();
const preparationChanged = () => psubs.forEach((f) => f());
export const getPreparation = (peer: string) => preparations.get(peer) ?? null;
export const hasPreparingMessages = () => [...preparations.values()].some(p => p.phase === "preparing");
export function usePreparation(peer: string) {
  return useSyncExternalStore((f) => { psubs.add(f); return () => { psubs.delete(f); }; }, () => preparations.get(peer) ?? null);
}
export function clearPreparation(peer: string) {
  if (preparations.get(peer)?.phase === "preparing") return;
  preparations.delete(peer); preparationChanged();
}
export async function prepareSend(message: NewOutgoing, retainedDraft?: Preparation["retainedDraft"]): Promise<void> {
  if (preparations.get(message.peer)?.phase === "preparing") return;
  const p: Preparation = { message, retainedDraft, phase: "preparing", done: 0, total: (message.attachments ?? []).reduce((n, a) => n + a.bytes, 0), name: message.attachments?.[0]?.name ?? "", error: null };
  preparations.set(message.peer, p); preparationChanged();
  // A command completed after an identity switch must not touch the new UI:
  // after every wait, go on only while the identity that sent this is still
  // here and the chat's slot still holds this message. A switch empties the
  // slots, and the next identity may start its own send there (review R4).
  const gen = generation;
  const mine = () => gen === generation && preparations.get(message.peer)?.message.id === message.id;
  try {
    // (every draft save and clear of a send says which thread the send was written in: `message.of`)
    await api.setDraft(message.peer, retainedDraft?.body ?? message.body, message.of);
    if (!mine()) return;
    await sendMessage(message);
    if (!mine()) return;
    if (!retainedDraft) {
      noteDraft(message.peer, "");
      await api.setDraft(message.peer, "", message.of).catch(() => {});
      if (!mine()) return;
    }
    preparations.set(message.peer, { ...p, phase: "queued" });
    void refreshChats();
  } catch (e) {
    if (!mine()) return;
    preparations.set(message.peer, { ...p, phase: "failed", error: errText(e) });
  }
  preparationChanged();
}

// ------------------------------------------------------- just-sent bubbles
// Enter shows the bubble at once from a local row (lib/outgoing.ts); the core calls run after it, and the stored row replaces it.
const syncDraftCaptures = (sources: string[], sending: string[]) => api.setDraftCaptures(sources, sending);
async function sendMessage(m: NewOutgoing): Promise<void> {
  const sources = (m.attachments ?? []).map((a) => a.source);
  void beginSendDraftCaptures(m.id, sources, syncDraftCaptures);
  await flushDraftCaptureSync();
  try {
    await api.send(m);
  } catch (e) {
    void failSendDraftCaptures(m.id, sources, syncDraftCaptures);
    throw e;
  }
  void completeSendDraftCaptures(m.id, syncDraftCaptures);
}
const localSubs = new Set<() => void>();
const outgoing = new Outgoing({
  saveDraft: async (m) => {
    try {
      await api.setDraft(m.peer, m.body, m.of);
    } catch (e) {
      void failSendDraftCaptures(m.id, (m.attachments ?? []).map((a) => a.source), syncDraftCaptures);
      throw e;
    }
  },
  send: (m) => sendMessage(m),
  sentOk: async (m) => { noteDraft(m.peer, ""); await api.setDraft(m.peer, "", m.of).catch(() => {}); void refreshChats(); },
  now: () => new Date().toISOString(),
  changed: () => localSubs.forEach((f) => f()),
});
const subscribeLocal = (f: () => void) => { localSubs.add(f); return () => { localSubs.delete(f); }; };
export const submitOutgoing = (m: NewOutgoing) => outgoing.submit(m);
export const retryLocal = (id: string) => outgoing.retry(id);
export const isLocalId = (id: string) => outgoing.isLocal(id);
export async function cancelLocalOutgoing(
  id: string,
  forceDrop = false,
): Promise<{ outcome: "none" | "discarded" | "handed_to_core"; msg: NewOutgoing | null }> {
  const res = await outgoing.cancelLocal(id, forceDrop);
  if (forceDrop) void clearFailedDraftCaptures(id, syncDraftCaptures);
  if (res.outcome === "discarded" && res.msg) {
    noteDraft(res.msg.peer, "");
    await api.setDraft(res.msg.peer, "", res.msg.of).catch(() => {});
  }
  return res;
}
/** The recovery draft `d` of `peer` is the text of a send this session still holds: leave the box as the user left it (empty). */
export const holdsDraft = (peer: string, d: string) => outgoing.holdsBody(peer, d);
/** A message waiting to be placed back in its chat's composer.
 *  - `overwrite: false` (Discard of a failed message): fills an EMPTY box only.
 *  - `overwrite: true` (Unsend): overwrites any existing draft entirely (user ruling 2026-12-06 m3bfa9e7ca7ad). */
export interface PendingRestore {
  msg: NewOutgoing;
  overwrite: boolean;
}
const restores = new Map<string, PendingRestore>();
const restoreSubs = new Set<() => void>();
const subscribeRestore = (f: () => void) => { restoreSubs.add(f); return () => { restoreSubs.delete(f); }; };
/** The words when a failed message of a thread that has gone is discarded: it stays, to read and copy. */
export const DISCARD_OTHER_THREAD = "This was written in a thread that is gone, so it cannot go back into the message box. Copy what you need, then choose Discard again to remove it.";
const warnedDiscards = new Set<string>();
export function discardLocal(id: string) {
  // A message written in a thread that has gone (another has its name now, or none) is not put into the box of
  // the thread that is there (review 2026-12-04: the replacement's empty box took it). It can never be sent, so
  // it must still be removable: the first Discard says why it is not restored, the second removes it (review
  // 2026-12-04, HC-22: it stayed for good).
  const held = outgoing.find(id);
  if (held?.of && threadOf(held.peer) && getSnap().threads.find((t) => t.key === held.peer)?.of !== held.of) {
    if (warnedDiscards.has(id)) { warnedDiscards.delete(id); outgoing.discard(id); void clearFailedDraftCaptures(id, syncDraftCaptures); return; }
    warnedDiscards.add(id); toast(DISCARD_OTHER_THREAD); return;
  }
  const m = outgoing.discard(id);
  if (!m) return;
  restores.set(m.peer, { msg: m, overwrite: false }); restoreSubs.forEach((f) => f());
}
/** What the last unsend put back into each chat's box. A hub that couldn't be asked may still say that the message
 *  was read, and then it returns to the chat. Its text leaves the box again, unless it was changed there. */
const unsent = new Map<string, NewOutgoing>();
/** The open box of a chat: empties itself if it holds exactly `m`. */
const boxes = new Map<string, (m: NewOutgoing) => void>();
export function registerUnsentBox(peer: string, empty: (m: NewOutgoing) => void): () => void {
  boxes.set(peer, empty);
  return () => { if (boxes.get(peer) === empty) boxes.delete(peer); };
}
async function unsentReturned(peer: string): Promise<void> {
  const m = unsent.get(peer);
  if (!m?.id || !(await api.message(m.id).catch(() => null)) || unsent.get(peer) !== m) return;
  if (restores.get(peer)?.msg === m) {
    // the person left the chat while the unsend was under way: nothing is in the box yet, and nothing goes there now
    unsent.delete(peer); restores.delete(peer); restoreSubs.forEach((f) => f());
    if (holdsAnswers(peer, draftAnswersFromMessage(m))) replaceDraftAnswers(peer, { replies: [], picks: {} });
    void clearFailedDraftCaptures(m.id, syncDraftCaptures);
    return;
  }
  const box = boxes.get(peer);
  if (box) { unsent.delete(peer); box(m); return; }
  // the chat isn't open: its saved draft (files don't stay in one)
  const draft = await api.draft(peer).catch(() => undefined);
  if (draft === undefined || unsent.get(peer) !== m) return;
  if (boxes.has(peer)) return unsentReturned(peer);
  unsent.delete(peer);
  if ((draft ?? "") !== m.body || !holdsAnswers(peer, draftAnswersFromMessage(m))) return;
  replaceDraftAnswers(peer, { replies: [], picks: {} });
  noteDraft(peer, "");
  await api.setDraft(peer, "", m.of).catch(() => {});
}
/** Put an unsent message back into its conversation's composer, overwriting any existing draft. */
export function restoreUnsent(msg: NewOutgoing) {
  unsent.set(msg.peer, msg);
  restores.set(msg.peer, { msg, overwrite: true });
  restoreSubs.forEach((f) => f());
}
export const usePendingRestore = (peer: string) => useSyncExternalStore(subscribeRestore, () => restores.get(peer) ?? null);
export function takeRestore(peer: string): PendingRestore | null {
  const m = restores.get(peer) ?? null;
  if (m) { restores.delete(peer); restoreSubs.forEach((f) => f()); }
  return m;
}

// ------------------------------------------------------------------- misc
export function setOnboarding(on: boolean) { set({ onboarding: on }); }

/** This device now holds another identity (a link switched it): drop what
 *  belonged to the old one and load the new one, like a fresh sign-in. */
export async function reloadAfterSwitch(): Promise<void> {
  generation += 1;
  preparations.clear(); preparationChanged();
  outgoing.clear(); unsent.clear(); restores.clear(); restoreSubs.forEach((f) => f());
  void clearAllOutgoingDraftCaptures(syncDraftCaptures);
  forgetDraftAnswers();
  forgetSketches();
  transfers.clear(); tsubs.forEach((f) => f());
  active.clear(); activeChanged();
  typing.clear();
  set({ chats: [], directory: [], byAddr: new Map(), drafts: {}, onboarding: false, chatsReady: false, threads: [], threadsReady: false, feeds: [], feedsReady: false });
  await refreshAll();
}
export function noteDraft(peer: string, body: string) {
  if ((snap.drafts[peer] || "") === body) return;
  set({ drafts: { ...snap.drafts, [peer]: body } });
}

/** Who is writing to us now (hub feature `typing`): the timing lives in
 *  ./typing (TYPING_WINDOW_MS after the last heartbeat; at once when their
 *  message comes). Shown in the chat and the chat list; never a notification. */
const typingSubs = new Set<() => void>();
const typing = typingTracker(() => typingSubs.forEach((f) => f()));
const noteTyping = typing.note;
const typingEnded = typing.end;
// a hidden window's timers may be held back: look again when it shows, so
// a row whose time is up never lingers there
document.addEventListener("visibilitychange", typing.recheck);
const subscribeTyping = (f: () => void) => { typingSubs.add(f); return () => { typingSubs.delete(f); }; };
/** Whether `peer` is writing to us now. */
export function useTyping(peer: string | null | undefined): boolean {
  return useSyncExternalStore(subscribeTyping, () => !!peer && typing.peers().has(peer));
}
/** Everyone writing to us now. */
export function useTypingPeers(): ReadonlySet<string> {
  return useSyncExternalStore(subscribeTyping, typing.peers);
}

function onEvent(e: HcEvent) {
  switch (e.type) {
    case "preparing": {
      const p = preparations.get(e.peer);
      if (p?.phase === "preparing" && p.message.id === e.message_id) {
        preparations.set(e.peer, { ...p, done: e.done, total: e.total, name: e.name });
        preparationChanged();
      }
      break;
    }
    case "chat": void unsentReturned(e.peer); schedule("chats"); chatChanged(e.peer); schedule("transfers"); break;
    case "chat_filled": void unsentReturned(e.peer); schedule("chats"); chatChanged(e.peer, true); break;
    case "unread_removed": schedule("chats"); chatChanged(e.peer, true); schedule("transfers"); break;
    case "incoming": typingEnded(e.peer); schedule("chats"); chatChanged(e.peer); break;
    case "file_lifecycle": schedule("state"); schedule("transfers"); break;
    // a hub that connects brings its threads, one that goes takes them: the list follows either
    case "hub": schedule("state"); schedule("transfers"); schedule("threads"); schedule("feeds"); feedRowsChanged(); hubSubs.forEach((f) => f()); break;
    case "directory": schedule("dir"); schedule("state"); break;
    case "attached": [...unsent.keys()].forEach((p) => void unsentReturned(p)); schedule("state"); schedule("chats"); schedule("dir"); schedule("transfers"); schedule("threads"); schedule("feeds"); feedSubs.forEach((_, k) => feedChanged(k, true)); feedRowsChanged(); hubSubs.forEach((f) => f()); break;
    case "typing": noteTyping(e.peer); break;
    case "status": schedule("state"); break;
    case "profile": schedule("state"); break;
    // a thread was made, closed, reopened or removed, or what its other side reports moved: its summary moves with it
    case "threads": schedule("threads"); schedule("chats"); break;
    case "thread_kept":
      toast(`The thread ${shownThread(threadOf(e.peer) ?? "")} was ${e.open ? "reopened" : "closed"} on the other side in the meantime, so it stays ${e.open ? "open" : "closed"}.`);
      schedule("threads");
      break;
    case "reaction": break;
    // feeds (feeds-data-model.md): the list, one feed's window; the notification surfaces and chips listen themselves
    case "feeds": schedule("feeds"); feedRowsChanged(); break;
    case "feed": feedChanged(e.key, !!e.full, !!e.stale); break;
    case "feed_gone": schedule("feeds"); feedChanged(e.key, true); feedRowsChanged(); break;
    case "feed_incoming": case "feed_refs": break;
    case "reaction_failed": toast(e.reason); break;
    case "transfer":
      transfers.set(e.local_id, { done: e.done, total: e.total, upload: e.upload, message_id: e.message_id });
      tsubs.forEach((f) => f());
      noteTransfer(e);
      break;
  }
}

let started = false;
/** Load everything once and start listening. */
export async function startStore(): Promise<void> {
  if (started) return;
  started = true;
  // Listen before the first read: a change reported after that read would
  // be lost for good, since a steady state (a hub that stays connected)
  // reports nothing again.
  try { await api.onEvent(onEvent); } catch (e) { console.warn("hc events", e); }
  await refreshState();
  if (snap.state && !snap.state.me) set({ onboarding: true });
  await Promise.all([refreshChats(), refreshDirectory(), refreshTransfers(), refreshThreads(), refreshFeeds()]);
  set({ ready: true });
}
