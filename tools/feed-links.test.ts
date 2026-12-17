// Opening a feed from a link or a tapped notification (Feeds B3; K19, K33): `hubchat://feed?hub=<hub_id>&feed=<slug>`
// names the feed by its hub's full id, and every open goes through api.openFeed (model rev 5); what a feed that can't
// open says.
import test from "node:test";
import assert from "node:assert/strict";
import { feedLinkTarget, feedOpenFailText, FEED_LINK_TEXT } from "../src/lib/feednotify.ts";

test("feedLinkTarget reads a feed link's hub id and slug", () => {
  assert.deepEqual(feedLinkTarget("hubchat://feed?hub=h-1&feed=shop-app"), { hubId: "h-1", slug: "shop-app" });
  assert.deepEqual(feedLinkTarget("  hubchat://feed?feed=build&hub=a%2Fb  "), "bad", "a hub id with a slash names no feed");
  assert.deepEqual(feedLinkTarget("hubchat://feed/?hub=h&feed=x"), { hubId: "h", slug: "x" });
  assert.deepEqual(feedLinkTarget("HUBCHAT://feed?hub=h&feed=x"), { hubId: "h", slug: "x" });
});

test("feedLinkTarget names nothing for another link, and a bad feed link opens nothing", () => {
  assert.equal(feedLinkTarget("hubchat://chat?to=pat.99e835"), null);
  assert.equal(feedLinkTarget("https://example.com/feed?hub=h&feed=x"), null);
  assert.equal(feedLinkTarget("hubchat://feeds?hub=h&feed=x"), null);
  assert.deepEqual(feedLinkTarget("hubchat://feed?hub=h"), "bad");
  assert.deepEqual(feedLinkTarget("hubchat://feed?hub=h&feed=Not A Slug"), "bad");
  assert.deepEqual(feedLinkTarget("hubchat://feed?feed=x"), "bad");
});

test("a feed that can't open says why", () => {
  assert.equal(feedOpenFailText({ result: "missing" }), FEED_LINK_TEXT.missing);
  assert.equal(feedOpenFailText({ result: "gone" }), FEED_LINK_TEXT.gone);
  assert.equal(feedOpenFailText({ result: "unavailable", reason: "This hub has no feeds." }), "This hub has no feeds.");
  assert.equal(FEED_LINK_TEXT.missing, "That feed isn't on your hubs.");
  assert.equal(FEED_LINK_TEXT.gone, "That feed was removed by its hub's operator.");
  assert.equal(FEED_LINK_TEXT.bad, "That feed link doesn't name a feed.");
});
