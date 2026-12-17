// Feed mentions in text (Hubchat 1.9.0, Mail hub feeds; design rev 14 section 5.5, contract-clarifications K18).
//
// A feed is mentioned as `@feed:<hub>/<slug>`: `<hub>` is 8 to 32 lowercase hex digits, a prefix of the hub's id with
// its hyphens removed (the writer emits 8, 12, ..., 32: feedkey.ts `feedMention`), and `@feed:<slug>` alone is
// accepted when typed by hand. The token is one more kind of Orgtree's reference grammar (orgtreeRefs.ts), so one
// scanner and one boundary rule serve every kind, and a feed token written right after an `@thread:` or `@ticket:`
// token is still found. Which hub a mention names, whether the feed exists and what it is called are the core's
// (`api.feedRefs`); this file only finds tokens in text and splits them. The `#` trigger is the composer's other
// way into the same list.
//
// The cases are the feeds team's shared fixture (tools/feed-mention-fixture.json; tools/feed-mentions.test.ts).
//
// ⚠ PURE: no imports but orgtreeRefs.ts, named with its extension: Node's own test runner loads this file directly.
import { parseOref, scanOrefs } from "./orgtreeRefs.ts";

/** The shortest hub part a mention may carry (K18). */
export const FEED_HUB_MIN = 8;

/** A feed token, split. `hub`: the hub part as written (8 to 32 hex digits), null for the bare `@feed:<slug>`. */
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
} as const;

/** What the core says about a mention (B1's `FeedRef` in api.ts, the fields a chip reads). */
export interface FeedRefView {
  status: "found" | "missing" | "gone" | "unreachable" | "ambiguous";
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

/** What a feed chip shows (design 5.5). Null until the core answered: the mention stays as written, as a contact
 *  mention does before any directory arrived. `text`: the display name, else `#slug`; `initialsOf`: what the small
 *  hexagon's letters come from (the name, else the slug); `title`: the hover, `#slug`, the hub and "Open feed", or
 *  for a feed that can't open the reason; `open`: a click opens it (inspected, never subscribed). */
export function feedChipView(t: FeedToken, ref: FeedRefView | undefined, hubName: (url: string | null) => string):
  { open: boolean; text: string; initialsOf: string; title: string; key: string | null; hub: string | null; slug: string } | null {
  if (!ref) return null;
  const open = ref.status === "found" && !!ref.key && !!ref.hub;
  const text = ref.name || "#" + t.slug;
  const why = ref.status === "ambiguous" ? FEED_REASONS.ambiguous : ref.status === "unreachable" ? FEED_REASONS.no_hub : FEED_REASONS.missing;
  return {
    open, text, initialsOf: ref.name || t.slug, key: ref.key, hub: ref.hub, slug: t.slug,
    title: open ? ["#" + t.slug, "via " + hubName(ref.hub), "Open feed"].join("\n") : ref.reason || why,
  };
}
