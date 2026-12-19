// The last open chat, thread or feed comes back after a restart (src/lib/lastchat.ts; user 2026-10-09 19:00Z, K62).
//   node --test tools/last-chat.test.ts
import test from "node:test";
import assert from "node:assert/strict";
import { lastChatVerdict, type LastChatAt, type LastChatLists } from "../src/lib/lastchat.ts";

const FEED = "#96f6f426-1c2b-4d5e-9f00-7a1b2c3d4e5f/shop-app";
const PENDING = "#96f6f426-1c2b-4d5e-9f00-7a1b2c3d4e5f/feed-test";
const CHAT = "maya.1a2b3c";
const THREAD = "maya.1a2b3c/launch";
const at = (kept: string | null, o: Partial<LastChatAt> = {}): LastChatAt => ({ kept, took: false, current: null, busy: false, ...o });
const lists = (o: Partial<LastChatLists> = {}): LastChatLists => ({
  chats: [{ peer: CHAT }], threads: [{ key: THREAD, open: true }], feeds: [{ key: FEED }], feedsReady: true, ...o,
});

test("a chat and an open thread come back as before", () => {
  assert.equal(lastChatVerdict(at(CHAT), lists()), "open");
  assert.equal(lastChatVerdict(at(THREAD), lists()), "open");
  assert.equal(lastChatVerdict(at(THREAD), lists({ threads: [{ key: THREAD, open: false }] })), "skip", "a closed thread doesn't");
  assert.equal(lastChatVerdict(at(CHAT), lists({ chats: [] })), "skip", "a chat no longer in the list doesn't");
  assert.equal(lastChatVerdict(at(null), lists()), "skip", "nothing kept");
});

test("a chat's restore never waits for the feeds", () => {
  assert.equal(lastChatVerdict(at(CHAT), lists({ feeds: [], feedsReady: false })), "open");
  assert.equal(lastChatVerdict(at(CHAT), lists({ chats: [], feeds: [], feedsReady: false })), "skip");
});

test("K62: a feed the list holds comes back", () => {
  assert.equal(lastChatVerdict(at(FEED), lists()), "open");
});

test("K62: a feed key waits for the feeds to load, then is decided", () => {
  assert.equal(lastChatVerdict(at(FEED), lists({ feeds: [], feedsReady: false })), "wait");
  assert.equal(lastChatVerdict(at(FEED), lists({ feeds: [{ key: FEED }], feedsReady: true })), "open");
});

test("K62: a feed the list doesn't hold doesn't come back (left, or not created yet with no post waiting)", () => {
  assert.equal(lastChatVerdict(at(FEED), lists({ feeds: [] })), "skip");
  assert.equal(lastChatVerdict(at(PENDING), lists()), "skip", "not created yet, no post: not in the list (K20)");
  assert.equal(lastChatVerdict(at(PENDING), lists({ feeds: [{ key: FEED }, { key: PENDING }] })), "open", "a post waits in it: the list holds it (K60)");
});

test("K62: every condition the restore already has holds for a feed too, also while it would wait", () => {
  for (const feedsReady of [true, false]) {
    const l = lists({ feedsReady });
    assert.equal(lastChatVerdict(at(FEED, { took: true }), l), "skip", "a start take found something: it wins");
    assert.equal(lastChatVerdict(at(FEED, { current: CHAT }), l), "skip", "something else is open");
    assert.equal(lastChatVerdict(at(FEED, { busy: true }), l), "skip", "something else is in front");
  }
});
