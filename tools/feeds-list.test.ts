// Feeds in the chat list (Hubchat 1.9.0, Mail hub feeds; design rev 14 section 5.1, mockup sections 1 and 2): what
// src/lib/threads.ts `chatList` makes of the device's feeds beside the chats.
//   node --test tools/feeds-list.test.ts
import test from "node:test";
import assert from "node:assert/strict";
import { chatList, isFeedRow, type ChatFilter, type ListRow } from "../src/lib/threads.ts";
import type { ChatSummary, Feed, Message } from "../src/api";

const BOB = "bob.222222", ACME = "acme.ann.111111";
const NAMES: Record<string, string> = { [BOB]: "Bob", [ACME]: "Acme" };
const at = (minute: number) => new Date(Date.UTC(2026, 11, 17, 10, minute)).toISOString();
const chat = (peer: string, minute: number, unread = 0): ChatSummary => ({ peer, last: { id: peer + "@" + minute, peer, created_at: at(minute) } as Message, unread, needs_answer: 0 });
const HA = "96f6f426-1c2b-4a5d-9e8f-0123456789ab", HB = "3e7a9b10-55aa-4c1d-8b2e-fedcba987654";
const feed = (slug: string, o: Partial<Feed> = {}): Feed => ({
  key: "#" + (o.hub_id ?? HA) + "/" + slug, hub: "wss://studio.invalid", hub_id: HA, slug, name: null, name_by: null, name_at: null,
  picture: null, picture_by: null, picture_at: null, state: "inspecting", listed: true, unread: 0, sort_at: null, last: null,
  mention: "@feed:96f6f426/" + slug, link: "hubchat://feed?hub=" + HA + "&feed=" + slug, pending_create: false, gone: false, unavailable: null, ...o } as Feed);

interface In { chats?: ChatSummary[]; feeds?: Feed[]; filter?: ChatFilter; q?: string; open?: string | null }
const list = (i: In) => chatList({ chats: i.chats ?? [], threads: [], feeds: i.feeds ?? [], open: i.open ?? null, folded: new Set(), draft: null,
  filter: i.filter ?? "all", q: i.q ?? "", name: (a) => NAMES[a] ?? a, agent: (a) => a === ACME });
const keys = (rows: ListRow[]) => rows.map((r) => r.peer);
const row = (rows: ListRow[], key: string) => { const r = rows.find((x) => x.peer === key); assert.ok(r, "no row " + key); return r; };

test("a feed is a row among the contacts, carrying the feed", () => {
  const shop = feed("shop-app", { name: "Shop app", state: "subscribed", unread: 3, sort_at: at(52), last: { post_id: "p1", from: BOB, preview: "Receipts done", files: 0, at: at(52), removed: false, outgoing: false } });
  const { rows } = list({ chats: [chat(BOB, 41)], feeds: [shop] });
  assert.deepEqual(keys(rows), [shop.key, BOB]);
  const r = row(rows, shop.key);
  assert.equal(isFeedRow(r), true);
  assert.equal(isFeedRow(row(rows, BOB)), false);
  assert.equal(r.feed, shop, "the feed rides on its row");
  assert.equal(r.unread, 3);
  assert.equal(r.last, null, "a feed's last post is the feed's own (`feed.last`), not a chat message");
});

test("sort: a subscribed feed by its newest post; an inspected feed by when you last read it, whatever came since", () => {
  const sub = feed("shop-app", { state: "subscribed", sort_at: at(52) });
  // inspected: its last post may be newer than anything (it is the last one you SAW, as you left it), but it sorts
  // by the visit (`sort_at`), and the core moves that only when you open it and read
  const insp = feed("release-notes", { state: "inspecting", sort_at: at(5), last: { post_id: "p9", from: ACME, preview: "4.13.0 notes are up", files: 0, at: at(5), removed: false, outgoing: false } });
  const { rows } = list({ chats: [chat(BOB, 41), chat(ACME, 12)], feeds: [insp, sub] });
  assert.deepEqual(keys(rows), [sub.key, BOB, ACME, insp.key]);
  // read just now: it takes its place by that time
  const read = list({ chats: [chat(BOB, 41), chat(ACME, 12)], feeds: [{ ...insp, sort_at: at(59) }, sub] }).rows;
  assert.deepEqual(keys(read), [insp.key, sub.key, BOB, ACME]);
  // never read (no sort time): below everything that has one
  const never = list({ chats: [chat(BOB, 41)], feeds: [feed("idle", { sort_at: null })] }).rows;
  assert.deepEqual(keys(never), [BOB, feed("idle").key]);
});

test("no dot of any kind on an inspected feed: its row never carries an unread count", () => {
  const insp = feed("release-notes", { state: "inspecting", unread: 4, sort_at: at(5) });
  const r = row(list({ feeds: [insp] }).rows, insp.key);
  assert.equal(r.unread, 0);
  assert.equal(r.needs_answer, 0);
});

test("the Feeds filter: only feeds; the other filters leave feeds out; every chip counts its rows", () => {
  const feeds = [feed("shop-app", { sort_at: at(50) }), feed("release-notes", { sort_at: at(3) })];
  const input: In = { chats: [chat(BOB, 41), chat(ACME, 12)], feeds };
  assert.deepEqual(keys(list({ ...input, filter: "feeds" }).rows), feeds.map((f) => f.key));
  assert.deepEqual(keys(list({ ...input, filter: "people" }).rows), [BOB]);
  assert.deepEqual(keys(list({ ...input, filter: "agents" }).rows), [ACME]);
  const { counts } = list(input);
  assert.deepEqual(counts, { all: 4, agents: 1, people: 1, systems: 0, other: 0, feeds: 2 });
  assert.equal(list({ chats: [chat(BOB, 41)] }).counts.feeds, 0, "no feed: the chip stays away");
});

test("search finds a feed by its display name or its slug, with or without #", () => {
  const shop = feed("shop-app", { name: "Shop app", sort_at: at(50) }), notes = feed("release-notes", { sort_at: at(3) });
  const input: In = { chats: [chat(BOB, 41)], feeds: [shop, notes] };
  assert.deepEqual(keys(list({ ...input, q: "shop" }).rows), [shop.key]);
  assert.deepEqual(keys(list({ ...input, q: "Shop App" }).rows), [shop.key]);
  assert.deepEqual(keys(list({ ...input, q: "#release" }).rows), [notes.key]);
  assert.deepEqual(keys(list({ ...input, q: "release-n" }).rows), [notes.key]);
  assert.deepEqual(keys(list({ ...input, q: "bob" }).rows), [BOB]);
});

test("several hubs: the same slug on two hubs is two rows, and only then does each row name its hub", () => {
  const a = feed("build", { sort_at: at(40) }), b = feed("build", { hub_id: HB, hub: "wss://lab.invalid", sort_at: at(30), mention: "@feed:3e7a9b10/build" });
  const other = feed("shop-app", { sort_at: at(20) });
  const { rows } = list({ feeds: [a, b, other] });
  assert.deepEqual(keys(rows), [a.key, b.key, other.key]);
  assert.notEqual(a.key, b.key);
  assert.equal(row(rows, a.key).hubShown, true);
  assert.equal(row(rows, b.key).hubShown, true);
  assert.equal(row(rows, other.key).hubShown, false, "a feed whose name is unique on this list doesn't name its hub");
  // the same display name counts too: it is what the rows show
  const named = list({ feeds: [feed("x", { name: "Ops", sort_at: at(2) }), feed("y", { name: "Ops", hub_id: HB, sort_at: at(1) })] }).rows;
  assert.deepEqual(named.map((r) => r.hubShown), [true, true]);
});

test("the feed on screen is in the list even before it was listed", () => {
  const opened = feed("design-review", { listed: false, sort_at: at(58) });
  assert.deepEqual(keys(list({ chats: [chat(BOB, 41)], feeds: [opened], open: opened.key }).rows), [opened.key, BOB]);
});

// ---------------------------------------------------------------- what a feed row says (lib/feedList.ts)
import { FEED_POST_REMOVED, feedRowView } from "../src/lib/feedList.ts";

// ---- 5b: a feed in "Only mentions and replies" mode looks quiet (K56 point 2; data model revision 7)

test("5b: in \"Only mentions and replies\" mode the row keeps its number, grey and not bold, until an unread mention or reply is among them", () => {
  const last = { post_id: "p1", from: BOB, preview: "Receipts done", files: 0, at: at(52), removed: false, outgoing: false };
  const name = (a: string) => a;
  const quiet = (o: Partial<Feed> & Record<string, unknown>) => feedRowView(feed("shop-app", { state: "subscribed", unread: 4, sort_at: at(52), last, ...o }), name).quiet;
  assert.equal(quiet({ references_only: true, unread_references: 0 }), true, "no unread reference: quiet");
  assert.equal(quiet({ references_only: true, unread_references: 1 }), false, "an unread mention or reply: the normal badge");
  assert.equal(quiet({ references_only: false, unread_references: 0 }), false, "every post notifies: never quiet");
  assert.equal(quiet({}), false, "a Feed from before revision 7: never quiet");
  assert.equal(quiet({ state: "inspecting", references_only: true, unread_references: 0 }), false, "inspecting: no number at all, so nothing to quiet");
  // the number stays on the row: the list's own count is unchanged by the mode
  const q = feed("shop-app", { state: "subscribed", unread: 4, sort_at: at(52), last, ...({ references_only: true, unread_references: 0 } as Partial<Feed>) });
  assert.equal(row(list({ feeds: [q] }).rows, q.key).unread, 4);
});

test("a feed row: name or #slug, the last post as \"sender: text\", the time; an inspected row as you left it", () => {
  const names: Record<string, string> = { [BOB]: "Bob" };
  const name = (a: string) => names[a] ?? a;
  const last = (o: Partial<NonNullable<Feed["last"]>> = {}) => ({ post_id: "p1", from: BOB, preview: "Receipts done", files: 0, at: at(52), removed: false, outgoing: false, ...o });
  const sub = feedRowView(feed("shop-app", { name: "Shop app", state: "subscribed", sort_at: at(52), last: last() }), name);
  assert.deepEqual(sub, { name: "Shop app", sender: "Bob", text: "Receipts done", muted: false, time: at(52), state: "subscribed", quiet: false });
  assert.equal(feedRowView(feed("release-notes", { last: last({ from: "docs.x.123456" }), sort_at: at(5) }), name).name, "#release-notes");
  assert.equal(feedRowView(feed("release-notes", { last: last({ from: "docs.x.123456" }), sort_at: at(5) }), name).sender, "docs.x.123456", "a sender the directory doesn't name shows its address");
  // the row shows its sort time (`sort_at`, the core's: the row's post's time, K67, else the visit)
  const insp = feedRowView(feed("release-notes", { state: "inspecting", sort_at: at(30), last: last({ at: at(5) }) }), name);
  assert.equal(insp.time, at(30));
  assert.equal(insp.state, "inspecting");
  // your own post reads You:, as in a chat
  assert.equal(feedRowView(feed("x", { last: last({ outgoing: true }) }), name).sender, "You");
  // removed by its author (K24): the view's two words, muted, no sender
  const gone = feedRowView(feed("x", { last: last({ removed: true, preview: "" }) }), name);
  assert.deepEqual([gone.sender, gone.text, gone.muted], [null, FEED_POST_REMOVED, true]);
  assert.equal(FEED_POST_REMOVED, "Post removed");
  // a post of files only
  assert.equal(feedRowView(feed("x", { last: last({ preview: "", files: 1 }) }), name).text, "1 file");
  assert.equal(feedRowView(feed("x", { last: last({ preview: "", files: 3 }) }), name).text, "3 files");
  // nothing yet: only when this device knows the feed has no post (B1's `Feed.empty`, read as optional until it lands)
  const empty = { empty: true } as Partial<Feed>;
  const none = feedRowView(feed("x", { sort_at: at(1), ...empty }), name);
  assert.deepEqual([none.sender, none.text, none.muted, none.time], [null, "No posts yet", true, at(1)]);
  // listed on another device: the last post seen isn't on this one; a blank line, the time kept (lead, 16:29Z)
  for (const state of ["inspecting", "subscribed"] as const) {
    const unseen = feedRowView(feed("x", { state, sort_at: at(2) }), name);
    assert.deepEqual([unseen.sender, unseen.text, unseen.muted, unseen.time], [null, "", false, at(2)], state);
    assert.equal(feedRowView(feed("x", { state, sort_at: at(2), ...({ empty: false } as Partial<Feed>) }), name).text, "", state + ": empty false");
  }
});

// ---------------------------------------------------------------- K60: the row of a feed that isn't created yet
import * as feedList from "../src/lib/feedList.ts";

// confirmed in the create step, not posted to: the core's row (`useFeedRow`) says pending_create, empty, no sort time
const pending = (slug: string, o: Partial<Feed> = {}): Feed => feed(slug, { name: "Feed test", state: "inspecting", listed: false, pending_create: true, ...({ empty: true } as Partial<Feed>), ...o });

test("K60: an open pending feed's row leads the list, as a new chat's does, and counts in All and Feeds", () => {
  const p = pending("feed-test");
  const shop = feed("shop-app", { name: "Shop app", state: "subscribed", sort_at: at(52) });
  const l = list({ chats: [chat(BOB, 59)], feeds: [shop, p], open: p.key });
  assert.deepEqual(keys(l.rows), [p.key, BOB, shop.key], "first, before the newest chat");
  assert.equal(row(l.rows, p.key).feed, p);
  assert.equal(row(l.rows, p.key).unread, 0);
  assert.deepEqual([l.counts.all, l.counts.feeds], [3, 2]);
  assert.deepEqual(keys(list({ chats: [chat(BOB, 59)], feeds: [shop, p], open: p.key, filter: "feeds" }).rows), [p.key, shop.key]);
});

test("K60: with a first post waiting, the pending row sorts by that post's time, open or not", () => {
  const p = pending("feed-test", { sort_at: at(45) });
  const shop = feed("shop-app", { state: "subscribed", sort_at: at(52) });
  for (const open of [p.key, null]) assert.deepEqual(keys(list({ chats: [chat(BOB, 41)], feeds: [shop, p], open }).rows), [shop.key, p.key, BOB], String(open));
});

test("K60: the list adds the open window's pending row only when its own feeds don't hold that key; otherwise the same array", () => {
  const add = (feedList as Record<string, unknown>).withPendingFeed as (feeds: readonly Feed[], row: Feed | null, open: string | null) => readonly Feed[];
  assert.equal(typeof add, "function", "lib/feedList.ts withPendingFeed");
  const shop = feed("shop-app"), p = pending("feed-test"), feeds = [shop];
  assert.deepEqual(add(feeds, p, p.key).map((f) => f.key), [shop.key, p.key], "open and pending: added");
  assert.equal(add(feeds, null, p.key), feeds, "no row for the open key");
  assert.equal(add(feeds, p, null), feeds, "not open: no row (Android passes null)");
  assert.equal(add(feeds, p, BOB), feeds, "another chat open: no row");
  assert.equal(add(feeds, feed("feed-test"), feeds[0].key.replace("shop-app", "feed-test")), feeds, "a row that isn't pending_create is the list's business");
  const held = [shop, { ...p, pending_create: false }];
  assert.equal(add(held, p, p.key), held, "the list already holds the key (a first post waiting)");
  assert.deepEqual(keys(list({ chats: [chat(BOB, 41)], feeds: add(feeds, p, BOB), open: BOB }).rows), [BOB, shop.key], "closed: the row is gone");
});

test("K60: one menu rule: a pending feed has Open and Copy mention, no separator, no Remove from list", () => {
  const shape = (feedList as Record<string, unknown>).feedMenuShape as (f: Feed, withOpen: boolean) => string[];
  assert.equal(typeof shape, "function", "lib/feedList.ts feedMenuShape");
  assert.deepEqual(shape(pending("feed-test"), true), ["open", "mention"]);
  assert.deepEqual(shape(pending("feed-test"), false), ["mention"], "Android's ⋮ menu of the open feed");
  assert.deepEqual(shape(feed("shop-app"), true), ["open", "mention", "sep", "remove"]);
  assert.deepEqual(shape(feed("shop-app"), false), ["mention", "sep", "remove"]);
});
