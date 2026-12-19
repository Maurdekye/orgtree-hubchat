// What a feed's row in the chat list says (Hubchat 1.9.0, Mail hub feeds; design rev 14 section 5.1, mockup section 1).
// Which rows there are and in which order is lib/threads.ts `chatList`; the row is drawn by ChatList.tsx.
//
// ⚠ PURE: no imports but types and two pure modules, named with their extensions: Node's own test runner loads this
// file directly (tools/feeds-list.test.ts, tools/feeds-newchat.test.ts).
import type { Feed, FeedState } from "../api";
import { slugify } from "./chatkey.ts";
import { DRAFT_UNUSABLE } from "./threads.ts";

/** K60: the list's feeds plus the open window's row (`useFeedRow`) when that row is a feed confirmed in the create step
 *  and not posted to (`pending_create`), is the one on screen, and the list's own feeds don't hold its key. Otherwise
 *  the same array, so a list that adds nothing renders nothing new. Android passes no open key: there is no row there. */
export function withPendingFeed<F extends Pick<Feed, "key" | "pending_create">>(feeds: readonly F[], row: F | null, open: string | null): readonly F[] {
  if (!row || !open || row.key !== open || !row.pending_create || feeds.some((f) => f.key === open)) return feeds;
  return [...feeds, row];
}

/** The entries of a feed's menu, one rule for the list's row and Android's ⋮ menu of the open feed: Open (when the
 *  menu offers it), Copy mention, then a separator and Remove from list. A feed not created yet (`pending_create`) has
 *  no list entry to remove (K20, K60: the core does nothing for it), so neither of the last two. */
export function feedMenuShape(f: Pick<Feed, "pending_create">, withOpen: boolean): ("open" | "mention" | "sep" | "remove")[] {
  return [...(withOpen ? ["open" as const] : []), "mention", ...(f.pending_create ? [] : ["sep" as const, "remove" as const])];
}

/** A post its author removed, in the list as in the feed's view (K24). */
export const FEED_POST_REMOVED = "Post removed";

/** A feed row's words: its display name or `#slug`; the last post as "sender: text" (your own "You"); muted when there
 *  is no text to show (a removed post, no post yet); and its time, the core's `sort_at`: the time of the row's post (a
 *  subscribed feed's newest, an inspected feed's last one you saw: the row stays as you left it), the last visit only
 *  while no post is known (user 2026-12-19: opening a feed moves its row only for posts you hadn't seen). */
/** `quiet` (5b, K56 point 2): a subscribed feed in "Only mentions and replies" mode with no unread reference: its
 *  number stays, grey and not bold; the normal badge while `unread_references` is above 0. */
export function feedRowView(f: Feed, name: (address: string) => string): { name: string; sender: string | null; text: string; muted: boolean; time: string | null; state: FeedState; quiet: boolean } {
  const last = f.last;
  const time = f.state === "subscribed" ? last?.at ?? f.sort_at : f.sort_at ?? last?.at ?? null;
  const quiet = f.state === "subscribed" && f.references_only === true && !(f.unread_references > 0);
  const base = { name: f.name || "#" + f.slug, time, state: f.state, quiet };
  // no last post here: "No posts yet" only when this device knows the feed has none (B1's `Feed.empty`, optional until
  // it lands); a feed listed from another device may have posts this one never stored: a blank line, the time kept
  if (!last) return (f as Feed & { empty?: boolean }).empty === true ? { ...base, sender: null, text: "No posts yet", muted: true } : { ...base, sender: null, text: "", muted: false };
  if (last.removed) return { ...base, sender: null, text: FEED_POST_REMOVED, muted: true };
  const text = last.preview || (last.files ? last.files + (last.files === 1 ? " file" : " files") : "");
  return { ...base, sender: last.outgoing ? "You" : name(last.from), text, muted: false };
}

// ---------------------------------------------------------------- New chat (design 5.2, mockup section 6)

/** Why no feed can be created now: none of your hubs is connected with feed support. */
export const FEED_CREATE_NO_HUB = "None of your connected hubs has feeds yet (they need Mail hub 2.11.0 or later).";
/** A feed's display name is one line of at most this many characters (design 4.1; the profile's name fields). */
export const FEED_NAME_MAX = 48;
/** Why a longer name can't be confirmed: the core's words (B4's set-name). */
export const FEED_NAME_TOO_LONG = "A feed's name is one line of up to 48 characters.";

type FeedHubLike = { url: string; state: string; features?: readonly string[] | null; hub_id?: string | null };
/** A hub id as the hub and the core may write it: no hyphens, lowercase. */
const idOf = (id: string) => id.replace(/-/g, "").toLowerCase();
/** Whether a found feed is on this hub: by the hub's id once it has said it (one hub under two URLs is one hub, K20),
 *  else by its URL. */
const onHub = (f: { hub: string; hub_id?: string | null }, h: FeedHubLike) => (h.hub_id && f.hub_id ? idOf(h.hub_id) === idOf(f.hub_id) : f.hub === h.url);

/** The hubs a feed can be created on: connected (so enabled) and with the `feeds` feature, in the hubs' own order; a
 *  hub saved under two URLs once, under its first such URL (K20, K34). */
export function feedHubs<H extends FeedHubLike>(hubs: readonly H[]): H[] {
  const seen = new Set<string>();
  return hubs.filter((h) => {
    if (h.state !== "connected" || !(h.features || []).includes("feeds")) return false;
    const id = h.hub_id ? "id:" + idOf(h.hub_id) : "url:" + h.url;
    if (seen.has(id)) return false;
    seen.add(id);
    return true;
  });
}

/** New chat's feed part for what was typed: the feeds found (B1's `findFeeds`: yours first, then the others on your
 *  hubs) and one "Create #slug…" entry while at least one hub with feeds has no feed of the slug the text becomes
 *  (K34: two hubs can each have a #build); off, with the reason, when no hub can take a feed. A leading `#` is the
 *  slug's mark, not part of the name. */
export function newChatFeeds<T extends { slug: string; hub: string; hub_id?: string | null }>(typed: string, hits: readonly T[], hubs: readonly FeedHubLike[]):
  { slug: string; hits: readonly T[]; create: { label: string; slug: string; name: string; off: string | null } | null } {
  const name = typed.trim().replace(/^#/, "");
  const slug = slugify(name);
  const list = feedHubs(hubs);
  const free = list.some((h) => !hits.some((f) => f.slug === slug && onHub(f, h)));
  const create = slug && (free || !list.length)
    ? { label: "Create #" + slug + "…", slug, name, off: list.length ? null : FEED_CREATE_NO_HUB } : null;
  return { slug, hits, create };
}

/** The create step: the name typed, the slug it gets and the hint under the field, the hub (a dropdown when there are
 *  several hubs with feeds; a plain label for one), the warning line naming it, and whether Create is on. The hub is
 *  the one chosen, else the first that has no feed of this slug among `taken` (the feeds New chat found), else the
 *  first (K34); one that has it stays in the list, and Create then offers to open it. `name`: the display name to
 *  send, null when it is the slug itself (the feed then shows `#slug`). A name longer than FEED_NAME_MAX characters
 *  (it can come from the search box, which has no limit) can't be confirmed. */
export function feedCreateView<H extends FeedHubLike & { name: string }>(typed: string, hubs: readonly H[], chosen: string | null, taken: readonly { slug: string; hub: string; hub_id?: string | null }[] = []):
  { slug: string; hint: string; name: string | null; pick: boolean; hubs: H[]; hub: H | null; warning: string; can: boolean } {
  const list = feedHubs(hubs);
  const text = typed.trim(), slug = slugify(text);
  const hub = list.find((h) => h.url === chosen) ?? list.find((h) => !taken.some((f) => f.slug === slug && onHub(f, h))) ?? list[0] ?? null;
  const long = [...text].length > FEED_NAME_MAX;
  const hint = long ? FEED_NAME_TOO_LONG : slug ? "Its id will be #" + slug + ". The id never changes; the name can." : text ? DRAFT_UNUSABLE : "";
  return {
    slug, hint, name: text && text !== slug ? text : null, pick: list.length > 1, hubs: list, hub,
    warning: hub ? "Everyone on " + hub.name + " can read and post, including future members." : FEED_CREATE_NO_HUB,
    can: !!slug && !!hub && !long,
  };
}
