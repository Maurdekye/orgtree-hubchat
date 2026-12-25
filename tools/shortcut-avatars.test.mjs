// The taskbar list's avatars (src/lib/shortcutAvatars.ts) are drawn and handed over only when they are new: the rows come
// again with nearly every message (docs/desktop-shortcuts.md, "The taskbar list").
import test from "node:test";
import assert from "node:assert/strict";
import { done, src } from "./dom-harness.mjs";
const { avatarSender } = src("lib/shortcutAvatars.ts");
test.after(() => done());

const row = (peer, name = peer, more = {}) => ({ peer, name, kind: "person", background: false, ...more });
const sender = (refuse = () => false) => {
  const drawn = [], sent = [];
  return { drawn, sent, run: avatarSender((a) => { drawn.push(a.peer); return "png"; }, async (owner, a) => { if (refuse(a)) throw Error("no"); sent.push(owner + ":" + a.peer); }) };
};

test("the same rows in another order draw and send nothing", async () => {
  const s = sender();
  await s.run("me", "dark", [row("a"), row("b"), row("c")]);
  assert.deepEqual(s.sent, ["me:a", "me:b", "me:c"]);
  await s.run("me", "dark", [row("c"), row("a"), row("b")]);
  assert.equal(s.drawn.length, 3);
  assert.equal(s.sent.length, 3);
});

test("a new name, kind, picture, theme or identity, and a chat that is back, is drawn again", async () => {
  const s = sender(), last = () => s.sent.splice(0);
  await s.run("me", "dark", [row("a"), row("b")]); last();
  await s.run("me", "dark", [row("a", "Ann"), row("b")]); assert.deepEqual(last(), ["me:a"]);
  await s.run("me", "dark", [row("a", "Ann", { kind: "org" }), row("b")]); assert.deepEqual(last(), ["me:a"]);
  await s.run("me", "dark", [row("a", "Ann", { kind: "org", background: true }), row("b")]); assert.deepEqual(last(), ["me:a"]);
  await s.run("me", "light", [row("b")]); assert.deepEqual(last(), ["me:b"]);
  await s.run("me", "light", [row("b"), row("a", "Ann", { kind: "org", background: true })]); assert.deepEqual(last(), ["me:a"], "it had left the list");
  await s.run("you", "light", [row("b")]); assert.deepEqual(last(), ["you:b"]);
});

test("a refused one is tried again, and newer rows take over from a run under way", async () => {
  let refused = true;
  const s = sender((a) => a.peer === "a" && refused);
  await s.run("me", "dark", [row("a"), row("b")]);
  assert.deepEqual(s.sent, ["me:b"]);
  refused = false;
  const first = s.run("me", "dark", [row("a"), row("b"), row("c")]), second = s.run("me", "dark", [row("b"), row("d")]);
  await Promise.all([first, second]);
  assert.deepEqual(s.sent, ["me:b", "me:a", "me:d"], "c is not in the newest rows");
});
