// The chat list with threads (Hubchat 1.6.0; docs/threads.md): what src/lib/threads.ts `chatList` makes of the core's
// chat summaries, the thread catalog, the chat on screen, the folded contacts and the search box. USER 2026-12-03:
// "also make sure a contact's threads are collapsible, and all threads of a given contact are searchable (incl. closed
// ones)".
//   node --test tools/threads-list.test.ts
import test from "node:test";
import assert from "node:assert/strict";
import { DRAFT_NOTE_SCROLLERS, FOLD_KEY, leaveClosedThread, chatList, forwardThreads, isThreadRow, readFolded, setFolded, writeFolded, type ChatFilter, type ListRow } from "../src/lib/threads.ts";
import type { ChatSummary, Message, Thread } from "../src/api";

const ACME = "acme.ann.111111", BOB = "bob.222222", CAROL = "carol.333333", DOCS = "docs.dan.444444";
const NAMES: Record<string, string> = { [ACME]: "Acme", [BOB]: "Bob", [CAROL]: "Carol", [DOCS]: "Docs" };
const AGENTS = new Set([ACME, DOCS]);
const at = (minute: number) => new Date(Date.UTC(2026, 11, 3, 10, minute)).toISOString();

const chat = (peer: string, minute: number, unread = 0, needs_answer = 0): ChatSummary =>
  ({ peer, last: { id: peer + "@" + minute, peer, created_at: at(minute) } as Message, unread, needs_answer });
const thread = (contact: string, name: string, o: Partial<Thread> = {}): Thread => ({
  key: contact + "/" + name, contact, thread: name, open: true, hubs: ["https://hub.invalid"], of: "1@https://hub.invalid", active: false, active_at: null, active_hub: null,
  created_by: null, created_at: at(0), state_by: null, state_at: null, closed_dm: false, ...o });

interface In { chats?: ChatSummary[]; threads?: Thread[]; open?: string | null; folded?: string[]; draft?: string | null; filter?: ChatFilter; q?: string }
const list = (i: In) => chatList({
  chats: i.chats ?? [], threads: i.threads ?? [], open: i.open ?? null, folded: new Set(i.folded ?? []), draft: i.draft ?? null,
  filter: i.filter ?? "all", q: i.q ?? "", name: (a) => NAMES[a] ?? a, agent: (a) => AGENTS.has(a) });
const keys = (rows: ListRow[]) => rows.map((r) => r.peer);
const row = (rows: ListRow[], key: string) => { const r = rows.find((x) => x.peer === key); assert.ok(r, "no row " + key); return r; };

test("a contact's open threads are rows under it, each with its own summary, unread count and waiting question", () => {
  const { rows } = list({
    chats: [chat(ACME + "/billing", 30, 2, 0), chat(ACME, 20, 1, 0), chat(ACME + "/release-notes", 10, 0, 1), chat(BOB, 5)],
    threads: [thread(ACME, "billing"), thread(ACME, "release-notes")],
  });
  assert.deepEqual(keys(rows), [ACME, ACME + "/billing", ACME + "/release-notes", BOB]);
  assert.deepEqual(rows.map(isThreadRow), [false, true, true, false], "which rows are indented under their contact");
  // the contact's row counts its main conversation; each thread counts itself
  assert.deepEqual([row(rows, ACME).unread, row(rows, ACME).needs_answer], [1, 0]);
  assert.deepEqual([row(rows, ACME + "/billing").unread, row(rows, ACME + "/billing").needs_answer], [2, 0]);
  assert.deepEqual([row(rows, ACME + "/release-notes").unread, row(rows, ACME + "/release-notes").needs_answer], [0, 1]);
  assert.equal(row(rows, ACME + "/billing").last?.id, ACME + "/billing@30", "its own last message");
  assert.equal(row(rows, ACME + "/billing").thread?.thread, "billing", "what the hubs say of it rides on the row");
  assert.equal(row(rows, ACME + "/billing").closed, false);
  // a contact without threads is the row it always was: no fold arrow
  assert.equal(row(rows, BOB).fold, undefined);
  assert.deepEqual(row(rows, ACME).fold, { folded: false, hidden: 0 });
});

test("a contact with only threads still shows, its own row saying nothing yet", () => {
  const { rows } = list({ chats: [chat(ACME + "/billing", 30, 1)], threads: [thread(ACME, "billing")] });
  assert.deepEqual(keys(rows), [ACME, ACME + "/billing"]);
  assert.equal(row(rows, ACME).last, null, "no main-conversation message: the row reads No messages yet");
  assert.equal(row(rows, ACME).unread, 0);
  // a thread with no message here yet shows under a contact the list has
  const empty = list({ chats: [chat(BOB, 5)], threads: [thread(BOB, "plans")] }).rows;
  assert.deepEqual(keys(empty), [BOB, BOB + "/plans"]);
  assert.equal(row(empty, BOB + "/plans").last, null);
});

test("folding hides only quiet threads: unread mail, a waiting question and the chat on screen stay", () => {
  const input: In = {
    chats: [chat(ACME, 50), chat(ACME + "/quiet", 40), chat(ACME + "/unread", 30, 3), chat(ACME + "/asks", 20, 0, 1), chat(ACME + "/open", 10), chat(BOB, 1)],
    threads: [thread(ACME, "quiet"), thread(ACME, "unread"), thread(ACME, "asks"), thread(ACME, "open"), thread(ACME, "empty"), thread(BOB, "side")],
    open: ACME + "/open",
  };
  const unfolded = list(input).rows;
  assert.deepEqual(keys(unfolded), [ACME, ACME + "/quiet", ACME + "/unread", ACME + "/asks", ACME + "/open", ACME + "/empty", BOB, BOB + "/side"]);
  assert.deepEqual(row(unfolded, ACME).fold, { folded: false, hidden: 0 });
  const folded = list({ ...input, folded: [ACME] }).rows;
  assert.deepEqual(keys(folded), [ACME, ACME + "/unread", ACME + "/asks", ACME + "/open", BOB, BOB + "/side"], "the quiet thread and the empty one are hidden, nothing else");
  assert.deepEqual(row(folded, ACME).fold, { folded: true, hidden: 2 }, "the arrow says how many it hides");
  assert.deepEqual(row(folded, BOB).fold, { folded: false, hidden: 0 }, "folding is per contact");
  // the chat on screen stays only while it is on screen
  const elsewhere = list({ ...input, folded: [ACME], open: BOB }).rows;
  assert.deepEqual(keys(elsewhere), [ACME, ACME + "/unread", ACME + "/asks", BOB, BOB + "/side"]);
  assert.deepEqual(row(elsewhere, ACME).fold, { folded: true, hidden: 3 });
  // every thread quiet and folded: the contact's row alone, still with its arrow
  const all = list({ chats: [chat(BOB, 1), chat(BOB + "/side", 2)], threads: [thread(BOB, "side")], folded: [BOB] }).rows;
  assert.deepEqual(keys(all), [BOB]);
  assert.deepEqual(row(all, BOB).fold, { folded: true, hidden: 1 });
});

test("contacts are ordered by their newest activity in any thread; a contact's threads by theirs", () => {
  const { rows } = list({
    chats: [chat(BOB, 40), chat(ACME + "/late", 30), chat(CAROL, 25), chat(ACME + "/early", 20), chat(ACME, 10)],
    threads: [thread(ACME, "late"), thread(ACME, "early"), thread(ACME, "made-22", { created_at: at(22) }), thread(ACME, "made-35", { created_at: at(35) })],
  });
  // a thread with no message yet goes by when it was made; Acme's newest activity is that thread made at :35
  assert.deepEqual(keys(rows), [BOB, ACME, ACME + "/made-35", ACME + "/late", ACME + "/made-22", ACME + "/early", CAROL]);
  // a thread's message newer than everything moves its contact to the top, hidden by folding or not
  const top = list({ chats: [chat(ACME + "/late", 60), chat(BOB, 40), chat(ACME, 10)], threads: [thread(ACME, "late")], folded: [ACME] }).rows;
  assert.deepEqual(keys(top), [ACME, BOB]);
  // equal times keep the core's order, then the address
  const tie = list({ chats: [chat(CAROL, 5), chat(BOB, 5)] }).rows;
  assert.deepEqual(keys(tie), [CAROL, BOB]);
  // a chat opened before its first message leads the list, as a new chat always did
  const fresh = list({ chats: [chat(BOB, 40)], open: CAROL }).rows;
  assert.deepEqual(keys(fresh), [CAROL, BOB]);
  assert.equal(row(fresh, CAROL).last, null);
});

// user 2026-12-04 13:44Z (alpha.1): "closed threads should just disappear"; "a thread should only be visible in
// hubchat if its open"
test("a closed thread has no row: not with unread mail, not on screen, and it is not counted on its contact", () => {
  const closed = (name: string) => thread(ACME, name, { open: false });
  const input: In = {
    chats: [chat(ACME, 50, 1), chat(ACME + "/live", 45, 2, 1), chat(ACME + "/done", 40), chat(ACME + "/done-unread", 30, 1), chat(ACME + "/done-asks", 20, 0, 2), chat(ACME + "/gone", 15), chat(ACME + "/gone-unread", 12, 4)],
    threads: [thread(ACME, "live"), closed("done"), closed("done-unread"), closed("done-asks"), closed("never-used")],
  };
  const { rows } = list(input);
  assert.deepEqual(keys(rows), [ACME, ACME + "/live"], "POSITIVE CONTROL: the open thread is there; no closed one, and none a hub no longer holds");
  // not while it is the chat on screen either
  assert.deepEqual(keys(list({ ...input, open: ACME + "/done" }).rows), [ACME, ACME + "/live"]);
  assert.deepEqual(keys(list({ ...input, open: ACME + "/gone-unread" }).rows), [ACME, ACME + "/live"]);
  // what is in them is not counted on the contact: the badge counts what the list shows
  assert.deepEqual(row(rows, ACME).all, { unread: 3, needs_answer: 1 });
  // a contact whose only chat is a closed thread's is not brought into the list by it
  assert.deepEqual(keys(list({ chats: [chat(BOB, 10), chat(CAROL + "/archive", 5, 2)], threads: [thread(CAROL, "archive", { open: false })] }).rows), [BOB]);
  // reopened: it is back
  assert.deepEqual(keys(list({ ...input, threads: [thread(ACME, "live"), thread(ACME, "done-unread")] }).rows), [ACME, ACME + "/live", ACME + "/done-unread"]);
});

test("the search finds a contact's open threads by name: folded ones and ones with no message here; never a closed one", () => {
  const input: In = {
    chats: [chat(ACME, 50), chat(ACME + "/release-notes", 40), chat(ACME + "/billing", 30), chat(BOB, 20), chat(BOB + "/release-party", 10)],
    threads: [
      thread(ACME, "release-notes", { open: false }), thread(ACME, "billing"), thread(ACME, "release-plan"),
      thread(BOB, "release-party"), thread(BOB, "lunch"),
      // a contact the list does not have: its DM was closed on this device
      thread(CAROL, "release-check", { closed_dm: true }), thread(CAROL, "release-old", { open: false, closed_dm: true }),
    ],
    folded: [BOB],
  };
  // nothing searched: the closed and the folded ones are not there, nor Carol
  assert.deepEqual(keys(list(input).rows), [ACME, ACME + "/billing", ACME + "/release-plan", BOB]);
  const { rows } = list({ ...input, q: "release" });
  assert.deepEqual(keys(rows), [ACME, ACME + "/release-plan", BOB, BOB + "/release-party", CAROL, CAROL + "/release-check"], "no closed thread is found, whoever its contact");
  assert.equal(row(rows, ACME + "/release-plan").last, null, "found with none of its messages here");
  assert.equal(row(rows, BOB + "/release-party").closed, false, "found though its contact is folded");
  assert.equal(row(rows, CAROL).last, null, "its contact's row comes with it");
  // typed as words: matched as the name they would become
  assert.deepEqual(keys(list({ ...input, q: "Release Plan" }).rows), [ACME, ACME + "/release-plan"]);
  assert.deepEqual(keys(list({ ...input, q: "Release Notes" }).rows), [], "the closed thread of that name is not found");
  assert.deepEqual(keys(list({ ...input, q: "  LUNCH " }).rows), [BOB, BOB + "/lunch"]);
  // a contact found by its own name keeps the rows it has unsearched; another contact's thread names still match
  assert.deepEqual(keys(list({ ...input, q: "acme" }).rows), [ACME, ACME + "/billing", ACME + "/release-plan"]);
  assert.deepEqual(keys(list({ ...input, q: "nothing-like-it" }).rows), []);
  // a thread no hub holds any more is not found by its name
  assert.deepEqual(keys(list({ chats: [chat(ACME, 50), chat(ACME + "/old-plans", 5)], q: "plans" }).rows), []);
});

test("All, Agents and People go by the contact, and the chips count contacts", () => {
  const input: In = {
    chats: [chat(ACME, 50), chat(ACME + "/billing", 40), chat(BOB, 30), chat(BOB + "/plans", 20), chat(DOCS + "/guide", 10)],
    threads: [thread(ACME, "billing"), thread(BOB, "plans"), thread(DOCS, "guide"), thread(CAROL, "plans", { closed_dm: true })],
  };
  assert.deepEqual(keys(list({ ...input, filter: "agents" }).rows), [ACME, ACME + "/billing", DOCS, DOCS + "/guide"]);
  assert.deepEqual(keys(list({ ...input, filter: "people" }).rows), [BOB, BOB + "/plans"]);
  // one per contact, whatever its threads, the filter and the search
  for (const o of [{}, { filter: "people" as const }, { q: "plans" }]) assert.deepEqual(list({ ...input, ...o }).counts, { all: 3, agents: 2, people: 1, systems: 0, other: 0, feeds: 0 });
  // a thread found by name follows its contact's kind too
  assert.deepEqual(keys(list({ ...input, q: "plans", filter: "people" }).rows), [BOB, BOB + "/plans", CAROL, CAROL + "/plans"]);
  assert.deepEqual(keys(list({ ...input, q: "plans", filter: "agents" }).rows), []);
});

test("the collapsed list is one row per contact, and its badge counts every message once", () => {
  const { rows } = list({
    chats: [chat(ACME, 50, 2, 1), chat(ACME + "/billing", 40, 3, 0), chat(ACME + "/closed", 30, 1, 1), chat(ACME + "/quiet", 20), chat(BOB, 10, 4), chat(CAROL + "/plans", 5, 7)],
    threads: [thread(ACME, "billing"), thread(ACME, "closed", { open: false }), thread(ACME, "quiet"), thread(CAROL, "plans")],
    folded: [ACME],
  });
  const rail = rows.filter((r) => !isThreadRow(r));
  assert.deepEqual(keys(rail), [ACME, BOB, CAROL]);
  assert.deepEqual(row(rail, ACME).all, { unread: 5, needs_answer: 1 }, "main conversation and every open thread, shown or folded away; a closed thread's are left out");
  assert.equal(row(rail, ACME).unread, 2, "the row itself still counts the main conversation only");
  assert.deepEqual(row(rail, BOB).all, { unread: 4, needs_answer: 0 });
  assert.deepEqual(row(rail, CAROL).all, { unread: 7, needs_answer: 0 }, "a contact with only a thread");
  // the sum over the contacts is the sum over the chats that have a row: nothing counted twice
  assert.equal(rail.reduce((n, r) => n + (r.all?.unread ?? 0), 0), 2 + 3 + 0 + 4 + 7);
});

test("a new open thread shows with its contact even when no message was ever exchanged with them", () => {
  // someone just made the thread (review 2026-12-04, finding 4): the core lists no chat with that contact, and the
  // catalog names the open thread. Both sides see it at once, on a fresh device too
  const input: In = { chats: [chat(BOB, 10)], threads: [thread(CAROL, "plans"), thread(CAROL, "archive", { open: false })] };
  const { rows, counts } = list(input);
  assert.deepEqual(keys(rows), [BOB, CAROL, CAROL + "/plans"], "the contact's row and its open thread; a closed thread with nothing in it stays out");
  assert.deepEqual(counts, { all: 2, agents: 0, people: 2, systems: 0, other: 0, feeds: 0 });
  assert.deepEqual([row(rows, CAROL).unread, row(rows, CAROL + "/plans").thread?.thread], [0, "plans"]);
  // folded, the quiet thread hides and the contact stays
  assert.deepEqual(keys(list({ ...input, folded: [CAROL] }).rows), [BOB, CAROL]);
  // a contact with only a closed thread and no chat is not brought into the list by it
  assert.deepEqual(keys(list({ chats: [chat(BOB, 10)], threads: [thread(CAROL, "archive", { open: false })] }).rows), [BOB]);
});

test("what is left of a removed thread always stays in the list: it holds text that was never sent", () => {
  // the core keeps a removed thread's unsent messages and draft under `<name>~<n>`; no hub lists it
  const { rows } = list({ chats: [chat(BOB, 10), chat(CAROL + "/plans~1", 12)], threads: [thread(CAROL, "plans")] });
  assert.deepEqual(keys(rows), [CAROL, CAROL + "/plans~1", CAROL + "/plans", BOB]);
  assert.equal(row(rows, CAROL + "/plans~1").thread, null, "no hub names it");
  assert.equal(row(rows, CAROL + "/plans~1").closed, true);
  assert.deepEqual(keys(list({ chats: [chat(BOB, 10), chat(CAROL + "/plans~1", 12)], folded: [CAROL] }).rows), [CAROL, CAROL + "/plans~1", BOB], "folding hides quiet threads; this one stays");
});

test("a contact whose DM was closed here stays out of the list with its threads until it is opened or searched for", () => {
  // Close DM hides a contact and its threads on this device: the core then lists none of its chats, and the
  // catalog says so on each of its threads (`closed_dm`)
  const input: In = { chats: [chat(BOB, 10)], threads: [thread(CAROL, "plans", { closed_dm: true }), thread(CAROL, "archive", { open: false, closed_dm: true })] };
  assert.deepEqual(keys(list(input).rows), [BOB]);
  assert.deepEqual(list(input).counts, { all: 1, agents: 0, people: 1, systems: 0, other: 0, feeds: 0 });
  // opened (an explicit open brings a closed DM back): its row and its open threads, placed by when the open one was made
  assert.deepEqual(keys(list({ ...input, open: CAROL }).rows), [BOB, CAROL, CAROL + "/plans"]);
  assert.deepEqual(keys(list({ ...input, open: CAROL + "/archive" }).rows), [BOB, CAROL, CAROL + "/plans"], "its closed thread on screen brings the contact, not a row for the thread");
  assert.deepEqual(keys(list({ ...input, q: "archive" }).rows), [], "a closed thread is not found");
  assert.deepEqual(keys(list({ ...input, q: "plans" }).rows), [CAROL, CAROL + "/plans"], "POSITIVE CONTROL: its open thread is");
});

test("the contact a draft row is under shows whatever the filter and the search say", () => {
  const input: In = { chats: [chat(BOB, 10), chat(ACME, 5), chat(ACME + "/billing", 4)], threads: [thread(ACME, "billing")] };
  assert.deepEqual(keys(list({ ...input, filter: "people", draft: ACME }).rows), [BOB, ACME, ACME + "/billing"]);
  assert.deepEqual(keys(list({ ...input, q: "bob", draft: ACME }).rows), [BOB, ACME, ACME + "/billing"]);
  // a contact with nothing here yet: its row is made for the draft, and leads
  const fresh = list({ ...input, draft: CAROL });
  assert.deepEqual(keys(fresh.rows), [CAROL, BOB, ACME, ACME + "/billing"]);
  assert.equal(row(fresh.rows, CAROL).last, null);
  assert.deepEqual(fresh.counts, { all: 3, agents: 1, people: 2, systems: 0, other: 0, feeds: 0 });
});

test("a plain chat summary is still a row: nothing about threads is needed to draw it", () => {
  const { rows } = list({ chats: [chat(BOB, 10, 2, 1)] });
  assert.deepEqual(keys(rows), [BOB]);
  const r = rows[0];
  assert.deepEqual([r.peer, r.unread, r.needs_answer, r.last?.id, r.thread, r.closed, r.fold], [BOB, 2, 1, BOB + "@10", undefined, undefined, undefined]);
  assert.deepEqual(r.all, { unread: 2, needs_answer: 1 });
  // summaries from before question counts (no needs_answer) add up as none
  const old = list({ chats: [{ peer: BOB, last: { id: "m", peer: BOB, created_at: at(1) } as Message, unread: 1 } as ChatSummary, chat(BOB + "/plans", 2, 2)], threads: [thread(BOB, "plans")] }).rows;
  assert.deepEqual(row(old, BOB).all, { unread: 3, needs_answer: 0 });
});

test("which contacts are folded is kept as a list of addresses, and anything else is none", () => {
  assert.equal(FOLD_KEY, "hubchat.threads.folded");
  assert.deepEqual([...readFolded(null)], []);
  assert.deepEqual([...readFolded("")], []);
  assert.deepEqual([...readFolded("not json")], []);
  assert.deepEqual([...readFolded('{"a":1}')], []);
  assert.deepEqual([...readFolded('["' + ACME + '", 7, "", null, "' + BOB + '"]')], [ACME, BOB]);
  const none = readFolded("[]");
  const one = setFolded(none, ACME, true);
  assert.deepEqual([...one], [ACME]);
  assert.equal(setFolded(one, ACME, true), one, "nothing changed: the same set");
  assert.equal(setFolded(none, ACME, false), none);
  const two = setFolded(one, BOB, true);
  assert.equal(writeFolded(two), JSON.stringify([ACME, BOB]));
  assert.deepEqual([...readFolded(writeFolded(two))].sort(), [ACME, BOB]);
  assert.deepEqual([...setFolded(two, ACME, false)], [BOB]);
  assert.deepEqual([...none], [], "the set given is never changed");
});

test("Forward to offers a contact's open threads, and a search names them as the list's does", () => {
  const threads = [thread(BOB, "plans"), thread(BOB, "archive", { open: false }), thread(BOB, "release-notes"), thread(CAROL, "plans"), thread(BOB, "old~1")];
  const names = (q: string) => forwardThreads(BOB, threads, q.toLowerCase()).map((t) => t.thread);
  assert.deepEqual(names(""), ["plans", "release-notes"], "open ones by name: no closed one, nothing left of a removed one, no other contact's");
  assert.deepEqual(names("release notes"), ["release-notes"]);
  assert.deepEqual(names("zzz"), []);
});

// Review 2026-12-04 (@threads-neon HC-A2-6, High): on Android a closed thread gave way to its contact's main
// conversation by OPENING it, which put it on top of the closed thread. Back returned to the closed thread, which
// opened the main conversation again: two Back taps measured, both held in the main conversation.
test("a closed thread leaves a screen stack by giving up its place, never by going under another screen", () => {
  type Scr = { s: string; p?: string };
  const THREAD = ACME + "/billing", main: Scr = { s: "conv", p: ACME };
  // from the chat list: the thread's screen becomes the main conversation's, and Back goes to the list
  assert.deepEqual(leaveClosedThread<Scr>([{ s: "chats" }, { s: "conv", p: THREAD }], THREAD, main),
    { did: "replace", stack: [{ s: "chats" }, { s: "conv", p: ACME }] });
  // a link in another contact's chat opened it: Back goes to that chat
  assert.deepEqual(leaveClosedThread<Scr>([{ s: "chats" }, { s: "conv", p: BOB }, { s: "conv", p: THREAD }], THREAD, main),
    { did: "replace", stack: [{ s: "chats" }, { s: "conv", p: BOB }, { s: "conv", p: ACME }] });
  // a link in the contact's own main conversation opened it: that conversation is not shown twice
  assert.deepEqual(leaveClosedThread<Scr>([{ s: "chats" }, { s: "conv", p: ACME }, { s: "conv", p: THREAD }], THREAD, main), { did: "back" });
  // THE LOOP: whichever way it left, the closed thread is in no stack that results, so Back cannot return to it
  for (const stack of [[{ s: "chats" }, { s: "conv", p: THREAD }], [{ s: "chats" }, { s: "conv", p: BOB }, { s: "conv", p: THREAD }]] as Scr[][]) {
    const how = leaveClosedThread<Scr>(stack, THREAD, main);
    assert.equal(how.did, "replace");
    if (how.did === "replace") {
      assert.equal(how.stack.length, stack.length, "nothing is put on top");
      assert.ok(!how.stack.some((f) => f.p === THREAD));
    }
  }
  // POSITIVE CONTROL for "none": the thread was left meanwhile (another screen is on top, or another thread)
  assert.deepEqual(leaveClosedThread<Scr>([{ s: "chats" }, { s: "conv", p: THREAD }, { s: "info", p: THREAD }], THREAD, main), { did: "none" });
  assert.deepEqual(leaveClosedThread<Scr>([{ s: "chats" }, { s: "conv", p: ACME + "/other" }], THREAD, main), { did: "none" });
  assert.deepEqual(leaveClosedThread<Scr>([{ s: "chats" }], THREAD, main), { did: "none" });
});

// HC-A2-5 (Medium): the draft row's note looks for the box that scrolls its list to know whether it would be cut
// off. Android's list scrolls in `.scr-body`, which the search did not name.
test("the draft note finds the list's scroll box in every window, Android's too", () => {
  assert.deepEqual(DRAFT_NOTE_SCROLLERS.split(", "), [".clist", ".scroll", ".scr-body"]);
});

test("uncertain unread totals follow only the contributing open rows", () => {
  const billing = { ...chat(ACME + "/billing", 2, 2), unread_coverage: "provisional" as const };
  const { rows } = list({ chats: [chat(ACME, 1, 1), billing], threads: [thread(ACME, "billing")] });
  assert.equal(row(rows, ACME).unread_coverage, undefined);
  assert.equal(row(rows, ACME).all?.unread_coverage, "provisional");
  assert.equal(row(rows, ACME + "/billing").unread_coverage, "provisional");
  const partial = list({ chats: [{ ...chat(ACME, 1, 1), unread_coverage: "incomplete" }, billing], threads: [thread(ACME, "billing")] });
  assert.equal(row(partial.rows, ACME).all?.unread_coverage, "incomplete");
});
