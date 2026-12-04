// The per-message size limit a chat shows (Composer, its drop zone, Forward to): for a thread it is the limit of
// a hub that HOLDS the thread, not of the contact's first hub (review 2026-12-04, second batch, finding 1: Forward
// refused a 6 MiB message for a thread whose only hub took 8 MiB, by the contact's other hub's 2 MiB).
// `limitFor` (src/lib/peers.ts) narrows its hubs with `heldHubs` before it picks.
//   node --test tools/thread-limit.test.ts
import test from "node:test";
import assert from "node:assert/strict";
import { heldHubs } from "../src/lib/threads.ts";

const small = { url: "https://small", mib: 2 }, big = { url: "https://big", mib: 8 };
const urls = (r: ReturnType<typeof heldHubs<typeof small>>) => [r.hubs.map((h) => h.url), r.next?.url ?? null];

test("only a hub that holds the thread counts", () => {
  assert.deepEqual(urls(heldHubs([small, big], [big.url])), [["https://big"], null]);
  assert.deepEqual(urls(heldHubs([small, big], [small.url])), [["https://small"], null]);
  // POSITIVE CONTROL: held by both, both count
  assert.deepEqual(urls(heldHubs([small, big], [small.url, big.url])), [["https://small", "https://big"], null]);
});

test("on two hubs: the hub the core says the next message takes", () => {
  assert.deepEqual(urls(heldHubs([small, big], [small.url, big.url], big.url)), [["https://small", "https://big"], "https://big"]);
  // one that does not hold the thread is not taken, whatever is said
  assert.deepEqual(urls(heldHubs([small, big], [small.url], big.url)), [["https://small"], null]);
});

test("a thread no hub of ours holds has none", () => {
  assert.deepEqual(urls(heldHubs([small, big], [])), [[], null]);
});
