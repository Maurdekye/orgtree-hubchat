// Reopening Hubchat brings back the chat that was open (user 2026-10-09 19:00Z); a feed too (K62, the user
// 2026-12-19 07:40:09Z). The decision is pure here; the hook that keeps the key per identity and runs it is
// `useLastChat` (./visibility.ts).
import { isFeedKey } from "./feedkey.ts";

/** open: open the kept key now. skip: the restore is over without opening anything. wait: decide again when the
 *  list it needs has loaded. */
export type LastChatVerdict = "open" | "skip" | "wait";

export interface LastChatAt {
  /** The kept key (`hubchat.lastchat.<me>`), null when none. */
  kept: string | null;
  /** A start take (a link, a tapped notification) found something: it wins. */
  took: boolean;
  /** What is open now (null: the list). */
  current: string | null;
  /** Something else is in front (an overlay, a join, a deeper screen). */
  busy: boolean;
}

export interface LastChatLists {
  chats: readonly { peer: string }[];
  threads: readonly { key: string; open: boolean }[];
  feeds: readonly { key: string }[];
  feedsReady: boolean;
}

/** Is the kept key restorable now? Only after the takes, with nothing else opened, and only while the list holds it
 *  (a deleted chat, a gone contact, a closed thread doesn't come back). */
export function lastChatVerdict(at: LastChatAt, l: LastChatLists): LastChatVerdict {
  const p = at.kept;
  if (at.took || !p || at.current !== null || at.busy) return "skip";
  // a feed (K62): the chat's rule on the feeds list, once it has loaded; one not created yet is there only while a post
  // waits in it (K60). A chat's restore never waits for the feeds.
  if (isFeedKey(p)) return !l.feedsReady ? "wait" : l.feeds.some((f) => f.key === p) ? "open" : "skip";
  // an open thread without a message here has no summary, and is still a chat that was open (docs/threads.md)
  return l.chats.some((c) => c.peer === p) || l.threads.some((t) => t.key === p && t.open) ? "open" : "skip";
}
