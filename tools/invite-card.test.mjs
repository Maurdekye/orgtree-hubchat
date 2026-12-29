// The card of an invite file in a chat (user 2026-12-28; docs/secure-hubs.md "The card in a chat"), in jsdom: what it
// shows before anyone joins, that showing it asks no stranger's hub anything, and that a click only opens the join screen.
import test from "node:test";
import assert from "node:assert/strict";
import { act, createRoot, document, done, h, src, window } from "./dom-harness.mjs";

const { api } = src("api.ts");
const { mockApi } = src("lib/mock.ts");
const store = src("lib/store.ts");
const { PlatformCtx, WebCtx } = src("components/ui.tsx");
const { AttCard } = src("components/MessageView.tsx");
const { ContactFile } = src("components/ContactFile.tsx");
const { attachmentMenu } = src("lib/attachmentActions.ts");
const { closeInviteFileDialog, InviteFileModal } = src("components/InviteFileModal.tsx");

const ME = "alex.3be2c9", SECRET = "mhi1_donotshowthis", OFFICE = "https://office.invalid", NEW = "https://new.invalid:7378";
const hub = (url, name, state = "connected", more = {}) => ({ url, name, state, error: null, retry_at_ms: null, max_attachment_bytes: 1e6, features: [], ...more });
const invite = (more = {}) => JSON.stringify({ format: "orgtree-mailhub-invite", version: 1, invite: SECRET, hubs: [NEW], hub_name: "Kim's hub", expires_at: "2099-01-04T20:00:00Z", ...more });
let hubs = [], files = {}, asked = [], joins = [], join, n = 0;
Object.assign(api, mockApi, {
  state: async () => ({ me: { id: "me", address: ME, name: "Alex", about: "" }, hubs, platform: "desktop", recovery_saved: true }),
  orgtreeOpensInvites: async () => ({ installed: false, hub: false, orgtree: false }),
  chats: async () => [], threads: async () => [], feeds: async () => [], directory: async () => [], setupStatus: async () => null, onEvent: async () => () => {},
  attachmentPreview: async (_m, id) => { asked.push(id); const f = files[id]; if (f instanceof Error) throw f; return new TextEncoder().encode(f).buffer; },
  probeHubInviteFile: async () => { throw new Error("a card must not ask a hub"); },
  acceptHubInviteFile: async (raw, at) => { joins.push([raw, at]); return join(); },
});
const root = createRoot(document.getElementById("root"));
const wait = (ms = 20) => act(async () => { await new Promise((r) => setTimeout(r, ms)); });
/** One received (or sent) message with the file, as the chat draws it. */
const show = async (content, { name = "team.mailhub-invite", platform = "desktop", web = false, m: more = {}, a: file = {}, list = false } = {}) => {
  const id = "f" + ++n;
  files[id] = content;
  const a = { local_id: id, hub_id: id, name, bytes: 300, source: null, local_path: null, state: "remote", error: null, ...file };
  const m = { id: "m" + n, peer: "kim.abcdef", outgoing: false, hub: OFFICE, body: "", state: "received", created_at: "2026-12-28T10:00:00Z", attachments: [a], ...more };
  await act(async () => { root.render(h(WebCtx.Provider, { value: web }, h(PlatformCtx.Provider, { value: platform }, list ? h(ContactFile, { key: id, a, m, owner: ME, onShowMessage() {} }) : h(AttCard, { key: id, a, m }), h(InviteFileModal)))); });
  await wait();
  return { a, m };
};
const card = () => document.querySelector(".att-invite"), text = () => card()?.textContent ?? "", dialog = () => document.querySelector('[role="dialog"]');
const press = async (el) => { assert.ok(el, "something to press"); await act(async () => { el.dispatchEvent(new window.MouseEvent("click", { bubbles: true, cancelable: true })); }); await wait(); };
const button = (label) => [...dialog().querySelectorAll("button")].find((b) => b.textContent === label);
const hubsAre = async (...list) => { hubs = list; await act(async () => { await store.refreshState(); }); };

test.before(async () => { await act(async () => { await store.startStore(); }); });
test.beforeEach(async () => {
  await act(async () => { closeInviteFileDialog(); root.render(null); });
  files = {}; asked = []; joins = []; join = () => { throw new Error("not expected"); };
  await hubsAre(hub(OFFICE, "Office"));
});
test.after(async () => { await act(async () => { root.unmount(); }); done(); });

test("the card names the hub, its address, the encryption, the expiry and that you haven't joined; never the code", async () => {
  await show(invite());
  assert.match(text(), /Mail hub invite/);
  assert.match(text(), /Kim's hub/);
  assert.match(text(), /https:\/\/new\.invalid:7378 Encrypted/);
  assert.match(text(), /Expires .*2099/);
  assert.match(text(), /Not joined/);
  assert.equal(card().getAttribute("role"), "button");
  assert.equal(card().tabIndex, 0);
  assert.match(card().getAttribute("aria-label"), /^Join hub Kim's hub/);
  assert.ok(!document.documentElement.outerHTML.includes(SECRET));
  assert.equal(joins.length, 0);
});

test("a click opens the join screen; only Join there joins, and the card shows the progress and the result", async () => {
  await show(invite());
  let go; join = () => new Promise((ok) => { go = ok; });
  await press(card());
  assert.match(dialog().textContent, /Join secure mail hub/);
  assert.equal(joins.length, 0);
  await press(button("Join"));
  assert.deepEqual(joins.map(([raw, at]) => [JSON.parse(raw).invite, at]), [[SECRET, null]]);
  assert.match(text(), /Joining…/);
  hubs = [...hubs, hub(NEW, "Kim's hub")];
  go({ url: NEW, hub_name: "Kim's hub", already_connected: false, re_enabled: false });
  await wait(60);
  assert.equal(dialog(), null);
  assert.match(text(), /Connected/);
  assert.match(card().getAttribute("aria-label"), /^Open invite to Kim's hub/);
});

test("a refused invite says so on the card after the join screen is closed", async () => {
  await show(invite());
  join = async () => { throw "invalid input: Kim's hub could not redeem this invite: already used"; };
  await press(card());
  await press(button("Join"));
  await press(button("Cancel"));
  assert.equal(dialog(), null);
  assert.match(text(), /Not joinedKim's hub could not redeem this invite: already used/);
  assert.match(text(), /Not joined/);
});

test("Enter opens it from the keyboard", async () => {
  await show(invite());
  await act(async () => { card().dispatchEvent(new window.KeyboardEvent("keydown", { key: "Enter", bubbles: true, cancelable: true })); });
  await wait();
  assert.ok(dialog());
});

for (const [state, more, says] of [["connected", {}, /Connected/], ["connecting", {}, /Connecting…/], ["disconnected", {}, /Can't reach this hub/], ["token_required", { token_error: "hub_token_expired" }, /Access token expired/], ["disabled", {}, /Disabled on this device/]]) {
  test(`a hub you have (${state}) shows its own name and state`, async () => {
    await hubsAre(hub(NEW, "My name for it", state, more));
    await show(invite());
    assert.match(text(), says);
    assert.match(text(), /My name for it/);
    assert.doesNotMatch(text(), /Not joined|Kim's hub/);
  });
}

test("a hub id in the file proves nothing: another address is not a hub you have", async () => {
  await hubsAre(hub(OFFICE, "Office", "connected", { hub_id: "office-1" }));
  await show(invite({ hub_id: "office-1", hub_name: "Office" }));
  assert.match(text(), /Not joined/);
});

test("the same address written another way is the same hub", async () => {
  await hubsAre(hub("http://hub.invalid:7370", "Lab"));
  await show(invite({ hubs: ["HTTP://Hub.INVALID/"] }));
  assert.match(text(), /Connected/);
  assert.match(text(), /http:\/\/hub\.invalid:7370 Not encrypted/);
});

test("several addresses: yours first, three shown", async () => {
  await hubsAre(hub("https://d.invalid", "D"));
  await show(invite({ hubs: ["https://a.invalid", "http://b.invalid", "https://c.invalid", "https://d.invalid"] }));
  assert.deepEqual([...card().querySelectorAll(".mono")].map((x) => x.textContent), ["https://d.invalid", "https://a.invalid", "http://b.invalid:7370"]);
  assert.match(text(), /1 more address/);
});

test("an expired invite says so; one without an address asks for it on the join screen", async () => {
  await show(invite({ expires_at: "2020-01-04T20:00:00Z" }));
  assert.match(text(), /Expired \(/);
  await show(invite({ hubs: [], hub_name: undefined }));
  assert.match(text(), /No address in the file\. You enter it when you join\./);
  assert.doesNotMatch(text(), /Not joined/, "it may have been used at a typed address: not known");
  await press(card());
  assert.match(dialog().textContent, /Enter hub address/);
});

test("joined at an address you typed: the card and its menu know that hub from then on", async () => {
  const { a, m } = await show(invite({ hubs: [], hub_name: undefined }));
  await press(card());
  const input = document.querySelector("#invite-hub-addr");
  await act(async () => { Object.getOwnPropertyDescriptor(window.HTMLInputElement.prototype, "value").set.call(input, "typed.invalid"); input.dispatchEvent(new window.Event("input", { bubbles: true })); });
  await press(button("Continue"));
  join = async () => { hubs = [...hubs, hub("http://typed.invalid:7370", "Typed hub")]; return { url: "http://typed.invalid:7370", hub_name: "Typed hub", already_connected: false, re_enabled: false }; };
  await press(button("Join"));
  await wait(60);
  assert.equal(joins[0][1], "typed.invalid");
  assert.match(text(), /Typed hub/);
  assert.match(text(), /Connected/);
  assert.equal(attachmentMenu(m, a, "desktop")[0].label, "Open invite…");
});

test("an earlier error goes once you're connected to the hub another way, and carries no direction tricks", async () => {
  await show(invite());
  join = async () => { throw "Kim\u202Es hub: already used"; };
  await press(card());
  await press(button("Join"));
  assert.ok(![...dialog().textContent].includes("\u202E"), "on the join screen");
  await press(button("Cancel"));
  assert.match(text(), /Kims hub: already used/);
  await hubsAre(hub(NEW, "Kim's hub"));
  assert.match(text(), /Connected/);
  assert.doesNotMatch(text(), /already used/);
});

test("text direction tricks in the name are taken out", async () => {
  await show(invite({ hub_name: "Off\u202Eice\u2066" }));
  assert.match(text(), /Office/);
});

test("Hubchat Web says when it can't reach the hub's address", async () => {
  await show(invite({ hubs: ["http://hub.invalid:7370"] }), { web: true });
  assert.match(text(), /Hubchat Web can only join over HTTPS/);
  await show(invite(), { web: true });
  assert.match(text(), /Not joined/);
  assert.doesNotMatch(text(), /only join over HTTPS/);
});

test("other files, damaged and newer invites keep the normal file card; the last two say why", async () => {
  await show(invite(), { name: "team.json" });
  assert.equal(card(), null);
  assert.deepEqual(asked, [], "its content isn't read");
  await show("not an invite");
  assert.equal(card(), null);
  assert.match(document.querySelector(".att-file").textContent, /Not a valid invite file/);
  await show(invite({ version: 2 }));
  assert.equal(card(), null);
  assert.match(document.querySelector(".att-file").textContent, /Update Hubchat to join with this invite/);
  asked = [];
  await show(invite(), { a: { bytes: 16 * 1024 + 1 } });
  assert.equal(card(), null);
  assert.deepEqual(asked, [], "too large: not read");
  await show(invite(), { name: "Team.MAILHUB-Invite" });
  assert.ok(card(), "any letter case");
});

test("one that can't be fetched yet says so, and a click tries again", async () => {
  const { a } = await show(new Error("offline"));
  assert.match(text(), /team\.mailhub-invite/);
  assert.match(text(), /Couldn't load this invite/);
  files[a.local_id] = invite();
  await press(card());
  assert.match(text(), /Kim's hub/);
  assert.ok(dialog());
});

test("while it is being sent it is a normal file with Cancel; once sent it is the invite's card", async () => {
  await show(invite(), { m: { outgoing: true, state: "sending" }, a: { state: "uploading", source: "C:/x/team.mailhub-invite" } });
  assert.equal(card(), null);
  assert.ok(document.querySelector('[title="Cancel upload"]'));
  await show(invite(), { m: { outgoing: true, state: "sent" }, a: { state: "uploaded", source: "C:/x/team.mailhub-invite" } });
  assert.ok(card());
});

test("the menu joins, and still downloads", async () => {
  const { a, m } = await show(invite());
  const items = attachmentMenu(m, a, "desktop");
  assert.deepEqual(items.map((x) => x.label), ["Join hub…", "Download"]);
  await act(async () => { items[0].run(); });
  await wait();
  assert.ok(dialog());
  await hubsAre(hub(NEW, "Mine"));
  assert.equal(attachmentMenu(m, a, "android")[0].label, "Open invite…");
  const bad = await show("nothing");
  assert.deepEqual(attachmentMenu(bad.m, bad.a, "desktop").map((x) => x.label), ["Download"]);
});

test("in Contact info's file list a click opens the join screen too", async () => {
  await show(invite(), { list: true });
  await press(document.querySelector(".contact-file-open"));
  assert.match(dialog().textContent, /Join secure mail hub/);
});

test("Android's Back closes the join screen", async () => {
  await show(invite(), { platform: "android" });
  await press(card());
  assert.ok(dialog());
  await act(async () => { window.history.back(); });
  await wait(60);
  assert.equal(dialog(), null);
});
