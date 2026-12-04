// The typing row's cool-off (src/lib/typing.ts), on fake timers: it stays 3 s after the last heartbeat
// (USER 2026-12-04 m42450a542540 "change the "typing..." indicator cool-off from 1 second to 3 seconds, it
// disappears mid-write too often"; docket typing-indicator-3-second-cool-off-instead-of-1-s).
import test, { mock } from "node:test";
import assert from "node:assert/strict";
import { typingTracker } from "../src/lib/typing.ts";

const setup = () => {
  mock.timers.enable({ apis: ["setTimeout", "Date"], now: 0 });
  let changes = 0;
  const t = typingTracker(() => { changes++; }, () => Date.now());
  return { t, changes: () => changes };
};

test("the row is still shown 2.9 s after the last heartbeat and gone at 3.1 s", () => {
  const { t } = setup();
  try {
    t.note("kim");
    assert.ok(t.peers().has("kim"));
    mock.timers.tick(2900);
    assert.ok(t.peers().has("kim"), "shown at 2.9 s");
    mock.timers.tick(200);
    assert.ok(!t.peers().has("kim"), "gone at 3.1 s");
  } finally { mock.timers.reset(); }
});

test("a steady writer (a heartbeat every 500 ms) never flickers, and the 3 s count from the last one", () => {
  const { t, changes } = setup();
  try {
    t.note("kim");
    for (let i = 0; i < 10; i++) { mock.timers.tick(500); t.note("kim"); assert.ok(t.peers().has("kim")); }
    assert.equal(changes(), 1, "shown once, never hidden in between");
    mock.timers.tick(2900);
    assert.ok(t.peers().has("kim"));
    mock.timers.tick(200);
    assert.ok(!t.peers().has("kim"));
    assert.equal(changes(), 2);
  } finally { mock.timers.reset(); }
});

test("their message ends the row at once; each peer has its own 3 s", () => {
  const { t } = setup();
  try {
    t.note("kim"); mock.timers.tick(1000); t.note("lee");
    t.end("kim");
    assert.deepEqual([...t.peers()], ["lee"]);
    mock.timers.tick(2900);
    assert.ok(t.peers().has("lee"));
    mock.timers.tick(200);
    assert.equal(t.peers().size, 0);
  } finally { mock.timers.reset(); }
});
