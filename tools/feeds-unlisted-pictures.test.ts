// K68 (contract-clarifications.md): the mock's picture of a feed that isn't in your list. Its hits and chips carry
// `picture_at` and no `picture`; feedPicture(key, picture_at) asks the "hub" once per picture_at and keeps the answer;
// `pictureRequests` counts what reached the "hub", per `${key} ${picture_at}`, for the view's proofs.
import test from "node:test";
import assert from "node:assert/strict";
import { mockFeeds, MOCK_FEEDS_HUB_ID } from "../src/lib/mockFeeds.ts";
import { feedKey } from "../src/lib/feedkey.ts";
import type { HcEvent, HubStatus } from "../src/api";

const OFFICE = "wss://office.invalid";
const OPS = feedKey(MOCK_FEEDS_HUB_ID, "ops-handbook");
const DESIGN = feedKey(MOCK_FEEDS_HUB_ID, "design-review");
const SHOP = feedKey(MOCK_FEEDS_HUB_ID, "shop-app");

function world() {
  const events: HcEvent[] = [];
  const hubs = [{ url: OFFICE, name: "office", state: "connected", error: null, retry_at_ms: null, max_attachment_bytes: 1 << 30,
    features: ["v2", "threads", "thread_pictures", "reactions", "feeds"], version: "2.11.0", hub_id: MOCK_FEEDS_HUB_ID, max_feed_history: 256 } as HubStatus];
  const m = mockFeeds({
    params: new URLSearchParams(""), office: OFFICE, now: () => Date.now(), me: () => "me.dev.abcdef", hubs: () => hubs,
    emit: (e) => { events.push(e); }, wait: async () => {}, toast: () => {},
  } as Parameters<typeof mockFeeds>[0]);
  return { api: m.api, count: m.pictureRequests, events };
}

test("K68 mock: found feeds and chips not in the list carry picture_at and no picture; a listed one keeps its picture", async () => {
  const { api } = world();
  const hits = (await api.findFeeds("")).hits;
  const ops = hits.find((h) => h.key === OPS)!, design = hits.find((h) => h.key === DESIGN)!, shop = hits.find((h) => h.key === SHOP)!;
  assert.equal(ops.listed, false);
  assert.ok(ops.picture_at, "a picture_at");
  assert.equal(ops.picture, null, "no picture metadata for a feed not in the list");
  assert.equal(design.picture_at, null, "no picture: null");
  assert.ok(shop.picture && shop.picture_at, "a feed of the list keeps its picture");
  const [ref] = await api.feedRefs([{ mention: "@feed:96f6f426/ops-handbook", via: null }]);
  assert.deepEqual([ref.status, ref.picture, ref.picture_at], ["found", null, ops.picture_at]);
});

test("K68 mock: feedPicture(key, picture_at) asks once per picture_at, keeps it, and fires nothing", async () => {
  const { api, count, events } = world();
  const at = (await api.findFeeds("ops")).hits[0].picture_at!;
  const first = await api.feedPicture(OPS, at);
  // (under Node the mock draws no PNG, so `data` is null here; the record is what is checked)
  assert.ok(first?.revision, "the picture's record");
  assert.deepEqual(await api.feedPicture(OPS, at), first, "served from what was kept");
  assert.equal(count.get(OPS + " " + at), 1, "one request");
  const later = new Date(Date.parse(at) + 60_000).toISOString();
  await api.feedPicture(OPS, later);
  assert.equal(count.get(OPS + " " + later), 1, "a later picture_at asks once more");
  assert.deepEqual(events, [], "no feeds or feed event");
});
