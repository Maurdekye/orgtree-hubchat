// Which picture a feed's avatar asks for (K68, lib/feedPictureAsk.ts). Pure checks, no DOM:
//   node --test tools/feed-picture-ask.test.ts
import { test } from "node:test";
import assert from "node:assert/strict";
import { feedPictureAsk } from "../src/lib/feedPictureAsk.ts";

const ME = "scratch.abcdef", KEY = "#96f6f426-1c2b-4a5d-9e8f-0123456789ab/design";
const META = { picture_owner: null, revision: "r1", sha256: "abc", width: 64, height: 64, bytes: 100 };
const AT = "2026-12-19T10:00:00.000Z", LATER = "2026-12-19T11:00:00.000Z";

test("a feed of the list asks by its revision and digest, on screen or not", () => {
  const a = feedPictureAsk(ME, KEY, META);
  assert.deepEqual(a, { cacheKey: JSON.stringify([ME, KEY, "r1", "abc"]), at: null, revision: "r1", hash: "abc", ask: true });
  assert.deepEqual(feedPictureAsk(ME, KEY, META, { at: AT, onScreen: false }), a);
});

test("a feed that isn't in your list asks by picture_at, only on screen", () => {
  const a = feedPictureAsk(ME, KEY, null, { at: AT, onScreen: true });
  assert.deepEqual(a, { cacheKey: JSON.stringify([ME, KEY, "at", AT]), at: AT, revision: null, hash: null, ask: true });
  // off screen: the same key (a picture already held shows), but nothing is asked
  assert.deepEqual(feedPictureAsk(ME, KEY, null, { at: AT, onScreen: false }), { ...a, ask: false });
  // a later picture_at is a new key (asked once more); the same one is the same key (never asked twice)
  assert.notEqual(feedPictureAsk(ME, KEY, null, { at: LATER, onScreen: true })?.cacheKey, a?.cacheKey);
  assert.equal(feedPictureAsk(ME, KEY, null, { at: AT, onScreen: true })?.cacheKey, a?.cacheKey);
});

test("picture_at null, no identity, no key or a clear's metadata ask nothing", () => {
  assert.equal(feedPictureAsk(ME, KEY, null, { at: null, onScreen: true }), null);
  assert.equal(feedPictureAsk(ME, KEY, undefined, undefined), null);
  assert.equal(feedPictureAsk(null, KEY, null, { at: AT, onScreen: true }), null);
  assert.equal(feedPictureAsk(ME, null, null, { at: AT, onScreen: true }), null);
  assert.equal(feedPictureAsk(ME, KEY, { ...META, sha256: null } as never, { at: AT, onScreen: true }), null);
});

test("the cache key is per identity", () => {
  assert.notEqual(feedPictureAsk(ME, KEY, null, { at: AT, onScreen: true })?.cacheKey, feedPictureAsk("other.123456", KEY, null, { at: AT, onScreen: true })?.cacheKey);
});
