// What a feed is called (Hubchat 1.9.0, Mail hub 2.11.0 feeds; team model feeds-data-model.md rev 2).
//
// - Its KEY is `#<hub_id>/<slug>`: the hub's own full id from /healthz and the feed's slug. A client address never
//   holds a `#`, so a feed key is never a chat key (`<address>` or `<address>/<thread>`, ./chatkey). A feed key does
//   hold a `/`: ask `isFeedKey` before the chat helpers. The same slug on two hubs is two keys.
// - Its MENTION is `@feed:<hub>/<slug>` (clarification K18): `<hub>` is the hub's short name (`star-hub`), with digits
//   of its id when two of the writer's hubs share the name (`star-hub_c4d1e2`); for a hub that announces none, the
//   first 8 digits of its id, longer while two of the writer's hubs share them. Finding a mention in text is
//   ./feedRefs (B2); resolving it against our hubs is the core's (`api.feedRefs`, hub_names.rs; these are its twins).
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

/** A hub as mentions need it. `former_slugs`: its earlier short names. `unknown`: it never told its names, so it may
 *  have any. */
export interface MentionHub { hub_id?: string | null; slug?: string | null; former_slugs?: readonly string[]; unknown?: boolean }
const named = (h: MentionHub, name: string) => h.slug === name || !!h.former_slugs?.includes(name);
/** One hub saved under two addresses and known through one is known. */
const untold = (h: MentionHub, hubs: readonly MentionHub[]) => !!h.unknown && !(h.hub_id && hubs.some((o) => !o.unknown && o.hub_id && hex(o.hub_id) === hex(h.hub_id!)));

/** The hub part of a mention of a feed on `hubId`, written against the writer's own hubs (K18). */
export function feedMentionHub(hubId: string, mine: readonly MentionHub[]): string {
  const own = hex(hubId), others = mine.filter((h) => !h.hub_id || hex(h.hub_id) !== own);
  const digits = (from: number, among: readonly MentionHub[]) => {
    let n = from;
    while (n < 32 && among.some((h) => hex(h.hub_id || "").startsWith(own.slice(0, n)))) n += 4;
    return own.slice(0, Math.min(n, 32));
  };
  const name = mine.find((h) => h.hub_id && h.slug && hex(h.hub_id) === own)?.slug;
  if (!name) return digits(8, others);
  const same = others.filter((h) => named(h, name) || untold(h, mine));
  return same.length ? name + "_" + digits(6, same) : name;
}

export function feedMention(hubId: string, slug: string, mine: readonly MentionHub[]): string {
  return "@feed:" + feedMentionHub(hubId, mine) + "/" + slug;
}

/** The reader's hubs a mention's hub part (null: the bare form) can mean (K18), each hub once: more than one only for the
 *  bare form without `via`, the hub that carried the text. `writerOn`: whether the writer is on a hub; null: the reader
 *  wrote it. A short name in someone else's text counts only where its writer is: another hub may have the same name. */
export function mentionHubs<H extends MentionHub>(part: string | null, hubs: readonly H[], via: H | null, writerOn: ((h: H) => boolean) | null): H[] | "no_hub" | "ambiguous" | "unproven" | "unsure" {
  const once = (fits: (h: H) => boolean) => hubs.filter((h, i) => h.hub_id && fits(h) && !hubs.slice(0, i).some((o) => o.hub_id && fits(o) && hex(o.hub_id) === hex(h.hub_id!)));
  if (part === null) { const all = once((h) => !via || h === via); return all.length ? all : "no_hub"; }
  const id = /^(?:.*_)?([0-9a-f]{6,32})$/.exec(part);
  const byId = !!id && (part.includes("_") || part.length >= 8);
  let hits = once((h) => (byId ? hex(h.hub_id!).startsWith(id![1]!) : named(h, part)));
  if (!byId && writerOn) {
    const on = (h: H) => h === via || writerOn(h);
    const there = hits.filter((h) => hubs.some((o) => o.hub_id && hex(o.hub_id) === hex(h.hub_id!) && on(o)));
    if (!there.length) return hubs.some((h) => untold(h, hubs) && on(h)) ? "unsure" : hits.length ? "unproven" : "no_hub";
    hits = there;
  } else if (!byId && hits.length < 2 && hubs.some((h) => untold(h, hubs))) return "unsure";
  return hits.length === 1 ? hits : hits.length ? "ambiguous" : "no_hub";
}

export function feedLink(hubId: string, slug: string): string {
  return "hubchat://feed?hub=" + encodeURIComponent(hubId) + "&feed=" + encodeURIComponent(slug);
}
