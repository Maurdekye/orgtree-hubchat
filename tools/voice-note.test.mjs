// Voice notes and the message box (user 2026-12-23 m962149d94626, m5616ad18fda5; docs/voice-notes.md): the real
// Conversation in jsdom, with a recorder that needs no microphone. The button goes while there is text, a voice note
// takes the chosen replies and answers along and clears them, and it answers a question instead of skipping it.
import test from "node:test";
import assert from "node:assert/strict";
import { act, createRoot, done, document, h, src, window } from "./dom-harness.mjs";

const { api } = src("api.ts");
const store = src("lib/store.ts");
const answers = src("lib/answers.ts");
const voice = src("lib/voice.ts");
const { cardStates, answerNotes } = src("lib/questions.ts");
const { PlatformCtx } = src("components/ui.tsx");
const { Conversation } = src("components/Conversation.tsx");

window.HTMLMediaElement.prototype.pause = window.HTMLMediaElement.prototype.load = function () {};
globalThis.URL.createObjectURL = () => "blob:clip"; globalThis.URL.revokeObjectURL = () => {};
// a recording that ends when it is told to
voice.recordVoice = (_limit, started, finish) => { started(); return { stop: () => finish({ blob: new Blob(["sound"]), name: "voice-note-1766484000000.webm", seconds: 2 }), dispose() {} }; };

const HUB = "https://fixture.invalid", ME = "me.123456", ORG = "org.a1b2c3", BOB = "bob.b2c3d4";
const at = (n) => `2026-12-23T08:0${n}:00.000Z`;
const message = (id, n, more = {}) => ({ id, peer: ORG, outgoing: false, hub: HUB, hubs: [HUB], body: "Message " + id, kind: null, reply_to: null, sent_at: at(n), received_at: at(n), created_at: at(n),
  state: "received", fetched_at: null, delivered_at: null, read_at: null, error: null, seen: true, attachments: [], reactions: [], ...more });
const card = (id, n) => message(id, n, { kind: "question", question: { options: ["Beta", "Stable"], multiple: false } });
const chats = { [ORG]: [message("m1", 1), card("q1", 2), card("q2", 3)], [BOB]: [message("b1", 1, { peer: BOB })] };
let drafts = {}, saved = {}, sent = [], fail = null, hold = null;
const contact = (address, username) => ({ address, kind: "person", org_name: "", username, blurb: "", online: true, last_seen: null, hubs: [HUB] });
Object.assign(api, {
  state: async () => ({ me: { id: "me", address: ME, name: "Me", about: "" }, hubs: [{ url: HUB, name: "Studio", state: "connected", features: [], version: "2.12.0", enabled: true, max_attachment_bytes: 1e6 }], platform: "desktop", recovery_saved: true }),
  chats: async () => [], threads: async () => [], feeds: async () => [], directory: async () => [contact(ORG, "Ann"), contact(BOB, "Bob")],
  transfers: async () => ({ rows: [], next: null }), onEvent: async () => () => {}, draft: async (p) => saved[p] ?? "", setDraft: async (p, t) => { saved[p] = t; },
  draftAnswers: async (p) => drafts[p] ?? { replies: [], picks: {} }, setDraftAnswers: async (p, d) => { drafts[p] = d; },
  cardAnswers: async (p, ids) => (chats[p] ?? []).filter((m) => ids.includes(m.id)), setupStatus: async () => null, sendRoute: async () => ({ pinned: null, automatic: HUB, next: HUB, hubs: [{ url: HUB, ok: true }] }),
  loadOlder: async () => ({ added: 0, more: [], unreachable: [] }), chat: async (p) => chats[p] ?? [], message: async () => null, replies: async () => [], markRead: async () => {}, uiState: async () => {}, picture: async () => null, localOrgtreeOrgs: async () => [], orgtreeLinks: async () => false,
  savePasted: async (name) => { if (hold) await hold; return "saved/" + name; }, send: async (m) => { if (fail) throw fail; sent.push(m); }, typing: async () => {},
});
const root = createRoot(document.getElementById("root"));
const wait = (ms = 30) => act(async () => { await new Promise((r) => setTimeout(r, ms)); });
await act(async () => { await store.startStore(); await store.refreshAll(); });
const show = async (peer, platform = "desktop") => {
  await act(async () => { root.render(h(PlatformCtx.Provider, { value: platform }, h(Conversation, { key: peer + platform, peer, onInfo() {}, onOpenAddr() {} }))); });
  await wait(80);
};
const by = (label) => document.querySelector(`[aria-label="${label}"]`);
const click = async (label) => { const b = by(label); assert.ok(b && !b.disabled, "can press " + label); await act(async () => { b.dispatchEvent(new window.MouseEvent("click", { bubbles: true, cancelable: true, detail: 0 })); }); await wait(); };
const type = (text) => act(async () => { const t = document.querySelector(".composer textarea"); Object.getOwnPropertyDescriptor(window.HTMLTextAreaElement.prototype, "value").set.call(t, text); t.dispatchEvent(new window.Event("input", { bubbles: true })); });
const altR = async () => { await act(async () => { document.body.dispatchEvent(new window.KeyboardEvent("keydown", { key: "r", code: "KeyR", altKey: true, bubbles: true, cancelable: true })); }); await wait(); };
const record = async () => { await click("Record voice note"); await click("Stop recording"); assert.ok(by("Send voice note"), "a preview"); };
const shown = () => { const v = document.querySelector(".voice"); return !v.hidden && !!by("Record voice note"); };
// jsdom has no layout: what is not hidden has a box (the shortcut asks for one)
window.HTMLElement.prototype.getClientRects = function () { return this.closest("[hidden]") ? [] : [{}]; };

test.beforeEach(async () => {
  await act(async () => { root.render(null); });
  answers.forgetDraftAnswers(); voice.unsent.clear();
  drafts = {}; saved = {}; sent = []; fail = hold = null;
});
test.after(async () => { await act(async () => { root.unmount(); }); done(); });

for (const platform of ["desktop", "android"]) {
  test(`${platform}: the button goes while the message box has text`, async () => {
    await show(ORG, platform);
    assert.ok(shown());
    await type("  ");
    assert.ok(shown(), "blanks are no text");
    await type("Hi");
    assert.equal(shown(), false);
    await altR();
    assert.equal(by("Stop recording"), null, "and its shortcut does nothing");
    await type("");
    assert.ok(shown());
    await altR();
    assert.ok(by("Stop recording"), "the shortcut works again");
    // text that comes later doesn't take a recording away
    await type("Hi");
    assert.ok(by("Stop recording"));
    await click("Stop recording");
    assert.ok(by("Send voice note"));
  });
}

test("a voice note takes the replies and answers along and clears them", async () => {
  drafts[ORG] = { replies: ["m1"], picks: { q1: ["Beta"] } };
  await show(ORG);
  assert.ok(document.querySelector(".replybar"));
  await record();
  await click("Send voice note");
  assert.equal(sent.length, 1);
  assert.deepEqual([sent[0].reply_to, sent[0].replies, sent[0].answers], ["m1", ["m1", "q1"], [{ question: "q1", picked: ["Beta"] }]]);
  assert.deepEqual([sent[0].body, sent[0].kind, sent[0].attachments[0].name], ["", null, "voice-note-1766484000000.webm"]);
  assert.equal(document.querySelector(".replybar"), null, "the reply bar goes");
  assert.deepEqual([drafts[ORG].replies, drafts[ORG].picks], [[], {}]);
  await record();
  await click("Send voice note");
  assert.deepEqual([sent[1].reply_to, sent[1].replies, sent[1].answers], [null, undefined, undefined], "the next one answers nothing");
});

test("a voice note that isn't queued keeps the reply for the next try", async () => {
  drafts[ORG] = { replies: ["m1"], picks: {} };
  await show(ORG);
  await record();
  fail = new Error("The outbox is full.");
  await click("Send voice note");
  assert.match(document.querySelector(".voice-error").textContent, /outbox is full/);
  assert.ok(document.querySelector(".replybar"));
  fail = null;
  await click("Send voice note");
  assert.equal(sent[0].reply_to, "m1");
  assert.equal(document.querySelector(".replybar"), null);
});

test("another chat opened meanwhile: the reply stays with the chat it was chosen in", async () => {
  drafts = { [ORG]: { replies: ["m1"], picks: {} }, [BOB]: { replies: ["b1"], picks: {} } };
  await show(ORG);
  await click("Record voice note");
  await show(BOB);
  assert.equal(by("Send voice note"), null, "the recording isn't here");
  await show(ORG);
  assert.ok(by("Send voice note"), "it waits in its chat");
  // the other chat is opened again while this one is being saved
  let go; hold = new Promise((r) => { go = r; });
  await click("Send voice note");
  await show(BOB);
  go(); await wait(60);
  assert.deepEqual([sent[0].peer, sent[0].reply_to], [ORG, "m1"]);
  assert.deepEqual([drafts[ORG].replies, drafts[BOB].replies], [[], ["b1"]], "only its own chat's reply is used up");
  assert.ok(document.querySelector(".replybar"));
});

test("a voice note answers a question, another file without text skips it", () => {
  const reply = (name) => message("r", 4, { outgoing: true, reply_to: "q1", body: "", received_at: null, state: "sent", attachments: [{ local_id: "a", name, bytes: 5 }] });
  for (const [name, st] of [["voice-note-1766484000000.webm", "answered"], ["voice-note-1766484000000.m4a", "answered"], ["song.ogg", "skipped"], ["voice-note-mine.ogg", "skipped"]]) {
    const msgs = [card("q1", 2), reply(name)], states = cardStates(msgs);
    assert.equal(states.get("q1").st, st, name);
    assert.equal(answerNotes(msgs, states).get("r")[0].skipped, st === "skipped", name);
  }
});
