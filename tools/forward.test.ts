// What a forwarded bubble's header, the chat list and the Forward-to picker say (src/lib/forward.ts).
//   node --test tools/forward.test.ts
import test from "node:test";
import assert from "node:assert/strict";
import { canForward, forwardDoneText, forwardFileNotes, forwardHead, forwardHubs, forwardLabel, forwardPlan, forwardPreview, forwardSendLabel, FORWARD_MAX_MESSAGES } from "../src/lib/forward.ts";
import * as forwardModule from "../src/lib/forward.ts";
import type { ForwardCheck, Message } from "../src/api";

const ME = "me.000000", BOB = "bob.222222", ALICE = "alice.1a2b3c";
const msg = (o: Partial<Message>): Message => ({ id: "m", peer: BOB, outgoing: false, state: "received", body: "hi", attachments: [], ...o }) as unknown as Message;
const name = (a: string) => ({ [BOB]: "Bob", [ALICE]: "Alice" })[a] ?? a;

test("Forward is offered only on a message the hub has", () => {
  assert.equal(canForward(msg({})), true);
  for (const state of ["sent", "fetched", "delivered", "read"]) assert.equal(canForward(msg({ outgoing: true, state } as Partial<Message>)), true, state);
  for (const state of ["queued", "sending", "failed"]) assert.equal(canForward(msg({ outgoing: true, state } as Partial<Message>)), false, state);
});

test("the header names the original author only when the core told one, and not the forwarder themselves", () => {
  // not a forward at all
  assert.equal(forwardHead(msg({}), ME), null);
  assert.equal(forwardLabel(null, name), "");
  // received: a contact this device knows
  const known = forwardHead(msg({ forward: { at: "2026-11-29T14:02:11Z", from: ALICE } }), ME);
  assert.deepEqual(known, { who: "contact", address: ALICE });
  assert.equal(forwardLabel(known, name), "Forwarded from Alice");
  // received: the core named nobody (the author is not in this device's address book)
  const hidden = forwardHead(msg({ forward: { at: "2026-11-29T14:02:11Z" } }), ME);
  assert.deepEqual(hidden, { who: "nobody" });
  assert.equal(forwardLabel(hidden, name), "Forwarded");
  // received: the sender forwarded their own words
  assert.deepEqual(forwardHead(msg({ forward: { from: BOB } }), ME), { who: "nobody" });
  // received: someone forwards my own message back to me
  const mine = forwardHead(msg({ forward: { from: ME } }), ME);
  assert.deepEqual(mine, { who: "you" });
  assert.equal(forwardLabel(mine, name), "Forwarded from you");
  // sent by me: my own words read plainly, someone else's are named (the chat's other party too)
  assert.deepEqual(forwardHead(msg({ outgoing: true, state: "sent", forward: { from: ME } } as Partial<Message>), ME), { who: "nobody" });
  assert.deepEqual(forwardHead(msg({ outgoing: true, state: "sent", forward: { from: BOB } } as Partial<Message>), ME), { who: "contact", address: BOB });
  assert.deepEqual(forwardHead(msg({ outgoing: true, state: "sent", forward: { from: ALICE } } as Partial<Message>), ME), { who: "contact", address: ALICE });
  // before this device knows its own address nothing is taken for "you"
  assert.deepEqual(forwardHead(msg({ forward: { from: ALICE } }), undefined), { who: "contact", address: ALICE });
  // in one of the contact's threads (the message's `peer` is the chat's key, docs/threads.md) the other party is
  // still the contact: their own words read plainly there too, someone else's are named
  assert.deepEqual(forwardHead(msg({ peer: BOB + "/release-notes", forward: { from: BOB } }), ME), { who: "nobody" });
  assert.deepEqual(forwardHead(msg({ peer: BOB + "/release-notes", forward: { from: ALICE } }), ME), { who: "contact", address: ALICE });
  assert.deepEqual(forwardHead(msg({ peer: BOB + "/release-notes", outgoing: true, state: "sent", forward: { from: BOB } } as Partial<Message>), ME), { who: "contact", address: BOB });
});

test("one line says a forward is one", () => {
  assert.equal(forwardPreview(msg({ forward: {} }), "See the numbers"), "Forwarded: See the numbers");
  assert.equal(forwardPreview(msg({ forward: {} }), ""), "Forwarded message");
  assert.equal(forwardPreview(msg({}), "See the numbers"), "See the numbers");
  assert.equal(forwardPreview(null, "x"), "x");
});

const check = (id: string, o: Partial<ForwardCheck> = {}): ForwardCheck => ({ id, refused: null, bytes: 100, files: [], ...o });

test("the picker's plan: what goes, what is fetched first, what is left out", () => {
  const p = forwardPlan([
    check("a", { bytes: 40, files: [{ name: "chart.png", bytes: 5, state: "here" }] }),
    check("b", { refused: "A message that was not sent cannot be forwarded.", files: [{ name: "never.txt", bytes: 1, state: "hub" }] }),
    check("c", { bytes: 9000, files: [{ name: "raw.csv", bytes: 8000, state: "hub" }, { name: "old.zip", bytes: 7, state: "gone" }] }),
  ]);
  assert.deepEqual(p.ids, ["a", "c"], "in the order given, without the refused one");
  assert.deepEqual(p.refused, [{ id: "b", why: "A message that was not sent cannot be forwarded." }]);
  assert.deepEqual([p.download, p.gone], [["raw.csv"], ["old.zip"]], "a refused message's files are not counted");
  assert.equal(p.largest, 9000);
  const notes = forwardFileNotes(p);
  assert.equal(notes.download, "1 file is not on this device yet and is downloaded first: raw.csv");
  assert.equal(notes.gone, "1 file is no longer available and will not be forwarded: old.zip");
  assert.deepEqual(forwardFileNotes(forwardPlan([check("a")])), { download: null, gone: null });
  // a file its hub copies itself (the core names the hub) is not downloaded for a chat on that hub
  const copied = [check("a", { files: [{ name: "raw.csv", bytes: 9, state: "hub" as const, hub: "https://hub-a" }] })];
  assert.equal(forwardFileNotes(forwardPlan(copied)).download, null, "nothing is picked yet");
  assert.equal(forwardFileNotes(forwardPlan(copied, [["https://hub-a"], ["https://hub-b", "https://hub-a"]])).download, null, "every picked chat is on the file's hub");
  assert.equal(forwardFileNotes(forwardPlan(copied, [["https://hub-a"], ["https://hub-b"]])).download, "1 file is not on this device yet and is downloaded first: raw.csv", "one picked chat is on another hub only");
  assert.equal(forwardFileNotes(forwardPlan(copied, [[]])).download, "1 file is not on this device yet and is downloaded first: raw.csv", "a chat no hub lists");
  // which hubs can copy for a chat, as the core decides it: the hubs that list it, and for a pinned chat that hub alone
  const both = [{ url: "https://hub-a", online: true }, { url: "https://hub-b", online: false }];
  assert.deepEqual(forwardHubs({ pinned: null, hubs: both }), ["https://hub-a", "https://hub-b"]);
  assert.deepEqual(forwardHubs({ pinned: "https://hub-b", hubs: both }), ["https://hub-b"]);
  assert.deepEqual(forwardHubs({ pinned: "https://hub-c", hubs: both }), [], "pinned to a hub that does not list the chat");
  assert.deepEqual(forwardHubs(undefined), [], "not known yet");
  // a chat on both hubs but pinned to the other one: the file passes through this device, and the line says so
  assert.equal(forwardFileNotes(forwardPlan(copied, [forwardHubs({ pinned: "https://hub-b", hubs: both })])).download, "1 file is not on this device yet and is downloaded first: raw.csv");
  assert.equal(forwardFileNotes(forwardPlan(copied, [forwardHubs({ pinned: "https://hub-a", hubs: both })])).download, null);
  const many = forwardFileNotes(forwardPlan([check("a", { files: ["1", "2", "3", "4", "5"].map((n) => ({ name: n + ".bin", bytes: 1, state: "gone" as const })) })]));
  assert.equal(many.gone, "5 files are no longer available and will not be forwarded: 1.bin, 2.bin, 3.bin and 2 more");
});

test("Send says how many messages go to how many chats, and the toast what went", () => {
  assert.equal(forwardSendLabel(1, 0), "Forward");
  assert.equal(forwardSendLabel(3, 0), "Forward");
  assert.equal(forwardSendLabel(1, 1), "Forward to 1 chat");
  assert.equal(forwardSendLabel(1, 2), "Forward to 2 chats");
  assert.equal(forwardSendLabel(3, 2), "Forward 3 messages to 2 chats");
  assert.equal(forwardSendLabel(1, 0, 1), "Forward to 1 feed");
  assert.equal(forwardSendLabel(2, 1, 2), "Forward 2 messages to 1 chat and 2 feeds");
  assert.equal(forwardDoneText(1, 1, [], 1), "Forwarded to 1 chat and 1 feed");
  assert.equal(forwardDoneText(1, 1, []), "Forwarded to 1 chat");
  assert.equal(forwardDoneText(3, 2, []), "3 messages forwarded to 2 chats");
  assert.equal(forwardDoneText(1, 1, ["Ada: refused"]), "Not forwarded: Ada: refused");
  assert.equal(forwardDoneText(1, 3, ["Ada: refused", "Bo: blocked", "Cy: offline"]), "Not forwarded: Ada: refused (and 2 more)");
  assert.equal(FORWARD_MAX_MESSAGES, 20, "Orgtree's chats panel takes as many messages");
  // a forward goes to any number of chats (USER 2026-11-30 mfad42ee7fd6e): no cap is left to enforce
  assert.ok(!("FORWARD_MAX_CHATS" in forwardModule), "no cap on the chats one forward goes to");
});
