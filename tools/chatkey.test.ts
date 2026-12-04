// What a chat is called (threads, Mail hub 2.7.0; docs/threads.md): the main conversation with a contact keeps
// the contact's address as its key, a thread's key is `<address>/<thread>`, and the name a thread gets from what
// the user typed is shown before it is made. The same rules as the core's chat.rs (its own tests pin them there).
import test from "node:test";
import { isLeftover, shownThread } from "../src/lib/chatkey.ts";
import assert from "node:assert/strict";
import { chatKey, contactOf, slugify, threadOf, validThread } from "../src/lib/chatkey.ts";

test("a main conversation's key is the address; a thread's is the address and its name", () => {
  assert.equal(chatKey("alex.3f9c2a"), "alex.3f9c2a");
  assert.equal(chatKey("alex.3f9c2a", null), "alex.3f9c2a");
  assert.equal(chatKey("alex.3f9c2a", ""), "alex.3f9c2a");
  assert.equal(chatKey("alex.3f9c2a", "release-notes"), "alex.3f9c2a/release-notes");
  assert.equal(contactOf("alex.3f9c2a"), "alex.3f9c2a");
  assert.equal(contactOf("a_b.c-d/release-notes"), "a_b.c-d");
  assert.equal(threadOf("alex.3f9c2a"), null);
  assert.equal(threadOf("alex.3f9c2a/release-notes"), "release-notes");
});

test("a thread name is lowercase letters and digits in groups joined by single hyphens, at most 64", () => {
  for (const ok of ["a", "0", "release-notes", "q4-2026-plan", "a".repeat(64)]) assert.equal(validThread(ok), true, ok);
  for (const bad of ["", "-a", "a-", "a--b", "Release", "release notes", "a_b", "a/b", "é", "a".repeat(65)]) assert.equal(validThread(bad), false, bad);
});

test("what was typed becomes the name it will get", () => {
  assert.equal(slugify("Release notes!"), "release-notes");
  assert.equal(slugify("  Q4 / 2026 -- plan  "), "q4-2026-plan");
  assert.equal(slugify("release-notes"), "release-notes");
  assert.equal(slugify("Café déjà vu"), "cafe-deja-vu");
  assert.equal(slugify("a_b.c"), "a-b-c");
  // nothing of it can be kept: no name (no other script in this release)
  assert.equal(slugify("   "), "");
  assert.equal(slugify("!!!"), "");
  assert.equal(slugify("שלום"), "");
  // cut to the longest a hub takes, never ending on a hyphen
  assert.equal(slugify("a".repeat(70)), "a".repeat(64));
  assert.equal(slugify("a".repeat(63) + " b"), "a".repeat(63));
  for (const typed of ["Release notes!", "x", "A--B", "é1", "a".repeat(200)]) {
    const s = slugify(typed);
    assert.equal(s === "" || validThread(s), true, typed);
  }
});

test("what is left of a removed thread is told apart and named as such", () => {
  assert.equal(isLeftover("plans~1"), true);
  assert.equal(isLeftover("plans"), false);
  assert.equal(shownThread("plans~12"), "plans (removed)");
  assert.equal(shownThread("release-notes"), "release-notes");
});
