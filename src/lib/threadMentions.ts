// lib/threadMentions.ts — threads in the composer's mention list (USER 2026-12-24 via the Orgtree coordinator: "add
// a @thread: prefix so you can mention threads (populate threads with the current contact first, in mention order,
// then other threads)" and "make # be a feed and thread mention prefix, so you can quickly mention either"). Orgtree
// has the same lists (its agentmentions.tsx `threadCandidates`); the order here is Orgtree's.
//
// ⚠ ONLY WHAT A MENTION CAN NAME IS OFFERED. A thread mention is `@thread:<org>/<contact address>/<name>`, and from
// Hubchat's side that is `<org>` = the organization the thread is with and `<contact address>` = my own address
// (orgtreeRefs.ts `threadMention`, the form "Copy thread mention" gives). A thread between two people has no such
// form, and neither has a leftover of a removed thread: they are not in the list, and no other form is invented.
// A mention only names a thread: what the reader's app does with it is `ownThread`'s rule, unchanged.
//
// ⚠ TWO STEPS, BECAUSE OF THE COST. `threadMentionCatalog` does everything that does not depend on what is typed
// (which threads can be named, their mention, their order): the composer keeps its answer while the threads, the
// chats and the open chat stay the same. `filterThreadMentions` is all that runs on a keystroke. With several hundred
// threads the first is the expensive one (review 2026-12-24, @options-neon).
//
// Pure rules, no DOM (tools/thread-mentions.test.ts); Composer.tsx draws them.

import { endsInCode, type FeedMentionRow } from "./feedRefs.ts";
import { threadMention, type LocalOrg } from "./orgtreeRefs.ts";

/** The thread list's token at the caret: the `@thread:` filter word (any case, as `@feed:`; not inside a word, not in
 *  code) with what is typed after it, lowercased, as the query: letters, digits, dots and hyphens (a thread's name, a
 *  word of the contact's name, or its address). `#` is `feedMentionToken`'s; it lists threads and feeds together. */
export function threadMentionToken(text: string, caret: number): { start: number; end: number; query: string } | null {
  const end = Math.max(0, Math.min(caret, text.length));
  const before = text.slice(0, end);
  const at = before.lastIndexOf("@");
  if (at < 0) return null;
  const m = /^@thread:([a-z0-9._-]*)$/i.exec(before.slice(at));
  if (!m || (at > 0 && /[0-9A-Za-z._%+-]/.test(before[at - 1]!)) || endsInCode(before.slice(0, at))) return null;
  return { start: at, end, query: m[1]!.toLowerCase() };
}

/** What `#` asks the thread list: the typed text, or null where `#` offers no thread at all: only digits follow it
 *  (`See #1`, `#12`: an issue or item number, which Enter must send as written; `@thread:1` still finds a thread). */
export function hashThreadQuery(query: string): string | null {
  return /^\d+$/.test(query) ? null : query;
}

/** A query's words, as the lists narrow by them: split at hyphens, underscores, dots, slashes and spaces. A query that
 *  is typed but holds no word (`-`, `/`, `--`) names nothing: `null`, and the list is empty (never "everything"). */
export function mentionWords(query: string): string[] | null {
  const typed = query.trim().toLowerCase();
  const words = typed.split(/[-_./\s]+/).filter(Boolean);
  return typed && !words.length ? null : words;
}

/** A thread in the composer's list. `mine`: a thread with the open chat's contact. `at`: its newest message here.
 *  `source`: the thread as the store holds it (its mark is drawn from it, with no second search). */
export interface ThreadMentionRow<T = unknown> { key: string; contact: string; thread: string; contactName: string; open: boolean; mention: string; mine: boolean; at: number; source: T }

/** What the list needs to know besides the threads: the open chat's contact (null in none), my address, a contact's
 *  kind and display name, this PC's orgs (desktop: an org's own slug), and when a chat last had a message. */
export interface ThreadMentionContext {
  chat: string | null;
  me: string | null | undefined;
  kindOf: (contact: string) => string;
  nameOf: (contact: string) => string;
  at: (key: string) => number;
  orgs?: readonly LocalOrg[];
}

const rankOf = (r: { mine: boolean; open: boolean }): number => (r.mine ? 0 : 2) + (r.open ? 0 : 1);
/** what a row is matched by, worked out once a catalog: the words of its name and of its contact's name, its address */
const MATCH = new WeakMap<object, { parts: string[]; address: string; name: string }>();

/** THE THREADS A MENTION CAN NAME, IN THE LIST'S ORDER: those with the open chat's contact first, then all others; in
 *  each group the open ones before the closed ones, and in each of those the newest message first, then by name.
 *  Nothing here depends on what is typed. */
export function threadMentionCatalog<T extends { key: string; contact: string; thread: string; open: boolean }>(
  threads: readonly T[], o: ThreadMentionContext,
): ThreadMentionRow<T>[] {
  const out: ThreadMentionRow<T>[] = [];
  const seen = new Set<string>();
  for (const t of threads) {
    if (seen.has(t.key)) continue;
    const mention = threadMention({ contact: t.contact, contactKind: o.kindOf(t.contact), me: o.me, thread: t.thread, orgs: o.orgs });
    if (!mention) continue;
    seen.add(t.key);
    const contactName = o.nameOf(t.contact);
    const row: ThreadMentionRow<T> = { key: t.key, contact: t.contact, thread: t.thread, contactName, open: t.open, mention, mine: o.chat !== null && t.contact === o.chat, at: o.at(t.key), source: t };
    MATCH.set(row, { parts: [...t.thread.split("-"), ...contactName.toLowerCase().split(/[-_./\s]+/)].filter(Boolean), address: t.contact.toLowerCase(), name: contactName.toLowerCase() });
    out.push(row);
  }
  out.sort((a, b) => rankOf(a) - rankOf(b) || b.at - a.at || (a.thread < b.thread ? -1 : a.thread > b.thread ? 1 : 0) || (a.contact < b.contact ? -1 : a.contact > b.contact ? 1 : 0));
  return out;
}

/** WHAT A KEYSTROKE DOES: the catalog's rows that fit what is typed, in the catalog's order. Every word must begin a
 *  word of the thread's name or of the contact's name; or the whole of what is typed begins the contact's address or
 *  its name (so `beta.owner` finds the address and `acme.io` the name, dots and all). */
export function filterThreadMentions<T>(catalog: readonly ThreadMentionRow<T>[], query: string): ThreadMentionRow<T>[] {
  const words = mentionWords(query);
  if (words === null) return [];
  if (!words.length) return catalog.slice();
  const typed = query.trim().toLowerCase();
  return catalog.filter((row) => {
    const m = MATCH.get(row);
    if (!m) return false;
    return m.address.startsWith(typed) || m.name.startsWith(typed) || row.thread.startsWith(typed) || words.every((w) => m.parts.some((p) => p.startsWith(w)));
  });
}

/** THE THREAD LIST in one call (the catalog, then the filter). */
export function rankThreadMentions<T extends { key: string; contact: string; thread: string; open: boolean }>(
  threads: readonly T[], o: ThreadMentionContext, query: string,
): ThreadMentionRow<T>[] {
  return filterThreadMentions(threadMentionCatalog(threads, o), query);
}

/** A row of the list `#` opens: a thread or a feed. `id`: the thread's chat key or the feed's key. */
export interface HashMentionItem<T = unknown> { id: string; thread?: ThreadMentionRow<T>; feed?: FeedMentionRow }

/** THE LIST `#` OPENS, threads and feeds together (Orgtree's order): the open chat's threads; then the other open
 *  threads and your own feeds by their newest message or post (`feedAt`); then the other closed threads; then the
 *  feeds found on the hubs. `threads` and `feeds` come ranked (`rankThreadMentions`, `rankFeedMentions`), and rows
 *  that are level keep that order. */
export function hashMentionList<T>(threads: readonly ThreadMentionRow<T>[], feeds: readonly FeedMentionRow[], feedAt: (key: string) => number): HashMentionItem<T>[] {
  const rows: { item: HashMentionItem<T>; rank: number; at: number; n: number }[] = [];
  for (const t of threads) rows.push({ item: { id: t.key, thread: t }, rank: rankOf(t), at: t.mine ? 0 : t.at, n: rows.length });
  for (const f of feeds) rows.push({ item: { id: f.key, feed: f }, rank: f.own ? 2 : 4, at: f.own ? feedAt(f.key) : 0, n: rows.length });
  // the open chat's threads keep their ranked order (`at` 0 above): only the mixed group is sorted by time
  rows.sort((a, b) => a.rank - b.rank || b.at - a.at || a.n - b.n);
  return rows.map((r) => r.item);
}
