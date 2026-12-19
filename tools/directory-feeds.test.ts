// The Directory's Feeds filter (the user's request 2026-12-19 14:15:55Z; the lead's round 2, mae773b875807): what the
// rows are, how typing narrows them, the hub filter by hub id, the header's words and which hubs didn't answer.
// Pure checks, no DOM:
//   node --test tools/directory-feeds.test.ts
import { test } from "node:test";
import assert from "node:assert/strict";
import { dirFeedRows, feedsCountLine, mergeFeedHits, unansweredFeedHubs } from "../src/lib/directoryFeeds.ts";

const HA = "96f6f426-1c2b-4a5d-9e8f-0123456789ab", HB = "3e7a9b10-55aa-4c1d-8b2e-fedcba987654";
const hit = (hub: string, hubId: string, slug: string, name: string | null) =>
  ({ key: "#" + hubId + "/" + slug, hub, hub_id: hubId, slug, name, picture: null, listed: false, state: "inspecting" as const, mention: "@feed:" + slug });
const browse = [hit("wss://a", HA, "design", "Design"), hit("wss://a", HA, "orgtree-lab", "Orgtree lab"), hit("wss://b", HB, "lab-notes", "Lab notes")];

test("typing narrows what the visit has at once: any part of the name or the slug, any case", () => {
  assert.deepEqual(dirFeedRows(browse, "lab", null).map((h) => h.slug), ["orgtree-lab", "lab-notes"]);
  assert.deepEqual(dirFeedRows(browse, "  #Notes ", null).map((h) => h.slug), ["lab-notes"]);
  assert.deepEqual(dirFeedRows(browse, "ree-l", null).map((h) => h.slug), ["orgtree-lab"], "the slug too");
  assert.deepEqual(dirFeedRows(browse, "", null).map((h) => h.slug), ["design", "orgtree-lab", "lab-notes"]);
});

test("the hub filter is by the hub's id, whichever of its saved addresses found the feed", () => {
  const twin = [...browse, hit("wss://a-lan", HA, "zines", null)];
  assert.deepEqual(dirFeedRows(twin, "", HA).map((h) => h.slug), ["design", "orgtree-lab", "zines"]);
  assert.deepEqual(dirFeedRows(twin, "", HB).map((h) => h.slug), ["lab-notes"]);
});

test("the hub's search hits join what the visit has, by key, once; a newer answer replaces a row in place", () => {
  const more = [hit("wss://a", HA, "design", "Design team"), hit("wss://a", HA, "archive-2019", "Archive 2019")];
  const merged = mergeFeedHits(browse, more);
  assert.deepEqual(merged.map((h) => h.slug), ["design", "orgtree-lab", "lab-notes", "archive-2019"]);
  assert.equal(merged[0]!.name, "Design team");
  assert.equal(mergeFeedHits(merged, more).length, 4);
});

test("the header: the visit's total, one feed or several, one hub or several", () => {
  assert.equal(feedsCountLine(5, 2), "5 feeds on your hubs");
  assert.equal(feedsCountLine(1, 2), "1 feed on your hubs");
  assert.equal(feedsCountLine(1, 1), "1 feed on your hub");
  assert.equal(feedsCountLine(0, 1), "0 feeds on your hub");
});

test("a connected hub with feeds that didn't answer is named with why; a hub without feeds stays silent", () => {
  const hubs = [
    { url: "wss://a", name: "Studio", state: "connected", features: ["v2", "feeds"] },
    { url: "wss://b", name: "Lab", state: "connected", features: ["v2", "feeds"] },
    { url: "wss://old", name: "Old", state: "connected", features: ["v2"] },
  ];
  const unavailable = [{ hub: "wss://b", reason: "Lab didn't answer." }, { hub: "wss://old", reason: "Old has no feeds (it needs Mail hub 2.11.0 or later)." }];
  assert.deepEqual(unansweredFeedHubs(unavailable, hubs), [{ hub: "wss://b", name: "Lab", reason: "Lab didn't answer." }]);
  assert.deepEqual(unansweredFeedHubs([], hubs), []);
});
