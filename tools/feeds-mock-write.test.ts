// The browser mock's feed write calls (Hubchat 1.9.0, Mail hub feeds; B4b): src/lib/mockFeeds.ts answers feedSend,
// feedRetry, feedDiscardPost, feedRemovePost, feedReact, feedSetName, feedSetPicture, feedBody, feedDownload,
// feedCancelTransfer and feedOpenFile as the core does (crates/hubchat-core/src/engine_feeds_write.rs), in the team
// model's shapes, and the seeded world stays as it was.
//   node --test tools/feeds-mock-write.test.ts
import test from "node:test";
import assert from "node:assert/strict";
import { mockFeeds, MOCK_FEEDS_HUB_ID } from "../src/lib/mockFeeds.ts";
import { feedKey } from "../src/lib/feedkey.ts";
import type { FeedTimeline, HcEvent, HubStatus } from "../src/api";

const OFFICE = "wss://office.invalid";
const ME = "alex.3be2c9", MAYA = "maya.e71f2b";
const SHOP = feedKey(MOCK_FEEDS_HUB_ID, "shop-app");
const PNG = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==";

/** A mock with no waiting (every step runs at once) unless `wait` says otherwise; it records every event, the
 *  window of `watch` at each of its `feed` events, and the toasts. */
function world(query = "", o: { watch?: string; wait?: (ms: number) => Promise<void>; now?: () => number } = {}) {
  const events: HcEvent[] = [], toasts: string[] = [], snaps: FeedTimeline[] = [];
  const hubs = [{ url: OFFICE, name: "office", state: "connected", error: null, retry_at_ms: null, max_attachment_bytes: 1 << 30,
    features: ["v2", "threads", "thread_pictures", "reactions", "feeds"], version: "2.11.0", hub_id: MOCK_FEEDS_HUB_ID, max_feed_history: 256 } as HubStatus];
  let api: ReturnType<typeof mockFeeds>["api"] | null = null;
  const m = mockFeeds({
    params: new URLSearchParams(query), office: OFFICE, now: o.now ?? (() => Date.now()), me: () => ME, hubs: () => hubs,
    emit: (e) => { events.push(e); if (api && o.watch && e.type === "feed" && e.key === o.watch) void api.feedTimeline(o.watch).then((t) => snaps.push(t)); },
    wait: o.wait ?? (async () => {}),
    toast: (t: string) => { toasts.push(t); },
  } as Parameters<typeof mockFeeds>[0]);
  api = m.api;
  return { api: m.api, events, toasts, snaps };
}
/** Everything the mock started runs to its end. */
const settle = async () => { for (let i = 0; i < 3; i++) await new Promise((r) => setTimeout(r, 0)); };
const last = (t: FeedTimeline) => t.posts[t.posts.length - 1];

test("every write call answers: none says it isn't built yet", async () => {
  const { api } = world("feedfailed=1");
  await api.feedOpen(SHOP);
  const calls: [string, () => Promise<unknown>][] = [
    ["feedSend", () => api.feedSend({ id: "n1", key: SHOP, body: "Hello", attachments: [] })],
    ["feedRetry", () => api.feedRetry(SHOP, "mock-failed-post")],
    ["feedDiscardPost", () => api.feedDiscardPost(SHOP, "n1")],
    ["feedRemovePost", () => api.feedRemovePost(SHOP, "shp3")],
    ["feedReact", () => api.feedReact(SHOP, "shp9", "👍", "add")],
    ["feedSetName", () => api.feedSetName(SHOP, "Shop")],
    ["feedSetPicture", () => api.feedSetPicture(SHOP, PNG)],
    ["feedBody", () => api.feedBody(SHOP, "shp9")],
    ["feedDownload", () => api.feedDownload(SHOP, "shp7", "shp7-f7")],
    ["feedCancelTransfer", () => api.feedCancelTransfer(SHOP, "shp7", "shp7-f7")],
    ["feedOpenFile", () => api.feedOpenFile(SHOP, "shp7", "shp7-f7", false)],
  ];
  for (const [name, call] of calls) {
    const said = await call().then(() => null, (e: unknown) => String(e));
    assert.doesNotMatch(said ?? "", /isn't built yet/, name);
  }
});

test("a post shows at once as queued at the end of the window, then sending, then as an own post under the hub's id", async () => {
  const { api, events, snaps } = world("", { watch: SHOP });
  await api.feedOpen(SHOP);
  snaps.length = 0; events.length = 0;
  await api.feedSend({ id: "n1", key: SHOP, body: "Pushing the receipts branch now.", attachments: [] });
  await settle();
  const states = snaps.map((t) => last(t)).map((p) => p.state ?? (p.id === "n1" ? "?" : "hub"));
  assert.equal(states[0], "queued", "shown at once");
  assert.ok(states.includes("sending"), "then sending: " + states.join(","));
  assert.equal(states[states.length - 1], "hub", "then on the hub");
  const q = last(snaps[0]);
  assert.deepEqual([q.id, q.seq, q.outgoing, q.from, q.body], ["n1", "", true, ME, "Pushing the receipts branch now."]);
  const t = await api.feedTimeline(SHOP);
  const p = last(t);
  assert.deepEqual([p.id, p.seq, p.outgoing, p.from, p.unread, p.state, p.body], ["shp12", "12", true, ME, false, undefined, "Pushing the receipts branch now."]);
  assert.equal(t.posts.filter((x) => x.id === "n1").length, 0, "the queued post left the window");
  assert.ok(events.some((e) => e.type === "feeds"), "the list hears of it");
  const row = (await api.feeds()).find((f) => f.key === SHOP)!;
  assert.deepEqual([row.last?.post_id, row.last?.outgoing, row.unread], ["shp12", true, 0], "the open read the window; our post is never unread");
});

test("a reply keeps its reply_to and shows its quote, queued and on the hub", async () => {
  const { api, snaps } = world("", { watch: SHOP });
  await api.feedOpen(SHOP);
  snaps.length = 0;
  await api.feedSend({ id: "n2", key: SHOP, body: "Noted.", reply_to: "shp2", attachments: [] });
  await settle();
  for (const p of [last(snaps[0]), last(await api.feedTimeline(SHOP))]) {
    assert.equal(p.reply_to, "shp2");
    assert.deepEqual([p.quote?.id, p.quote?.seq, p.quote?.from], ["shp2", "2", MAYA]);
    assert.match(p.quote?.preview ?? "", /Working on receipts/);
  }
});

test("a post's files go up with their states and upload transfer events, then stay as ours", async () => {
  const { api, events, snaps } = world("", { watch: SHOP });
  await api.feedOpen(SHOP);
  snaps.length = 0; events.length = 0;
  await api.feedSend({ id: "n3", key: SHOP, body: "", attachments: [{ name: "receipt.png", bytes: 48_000, source: "C:/pics/receipt.png" }] });
  await settle();
  const fileStates = snaps.map((t) => last(t).files[0]?.state);
  assert.equal(fileStates[0], "pending");
  assert.ok(fileStates.includes("uploading"), fileStates.join(","));
  const f0 = last(snaps[0]).files[0];
  assert.deepEqual([f0.name, f0.bytes, f0.source, f0.id, f0.mime], ["receipt.png", 48_000, "C:/pics/receipt.png", null, "image/png"]);
  const up = events.filter((e): e is Extract<HcEvent, { type: "transfer" }> => e.type === "transfer");
  assert.ok(up.length > 1 && up.every((e) => e.upload && e.feed === SHOP && e.message_id === "n3" && e.local_id === f0.local_id && e.total === 48_000));
  assert.equal(up[up.length - 1].done, 48_000);
  const p = last(await api.feedTimeline(SHOP));
  assert.equal(p.seq, "12");
  assert.deepEqual([p.files[0].state, p.files[0].source, p.files[0].local_id, typeof p.files[0].id], ["uploaded", "C:/pics/receipt.png", f0.local_id, "string"]);
});

test("the first post to a feed confirmed in New chat puts it on the hub and in the list", async () => {
  const { api } = world();
  const opened = await api.openFeed(OFFICE, "ops-notes", true, "Ops notes");
  assert.equal(opened.result, "opened");
  const key = feedKey(MOCK_FEEDS_HUB_ID, "ops-notes");
  assert.ok(!(await api.feeds()).some((f) => f.key === key), "not listed before the post");
  await api.feedSend({ id: "n4", key, body: "First.", attachments: [] });
  await settle();
  const row = (await api.feeds()).find((f) => f.key === key);
  assert.ok(row, "listed after the post");
  assert.deepEqual([row.name, row.name_by, row.pending_create, row.listed, row.state], ["Ops notes", ME, false, true, "inspecting"]);
  const t = await api.feedTimeline(key);
  assert.deepEqual(t.posts.map((p) => [p.id, p.seq, p.state]), [["opp1", "1", undefined]]);
  assert.equal(t.error, null);
});

// K60: a feed confirmed in New chat and not posted to yet. The mock answers as the core does.
const OPS = feedKey(MOCK_FEEDS_HUB_ID, "ops-notes");
/** A world whose posts stay queued (the pipeline's first wait never ends) and whose clock the test sets. */
function held() {
  let t = Date.parse("2026-12-18T22:00:00.000Z");
  const w = world("", { wait: () => new Promise<void>(() => {}), now: () => t });
  return { ...w, at: (iso: string) => { t = Date.parse(iso); } };
}

test("K60: a pending feed's row says it is empty and has no time until a post waits", async () => {
  const { api } = held();
  const opened = await api.openFeed(OFFICE, "ops-notes", true, "Ops notes");
  assert.equal(opened.result, "opened");
  assert.ok(opened.result === "opened" && opened.feed.empty && opened.feed.sort_at === null, "openFeed's row");
  const row = await api.feedRow(OPS);
  assert.deepEqual([row?.pending_create, row?.empty, row?.sort_at, row?.listed], [true, true, null, false]);
});

test("K60: feeds() holds a pending feed while a post waits in it, sorted by the newest waiting post", async () => {
  const { api, at } = held();
  await api.openFeed(OFFICE, "ops-notes", true, "Ops notes");
  assert.ok(!(await api.feeds()).some((f) => f.key === OPS), "not before a post waits");
  at("2026-12-18T22:01:00.000Z");
  await api.feedSend({ id: "k1", key: OPS, body: "First.", attachments: [] });
  at("2026-12-18T22:02:00.000Z");
  await api.feedSend({ id: "k2", key: OPS, body: "Second.", attachments: [] });
  await settle();
  const rows = (await api.feeds()).filter((f) => f.key === OPS);
  assert.equal(rows.length, 1, "one row");
  assert.deepEqual([rows[0].pending_create, rows[0].empty, rows[0].sort_at, rows[0].name, rows[0].listed], [true, true, "2026-12-18T22:02:00.000Z", "Ops notes", false]);
  assert.deepEqual(await api.feedRow(OPS), rows[0], "the window's row is the list's");
  assert.equal(rows[0].last, null, "a waiting post is in no feed's row");
  await api.feedDiscardPost(OPS, "k2");
  assert.equal((await api.feeds()).find((f) => f.key === OPS)?.sort_at, "2026-12-18T22:01:00.000Z", "the newest post still waiting");
  await api.feedDiscardPost(OPS, "k1");
  assert.ok(!(await api.feeds()).some((f) => f.key === OPS), "the list lets go with the last waiting post");
  assert.deepEqual([(await api.feedRow(OPS))?.pending_create, (await api.feedRow(OPS))?.sort_at], [true, null], "the window keeps its row");
});

test("K60: queueing a post in a pending feed sends feeds, and so does discarding it; a listed feed's post doesn't", async () => {
  const { api, events } = held();
  await api.openFeed(OFFICE, "ops-notes", true, null);
  events.length = 0;
  await api.feedSend({ id: "k1", key: OPS, body: "First.", attachments: [] });
  assert.ok(events.some((e) => e.type === "feeds"), "queued: " + JSON.stringify(events));
  events.length = 0;
  await api.feedDiscardPost(OPS, "k1");
  assert.ok(events.some((e) => e.type === "feeds"), "discarded: " + JSON.stringify(events));
  events.length = 0;
  await api.feedSend({ id: "k3", key: SHOP, body: "Not new.", attachments: [] });
  assert.ok(!events.some((e) => e.type === "feeds"), "a listed feed's queue changes no list: " + JSON.stringify(events));
});

test("K60: feedRemoveFromList leaves a feed that isn't created yet as it is, as the core does", async () => {
  const { api, events } = held();
  await api.openFeed(OFFICE, "ops-notes", true, "Ops notes");
  const before = await api.feedRow(OPS);
  events.length = 0;
  await api.feedRemoveFromList(OPS);
  assert.deepEqual(await api.feedRow(OPS), before, "still the pending row");
  assert.equal((await api.feedRow(OPS))?.pending_create, true);
  assert.deepEqual(events, [], "no event");
});

test("K61: feedSubscribe on a feed that isn't created yet answers the core's sentence and changes nothing", async () => {
  const { api, events } = held();
  await api.openFeed(OFFICE, "ops-notes", true, "Ops notes");
  const before = await api.feedRow(OPS);
  events.length = 0;
  await assert.rejects(api.feedSubscribe(OPS), (e: unknown) => String(e) === "Send the first post to create this feed, then subscribe.");
  assert.deepEqual(await api.feedRow(OPS), before, "still the pending row");
  assert.deepEqual(events, [], "no event");
});

test("K63: a first post the hub takes is the new feed's last, with its time, window open or not", async () => {
  const t = Date.parse("2026-12-19T08:00:00.000Z");
  const { api } = world("", { now: () => t });
  await api.openFeed(OFFICE, "ops-notes", true, "Ops notes");
  await api.feedSend({ id: "n1", key: OPS, body: "First.", attachments: [] });
  await settle();
  const row = (await api.feeds()).find((f) => f.key === OPS);
  assert.deepEqual([row?.last?.post_id, row?.last?.outgoing, row?.sort_at, row?.state], ["opp1", true, "2026-12-19T08:00:00.000Z", "inspecting"]);
});

test("K63: an own post in an inspected feed is its last, with its time; a subscribed feed's row is as before", async () => {
  let t = Date.parse("2026-12-19T08:00:00.000Z");
  const { api } = world("", { now: () => t });
  const notes = feedKey(MOCK_FEEDS_HUB_ID, "release-notes");
  await api.feedSend({ id: "n1", key: notes, body: "Mine.", attachments: [] });
  await settle();
  const row = (await api.feeds()).find((f) => f.key === notes);
  assert.deepEqual([row?.last?.post_id, row?.last?.outgoing, row?.sort_at, row?.state], ["rep10", true, "2026-12-19T08:00:00.000Z", "inspecting"]);
  t = Date.parse("2026-12-19T08:05:00.000Z");
  await api.feedSend({ id: "n2", key: SHOP, body: "Mine too.", attachments: [] });
  await settle();
  const shop = (await api.feeds()).find((f) => f.key === SHOP);
  assert.deepEqual([shop?.last?.post_id, shop?.last?.outgoing, shop?.sort_at, shop?.state], ["shp12", true, "2026-12-19T08:05:00.000Z", "subscribed"], "its newest post");
});

test("K66 V7: feedViewing takes the feed on screen and null, quietly", async () => {
  const { api, events } = world();
  await api.feedOpen(SHOP);
  events.length = 0;
  assert.equal(await api.feedViewing(SHOP), undefined);
  assert.equal(await api.feedViewing(null), undefined);
  assert.deepEqual(events, [], "no event");
});

const NOTES = feedKey(MOCK_FEEDS_HUB_ID, "release-notes");

test("K66 ?feedview=1: an inspected feed on screen gets another sender's post, unread, with no alert and its row unmoved", async () => {
  const { api, events } = world("feedview=1");
  await api.feedOpen(NOTES);
  await settle();
  const row = await api.feedRow(NOTES), before = (await api.feedTimeline(NOTES)).posts.length;
  events.length = 0;
  await api.feedViewing(NOTES);
  await settle();
  const t = await api.feedTimeline(NOTES), p = last(t);
  assert.equal(t.posts.length, before + 1, "one post came");
  assert.ok(p.unread && !p.outgoing, "another sender's post, unread");
  assert.deepEqual(events.map((e) => e.type), ["feed"], "the window hears of it; no feeds, no feed_incoming");
  assert.deepEqual(await api.feedRow(NOTES), row, "the row doesn't move");
});

test("K66 ?feedview=1: a subscribed feed on screen, or none, gets nothing from the room", async () => {
  const { api, events } = world("feedview=1");
  await api.feedOpen(SHOP);
  await settle();
  const before = (await api.feedTimeline(SHOP)).posts.length;
  events.length = 0;
  await api.feedViewing(SHOP);
  await api.feedViewing(null);
  await settle();
  assert.equal((await api.feedTimeline(SHOP)).posts.length, before);
  assert.deepEqual(events, []);
});

test("K66 ?feedview=1&feedstale=1: the room's hole signal for the feed on screen", async () => {
  const { api, events } = world("feedview=1&feedstale=1");
  await api.feedOpen(NOTES);
  await settle();
  events.length = 0;
  await api.feedViewing(NOTES);
  await settle();
  assert.deepEqual(events, [{ type: "feed", key: NOTES, stale: true }]);
});

test("?feedfailed=1 shows a failed own post in #shop-app; Retry sends it, Delete drops it; the seeded world has none", async () => {
  {
    const { api } = world();
    const t = await api.feedOpen(SHOP);
    assert.equal(t.posts.length, 11);
    assert.ok(t.posts.every((p) => p.state === undefined), "no own post waiting in the seeded world");
    await assert.rejects(api.feedRetry(SHOP, "shp9"), /only a failed post of yours can be retried/);
  }
  {
    const { api } = world("feedfailed=1");
    const p = last(await api.feedOpen(SHOP));
    assert.deepEqual([p.id, p.state, p.outgoing, p.seq], ["mock-failed-post", "failed", true, ""]);
    assert.ok(p.error && p.error.length > 0, "it says why");
    await api.feedRetry(SHOP, "mock-failed-post");
    await settle();
    const t = await api.feedTimeline(SHOP);
    assert.deepEqual([last(t).seq, last(t).outgoing, last(t).state], ["12", true, undefined]);
    assert.equal(t.posts.filter((x) => x.id === "mock-failed-post").length, 0);
  }
  {
    const { api, events } = world("feedfailed=1");
    await api.feedOpen(SHOP);
    events.length = 0;
    assert.equal(await api.feedDiscardPost(SHOP, "mock-failed-post"), null);
    assert.ok(!(await api.feedTimeline(SHOP)).posts.some((x) => x.id === "mock-failed-post"));
    assert.ok(events.some((e) => e.type === "feed" && e.key === SHOP));
    await assert.rejects(api.feedDiscardPost(SHOP, "shp3"), /isn't waiting to be sent/);
  }
});

test("Remove for everyone: an own post becomes a removed line; another's is refused; a waiting one leaves the queue", async () => {
  const { api, events } = world("feedfailed=1");
  await api.feedOpen(SHOP);
  events.length = 0;
  await api.feedRemovePost(SHOP, "shp3");
  const p = (await api.feedTimeline(SHOP)).posts.find((x) => x.id === "shp3")!;
  assert.deepEqual([p.removed, p.body, p.files.length, p.reactions.length], [true, "", 0, 0]);
  assert.ok(events.some((e) => e.type === "feed") && events.some((e) => e.type === "feeds"));
  await assert.rejects(api.feedRemovePost(SHOP, "shp2"), /Only your own posts can be removed/);
  await api.feedRemovePost(SHOP, "mock-failed-post");
  assert.ok(!(await api.feedTimeline(SHOP)).posts.some((x) => x.id === "mock-failed-post"));
});

test("a reaction shows as pending, then as the hub's word; removing one takes ours away", async () => {
  const { api, snaps } = world("", { watch: SHOP });
  await api.feedOpen(SHOP);
  snaps.length = 0;
  await api.feedReact(SHOP, "shp9", "👍", "add");
  await settle();
  const first = snaps[0].posts.find((x) => x.id === "shp9")!;
  assert.deepEqual(first.pending_reactions, [{ emoji: "👍", op: "add" }]);
  let p = (await api.feedTimeline(SHOP)).posts.find((x) => x.id === "shp9")!;
  assert.deepEqual(p.reactions, [{ emoji: "👍", count: 1, actors: [ME], mine: true }]);
  assert.ok(!p.pending_reactions?.length);
  await api.feedReact(SHOP, "shp6", "👍", "remove");
  await settle();
  p = (await api.feedTimeline(SHOP)).posts.find((x) => x.id === "shp6")!;
  assert.deepEqual(p.reactions, [{ emoji: "👍", count: 1, actors: [MAYA], mine: false }]);
  await assert.rejects(api.feedReact(SHOP, "shp9", "👍", "toggle" as "add"), /op must be add or remove/);
});

test("the name: set and cleared with who and when; a feed not on the hub yet changes its create step's name", async () => {
  const { api } = world();
  const before = Date.now();
  await api.feedSetName(SHOP, "  Shop  ");
  let row = (await api.feeds()).find((f) => f.key === SHOP)!;
  assert.deepEqual([row.name, row.name_by], ["Shop", ME]);
  assert.ok(Date.parse(row.name_at!) >= before - 1000);
  await api.feedSetName(SHOP, null);
  row = (await api.feeds()).find((f) => f.key === SHOP)!;
  assert.equal(row.name, null);
  await assert.rejects(api.feedSetName(SHOP, "x".repeat(49)), /one line of up to 48 characters/);
  await api.openFeed(OFFICE, "ops-notes", true, "Ops");
  const key = feedKey(MOCK_FEEDS_HUB_ID, "ops-notes");
  await api.feedSetName(key, "Ops notes");
  await api.feedSend({ id: "n5", key, body: "First.", attachments: [] });
  await settle();
  assert.equal((await api.feeds()).find((f) => f.key === key)?.name, "Ops notes");
});

test("the picture: set and cleared with who and when, served by feedPicture; refused before the first post", async () => {
  const { api } = world();
  const rec = await api.feedSetPicture(SHOP, "data:image/png;base64," + PNG, { x: 0, y: 0, size: 1 });
  assert.equal(rec.data, PNG);
  let row = (await api.feeds()).find((f) => f.key === SHOP)!;
  assert.deepEqual([row.picture?.revision, row.picture_by], [rec.revision, ME]);
  assert.notEqual(rec.revision, "1-shop-app", "a new revision");
  assert.equal((await api.feedPicture(SHOP))?.data, PNG);
  const gone = await api.feedSetPicture(SHOP, null);
  assert.equal(gone.data, null);
  row = (await api.feeds()).find((f) => f.key === SHOP)!;
  assert.equal(row.picture, null);
  assert.equal(await api.feedPicture(SHOP), null);
  await api.openFeed(OFFICE, "ops-notes", true, null);
  await assert.rejects(api.feedSetPicture(feedKey(MOCK_FEEDS_HUB_ID, "ops-notes"), PNG), /Send the first post to create this feed/);
});

test("a long post shows its first 20,000 characters with body_bytes; feedBody answers the whole text", async () => {
  const { api } = world();
  await api.feedOpen(SHOP);
  const long = "é".repeat(40_000);
  await api.feedSend({ id: "n6", key: SHOP, body: long, attachments: [] });
  await settle();
  const p = last(await api.feedTimeline(SHOP));
  assert.equal([...p.body].length, 20_000);
  assert.equal(p.body_bytes, 80_000);
  assert.equal(await api.feedBody(SHOP, p.id), long);
  assert.equal(await api.feedBody(SHOP, "shp9"), "Checkout tests are ready at commit 4f2a91c. Releasing the claim.");
  await assert.rejects(api.feedBody(SHOP, "nope"), /isn't here any more/);
});

test("a download goes through the transfer event to a saved file that opens; a cancel stops it", async () => {
  const { api, events, toasts } = world();
  await api.feedOpen(SHOP);
  await assert.rejects(api.feedOpenFile(SHOP, "shp7", "shp7-f7", false), /not downloaded yet/);
  events.length = 0;
  await api.feedDownload(SHOP, "shp7", "shp7-f7");
  await settle();
  const down = events.filter((e): e is Extract<HcEvent, { type: "transfer" }> => e.type === "transfer");
  assert.ok(down.length > 1 && down.every((e) => !e.upload && e.feed === SHOP && e.message_id === "shp7" && e.local_id === "shp7-f7" && e.total === 182_044));
  assert.equal(down[down.length - 1].done, 182_044);
  const f = (await api.feedTimeline(SHOP)).posts.find((x) => x.id === "shp7")!.files[0];
  assert.deepEqual([f.state, f.download?.state, f.local_path], ["done", "done", "Downloads/order-history.png"]);
  await api.feedOpenFile(SHOP, "shp7", "shp7-f7", false);
  await api.feedOpenFile(SHOP, "shp7", "shp7-f7", true);
  assert.deepEqual(toasts, ["Opening order-history.png", "Showing order-history.png in its folder"]);

  const slow = world("", { wait: (ms) => new Promise((r) => setTimeout(r, Math.min(ms, 5))) });
  await slow.api.feedOpen(SHOP);
  await slow.api.feedDownload(SHOP, "shp7", "shp7-f7");
  await slow.api.feedCancelTransfer(SHOP, "shp7", "shp7-f7");
  await new Promise((r) => setTimeout(r, 200));
  const c = (await slow.api.feedTimeline(SHOP)).posts.find((x) => x.id === "shp7")!.files[0];
  assert.deepEqual([c.state, c.download?.state, c.local_path], ["cancelled", "cancelled", null]);
  await assert.rejects(slow.api.feedCancelTransfer(SHOP, "shp7", "shp7-f7"), /can no longer be cancelled/);
});

test("the seeded world is as it was: three listed feeds, #shop-app's unread and posts", async () => {
  const { api } = world();
  const rows = await api.feeds();
  assert.deepEqual(rows.map((f) => [f.slug, f.state, f.unread]), [["shop-app", "subscribed", 3], ["release-notes", "inspecting", 0], ["build", "subscribed", 276]]);
  const t = await api.feedOpen(SHOP);
  assert.deepEqual(t.posts.map((p) => p.id), Array.from({ length: 11 }, (_, i) => "shp" + (i + 1)));
  const f = t.posts.find((p) => p.id === "shp7")!.files[0];
  assert.deepEqual(f, { id: "f7", local_id: "shp7-f7", name: "order-history.png", bytes: 182_044, mime: "image/png", source: null, local_path: null, state: "remote", error: null });
  assert.ok(t.posts.every((p) => !("pending_reactions" in p) && !("body_bytes" in p) && !("state" in p)));
});
