// What a thread's row and header read (Hubchat 1.6.0; docs/threads.md): Closed, or nothing at all; and the other
// words threads bring (why New thread… is off, a chat's one-line name).
//   node --test tools/threads-status.test.ts
import test from "node:test";
import assert from "node:assert/strict";
import {
  THREAD_CLOSED, THREAD_CLOSED_NOTE, THREAD_GONE_NOTE, THREAD_NOT_HERE,
  chatLabel, findThread, newThreadOff, threadNames, threadStatus,
} from "../src/lib/threads.ts";
import type { Thread } from "../src/api";

const said = (open: boolean, listening: boolean | null, active_now: boolean) => threadStatus({ open, listening, active_now });

// user 2026-12-04 13:34Z (alpha.1): "just remove the whole "active / active now" labels from threads generally, just
// keep the "last seen" info"; 13:35Z: "doesn't make sense for threads with people"
test("an open thread reads nothing, whatever the other side reports of it: no Active, Inactive or Active now", () => {
  for (const listening of [true, false, null]) for (const now of [true, false]) assert.equal(said(true, listening, now), null, `${listening} ${now}`);
  assert.equal(THREAD_CLOSED, "Closed");
});

test("a closed thread reads Closed, whatever was last reported for it", () => {
  for (const listening of [true, false, null]) for (const now of [true, false]) assert.deepEqual(said(false, listening, now), { text: "Closed", kind: "closed" });
  assert.deepEqual(said(false, true, true), { text: "Closed", kind: "closed" }, "POSITIVE CONTROL: the one label that is left");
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
