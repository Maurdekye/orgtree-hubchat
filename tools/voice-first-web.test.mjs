// Hubchat Web: a browser says beforehand whether it will ask for the microphone (docs/voice-notes.md).
import test from "node:test";
import assert from "node:assert/strict";
import { done, src, window } from "./dom-harness.mjs";

window.__HUBCHAT_WEB__ = true; // read once, as api.ts loads
const { recordVoice } = src("lib/voice.ts");
test.after(() => done());

window.HTMLMediaElement.prototype.canPlayType = () => "probably";
globalThis.MediaRecorder = window.MediaRecorder = class { static isTypeSupported() { return true; } };
const track = { stop() {}, addEventListener() {} };
const letGoEarly = (state) => new Promise((said) => {
  let open;
  Object.defineProperty(globalThis.navigator, "permissions", { configurable: true, value: state && { query: async () => ({ state }) } });
  Object.defineProperty(globalThis.navigator, "mediaDevices", { configurable: true, value: { getUserMedia: () => new Promise((r) => { open = r; }) } });
  const r = recordVoice(1e6, () => said("recording"), said);
  setTimeout(() => { r.stop(); open({ getTracks: () => [track], getAudioTracks: () => [track] }); }, 5);
});
test("let go before the microphone is open: quiet only when the browser was asking", async () => {
  assert.equal(await letGoEarly("prompt"), "");
  assert.match(await letGoEarly("granted"), /wasn't ready/);
  assert.match(await letGoEarly(null), /wasn't ready/, "a browser that can't say");
});
