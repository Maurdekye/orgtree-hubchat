// The cards of Orgtree's invite files and "Open in Orgtree" (docs/orgtree-invites.md), in jsdom: what a card tells before
// anyone connects, that a click only hands the file to this computer's Orgtree, and that the code shows nowhere.
import test from "node:test";
import assert from "node:assert/strict";
import { act, createRoot, document, done, h, src, window } from "./dom-harness.mjs";

const { api } = src("api.ts");
const { mockApi } = src("lib/mock.ts");
const store = src("lib/store.ts");
const { PlatformCtx, WebCtx } = src("components/ui.tsx");
const { AttCard } = src("components/MessageView.tsx");
const { ContactFile } = src("components/ContactFile.tsx");
const { ForwardTo } = src("components/ForwardTo.tsx");
const { attachmentMenu } = src("lib/attachmentActions.ts");
const { recheckOrgtree } = src("lib/localOrgtree.ts");

const SECRET = "oti1_donotshowthis", KIM = "kim.abcdef";
const invite = (more = {}) => JSON.stringify({
  format: "orgtree-invite", version: 1, install: { name: "PC1", kind: "desktop", id: "x", orgtree: "4.20.0" }, access: "org",
  organizations: [{ name: "Garden shop" }, { name: "Website" }], addresses: ["https://pc1.invalid"], invite: "8f0c", code: SECRET, expires_at: "2099-01-04T20:00:00Z", note: "For the checkout page", ...more,
});
const HUB = JSON.stringify({ format: "orgtree-mailhub-invite", version: 1, invite: "mhi1_donotshow", hubs: ["https://new.invalid"], hub_name: "Kim's hub" });
const FULL = { access: "full", organizations: [] };
let opens, files = {}, opened = [], sent = [], check, n = 0;
Object.assign(api, mockApi, {
  state: async () => ({ me: { id: "me", address: "alex.3be2c9", name: "Alex", about: "" }, hubs: [], platform: "desktop", recovery_saved: true }),
  chats: async () => [], threads: async () => [], feeds: async () => [], setupStatus: async () => null, onEvent: async () => () => {},
  directory: async () => [{ address: KIM, kind: "human", org_name: "", username: "Kim", blurb: "", online: true, last_seen: null, hubs: [] }],
  attachmentPreview: async (_m, id) => new TextEncoder().encode(files[id]).buffer,
  localOrgtreeOrgs: async () => [], orgtreeLinks: async () => true, orgtreeOpensInvites: async () => opens,
  openInviteInOrgtree: async (name, raw) => { opened.push([name, raw]); },
  forwardCheck: async () => [check], message: async () => null, sendRoute: async () => ({ next: null, pinned: null, hubs: [] }),
  forward: async (_id, peer) => { sent.push(peer); },
});
const root = createRoot(document.getElementById("root"));
const wait = (ms = 20) => act(async () => { await new Promise((r) => setTimeout(r, ms)); });
const show = async (content, { name = "pc1.org-invite", platform = "desktop", web = false, m: more = {}, a: file = {}, list = false } = {}) => {
  const id = "f" + ++n;
  files[id] = content;
  const a = { local_id: id, hub_id: id, name, bytes: 300, source: null, local_path: null, state: "remote", error: null, ...file };
  const m = { id: "m" + n, peer: KIM, outgoing: false, hub: null, body: "", state: "received", created_at: "2026-12-28T10:00:00Z", attachments: [a], ...more };
  recheckOrgtree();
  await act(async () => { root.render(h(WebCtx.Provider, { value: web }, h(PlatformCtx.Provider, { value: platform }, list ? h(ContactFile, { key: id, a, m, owner: "alex.3be2c9", onShowMessage() {} }) : h(AttCard, { key: id, a, m })))); });
  await wait();
  assert.ok(!document.documentElement.outerHTML.includes("donotshow"), "the code shows nowhere");
  return { a, m };
};
const card = () => document.querySelector(".att-invite"), text = () => card()?.textContent ?? "";
const press = async (el) => { assert.ok(el, "something to press"); await act(async () => { el.dispatchEvent(new window.MouseEvent("click", { bubbles: true, cancelable: true })); }); await wait(); };
const button = (label, inside = document) => [...inside.querySelectorAll("button")].find((b) => b.textContent === label);
const labels = (m, a, platform = "desktop") => attachmentMenu(m, a, platform).map((x) => x.label);

test.before(async () => { await act(async () => { await store.startStore(); }); });
test.beforeEach(async () => {
  await act(async () => { root.render(null); });
  opens = { installed: true, hub: true, orgtree: true }; files = {}; opened = []; sent = [];
});
test.after(async () => { await act(async () => { root.unmount(); }); done(); });

test("org access: whose Orgtree, the organizations, the note and until when; a click hands the file to Orgtree", async () => {
  await show(invite());
  assert.match(text(), /Orgtree invite.*PC1.*Org access.*Garden shop, Website.*For the checkout page.*Valid until .*2099/);
  assert.equal(card().getAttribute("role"), "button");
  assert.ok(!card().classList.contains("full"));
  await press(card());
  assert.deepEqual(opened, [["pc1.org-invite", invite()]]);
});

test("full access looks like a warning and says what it gives", async () => {
  await show(invite(FULL), { name: "pc1.orgtree-invite" });
  assert.match(text(), /Full access.*All organizations and the app settings/);
  assert.ok(card().classList.contains("full"));
});

test("what the file gives counts: full access named as less keeps the file card, org access named as more is org access", async () => {
  await show(invite(FULL));
  assert.equal(card(), null);
  assert.match(document.querySelector(".att-file").textContent, /Renamed or changed: it gives full access/);
  await show(invite(), { name: "pc1.orgtree-invite" });
  assert.match(text(), /Org access/);
});

test("damaged and newer files keep the file card with a reason, and can't be opened from the menu", async () => {
  for (const [content, says] of [["no", /Not a valid invite file/], [invite({ code: "x" }), /Not a valid/], [invite({ organizations: [] }), /Not a valid/], [HUB, /Not a valid/], [invite({ version: 2 }), /Made by a newer Orgtree/]]) {
    const { a, m } = await show(content);
    assert.equal(card(), null);
    assert.match(document.querySelector(".att-file").textContent, says);
    assert.deepEqual(labels(m, a), ["Download"]);
  }
});

test("run out, many organizations, and text direction tricks", async () => {
  await show(invite({ expires_at: "2020-01-04T20:00:00Z", install: { name: "P‮C1" }, organizations: [1, 2, 3, 4, 5, 6, 7].map((i) => ({ name: "Org " + i })) }));
  assert.match(text(), /PC1.*Org 5 and 2 more.*Run out \(/);
});

test("without Orgtree, or with an old one, the card says so and offers the download page and Download", async () => {
  opens = { installed: false, hub: false, orgtree: false };
  const { a, m } = await show(invite());
  assert.match(text(), /Orgtree isn't installed on this computer/);
  assert.ok(button("Get Orgtree") && button("Download"));
  await press(card());
  assert.deepEqual(opened, []);
  assert.deepEqual(labels(m, a), ["Download"]);
  // Linux: an AppImage that was never opened can't be found, so the card doesn't claim there is none
  opens = { installed: false, hub: false, orgtree: false, unseen: true };
  await show(invite());
  assert.match(text(), /Couldn't find Orgtree\. If you have it, open it once/);
  assert.doesNotMatch(text(), /isn't installed/);
  assert.ok(button("Get Orgtree") && button("Download"));
  opens = { installed: true, hub: true, orgtree: false };
  await show(invite());
  assert.match(text(), /Update Orgtree to open this invite/);
});

for (const where of [{ platform: "android" }, { web: true }]) {
  test(`${where.web ? "Hubchat Web" : "a phone"}: open it on a computer, or download it`, async () => {
    await show(invite(), where);
    assert.match(text(), /Open this on a computer with Orgtree/);
    assert.equal(button("Get Orgtree"), undefined);
    assert.ok(button("Download"));
    await press(card());
    assert.deepEqual(opened, []);
  });
}

test("the menus: Open in Orgtree for all three kinds, on a computer with an Orgtree that takes them", async () => {
  let x = await show(invite());
  assert.deepEqual(labels(x.m, x.a), ["Open in Orgtree", "Download"]);
  assert.deepEqual(labels(x.m, x.a, "android"), ["Download"]);
  x = await show(HUB, { name: "team.mailhub-invite" });
  assert.deepEqual(labels(x.m, x.a), ["Join hub…", "Open in Orgtree", "Download"]);
  attachmentMenu(x.m, x.a, "desktop")[1].run();
  await wait();
  assert.deepEqual(opened, [["team.mailhub-invite", HUB]]);
  opens = { installed: true, hub: false, orgtree: false };
  x = await show(HUB, { name: "team.mailhub-invite" });
  assert.deepEqual(labels(x.m, x.a), ["Join hub…", "Download"]);
});

test("in Contact info's file list a click opens it in Orgtree too", async () => {
  await show(invite(), { list: true });
  await press(document.querySelector(".contact-file-open"));
  assert.equal(opened.length, 1);
});

for (const [name, asks] of [["pc1.orgtree-invite", true], ["pc1.org-invite", false]]) {
  test(`forwarding ${name} ${asks ? "asks once" : "doesn't ask"}`, async () => {
    check = { id: "m1", refused: null, bytes: 300, files: [{ name, bytes: 300, state: "here", hub: null }] };
    let went = 0;
    await act(async () => { root.render(h(PlatformCtx.Provider, { value: "desktop" }, h(ForwardTo, { ids: IDS, from: "else.111111", onClose() {}, onDone() { went++; } }))); });
    await wait();
    await press(document.querySelector(`[data-pick="${KIM}"]`));
    await press(document.querySelector(".fwd-send"));
    if (asks) {
      assert.deepEqual(sent, []);
      assert.match(document.body.textContent, /Forward a full access invite\?/);
      await press(button("Cancel"));
      assert.deepEqual(sent, []);
      await press(document.querySelector(".fwd-send"));
      await press(button("Forward"));
    }
    assert.deepEqual(sent, [KIM]);
    assert.equal(went, 1);
  });
}
const IDS = ["m1"];
