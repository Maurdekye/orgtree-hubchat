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

/** A thread in the composer's list. `mine`: a thread with the open chat's contact. `at`: its newest message here. */
export interface ThreadMentionRow { key: string; contact: string; thread: string; contactName: string; open: boolean; mention: string; mine: boolean; at: number }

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

/** THE THREAD LIST: the threads with the open chat's contact first, then all others; in each group the open ones
 *  before the closed ones, and in each of those the newest message first, then by name. Typing narrows by the words
 *  of the thread's name, of the contact's name, or by the contact's address, as the other lists narrow. */
export function rankThreadMentions(
  threads: readonly { key: string; contact: string; thread: string; open: boolean }[], o: ThreadMentionContext, query: string,
): ThreadMentionRow[] {
  const words = query.trim().toLowerCase().split(/[-_/\s]+/).filter(Boolean);
  const out: (ThreadMentionRow & { rank: number })[] = [];
  const seen = new Set<string>();
  for (const t of threads) {
    if (seen.has(t.key)) continue;
    const mention = threadMention({ contact: t.contact, contactKind: o.kindOf(t.contact), me: o.me, thread: t.thread, orgs: o.orgs });
    if (!mention) continue;
    const contactName = o.nameOf(t.contact);
    const parts = [...t.thread.split("-"), ...contactName.toLowerCase().split(/[-_./\s]+/)].filter(Boolean);
    const address = t.contact.toLowerCase();
    if (!words.every((w) => parts.some((p) => p.startsWith(w)) || t.thread.startsWith(w) || address.startsWith(w))) continue;
    seen.add(t.key);
    const mine = o.chat !== null && t.contact === o.chat;
    out.push({ key: t.key, contact: t.contact, thread: t.thread, contactName, open: t.open, mention, mine, at: o.at(t.key), rank: (mine ? 0 : 2) + (t.open ? 0 : 1) });
  }
  out.sort((a, b) => a.rank - b.rank || b.at - a.at || (a.thread < b.thread ? -1 : a.thread > b.thread ? 1 : 0) || (a.contact < b.contact ? -1 : a.contact > b.contact ? 1 : 0));
  return out.map(({ rank: _rank, ...row }) => row);
}

/** A row of the list `#` opens: a thread or a feed. `id`: the thread's chat key or the feed's key. */
export interface HashMentionItem { id: string; thread?: ThreadMentionRow; feed?: FeedMentionRow }

/** THE LIST `#` OPENS, threads and feeds together (Orgtree's order): the open chat's threads; then the other open
 *  threads and your own feeds by their newest message or post (`feedAt`); then the other closed threads; then the
 *  feeds found on the hubs. `threads` and `feeds` come ranked (`rankThreadMentions`, `rankFeedMentions`), and rows
 *  that are level keep that order. */
export function hashMentionList(threads: readonly ThreadMentionRow[], feeds: readonly FeedMentionRow[], feedAt: (key: string) => number): HashMentionItem[] {
  const rows: { item: HashMentionItem; rank: number; at: number; n: number }[] = [];
  for (const t of threads) rows.push({ item: { id: t.key, thread: t }, rank: (t.mine ? 0 : 2) + (t.open ? 0 : 1), at: t.mine ? 0 : t.at, n: rows.length });
  for (const f of feeds) rows.push({ item: { id: f.key, feed: f }, rank: f.own ? 2 : 4, at: f.own ? feedAt(f.key) : 0, n: rows.length });
  // the open chat's threads keep their ranked order (`at` 0 above): only the mixed group is sorted by time
  rows.sort((a, b) => a.rank - b.rank || b.at - a.at || a.n - b.n);
  return rows.map((r) => r.item);
}
