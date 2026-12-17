// A feed post drawn by the chat's MessageView (src/lib/feedpost.ts; Feeds B3).
//   node --test tools/feed-post.test.ts
import test from "node:test";
import assert from "node:assert/strict";
import type { FeedPost } from "../src/api";
import { postMessage, postsById } from "../src/lib/feedpost.ts";

const KEY = "#96f6f426-1c2b-4d5e-9f00-7a1b2c3d4e5f/shop-app";
const HUB = "https://office.example:8443";
const base = (o: Partial<FeedPost> = {}): FeedPost => ({
  id: "p9", key: KEY, seq: "9", from: "team.123abc", author_ref: "u2", outgoing: false, at: "2026-12-17T11:10:00Z",
  body: "Ready", reply_to: "p8", files: [], reactions: [], removed: false, unread: false, was_unread: false, ...o,
}) as FeedPost;

test("a post on the hub is a received message in the feed's chat key, on the feed's hub", () => {
  const m = postMessage(base(), HUB);
  assert.equal(m.id, "p9");
  assert.equal(m.peer, KEY);
  assert.equal(m.outgoing, false);
  assert.equal(m.state, "received");
  assert.deepEqual(m.hubs, [HUB]);
  assert.equal(m.hub, HUB);
  assert.equal(m.body, "Ready");
  assert.equal(m.reply_to, "p8");
  assert.equal(m.created_at, "2026-12-17T11:10:00Z");
  assert.equal(m.kind, null);
  assert.equal(m.question ?? null, null);
});

test("your own post is sent once on the hub, and keeps its queued, sending or failed state with the reason before", () => {
  assert.equal(postMessage(base({ outgoing: true }), HUB).state, "sent");
  const f = postMessage(base({ outgoing: true, state: "failed", error: "The hub refused it" }), HUB);
  assert.equal(f.state, "failed");
  assert.equal(f.error, "The hub refused it");
  assert.equal(postMessage(base({ outgoing: true, state: "queued" }), HUB).hubs, undefined, "not on any hub yet");
});

test("reactions become one entry per visible actor, in the hub's order, and pending ones pass through", () => {
  const m = postMessage(base({
    reactions: [
      { emoji: "👍", count: 2, actors: ["team.123abc", "dev.11abcd"], mine: false },
      { emoji: "🎉", count: 1, actors: ["me.333ccc"], mine: true },
    ],
    pending_reactions: [{ emoji: "👀", op: "add" }],
  }), HUB);
  assert.deepEqual(m.reactions?.map((r) => [r.emoji, r.by]), [["👍", "team.123abc"], ["👍", "dev.11abcd"], ["🎉", "me.333ccc"]]);
  const ats = m.reactions!.map((r) => r.at);
  assert.deepEqual([...ats].sort(), ats, "their times keep the hub's order when sorted");
  assert.deepEqual(m.pending_reactions, [{ emoji: "👀", op: "add" }]);
});

test("files become the chat's attachments with this device's id and the hub's", () => {
  const m = postMessage(base({ files: [{ id: "f1", local_id: "L1", name: "a.png", bytes: 10, mime: "image/png", source: null, local_path: null, state: "remote", error: null }] }), HUB);
  assert.deepEqual(m.attachments.map((a) => [a.local_id, a.hub_id, a.name, a.bytes, a.state]), [["L1", "f1", "a.png", 10, "remote"]]);
});

test("a removed post carries no text, files or reactions", () => {
  const m = postMessage(base({ removed: true, body: "", files: [{ id: "f1", local_id: "L1", name: "a", bytes: 1, mime: null, source: null, local_path: null, state: "remote", error: null }], reactions: [{ emoji: "👍", count: 1, actors: ["x.1"], mine: false }] }), HUB);
  assert.equal(m.body, "");
  assert.deepEqual(m.attachments, []);
  assert.deepEqual(m.reactions, []);
});

test("an unread post is unseen", () => {
  assert.equal(postMessage(base({ unread: true }), HUB).seen, false);
  assert.equal(postMessage(base(), HUB).seen, true);
});

test("postsById keeps the message of a post that didn't change, also as a new object (a re-read of the window)", () => {
  const a = postsById([base()], HUB);
  const b = postsById([base()], HUB, a);
  assert.equal(b.get("p9"), a.get("p9"));
  assert.notEqual(postsById([base({ body: "changed" })], HUB, a).get("p9"), a.get("p9"));
  assert.notEqual(postsById([base()], "https://other.example", a).get("p9"), a.get("p9"), "another hub is another message");
  assert.equal(postsById([base()], HUB).get("p9")?.body, "Ready", "without prev every message is new");
});
