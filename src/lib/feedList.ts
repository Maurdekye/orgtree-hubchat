// What a feed's row in the chat list says (Hubchat 1.9.0, Mail hub feeds; design rev 14 section 5.1, mockup section 1).
// Which rows there are and in which order is lib/threads.ts `chatList`; the row is drawn by ChatList.tsx.
//
// ⚠ PURE: no imports but types. Node's own test runner loads this file directly (tools/feeds-list.test.ts).
import type { Feed, FeedState } from "../api";

/** A post its author removed, in the list as in the feed's view (K24). */
export const FEED_POST_REMOVED = "Post removed";

/** A feed row's words: its display name or `#slug`; the last post as "sender: text" (your own "You"); muted when there
 *  is no text to show (a removed post, no post yet); and its time: a subscribed feed's newest post, an inspected
 *  feed's last visit (the row stays as you left it, with the last post you saw and the time you last read it). */
export function feedRowView(f: Feed, name: (address: string) => string): { name: string; sender: string | null; text: string; muted: boolean; time: string | null; state: FeedState } {
  const last = f.last;
  const time = f.state === "subscribed" ? last?.at ?? f.sort_at : f.sort_at ?? last?.at ?? null;
  const base = { name: f.name || "#" + f.slug, time, state: f.state };
  if (!last) return { ...base, sender: null, text: "No posts yet", muted: true };
  if (last.removed) return { ...base, sender: null, text: FEED_POST_REMOVED, muted: true };
  const text = last.preview || (last.files ? last.files + (last.files === 1 ? " file" : " files") : "");
  return { ...base, sender: last.outgoing ? "You" : name(last.from), text, muted: false };
}
