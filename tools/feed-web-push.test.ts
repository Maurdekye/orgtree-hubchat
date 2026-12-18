// Hubchat Web and a feed's notification (Feeds B3; clarifications P3, K26, K33): a tapped push's address names the
// feed (`#/feed/<hub_id>/<slug>`), and the page closes a feed's browser notifications once it has nothing unread.
import test from "node:test";
import assert from "node:assert/strict";
import { navigateFeed, feedTagsToClose, alertingUnread } from "../src/lib/feednotify.ts";

const APP = "https://chat.example/app/";

test("navigateFeed reads the feed key out of a push's navigate address", () => {
  assert.equal(navigateFeed(APP + "#/feed/h-1/shop-app"), "#h-1/shop-app");
  assert.equal(navigateFeed(APP + "#/feed/h%2D1/shop-app"), "#h-1/shop-app", "an encoded hub id is read decoded");
});

test("navigateFeed names nothing for another address", () => {
  assert.equal(navigateFeed(APP), null, "the bare app address (several feeds, or preview off)");
  assert.equal(navigateFeed(APP + "#/chat/alex.3f9c2a"), null);
  assert.equal(navigateFeed(APP + "#/feed/h-1"), null, "no slug");
  assert.equal(navigateFeed(APP + "#/feed/h-1/Bad Slug"), null, "not a slug");
  assert.equal(navigateFeed(APP + "#/feed/h-1/shop-app/more"), null);
  assert.equal(navigateFeed(APP + "#/feed/%E0%A4%A/x"), null, "a broken escape opens nothing");
});

const feed = (hub: string, slug: string, unread: number, state: "subscribed" | "inspecting" = "subscribed", unread_references = 0, references_only = false) =>
  ({ key: "#" + hub + "/" + slug, slug, unread, state, references_only, unread_references });

test("a feed whose unread posts were read closes its hf-<slug> notification", () => {
  const first = feedTagsToClose(new Map(), [feed("h", "shop-app", 3)], 1);
  assert.deepEqual(first.tags, [], "nothing read yet");
  const read = feedTagsToClose(first.next, [feed("h", "shop-app", 0)], 1);
  assert.deepEqual(read.tags, ["hf-shop-app", "hf-many"], "its only subscribed feed read: hf-many too; a chat is unread, so hc-new stays");
  const again = feedTagsToClose(read.next, [feed("h", "shop-app", 0)], 1);
  assert.deepEqual(again.tags, [], "only when it drops to 0, not on every later change");
});

test("a feed that never had unread posts closes nothing (a push can show before the page hears its post)", () => {
  assert.deepEqual(feedTagsToClose(new Map(), [feed("h", "shop-app", 0)], 0).tags, []);
});

test("the same slug on two hubs shares the tag: it closes only when both are read", () => {
  let r = feedTagsToClose(new Map(), [feed("a", "build", 2), feed("b", "build", 1)], 0);
  r = feedTagsToClose(r.next, [feed("a", "build", 0), feed("b", "build", 1)], 0);
  assert.deepEqual(r.tags, []);
  r = feedTagsToClose(r.next, [feed("a", "build", 0), feed("b", "build", 0)], 0);
  assert.deepEqual(r.tags.sort(), ["hc-new", "hf-build", "hf-many"]);
});

test("hf-many closes when no subscribed feed has unread posts; hc-new only when no chat has any either", () => {
  let r = feedTagsToClose(new Map(), [feed("h", "a", 1), feed("h", "b", 1)], 2);
  r = feedTagsToClose(r.next, [feed("h", "a", 0), feed("h", "b", 0)], 2);
  assert.deepEqual(r.tags.sort(), ["hf-a", "hf-b", "hf-many"], "chats still unread: hc-new stays");
});

test("an inspected feed's unread posts don't keep hf-many open (only subscribed feeds notify)", () => {
  let r = feedTagsToClose(new Map(), [feed("h", "a", 1), feed("h", "x", 5, "inspecting")], 0);
  r = feedTagsToClose(r.next, [feed("h", "a", 0), feed("h", "x", 5, "inspecting")], 0);
  assert.deepEqual(r.tags.sort(), ["hc-new", "hf-a", "hf-many"]);
});

test("a feed that left the list with unread posts closes its tag too", () => {
  let r = feedTagsToClose(new Map(), [feed("h", "a", 4)], 0);
  r = feedTagsToClose(r.next, [], 0);
  assert.deepEqual(r.tags.sort(), ["hc-new", "hf-a", "hf-many"]);
});

// ---- 5b: "only mentions and replies notify me" (K56; data model rev 7)

test("what would alert: every unread post, or the unread references under the choice", () => {
  assert.equal(alertingUnread(feed("h", "a", 3, "subscribed", 1)), 3);
  assert.equal(alertingUnread(feed("h", "a", 3, "subscribed", 1, true)), 1);
  assert.equal(alertingUnread(feed("h", "a", 3, "subscribed", 0, true)), 0);
});

test("under the choice a feed's notification closes once its unread references are read, its other posts still unread", () => {
  let r = feedTagsToClose(new Map(), [feed("h", "build", 4, "subscribed", 1, true)], 0);
  assert.deepEqual(r.tags, []);
  r = feedTagsToClose(r.next, [feed("h", "build", 3, "subscribed", 0, true)], 0);
  assert.deepEqual(r.tags.sort(), ["hc-new", "hf-build", "hf-many"], "the mention was read; the three plain posts alert nothing");
});
