// Feed mentions: the grammar and the `#` trigger (Hubchat 1.9.0, Mail hub feeds; design rev 14 section 5.5,
// contract-clarifications K18). The cases are the team's shared fixture, feeds-design/mention-fixture.json in the feeds
// team workspace, copied here byte for byte as tools/feed-mention-fixture.json (Orgtree, the engine and the hubtool pin
// the same file). Pure rules, no DOM:
//   node --test tools/feed-mentions.test.ts
import { test } from "node:test";
import assert from "node:assert/strict";
import fs from "node:fs";
import { parseOref, scanOrefs } from "../src/lib/orgtreeRefs.ts";
import { FEED_HUB_MIN, hashTrigger, parseFeedToken, scanFeedRefs } from "../src/lib/feedRefs.ts";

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
  assert.ok(n >= 35, `parse rows: ${n}`);
  assert.equal(FEED_HUB_MIN, 8);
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
  assert.ok(n >= 25, `prose rows: ${n}`);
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

// The writer and the resolution are @feeds-hc-core-opus's (feedkey.ts and the core's feedRefs). This keeps the shared
// file honest: a plain reading of K18 must reproduce every row, so a wrong expectation can't ship to five teams.
const hex = (id: string) => id.replace(/-/g, "").toLowerCase();
function k18Write(hubs: string[], hub: string, slug: string): string {
  const mine = hex(hub), others = [...new Set(hubs.map(hex))].filter((h) => h !== mine);
  let len = 8;
  while (len < 32 && others.some((o) => o.slice(0, len) === mine.slice(0, len))) len += 4;
  return "@feed:" + mine.slice(0, len) + "/" + slug;
}
function k18Resolve(hubs: string[], mention: string, via?: string, feeds?: Record<string, string[]>): { hub: string } | { error: string } {
  const t = parseFeedToken(mention)!;
  const ids = [...new Set(hubs)];
  if (t.hub !== null) {
    const hits = [...new Set(ids.filter((h) => hex(h).startsWith(t.hub!)).map(hex))];
    if (!hits.length) return { error: "no_hub" };
    if (hits.length > 1) return { error: "ambiguous" };
    return { hub: ids.find((h) => hex(h) === hits[0])! };
  }
  if (via) return { hub: via };
  const has = ids.filter((h) => feeds?.[h]?.includes(t.slug));
  return has.length === 1 ? { hub: has[0]! } : { error: has.length ? "ambiguous" : "missing" };
}

test("the fixture's writer and resolution rows follow K18", () => {
  const H = fixture._hubs as Record<string, string>;
  const id = (k: string) => H[k] ?? k;
  for (const row of fixture.write as { hubs: string[]; hub: string; slug: string; mention: string }[]) {
    assert.equal(k18Write(row.hubs.map(id), id(row.hub), row.slug), row.mention, JSON.stringify(row));
    assert.ok(parseFeedToken(row.mention), "a written mention parses: " + row.mention);
  }
  for (const row of fixture.resolve as { hubs: string[]; mention: string; via?: string; feeds?: Record<string, string[]>; result: { hub?: string; error?: string } }[]) {
    const feeds = row.feeds ? Object.fromEntries(Object.entries(row.feeds).map(([k, v]) => [id(k), v])) : undefined;
    const got = k18Resolve(row.hubs.map(id), row.mention, row.via ? id(row.via) : undefined, feeds);
    const want = row.result.hub ? { hub: id(row.result.hub) } : { error: row.result.error! };
    assert.deepEqual(got, want, JSON.stringify(row));
  }
  for (const r of ["no_hub", "ambiguous", "missing"]) assert.ok(fixture._reasons[r], r);
  assert.equal(fixture._reasons.no_hub, "not on a hub you're connected to");
  assert.equal(fixture._reasons.ambiguous, "matches more than one of your hubs");
});
