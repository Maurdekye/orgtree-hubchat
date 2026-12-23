import type { Message } from "../api";

/** Rows re-read on a routine chat change (receipts and state included), so a
 *  send costs the same however much history is loaded (docket
 *  mail-hub-queueing-outgoing-messages-takes-longer). */
export const WINDOW = 200;

/** `a` comes before `b` in a chat (by time, then id, as the core pages). */
export const earlier = (a: Message, b: Message) => a.created_at < b.created_at || (a.created_at === b.created_at && a.id < b.id);

/** `fresh`: the newest `limit` rows just read. Fewer than `limit` is the
 *  whole chat. Otherwise rows older than the window stay as they are (same
 *  objects, same order) and the window is replaced: new and changed rows in,
 *  deleted ones out. */
export function mergeWindow(prev: Message[], fresh: Message[], limit: number = WINDOW): Message[] {
  if (fresh.length < limit) return fresh;
  return joinRead(prev, fresh[0], fresh);
}

/** `fresh`, read from `from` on, after the older rows shown. A message's time can move earlier while a chat syncs, so
 *  a row shown before may also be in the read: it is there once (2026-12-23: the same message twice, and React left
 *  the second one on the page for good). */
export function joinRead(prev: Message[], from: Message, fresh: Message[]): Message[] {
  const read = new Set(fresh.map((m) => m.id));
  const start = fresh.length && earlier(fresh[0], from) ? fresh[0] : from;
  return [...prev.filter((m) => earlier(m, start) && !read.has(m.id)), ...fresh];
}

/** Whether a row shown, from `from` on, isn't in what was read from there: it was deleted, or its time moved. */
export function missesOne(shown: readonly Message[], from: Message, fresh: readonly Message[]): boolean {
  const read = new Set(fresh.map((m) => m.id));
  return shown.some((m) => !earlier(m, from) && !read.has(m.id));
}

/** The chat read from the first row shown on (`from`). A row on screen that isn't in it was deleted, or its time moved
 *  before that first row (2026-12-23: a message just read vanished until the chat was opened again). `newest(n)` then
 *  tells which: its rows are taken from the first one that was on screen, so nothing older comes along. */
export async function readRange(shown: () => Message[], from: Message, range: () => Promise<Message[]>, newest: (n: number) => Promise<Message[]>): Promise<Message[]> {
  const fresh = await range();
  const had = shown();
  if (!missesOne(had, from, fresh)) return fresh;
  const read = new Set(fresh.map((m) => m.id));
  const near = await newest(had.length + fresh.length);
  for (const m of had) read.add(m.id);
  const first = near.findIndex((m) => read.has(m.id));
  return first < 0 ? fresh : near.slice(first);
}

/** A re-read's rows, with every row whose message didn't change kept as the
 *  object already shown. The core sends new objects on every read, and each
 *  row of the open chat is memoised on its message: without this, a re-read
 *  re-renders every row it returns (user 2026-11-23: a long chat lagged). */
export function reuseSame(shown: readonly Message[], fresh: Message[]): Message[] {
  if (!shown.length || !fresh.length) return fresh;
  const byId = new Map(shown.map((m) => [m.id, m]));
  return fresh.map((m) => {
    const old = byId.get(m.id);
    return old && old !== m && JSON.stringify(old) === JSON.stringify(m) ? old : m;
  });
}

/** The same rows: the same message objects in the same order. */
export function sameRows(a: readonly Message[], b: readonly Message[]): boolean {
  return a.length === b.length && a.every((m, i) => m === b[i]);
}

/** What a re-read of an open chat is: the newest WINDOW rows merged, or the
 *  whole loaded range. `windowed`: asked for by a chat change or a send;
 *  `forceFull`: asked for by a delete (`reload()`), which wins. */
export function readPlan(ask: { windowed: boolean; forceFull: boolean }, loaded: number): "window" | "full" {
  return ask.windowed && !ask.forceFull && loaded > WINDOW ? "window" : "full";
}

/** The open chat takes a full read when the window or app gains focus, once
 *  per gain: not while it stays focused, not on a repeated event. */
export function focusGained(was: boolean, now: boolean): boolean {
  return !was && now;
}
