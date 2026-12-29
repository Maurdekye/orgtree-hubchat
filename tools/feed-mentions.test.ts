// Feed mentions: the grammar and the `#` trigger (Hubchat 1.9.0, Mail hub feeds; design rev 14 section 5.5,
// contract-clarifications K18). The cases are the team's shared fixture, feeds-design/mention-fixture.json in the feeds
// team workspace, copied here byte for byte as tools/feed-mention-fixture.json (Orgtree, the engine and the hubtool pin
// the same file). Pure rules, no DOM:
//   node --test tools/feed-mentions.test.ts
import { test } from "node:test";
import assert from "node:assert/strict";
import fs from "node:fs";
import { parseOref, scanOrefs } from "../src/lib/orgtreeRefs.ts";
import { FEED_REASONS, feedRefAsks, hashTrigger, parseFeedToken, scanFeedRefs } from "../src/lib/feedRefs.ts";
import { mentionHubs } from "../src/lib/feedkey.ts";

const fixture = JSON.parse(fs.readFileSync(new URL("./feed-mention-fixture.json", import.meta.url), "utf8"));

test("parse: a whole string is exactly one feed token, split into its hub part and slug, or it is none", () => {
  let n = 0;
  for (const [token, want] of Object.entries(fixture.parse) as [string, null | { kind: string; hub?: string; id: string }][]) {
    const got = parseFeedToken(token);
    if (want === null) assert.equal(got, null, token);
    else {
      assert.ok(got, token);
      assert.equal(got.hub, want.hub ?? null, token);
      assert.equal(got.slug, want.id, token);
      assert.equal(got.token, token);
      // the same token through Orgtree's grammar, which gains the kind `feed`
      const o = parseOref(token);
      assert.ok(o, token);
      assert.equal(o.kind, want.kind, token);
      assert.equal(o.id, want.id, token);
    }
    n++;
  }
  assert.ok(n >= 60, `parse rows: ${n}`);
});

test("prose: every token in a text, feeds among Orgtree's own kinds, with one boundary rule for all", () => {
  let n = 0;
  for (const [text, want] of Object.entries(fixture.prose) as [string, [string, string][]][]) {
    const got = scanOrefs(text).map(({ ref }) => [ref.kind, ref.kind === "feed" ? ref.token.slice("@feed:".length) : `${ref.org}/${ref.rest}`]);
    assert.deepEqual(got, want, JSON.stringify(text));
    // and the feed tokens alone, at the offsets the scanner found them
    const feeds = scanFeedRefs(text);
    assert.deepEqual(feeds.map((f) => f.token.slice("@feed:".length)), want.filter(([k]) => k === "feed").map(([, r]) => r), JSON.stringify(text));
    for (const f of feeds) assert.equal(text.slice(f.index, f.index + f.token.length), f.token);
    n++;
  }
  assert.ok(n >= 37, `prose rows: ${n}`);
});

test("hash trigger: `#` opens the feed list only at the start of a word, outside code, and closes on a space or a second `#`", () => {
  let n = 0;
  for (const row of fixture.hash_trigger as { text: string; caret?: number; open: boolean; query?: string }[]) {
    const caret = row.caret ?? row.text.length;
    const got = hashTrigger(row.text, caret);
    if (!row.open) assert.equal(got, null, JSON.stringify(row.text));
    else {
      assert.ok(got, JSON.stringify(row.text));
      assert.equal(got.query, row.query, JSON.stringify(row.text));
      assert.equal(got.end, caret);
      assert.equal(row.text[got.start], "#");
      assert.equal(row.text.slice(got.start + 1, got.end), row.query);
    }
    n++;
  }
  assert.ok(n >= 30, `hash rows: ${n}`);
});

type Named = { hub_id: string; slug?: string; former_slugs?: string[]; unknown?: boolean; at: string };
test("the hub a mention names, by its digits or its short name, follows every resolution row (K18)", () => {
  const hub = (row: { unknown?: string[] }) => (k: string, i: number): Named => (row.unknown?.includes(k) ? { hub_id: fixture._hubs[k], unknown: true, at: k + i } : { hub_id: fixture._hubs[k], slug: fixture._names[k]?.slug, former_slugs: fixture._names[k]?.former, at: k + i });
  let n = 0;
  for (const row of fixture.resolve as { hubs: string[]; mention: string; via?: string; writer?: string[]; unknown?: string[]; feeds?: Record<string, string[]>; result: { hub?: string; error?: string } }[]) {
    const hubs = row.hubs.map(hub(row)), t = parseFeedToken(row.mention)!;
    let got = mentionHubs(t.hub, hubs, hubs.find((h) => h.at[0] === row.via) ?? null, row.writer ? (h) => row.writer!.includes(h.at[0]!) : null);
    // the bare form without a hub: whichever has the feed
    if (row.feeds && typeof got !== "string") got = got.filter((h) => row.feeds![h.at[0]!]?.includes(t.slug));
    const said = typeof got === "string" ? got : got.length === 1 ? got[0]!.at[0] : got.length ? "ambiguous" : "missing";
    assert.equal(said, row.result.hub ?? row.result.error, JSON.stringify(row));
    n++;
  }
  assert.ok(n >= 51, `resolve rows: ${n}`);
  for (const r of ["no_hub", "ambiguous", "missing", "unproven", "unsure"] as const) assert.equal(FEED_REASONS[r], fixture._reasons[r], r);
});

test("each mention is asked for with its writer: a short name counts only where they are", () => {
  const NAME = "@feed:star-hub/build", BARE = "@feed:build", hub = "https://a.invalid";
  const ask = (m: object) => feedRefAsks([NAME, BARE], { hub, outgoing: false, peer: "pat.4d5e6f", ...m }).map((a) => [a.via, a.writer]);
  assert.deepEqual(ask({}), [[hub, "pat.4d5e6f"], [hub, "pat.4d5e6f"]]);
  assert.deepEqual(ask({ peer: "pat.4d5e6f/release" }), [[hub, "pat.4d5e6f"], [hub, "pat.4d5e6f"]], "in a thread: the contact");
  assert.deepEqual(ask({ peer: "#id/build", from: "sam.123abc" }), [[hub, "sam.123abc"], [hub, "sam.123abc"]], "a post: its author");
  assert.deepEqual(ask({ outgoing: true }), [[hub, null], [hub, null]], "mine");
  // a forward: the text is the original author's; the hub that carried the forward doesn't say which hub they meant
  assert.deepEqual(ask({ forward: { from: "sam.123abc" } }), [[null, "sam.123abc"], [hub, "sam.123abc"]]);
  assert.deepEqual(ask({ forward: {} }), [[null, ""], [hub, ""]], "an author this device doesn't know is on no hub");
  assert.deepEqual(ask({ outgoing: true, forward: { from: "sam.123abc" } }), [[null, "sam.123abc"], [hub, "sam.123abc"]]);
  assert.deepEqual(ask({ forward: { from: "pat.4d5e6f" } }), [[hub, "pat.4d5e6f"], [hub, "pat.4d5e6f"]], "forwarded by its own author");
});
