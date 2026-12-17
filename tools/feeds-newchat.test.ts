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
const hit = (slug: string, o: Partial<FeedHit> = {}): FeedHit => ({ key: "#studio/" + slug, hub: STUDIO.url, hub_id: STUDIO.hub_id!, slug, name: null, picture: null, listed: false, state: "inspecting", mention: "@feed:x/" + slug, ...o } as FeedHit);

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

// ---------------------------------------------------------------- several hubs (K34)
const TWIN = hub("wss://studio-lan.invalid", "Studio LAN", { hub_id: STUDIO.hub_id });

test("K34: a hub saved under two URLs is one hub: listed once, under its first enabled, connected URL", () => {
  assert.deepEqual(feedHubs([TWIN, LAB, STUDIO]).map((h) => h.url), [TWIN.url, LAB.url]);
  assert.deepEqual(feedHubs([hub("wss://a.invalid", "A", { hub_id: STUDIO.hub_id, state: "disabled" }), STUDIO]).map((h) => h.url), [STUDIO.url], "a disabled URL doesn't take the hub's place");
  const one = feedCreateView("Shop app", [STUDIO, TWIN], null);
  assert.equal(one.pick, false, "one hub under two URLs: a plain label, not a dropdown");
  assert.deepEqual(one.hubs.map((h) => h.url), [STUDIO.url]);
  // hubs that haven't said their id yet are told apart by their URL
  assert.equal(feedHubs([hub("wss://x.invalid", "X", { hub_id: null }), hub("wss://y.invalid", "Y", { hub_id: null })]).length, 2);
});

test("K34: Create #slug... is offered while one of the hubs with feeds has no feed with that slug", () => {
  const onStudio = hit("build", { hub: STUDIO.url, hub_id: STUDIO.hub_id! });
  const onLab = hit("build", { hub: LAB.url, hub_id: LAB.hub_id!, key: "#lab/build" });
  // on Studio only: Lab can still take it
  assert.equal(newChatFeeds("build", [onStudio], [STUDIO, LAB]).create?.slug, "build");
  // on every hub: no entry, the feeds are listed
  assert.equal(newChatFeeds("build", [onStudio, onLab], [STUDIO, LAB]).create, null);
  // one hub under two URLs that has it: no entry
  assert.equal(newChatFeeds("build", [onStudio], [STUDIO, TWIN]).create, null);
  // the hit's hub id written with hyphens and capitals is the same hub
  const dashed = hub("wss://d.invalid", "D", { hub_id: "96f6f426-1c2b-4a5d-9e8f-0123456789ab" });
  assert.equal(newChatFeeds("build", [hit("build", { hub: "wss://other-url.invalid", hub_id: "96F6F4261C2B4A5D9E8F0123456789AB" })], [dashed]).create, null);
});

test("K34: the create step's Hub is set to the first enabled hub that lacks the slug; one that has it stays in the list", () => {
  const onLab = hit("build", { hub: LAB.url, hub_id: LAB.hub_id! });
  const v = feedCreateView("build", [LAB, STUDIO], null, [onLab]);
  assert.equal(v.hub?.name, "Studio", "Lab has #build: Studio is chosen first");
  assert.deepEqual(v.hubs.map((h) => h.name), ["Lab", "Studio"], "Lab stays in the dropdown");
  assert.equal(feedCreateView("build", [LAB, STUDIO], LAB.url, [onLab]).hub?.name, "Lab", "choosing it is allowed (Create then offers to open it)");
  assert.equal(feedCreateView("build", [LAB, STUDIO], null, []).hub?.name, "Lab", "no feed of that name anywhere: the first");
  assert.equal(feedCreateView("other", [LAB, STUDIO], null, [onLab]).hub?.name, "Lab", "a feed of another slug changes nothing");
});

test("K34: the Name takes at most 48 characters; a longer text from the search box can't be confirmed, and says why", async () => {
  const long = "x".repeat(49);
  const v = feedCreateView(long, [STUDIO], null);
  assert.equal(v.can, false);
  assert.equal(v.hint, "A feed's name is one line of up to 48 characters.", "the core's words (B4's set-name)");
  assert.equal(feedCreateView("x".repeat(48), [STUDIO], null).can, true);
  assert.equal(feedCreateView("é".repeat(48), [STUDIO], null).can, true, "characters, not bytes");
  assert.equal(feedCreateView("a" + "😀".repeat(47), [STUDIO], null).can, true, "characters, not UTF-16 units");
  assert.equal(feedCreateView("a" + "😀".repeat(48), [STUDIO], null).can, false);
  const { FEED_NAME_MAX } = await import("../src/lib/feedList.ts") as { FEED_NAME_MAX?: number };
  assert.equal(FEED_NAME_MAX, 48, "the input's maxLength comes from it");
});

test("the words when no connected hub has feeds", () => {
  assert.equal(FEED_CREATE_NO_HUB, "None of your connected hubs has feeds yet (they need Mail hub 2.11.0 or later).");
});
