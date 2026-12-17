// What a feed is called (Hubchat 1.9.0, Mail hub 2.11.0 feeds; team model feeds-data-model.md rev 2).
//
// - Its KEY is `#<hub_id>/<slug>`: the hub's own full id from /healthz and the feed's slug. A client address never
//   holds a `#`, so a feed key is never a chat key (`<address>` or `<address>/<thread>`, ./chatkey). A feed key does
//   hold a `/`: ask `isFeedKey` before the chat helpers. The same slug on two hubs is two keys.
// - Its MENTION is `@feed:<h>/<slug>` (clarification K18): `<h>` is the first 8 lowercase hex digits of the hub id
//   without hyphens; when two of the writer's hubs share them, both are written longer, 4 digits at a time, up to all
//   32. Reading a mention in text is ./feedRefs (B2); resolving it against our hubs is the core's (`api.feedRefs`).
// - Its LINK is `hubchat://feed?hub=<hub_id>&feed=<slug>` (lead 2026-12-17, question 2 = A); Hubchat Web uses
//   `#/feed/<hub_id>/<slug>`.
import { validThread } from "./chatkey.ts";

/** A feed's slug follows the thread name rule (design 4.1): lowercase letters and digits in groups joined by single
 *  hyphens, 1 to 64. */
export const validFeedSlug = validThread;

const validHubId = (id: string) => id.length > 0 && !/[\s/#?&]/.test(id);

export function feedKey(hubId: string, slug: string): string {
  return "#" + hubId + "/" + slug;
}

export function feedOf(key: string): { hubId: string; slug: string } | null {
  if (!key.startsWith("#")) return null;
  const cut = key.lastIndexOf("/");
  if (cut < 1) return null;
  const hubId = key.slice(1, cut), slug = key.slice(cut + 1);
  return validHubId(hubId) && validFeedSlug(slug) ? { hubId, slug } : null;
}

export function isFeedKey(key: string): boolean {
  return feedOf(key) !== null;
}

const hex = (id: string) => id.toLowerCase().replace(/-/g, "");

/** The hub part of a mention of a feed on `hubId`, written against the writer's own hubs (K18). */
export function feedMentionHub(hubId: string, myHubIds: readonly string[]): string {
  const own = hex(hubId);
  const others = [...new Set(myHubIds.map(hex))].filter((h) => h !== own);
  for (let n = 8; n < 32; n += 4) {
    const p = own.slice(0, n);
    if (!others.some((o) => o.startsWith(p))) return p;
  }
  return own.slice(0, 32);
}

export function feedMention(hubId: string, slug: string, myHubIds: readonly string[]): string {
  return "@feed:" + feedMentionHub(hubId, myHubIds) + "/" + slug;
}

export function feedLink(hubId: string, slug: string): string {
  return "hubchat://feed?hub=" + encodeURIComponent(hubId) + "&feed=" + encodeURIComponent(slug);
}
