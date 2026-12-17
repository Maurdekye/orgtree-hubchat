// What a feed's row in the chat list says (Hubchat 1.9.0, Mail hub feeds; design rev 14 section 5.1, mockup section 1).
// Which rows there are and in which order is lib/threads.ts `chatList`; the row is drawn by ChatList.tsx.
//
// ⚠ PURE: no imports but types and two pure modules, named with their extensions: Node's own test runner loads this
// file directly (tools/feeds-list.test.ts, tools/feeds-newchat.test.ts).
import type { Feed, FeedState } from "../api";
import { slugify } from "./chatkey.ts";
import { DRAFT_UNUSABLE } from "./threads.ts";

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

// ---------------------------------------------------------------- New chat (design 5.2, mockup section 6)

/** Why no feed can be created now: none of your hubs is connected with feed support. */
export const FEED_CREATE_NO_HUB = "None of your connected hubs supports feeds.";
/** The hubs a feed can be created on: connected (so enabled) and with the `feeds` feature, in the hubs' own order. */
export function feedHubs<H extends { state: string; features?: readonly string[] | null }>(hubs: readonly H[]): H[] {
  return hubs.filter((h) => h.state === "connected" && (h.features || []).includes("feeds"));
}

/** New chat's feed part for what was typed: the feeds found (B1's `findFeeds`: yours first, then the others on your
 *  hubs) and, when none of them has the slug the text becomes, one "Create #slug…" entry (off, with the reason, when
 *  no hub can take a feed). A leading `#` is the slug's mark, not part of the name. */
export function newChatFeeds<T extends { slug: string }>(typed: string, hits: readonly T[], hubs: readonly { state: string; features?: readonly string[] | null }[]):
  { slug: string; hits: readonly T[]; create: { label: string; slug: string; name: string; off: string | null } | null } {
  const name = typed.trim().replace(/^#/, "");
  const slug = slugify(name);
  const create = slug && !hits.some((h) => h.slug === slug)
    ? { label: "Create #" + slug + "…", slug, name, off: feedHubs(hubs).length ? null : FEED_CREATE_NO_HUB } : null;
  return { slug, hits, create };
}

/** The create step: the name typed, the slug it gets and the hint under the field, the hub (a dropdown when there are
 *  several hubs with feeds, set to the first; a plain label for one), the warning line naming it, and whether Create
 *  is on. `name`: the display name to send, null when it is the slug itself (the feed then shows `#slug`). */
export function feedCreateView<H extends { url: string; name: string; state: string; features?: readonly string[] | null }>(typed: string, hubs: readonly H[], chosen: string | null):
  { slug: string; hint: string; name: string | null; pick: boolean; hubs: H[]; hub: H | null; warning: string; can: boolean } {
  const list = feedHubs(hubs);
  const hub = list.find((h) => h.url === chosen) ?? list[0] ?? null;
  const text = typed.trim(), slug = slugify(text);
  const hint = slug ? "Its id will be #" + slug + ". The id never changes; the name can." : text ? DRAFT_UNUSABLE : "";
  return {
    slug, hint, name: text && text !== slug ? text : null, pick: list.length > 1, hubs: list, hub,
    warning: hub ? "Everyone on " + hub.name + " can read and post, including future members." : FEED_CREATE_NO_HUB,
    can: !!slug && !!hub,
  };
}
