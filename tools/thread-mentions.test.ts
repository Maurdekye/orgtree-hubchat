// Threads in the composer's mention list (USER 2026-12-24 via the Orgtree coordinator: "add a @thread: prefix so you
// can mention threads (populate threads with the current contact first, in mention order, then other threads)" and
// "make # be a feed and thread mention prefix, so you can quickly mention either"). Pure rules, no DOM:
//   node --test tools/thread-mentions.test.ts
import { test } from "node:test";
import assert from "node:assert/strict";
import { parseOref } from "../src/lib/orgtreeRefs.ts";
import { filterThreadMentions, hashMentionList, hashThreadQuery, mentionWords, rankThreadMentions, threadMentionCatalog, threadMentionToken, type ThreadMentionRow } from "../src/lib/threadMentions.ts";
import { feedMentionToken, hashTrigger, rankFeedMentions, type FeedMentionRow } from "../src/lib/feedRefs.ts";

const ME = "pat.3f9c2a";
// an org's hub address is <org>.<username>.<fingerprint>
const ALPHA = "alpha.someone.1a2b3c", BETA = "beta.owner.9f8e7d", SAM = "sam.4d5e6f";
const kinds: Record<string, string> = { [ALPHA]: "agent/org", [BETA]: "org", [SAM]: "person" };
const names: Record<string, string> = { [ALPHA]: "Alpha Works", [BETA]: "Beta Labs", [SAM]: "Sam Reed" };
const t = (contact: string, thread: string, open = true) => ({ key: `${contact}/${thread}`, contact, thread, open });
const THREADS = [
  t(ALPHA, "auth-fix"), t(ALPHA, "billing"), t(ALPHA, "old-invoice", false),
  t(BETA, "launch-plan"), t(BETA, "press-kit"), t(BETA, "retro", false),
  t(SAM, "weekend"),                 // a thread with a person: no `@thread:` form names it
  t(ALPHA, "gone~1"),                // a leftover of a removed thread: not a name
];
const AT: Record<string, number> = {
  [`${ALPHA}/auth-fix`]: 900, [`${ALPHA}/billing`]: 1100, [`${ALPHA}/old-invoice`]: 1300,
  [`${BETA}/launch-plan`]: 1200, [`${BETA}/press-kit`]: 100, [`${BETA}/retro`]: 1400, [`${SAM}/weekend`]: 5000,
};
const ctx = (chat: string | null) => ({ chat, me: ME, kindOf: (c: string) => kinds[c] ?? "", nameOf: (c: string) => names[c] ?? c, at: (key: string) => AT[key] ?? 0 });
const order = (rows: readonly ThreadMentionRow[]) => rows.map((r) => r.thread);

test("token: `@thread:` opens the thread list where a mention could start, and nowhere else", () => {
  assert.deepEqual(threadMentionToken("see @thread:", 12), { start: 4, end: 12, query: "" });
  assert.deepEqual(threadMentionToken("@Thread:Auth-F", 14), { start: 0, end: 14, query: "auth-f" }, "any case, as @feed:; the query lowercased");
  assert.deepEqual(threadMentionToken("(@thread:alpha.some", 19), { start: 1, end: 19, query: "alpha.some" }, "an address may be typed");
  assert.equal(threadMentionToken("mail@thread:x", 13), null, "not inside a word");
  assert.equal(threadMentionToken("`@thread:", 9), null, "not in code");
  assert.equal(threadMentionToken("@thread:a b", 11), null, "a space closes it");
  assert.equal(threadMentionToken("@feed:x", 7), null);
  assert.equal(threadMentionToken("@thr", 4), null, "the filter word must be complete");
});

test("list: the open chat's threads first, then the others; open before closed, the newest first; only threads a mention can name", () => {
  const rows = rankThreadMentions(THREADS, ctx(ALPHA), "");
  assert.deepEqual(order(rows), ["billing", "auth-fix", "old-invoice", "launch-plan", "press-kit", "retro"]);
  assert.ok(!rows.some((r) => r.contact === SAM), "a thread between two people has no @thread: form, so it is not offered");
  assert.ok(!rows.some((r) => r.thread.includes("~")), "nor a leftover");
  assert.deepEqual(rows.map((r) => r.mine), [true, true, true, false, false, false]);
  assert.deepEqual(rows.map((r) => r.open), [true, true, false, true, true, false]);
  assert.equal(rows[0]!.contactName, "Alpha Works");
  // in a thread's own chat the contact is the same: `chat` is the contact, whichever of its conversations is open
  assert.deepEqual(order(rankThreadMentions(THREADS, ctx(BETA), "")), ["launch-plan", "press-kit", "retro", "billing", "auth-fix", "old-invoice"]);
  // NEGATIVE CONTROL: no chat (or a chat with a person): recency alone, open before closed
  assert.deepEqual(order(rankThreadMentions(THREADS, ctx(null), "")), ["launch-plan", "billing", "auth-fix", "press-kit", "retro", "old-invoice"]);
  assert.deepEqual(order(rankThreadMentions(THREADS, ctx(SAM), "")), ["launch-plan", "billing", "auth-fix", "press-kit", "retro", "old-invoice"]);
});

test("mention: picking writes `@thread:<org>/<my address>/<name>`, the form Copy thread mention gives", () => {
  const rows = rankThreadMentions(THREADS, ctx(ALPHA), "");
  assert.equal(rows[0]!.mention, `@thread:alpha/${ME}/billing`);
  assert.equal(rows[3]!.mention, `@thread:beta/${ME}/launch-plan`);
  for (const r of rows) assert.equal(parseOref(r.mention)?.kind, "thread", r.mention);
  // on desktop the org's own slug from this PC's list wins over the address's first part
  const local = rankThreadMentions(THREADS, { ...ctx(ALPHA), orgs: [{ slug: "alpha-works", name: "Alpha Works", address: ALPHA }] }, "bill");
  assert.equal(local[0]!.mention, `@thread:alpha-works/${ME}/billing`);
  assert.deepEqual(rankThreadMentions(THREADS, { ...ctx(ALPHA), me: null }, ""), [], "without an address of my own nothing can be named");
});

test("narrowing: by the thread's name, the contact's name and the contact's address", () => {
  assert.deepEqual(order(rankThreadMentions(THREADS, ctx(ALPHA), "bill")), ["billing"]);
  assert.deepEqual(order(rankThreadMentions(THREADS, ctx(ALPHA), "fix")), ["auth-fix"], "any word of the name");
  assert.deepEqual(order(rankThreadMentions(THREADS, ctx(ALPHA), "labs")), ["launch-plan", "press-kit", "retro"], "the contact's name");
  assert.deepEqual(order(rankThreadMentions(THREADS, ctx(ALPHA), "beta.owner")), ["launch-plan", "press-kit", "retro"], "the contact's address");
  assert.deepEqual(order(rankThreadMentions(THREADS, ctx(ALPHA), "nothing-like-this")), []);
});

test("#: the open chat's threads, then the other threads and your own feeds by recency, then the feeds found on the hubs", () => {
  const feed = (slug: string, name: string | null, own: boolean): FeedMentionRow => ({ key: "#" + slug, hub: "https://hub", slug, name, mention: `@feed:96f6f426/${slug}`, picture: null, state: "subscribed", own });
  const feeds = [feed("shop-app", "Shop app", true), feed("quiet", null, true), feed("builds", "Build bot", false)];
  const feedAt: Record<string, number> = { "#shop-app": 1150, "#quiet": 50 };
  const list = hashMentionList(rankThreadMentions(THREADS, ctx(ALPHA), ""), feeds, (key) => feedAt[key] ?? 0);
  assert.deepEqual(list.map((x) => x.thread ? x.thread.thread : "#" + x.feed!.slug),
    ["billing", "auth-fix", "old-invoice", "launch-plan", "#shop-app", "press-kit", "#quiet", "retro", "#builds"]);
  assert.deepEqual(list.map((x) => x.id), list.map((x) => x.thread ? x.thread.key : x.feed!.key), "each row is found by its key");
  // with no threads it is the feed list as before, in its own order
  assert.deepEqual(hashMentionList([], feeds, () => 0).map((x) => x.feed!.slug), ["shop-app", "quiet", "builds"]);
});

// ───────────────────────────────── review 2026-12-24 (@options-neon m909f215b4d8f) and the coordinator's rule for `#`

test("separators alone name nothing: no thread and no feed, so Enter sends the text", () => {
  for (const q of ["-", "_", "/", ".", "---", "-/"]) {
    assert.equal(mentionWords(q), null, q);
    assert.deepEqual(rankThreadMentions(THREADS, ctx(ALPHA), q), [], `@thread:${q} / #${q}`);
    assert.deepEqual(rankFeedMentions([{ key: "#shop", hub: "h", slug: "shop-app", name: "Shop app", mention: "@feed:shop-app", picture: null, state: "subscribed" as const }], null, q), [], `#${q} offers no feed either`);
  }
  assert.deepEqual(mentionWords(""), [], "nothing typed is not that: the whole list");
  assert.equal(rankThreadMentions(THREADS, ctx(ALPHA), "").length, 6);
  assert.equal(rankFeedMentions([{ key: "#shop", hub: "h", slug: "shop-app", name: "Shop app", mention: "@feed:shop-app", picture: null, state: "subscribed" as const }], null, "").length, 1);
});

test("# and digits only offers no thread; @thread: with digits still finds them", () => {
  const numbered = [...THREADS, t(ALPHA, "phase-1"), t(BETA, "release-12-24")];
  assert.equal(hashThreadQuery("1"), null);
  assert.equal(hashThreadQuery("12"), null);
  assert.equal(hashThreadQuery("1a"), "1a", "a word that begins with a digit is a word");
  assert.equal(hashThreadQuery(""), "", "a bare # lists the threads");
  assert.equal(hashThreadQuery("phase"), "phase");
  // what the composer does with `See #1`: the trigger opens, the thread list is not asked
  const tok = feedMentionToken("See #1", 6);
  assert.deepEqual(tok && { by: tok.by, query: tok.query }, { by: "hash", query: "1" });
  assert.equal(hashThreadQuery(tok!.query), null);
  assert.deepEqual(order(rankThreadMentions(numbered, ctx(ALPHA), "1")), ["phase-1", "release-12-24"], "@thread:1 finds them");
  // the places where `#` opens nothing at all stay as they are
  for (const [text, why] of [["C#", "after a letter"], ["# Title", "a heading"], ["## Title", "a heading"], ["see https://example.org/page#top", "a link"], ["issue#12", "inside a word"], ["\\#sho", "escaped"], ["`#sho", "code"]] as const) {
    assert.equal(hashTrigger(text, text.length), null, `${text}: ${why}`);
  }
});

test("dots: a contact's address and a dotted name are found as typed", () => {
  const dotted = [t("team.abcdef", "ops")];
  const c = { ...ctx(null), kindOf: () => "org", nameOf: () => "Acme.io" };
  assert.deepEqual(order(rankThreadMentions(dotted, c, "acme.io")), ["ops"], "the name, dot and all");
  assert.deepEqual(order(rankThreadMentions(dotted, c, "acme")), ["ops"]);
  assert.deepEqual(order(rankThreadMentions(dotted, c, "io")), ["ops"], "any word of the name");
  assert.deepEqual(order(rankThreadMentions(dotted, c, "team.abc")), ["ops"], "the address as typed");
  assert.deepEqual(order(rankThreadMentions(dotted, c, "team.xyz")), []);
  assert.deepEqual(order(rankThreadMentions(THREADS, ctx(ALPHA), "beta.owner")), ["launch-plan", "press-kit", "retro"]);
});

test("the catalog is worked out once and a keystroke only narrows it", () => {
  let asked = 0;
  const counting = { ...ctx(ALPHA), at: (key: string) => { asked++; return AT[key] ?? 0; } };
  const catalog = threadMentionCatalog(THREADS, counting);
  const after = asked;
  assert.ok(after > 0, "positive control: the catalog asks for the chats' times");
  assert.deepEqual(order(catalog), ["billing", "auth-fix", "old-invoice", "launch-plan", "press-kit", "retro"]);
  for (const q of ["", "b", "bi", "bil", "labs", "beta.owner", "-"]) filterThreadMentions(catalog, q);
  assert.equal(asked, after, "narrowing asks nothing again: no chat search, no mention built, no sort");
  assert.deepEqual(order(filterThreadMentions(catalog, "bil")), order(rankThreadMentions(THREADS, ctx(ALPHA), "bil")), "the two steps give the one-call answer");
  assert.equal(filterThreadMentions(catalog, "")[0]!.source, THREADS[1], "a row carries the thread it was made from");
});
