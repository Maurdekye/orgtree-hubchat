// A voice note shows only its player (user 2026-12-31 mb4a23d9c2440; docs/voice-notes.md): no file card, the download in
// the menu, and a line only while a transfer needs one. In jsdom, with the real MessageView and its menus.
import test from "node:test";
import assert from "node:assert/strict";
import { act, createRoot, document, done, h, src, window, PointerEvent } from "./dom-harness.mjs";

// a page where everything is on screen, and a browser that plays what the test says
let plays = true;
globalThis.IntersectionObserver = window.IntersectionObserver = class { constructor(f) { this.f = f; } observe(el) { queueMicrotask(() => this.f([{ target: el, isIntersecting: true }])); } unobserve() {} disconnect() {} };
Object.assign(window.HTMLMediaElement.prototype, { canPlayType: () => (plays ? "maybe" : ""), pause() {}, load() {} });
let urls = 0; const revoked = [];
globalThis.URL.createObjectURL = () => "blob:sound" + ++urls; globalThis.URL.revokeObjectURL = (u) => { revoked.push(u); };

const { api } = src("api.ts");
const { mockApi } = src("lib/mock.ts");
const store = src("lib/store.ts");
const { closeMenu, menuIsOpen } = src("lib/ctxmenu.ts");
const { CtxMenu } = src("components/CtxMenu.tsx");
const { PlatformCtx, Toasts } = src("components/ui.tsx");
const { MessageView } = src("components/MessageView.tsx");

const VOICE = "voice-note-1766484000000.m4a", KIM = "kim.abcdef";
let calls = [], bytesOf = async () => new Uint8Array([1, 2]).buffer, src_ = (m, a) => "hcmedia://" + m + "/" + a;
Object.assign(api, mockApi, {
  state: async () => ({ me: { id: "me", address: "alex.3be2c9", name: "Alex", about: "" }, hubs: [], platform: "desktop", recovery_saved: true }),
  chats: async () => [], threads: async () => [], feeds: async () => [], setupStatus: async () => null, onEvent: async () => () => {}, directory: async () => [],
  mediaUrl: (m, a) => src_(m, a), attachmentPreview: async (m, a) => { calls.push(["bytes", a]); return bytesOf(); },
  download: async (_m, a) => { calls.push(["download", a]); }, retry: async (m) => { calls.push(["retry", m]); }, cancelTransfer: async (a) => { calls.push(["cancel", a]); },
  removeAttachment: async (_m, a) => { calls.push(["remove", a]); },
});
const root = createRoot(document.getElementById("root"));
const wait = (ms = 20) => act(async () => { await new Promise((r) => setTimeout(r, ms)); });
let n = 0;
const show = async (file = {}, { platform = "desktop", id = "v" + ++n, m: more = {}, others = [] } = {}) => {
  const a = { local_id: id, hub_id: id, name: VOICE, bytes: 23000, source: null, local_path: null, state: "remote", error: null, download: null, ...file };
  const m = { id: "m" + id, peer: KIM, outgoing: false, hub: "https://fixture.invalid", kind: null, reply_to: null, body: "", state: "received", error: null, seen: true, created_at: "2026-12-28T10:00:00Z", sent_at: null, received_at: null, fetched_at: null, delivered_at: null, read_at: null, attachments: [a, ...others], ...more };
  const act_ = (k) => (x) => { calls.push([k, x.id]); };
  await act(async () => { root.render(h(PlatformCtx.Provider, { value: platform },
    h(MessageView, { key: id, m, first: true, peerName: "Kim", peerKind: "person", quoted: undefined, hover: false, onReply: act_("reply"), onSelect: act_("select"), onDelete() {}, onJump() {}, onOpenAddr() {} }), h(CtxMenu), h(Toasts))); });
  await wait();
  return { id, a, m };
};
const player = () => document.querySelector(".voice-player"), card = () => document.querySelector(".att-file"), line = () => document.querySelector(".voice-state");
const labels = () => [...document.querySelectorAll("[role=menu] .mi")].map((b) => b.textContent.trim()).filter(Boolean);
const tap = async (el) => { assert.ok(el, "something to press"); await act(async () => { el.dispatchEvent(new window.MouseEvent("click", { bubbles: true, cancelable: true })); }); await wait(); };
const item = (label) => [...document.querySelectorAll("[role=menu] .mi")].find((b) => b.textContent.trim() === label);
const rightClick = async (el) => { await act(async () => { el.dispatchEvent(new window.MouseEvent("contextmenu", { bubbles: true, cancelable: true, clientX: 9, clientY: 9 })); }); await wait(); };
const hold = async (el, pointerType = "touch") => {
  await act(async () => { el.dispatchEvent(new PointerEvent("pointerdown", { bubbles: true, cancelable: true, clientX: 9, clientY: 9, pointerType })); });
  await wait(500);
  await act(async () => { el.dispatchEvent(new PointerEvent("pointerup", { bubbles: true, cancelable: true, clientX: 9, clientY: 9, pointerType })); el.dispatchEvent(new window.MouseEvent("click", { bubbles: true, cancelable: true })); });
  await wait();
};
const wave = () => document.querySelector('[aria-label="Seek voice note"]'), play = () => document.querySelector('[aria-label="Play voice note"]');

test.before(async () => { await act(async () => { await store.startStore(); }); });
test.beforeEach(async () => { await act(async () => { closeMenu(); root.render(null); }); calls = []; plays = true; src_ = (m, a) => "hcmedia://" + m + "/" + a; });
test.after(async () => { await act(async () => { root.unmount(); }); done(); });

for (const platform of ["desktop", "android"]) test(`${platform}: received, sent and saved voice notes show only the player`, async () => {
  for (const [file, m] of [[{}, {}], [{ source: "/p/" + VOICE, state: "done" }, { outgoing: true, state: "read" }], [{ state: "done", local_path: "/d/" + VOICE }, {}]]) {
    await show(file, { platform, m });
    assert.ok(player(), "a player");
    assert.ok(!card(), "no file card");
    assert.ok(!line(), "and nothing under it");
    assert.ok(!document.querySelector(".bubble").textContent.includes("voice-note-"), "no file name");
  }
});

test("other sound and video files keep their card, also next to a voice note", async () => {
  await show({ name: "song.ogg" });
  assert.ok(card() && !player());
  await show({}, { others: [{ local_id: "doc", hub_id: "doc", name: "plan.pdf", bytes: 9, source: null, local_path: null, state: "remote", error: null, download: null }] });
  assert.ok(player());
  assert.deepEqual([...document.querySelectorAll(".att-file")].map((x) => x.dataset.att), ["doc"]);
});

test("desktop: the right-click menu downloads it, from the player's button too", async () => {
  for (const el of [wave, play]) {
    const { id } = await show();
    await rightClick(el());
    assert.equal(labels()[0], "Download");
    assert.ok(labels().includes("Reply"));
    await tap(item("Download"));
    assert.deepEqual(calls.filter((c) => c[0] === "download").at(-1), ["download", id]);
  }
});

test("a touch screen with the desktop layout: holding the waveform opens the menu", async () => {
  await show();
  await hold(wave());
  assert.ok(menuIsOpen());
  assert.equal(labels()[0], "Download");
});

for (const [what, el] of [["waveform", wave], ["play button", play]]) test(`Android: holding the ${what} opens the sheet and plays nothing`, async () => {
  const { id } = await show({}, { platform: "android" });
  let played = 0; window.HTMLMediaElement.prototype.play = async () => { played++; };
  await hold(el());
  assert.ok(menuIsOpen());
  assert.deepEqual(labels(), ["Download", "Reply", "Select"], "as a picture's sheet");
  assert.equal(played, 0, "letting go is no tap");
  await tap(item("Download"));
  assert.deepEqual(calls, [["download", id]]);
  await tap(play());
  assert.equal(played, 1, "a tap still plays");
});

test("a finger: a hold leaves the sound where it is, a tap and a drag seek", async () => {
  await show({}, { platform: "android" });
  const sound = document.querySelector("audio"); let now = 1;
  Object.defineProperties(sound, { duration: { value: 10 }, currentTime: { get: () => now, set: (t) => { now = t; } }, seekable: { value: { length: 0 } } });
  await act(async () => { sound.dispatchEvent(new window.Event("loadedmetadata")); });
  const fire = (type, x) => act(async () => { wave().dispatchEvent(new PointerEvent(type, { bubbles: true, cancelable: true, clientX: x, clientY: 9 })); });
  const slide = (v) => act(async () => { Object.getOwnPropertyDescriptor(window.HTMLInputElement.prototype, "value").set.call(wave(), v); wave().dispatchEvent(new window.Event("input", { bubbles: true })); });
  await fire("pointerdown", 50); await slide("5"); await wait(500); await fire("pointerup", 50); await slide("5.1");
  assert.equal(now, 1, "held");
  await act(async () => { closeMenu(); });
  await fire("pointerdown", 50); await slide("5"); await fire("pointerup", 50);
  assert.equal(now, 5, "tapped");
  await fire("pointerdown", 50); await fire("pointermove", 70); await slide("7");
  assert.equal(now, 7, "dragged"); await wait(500); await slide("8"); await fire("pointerup", 80);
  assert.equal(now, 8, "and on");
  // a screen reader seeks without touching: what the last finger did no longer counts
  for (const end of ["pointerup", "pointercancel"]) {
    now = 8;
    await fire("pointerdown", 50); await slide("5"); await wait(500); await fire(end, 50); await slide("5.1");
    assert.equal(now, 8, end + " after a hold");
    await wait(750); await slide("3");
    assert.equal(now, 3, "a seek some time after " + end);
  }
});

test("a failed transfer says so under the player, with Retry", async () => {
  const { id } = await show({ state: "failed", error: "hub unreachable" });
  assert.ok(player());
  assert.ok(!card());
  assert.match(line().textContent, /Download failed \(hub unreachable\)/);
  await tap([...line().querySelectorAll("button")].find((b) => b.textContent === "Retry"));
  assert.deepEqual(calls, [["download", id]]);
  const up = await show({ source: "/p/" + VOICE, state: "failed", error: "too large" }, { m: { outgoing: true, state: "failed", error: "too large" } });
  assert.match(line().textContent, /Upload failed \(too large\)/);
  await tap([...line().querySelectorAll("button")].find((b) => b.textContent === "Retry"));
  await tap([...line().querySelectorAll("button")].find((b) => b.textContent === "Remove file"));
  assert.deepEqual(calls.slice(1), [["retry", up.m.id], ["remove", up.id]]);
});

test("a download that finds the file gone from the hub says so", async () => {
  await show({ download: { state: "expired", confirmed: 0, error: null, restarted: false } });
  assert.ok(player() && !card());
  assert.match(line().textContent, /No longer on the hub/);
  assert.equal(line().querySelector("button"), null);
});

test("a transfer that takes a moment shows its progress and Cancel; a quick one shows nothing", async () => {
  const { id } = await show({ source: "/p/" + VOICE, state: "uploading", upload_confirmed: 11500 }, { m: { outgoing: true, state: "sending" } });
  assert.ok(!line());
  await wait(900);
  assert.match(line().textContent, /Uploading/);
  assert.equal(line().querySelector(".att-bar i").style.width, "50%");
  await tap(line().querySelector('[title="Cancel upload"]'));
  assert.deepEqual(calls, [["cancel", id]]);
});

test("a finished download is said once", async () => {
  const d = (state) => ({ state, confirmed: 0, error: null, restarted: false });
  const { id } = await show({ download: d("running") });
  await show({ download: d("done"), local_path: "/d/" + VOICE }, { id });
  assert.ok(!card());
  assert.ok(!line());
  assert.ok(document.body.textContent.includes("Voice note saved"));
  await show({ download: d("done"), local_path: "/d/" + VOICE });
  assert.equal([...document.querySelectorAll(".toast, .snack")].filter((x) => x.textContent.includes("Voice note saved")).length, 1, "not for one saved earlier");
});

test("quotes, the chat list and forwarding call it Voice note, any other file by its name", () => {
  const { preview } = src("lib/peers.ts");
  const m = (names, more = {}) => ({ id: "p", peer: KIM, outgoing: false, body: "", attachments: names.map((name) => ({ name })), ...more });
  assert.equal(preview(m([VOICE])), "Voice note");
  assert.equal(preview(m([VOICE], { body: "Listen" })), "Voice note · Listen");
  assert.equal(preview(m([VOICE, "plan.pdf"])), "Voice note, plan.pdf");
  assert.equal(preview(m(["song.m4a"])), "song.m4a");
});

test("one that can't be played keeps its file card and says why", async () => {
  plays = false;
  await show();
  assert.ok(card() && !player());
  assert.match(document.querySelector(".att-note").textContent, /not supported here/);
  plays = true;
  await show();
  await act(async () => { document.querySelector("audio").dispatchEvent(new window.Event("error")); });
  assert.ok(card() && !player());
  assert.match(document.querySelector(".att-note").textContent, /Preview unavailable/);
  await show({ state: "expired" });
  assert.match(card().textContent, /No longer on the hub/);
});

test("Hubchat Web: the player gets the file's bytes, and gives them back", async () => {
  src_ = () => null; // no hcmedia in a browser
  let go; bytesOf = () => new Promise((r) => { go = () => r(new Uint8Array([1]).buffer); });
  const { id } = await show();
  assert.ok(player());
  assert.ok(!card());
  assert.equal(play().disabled, true, "not before the sound is here");
  go(); await wait();
  assert.equal(play().disabled, false);
  const url = document.querySelector("audio").getAttribute("src");
  assert.match(url, /^blob:/);
  assert.deepEqual(calls, [["bytes", id]]);
  await act(async () => { root.render(null); });
  assert.ok(revoked.includes(url));
  bytesOf = async () => { throw "The hub can't be reached."; };
  await show();
  assert.ok(card() && !player(), "unreachable: its card, to download it later");
  bytesOf = async () => new Uint8Array([1]).buffer;
  await show({ bytes: 30 * 1024 * 1024 });
  assert.ok(card() && !player(), "too large to hold in the page");
  assert.deepEqual(calls.length, 2);
});
