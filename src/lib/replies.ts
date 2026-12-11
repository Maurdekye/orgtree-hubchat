// Multi-reply (user 2026-10-11 13:18Z): one message may answer several. Its
// reply_to stays the first, so everything that knows a single reply keeps
// working; `replies` lists them all, in timeline order, only when there are
// two or more.
import type { Message } from "../api";

/** Every message this one answers, oldest first (empty: not a reply). */
export function replyIds(m: Pick<Message, "reply_to" | "replies">): string[] {
  if (m.replies && m.replies.length > 1) return m.replies;
  return m.reply_to ? [m.reply_to] : [];
}

/** How many quotes (or reply chips) show before the rest fold into "and N
 *  more": up to three show whole, a longer list shows its first two. */
export function foldAt(n: number): number {
  return n > 3 ? 2 : n;
}

/** The messages in `msgs` that reply to message `id`, a multi-reply among them, in the order given (the chat's,
 *  oldest first): what a message's Info tab lists under Replies. */
export function repliesTo<T extends Pick<Message, "id" | "reply_to" | "replies">>(id: string, msgs: readonly T[]): T[] {
  return msgs.filter((m) => m.id !== id && replyIds(m).includes(id));
}

/** One page of a chat as `api.chat` reads it: oldest first, the newest `limit` messages before `before` and none
 *  older than `from`. */
export type ChatPage<T> = (o: { before?: T | null; from: T; limit: number }) => Promise<T[]>;

/** The whole chat from message `from` on, oldest first, read a page of `size` at a time from the newest back (a
 *  page is capped, so one read misses whatever lies further back). Pages chain on the oldest message read so far,
 *  by time then id as the core pages, so none is skipped or read twice; a short page, or one that reaches `from`,
 *  is the last. */
export async function chatFrom<T extends { id: string }>(from: T, page: ChatPage<T>, size = 200): Promise<T[]> {
  const out: T[][] = [];
  let before: T | null = null;
  for (;;) {
    const p = await page({ before, from, limit: size });
    out.unshift(p);
    if (p.length < size || !p.length || p[0].id === from.id) break;
    before = p[0];
  }
  return out.flat();
}
