// Download on an invite's card in Hubchat Web (user 2026-12-28: "still ... download them anyway"): the file is saved in
// one step. An ordinary file is fetched first and saved by Open; the invite's card has no such line to say so.
import test from "node:test";
import assert from "node:assert/strict";
import { act, createRoot, document, done, h, src, window } from "./dom-harness.mjs";

window.__HUBCHAT_WEB__ = true; // read once, as api.ts loads
const { api } = src("api.ts");
const { mockApi } = src("lib/mock.ts");
const store = src("lib/store.ts");
const { installWebNative } = src("lib/native.ts");
const { saveBytes } = src("web/save.ts");
const { PlatformCtx, WebCtx } = src("components/ui.tsx");
const { AttCard } = src("components/MessageView.tsx");
const { attachmentMenu } = src("lib/attachmentActions.ts");

// a BOM: what is saved is the file, not its decoded text
const FILE = "﻿" + JSON.stringify({ format: "orgtree-mailhub-invite", version: 1, invite: "mhi1_x", hubs: [], hub_name: "Kim's hub", expires_at: "2099-01-04T20:00:00Z" });
const same = (b) => new TextDecoder("utf-8", { ignoreBOM: true }).decode(b);
let saved = [], calls = [], preview, active = true, n = 0;
globalThis.File = window.File = class { constructor(parts, name) { this.bytes = parts[0]; this.name = name; } };
globalThis.URL.createObjectURL = (f) => { saved.push([f.name, same(f.bytes)]); return "blob:x"; };
globalThis.URL.revokeObjectURL = () => {};
window.HTMLAnchorElement.prototype.click = function () { assert.equal(this.download, saved.at(-1)[0]); };
Object.defineProperty(window.navigator, "userActivation", { configurable: true, value: { get isActive() { return active; } } });
installWebNative({ saveBytes });
Object.assign(api, mockApi, {
  state: async () => ({ me: { id: "me", address: "alex.3be2c9", name: "Alex", about: "" }, hubs: [], platform: "desktop", recovery_saved: true }),
  chats: async () => [], threads: async () => [], feeds: async () => [], directory: async () => [], setupStatus: async () => null, onEvent: async () => () => {},
  attachmentPreview: async () => preview(), feedFilePreview: async () => preview(),
  download: async (...x) => { calls.push(["download", ...x]); }, openAttachment: async (...x) => { calls.push(["open", ...x]); },
});
const root = createRoot(document.getElementById("root"));
const wait = (ms = 20) => act(async () => { await new Promise((r) => setTimeout(r, ms)); });
const show = async (file = {}, name = "team.mailhub-invite") => {
  const id = "f" + ++n, a = { local_id: id, hub_id: id, name, bytes: 300, source: null, local_path: null, state: "remote", error: null, ...file };
  const m = { id: "m" + n, peer: "kim.abcdef", outgoing: false, hub: "https://office.invalid", body: "", state: "received", created_at: "2026-12-28T10:00:00Z", attachments: [a] };
  await act(async () => { root.render(h(WebCtx.Provider, { value: true }, h(PlatformCtx.Provider, { value: "desktop" }, h(AttCard, { key: id, a, m })))); });
  await wait();
  return { a, m, item: (label) => attachmentMenu(m, a, "desktop").find((x) => x.label === label) };
};
const card = () => document.querySelector(".att-invite");
test.before(async () => { await act(async () => { await store.startStore(); }); });
test.beforeEach(() => { saved = []; calls = []; active = true; preview = () => new TextEncoder().encode(FILE).buffer; });
test.after(async () => { await act(async () => { root.unmount(); }); done(); });

test("Download saves the file, unchanged, in the click itself; and again the next time", async () => {
  const { item } = await show();
  item("Download").run();
  assert.deepEqual(saved, [["team.mailhub-invite", FILE]]);
  await wait();
  item("Download").run();
  assert.equal(saved.length, 2);
  assert.deepEqual(calls, []);
});

test("Retry download saves it too", async () => {
  const { item } = await show({ state: "failed" });
  item("Retry download").run();
  assert.equal(saved.length, 1);
});

test("not loaded yet: fetched, then saved", async () => {
  preview = () => { throw "away"; };
  const { item } = await show();
  preview = () => new TextEncoder().encode(FILE).buffer;
  item("Download").run();
  await wait();
  assert.deepEqual(saved, [["team.mailhub-invite", FILE]]);
});

test("the click is too long ago, or the file can't be fetched: downloaded as other files are", async () => {
  preview = () => { throw "away"; };
  const { a, m, item } = await show();
  item("Download").run();
  await wait();
  preview = () => { active = false; return new TextEncoder().encode(FILE).buffer; };
  item("Download").run();
  await wait();
  assert.deepEqual(saved, []);
  assert.deepEqual(calls, [["download", m.id, a.local_id], ["download", m.id, a.local_id]]);
});

test("then the card says Saved, and its Open saves the file without the join screen", async () => {
  await show();
  assert.doesNotMatch(card().textContent, /Saved/);
  const { a, m } = await show({ state: "done", local_path: "x/team.mailhub-invite" });
  assert.match(card().textContent, /Saved · Open/);
  const open = [...card().querySelectorAll("button")].find((b) => b.textContent === "Open");
  await act(async () => { open.dispatchEvent(new window.MouseEvent("click", { bubbles: true, cancelable: true })); });
  await wait();
  assert.deepEqual(calls, [["open", m.id, a.local_id, false]]);
  assert.equal(document.querySelector('[role="dialog"]'), null);
});

test("an ordinary file keeps its two steps", async () => {
  const { a, m, item } = await show({}, "notes.txt");
  item("Download").run();
  await wait();
  assert.deepEqual([saved, calls], [[], [["download", m.id, a.local_id]]]);
});

test("the card's label has no doubled full stop", async () => {
  await show();
  assert.match(card().getAttribute("aria-label"), /You enter it when you join/);
  assert.doesNotMatch(card().getAttribute("aria-label"), /\.\./);
});
