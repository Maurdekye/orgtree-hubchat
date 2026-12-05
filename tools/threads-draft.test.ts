// The draft row "New thread…" puts under a contact (Hubchat 1.6.0; docs/threads.md). USER 2026-12-03 19:59Z: "when
// you manually create a new thread in hubchat, the new thread appears inline in the threads list (indented below the
// contact's entry) with a place to enter a name for it as an unfinished draft. entering a name and clicking checkmark
// or hitting enter creates the thread". The row's state (src/lib/threads.ts `draftReduce`), what it shows as a name is
// typed (`draftView`), its keys (`draftKey`) and what Enter and the checkmark do (`submitDraft`, given the core's
// createThread, here a fake).
//   node --test tools/threads-draft.test.ts
import test from "node:test";
import assert from "node:assert/strict";
import {
  DRAFT_ASKING, DRAFT_EMPTY, DRAFT_HINT, DRAFT_UNUSABLE, draftKey, draftReduce, draftView, submitDraft,
  type DraftEvent, type ThreadDraft,
} from "../src/lib/threads.ts";
import type { Thread } from "../src/api";

const ACME = "acme.ann.111111", BOB = "bob.222222";
const thread = (contact: string, name: string, open = true): Thread => ({
  key: contact + "/" + name, contact, thread: name, open, hubs: ["https://hub.invalid"], of: "1@https://hub.invalid", active: false, active_at: null, active_hub: null,
  created_by: null, created_at: null, state_by: null, state_at: null, closed_dm: false });

/** The row as the window keeps it: one draft, changed only through the reducer. */
function draftRow(contact = ACME) {
  let s: ThreadDraft | null = null;
  const events: DraftEvent["type"][] = [];
  const tell = (e: DraftEvent) => { events.push(e.type); s = draftReduce(s, e); };
  tell({ type: "start", contact });
  return { get: () => s, need: () => { assert.ok(s, "the draft row is gone"); return s; }, tell, events, type: (text: string) => tell({ type: "input", text }) };
}
/** The core's createThread: it notes what it was asked and answers as told. */
/** The core's setThreadOpen(.., true): it notes what it was asked. */
function reopener(fail?: string) {
  const asked: [string, string, string | undefined][] = [];
  return { asked, reopen: async (contact: string, name: string, of?: string) => { asked.push([contact, name, of]); if (fail) throw fail; } };
}
const never = async () => { throw new Error("nothing is to be reopened here"); };

function core(answer: (contact: string, name: string) => { thread: Thread; existed: boolean } | Promise<never> = (c, n) => ({ thread: thread(c, n), existed: false })) {
  const asked: [string, string][] = [];
  return { asked, create: async (contact: string, name: string) => { asked.push([contact, name]); return answer(contact, name); } };
}

test("New thread… puts an empty draft row under the contact, and nothing is asked of a hub", () => {
  const r = draftRow();
  assert.deepEqual(r.get(), { contact: ACME, text: "", busy: false, error: null, exists: null });
  const v = draftView(r.need(), []);
  // no standing hint under an empty field (user 2026-12-04: the rule shows only for a character a name cannot have)
  assert.deepEqual([v.name, v.note, v.bad, v.exists, v.can], ["", "", false, null, false]);
  // again on the same contact: what was typed stays; on another contact: a new row there
  r.type("Rel");
  r.tell({ type: "start", contact: ACME });
  assert.equal(r.need().text, "Rel");
  r.tell({ type: "start", contact: BOB });
  assert.deepEqual(r.get(), { contact: BOB, text: "", busy: false, error: null, exists: null });
});

test("Enter creates the thread: the hub is asked once, the row goes and the new thread's chat opens", async () => {
  const r = draftRow(), hub = core();
  r.type("Release notes!");
  assert.equal(draftKey("Enter"), "submit");
  const got = await submitDraft(r.need(), [], hub.create, r.tell, never);
  assert.deepEqual(hub.asked, [[ACME, "release-notes"]], "asked once, with the name the thread gets");
  assert.deepEqual(got, { did: "open", key: ACME + "/release-notes" });
  assert.equal(r.get(), null, "the draft row is gone");
  assert.deepEqual(r.events.slice(-2), ["asking", "done"]);
  // an Enter that ends an IME composition, and every other key, is the field's own
  assert.equal(draftKey("Enter", true), null);
  for (const k of ["a", "Tab", " ", "ArrowDown", "Backspace"]) assert.equal(draftKey(k), null, k);
});

test("the row's button is on exactly when Enter does something: makes the thread, or opens the one of that name", async () => {
  const r = draftRow(), hub = core();
  const can = () => draftView(r.need(), [thread(ACME, "billing")]).can;
  assert.equal(can(), false, "nothing typed");
  r.type("   ");
  assert.equal(can(), false, "only spaces");
  r.type("!!!");
  assert.equal(can(), false, "nothing of it can be kept");
  r.type("Billing");
  assert.equal(can(), true, "that name is taken with this contact: the button (an arrow then) opens that thread");
  assert.equal(draftView(r.need(), [thread(ACME, "billing")]).exists?.thread, "billing");
  r.type("q4 plan");
  assert.equal(can(), true);
  const got = await submitDraft(r.need(), [thread(ACME, "billing")], hub.create, r.tell, never);
  assert.deepEqual(hub.asked, [[ACME, "q4-plan"]]);
  assert.deepEqual(got, { did: "open", key: ACME + "/q4-plan" });
  assert.equal(r.get(), null);
});

test("Escape discards the draft row, with or without text; so does a click or tap elsewhere in the window", () => {
  assert.equal(draftKey("Escape"), "escape");
  const empty = draftRow();
  empty.tell({ type: "escape" });
  assert.equal(empty.get(), null);
  const typed = draftRow();
  typed.type("half a name");
  typed.tell({ type: "escape" });
  assert.equal(typed.get(), null);
  // user 2026-12-04 13:05Z: "clikcing off of pressing esc already closes it" (there is no x on the row)
  const left = draftRow();
  left.type("half a name");
  left.tell({ type: "outside" });
  assert.equal(left.get(), null, "a click or tap off the row discards a draft with text too");
  const emptyLeft = draftRow();
  emptyLeft.tell({ type: "outside" });
  assert.equal(emptyLeft.get(), null);
  // nothing is left to act on
  assert.equal(draftReduce(null, { type: "input", text: "x" }), null);
  assert.equal(draftReduce(null, { type: "blur" }), null);
});

test("the window going to the background discards an empty draft row and keeps one with text", () => {
  const empty = draftRow();
  empty.tell({ type: "blur" });
  assert.equal(empty.get(), null);
  const spaces = draftRow();
  spaces.type("   ");
  spaces.tell({ type: "blur" });
  assert.equal(spaces.get(), null, "only spaces is empty");
  const typed = draftRow();
  typed.type("release notes");
  typed.tell({ type: "blur" });
  assert.deepEqual(typed.get(), { contact: ACME, text: "release notes", busy: false, error: null, exists: null }, "an unfinished draft stays");
  // text of which nothing can be kept is still text: the row stays and says so
  const odd = draftRow();
  odd.type("!!!");
  odd.tell({ type: "blur" });
  assert.equal(odd.need().text, "!!!");
  assert.deepEqual([draftView(odd.need(), []).note, draftView(odd.need(), []).bad], [DRAFT_UNUSABLE, true]);
});

test("an empty name, and one of which nothing can be kept, creates nothing", async () => {
  for (const [typed, says] of [["", DRAFT_EMPTY], ["   ", DRAFT_EMPTY], ["!!!", DRAFT_UNUSABLE], ["שלום", DRAFT_UNUSABLE], ["--", DRAFT_UNUSABLE]] as const) {
    const r = draftRow(), hub = core();
    if (typed) r.type(typed);
    const got = await submitDraft(r.need(), [], hub.create, r.tell, never);
    assert.deepEqual(got, { did: "nothing" }, typed);
    assert.deepEqual(hub.asked, [], "no hub is asked: " + JSON.stringify(typed));
    const v = draftView(r.need(), []);
    assert.deepEqual([v.note, v.bad, v.can], [says, true, false], typed);
    assert.ok(!r.events.includes("asking"));
  }
});

// user 2026-12-04 13:26Z: "remove this annotation when naming an existing thread, and when attempting to create a
// thread with said existing name, just open the existing thread. and change the checkmark to an arrow"
test("a name that exists with this contact says nothing and makes nothing: Enter opens that thread", async () => {
  const known = [thread(ACME, "release-notes", true), thread(ACME, "billing", false), thread(BOB, "plans", true)];
  const r = draftRow(), hub = core();
  r.type("Release Notes");
  const v = draftView(r.need(), known);
  // the row knows it (its button shows the arrow), says nothing of it, and Enter is on
  assert.deepEqual([v.exists, v.can, v.bad, v.note], [{ thread: "release-notes", key: ACME + "/release-notes", open: true, of: "1@https://hub.invalid" }, true, false, ""]);
  assert.deepEqual(await submitDraft(r.need(), known, hub.create, r.tell, never), { did: "open", key: ACME + "/release-notes" });
  assert.deepEqual(hub.asked, [], "no hub is asked for a name this device already knows");
  assert.equal(r.get(), null, "the draft row goes");

  // a closed one is reopened first, for both sides, and then opens: what shows in the window is open (user
  // 2026-12-04 13:58Z: "the initial reopen after entering the threads name should open it immediately; if its
  // visible on hubchat, its open, if its not open, it isnt visible")
  const c = draftRow(), again = reopener();
  c.type("billing");
  const closed = draftView(c.need(), known);
  assert.deepEqual([closed.exists?.open, closed.note, closed.can], [false, "", true]);
  assert.deepEqual(await submitDraft(c.need(), known, hub.create, c.tell, again.reopen), { did: "open", key: ACME + "/billing" });
  assert.deepEqual(again.asked, [[ACME, "billing", "1@https://hub.invalid"]], "reopened once, as the conversation it is (`of`)");
  assert.deepEqual(c.events.slice(-2), ["asking", "done"], "the row waits while the hub is asked, then goes");
  assert.equal(c.get(), null);
  assert.deepEqual(hub.asked, [], "nothing was made");
  // the hub refuses the reopen: the draft stays with the reason, and nothing opens
  const f = draftRow(), failing = reopener("the hub refused");
  f.type("billing");
  assert.deepEqual(await submitDraft(f.need(), known, hub.create, f.tell, failing.reopen), { did: "refused", reason: "the hub refused" });
  assert.deepEqual([draftView(f.need(), known).note, draftView(f.need(), known).bad, f.need().text], ["the hub refused", true, "billing"]);

  // POSITIVE CONTROL: another contact's thread of that name is not this contact's
  const other = draftRow();
  other.type("plans");
  assert.equal(draftView(other.need(), known).exists, null);
  assert.equal(draftView(other.need(), known).can, true);
  assert.deepEqual(await submitDraft(other.need(), known, hub.create, other.tell, never), { did: "open", key: ACME + "/plans" });
  assert.deepEqual(hub.asked, [[ACME, "plans"]], "POSITIVE CONTROL: a free name asks the hub");
});

test("a hub that already had the name says so: nothing is made, and that thread opens", async () => {
  // this device had not heard of it: the core's answer says `existed`
  for (const open of [true, false]) {
    const r = draftRow(), hub = core((c, n) => ({ thread: thread(c, n, open), existed: true })), again = reopener();
    r.type("release-notes");
    const got = await submitDraft(r.need(), [], hub.create, r.tell, again.reopen);
    assert.deepEqual(hub.asked, [[ACME, "release-notes"]]);
    assert.deepEqual(got, { did: "open", key: ACME + "/release-notes" });
    assert.equal(r.get(), null, "the draft row goes");
    // the one that was there is reopened when it is closed, and only then
    assert.deepEqual(again.asked, open ? [] : [[ACME, "release-notes", "1@https://hub.invalid"]]);
  }
});

test("a refusal keeps the draft with its reason; editing the name clears it and Enter can ask again", async () => {
  const reasons: [unknown, string][] = [
    ["None of your hubs that list this contact is connected.", "None of your hubs that list this contact is connected."],
    [new Error("This contact's hub has no threads yet (it needs Mail hub 2.7.0 or later)."), "This contact's hub has no threads yet (it needs Mail hub 2.7.0 or later)."],
  ];
  for (const [thrown, reason] of reasons) {
    const r = draftRow(), hub = core(() => Promise.reject(thrown));
    r.type("Release notes");
    const got = await submitDraft(r.need(), [], hub.create, r.tell, never);
    assert.deepEqual(got, { did: "refused", reason });
    assert.deepEqual(r.need(), { contact: ACME, text: "Release notes", busy: false, error: reason, exists: null }, "the draft stays, with what was typed");
    const v = draftView(r.need(), []);
    assert.deepEqual([v.note, v.bad, v.can], [reason, true, true]);
    r.tell({ type: "blur" });
    assert.ok(r.get(), "leaving the field keeps it");
    r.type("Release notes 2");
    assert.equal(r.need().error, null);
    const again = core();
    assert.deepEqual(await submitDraft(r.need(), [], again.create, r.tell, never), { did: "open", key: ACME + "/release-notes-2" });
    assert.equal(r.get(), null);
  }
});

test("the rule shows only while what was typed holds something a name cannot have, with the name it will get", () => {
  const note = (text: string) => { const r = draftRow(); r.type(text); const v = draftView(r.need(), []); return [v.name, v.note, v.bad]; };
  const rule = (name: string) => DRAFT_HINT + " It will be named " + name + ".";
  assert.deepEqual(note("Release notes!"), ["release-notes", rule("release-notes"), false]);
  assert.deepEqual(note("Q4 / 2026 -- plan"), ["q4-2026-plan", rule("q4-2026-plan"), false]);
  assert.deepEqual(note("Café déjà vu"), ["cafe-deja-vu", rule("cafe-deja-vu"), false]);
  // typed as the name it gets: nothing is said, and the note goes again once the name is valid
  assert.deepEqual(note("release-notes"), ["release-notes", "", false]);
  assert.deepEqual(note("  release-notes "), ["release-notes", "", false], "spaces around it are not part of it");
  const r = draftRow();
  r.type("release notes");
  assert.equal(draftView(r.need(), []).note, rule("release-notes"), "POSITIVE CONTROL: a space brings the rule");
  r.type("release-notes");
  assert.equal(draftView(r.need(), []).note, "", "and a valid name takes it away");
  // longer than the longest name a hub takes
  assert.deepEqual(note("a".repeat(70)), ["a".repeat(64), rule("a".repeat(64)), false]);
  assert.deepEqual(note("???"), ["", DRAFT_UNUSABLE, true]);
});

test("while a hub is asked the row waits: no edit, no Escape, no second ask", async () => {
  const r = draftRow();
  r.type("release-notes");
  let answer!: (v: { thread: Thread; existed: boolean }) => void;
  const asked: string[] = [];
  const slow = (_c: string, n: string) => { asked.push(n); return new Promise<{ thread: Thread; existed: boolean }>((ok) => { answer = ok; }); };
  const first = submitDraft(r.need(), [], slow, r.tell, never);
  assert.equal(r.need().busy, true);
  assert.deepEqual([draftView(r.need(), []).note, draftView(r.need(), []).can], [DRAFT_ASKING, false]);
  r.type("something else");
  r.tell({ type: "escape" });
  r.tell({ type: "blur" });
  r.tell({ type: "discard" });
  assert.equal(r.need().text, "release-notes", "nothing changed it");
  assert.deepEqual(await submitDraft(r.need(), [], slow, r.tell, never), { did: "nothing" });
  assert.deepEqual(asked, ["release-notes"], "one ask");
  answer({ thread: thread(ACME, "release-notes"), existed: false });
  assert.deepEqual(await first, { did: "open", key: ACME + "/release-notes" });
  assert.equal(r.get(), null);
});

test("an answer for a draft that is gone or was replaced changes nothing", () => {
  const stale: DraftEvent[] = [
    { type: "asking", contact: ACME }, { type: "refused", contact: ACME, reason: "late" },
    { type: "exists", contact: ACME, thread: "x", open: true }, { type: "done", contact: ACME },
  ];
  for (const e of stale) assert.equal(draftReduce(null, e), null, e.type);
  const other: ThreadDraft = { contact: BOB, text: "plans", busy: false, error: null, exists: null };
  for (const e of stale) assert.equal(draftReduce(other, e), other, e.type);
});
