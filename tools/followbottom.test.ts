// The follow-bottom module (src/lib/followbottom.ts), which Hubchat and Orgtree share byte for byte:
//  - every shared vector (tools/followbottom.vectors.json), with fractional and with whole-pixel positions;
//  - the pins that keep this repository's copies the ones the other repository has.
//   node --test tools/followbottom.test.ts
import test from "node:test";
import assert from "node:assert/strict";
import fs from "node:fs";
import crypto from "node:crypto";
import { FOLLOW_SPEC, runVector, scrollLog, tailFor, type Vector } from "../src/lib/followbottom.ts";

const here = (p: string) => new URL(p, import.meta.url);
const file = JSON.parse(fs.readFileSync(here("./followbottom.vectors.json"), "utf8")) as { spec: number; vectors: Vector[] };

test("the vectors are for this module's behaviour revision", () => {
  assert.equal(file.spec, FOLLOW_SPEC);
  assert.ok(file.vectors.length >= 60, "the whole vector file was read: " + file.vectors.length);
  assert.equal(new Set(file.vectors.map((v) => v.name)).size, file.vectors.length, "every vector has its own name");
});

test("the tail is the blank bottom padding, never under 8 px or over 32", () => {
  assert.deepEqual([0, 3, 14, 16, 18, 29.5, 40].map(tailFor), [8, 8, 16, 18, 20, 32, 32]);
});

for (const v of file.vectors) {
  for (const variant of ["float", "whole"] as const) {
    if (v.only && !v.only.includes(variant)) continue;
    test(v.name + " [" + variant + "]", () => {
      const r = runVector(v, variant);
      assert.deepEqual(r.errors, [], JSON.stringify(r.writes));
    });
  }
}

// Never sticky, as one statement over the whole file: a vector named so may write only to keep the reader's row or
// to carry out a jump the reader asked for, unless it also shows the reader coming back (then it ends following).
test("no never-sticky vector pins the view while the reader reads", () => {
  for (const v of file.vectors.filter((x) => x.name.startsWith("never sticky"))) {
    for (const variant of ["float", "whole"] as const) {
      if (v.only && !v.only.includes(variant)) continue;
      const pins = runVector(v, variant).writes.filter((w) => w[0] === "pin");
      const returns = v.steps.some((s) => (s as { expect?: { mode?: string } }).expect?.mode === "following");
      assert.ok(returns || pins.length === 0, v.name + " [" + variant + "] pinned: " + JSON.stringify(pins));
    }
  }
});

// "Copy scroll log" (Hubchat, Settings > Developer): what the vectors left in it is numbers and fixed words.
test("the scroll log holds numbers and fixed words only, and at most 200 lines", () => {
  const ids = new Set<string>();
  for (const v of file.vectors) { runVector(v, "float"); for (const s of JSON.stringify(v).match(/"(?:[rno]\d+|typing|pic|menu|send)"/g) ?? []) ids.add(s.slice(1, -1)); }
  const log = scrollLog();
  assert.ok(log.length > 50 && log.length <= 200, "lines: " + log.length);
  for (const e of log) {
    assert.deepEqual(Object.keys(e).filter((k) => !["t", "f", "e", "m", "y", "x", "c", "r", "n", "k"].includes(k)), []);
    for (const k of ["t", "f", "y", "x", "c", "r"] as const) assert.equal(typeof e[k], "number");
    assert.match((e.e + " " + (e.n ?? "")).trim(), /^[a-z]+( [a-z]+)*( -?[0-9.]+)?( [a-z]+)*$/, JSON.stringify(e));
    for (const word of (e.n ?? "").split(" ")) assert.ok(!ids.has(word), "a row's id in the log: " + JSON.stringify(e));
  }
});

// The same bytes in both repositories (line endings aside). A change here is a change there: update the three
// values together with Orgtree's copy (apps/desktop/renderer/src/lib and its tests).
const PINS: Record<string, string> = {
  "../src/lib/followbottom.ts": "8db2fcf48de41e1ddcc9cd0e3b115f8560d599123b36cd3e07c5cad31164b6cb",
  "../src/lib/usefollowbottom.ts": "3a80a94724aa5f378251bc94c6e9452e874e283c92e0ebbc0b76876f43f855c6",
  "./followbottom.vectors.json": "abb8eb0f4cd9983ac5abf9162d6a9565a678bde25cf04ed012d96272947722d2",
};
for (const [path, want] of Object.entries(PINS)) {
  test("shared with Orgtree, byte for byte: " + path, () => {
    const text = fs.readFileSync(here(path), "utf8").replace(/\r\n/g, "\n");
    assert.equal(crypto.createHash("sha256").update(text, "utf8").digest("hex"), want);
  });
}
