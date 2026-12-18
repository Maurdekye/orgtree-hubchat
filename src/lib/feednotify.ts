// A feed's notifications in Hubchat Web (Feeds B3; clarifications P3, K26, K33). The hub words and sends the Web Push;
// the service worker shows it unchanged (web/sw.template.js). The page reads a tapped one's address (navigateFeed) and
// closes what was read here (feedTagsToClose, src/web/webApi.ts).
//
// ⚠ PURE: tools/feed-web-push.test.ts runs this file in Node, so its imports name their files with the extension.
import { feedKey, feedOf } from "./feedkey.ts";

/** The feed a push's `navigate` address names: `<app>#/feed/<hub_id>/<slug>` (P3, K19). Its key; null for any other
 *  address (the bare app address of several feeds or of preview off) or one that names no valid feed. */
export function navigateFeed(address: string): string | null {
  const m = /#\/feed\/([^/?#]+)\/([^/?#]+)$/.exec(address);
  if (!m) return null;
  let hub: string, slug: string;
  try { hub = decodeURIComponent(m[1]); slug = decodeURIComponent(m[2]); } catch { return null; }
  const key = feedKey(hub, slug);
  return feedOf(key) ? key : null;
}

/** What the page knows of a feed for its notifications (`Feed`'s fields). */
export interface FeedUnread {
  key: string; slug: string; unread: number; state: "subscribed" | "inspecting";
  /** 5b (data model rev 7): only mentions and replies notify; with `unread_references`, what would alert. */
  references_only: boolean; unread_references: number;
}

/** "Unread that would alert" (5b, data model rev 7): every unread post, or the unread references under the choice. */
export function alertingUnread(f: FeedUnread): number {
  if (f.state !== "subscribed") return 0;
  return f.references_only ? f.unread_references : f.unread;
}

const ALL = "\u0000all";

/** The browser notifications to close after the feed list changed: a feed's `hf-<slug>` once every feed with that slug
 *  (the tag has no hub) went from unread posts to none, `hf-many` once the subscribed feeds did, and `hc-new` (preview
 *  off, chats and feeds alike) when, besides, no chat has unread messages. Only a drop to 0 closes: a push can show
 *  before the page has heard of its post, and a list change in between must not close it. `prev` is the last
 *  answer's `next`. */
export function feedTagsToClose(prev: ReadonlyMap<string, number>, feeds: readonly FeedUnread[], chatUnread: number): { tags: string[]; next: Map<string, number> } {
  const next = new Map<string, number>();
  let all = 0;
  for (const f of feeds) {
    // 5b: what would alert (the unread references under the choice) keeps a notification open
    next.set(f.slug, (next.get(f.slug) ?? 0) + (f.state === "subscribed" ? alertingUnread(f) : f.unread));
    if (f.state === "subscribed") all += alertingUnread(f);
  }
  next.set(ALL, all);
  const tags: string[] = [];
  for (const [slug, was] of prev) {
    if (slug === ALL || was === 0 || (next.get(slug) ?? 0) > 0) continue;
    tags.push("hf-" + slug);
  }
  if ((prev.get(ALL) ?? 0) > 0 && all === 0) {
    tags.push("hf-many");
    if (chatUnread === 0) tags.push("hc-new");
  }
  return { tags, next };
}

// ---- a feed link (K19, K33)

/** What a link or a tapped notification says when its feed can't open (clarification K19): a
 *  toast, as a chat link's; nothing opens and the list stays. `unavailable` says the core's own reason. */
export const FEED_LINK_TEXT = {
  missing: "That feed link names a feed that doesn't exist.",
  gone: "That feed was removed.",
  bad: "That feed link doesn't name a feed.",
} as const;

const FEED_LINK = /^hubchat:\/\/feed\/?(\?|#|$)/i;

/** A feed link's feed: `hubchat://feed?hub=<hub_id>&feed=<slug>` (feedkey.ts `feedLink`). "bad": a feed link that names no
 *  valid feed; null: not a feed link. A link of the tray, the Jump List or Android's shortcuts also names its identity
 *  (`&owner=`, K53): one that isn't `currentOwner` names no feed here, as chatlink.ts treats such a chat link; a link
 *  without it, or no `currentOwner` given, is not checked (K19). */
export function feedLinkTarget(link: string, currentOwner?: string): { hubId: string; slug: string } | "bad" | null {
  const t = link.trim();
  if (!FEED_LINK.test(t)) return null;
  try {
    const u = new URL(t);
    const owner = u.searchParams.get("owner");
    if (owner !== null && currentOwner !== undefined && owner !== currentOwner) return "bad";
    const hubId = u.searchParams.get("hub") ?? "", slug = u.searchParams.get("feed") ?? "";
    const f = feedOf(feedKey(hubId, slug));
    return f && f.hubId === hubId && f.slug === slug ? f : "bad";
  } catch { return "bad"; }
}

/** The toast for an `openFeed` answer that opened nothing. */
export function feedOpenFailText(res: { result: "missing" | "gone" } | { result: "unavailable"; reason: string }): string {
  return res.result === "unavailable" ? res.reason : FEED_LINK_TEXT[res.result];
}
