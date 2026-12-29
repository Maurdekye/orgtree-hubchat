// Feed mentions in text (Hubchat 1.9.0, Mail hub feeds; design rev 14 section 5.5, contract-clarifications K18).
//
// A feed is mentioned as `@feed:<hub>/<slug>`: `<hub>` is the hub's short name, or digits of its id (feedkey.ts
// `feedMention` writes them), and `@feed:<slug>` alone is accepted when typed by hand. The token is one more kind of Orgtree's reference grammar (orgtreeRefs.ts), so one
// scanner and one boundary rule serve every kind, and a feed token written right after an `@thread:` or `@ticket:`
// token is still found. Which hub a mention names, whether the feed exists and what it is called are the core's
// (`api.feedRefs`); this file only finds tokens in text and splits them. The `#` trigger is the composer's other
// way into the same list.
//
// The cases are the feeds team's shared fixture (tools/feed-mention-fixture.json; tools/feed-mentions.test.ts).
//
// ⚠ PURE: no imports but orgtreeRefs.ts and chatkey.ts, named with their extension: Node's own test runner loads this file directly.
import { contactOf } from "./chatkey.ts";
import { parseOref, scanOrefs } from "./orgtreeRefs.ts";

/** A feed token, split. `hub`: the hub part as written, null for the bare `@feed:<slug>`. */
export interface FeedToken { hub: string | null; slug: string; token: string }

/** A whole string that is exactly one feed token, or null. */
export function parseFeedToken(token: string): FeedToken | null {
  const o = parseOref(token);
  if (!o || o.kind !== "feed") return null;
  return { hub: o.org || null, slug: o.rest, token: o.token };
}

/** Every feed token in `text`, in order, at the offset it starts (the same scan as every other reference kind). */
export function scanFeedRefs(text: string): (FeedToken & { index: number })[] {
  return scanOrefs(text).filter(({ ref }) => ref.kind === "feed").map(({ index, ref }) => ({ index, hub: ref.org || null, slug: ref.rest, token: ref.token }));
}

/** What to ask the core about a message's mentions (`api.feedRefs`): each with the hub that carried the text and its
 *  writer, since a hub's short name in someone else's text counts only where they are (K18). A forward's text is its
 *  original author's, as far as this device knows them, and the hub that carried the forward says nothing about the
 *  hub the author meant. */
export function feedRefAsks(tokens: readonly string[], m: { hub: string | null; outgoing: boolean; peer: string; from?: string; forward?: { from?: string } | null }):
  { mention: string; via: string | null; writer: string | null }[] {
  const sender = m.outgoing ? null : m.from ?? contactOf(m.peer);
  const writer = m.forward ? m.forward.from ?? "" : sender;
  return tokens.map((mention) => ({ mention, via: writer !== sender && parseFeedToken(mention)?.hub ? null : m.hub, writer }));
}

/** Where `#` may open the feed list: the start of the text or of a line, after a space, or after an opening bracket
 *  or quote (design 5.5). Never inside a word, a link or after `\`. */
const HASH_BEFORE = /[\s([{"'“‘«]/;

/** Whether the end of `s` lies inside Markdown code: an open fenced block (``` or ~~~ at a line's start, closed by a
 *  run of the same character at least as long) or an open inline span (a run of backticks not yet closed by a run of
 *  the same length). While typing, a span not closed yet counts as code. */
export function endsInCode(s: string): boolean {
  let fence: { ch: string; len: number } | null = null;
  let tick = 0;
  for (const line of s.split("\n")) {
    const run = /^[ \t]*(`{3,}|~{3,})/.exec(line);
    if (fence) {
      if (run && run[1]![0] === fence.ch && run[1]!.length >= fence.len && !line.slice(run[0].length).trim()) fence = null;
      continue;
    }
    if (!tick && run) { fence = { ch: run[1]![0]!, len: run[1]!.length }; continue; }
    for (const m of line.matchAll(/`+/g)) {
      if (!tick) tick = m[0].length;
      else if (m[0].length === tick) tick = 0;
    }
  }
  return fence !== null || tick > 0;
}

/** The `#` trigger at `caret` (design 5.5): `#` at the start of a word, then what is typed after it up to the caret,
 *  which holds no space and no second `#` (a space or a `#` closes the list: `# Title` and `## Title` stay headings).
 *  Null: no list. Picking a feed replaces `start`..`end` with its full `@feed:` mention; an unpicked `#word` stays
 *  text. */
export function hashTrigger(text: string, caret: number): { start: number; end: number; query: string } | null {
  const end = Math.max(0, Math.min(caret, text.length));
  const before = text.slice(0, end);
  const at = before.lastIndexOf("#");
  if (at < 0) return null;
  const query = before.slice(at + 1);
  if (/[\s#]/.test(query)) return null;
  if (at > 0 && !HASH_BEFORE.test(before[at - 1]!)) return null;
  if (endsInCode(before.slice(0, at))) return null;
  return { start: at, end, query };
}

// ---------------------------------------------------------------- the chip

/** The hover's words for a mention that can't open, when the core gives none (the shared fixture's `_reasons`;
 *  K18 for the first two, the lead accepted the third). */
export const FEED_REASONS = {
  no_hub: "not on a hub you're connected to",
  ambiguous: "matches more than one of your hubs",
  missing: "no feed with that name on your hubs",
  unsure: "one of your hubs can't be asked for its name now, and it may be the one that is meant",
  unproven: "you're on a hub with this name, but the writer isn't, so this may be a different one",
  /** The core's words for a feed its hub's operator removed (B1's gone `FeedRef` and feed). */
  gone: "This feed was removed by the hub's operator.",
} as const;

/** A reason as a toast says it: a sentence, as a contact's (a capital, a full stop); the hover keeps the words as
 *  they are. */
export function feedToastText(reason: string): string {
  const s = reason.trim();
  return s && s[0]!.toUpperCase() + s.slice(1) + (/[.!?…]$/.test(s) ? "" : ".");
}

/** What a click on a chip says, as a toast, when its feed doesn't open after all (`openFeed`'s answer): removed
 *  meanwhile, the hub's reason, or not there. */
export function feedOpenFailText(res: { result: "missing" } | { result: "gone" } | { result: "unavailable"; reason: string }): string {
  return feedToastText(res.result === "gone" ? FEED_REASONS.gone : res.result === "unavailable" ? res.reason : FEED_REASONS.missing);
}

/** What the core says about a mention (B1's `FeedRef` in api.ts, the fields a chip reads). */
export interface FeedRefView {
  status: "found" | "missing" | "gone" | "unreachable" | "ambiguous" | "unproven" | "unsure";
  key: string | null;
  hub: string | null;
  name: string | null;
  reason: string | null;
}

/** md()'s markup for a feed token: an Orgtree chip's link (`a.oref`, so the sanitizer keeps its `data-oref`, which
 *  the grammar reads) with the class `fref`, showing the token as written. The chip's mark and name are placed
 *  over it after each render (FeedMention.tsx); the token stays the link's text, so a copy is the mention. */
export function feedChipHtml(t: FeedToken): string {
  const esc = t.token.replace(/[&<>"]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" })[c]!);
  return '<a class="oref fref" data-oref="' + esc + '">' + esc + "</a>";
}

/** A found chip's answer with the feed as the list holds it: its current name and picture (the user's alpha.5 report,
 *  2026-12-19: the core keeps its first answer for the window's life, so a chip showed a feed's initials and old name
 *  after its picture and name changed). The list follows renames and pictures live for a subscribed feed and on the next
 *  fetch for another (the user's ruling 14:12:30Z), and asks the hub nothing for a chip. A feed the list doesn't hold,
 *  or an answer that isn't found, stays the core's. */
export function heldFeedRef<R extends FeedRefView & { picture: unknown }>(ref: R | undefined, held: { key: string; name: string | null; picture: R["picture"] } | undefined): R | undefined {
  if (!ref || ref.status !== "found" || !held || held.key !== ref.key) return ref;
  return { ...ref, name: held.name, picture: held.picture };
}

/** What a feed chip shows (design 5.5). Null until the core answered: the mention stays as written, as a contact
 *  mention does before any directory arrived. `text`: the display name, else `#slug`; `initialsOf`: what the small
 *  hexagon's letters come from (the name, else the slug); `title`: the hover, on one line as every chip's: `#slug · via <hub> · Open feed`, or
 *  for a feed that can't open the reason; `open`: a click opens it (inspected, never subscribed). */
export function feedChipView(t: FeedToken, ref: FeedRefView | undefined, hubName: (url: string | null) => string):
  { open: boolean; text: string; initialsOf: string; title: string; key: string | null; hub: string | null; slug: string } | null {
  if (!ref) return null;
  const open = ref.status === "found" && !!ref.key && !!ref.hub;
  const text = ref.name || "#" + t.slug;
  const why = ref.status === "ambiguous" ? FEED_REASONS.ambiguous : ref.status === "unreachable" ? FEED_REASONS.no_hub : ref.status === "gone" ? FEED_REASONS.gone : ref.status === "unproven" || ref.status === "unsure" ? FEED_REASONS[ref.status] : FEED_REASONS.missing;
  return {
    open, text, initialsOf: ref.name || t.slug, key: ref.key, hub: ref.hub, slug: t.slug,
    title: open ? ["#" + t.slug, "via " + hubName(ref.hub), "Open feed"].join(" · ") : ref.reason || why,
  };
}

// ---------------------------------------------------------------- the composer (design 5.5)

/** The feed list's token at the caret: the `@feed:` filter word (any case, as `@org:`; not inside a word) or the `#`
 *  trigger (`hashTrigger`), with what is typed after it, lowercased, as the query. A plain `@` is the contact list's
 *  (mentions.ts), which lists feeds among everything else. */
export function feedMentionToken(text: string, caret: number): { start: number; end: number; query: string; by: "filter" | "hash" } | null {
  const end = Math.max(0, Math.min(caret, text.length));
  const before = text.slice(0, end);
  const at = before.lastIndexOf("@");
  if (at >= 0) {
    const m = /^@feed:([a-z0-9-]*)$/i.exec(before.slice(at));
    if (m && (at === 0 || !/[0-9A-Za-z._%+-]/.test(before[at - 1]!)) && !endsInCode(before.slice(0, at))) return { start: at, end, query: m[1]!.toLowerCase(), by: "filter" };
  }
  const h = hashTrigger(text, end);
  return h ? { start: h.start, end, query: h.query.toLowerCase(), by: "hash" } : null;
}

/** A feed in the composer's list. `picture_at`: a found feed's (not your own) hub picture time, by which its picture
 *  is asked (K68). */
export interface FeedMentionRow { key: string; hub: string; slug: string; name: string | null; mention: string; picture: unknown; picture_at?: string | null; state: "inspecting" | "subscribed"; own: boolean }

/** The feed list (design 5.5): your own feeds first (in their list order), then the other feeds on your hubs (B1's
 *  `findFeeds`, in its order; null before it answered), each once. Typing narrows by the words of the slug or the
 *  display name, as the contact list narrows. */
export function rankFeedMentions<O extends Omit<FeedMentionRow, "own">, F extends Omit<FeedMentionRow, "own">>(own: readonly O[], found: readonly F[] | null, query: string): FeedMentionRow[] {
  const typed = query.trim().toLowerCase().replace(/^#/, "");
  const words = typed.split(/[-_./\s]+/).filter(Boolean);
  // typed, but no word in it (`#-`, `#/`): that names nothing, so nothing is offered and Enter sends the text
  if (typed && !words.length) return [];
  const fits = (f: { slug: string; name: string | null }) => {
    const parts = [...f.slug.split("-"), ...(f.name ?? "").toLowerCase().split(/[-_./\s]+/)].filter(Boolean);
    return words.every((w) => parts.some((p) => p.startsWith(w)) || f.slug.startsWith(w));
  };
  const seen = new Set<string>();
  const out: FeedMentionRow[] = [];
  for (const [list, mine] of [[own, true], [found ?? [], false]] as const) {
    for (const f of list) {
      if (seen.has(f.key) || !fits(f)) continue;
      seen.add(f.key);
      out.push({ key: f.key, hub: f.hub, slug: f.slug, name: f.name, mention: f.mention, picture: f.picture, picture_at: mine ? null : f.picture_at ?? null, state: f.state, own: mine });
    }
  }
  return out;
}

/** A pick: the token becomes the feed's full mention and a space (none added when one follows already). */
export function completeFeedMention(text: string, token: { start: number; end: number }, mention: string): { text: string; caret: number } {
  const after = text.slice(token.end);
  const inserted = mention + (after.startsWith(" ") ? "" : " ");
  return { text: text.slice(0, token.start) + inserted + after, caret: token.start + inserted.length };
}

// ---------------------------------------------------------------- the plain-text fallback (design 5.5)

/** A text with its feed mentions as a reader sees them where no chip can be shown (a chat list preview): the display
 *  name of a feed this device has (`feeds`: B1's `Snap.feeds`; its hub found by the id's digits, or by the short name in
 *  its own mention), else `#slug`. A copy
 *  keeps the mention as written; this is only for showing. */
export function feedsAsText(text: string, feeds: readonly { hub_id: string; slug: string; name: string | null; mention?: string }[]): string {
  const refs = scanFeedRefs(text);
  if (!refs.length) return text;
  let out = "", at = 0;
  for (const r of refs) {
    const digits = r.hub === null ? "" : /(?:^(?=.{8})|_)([0-9a-f]{6,32})$/.exec(r.hub)?.[1];
    const same = feeds.filter((f) => f.slug === r.slug && (f.mention === r.token || (digits !== undefined && f.hub_id.replace(/-/g, "").toLowerCase().startsWith(digits))));
    out += text.slice(at, r.index) + ((same.length === 1 && same[0]!.name) || "#" + r.slug);
    at = r.index + r.token.length;
  }
  return out + text.slice(at);
}

/** The composer's two feed queries (K36): `query` narrows the feed list, `search` is what asks the hubs (B1's
 *  `findFeeds`). `@feed:` and `#` (`feedTok`) list your own feeds first and then search the hubs; a plain `@` (`plain`:
 *  its query, null when the contact list isn't open or it is `@net:` or a kind filter word) lists only the feeds of
 *  your list and asks no hub, as Orgtree does. */
export function feedListQueries(feedTok: { query: string } | null, plain: string | null): { query: string | null; search: string | null } {
  if (feedTok) return { query: feedTok.query, search: feedTok.query };
  return { query: plain, search: null };
}
