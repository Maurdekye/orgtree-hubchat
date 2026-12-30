// Red tests for Hubchat's first-screen invite-file setup flow
// (@ticket:orgtree/hubchat-i-have-an-invite-file-on-the-first-setup):
// - First screen offers "I have an invite file" with the agreed copy on desktop, Android and Hubchat Web.
// - Opening a `.mailhub-invite` file via OS (double-click, Open With, Android Share) while no account exists
//   enters the invite setup flow immediately (never parked behind "Finish setting up your identity...").
// - Damaged or expired invite files show why on the first screen with all choices still available.
// - Dropping a `.mailhub-invite` file onto the first screen (desktop and Hubchat Web) enters the same flow.
// - The `mhi1_` invite code never appears on screen, in toasts or in error text.
import test from "node:test";
import assert from "node:assert/strict";
import { act, createRoot, document, done, h, src, window } from "./dom-harness.mjs";

const { api } = src("api.ts");
const { mockApi } = src("lib/mock.ts");
const store = src("lib/store.ts");
const { closeInviteFileDialog } = src("components/InviteFileModal.tsx");
const App = src("App.tsx").default;

const SECRET = "mhi1_secretsetupcode987654";
const HUB_URL = "https://team.hub.invalid:7378";
const HUB_NAME = "Team Hub";
const VALID_INVITE = JSON.stringify({
  format: "orgtree-mailhub-invite",
  version: 1,
  invite: SECRET,
  hubs: [HUB_URL],
  hub_name: HUB_NAME,
  label: "New laptop",
  expires_at: "2099-06-15T12:00:00Z",
});
const EXPIRED_INVITE = JSON.stringify({
  format: "orgtree-mailhub-invite",
  version: 1,
  invite: SECRET,
  hubs: [HUB_URL],
  hub_name: HUB_NAME,
  expires_at: "2020-01-01T00:00:00Z",
});

let curState;
let pendingInvite = null;
let pendingInviteListeners = [];
let readCalls = [];
let readResult = VALID_INVITE;
let acceptCalls = [];
let mountKey = 0;

function freshState(overrides = {}) {
  return {
    me: null,
    key_lost: null,
    key_restored: false,
    key_storage: "dpapi",
    recovery_saved: false,
    read_receipts: true,
    status: "auto",
    notify: { enabled: true, preview: true, sound: false },
    device_name: "Test PC",
    platform: "desktop",
    shell: "desktop",
    os: "windows",
    version: "1.14.0",
    hubs: [],
    ...overrides,
  };
}

curState = freshState();

Object.assign(api, mockApi, {
  state: async () => curState,
  chats: async () => [],
  directory: async () => [],
  threads: async () => [],
  feeds: async () => [],
  transfers: async () => ({ rows: [], next: null }),
  onEvent: async () => () => {},
  setupStatus: async () => null,
  takePendingLink: async () => null,
  onPendingLink: async () => () => {},
  takePendingInviteFile: async () => {
    const f = pendingInvite;
    pendingInvite = null;
    return f;
  },
  onPendingInviteFile: async (f) => {
    pendingInviteListeners.push(f);
    return () => { pendingInviteListeners = pendingInviteListeners.filter((x) => x !== f); };
  },
  readInviteFile: async (source) => {
    readCalls.push(source);
    if (readResult instanceof Error) throw readResult;
    return readResult;
  },
  acceptHubInviteFile: async (raw, hub) => {
    acceptCalls.push([raw, hub]);
    return {
      url: hub || HUB_URL,
      hub_name: HUB_NAME,
      token_id: "tok_1",
      kind: "member",
      label: "Test PC",
      already_connected: false,
      re_enabled: false,
    };
  },
  checkId: async (id) => ({
    ok: /^[a-z0-9][a-z0-9._-]{0,23}$/.test(id),
    error: id ? (/^[a-z0-9][a-z0-9._-]{0,23}$/.test(id) ? null : "Invalid id") : "Enter an id",
    max_len: 24,
  }),
  createIdentity: async (id, name) => {
    const addr = `${id}.a1b2c3`;
    curState = { ...curState, me: { id, address: addr, name, about: "" } };
    return addr;
  },
  recoveryWords: async () => Array.from({ length: 24 }, (_, i) => `word${i + 1}`),
  recoverySaved: async () => {
    curState = { ...curState, recovery_saved: true };
  },
});

const rootEl = document.getElementById("root");
const root = createRoot(rootEl);
const wait = (ms = 30) => act(async () => { await new Promise((r) => setTimeout(r, ms)); });
const pageText = () => document.body.textContent ?? "";

async function mountFresh(stateOverrides = {}, initialInvite = null) {
  curState = freshState(stateOverrides);
  pendingInvite = initialInvite;
  readCalls = [];
  readResult = VALID_INVITE;
  acceptCalls = [];
  await act(async () => {
    closeInviteFileDialog();
    root.render(null);
  });
  await act(async () => {
    store.setOnboarding(!curState.me);
    await store.refreshState();
  });
  await act(async () => {
    root.render(h(App, { key: ++mountKey }));
  });
  await wait(40);
}

test.before(async () => {
  await act(async () => { await store.startStore(); });
});

test.after(async () => {
  await act(async () => {
    closeInviteFileDialog();
    root.render(null);
  });
  done();
});

test("first screen offers 'I have an invite file' with the agreed copy on desktop, Android and Hubchat Web", async () => {
  for (const [label, overrides] of [
    ["desktop", { platform: "desktop", shell: "desktop" }],
    ["android", { platform: "android", shell: "android" }],
    ["web", { platform: "desktop", shell: "web" }],
  ]) {
    await mountFresh(overrides);
    const opts = [...document.querySelectorAll(".fork .fork-opt")].map((b) => b.textContent ?? "");
    const inviteOpt = opts.find((t) => t.includes("I have an invite file"));
    assert.ok(inviteOpt, `${label}: expected 'I have an invite file' choice on first screen; got ${JSON.stringify(opts)}`);
    assert.match(
      inviteOpt,
      /Someone sent you a \.mailhub-invite file\. Hubchat joins their mail hub for you\./,
      `${label}: expected exact subtitle on invite choice`,
    );
  }
});

test("OS-opened valid .mailhub-invite while no account exists enters the invite setup flow immediately (not held behind a toast)", async () => {
  await mountFresh({}, { text: VALID_INVITE, error: null, name: "team.mailhub-invite" });
  const text = pageText();
  assert.doesNotMatch(text, /Finish setting up your identity to join this hub\./, "must not park the invite behind a toast");
  assert.match(text, /Team Hub/, "must immediately show the invite's hub name");
  assert.match(text, /https:\/\/team\.hub\.invalid:7378/, "must immediately show the invite's hub address");
  assert.match(text, /2099/, "must immediately show the invite's expiry");
  assert.ok(!document.documentElement.outerHTML.includes(SECRET), "must never render the mhi1_ invite code");
  assert.equal(acceptCalls.length, 0, "must not redeem before creating an account / confirming");
});

test("OS-opened damaged or expired .mailhub-invite while no account exists says why on the first screen with all choices", async () => {
  await mountFresh({}, { text: "not valid json", error: null, name: "bad.mailhub-invite" });
  let text = pageText();
  assert.doesNotMatch(text, /Finish setting up your identity to join this hub\./);
  assert.match(text, /Not a valid \.mailhub-invite file/i, "damaged file must show why immediately");
  assert.ok(document.querySelectorAll(".fork .fork-opt").length >= 3, "all first-screen choices must remain on screen");

  await mountFresh({}, { text: EXPIRED_INVITE, error: null, name: "old.mailhub-invite" });
  text = pageText();
  assert.doesNotMatch(text, /Finish setting up your identity to join this hub\./);
  assert.match(text, /expired/i, "expired file must say why immediately on the first screen");
  assert.ok(document.querySelectorAll(".fork .fork-opt").length >= 3, "all first-screen choices must remain on screen");
  assert.ok(!document.documentElement.outerHTML.includes(SECRET), "must never leak mhi1_ code");
});

test("dropping a .mailhub-invite file onto the first screen enters the invite setup flow on desktop and Hubchat Web", async () => {
  // Desktop drop (via lib/drop.ts non-Tauri document drop fallback)
  await mountFresh({ platform: "desktop", shell: "desktop" });
  const prevEfp = document.elementFromPoint;
  document.elementFromPoint = () => document.querySelector(".ob-card") || document.querySelector(".ob") || document.body;
  try {
    const dropEv = new window.Event("drop", { bubbles: true, cancelable: true });
    Object.defineProperty(dropEv, "clientX", { value: 200 });
    Object.defineProperty(dropEv, "clientY", { value: 200 });
    Object.defineProperty(dropEv, "dataTransfer", { value: { files: [{ name: "team.mailhub-invite" }] } });
    await act(async () => { document.dispatchEvent(dropEv); });
    await wait(40);
  } finally {
    document.elementFromPoint = prevEfp;
  }
  assert.equal(readCalls.length, 1, "desktop first-screen drop must read the dropped invite file");
  assert.match(pageText(), /Team Hub/, "desktop drop must enter the invite flow immediately");

  // Hubchat Web HTML5 drop on the first screen
  await mountFresh({ platform: "desktop", shell: "web" });
  const target = document.querySelector(".ob-card") || document.querySelector(".ob");
  assert.ok(target, "expected onboarding container");
  const overEv = new window.Event("dragover", { bubbles: true, cancelable: true });
  await act(async () => { target.dispatchEvent(overEv); });
  assert.equal(overEv.defaultPrevented, true, "Hubchat Web first screen must preventDefault on dragover");
  const webDrop = new window.Event("drop", { bubbles: true, cancelable: true });
  Object.defineProperty(webDrop, "dataTransfer", {
    value: {
      files: [{
        name: "team.mailhub-invite",
        size: VALID_INVITE.length,
        text: async () => VALID_INVITE,
      }],
    },
  });
  await act(async () => { target.dispatchEvent(webDrop); });
  await wait(40);
  assert.equal(webDrop.defaultPrevented, true, "Hubchat Web first screen must preventDefault on drop");
  assert.match(pageText(), /Team Hub/, "Hubchat Web drop must enter the invite flow immediately");
  assert.ok(!document.documentElement.outerHTML.includes(SECRET), "must never leak mhi1_ code");
});
