// The feed view's rules (Feeds B3; design 5.3, mockup sections 3 and 7): what rows the timeline shows, what scrolling
// near its top loads, the up jump, and the design's texts. FeedView.tsx draws them; the follow-bottom module alone
// writes the timeline's scrollTop (docs/follow-bottom.md).
//
// ⚠ PURE: tools/feed-view.test.ts runs this file in Node, so its imports name their files with the extension.
import type { FeedPost, FeedState } from "../api";
import { dayStart } from "./format.ts";
import { feedMenuShape } from "./feedList.ts";

/** A run of posts from one sender: as a chat's run (Conversation's GROUP_GAP). */
export const FEED_GROUP_GAP = 5 * 60000;
/** How near the top a scroll loads the next page: as a chat's older history. */
export const NEAR_TOP = 400;
/** The dashed line over posts a jump skipped; its "Show" control follows it. */
export const SKIPPED_TEXT = "Earlier posts you've read";

export type FeedRow =
  /** The unread divider: `n` unread posts not loaded, across every gap. At the top of what is loaded, one at a time. */
  | { k: "divider"; n: number }
  | { k: "day"; t: number }
  /** "N unread since you last looked", above the oldest loaded post that was unread. */
  | { k: "since"; n: number }
  /** Read posts a jump skipped lie between the post before and `above`. */
  | { k: "skipped"; above: string }
  /** `first`: the post starts a run (its sender's avatar and name). */
  | { k: "post"; post: FeedPost; first: boolean };

const wasUnread = (p: FeedPost) => p.was_unread || p.unread;
/** K64: what "N unread since you last looked" counts: a post unread when the reader came to it, not removed, and not
 *  one that arrived in front of the reader (`inFront`). The window opens on the first such post. */
export const countsSince = (p: FeedPost, inFront: ReadonlySet<string>): boolean => !p.removed && !inFront.has(p.id) && wasUnread(p);

/** The timeline's rows, oldest first. A run is one sender's posts (the same address AND owner, own posts apart), less than
 *  FEED_GROUP_GAP apart. Your own posts compare the address only: one queued, or taken before the hub's copy came, has no
 *  owner yet (author_ref empty). Any row between two posts (a day, the line, the dashed line) starts a new run. The "since" line is
 *  left out while the divider would stand right above the same post (lead ruling A on mae83a950a7a1): the divider marks
 *  the place. */
const NO_IDS: ReadonlySet<string> = new Set();
/** K64: `inFront` holds the posts that arrived in front of the reader this window (FeedView keeps them). */
export function feedRows(tl: { posts: readonly FeedPost[]; unread_behind: number }, inFront: ReadonlySet<string> = NO_IDS): FeedRow[] {
  const out: FeedRow[] = [];
  if (tl.unread_behind > 0) out.push({ k: "divider", n: tl.unread_behind });
  const counts = (p: FeedPost) => countsSince(p, inFront);
  const since = tl.posts.filter(counts).length;
  const sinceAt = tl.posts.findIndex(counts);
  const showSince = since > 0 && !(tl.unread_behind > 0 && sinceAt === 0);
  let day = 0;
  let prev: FeedPost | null = null;
  tl.posts.forEach((p, i) => {
    const t = Date.parse(p.at), d = dayStart(t);
    if (d !== day) { out.push({ k: "day", t }); day = d; prev = null; }
    if (p.skipped_above) { out.push({ k: "skipped", above: p.id }); prev = null; }
    if (showSince && i === sinceAt) { out.push({ k: "since", n: since }); prev = null; }
    const q: FeedPost | null = prev;
    const first = !q || q.outgoing !== p.outgoing || q.from !== p.from || (!p.outgoing && q.author_ref !== p.author_ref) || t - Date.parse(q.at) > FEED_GROUP_GAP;
    out.push({ k: "post", post: p, first });
    prev = p;
  });
  return out;
}

export type TopAction = "unread" | "older" | null;

/** What a scroll event near the top loads. With unread posts behind it is the next unread page, and only when the
 *  reader moved up themselves (reading, and higher than at the last event): those posts count as read once loaded, so
 *  no write of the module's (an open, a page kept in place) may load them. Never an older page then: one scroll never
 *  loads both. With none behind, older history pages back as in a chat, on any scroll near the top. */
export function topAction(o: { top: number; prevTop: number; following: boolean; unreadBehind: number; older: number; busy: boolean }): TopAction {
  if (o.busy || o.top >= NEAR_TOP) return null;
  if (o.unreadBehind > 0) return !o.following && o.top < o.prevTop ? "unread" : null;
  return o.older > 0 ? "older" : null;
}

/** A window too short to scroll: the next older page, as a chat does, so it can scroll. Unread posts behind wait for the
 *  reader (the divider shows, mockup 7 A). */
export function fillAction(o: { fits: boolean; unreadBehind: number; older: number; busy: boolean }): "older" | null {
  return o.fits && !o.busy && o.unreadBehind === 0 && o.older > 0 ? "older" : null;
}

/** The up jump (mockup 7): the jump-to-newest control mirrored, while unread posts lie behind, with their count. */
export function upJump(n: number): { show: boolean; count: number; label: string } {
  const label = "Jump to the unread posts further up";
  return n > 0 ? { show: true, count: n, label: label + ", " + (n > 99 ? "99+" : String(n)) + " unread" } : { show: false, count: 0, label };
}

/** A feed's name: its display name, else `#slug` (design 5.1). */
export const feedTitle = (f: { name: string | null; slug: string }): string => f.name || "#" + f.slug;
/** (5b, K56) A subscribed feed in "Only mentions and replies" mode: the header's line and the badge's tooltip. */
export const FEED_QUIET_LINE = "Subscribed · only mentions and replies notify";
/** The header's state line (design 5.3); the hub follows it. `referencesOnly`: `Feed.references_only` (5b). */
export const feedStatusLine = (s: FeedState, referencesOnly = false): string =>
  (s === "subscribed" ? (referencesOnly ? FEED_QUIET_LINE : "Subscribed") : "Inspecting · no notifications");

/** One entry of the Subscribed button's menu (5b, K56 point 3). `icon` names a lib/icons icon: the current mode
 *  carries the check; `title` is a disabled entry's reason. */
export interface SubscribedEntry { choice: "all" | "references" | "unsubscribe"; label: string; icon: "check" | "bell" | "at" | "close"; current: boolean; disabled: boolean; title: string | undefined }
/** K65: the desktop feed header's buttons after Subscribe, in the chat header's order: `history` "Re-fetch posts",
 *  `copy` "Copy mention", `info`, `close` "Remove from list". The feed's menu's one rule (`feedMenuShape`, K60) decides
 *  Copy mention and Remove from list; Re-fetch is there for a feed that exists on its hub: not one that isn't created
 *  yet (nothing to fetch), nor one that is gone. Android's ⋮ menu of the open feed takes the same Re-fetch rule. */
export type FeedHeaderButton = "refetch" | "mention" | "info" | "remove";
export function feedHeaderShape(f: { pending_create?: boolean; gone?: boolean }): FeedHeaderButton[] {
  const menu = feedMenuShape({ pending_create: !!f.pending_create }, false);
  return [...(menu.includes("remove") && !f.gone ? ["refetch" as const] : []), "mention", "info", ...(menu.includes("remove") ? ["remove" as const] : [])];
}
/** K65 (09:21Z): a feed whose controls are off (`Feed.unavailable`) answers a Re-fetch with that reason and asks
 *  nothing (the core's load would answer without an error, as if a hub had been asked). Null: ask. */
export function feedRefetchOff(f: { unavailable?: string | null }): string | null {
  return f.unavailable || null;
}
/** K65: the Re-fetch button's title and the ⋮ menu entry. */
export const FEED_REFETCH_LABEL = "Re-fetch posts";
/** K65: what a finished Re-fetch of a feed says: N is the number of posts the window holds afterwards that it didn't
 *  hold before. */
export function feedRefetchText(n: number): string {
  return n === 0 ? "No missing posts found." : n === 1 ? "Found 1 new post." : `Found ${n} new posts.`;
}

/** The Subscribed button's menu: All posts, Only mentions and replies, a separator, Unsubscribe (K56 point 3). On a
 *  hub without `feed_references` (`references_unavailable`, data model rev 7) both choices are disabled with its
 *  reason and nothing is emulated; Unsubscribe always works. Absent fields (a Feed from before rev 7) are false. */
export function subscribedMenu(f: { references_only?: boolean; references_unavailable?: string | null }): (SubscribedEntry | "sep")[] {
  const refs = f.references_only === true, why = f.references_unavailable ?? undefined;
  const choice = (c: "all" | "references", label: string, icon: "bell" | "at", current: boolean): SubscribedEntry =>
    ({ choice: c, label, icon: current ? "check" : icon, current, disabled: !!why, title: why });
  return [
    choice("all", "All posts", "bell", !refs),
    choice("references", "Only mentions and replies", "at", refs),
    "sep",
    { choice: "unsubscribe", label: "Unsubscribe", icon: "close", current: false, disabled: false, title: undefined },
  ];
}
/** What picking an entry does: set the flag (`feedSetReferencesOnly(key, set)`), unsubscribe, or nothing (the current
 *  mode, or a disabled choice). */
export function subscribedPick(e: SubscribedEntry): { set: boolean } | "unsubscribe" | null {
  if (e.choice === "unsubscribe") return "unsubscribe";
  if (e.current || e.disabled) return null;
  return { set: e.choice === "references" };
}
/** K62 (added 08:13Z): a window whose last load failed (`FeedTimeline.error`) asks again (`feedOpen`) on every `hub`
 *  event, whichever hub's, and on `attached`. Only while the window is read, and only while the error stands; one call
 *  per event. A window nobody reads asks nothing (K35). Any hub's event, not only the URL the row names: a hub saved
 *  under two addresses loads through whichever one connects (the core's `feed_route`), while `Feed.hub` names the first
 *  that reported it (`row_reach`). With no route the core answers on the device, without the network. */
export function feedReopenOnHub(o: { reading: boolean; error: string | null | undefined }): boolean {
  return o.reading && !!o.error;
}
/** K66 V5.3: the core's hole signal (`stale` on the feed's own event: the copy isn't current and the core stopped
 *  following the feed) asks `feedOpen` once at once when the window is being read; otherwise nothing, since the next
 *  return to reading asks anyway (K35). The core keeps the limit of one signal per feed in 10 s. */
export function feedOpenOnStale(o: { reading: boolean; stale: boolean }): boolean {
  return o.reading && o.stale;
}
/** K61: Subscribe is off until the feed's first post; the core answers `feedSubscribe` with the same sentence. */
export const FEED_SUBSCRIBE_PENDING = "Send the first post to create this feed, then subscribe.";
/** Why the header's Subscribe (and Subscribed) button is off, its `title` and accessible description; null: it is on.
 *  The hub's reason, then gone, then a feed that isn't created yet (K61). Only the button: reactions and the box keep
 *  their own rule (a pending feed keeps its composer). */
export function feedSubscribeWhy(f: { unavailable?: string | null; gone?: boolean; pending_create?: boolean }, hub: string): string | null {
  return f.unavailable ?? (f.gone ? "This feed was removed from " + hub + "." : f.pending_create ? FEED_SUBSCRIBE_PENDING : null);
}
export const feedPlaceholder = (slug: string, hub: string): string => `Message #${slug}. Everyone on ${hub} can read it.`;
export const feedFilesNote = (hub: string): string => `Everyone on ${hub} can open files you post here.`;
export const dividerText = (n: number): string => `${n} unread`;
export const sinceText = (n: number): string => `${n} unread since you last looked`;
