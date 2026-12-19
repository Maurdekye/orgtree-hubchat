// A conversation header's steps when its row is short (src/lib/headfit.ts; the user 2026-12-19 m10a85214f92f "Fix
// both the same way", the lead's option 1): name and status truncate to NAME_MIN, then the avatar hides, then the
// labelled button shows only its icon; icon buttons never give way.
//   node --test tools/head-fit.test.ts
import test from "node:test";
import assert from "node:assert/strict";
import { headFit, NAME_MIN } from "../src/lib/headfit.ts";

// the feed header: padding 32, gap 12, avatar 40, Subscribed 119 wide (its icon alone 41), four icon buttons of 32
const feed = { pad: 32, gap: 12, avatar: 40, buttons: [32, 32, 32, 32], label: 119 };
const full = 32 + 40 + 12 + NAME_MIN + 119 + 4 * 32 + 5 * 12;

test("head fit: all shows while the row holds the name's minimum, the avatar and the label", () => {
  assert.equal(headFit({ ...feed, room: full }), 0);
  assert.equal(headFit({ ...feed, room: full + 300 }), 0);
});

test("head fit: then the avatar hides, then the labelled button shows only its icon", () => {
  assert.equal(headFit({ ...feed, room: full - 1 }), 1);
  assert.equal(headFit({ ...feed, room: full - 52 }), 1, "without the avatar and its gap");
  assert.equal(headFit({ ...feed, room: full - 53 }), 2);
  assert.equal(headFit({ ...feed, room: 100 }), 2, "below every step it stays at the last one");
});

test("head fit: a header without a labelled button stops after the avatar", () => {
  const chat = { pad: 32, gap: 12, avatar: 40, buttons: [32, 32, 32, 32], label: 0 };
  const chatFull = 32 + 40 + 12 + NAME_MIN + 4 * 32 + 4 * 12;
  assert.equal(headFit({ ...chat, room: chatFull }), 0);
  assert.equal(headFit({ ...chat, room: chatFull - 1 }), 1);
  assert.equal(headFit({ ...chat, room: 60 }), 1);
});
