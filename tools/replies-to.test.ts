// Which messages reply to a message, for its Info tab's Replies (src/lib/replies.ts repliesTo; user 2026-12-11:
// "in the info tab of hubchat for a message, if a message is replied to, show links to all the messages replying to it").
//   node --test tools/replies-to.test.ts
import test from "node:test";
import assert from "node:assert/strict";
import { repliesTo } from "../src/lib/replies.ts";

type M = { id: string; reply_to: string | null; replies?: string[] };
const m = (id: string, reply_to: string | null = null, replies?: string[]): M => ({ id, reply_to, replies });

test("a plain reply and a multi-reply that names it among others are both listed, in chat order", () => {
  const msgs = [m("a"), m("b"), m("r1", "a"), m("x", "b"), m("r2", "b", ["b", "a"]), m("r3", "a")];
  assert.deepEqual(repliesTo("a", msgs).map((x) => x.id), ["r1", "r2", "r3"]);
  assert.deepEqual(repliesTo("b", msgs).map((x) => x.id), ["x", "r2"]);
});

test("a multi-reply counts by its list: a stale reply_to alone does not make it a reply to others", () => {
  // replies (two or more) is the whole list; reply_to is only its first
  assert.deepEqual(repliesTo("a", [m("a"), m("r", "a", ["a", "c"])]).map((x) => x.id), ["r"]);
  assert.deepEqual(repliesTo("c", [m("c"), m("r", "a", ["a", "c"])]).map((x) => x.id), ["r"]);
});

test("no replies: empty; the message itself is never its own reply", () => {
  assert.deepEqual(repliesTo("a", [m("a"), m("b")]), []);
  assert.deepEqual(repliesTo("a", [m("a", "a")]), []);
});
