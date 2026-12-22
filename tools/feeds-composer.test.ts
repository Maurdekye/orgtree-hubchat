// The composer's feed mentions (Hubchat 1.9.0, Mail hub feeds; design rev 14 section 5.5): the `@feed:` filter word
// and the `#` trigger open the feed list; your own feeds first, then the other feeds on your hubs; a pick inserts the
// full `@feed:<hub>/<slug>`. Pure rules (lib/feedRefs.ts), no DOM:
//   node --test tools/feeds-composer.test.ts
import test from "node:test";
import assert from "node:assert/strict";
import { completeFeedMention, feedMentionToken, rankFeedMentions } from "../src/lib/feedRefs.ts";

test("the feed list opens on the @feed: filter word and on #, with what follows as the query", () => {
  assert.deepEqual(feedMentionToken("@feed:", 6), { start: 0, end: 6, query: "", by: "filter" });
  assert.deepEqual(feedMentionToken("see @feed:Sho", 13), { start: 4, end: 13, query: "sho", by: "filter" });
  assert.deepEqual(feedMentionToken("see @FEED:sho", 13), { start: 4, end: 13, query: "sho", by: "filter" }, "a filter word in any case, as @org:");
  assert.deepEqual(feedMentionToken("see #Sho", 8), { start: 4, end: 8, query: "sho", by: "hash" });
  assert.deepEqual(feedMentionToken("#", 1), { start: 0, end: 1, query: "", by: "hash" });
  // not a feed list: inside a word, a plain @ (the contact list, which lists feeds too), a heading, code
  assert.equal(feedMentionToken("x@feed:sho", 10), null);
  assert.equal(feedMentionToken("@feed", 5), null);
  assert.equal(feedMentionToken("@sho", 4), null);
  assert.equal(feedMentionToken("# ", 2), null);
  assert.equal(feedMentionToken("`#sho", 5), null);
  assert.equal(feedMentionToken("issue#12", 8), null);
  // a full mention already typed is not a query any more
  assert.equal(feedMentionToken("@feed:96f6f426/shop-app", 23), null);
});

const own = [
  { key: "#a/shop-app", hub: "wss://a", slug: "shop-app", name: "Shop app", mention: "@feed:aaaaaaaa/shop-app", picture: null, state: "subscribed" as const },
  { key: "#a/release-notes", hub: "wss://a", slug: "release-notes", name: null, mention: "@feed:aaaaaaaa/release-notes", picture: null, state: "inspecting" as const },
];
const found = [
  { key: "#a/release-notes", hub: "wss://a", slug: "release-notes", name: null, mention: "@feed:aaaaaaaa/release-notes", picture: null, listed: true, state: "inspecting" as const },
  { key: "#b/design", hub: "wss://b", slug: "design", name: "Design", mention: "@feed:bbbbbbbb/design", picture: null, listed: false, state: "inspecting" as const },
  { key: "#b/shopping", hub: "wss://b", slug: "shopping", name: null, mention: "@feed:bbbbbbbb/shopping", picture: null, listed: false, state: "inspecting" as const },
];

test("the list: your own feeds first, then the other feeds on your hubs; typing narrows by slug or display name", () => {
  assert.deepEqual(rankFeedMentions(own, found, "").map((f) => f.key), ["#a/shop-app", "#a/release-notes", "#b/design", "#b/shopping"]);
  assert.deepEqual(rankFeedMentions(own, found, "shop").map((f) => f.key), ["#a/shop-app", "#b/shopping"]);
  assert.deepEqual(rankFeedMentions(own, found, "app").map((f) => f.key), ["#a/shop-app"], "a word of the display name or the slug");
  assert.deepEqual(rankFeedMentions(own, found, "des").map((f) => f.key), ["#b/design"]);
  assert.equal(rankFeedMentions(own, found, "des")[0]!.own, false);
  assert.equal(rankFeedMentions(own, found, "shop")[0]!.own, true);
  assert.deepEqual(rankFeedMentions(own, null, "").map((f) => f.key), ["#a/shop-app", "#a/release-notes"], "before the hubs answered, your own");
});

test("K68: a found feed keeps its hub picture time; your own feeds don't ask by one", () => {
  const ownAt = own.map((f) => ({ ...f, picture_at: "2026-12-19T10:00:00Z" }));
  const foundAt = found.map((f) => ({ ...f, picture_at: f.slug === "design" ? "2026-12-19T11:00:00Z" : null }));
  const rows = rankFeedMentions(ownAt, foundAt, "");
  assert.deepEqual(rows.map((f) => [f.key, f.picture_at]), [["#a/shop-app", null], ["#a/release-notes", null], ["#b/design", "2026-12-19T11:00:00Z"], ["#b/shopping", null]]);
});

test("a pick inserts the full mention, then a space; what is sent is always the @feed: form", () => {
  const t = feedMentionToken("see #sho", 8)!;
  assert.deepEqual(completeFeedMention("see #sho", t, "@feed:aaaaaaaa/shop-app"), { text: "see @feed:aaaaaaaa/shop-app ", caret: 28 });
  const f = feedMentionToken("x @feed:sh and more", 10)!;
  assert.deepEqual(completeFeedMention("x @feed:sh and more", f, "@feed:aaaaaaaa/shop-app"), { text: "x @feed:aaaaaaaa/shop-app and more", caret: 25 });
});

// ---------------------------------------------------------------- K36: a plain @ asks no hub
test("K36: a plain @ lists the feeds of your list and asks no hub; @feed: and # search the hubs too", async () => {
  const mod = await import("../src/lib/feedRefs.ts") as unknown as { feedListQueries?: (feedTok: { query: string } | null, plain: string | null) => { query: string | null; search: string | null } };
  assert.equal(typeof mod.feedListQueries, "function", "feedRefs.ts says which query lists feeds and which one asks the hubs");
  const q = mod.feedListQueries!;
  assert.deepEqual(q(null, "sho"), { query: "sho", search: null }, "plain @: your own feeds only, no findFeeds");
  assert.deepEqual(q({ query: "sho" }, null), { query: "sho", search: "sho" }, "@feed: or #: your own first, then the hubs");
  assert.deepEqual(q(null, null), { query: null, search: null }, "no list");
  // a plain @ still lists a matching feed of your list, with nothing found on the hubs
  assert.deepEqual(rankFeedMentions(own, null, "sho").map((f) => f.slug), ["shop-app"]);
});
