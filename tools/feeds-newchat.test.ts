// New chat finds and creates feeds (Hubchat 1.9.0, Mail hub feeds; design rev 14 section 5.2, mockup section 6): what
// src/lib/feedList.ts makes of what was typed, the hubs and the feeds the hubs found.
//   node --test tools/feeds-newchat.test.ts
import test from "node:test";
import assert from "node:assert/strict";
import { FEED_CREATE_NO_HUB, feedCreateView, feedHubs, newChatFeeds } from "../src/lib/feedList.ts";
import type { FeedHit, HubStatus } from "../src/api";

const hub = (url: string, name: string, o: Partial<HubStatus> = {}): HubStatus => ({ url, name, state: "connected", error: null, retry_at_ms: null, max_attachment_bytes: 1, features: ["v2", "feeds"], hub_id: url + "-id", ...o } as HubStatus);
const STUDIO = hub("wss://studio.invalid", "Studio"), LAB = hub("wss://lab.invalid", "Lab"), OLD = hub("wss://old.invalid", "Old", { features: ["v2"] });
const DOWN = hub("wss://down.invalid", "Down", { state: "connecting" as HubStatus["state"] }), OFF = hub("wss://off.invalid", "Off", { state: "disabled" });
const hit = (slug: string, o: Partial<FeedHit> = {}): FeedHit => ({ key: "#studio/" + slug, hub: STUDIO.url, hub_id: "studio", slug, name: null, picture: null, listed: false, state: "inspecting", mention: "@feed:x/" + slug, ...o } as FeedHit);

test("the hubs a feed can be created on: connected, enabled, with feeds; in the hubs' own order", () => {
  assert.deepEqual(feedHubs([OLD, DOWN, LAB, OFF, STUDIO]).map((h) => h.name), ["Lab", "Studio"]);
  assert.deepEqual(feedHubs([OLD]), []);
});

test("New chat: the feeds found under their own heading; one Create #slug... entry for a slug none of them has", () => {
  const typed = newChatFeeds("Shop app", [hit("shop"), hit("shopping-list", { name: "Shopping" })], [STUDIO]);
  assert.equal(typed.slug, "shop-app");
  assert.deepEqual(typed.hits.map((h) => h.slug), ["shop", "shopping-list"]);
  assert.deepEqual(typed.create, { label: "Create #shop-app…", slug: "shop-app", name: "Shop app", off: null });
  // the slug exists: no Create entry, the feed is in the list
  assert.equal(newChatFeeds("shop-app", [hit("shop-app")], [STUDIO]).create, null);
  assert.equal(newChatFeeds("#Shop-App", [hit("shop-app")], [STUDIO]).create, null, "a leading # and capitals are the same slug");
  // nothing a slug can be made of: no entry
  assert.equal(newChatFeeds("!!!", [], [STUDIO]).create, null);
  assert.equal(newChatFeeds("  ", [], [STUDIO]).create, null);
  // no hub with feeds: the entry is off, with the reason
  assert.deepEqual(newChatFeeds("Shop app", [], [OLD]).create?.off, FEED_CREATE_NO_HUB);
  // the name a # was typed in front of is only its slug
  assert.equal(newChatFeeds("#release-notes", [], [STUDIO]).create?.name, "release-notes");
});

test("the create step: the name, the slug under it, the hub (a dropdown, or a label for one), the warning line", () => {
  const two = feedCreateView("Shop app", [LAB, STUDIO], null);
  assert.equal(two.slug, "shop-app");
  assert.equal(two.hint, "Its id will be #shop-app. The id never changes; the name can.");
  assert.equal(two.pick, true, "several hubs: a dropdown");
  assert.equal(two.hub?.name, "Lab", "set to the first enabled hub with feeds");
  assert.equal(two.warning, "Everyone on Lab can read and post, including future members.");
  assert.equal(two.can, true);
  const chosen = feedCreateView("Shop app", [LAB, STUDIO], STUDIO.url);
  assert.equal(chosen.hub?.name, "Studio");
  assert.equal(chosen.warning, "Everyone on Studio can read and post, including future members.");
  const one = feedCreateView("Shop app", [STUDIO], null);
  assert.equal(one.pick, false, "one hub: a plain label");
  assert.equal(one.hub?.name, "Studio");
  // a chosen hub that went away falls back to the first
  assert.equal(feedCreateView("Shop app", [STUDIO], LAB.url).hub?.name, "Studio");
  // nothing usable typed: Create is off, with the thread draft's words
  const bad = feedCreateView("!!!", [STUDIO], null);
  assert.deepEqual([bad.slug, bad.can, bad.hint], ["", false, "Nothing of this name can be kept. Use letters a–z or numbers."]);
  const empty = feedCreateView("", [STUDIO], null);
  assert.equal(empty.can, false);
  // no hub: off, with the reason
  const none = feedCreateView("Shop app", [], null);
  assert.deepEqual([none.can, none.hub, none.warning], [false, null, FEED_CREATE_NO_HUB]);
  // the display name it gets: what was typed, unless that is the slug itself
  assert.equal(two.name, "Shop app");
  assert.equal(feedCreateView("shop-app", [STUDIO], null).name, null);
  assert.equal(feedCreateView("  Shop app  ", [STUDIO], null).name, "Shop app");
});
