// Chat links and notification addresses that name a thread (Hubchat 1.6.0; docs/threads.md; plan, "Notifications":
// "Tapping it, or replying from it, lands in that thread; it never falls back to the main conversation. Links to a
// chat can name a thread; old links open the main conversation.").
//   node --test tools/chatlink-threads.test.ts
import test from "node:test";
import assert from "node:assert/strict";
import { chatLink, chatLinkGo, chatLinkKey, chatLinkQuestion, chatLinkTarget, chatLinkThread, navigateChat } from "../src/lib/chatlink.ts";
import { chatKey, contactOf, threadOf } from "../src/lib/chatkey.ts";

const PAT = "pat.4d5e6f", ME = "me.000000";

test("a chat link names a thread with &thread=; one without it is the link it always was", () => {
  assert.equal(chatLink(PAT), "hubchat://chat?to=pat.4d5e6f");
  assert.equal(chatLink(PAT, null), "hubchat://chat?to=pat.4d5e6f");
  assert.equal(chatLink(PAT, ""), "hubchat://chat?to=pat.4d5e6f");
  assert.equal(chatLink(PAT, "release-notes"), "hubchat://chat?to=pat.4d5e6f&thread=release-notes");
});

test("an old link, without a thread, is the main conversation", () => {
  for (const link of ["hubchat://chat?to=pat.4d5e6f", "hubchat://chat?to=@net:pat.4d5e6f", "hubchat://chat/?to=pat.4d5e6f&owner=me.000000"]) {
    assert.equal(chatLinkTarget(link, ME), PAT, link);
    assert.equal(chatLinkThread(link), null, link);
    assert.equal(chatLinkKey(link, ME), PAT, link);
    assert.deepEqual(chatLinkGo(link, ME, () => false), { go: "chat", key: PAT }, link);
  }
});

test("a link's chat is its key: the address and a valid thread", () => {
  const link = chatLink(PAT, "release-notes");
  assert.equal(chatLinkTarget(link, ME), PAT, "the address is still read as before");
  assert.equal(chatLinkThread(link), "release-notes");
  assert.equal(chatLinkKey(link, ME), "pat.4d5e6f/release-notes");
  // what was written is what is read
  for (const [address, thread] of [[PAT, "a"], ["a_b.c-d.123456", "q4-2026-plan"], [PAT, "a".repeat(64)]]) {
    const key = chatLinkKey(chatLink(address, thread));
    assert.equal(key, chatKey(address, thread));
    assert.deepEqual([contactOf(key!), threadOf(key!)], [address, thread]);
  }
});

test("the chat's key in `to` names the thread too, as a desktop notification's link carries it", () => {
  // src-tauri builds hubchat://chat?to=<the chat it opens>: for a thread that is its key, the slash escaped
  for (const link of ["hubchat://chat?to=pat.4d5e6f%2Frelease-notes", "hubchat://chat?to=pat.4d5e6f/release-notes", "hubchat://chat?to=pat.4d5e6f%2Frelease-notes&owner=me.000000&q=7f3c2a10"]) {
    assert.equal(chatLinkTarget(link, ME), PAT, link);
    assert.equal(chatLinkThread(link), "release-notes", link);
    assert.equal(chatLinkKey(link, ME), "pat.4d5e6f/release-notes", link);
  }
  assert.equal(chatLinkQuestion("hubchat://chat?to=pat.4d5e6f%2Frelease-notes&owner=me.000000&q=7f3c2a10"), "7f3c2a10", "the question card it points at is still read");
  // both ways at once: the same thread is that thread, two different ones are none
  assert.equal(chatLinkKey("hubchat://chat?to=pat.4d5e6f%2Fplans&thread=plans"), "pat.4d5e6f/plans");
  assert.equal(chatLinkThread("hubchat://chat?to=pat.4d5e6f%2Fplans&thread=other"), "");
  assert.equal(chatLinkKey("hubchat://chat?to=pat.4d5e6f%2Fplans&thread=other"), "");
});

test("what is no thread name names no thread, and never the main conversation in its place", () => {
  for (const bad of ["Release", "release notes", "a--b", "-a", "a-", "a_b", "a/b", "a".repeat(65), ""]) {
    const link = "hubchat://chat?to=pat.4d5e6f&thread=" + encodeURIComponent(bad);
    assert.equal(chatLinkThread(link), "", bad);
    assert.equal(chatLinkKey(link), "", bad);
    assert.equal(chatLinkTarget(link), PAT, "its address is still its address: " + bad);
    assert.deepEqual(chatLinkGo(link, ME, () => true), { go: "contact", address: PAT }, bad);
  }
  assert.equal(chatLinkKey("hubchat://chat?to=pat.4d5e6f%2F"), "", "a key that ends in its slash");
  assert.equal(chatLinkKey("hubchat://chat?to=pat.4d5e6f%2Fa%2Fb"), "");
});

test("a link to another account's chat, a link without an address, and what is no chat link", () => {
  const link = "hubchat://chat?to=pat.4d5e6f&thread=plans&owner=me.000000";
  assert.equal(chatLinkKey(link, ME), "pat.4d5e6f/plans");
  assert.equal(chatLinkKey(link, "other.123456"), "", "old account shortcuts open nothing under another account");
  assert.deepEqual(chatLinkGo(link, "other.123456", () => true), { go: "bad" });
  assert.equal(chatLinkKey("hubchat://chat?thread=plans"), "");
  assert.deepEqual(chatLinkGo("hubchat://chat?thread=plans", ME, () => true), { go: "bad" });
  assert.deepEqual(chatLinkGo("hubchat://chat?to=nodot", ME, () => true), { go: "bad" });
  for (const other of ["hubchat://view?name=settings", "hubchat://link?code=ABCD", "https://example.invalid/chat?to=pat.4d5e6f&thread=plans", "not a link", ""]) {
    assert.equal(chatLinkKey(other), null, other);
    assert.equal(chatLinkThread(other), null, other);
    assert.equal(chatLinkGo(other, ME, () => true), null, other);
  }
});

test("opening a link: a thread this device has opens; one it does not have shows the contact's entry, not its main conversation", () => {
  const known = new Set(["pat.4d5e6f/plans"]);
  const has = (key: string) => known.has(key);
  assert.deepEqual(chatLinkGo(chatLink(PAT, "plans"), ME, has), { go: "chat", key: "pat.4d5e6f/plans" });
  assert.deepEqual(chatLinkGo(chatLink(PAT, "elsewhere"), ME, has), { go: "contact", address: PAT });
  assert.deepEqual(chatLinkGo("hubchat://chat?to=pat.4d5e6f%2Felsewhere", ME, has), { go: "contact", address: PAT });
  // the main conversation needs nothing known: a chat with a new address opens too
  assert.deepEqual(chatLinkGo(chatLink("new.abcdef"), ME, has), { go: "chat", key: "new.abcdef" });
  // the same thread name with another contact is another thread
  assert.deepEqual(chatLinkGo(chatLink("kim.19ac02", "plans"), ME, has), { go: "contact", address: "kim.19ac02" });
});

test("Hubchat Web: a notification's address names its chat, and for a thread the thread", () => {
  const APP = "https://chat.example.invalid/app/";
  assert.equal(navigateChat(APP + "#/chat/ann.3f9c2a"), "ann.3f9c2a");
  assert.equal(navigateChat(APP + "#/chat/ann.3f9c2a/release-notes"), "ann.3f9c2a/release-notes");
  assert.equal(navigateChat("#/chat/a_b.c-d.123456/q4-2026-plan"), "a_b.c-d.123456/q4-2026-plan");
  // an address that names no chat opens none
  for (const none of [APP, APP + "#/", APP + "#/chat/", APP + "#/settings", APP + "#/chat/.ann", APP + "?chat=ann.3f9c2a", ""]) assert.equal(navigateChat(none), null, none);
  // a thread it cannot read opens nothing: not the main conversation in its place
  for (const bad of ["Release", "a--b", "", "a/b", "a".repeat(65), "x%20y"]) assert.equal(navigateChat(APP + "#/chat/ann.3f9c2a/" + bad), null, bad);
  assert.equal(navigateChat(APP + "#/chat/ann.3f9c2a/release-notes/"), null);
});
