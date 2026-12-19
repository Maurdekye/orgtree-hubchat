// The Directory's Feeds filter (the user's request 2026-12-19 14:15:55Z; the lead's round 2): the rules of its rows,
// pure. The visit browses each hub's first page once (`findFeeds("")`); typing narrows what it has at once, by any part
// of a name or slug, and the hub's own search (a prefix, per typed pause) adds what lies past that page.
import type { FeedHit } from "../api";

/** What the visit has, newest answer per key, in the order first seen (a later answer replaces its row in place). */
export function mergeFeedHits(prev: readonly FeedHit[], add: readonly FeedHit[]): FeedHit[] {
  const out = [...prev];
  for (const h of add) {
    const i = out.findIndex((x) => x.key === h.key);
    if (i >= 0) out[i] = h; else out.push(h);
  }
  return out;
}

/** The rows: those whose display name or slug contains what is typed (any case, a leading `#` is the slug's mark), on
 *  the hub chosen by its id (a hub counts once however many saved addresses reach it, `find_feeds`). */
export function dirFeedRows(seen: readonly FeedHit[], q: string, hubId: string | null): FeedHit[] {
  const qq = q.trim().replace(/^#/, "").toLowerCase();
  return seen.filter((h) => (!hubId || h.hub_id === hubId) && (!qq || h.slug.includes(qq) || (h.name ?? "").toLowerCase().includes(qq)));
}

/** The header under Feeds: the visit's total, whatever is typed or chosen, worded as the contacts' line. */
export function feedsCountLine(n: number, hubCount: number): string {
  return n + (n === 1 ? " feed" : " feeds") + " on your " + (hubCount > 1 ? "hubs" : "hub");
}

/** The connected hubs with feeds whose answer failed, with why (New chat's line). A hub without feeds stays silent. */
export function unansweredFeedHubs(unavailable: readonly { hub: string; reason: string }[], hubs: readonly { url: string; name: string; state: string; features?: readonly string[] }[]): { hub: string; name: string; reason: string }[] {
  return unavailable.flatMap((u) => {
    const h = hubs.find((x) => x.url === u.hub);
    return h && h.state === "connected" && h.features?.includes("feeds") ? [{ hub: u.hub, name: h.name, reason: u.reason }] : [];
  });
}
