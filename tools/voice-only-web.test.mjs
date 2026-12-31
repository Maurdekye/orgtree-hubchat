// Hubchat Web: Download in a voice note's menu saves it in one step, as there's no card to say that it can be saved now
// (docs/voice-notes.md "In a message").
import test from "node:test";
import assert from "node:assert/strict";
import { done, src, window } from "./dom-harness.mjs";
window.__HUBCHAT_WEB__ = true; // read once, as api.ts loads

const { api } = src("api.ts");
const { attachmentMenu } = src("lib/attachmentActions.ts");
const { installWebNative } = src("lib/native.ts");
const { useToasts } = src("lib/toast.ts");
const { React, act, createRoot, document } = await import("./dom-harness.mjs");
let says = []; const Says = () => { says = useToasts().map((t) => t.text); return null; };
let saved = [], kept = [], active = true;
installWebNative({ saveBytes: async (b, name) => { if (!active) return false; saved.push([name, b.byteLength]); return true; } });
Object.assign(api, { attachmentPreview: async () => new Uint8Array(3).buffer, download: async (_m, a) => { kept.push(a); } });
const root = createRoot(document.getElementById("root"));
test.after(async () => { await act(async () => root.unmount()); done(); });

const press = async (name, more = {}) => {
  saved = []; kept = [];
  const a = { local_id: "a", hub_id: "a", name, bytes: 3, source: null, local_path: null, state: "remote", error: null, download: null, ...more };
  const m = { id: "m", peer: "kim.abcdef", outgoing: false, state: "received", attachments: [a] };
  await act(async () => { attachmentMenu(m, a, "desktop").find((x) => x.label === "Download").run(); await new Promise((r) => setTimeout(r, 10)); });
};

test("a voice note is saved at once, another file is kept in the browser first", async () => {
  await act(async () => root.render(React.createElement(Says)));
  await press("voice-note-1766484000000.m4a");
  assert.deepEqual([saved, kept], [[["voice-note-1766484000000.m4a", 3]], []]);
  await press("song.m4a");
  assert.deepEqual([saved, kept], [[], ["a"]]);
  await press("voice-note-1766484000000.m4a", { bytes: 30 * 1024 * 1024 });
  assert.deepEqual([saved, kept], [[], ["a"]], "too large for a player: it has its card");
  active = false;
  await press("voice-note-1766484000000.m4a");
  assert.deepEqual([saved, kept], [[], []]);
  assert.ok(says.some((t) => /Choose Download again/.test(t)), "a click too long ago is said");
});
