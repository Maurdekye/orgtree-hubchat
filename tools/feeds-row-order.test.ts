// User 2026-12-19 14:23:38Z (ticket hubchat-opening-an-unsubscribed-feed-moves-it-to): "when i click on an
// unsubscribed feed, it always moves to the top of my list. it should only do that if there are unread messages."
// A feed row's sort time follows its newest post's time as the app knows it, for every state (an inspected feed: the
// last post it was shown); opening it, the visit, and a name or picture change move nothing. Desktop and Android run
// the same list code (threads.ts `list`, feedList.ts) over the core's `sort_at`; the mock stands in for the core here.
import test from "node:test";
import assert from "node:assert/strict";
import { mockFeeds, MOCK_FEEDS_HUB_ID } from "../src/lib/mockFeeds.ts";
import { feedKey } from "../src/lib/feedkey.ts";
import { feedRowView } from "../src/lib/feedList.ts";
import type { Feed, HcEvent, HubStatus } from "../src/api";

const OFFICE = "wss://office.invalid";
const ME = "me.dev.abcdef";
const SHOP = feedKey(MOCK_FEEDS_HUB_ID, "shop-app");
const NOTES = feedKey(MOCK_FEEDS_HUB_ID, "release-notes");
const PIXEL = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==";

function world(query = "") {
  const events: HcEvent[] = [];
  const hubs = [{ url: OFFICE, name: "office", state: "connected", error: null, retry_at_ms: null, max_attachment_bytes: 1 << 30,
    features: ["v2", "threads", "thread_pictures", "reactions", "feeds"], version: "2.11.0", hub_id: MOCK_FEEDS_HUB_ID, max_feed_history: 256 } as HubStatus];
  let clock = Date.now();
  const m = mockFeeds({
    params: new URLSearchParams(query), office: OFFICE, now: () => (clock += 60_000), me: () => ME, hubs: () => hubs,
    emit: (e) => { events.push(e); }, wait: async () => {}, toast: () => {},
  } as Parameters<typeof mockFeeds>[0]);
  return { api: m.api, events };
}
const settle = async () => { for (let i = 0; i < 3; i++) await new Promise((r) => setTimeout(r, 0)); };
const place = async (api: ReturnType<typeof world>["api"], key: string) => {
  const f = (await api.feedRow(key)) as Feed;
  return { sort_at: f.sort_at, time: feedRowView(f, (a) => a).time };
};
const newest = async (api: ReturnType<typeof world>["api"], key: string) => {
  const t = await api.feedTimeline(key);
  return t.posts[t.posts.length - 1];
};

for (const [label, key] of [["an unsubscribed feed", NOTES], ["a subscribed feed", SHOP]] as const) {
  test(`row order: opening ${label} with nothing new, and a name or picture change, leave its row where it was`, async () => {
    const { api } = world();
    // the first open reads what came since the last visit (the mock's #release-notes has posts you hadn't seen)
    await api.feedOpen(key);
    await api.feedShown(key, [(await newest(api, key)).id]);
    const before = await place(api, key);
    // opened again with nothing new
    await api.feedOpen(key);
    await api.feedShown(key, [(await newest(api, key)).id]);
    assert.deepEqual(await place(api, key), before, "the open and the visit move nothing");
    await api.feedSetName(key, "Renamed");
    await api.feedSetPicture(key, PIXEL);
    await settle();
    assert.deepEqual(await place(api, key), before, "a name or picture change moves nothing");
    assert.ok(before.sort_at, "a feed with posts has a time");
    assert.equal(before.time, before.sort_at, "the row shows the time it sorts by");
  });
}

test("row order: an open that brings another sender's post to an unsubscribed feed moves it to that post's time", async () => {
  const { api } = world("feedview=1");
  await api.feedOpen(NOTES);
  const before = await place(api, NOTES);
  await api.feedViewing(NOTES);
  await settle();
  const p = await newest(api, NOTES);
  assert.ok(p.unread && !p.outgoing, "another sender's new post");
  assert.deepEqual(await place(api, NOTES), before, "unmoved until it is shown (K66)");
  await api.feedShown(NOTES, [p.id]);
  assert.deepEqual(await place(api, NOTES), { sort_at: p.at, time: p.at }, "shown: the row takes its post's time");
});
