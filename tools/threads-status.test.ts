// What a thread's row and header read (Hubchat 1.6.0, plan 4.5; docs/threads.md): Active, Inactive, Active now,
// "Inactive · active now", Closed, or nothing at all; and the other words threads bring (why New thread… is off, a
// chat's one-line name).
//   node --test tools/threads-status.test.ts
import test from "node:test";
import assert from "node:assert/strict";
import {
  THREAD_ACTIVE, THREAD_ACTIVE_NOW, THREAD_CLOSED, THREAD_CLOSED_NOTE, THREAD_GONE_NOTE, THREAD_INACTIVE, THREAD_INACTIVE_NOW, THREAD_NOT_HERE,
  chatLabel, findThread, newThreadOff, rowStatus, threadNames, threadStatus,
} from "../src/lib/threads.ts";
import type { Thread } from "../src/api";

const said = (open: boolean, listening: boolean | null, active_now: boolean) => threadStatus({ open, listening, active_now });

test("the words", () => {
  assert.deepEqual([THREAD_ACTIVE, THREAD_INACTIVE, THREAD_ACTIVE_NOW, THREAD_INACTIVE_NOW, THREAD_CLOSED],
    ["Active", "Inactive", "Active now", "Inactive · active now", "Closed"]);
});

test("an open thread reads Active while the other side listens, Inactive while it does not", () => {
  assert.deepEqual(said(true, true, false), { text: "Active", kind: "active" });
  assert.deepEqual(said(true, false, false), { text: "Inactive", kind: "inactive" });
});

test("Active now takes the place of Active while its agent is in a turn", () => {
  assert.deepEqual(said(true, true, true), { text: "Active now", kind: "now" });
});

test("a turn still running on a thread that is not listening reads Inactive · active now", () => {
  assert.deepEqual(said(true, false, true), { text: "Inactive · active now", kind: "now" });
});

test("a side that reports nothing has no word at all: a person, an older Orgtree, a report that lapsed", () => {
  assert.equal(said(true, null, false), null);
  // not listening is `false`, never `null`: a turn with no report to go with it says nothing either
  assert.equal(said(true, null, true), null);
});

// user 2026-12-04 12:48Z (alpha.1): "remove the "active" and "active now" annotations from the thread in the chats
// list, keep them only in the thread's header"
test("a thread's row in the chat list never reads Active or Active now; the header still does", () => {
  const row = (open: boolean, listening: boolean | null, active_now: boolean) => rowStatus({ open, listening, active_now });
  assert.equal(row(true, true, false), null, "Active is not in the list");
  assert.equal(row(true, true, true), null, "nor Active now");
  assert.deepEqual([said(true, true, false)?.text, said(true, true, true)?.text], ["Active", "Active now"], "POSITIVE CONTROL: the header's words are unchanged");
  // what says why a thread is quiet stays
  assert.deepEqual(row(true, false, false), { text: "Inactive", kind: "inactive" });
  assert.deepEqual(row(true, false, true), { text: "Inactive", kind: "inactive" }, "a turn still running is the header's to say");
  assert.deepEqual(row(false, true, true), { text: "Closed", kind: "closed" });
  assert.deepEqual(rowStatus(null), { text: "Closed", kind: "closed" });
  assert.equal(row(true, null, false), null);
});

test("a closed thread reads Closed and no status, whatever was last reported for it", () => {
  for (const listening of [true, false, null]) for (const now of [true, false]) assert.deepEqual(said(false, listening, now), { text: "Closed", kind: "closed" });
});

test("a thread none of our hubs holds any more is history only: it reads Closed", () => {
  assert.deepEqual(threadStatus(null), { text: "Closed", kind: "closed" });
  assert.deepEqual(threadStatus(undefined), { text: "Closed", kind: "closed" });
});

const thread = (contact: string, name: string, o: Partial<Thread> = {}): Thread => ({
  key: contact + "/" + name, contact, thread: name, open: true, hubs: [], of: "", listening: null, active_now: false,
  created_by: null, created_at: null, state_by: null, state_at: null, closed_dm: false, ...o });

test("a chat key finds its thread in the catalog; a main conversation and an unknown thread find none", () => {
  const all = [thread("acme.111111", "billing"), thread("acme.111111", "release-notes", { open: false }), thread("bob.222222", "billing")];
  assert.equal(findThread(all, "acme.111111/release-notes")?.open, false);
  assert.equal(findThread(all, "bob.222222/billing")?.contact, "bob.222222");
  assert.equal(findThread(all, "acme.111111"), undefined);
  assert.equal(findThread(all, "acme.111111/gone"), undefined);
  assert.deepEqual(threadNames(all, "acme.111111"), ["billing", "release-notes"], "open and closed, this contact's only");
  assert.deepEqual(threadNames(all, "carol.333333"), []);
});

test("a chat's one-line name: the contact, and its thread after a middle dot as a notification's title has it", () => {
  assert.equal(chatLabel("Acme", "acme.111111"), "Acme");
  assert.equal(chatLabel("Acme", "acme.111111/release-notes"), "Acme · release-notes");
});

test("New thread… is off, with the reason, unless a hub that lists the contact has threads", () => {
  const hub = (name: string, features?: string[] | null) => ({ name, features });
  assert.equal(newThreadOff([hub("office", ["v2", "threads"])]), null);
  assert.equal(newThreadOff([hub("old", ["v2"]), hub("office", ["threads"])]), null, "one of them is enough");
  assert.equal(newThreadOff([hub("office", ["v2", "typing"])]), "Hub office has no threads yet: it needs Mail hub 2.7.0 or later.");
  assert.equal(newThreadOff([hub("office", null)]), "Hub office has no threads yet: it needs Mail hub 2.7.0 or later.", "a hub that says nothing of its features");
  assert.equal(newThreadOff([hub("office", ["v2"]), hub("lab")]), "None of the hubs that list this contact has threads yet: they need Mail hub 2.7.0 or later.");
  assert.equal(newThreadOff([]), "None of the hubs that list this contact has threads yet: they need Mail hub 2.7.0 or later.");
});

test("what is said of a thread that is closed, gone or not here", () => {
  assert.equal(THREAD_CLOSED_NOTE, "This thread is closed. Sending a message reopens it.");
  assert.equal(THREAD_GONE_NOTE, "None of your hubs has this thread any more. Its messages stay on this device, and nothing can be sent in it.");
  assert.equal(THREAD_NOT_HERE, "That thread isn't on this device.");
});
