// The feed view's pure rules (src/lib/feedview.ts; Feeds B3, design 5.3, mockup sections 3 and 7).
//   node --test tools/feed-view.test.ts
import test from "node:test";
import assert from "node:assert/strict";
import type { FeedPost } from "../src/api";
import {
  feedRows, topAction, fillAction, upJump, feedTitle, feedStatusLine, feedPlaceholder, feedFilesNote,
  dividerText, sinceText, SKIPPED_TEXT, NEAR_TOP, type FeedRow, FEED_QUIET_LINE, subscribedMenu, subscribedPick,
  FEED_SUBSCRIBE_PENDING, feedSubscribeWhy, feedReopenOnHub, feedOpenOnStale, feedHeaderShape, FEED_REFETCH_LABEL, feedRefetchText, feedRefetchOff,
} from "../src/lib/feedview.ts";

const KEY = "#96f6f426-1c2b-4d5e-9f00-7a1b2c3d4e5f/shop-app";
let n = 0;
const post = (o: Partial<FeedPost> & { at: string }): FeedPost => ({
  id: "p" + ++n, key: KEY, seq: String(n), from: "team.123abc", author_ref: "u1", outgoing: false, body: "x",
  reply_to: null, files: [], reactions: [], removed: false, unread: false, was_unread: false, ...o,
}) as FeedPost;
const at = (hh: number, mm: number, day = 17) => new Date(2026, 11, day, hh, mm).toISOString();
const kinds = (rows: FeedRow[]) => rows.map((r) => r.k === "post" ? (r.first ? "P" : "p") : r.k);

test("a run of posts from one sender starts once; another sender, a gap of more than 5 minutes or your own post starts a new run", () => {
  const rows = feedRows({ unread_behind: 0, posts: [
    post({ at: at(10, 2), from: "itamar.111aaa" }),
    post({ at: at(10, 3), from: "itamar.111aaa" }),
    post({ at: at(10, 5), from: "shlomi.222bbb" }),
    post({ at: at(10, 20), from: "shlomi.222bbb" }),
    post({ at: at(10, 21), from: "me.333ccc", outgoing: true }),
    post({ at: at(10, 22), from: "me.333ccc", outgoing: true }),
  ] });
  assert.deepEqual(kinds(rows), ["day", "P", "p", "P", "P", "P", "p"]);
});

test("the same address with another owner (a reused address) starts a new run", () => {
  const rows = feedRows({ unread_behind: 0, posts: [post({ at: at(9, 0), author_ref: "u1" }), post({ at: at(9, 1), author_ref: "u9" })] });
  assert.deepEqual(kinds(rows), ["day", "P", "P"]);
});

test("your own post without its owner yet (queued, or taken before the hub's copy came) joins your run", () => {
  // the outbox and the receipt hold an own post with author_ref empty until the hub's copy arrives (lead mdbc6bb3f2fb2)
  const me = { from: "me.333ccc", outgoing: true };
  const queued = feedRows({ unread_behind: 0, posts: [post({ at: at(11, 0), ...me, author_ref: "u7" }), post({ at: at(11, 1), ...me, author_ref: "", seq: "", state: "queued" })] });
  assert.deepEqual(kinds(queued), ["day", "P", "p"], "an outbox post");
  const taken = feedRows({ unread_behind: 0, posts: [post({ at: at(11, 0), ...me, author_ref: "u7" }), post({ at: at(11, 1), ...me, author_ref: "" })] });
  assert.deepEqual(kinds(taken), ["day", "P", "p"], "a taken post");
  const other = feedRows({ unread_behind: 0, posts: [post({ at: at(11, 0), author_ref: "u1" }), post({ at: at(11, 1), author_ref: "" })] });
  assert.deepEqual(kinds(other), ["day", "P", "P"], "another sender's posts with different owners still start two runs");
});

test("a new day gets its day row and starts a new run", () => {
  const rows = feedRows({ unread_behind: 0, posts: [post({ at: at(23, 58, 16) }), post({ at: at(0, 1, 17) })] });
  assert.deepEqual(kinds(rows), ["day", "P", "day", "P"]);
});

test("the divider stands above everything loaded while unread posts lie behind, and says how many", () => {
  const rows = feedRows({ unread_behind: 100, posts: [post({ at: at(13, 48) })] });
  assert.equal(rows[0].k, "divider");
  assert.equal(rows[0].k === "divider" && rows[0].n, 100);
  assert.equal(feedRows({ unread_behind: 0, posts: [post({ at: at(13, 48) })] }).some((r) => r.k === "divider"), false);
});

test("'N unread since you last looked' stands above the oldest loaded post that was unread and counts every such post", () => {
  const rows = feedRows({ unread_behind: 0, posts: [
    post({ at: at(13, 0) }),
    post({ at: at(13, 48), was_unread: true }),
    post({ at: at(13, 52), unread: true, from: "shlomi.222bbb" }),
    post({ at: at(13, 53), unread: true, from: "shlomi.222bbb" }),
  ] });
  assert.deepEqual(kinds(rows), ["day", "P", "since", "P", "P", "p"]);
  const since = rows.find((r) => r.k === "since");
  assert.equal(since?.k === "since" && since.n, 3);
});

test("the line is left out where the divider already stands right above the same post (lead question mae83a950a7a1, option A)", () => {
  const rows = feedRows({ unread_behind: 68, posts: [post({ at: at(12, 31), was_unread: true }), post({ at: at(12, 34), was_unread: true })] });
  assert.deepEqual(kinds(rows), ["divider", "day", "P", "p"]);
});

test("with read posts between the divider and the first unread one, both show", () => {
  const rows = feedRows({ unread_behind: 5, posts: [post({ at: at(12, 0) }), post({ at: at(12, 1), unread: true })] });
  assert.deepEqual(kinds(rows), ["divider", "day", "P", "since", "P"]);
});

test("posts a jump skipped stand behind the dashed line above the post that follows them, which starts a new run", () => {
  const landed = post({ at: at(9, 12), from: "shlomi.222bbb" });
  const after = post({ at: at(9, 13), from: "shlomi.222bbb", skipped_above: true });
  const rows = feedRows({ unread_behind: 36, posts: [landed, after] });
  assert.deepEqual(kinds(rows), ["divider", "day", "P", "skipped", "P"]);
  const sk = rows.find((r) => r.k === "skipped");
  assert.equal(sk?.k === "skipped" && sk.above, after.id);
});

test("scrolling up near the top with unread posts behind loads the next unread page, and never an older page", () => {
  const base = { prevTop: 900, following: false, older: 50, busy: false };
  assert.equal(topAction({ ...base, top: NEAR_TOP - 1, unreadBehind: 3 }), "unread");
  assert.equal(topAction({ ...base, top: NEAR_TOP - 1, unreadBehind: 0 }), "older");
  assert.equal(topAction({ ...base, top: NEAR_TOP, unreadBehind: 3 }), null);
});

test("only the reader's own way up loads unread posts: not a move down, not while following, not while a load runs", () => {
  const base = { top: 100, older: 50, unreadBehind: 3, busy: false };
  assert.equal(topAction({ ...base, prevTop: 50, following: false }), null, "a move down (a page landing above keeps the row)");
  assert.equal(topAction({ ...base, prevTop: 300, following: true }), null, "the module's own write while following");
  assert.equal(topAction({ ...base, prevTop: 300, following: false, busy: true }), null);
});

test("older pages load as in a chat (any scroll near the top) only with nothing unread behind and more to load", () => {
  const base = { top: 100, prevTop: 50, following: true, busy: false };
  assert.equal(topAction({ ...base, unreadBehind: 0, older: 1 }), "older");
  assert.equal(topAction({ ...base, unreadBehind: 0, older: 0 }), null);
});

test("a window too short to scroll fills with older pages, never with unread ones (those wait for the reader)", () => {
  assert.equal(fillAction({ fits: true, unreadBehind: 0, older: 10, busy: false }), "older");
  assert.equal(fillAction({ fits: true, unreadBehind: 4, older: 10, busy: false }), null);
  assert.equal(fillAction({ fits: false, unreadBehind: 0, older: 10, busy: false }), null);
  assert.equal(fillAction({ fits: true, unreadBehind: 0, older: 10, busy: true }), null);
});

test("the up jump shows with the unread count behind, capped as the down control's at 99+", () => {
  assert.deepEqual(upJump(0), { show: false, count: 0, label: "Jump to the unread posts further up" });
  assert.deepEqual(upJump(68), { show: true, count: 68, label: "Jump to the unread posts further up, 68 unread" });
  assert.deepEqual(upJump(100), { show: true, count: 100, label: "Jump to the unread posts further up, 99+ unread" });
});

test("the texts of the design, word for word", () => {
  assert.equal(dividerText(100), "100 unread");
  assert.equal(sinceText(3), "3 unread since you last looked");
  assert.equal(sinceText(1), "1 unread since you last looked");
  assert.equal(SKIPPED_TEXT, "Earlier posts you've read");
  assert.equal(feedPlaceholder("shop-app", "Studio"), "Message #shop-app. Everyone on Studio can read it.");
  assert.equal(feedFilesNote("Studio"), "Everyone on Studio can open files you post here.");
  assert.equal(feedStatusLine("inspecting"), "Inspecting · no notifications");
  assert.equal(feedStatusLine("subscribed"), "Subscribed");
});

test("a feed is called by its display name, else by #slug", () => {
  assert.equal(feedTitle({ name: "Shop app", slug: "shop-app" }), "Shop app");
  assert.equal(feedTitle({ name: null, slug: "release-notes" }), "#release-notes");
});

// ---- 5b: "only mentions and replies notify me" (K56 points 2 to 4; data model revision 7)

test("5b: the header's line and the badge's tooltip in \"Only mentions and replies\" mode, word for word", () => {
  assert.equal(FEED_QUIET_LINE, "Subscribed · only mentions and replies notify");
  assert.equal(feedStatusLine("subscribed", true), FEED_QUIET_LINE);
  assert.equal(feedStatusLine("subscribed", false), "Subscribed");
  assert.equal(feedStatusLine("inspecting", true), "Inspecting · no notifications", "an inspected feed is never in the mode");
});

test("5b: the Subscribed menu is All posts, Only mentions and replies, a separator, Unsubscribe; the current mode carries the check", () => {
  assert.deepEqual(subscribedMenu({ references_only: false, references_unavailable: null }), [
    { choice: "all", label: "All posts", icon: "check", current: true, disabled: false, title: undefined },
    { choice: "references", label: "Only mentions and replies", icon: "at", current: false, disabled: false, title: undefined },
    "sep",
    { choice: "unsubscribe", label: "Unsubscribe", icon: "close", current: false, disabled: false, title: undefined },
  ]);
  assert.deepEqual(subscribedMenu({ references_only: true, references_unavailable: null }), [
    { choice: "all", label: "All posts", icon: "bell", current: false, disabled: false, title: undefined },
    { choice: "references", label: "Only mentions and replies", icon: "check", current: true, disabled: false, title: undefined },
    "sep",
    { choice: "unsubscribe", label: "Unsubscribe", icon: "close", current: false, disabled: false, title: undefined },
  ]);
  // a Feed from before revision 7 (the fields absent): every post, the choice open
  assert.deepEqual(subscribedMenu({}).map((e) => (e === "sep" ? e : [e.choice, e.current, e.disabled])), [["all", true, false], ["references", false, false], "sep", ["unsubscribe", false, false]]);
});

test("5b: a hub without the capability shows both choices disabled with its reason; Unsubscribe still works; nothing is emulated", () => {
  const why = "Studio can't do this yet (it needs a newer Mail hub).";
  const m = subscribedMenu({ references_only: false, references_unavailable: why });
  assert.deepEqual(m.map((e) => (e === "sep" ? e : [e.choice, e.current, e.disabled, e.title])), [
    ["all", true, true, why], ["references", false, true, why], "sep", ["unsubscribe", false, false, undefined],
  ]);
  for (const e of m) if (e !== "sep" && e.choice !== "unsubscribe") assert.equal(subscribedPick(e), null, e.choice + ": a disabled choice calls nothing");
});

test("5b: picking the other mode sets the flag; the current mode calls nothing; Unsubscribe unsubscribes", () => {
  const [all, refs, , unsub] = subscribedMenu({ references_only: false, references_unavailable: null }) as Exclude<ReturnType<typeof subscribedMenu>[number], "sep">[];
  assert.equal(subscribedPick(all), null, "already every post");
  assert.deepEqual(subscribedPick(refs), { set: true });
  assert.equal(subscribedPick(unsub), "unsubscribe");
  const [all2, refs2] = subscribedMenu({ references_only: true, references_unavailable: null }) as Exclude<ReturnType<typeof subscribedMenu>[number], "sep">[];
  assert.deepEqual(subscribedPick(all2), { set: false });
  assert.equal(subscribedPick(refs2), null, "already only mentions and replies");
});

// ---- K61: Subscribe is off until the feed's first post (the user 2026-12-19 07:40:09Z)

test("K61: the Subscribe button's reason, word for word: the hub's, then gone, then a feed that isn't created yet", () => {
  assert.equal(FEED_SUBSCRIBE_PENDING, "Send the first post to create this feed, then subscribe.");
  const on = { unavailable: null, gone: false, pending_create: false };
  assert.equal(feedSubscribeWhy(on, "Studio"), null, "a feed that exists: on");
  assert.equal(feedSubscribeWhy({ ...on, pending_create: true }, "Studio"), FEED_SUBSCRIBE_PENDING);
  assert.equal(feedSubscribeWhy({ ...on, gone: true }, "Studio"), "This feed was removed from Studio.");
  assert.equal(feedSubscribeWhy({ ...on, unavailable: "Studio is offline." }, "Studio"), "Studio is offline.");
  assert.equal(feedSubscribeWhy({ ...on, unavailable: "Studio is offline.", pending_create: true }, "Studio"), "Studio is offline.", "the hub's reason wins");
  assert.equal(feedSubscribeWhy({ ...on, gone: true, pending_create: true }, "Studio"), "This feed was removed from Studio.", "gone wins over pending");
  assert.equal(feedSubscribeWhy({}, "Studio"), null, "absent fields mean a feed that exists");
});

// ---- K62, added 08:13Z: a window whose load failed asks again when its hub connects

test("K62: a read window whose last load failed asks feedOpen again on any hub's event, and only then", () => {
  const err = "That feed's hub isn't connected on this device.";
  // any hub's `hub` event and `attached` alike: the URL isn't compared, since a hub saved under two addresses loads
  // through whichever one connects (feed_route), and that need not be the one the row names (row_reach)
  assert.equal(feedReopenOnHub({ reading: true, error: err }), true, "any hub's event, also one for another URL than Feed.hub");
  assert.equal(feedReopenOnHub({ reading: true, error: null }), false, "no error, no call");
  assert.equal(feedReopenOnHub({ reading: true, error: undefined }), false);
  assert.equal(feedReopenOnHub({ reading: false, error: err }), false, "a window nobody reads asks nothing (K35)");
});

// ---- K64: what "N unread since you last looked" counts (lead, 2026-12-19 08:13Z)

const sinceOf = (rows: FeedRow[]) => { const r = rows.find((x) => x.k === "since"); return r?.k === "since" ? r.n : 0; };

test("K64: a post that arrived in front of the reader isn't counted, and no line stands above it", () => {
  const a = post({ at: at(14, 0), was_unread: true }), b = post({ at: at(14, 5), unread: true, was_unread: true, from: "shlomi.222bbb" });
  const rows = feedRows({ unread_behind: 0, posts: [a, b] }, new Set([b.id]));
  assert.equal(sinceOf(rows), 1, "the line keeps its number");
  assert.deepEqual(kinds(rows), ["day", "since", "P", "P"], "it stands above the post that was unread when the reader came");
  const only = post({ at: at(14, 9), unread: true, was_unread: true });
  const none = feedRows({ unread_behind: 0, posts: [post({ at: at(14, 8) }), only] }, new Set([only.id]));
  assert.equal(none.some((r) => r.k === "since"), false, "a post that came in front of the reader alone: no line");
});

test("K64: a removed post isn't counted; the line moves to the next one, and with none left there is none", () => {
  const gone = post({ at: at(15, 0), was_unread: true, removed: true }), next = post({ at: at(15, 1), was_unread: true });
  const rows = feedRows({ unread_behind: 0, posts: [post({ at: at(14, 59) }), gone, next] });
  assert.equal(sinceOf(rows), 1);
  assert.deepEqual(kinds(rows), ["day", "P", "p", "since", "P"]);
  const all = feedRows({ unread_behind: 0, posts: [post({ at: at(15, 2), unread: true, removed: true })] });
  assert.equal(all.some((r) => r.k === "since"), false);
});

test("K64: everything else counts as before (unread at the opening, arrived while not read or below the visible part)", () => {
  const a = post({ at: at(16, 0), was_unread: true }), b = post({ at: at(16, 1), unread: true }), c = post({ at: at(16, 2), unread: true });
  assert.equal(sinceOf(feedRows({ unread_behind: 0, posts: [a, b, c] })), 3);
  assert.equal(sinceOf(feedRows({ unread_behind: 0, posts: [a, b, c] }, new Set())), 3);
});

// ---- K66 V5.3: the hole's signal (`stale` on the feed event)

test("K66: a stale feed event asks feedOpen when the window is being read, and only then", () => {
  assert.equal(feedOpenOnStale({ reading: true, stale: true }), true);
  assert.equal(feedOpenOnStale({ reading: false, stale: true }), false, "the next return to reading asks (K35)");
  assert.equal(feedOpenOnStale({ reading: true, stale: false }), false, "an ordinary feed event asks nothing");
});

// ---- K65: the feed header has the chat header's buttons (the user, 2026-12-19 08:38:13Z)

test("K65: the header's buttons after Subscribe, in the chat header's order; the menu's one rule decides which", () => {
  assert.deepEqual(feedHeaderShape({ pending_create: false, gone: false }), ["refetch", "mention", "info", "remove"], "a feed that exists");
  assert.deepEqual(feedHeaderShape({}), ["refetch", "mention", "info", "remove"]);
  assert.deepEqual(feedHeaderShape({ pending_create: true, gone: false }), ["mention", "info"], "not created yet: nothing to fetch or to remove (K60)");
  assert.deepEqual(feedHeaderShape({ pending_create: false, gone: true }), ["mention", "info", "remove"], "a feed that is gone has no Re-fetch");
  assert.equal(FEED_REFETCH_LABEL, "Re-fetch posts");
});

test("K65: what a finished Re-fetch says", () => {
  assert.equal(feedRefetchText(0), "No missing posts found.");
  assert.equal(feedRefetchText(1), "Found 1 new post.");
  assert.equal(feedRefetchText(4), "Found 4 new posts.");
});

test("K65 (09:21Z): a feed whose controls are off answers a Re-fetch with that reason; otherwise it asks", () => {
  assert.equal(feedRefetchOff({ unavailable: "office doesn't have feeds turned on." }), "office doesn't have feeds turned on.");
  assert.equal(feedRefetchOff({ unavailable: null }), null);
  assert.equal(feedRefetchOff({}), null);
});
