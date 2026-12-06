// Reaction UI helper tests (Hubchat 1.7.0, Mail hub 2.9.0 `reactions`).
//   node --test tools/reactions.test.ts
import test from "node:test";
import assert from "node:assert/strict";
import type { Contact, HubStatus, Message } from "../src/api";

const load = () => import("../src/lib/reactions.ts");

test("QUICK_EMOJIS holds the approved 7-emoji quick strip in exact order", async () => {
  const { QUICK_EMOJIS } = await load();
  assert.deepEqual(QUICK_EMOJIS, ["👍", "❤️", "😂", "😮", "😢", "👀", "✅"]);
});

test("aggregateReactions groups by emoji, flags mine, and sorts by earliest timestamp then emoji", async () => {
  const { aggregateReactions } = await load();
  const pills = aggregateReactions(
    [
      { by: "bob.222222", emoji: "🔥", at: "2026-12-06T15:02:00.000Z" },
      { by: "alice.111111", emoji: "👍", at: "2026-12-06T15:01:00.000Z" },
      { by: "bob.222222", emoji: "👍", at: "2026-12-06T15:03:00.000Z" },
      { by: "cara.333333", emoji: "✅", at: "2026-12-06T15:01:00.000Z" },
    ],
    "alice.111111",
  );
  assert.equal(pills.length, 3);
  // Tie at 15:01:00Z breaks by emoji string ("✅" < "👍")
  assert.deepEqual(pills.map((p) => p.emoji), ["✅", "👍", "🔥"]);
  assert.equal(pills[0].count, 1);
  assert.equal(pills[0].mine, false);
  assert.equal(pills[1].count, 2);
  assert.equal(pills[1].mine, true);
  assert.deepEqual(pills[1].actors.map((a) => a.by), ["alice.111111", "bob.222222"]);
  assert.equal(pills[2].count, 1);
  assert.equal(pills[2].mine, false);
});

test("reactionTooltip formats You + contact display names cleanly", async () => {
  const { aggregateReactions, reactionTooltip } = await load();
  const pills = aggregateReactions(
    [
      { by: "alice.111111", emoji: "👍", at: "2026-12-06T15:01:00.000Z" },
      { by: "bob.222222", emoji: "👍", at: "2026-12-06T15:02:00.000Z" },
    ],
    "alice.111111",
  );
  const byAddr = new Map<string, Contact>([
    ["bob.222222", { address: "bob.222222", kind: "person", org_name: "Bob Stone", username: "bob", blurb: "", online: true, last_seen: null, hubs: [] }],
  ]);
  const tip = reactionTooltip(pills[0], byAddr, "alice.111111");
  assert.ok(tip.includes("You"), tip);
  assert.ok(tip.includes("Bob Stone"), tip);
});

test("canReactOn blocks unsent, failed, local, blocked, locked-closed, leftover, and non-reactions hubs", async () => {
  const { canReactOn } = await load();
  const hub29: HubStatus = { url: "http://h:7370", name: "office", state: "connected", error: null, retry_at_ms: null, max_attachment_bytes: 1e6, features: ["v2", "reactions"] };
  const hub28: HubStatus = { ...hub29, features: ["v2", "threads"] };
  const baseMsg = (over: Partial<Message> = {}): Message => ({
    id: "m-1", peer: "bob.222222", outgoing: false, hub: hub29.url, body: "hi", kind: null, reply_to: null,
    sent_at: null, received_at: "2026-12-06T15:00:00.000Z", created_at: "2026-12-06T15:00:00.000Z",
    state: "received", fetched_at: null, delivered_at: null, read_at: null, error: null, seen: true, attachments: [],
    ...over,
  });

  assert.equal(canReactOn(baseMsg(), { hubs: [hub29], local: false, blocked: false, lockedClosed: false, leftover: false, threadGone: false }).ok, true);
  assert.equal(canReactOn(baseMsg({ outgoing: true, state: "sent" }), { hubs: [hub29], local: false, blocked: false, lockedClosed: false, leftover: false, threadGone: false }).ok, true);
  assert.equal(canReactOn(baseMsg({ outgoing: true, state: "queued" }), { hubs: [hub29], local: false, blocked: false, lockedClosed: false, leftover: false, threadGone: false }).ok, false);
  assert.equal(canReactOn(baseMsg({ outgoing: true, state: "failed" }), { hubs: [hub29], local: false, blocked: false, lockedClosed: false, leftover: false, threadGone: false }).ok, false);
  assert.equal(canReactOn(baseMsg(), { hubs: [hub29], local: true, blocked: false, lockedClosed: false, leftover: false, threadGone: false }).ok, false);
  assert.equal(canReactOn(baseMsg(), { hubs: [hub29], local: false, blocked: true, lockedClosed: false, leftover: false, threadGone: false }).ok, false);
  assert.equal(canReactOn(baseMsg(), { hubs: [hub29], local: false, blocked: false, lockedClosed: true, leftover: false, threadGone: false }).ok, false);
  assert.equal(canReactOn(baseMsg(), { hubs: [hub29], local: false, blocked: false, lockedClosed: false, leftover: true, threadGone: false }).ok, false);
  assert.equal(canReactOn(baseMsg(), { hubs: [hub29], local: false, blocked: false, lockedClosed: false, leftover: false, threadGone: true }).ok, false);
  const oldHub = canReactOn(baseMsg(), { hubs: [hub28], local: false, blocked: false, lockedClosed: false, leftover: false, threadGone: false });
  assert.equal(oldHub.ok, false);
  assert.ok(oldHub.reason && /update/i.test(oldHub.reason), String(oldHub.reason));
});

test("reactionAttributionRows sorts earliest first and resolves actor labels", async () => {
  const { reactionAttributionRows } = await load();
  const byAddr = new Map<string, Contact>([
    ["bob.222222", { address: "bob.222222", kind: "person", org_name: "Bob Stone", username: "bob", blurb: "", online: true, last_seen: null, hubs: [] }],
  ]);
  const rows = reactionAttributionRows(
    [
      { by: "bob.222222", emoji: "🔥", at: "2026-12-06T15:02:00.000Z" },
      { by: "alice.111111", emoji: "👍", at: "2026-12-06T15:01:00.000Z" },
    ],
    byAddr,
    "alice.111111",
  );
  assert.deepEqual(rows.map((r) => [r.emoji, r.name, r.isMe]), [
    ["👍", "You", true],
    ["🔥", "Bob Stone", false],
  ]);
});

test("clampPickerRect stays below 32px titlebar and inside viewport edges", async () => {
  const { clampPickerRect, nextReactionOp } = await load();
  // Near top of window (under 32 px titlebar): must flip below anchor and stay >= 40
  const nearTop = clampPickerRect({ left: 100, right: 130, top: 44, bottom: 72 }, { width: 240, height: 40 }, { width: 1000, height: 700 });
  assert.ok(nearTop.y >= 40, `expected y >= 40, got ${nearTop.y}`);
  assert.ok(nearTop.y >= 72, `expected flip below anchor, got ${nearTop.y}`);
  // Near right edge: clamps within viewport
  const nearRight = clampPickerRect({ left: 960, right: 990, top: 300, bottom: 328 }, { width: 240, height: 40 }, { width: 1000, height: 700 });
  assert.ok(nearRight.x + 240 <= 1000 - 8, `overflowed right edge: x=${nearRight.x}`);
  // Near left edge: clamps >= 8
  const nearLeft = clampPickerRect({ left: 4, right: 34, top: 300, bottom: 328 }, { width: 240, height: 40 }, { width: 1000, height: 700 });
  assert.ok(nearLeft.x >= 8, `overflowed left edge: x=${nearLeft.x}`);

  const msg: Message = {
    id: "m-1", peer: "bob.222222", outgoing: false, hub: null, body: "hi", kind: null, reply_to: null,
    sent_at: null, received_at: null, created_at: "2026-12-06T15:00:00.000Z", state: "received",
    fetched_at: null, delivered_at: null, read_at: null, error: null, seen: true, attachments: [],
    reactions: [{ by: "alice.111111", emoji: "👍", at: "2026-12-06T15:00:00.000Z" }],
  };
  assert.equal(nextReactionOp(msg, "👍", "alice.111111"), "remove");
  assert.equal(nextReactionOp(msg, "❤️", "alice.111111"), "add");
  assert.equal(nextReactionOp(msg, "👍", "bob.222222"), "add");
});
