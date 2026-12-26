// The first recording on Android: the system asks for the microphone, so the finger lets go before it is open
// (docs/voice-notes.md). The real recorder code and Conversation in jsdom, with a microphone that opens when told to.
import test from "node:test";
import assert from "node:assert/strict";
import { act, createRoot, done, document, h, src, window } from "./dom-harness.mjs";

const { api } = src("api.ts");
const { mockApi } = src("lib/mock.ts");
const store = src("lib/store.ts");
const { PlatformCtx } = src("components/ui.tsx");
const { Conversation } = src("components/Conversation.tsx");

const HUB = "https://office.invalid", BOB = "bob.b2c3d4";
Object.assign(api, mockApi, {
  state: async () => ({ me: { id: "me", address: "me.123456", name: "Me", about: "" }, hubs: [{ url: HUB, name: "Office", state: "connected", error: null, features: ["v2"], enabled: true }], platform: "android", recovery_saved: true }),
  chats: async () => [], threads: async () => [], feeds: async () => [], transfers: async () => ({ rows: [], next: null }), chat: async () => [], onEvent: async () => () => {},
  directory: async () => [{ address: BOB, kind: "person", org_name: "", username: "Bob", blurb: "", online: true, last_seen: null, hubs: [HUB] }],
  setupStatus: async () => null, draft: async () => "", setDraft: async () => {}, uiState: async () => {}, picture: async () => null, localOrgtreeOrgs: async () => [], orgtreeLinks: async () => false,
});
let ask, stopped, recorders;
const track = () => ({ stop() { stopped++; }, addEventListener() {} });
Object.defineProperty(globalThis.navigator, "mediaDevices", { configurable: true, value: { getUserMedia: () => new Promise((yes, no) => {
  ask = { allow: () => yes({ getTracks: () => [track()], getAudioTracks: () => [track()] }), refuse: () => no(Object.assign(new Error("no"), { name: "NotAllowedError" })) };
}) } });
globalThis.MediaRecorder = window.MediaRecorder = class {
  static isTypeSupported() { return true; }
  constructor() { recorders++; this.state = "inactive"; }
  start() { this.state = "recording"; }
  stop() { this.state = "inactive"; }
};
window.HTMLMediaElement.prototype.canPlayType = () => "probably";
window.HTMLMediaElement.prototype.pause = window.HTMLMediaElement.prototype.load = function () {};

const root = createRoot(document.getElementById("root"));
const wait = (ms = 30) => act(async () => { await new Promise((r) => setTimeout(r, ms)); });
await act(async () => { await store.startStore(); await store.refreshAll(); });
test.after(async () => { await act(async () => { root.unmount(); }); done(); });
const by = (label) => document.querySelector(`.voice [aria-label="${label}"]`);
const point = async (target, type) => { await act(async () => { target.dispatchEvent(new window.PointerEvent(type, { bubbles: true, cancelable: true, pointerId: 1, isPrimary: true, button: 0 })); }); };
// Android says beforehand whether it will ask; its page notices nothing. On a desktop the question takes the focus.
let android = true, allowed = false;
const agent = window.navigator.userAgent;
Object.defineProperty(window.navigator, "userAgent", { configurable: true, get: () => (android ? "Mozilla/5.0 (Linux; Android 15) " : "") + agent });
api.microphoneAllowed = async () => allowed;
const asks = () => act(async () => { if (!android) window.dispatchEvent(new window.Event("blur")); });
const press = async (ms, asked = true) => {
  allowed = !asked;
  const v = document.querySelector(".voice"); v.setPointerCapture = () => {};
  await point(by("Record voice note"), "pointerdown"); if (asked) await asks(); await wait(ms); await point(v, "pointerup"); await wait();
};
test.beforeEach(async () => {
  ask = null; stopped = recorders = 0;
  await act(async () => { root.render(null); });
  await act(async () => { root.render(h(PlatformCtx.Provider, { value: "android" }, h(Conversation, { peer: BOB, onInfo() {}, onOpenAddr() {} }))); });
  await wait(80);
});

for (const on of ["Android", "a desktop"]) test(on + ": a hold that ends while the system asks is no error, and records nothing by itself", async () => {
  android = on === "Android";
  await press(350);
  assert.ok(!document.querySelector(".voice-error"), "no error");
  assert.match(document.querySelector(".voice").textContent, /Opening microphone/);
  await act(async () => { ask.allow(); }); await wait();
  assert.ok(by("Record voice note"), "ready again");
  assert.ok(!document.querySelector(".voice-error"), "no error");
  assert.deepEqual([recorders, stopped], [0, 1], "nothing recorded, and the microphone is let go");
  await press(20);
  await act(async () => { ask.allow(); }); await wait();
  assert.ok(by("Stop recording") && !by("Stop recording").disabled, "a tap then records");
  await act(async () => { by("Cancel recording").click(); });
});

for (const on of ["Android", "a desktop"]) test(on + ": a microphone that only opens slowly, with access already given, says that nothing was recorded", async () => {
  android = on === "Android";
  await press(350, false);
  await act(async () => { ask.allow(); }); await wait();
  assert.match(document.querySelector(".voice-error").textContent, /Microphone wasn't ready/);
  assert.deepEqual([recorders, stopped], [0, 1]);
  await act(async () => { by("Cancel recording").click(); });
  await asks(); // focus lost before or after counts for nothing
  await press(350, false);
  await act(async () => { ask.allow(); }); await wait();
  assert.match(document.querySelector(".voice-error").textContent, /Microphone wasn't ready/);
});

test("Android can't say whether it asks: the message appears", async () => {
  android = true;
  const say = api.microphoneAllowed;
  for (const answer of [async () => null, async () => { throw Error("no"); }]) {
    api.microphoneAllowed = answer;
    await press(350, false);
    await act(async () => { ask.allow(); }); await wait();
    assert.match(document.querySelector(".voice-error").textContent, /Microphone wasn't ready/);
    await act(async () => { by("Cancel recording").click(); });
  }
  api.microphoneAllowed = say;
});

test("access refused after the hold still says so", async () => {
  await press(350);
  await act(async () => { ask.refuse(); }); await wait();
  assert.match(document.querySelector(".voice-error").textContent, /Microphone blocked/);
});

// Android's question hides the page and then takes the touch away
const taken = async (how) => {
  const v = document.querySelector(".voice"); v.setPointerCapture = () => {};
  android = true; allowed = false;
  await point(by("Record voice note"), "pointerdown"); await wait(50);
  const hide = (yes) => act(async () => { Object.defineProperty(document, "hidden", { configurable: true, value: yes }); document.dispatchEvent(new window.Event("visibilitychange")); });
  if (how === "hidden") await hide(true);
  await point(v, "pointercancel"); await wait();
  assert.match(v.textContent, /Opening microphone/);
  if (how === "hidden") await hide(false);
};
for (const how of ["hidden", "touch taken"]) test("a press taken away by Android's question (" + how + ") waits for the answer", async () => {
  await taken(how);
  await act(async () => { ask.refuse(); }); await wait();
  assert.match(document.querySelector(".voice-error").textContent, /Microphone blocked/);
  await act(async () => { by("Cancel recording").click(); });
  await taken(how);
  await act(async () => { ask.allow(); }); await wait();
  assert.ok(by("Record voice note") && !document.querySelector(".voice-error"), "ready again");
  assert.deepEqual([recorders, stopped], [0, 1]);
  await press(20, false);
  await act(async () => { ask.allow(); }); await wait();
  assert.ok(!by("Stop recording").disabled, "and the next press records");
  await act(async () => { by("Cancel recording").click(); });
});

test("a recording is still thrown away when its press is taken away", async () => {
  const v = document.querySelector(".voice"); v.setPointerCapture = () => {};
  await point(by("Record voice note"), "pointerdown");
  await act(async () => { ask.allow(); }); await wait();
  assert.equal(recorders, 1);
  await point(v, "pointercancel"); await wait();
  assert.ok(by("Record voice note"));
  assert.equal(stopped, 1);
});

test("the wait can be cancelled", async () => {
  await press(350);
  await act(async () => { by("Cancel recording").click(); });
  assert.ok(by("Record voice note"));
  await act(async () => { ask.allow(); }); await wait();
  assert.ok(by("Record voice note"));
  assert.deepEqual([recorders, stopped], [0, 1]);
});

test("a tap records as soon as access is allowed", async () => {
  await press(20);
  await act(async () => { ask.allow(); }); await wait();
  assert.equal(recorders, 1);
  assert.equal(by("Stop recording").disabled, false);
  await act(async () => { by("Cancel recording").click(); });
});
