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

// K53: the tray, the Jump List and Android's shortcuts belong to one identity and their feed links name it, as their
// chat links do. Another identity's link opens nothing, exactly as chatlink.ts treats such a chat link (no usable
// target: the layouts say the link's "doesn't name" line); a link without `owner` opens as before (K19).
test("a feed link of another identity opens nothing; the current one's and one without an owner open (K53)", () => {
  const link = "hubchat://feed?hub=h-1&feed=shop-app&owner=me.123456";
  assert.deepEqual(feedLinkTarget(link, "other.123456"), "bad", "another identity's link names no feed here");
  assert.deepEqual(feedLinkTarget(link, "me.123456"), { hubId: "h-1", slug: "shop-app" });
  assert.deepEqual(feedLinkTarget("hubchat://feed?hub=h-1&feed=shop-app", "other.123456"), { hubId: "h-1", slug: "shop-app" });
  assert.deepEqual(feedLinkTarget(link), { hubId: "h-1", slug: "shop-app" }, "no current identity given: no check, as chatlink.ts");
});

test("a feed that can't open says why", () => {
  assert.equal(feedOpenFailText({ result: "missing" }), FEED_LINK_TEXT.missing);
  assert.equal(feedOpenFailText({ result: "gone" }), FEED_LINK_TEXT.gone);
  assert.equal(feedOpenFailText({ result: "unavailable", reason: "This hub has no feeds." }), "This hub has no feeds.");
  assert.equal(FEED_LINK_TEXT.missing, "That feed link names a feed that doesn't exist.");
  assert.equal(FEED_LINK_TEXT.gone, "That feed was removed.");
  assert.equal(FEED_LINK_TEXT.bad, "That feed link doesn't name a feed.");
});
