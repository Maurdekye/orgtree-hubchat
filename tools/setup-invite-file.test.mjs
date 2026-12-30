// Tests for Hubchat's first-screen invite-file setup flow and related fixes
// (@ticket:orgtree/hubchat-i-have-an-invite-file-on-the-first-setup):
// - First screen offers "I have an invite file" with the agreed copy on desktop, Android and Hubchat Web.
// - Opening a `.mailhub-invite` file via OS (double-click, Open With, Android Share) while no account exists
//   enters the invite setup flow immediately (never parked behind "Finish setting up your identity...").
// - Preview shows hub name, address, expiry, and "The hub can read your messages" before account creation.
// - Happy path: welcome -> preview -> name (with existing-account link) -> create & join -> "Add your hub"
//   (no "This is you", address visible with Copy address, hub joined, Continue enabled) -> recovery words -> app.
// - Address-less invite files ask for the hub address first (enforcing HTTPS on Hubchat Web).
// - Damaged, expired, or Web HTTP-only invite files say why on the first screen with all choices intact.
// - Join failure after account creation keeps the account, lands on "Add your hub" with the sanitized reason.
// - Existing-account link on the name step does not create a second account and keeps the invite for later.
// - Opening/dropping a file mid-setup (typing name or recovery words) preserves typed text and offers or keeps the invite.
// - Fault fix 1: joining via InviteFileModal on "This is you" leaves "Add your hub" Continue enabled.
// - Fault fix 2: dropping a file in Hubchat Web prevents browser navigation across onboarding and non-drop surfaces.
// - Lost-key / mismatch state keeps holding invite files instead of offering a new account.
// - The `mhi1_` / `mht1_` codes never appear on screen, in toasts or in error text.
import test from "node:test";
import assert from "node:assert/strict";
import { act, createRoot, document, done, h, src, window } from "./dom-harness.mjs";

const { api } = src("api.ts");
const { mockApi } = src("lib/mock.ts");
const store = src("lib/store.ts");
const { closeInviteFileDialog, openInviteFileDialog } = src("components/InviteFileModal.tsx");
const { endSetup, startSetup } = src("lib/setup.ts");
const { openGuide } = src("components/Guide.tsx");
const App = src("App.tsx").default;

const SECRET = "mhi1_secretsetupcode987654";
const TOKEN_SECRET = "mht1_secrettokenabcdef012345";
const HUB_URL = "https://team.hub.invalid:7378";
const HUB_NAME = "Team Hub";
const HUB_B_URL = "https://second.hub.invalid:7378";
const HUB_B_NAME = "Second Hub";
const LAN_HUB_URL = "http://192.168.1.20:7378";
const LAN_HUB_NAME = "LAN Hub";
const TAILSCALE_HUB_URL = "http://100.64.1.2:7378";
const VALID_INVITE = JSON.stringify({
  format: "orgtree-mailhub-invite",
  version: 1,
  invite: SECRET,
  hubs: [HUB_URL],
  hub_name: HUB_NAME,
  label: "New laptop",
  expires_at: "2099-06-15T12:00:00Z",
});
const VALID_INVITE_B = JSON.stringify({
  format: "orgtree-mailhub-invite",
  version: 1,
  invite: "mhi1_secondinvitecode123456",
  hubs: [HUB_B_URL],
  hub_name: HUB_B_NAME,
  label: "Extra hub",
  expires_at: "2099-06-15T12:00:00Z",
});
const LAN_INVITE = JSON.stringify({
  format: "orgtree-mailhub-invite",
  version: 1,
  invite: SECRET,
  hubs: [LAN_HUB_URL],
  hub_name: LAN_HUB_NAME,
  expires_at: "2099-06-15T12:00:00Z",
});
const TAILSCALE_INVITE = JSON.stringify({
  format: "orgtree-mailhub-invite",
  version: 1,
  invite: SECRET,
  hubs: [TAILSCALE_HUB_URL],
  hub_name: "Tailscale Hub",
  expires_at: "2099-06-15T12:00:00Z",
});
const SETUP_QR = "hubchat://setup?v=1&hub=" + encodeURIComponent("https://pc.hub.invalid:7371")
  + "&org=org.111111&orgname=Work%20Org&pc=work-pc&code=K7QD-4MXP&net=wifi&hubname=work-pc";
const EXPIRED_INVITE = JSON.stringify({
  format: "orgtree-mailhub-invite",
  version: 1,
  invite: SECRET,
  hubs: [HUB_URL],
  hub_name: HUB_NAME,
  expires_at: "2020-01-01T00:00:00Z",
});
const HTTP_ONLY_INVITE = JSON.stringify({
  format: "orgtree-mailhub-invite",
  version: 1,
  invite: SECRET,
  hubs: ["http://lan.hub.invalid:7378"],
  hub_name: "LAN Hub",
  expires_at: "2099-06-15T12:00:00Z",
});
const ADDRESSLESS_INVITE = JSON.stringify({
  format: "orgtree-mailhub-invite",
  version: 1,
  invite: SECRET,
  label: "Legacy invite",
  expires_at: "2099-06-15T12:00:00Z",
});

let curState;
let pendingInvite = null;
let pendingInviteListeners = [];
let readCalls = [];
let readResult = VALID_INVITE;
let acceptCalls = [];
let acceptImpl = null;
let createCalls = [];
let createImpl = null;
let copiedTexts = [];
let openAppCalls = [];
let localNetPerm = "not_needed";
let requestLocalNetImpl = null;
let requestLocalNetCalls = 0;
let vpnActive = false;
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

function makeHub(url, name = HUB_NAME) {
  return {
    url,
    name,
    state: "connected",
    error: null,
    retry_at_ms: null,
    max_attachment_bytes: 25 * 1024 * 1024,
    features: ["v2", "secure_hubs"],
    version: "2.10.1",
    secure: true,
    has_token: true,
    token_hint: "••••1234",
    token_error: null,
  };
}

curState = freshState();

Object.defineProperty(window.navigator, "clipboard", {
  configurable: true,
  value: {
    writeText: async (text) => { copiedTexts.push(text); },
  },
});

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
    if (acceptImpl) return acceptImpl(raw, hub);
    const parsed = JSON.parse(raw);
    const url = hub || (parsed.hubs && parsed.hubs[0]) || HUB_URL;
    const hubName = hub ? "Typed Hub" : (parsed.hub_name || HUB_NAME);
    curState = {
      ...curState,
      hubs: [...curState.hubs.filter((h) => h.url !== url), makeHub(url, hubName)],
    };
    return {
      url,
      hub_name: hubName,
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
    createCalls.push({ id, name });
    if (createImpl) return createImpl(id, name);
    const addr = `${id}.a1b2c3`;
    curState = { ...curState, me: { id, address: addr, name, about: "" } };
    return addr;
  },
  parseSetup: async (input) => {
    const u = new URL(input);
    return {
      link: {
        hub: u.searchParams.get("hub"),
        org: u.searchParams.get("org") || "org.111111",
        orgname: u.searchParams.get("orgname") || "Work Org",
        pc: u.searchParams.get("pc") || "work-pc",
        ts: u.searchParams.get("ts"),
        code: u.searchParams.get("code") || "K7QD-4MXP",
        net: u.searchParams.get("net") || "wifi",
        hubname: u.searchParams.get("hubname") || "work-pc",
      },
      error: null,
    };
  },
  setupCheck: async (_hub, hubname) => ({ reachable: true, name: hubname, error: null }),
  setupStart: async () => "org.111111",
  localNetworkPermission: async () => localNetPerm,
  requestLocalNetworkPermission: async () => {
    requestLocalNetCalls += 1;
    if (requestLocalNetImpl) {
      localNetPerm = await requestLocalNetImpl();
    }
    return localNetPerm;
  },
  isLocalNetworkTarget: async (input) => {
    const s = String(input || "").toLowerCase();
    if (s.includes("100.64.") || s.includes(".ts.net")) return false;
    return s.includes("192.168.") || s.includes("10.") || s.includes("172.16.") || s.includes(".local");
  },
  vpnActive: async () => vpnActive,
  openApp: async (what) => {
    openAppCalls.push(what);
    return true;
  },
  retryNow: async () => {},
  restoreWords: async () => {
    curState = { ...curState, me: { id: "alex", address: "alex.111111", name: "Alex", about: "" }, key_lost: null };
    return "alex.111111";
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

const click = async (el) => {
  assert.ok(el, "expected clickable element");
  await act(async () => {
    el.dispatchEvent(new window.MouseEvent("click", { bubbles: true, cancelable: true }));
  });
  await wait(40);
};

const findButton = (label, scope = document) =>
  [...scope.querySelectorAll("button")].find((b) => (b.textContent ?? "").trim().includes(label));

const setInput = async (selector, value) => {
  const el = document.querySelector(selector);
  assert.ok(el, `expected input ${selector}`);
  const proto = el.tagName === "TEXTAREA"
    ? window.HTMLTextAreaElement.prototype
    : window.HTMLInputElement.prototype;
  await act(async () => {
    Object.getOwnPropertyDescriptor(proto, "value").set.call(el, value);
    el.dispatchEvent(new window.Event("input", { bubbles: true }));
    el.dispatchEvent(new window.Event("change", { bubbles: true }));
  });
  await wait(30);
  return el;
};

const deliverPendingInvite = async (file) => {
  pendingInvite = file;
  await act(async () => {
    for (const fn of [...pendingInviteListeners]) fn();
  });
  await wait(40);
};

const assertNoSecrets = () => {
  const html = document.documentElement.outerHTML;
  assert.ok(!html.includes(SECRET), "must never render or leak the mhi1_ invite code");
  assert.ok(!html.includes(TOKEN_SECRET), "must never render or leak an mht1_ token");
};

async function mountFresh(stateOverrides = {}, initialInvite = null) {
  curState = freshState(stateOverrides);
  pendingInvite = initialInvite;
  readCalls = [];
  readResult = VALID_INVITE;
  acceptCalls = [];
  acceptImpl = null;
  createCalls = [];
  createImpl = null;
  copiedTexts = [];
  openAppCalls = [];
  localNetPerm = "not_needed";
  requestLocalNetImpl = null;
  requestLocalNetCalls = 0;
  vpnActive = false;
  await act(async () => {
    endSetup();
    closeInviteFileDialog();
    document.querySelectorAll(".guide-root").forEach((el) => el.remove());
    root.render(null);
  });
  await act(async () => {
    store.setOnboarding(!curState.me);
    await store.refreshState();
  });
  await act(async () => {
    root.render(h(App, { key: ++mountKey }));
  });
  await wait(50);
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

test("first screen offers 'I have an invite file' with the agreed copy and order on desktop, Android and Hubchat Web", async () => {
  for (const [label, overrides, expectedOrder] of [
    ["desktop", { platform: "desktop", shell: "desktop" }, ["Create a new identity", "I have an invite file", "I already use Hubchat"]],
    ["android", { platform: "android", shell: "android" }, ["Scan setup code", "Create a new identity", "I have an invite file", "I already use Hubchat"]],
    ["web", { platform: "desktop", shell: "web" }, ["Create a new identity", "I have an invite file", "I already use Hubchat"]],
  ]) {
    await mountFresh(overrides);
    const opts = [...document.querySelectorAll(".fork .fork-opt")].map((b) => b.textContent ?? "");
    assert.equal(opts.length, expectedOrder.length, `${label}: unexpected choice count ${JSON.stringify(opts)}`);
    expectedOrder.forEach((title, idx) => {
      assert.ok(opts[idx].includes(title), `${label}: choice ${idx} expected '${title}', got '${opts[idx]}'`);
    });
    const inviteOpt = opts.find((t) => t.includes("I have an invite file"));
    assert.match(
      inviteOpt,
      /Someone sent you a \.mailhub-invite file\. Hubchat joins their mail hub for you\./,
      `${label}: expected exact subtitle on invite choice`,
    );
  }
});

test("OS-opened valid .mailhub-invite while no account exists enters preview immediately with privacy note (never hidden or parked)", async () => {
  await mountFresh({}, { text: VALID_INVITE, error: null, name: "team.mailhub-invite" });
  const text = pageText();
  assert.doesNotMatch(text, /Finish setting up your identity to join this hub\./, "must not park the invite behind a toast");
  assert.match(text, /Team Hub/, "must immediately show the invite's hub name");
  assert.match(text, /https:\/\/team\.hub\.invalid:7378/, "must immediately show the invite's hub address");
  assert.match(text, /New laptop/, "must show the invite label");
  assert.match(text, /2099/, "must immediately show the invite's expiry");
  assert.match(text, /Check who this invite is from\. Hubchat joins this hub after you've chosen your name\./, "preview must use plain user wording");
  assert.doesNotMatch(text, /\bredeemed\b/i, "preview must not use internal word 'redeemed'");
  assert.match(text, /The hub can read your messages\./, "preview must show privacy note before account creation");
  assertNoSecrets();
  assert.equal(acceptCalls.length, 0, "must not redeem before creating an account / confirming");
});

test("full happy path via first-screen 'I have an invite file': preview -> name -> create & join -> Add your hub (with address + Copy, no 'This is you') -> recovery words -> app", async () => {
  await mountFresh({ platform: "desktop", shell: "desktop" });
  await click(findButton("I have an invite file"));
  await wait(200); // mock pickInviteFile has 150ms sleep
  assert.equal(readCalls.length, 1, "must reuse pickInviteFile + api.readInviteFile");
  assert.match(pageText(), /Team Hub/);
  assert.match(pageText(), /The hub can read your messages\./);
  assert.equal(createCalls.length, 0);
  assert.equal(acceptCalls.length, 0);

  // Preview -> Who are you?
  await click(findButton("Continue"));
  assert.match(pageText(), /Who are you\?/);
  assert.match(pageText(), /new Hubchat identity/i, "name step must say this creates a new identity");
  assert.match(pageText(), /Already use Hubchat on another device\?/, "name step must offer existing-identity link");

  // Fill display name & continue -> creates account, joins hub, skips "This is you", lands on "Add your hub"
  await setInput("#ob-name", "Alex Rivera");
  await wait(40);
  await click(findButton("Continue"));
  await wait(60);

  assert.equal(createCalls.length, 1);
  assert.deepEqual(createCalls[0], { id: "alex-rivera", name: "Alex Rivera" });
  assert.equal(acceptCalls.length, 1);
  assert.equal(acceptCalls[0][1], null);

  const hubStepText = pageText();
  assert.doesNotMatch(hubStepText, /This is you/, "invite flow must omit standalone 'This is you' step");
  assert.match(hubStepText, /You've joined Team Hub/, "joined hub step title must say You've joined <hub real name>");
  assert.match(hubStepText, /Add another hub if you use one, or continue to save your recovery words\./, "joined hub step lead must match agreed copy");
  assert.match(hubStepText, /@net:alex-rivera\.a1b2c3/, "address must be clearly visible on Add your hub");
  assert.match(hubStepText, /Team Hub/, "joined hub must appear on Add your hub");
  assert.match(hubStepText, /Add another hub/, "Add another hub must still be offered");
  const contBtn = findButton("Continue");
  assert.ok(contBtn && !contBtn.disabled, "Continue must be enabled on Add your hub");

  // Copy address works
  await click(findButton("Copy address"));
  assert.deepEqual(copiedTexts, ["@net:alex-rivera.a1b2c3"]);

  // Add your hub -> Save your recovery words -> finishes onboarding
  await click(contBtn);
  assert.match(pageText(), /Save your recovery words/);
  await click(findButton("I've saved them"));
  await wait(40);
  assert.equal(store.getSnap().onboarding, false, "onboarding must finish after recovery words");
  assertNoSecrets();
});

test("address-less invite file asks for hub address first (enforcing HTTPS on Hubchat Web) then joins", async () => {
  // Hubchat Web rejects http:// hub address on address-less invite
  await mountFresh({ platform: "desktop", shell: "web" }, { text: ADDRESSLESS_INVITE, error: null, name: "legacy.mailhub-invite" });
  assert.match(pageText(), /Enter hub address/);
  await setInput("#ob-invite-hub", "http://lan.invalid:7378");
  await click(findButton("Continue"));
  assert.match(pageText(), /HTTPS/i, "Hubchat Web must reject non-HTTPS address on address-less invite");

  // Valid https:// address proceeds to preview with privacy note, then name, then joins with typed address
  await setInput("#ob-invite-hub", "https://custom.hub.invalid:7378");
  await click(findButton("Continue"));
  assert.match(pageText(), /https:\/\/custom\.hub\.invalid:7378/);
  assert.match(pageText(), /The hub can read your messages\./);
  await click(findButton("Continue"));
  await setInput("#ob-name", "Sam");
  await wait(40);
  await click(findButton("Continue"));
  await wait(60);
  assert.equal(acceptCalls.length, 1);
  assert.equal(acceptCalls[0][1], "https://custom.hub.invalid:7378");
  assert.match(pageText(), /You've joined Typed Hub/);
  assertNoSecrets();
});

test("OS-opened damaged, expired, or Web HTTP-only .mailhub-invite says why on the first screen with all choices", async () => {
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
  assertNoSecrets();

  await mountFresh({ platform: "desktop", shell: "web" }, { text: HTTP_ONLY_INVITE, error: null, name: "lan.mailhub-invite" });
  text = pageText();
  assert.match(text, /HTTPS/i, "Hubchat Web must reject HTTP-only invite on the first screen");
  assert.ok(document.querySelectorAll(".fork .fork-opt").length >= 3, "all first-screen choices must remain on screen");
  assertNoSecrets();
});

test("join failure after account creation keeps the account, lands on Add your hub with sanitized reason, and scrubs secrets", async () => {
  await mountFresh({}, { text: VALID_INVITE, error: null, name: "used.mailhub-invite" });
  acceptImpl = async () => {
    throw new Error(`invalid input: Invite ${SECRET} already used (token ${TOKEN_SECRET})`);
  };
  await click(findButton("Continue"));
  await setInput("#ob-name", "Alex Rivera");
  await wait(40);
  await click(findButton("Continue"));
  await wait(60);

  assert.equal(createCalls.length, 1, "account creation ran");
  assert.equal(store.getSnap().state?.me?.address, "alex-rivera.a1b2c3", "new account must stay after join failure");
  const text = pageText();
  assert.match(text, /Add your hub/);
  assert.match(text, /@net:alex-rivera\.a1b2c3/, "address must be visible on Add your hub even when join fails");
  assert.ok(findButton("Copy address"), "Copy address must be available on Add your hub");
  assert.match(text, /already used/i, "must explain why joining failed");
  assert.ok(document.querySelector("#hub-in"), "HubAdder must be open so user can retry or pick another hub");
  assert.ok(findButton("Skip for now"), "Skip for now must remain available");
  assertNoSecrets();
});

test("existing-account link on name step does not create a second account and keeps the invite until identity arrives", async () => {
  await mountFresh({}, { text: VALID_INVITE, error: null, name: "team.mailhub-invite" });
  await click(findButton("Continue"));
  await setInput("#ob-name", "Alex");
  await click(findButton("Already use Hubchat on another device?"));

  assert.equal(createCalls.length, 0, "must not create a new identity");
  assert.match(pageText(), /Bring your identity to this/);
  assert.match(pageText(), /Team Hub/, "must tell the user the invite is kept");

  // Restore recovery words with 0 hubs -> lands on Add your hubs -> held invite modal opens cleanly
  await click(findButton("Recovery words"));
  await setInput("#ob-words", Array(24).fill("amber").join(" "));
  await click(findButton("Continue"));
  await wait(60);

  const dlg = document.querySelector('[role="dialog"]');
  assert.ok(dlg, "held invite modal must open once identity arrives on Add your hubs");
  assert.match(dlg.textContent ?? "", /Join secure mail hub/);
  assert.match(dlg.textContent ?? "", /Team Hub/);
  assertNoSecrets();
});

test("opening an invite file while already typing a name preserves typed text and offers the invite there", async () => {
  await mountFresh({ platform: "desktop", shell: "desktop" });
  await click(findButton("Create a new identity"));
  await setInput("#ob-name", "Alex Rivera");
  await setInput("#ob-id", "alex-custom");

  // OS-open a valid hub-bearing invite while typing
  await deliverPendingInvite({ text: VALID_INVITE, error: null, name: "team.mailhub-invite" });

  assert.equal(document.querySelector("#ob-name")?.value, "Alex Rivera", "typed display name must be preserved");
  assert.equal(document.querySelector("#ob-id")?.value, "alex-custom", "typed id must be preserved");
  const text = pageText();
  assert.match(text, /Team Hub/, "must offer the invite right there");
  assert.match(text, /The hub can read your messages\./, "must show privacy note when offered mid-step");

  // Continuing uses the preserved id/name and joins the offered invite hub
  await click(findButton("Continue"));
  await wait(60);
  assert.deepEqual(createCalls, [{ id: "alex-custom", name: "Alex Rivera" }]);
  assert.equal(acceptCalls.length, 1);
  assert.match(pageText(), /You've joined Team Hub/);
  assertNoSecrets();
});

test("opening an address-less invite while typing a name or an invite while typing recovery words preserves typed text and keeps it for Add your hub", async () => {
  // 1) Address-less invite while typing a name
  await mountFresh({ platform: "desktop", shell: "desktop" });
  await click(findButton("Create a new identity"));
  await setInput("#ob-name", "Jordan");
  await deliverPendingInvite({ text: ADDRESSLESS_INVITE, error: null, name: "legacy.mailhub-invite" });
  assert.equal(document.querySelector("#ob-name")?.value, "Jordan", "typed display name must be preserved");
  assert.match(pageText(), /Add your hub/i, "must tell the user the invite is kept for Add your hub");
  await click(findButton("Continue")); // -> This is you
  assert.match(pageText(), /This is you/);
  assert.equal(document.querySelector('[role="dialog"]'), null, "held invite must wait until Add your hub");
  await click(findButton("Continue")); // -> Add your hub
  await wait(50);
  const dlg1 = document.querySelector('[role="dialog"]');
  assert.ok(dlg1, "held address-less invite must open on Add your hub");
  assert.match(dlg1.textContent ?? "", /Enter hub address/);

  // 2) Valid invite while typing recovery words
  await mountFresh({ platform: "desktop", shell: "desktop" });
  await click(findButton("I already use Hubchat"));
  await click(findButton("Recovery words"));
  const typedWords = "amber lantern river stone";
  await setInput("#ob-words", typedWords);
  await deliverPendingInvite({ text: VALID_INVITE, error: null, name: "team.mailhub-invite" });
  assert.equal(document.querySelector("#ob-words")?.value, typedWords, "typed recovery words must be preserved");
  assert.match(pageText(), /Team Hub/, "must inform user the invite is saved");
  assertNoSecrets();
});

test("fault fix 1: joining via InviteFileModal on 'This is you' enables Continue on 'Add your hub'", async () => {
  await mountFresh({ platform: "desktop", shell: "desktop" });
  await click(findButton("Create a new identity"));
  await setInput("#ob-name", "Alex Rivera");
  await click(findButton("Continue"));
  assert.match(pageText(), /This is you/);

  // User opens a .mailhub-invite file while on "This is you" and clicks Join
  await deliverPendingInvite({ text: VALID_INVITE, error: null, name: "team.mailhub-invite" });
  const dlg = document.querySelector('[role="dialog"]');
  assert.ok(dlg, "InviteFileModal must open on 'This is you' when an identity already exists");
  await click(findButton("Join", dlg));
  await wait(60);
  assert.equal(document.querySelector('[role="dialog"]'), null, "modal closes after Join");
  assert.equal(acceptCalls.length, 1);

  // Continue from "This is you" -> "Add your hub"
  await click(findButton("Continue"));
  const hubText = pageText();
  assert.match(hubText, /Add your hub/);
  assert.match(hubText, /Team Hub/, "hub joined on 'This is you' must be listed on 'Add your hub'");
  const contBtn = findButton("Continue");
  assert.ok(contBtn && !contBtn.disabled, "Continue must be enabled on 'Add your hub' after joining on 'This is you'");
  assert.match(hubText, /Add another hub/);
});

test("fault fix 2: dropping a .mailhub-invite file enters the invite flow on desktop and Hubchat Web, and Web file drops never leave the page", async () => {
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
    await wait(50);
  } finally {
    document.elementFromPoint = prevEfp;
  }
  assert.equal(readCalls.length, 1, "desktop first-screen drop must read the dropped invite file");
  assert.match(pageText(), /Team Hub/, "desktop drop must enter the invite flow immediately");

  // Hubchat Web HTML5 drop on the first screen (.ob-card)
  await mountFresh({ platform: "desktop", shell: "web" });
  const target = document.querySelector(".ob-card") || document.querySelector(".ob");
  assert.ok(target, "expected onboarding container");
  const overEv = new window.Event("dragover", { bubbles: true, cancelable: true });
  await act(async () => { target.dispatchEvent(overEv); });
  assert.equal(overEv.defaultPrevented, true, "Hubchat Web first screen must preventDefault on dragover");
  const webDrop = new window.Event("drop", { bubbles: true, cancelable: true });
  Object.defineProperty(webDrop, "dataTransfer", {
    value: {
      types: ["Files"],
      files: [{
        name: "team.mailhub-invite",
        size: VALID_INVITE.length,
        text: async () => VALID_INVITE,
      }],
    },
  });
  await act(async () => { target.dispatchEvent(webDrop); });
  await wait(50);
  assert.equal(webDrop.defaultPrevented, true, "Hubchat Web first screen must preventDefault on drop");
  assert.match(pageText(), /Team Hub/, "Hubchat Web drop must enter the invite flow immediately");
  assert.match(pageText(), /The hub can read your messages\./);
  assertNoSecrets();

  // Hubchat Web drop on a non-drop surface (e.g. LostKey / document) still calls preventDefault so browser never navigates away
  await mountFresh({
    platform: "desktop",
    shell: "web",
    key_lost: { address: "alex.111111", unreadable: false, found: null },
  });
  const docOver = new window.Event("dragover", { bubbles: true, cancelable: true });
  Object.defineProperty(docOver, "dataTransfer", { value: { types: ["Files"], files: [] } });
  await act(async () => { document.dispatchEvent(docOver); });
  assert.equal(docOver.defaultPrevented, true, "Hubchat Web must preventDefault file dragover across the app");
  const docDrop = new window.Event("drop", { bubbles: true, cancelable: true });
  Object.defineProperty(docDrop, "dataTransfer", { value: { types: ["Files"], files: [{ name: "notes.txt", size: 5 }] } });
  await act(async () => { document.dispatchEvent(docDrop); });
  assert.equal(docDrop.defaultPrevented, true, "Hubchat Web must preventDefault file drop across the app so browser never leaves page");
});

test("lost-key and store-mismatch states keep holding invite files without offering a new account", async () => {
  await mountFresh(
    { key_lost: { address: "alex.111111", unreadable: false, found: "maya.222222" } },
    { text: VALID_INVITE, error: null, name: "team.mailhub-invite" },
  );
  const text = pageText();
  assert.match(text, /Different identity in this session's key store/);
  assert.doesNotMatch(text, /Who are you\?/);
  assert.equal(document.querySelector('[role="dialog"]'), null, "must not open dialog during mismatch");
  assertNoSecrets();
});

test("mid-step invite on 'Who are you?' can be dismissed with 'Don't join this hub' without losing typed name or id", async () => {
  await mountFresh({ platform: "desktop", shell: "desktop" });
  await click(findButton("Create a new identity"));
  await setInput("#ob-name", "Taylor");
  await setInput("#ob-id", "taylor-id");
  await deliverPendingInvite({ text: VALID_INVITE, error: null, name: "team.mailhub-invite" });
  assert.match(pageText(), /Team Hub/);

  await click(findButton("Don't join this hub"));
  assert.equal(document.querySelector("#ob-name")?.value, "Taylor");
  assert.equal(document.querySelector("#ob-id")?.value, "taylor-id");
  assert.doesNotMatch(document.querySelector(".ob-card")?.textContent ?? "", /Team Hub/);

  // Continuing goes to normal "This is you" without redeeming any invite
  await click(findButton("Continue"));
  await wait(40);
  assert.match(pageText(), /This is you/);
  assert.equal(acceptCalls.length, 0);
});

test("choosing a new invite or returning to welcome clears any earlier held invite so no stale modal pops on Add your hub", async () => {
  await mountFresh({ platform: "desktop", shell: "desktop" });
  await click(findButton("Create a new identity"));
  await setInput("#ob-name", "Riley");
  // Hold an address-less invite first, then open a hub-bearing invite in place
  await deliverPendingInvite({ text: ADDRESSLESS_INVITE, error: null, name: "legacy.mailhub-invite" });
  await deliverPendingInvite({ text: VALID_INVITE, error: null, name: "team.mailhub-invite" });
  await click(findButton("Continue"));
  await wait(60);
  assert.match(pageText(), /You've joined Team Hub/);
  assert.equal(document.querySelector('[role="dialog"]'), null, "earlier held address-less invite must not pop over Add your hub");
});

test("inviteFile pure helpers scrub secrets, check Web HTTPS, and distinguish file drags from text drags", async () => {
  const inviteFile = src("lib/inviteFile.ts");
  assert.equal(
    inviteFile.safeInviteError(`invalid input: bad ${SECRET} and ${TOKEN_SECRET}\u202E`),
    "bad [redacted] and [redacted]",
  );
  assert.equal(inviteFile.isWebReachableHubUrl("https://hub.example.com"), true);
  assert.equal(inviteFile.isWebReachableHubUrl("http://127.0.0.1:7378"), true);
  assert.equal(inviteFile.isWebReachableHubUrl("http://10.0.0.5:7378"), false);
  assert.equal(inviteFile.isFileDragEvent({ types: ["Files"], files: [] }), true);
  assert.equal(inviteFile.isFileDragEvent({ types: ["text/plain"], files: [] }), false);
  assert.equal(inviteFile.isFileDragEvent(undefined), true);
  await assert.rejects(
    () => inviteFile.readDroppedInviteFile({ name: "big.mailhub-invite", size: 20 * 1024, text: async () => "" }),
    /too large/i,
  );
});

test("review must-fix 1a: invite opened while Scan setup code covers the first screen is kept with a notice and opens in the app once setup finishes", async () => {
  await mountFresh({ platform: "android", shell: "android", os: "android" });
  await act(async () => { startSetup(SETUP_QR); });
  await wait(800); // SetupFlow checks then transitions to name step after 700ms
  assert.match(pageText(), /Chat with Work Org/);

  // Invite arrives while SetupFlow covers the first screen
  await deliverPendingInvite({ text: VALID_INVITE, error: null, name: "team.mailhub-invite" });
  assert.match(pageText(), /invite file/i, "must tell the user the invite file was kept");
  // Underlying first screen must NOT have jumped to the invite preview behind SetupFlow
  assert.ok(!document.querySelector(".invite-preview"), "invite must not open hidden behind SetupFlow");

  // Finish SetupFlow -> creates identity, exits onboarding into app -> kept invite opens in InviteFileModal
  await setInput("#setup-name", "Alex Rivera");
  await click(findButton("Continue"));
  await wait(100);
  assert.equal(store.getSnap().onboarding, false, "SetupFlow must finish into the app");
  const dlg = document.querySelector('[role="dialog"]');
  assert.ok(dlg, "kept invite must open in InviteFileModal once SetupFlow finishes");
  assert.match(dlg.textContent ?? "", /Join secure mail hub/);
  assert.match(dlg.textContent ?? "", /Team Hub/);
  assertNoSecrets();
});

test("review must-fix 1b: invite opened while Scan setup code covers the first screen opens on the first screen if setup is cancelled", async () => {
  await mountFresh({ platform: "android", shell: "android", os: "android" });
  await act(async () => { startSetup(SETUP_QR); });
  await wait(80);

  await deliverPendingInvite({ text: VALID_INVITE, error: null, name: "team.mailhub-invite" });
  assert.ok(!document.querySelector(".invite-preview"), "invite must stay held while SetupFlow is open");

  // Cancel SetupFlow via Back button
  const backBtn = document.querySelector(".setup-over .obback");
  await click(backBtn);
  await wait(60);
  assert.ok(!document.querySelector(".setup-over"), "SetupFlow must close on Back");
  assert.ok(document.querySelector(".invite-preview"), "kept invite must open on the first screen after cancelling SetupFlow");
  assert.match(pageText(), /Team Hub/);
  assertNoSecrets();
});

test("review must-fix 1c: invite opened while the setup guide covers the first screen closes the guide and shows the invite", async () => {
  await mountFresh({ platform: "android", shell: "android", os: "android" });
  await act(async () => { openGuide("android"); });
  await wait(40);
  assert.ok(document.querySelector(".guide-root"), "setup guide must be open over the first screen");

  await deliverPendingInvite({ text: VALID_INVITE, error: null, name: "team.mailhub-invite" });
  await wait(40);
  assert.ok(!document.querySelector(".guide-root"), "opening an invite must close the covering guide");
  assert.ok(document.querySelector(".invite-preview"), "invite preview must be immediately visible");
  assert.match(pageText(), /Team Hub/);
  assertNoSecrets();
});

test("review must-fix 2a: Android 17 setup invite asks for local network permission (with VPN rule), shows LocalNetworkCard on refusal, and joins on Allow or resume", async () => {
  // 1) can_ask refused -> no acceptHubInviteFile call, shows LocalNetworkCard on Add your hub, Allow joins
  await mountFresh({ platform: "android", shell: "android", os: "android" }, { text: LAN_INVITE, error: null, name: "lan.mailhub-invite" });
  localNetPerm = "can_ask";
  requestLocalNetImpl = async () => "can_ask";
  await click(findButton("Continue"));
  await setInput("#ob-name", "Alex");
  await click(findButton("Continue"));
  await wait(60);

  assert.equal(requestLocalNetCalls, 1, "must ask for local network permission before joining a LAN hub");
  assert.equal(acceptCalls.length, 0, "must not call acceptHubInviteFile while local network permission is blocked");
  assert.match(pageText(), /Add your hub/, "title stays Add your hub while blocked");
  assert.ok(document.querySelector('[data-local-network="can_ask"]'), "must render LocalNetworkCard on refusal");

  // Grant via Allow local network -> retries kept invite and succeeds
  requestLocalNetImpl = async () => "granted";
  await click(findButton("Allow local network"));
  await wait(60);
  assert.equal(acceptCalls.length, 1, "granting permission must join with the kept invite");
  assert.match(pageText(), /You've joined LAN Hub/);

  // 2) denied_permanently -> shows Open app settings card, auto-retries on resume after grant
  await mountFresh({ platform: "android", shell: "android", os: "android" }, { text: LAN_INVITE, error: null, name: "lan.mailhub-invite" });
  localNetPerm = "denied_permanently";
  await click(findButton("Continue"));
  await setInput("#ob-name", "Sam");
  await click(findButton("Continue"));
  await wait(60);
  assert.equal(acceptCalls.length, 0);
  assert.ok(document.querySelector('[data-local-network="denied_permanently"]'), "must show permanent-denial LocalNetworkCard");
  await click(findButton("Open app settings"));
  assert.deepEqual(openAppCalls, ["app_settings"]);

  localNetPerm = "granted";
  await act(async () => { window.dispatchEvent(new window.Event("hc-resume")); });
  await wait(80);
  assert.equal(acceptCalls.length, 1, "resuming after granting permission must auto-join kept invite");
  assert.match(pageText(), /You've joined LAN Hub/);

  // 3) Active VPN rule: denied_permanently + vpnActive=true still tries acceptHubInviteFile over VPN and succeeds
  await mountFresh({ platform: "android", shell: "android", os: "android" }, { text: LAN_INVITE, error: null, name: "lan.mailhub-invite" });
  localNetPerm = "denied_permanently";
  vpnActive = true;
  await click(findButton("Continue"));
  await setInput("#ob-name", "Vpn User");
  await click(findButton("Continue"));
  await wait(60);
  assert.equal(acceptCalls.length, 1, "VPN rule must allow LAN invite join without blocking when VPN reaches hub");
  assert.ok(!document.querySelector('[data-local-network]'));
  assert.match(pageText(), /You've joined LAN Hub/);

  // 4) Active VPN rule when VPN does NOT reach LAN hub: falls back to LocalNetworkCard
  await mountFresh({ platform: "android", shell: "android", os: "android" }, { text: LAN_INVITE, error: null, name: "lan.mailhub-invite" });
  localNetPerm = "denied_permanently";
  vpnActive = true;
  acceptImpl = async () => { throw new Error(`Couldn't reach ${LAN_HUB_URL}: network unreachable`); };
  await click(findButton("Continue"));
  await setInput("#ob-name", "Vpn Fail");
  await click(findButton("Continue"));
  await wait(60);
  assert.equal(acceptCalls.length, 1, "must probe over VPN first");
  assert.ok(document.querySelector('[data-local-network="denied_permanently"]'), "unreachable over VPN with LNP denied must show LocalNetworkCard");

  // 4b) Active VPN rule when hub answers over VPN and refuses invite (already used): must show error + Try again, NOT LocalNetworkCard
  await mountFresh({ platform: "android", shell: "android", os: "android" }, { text: LAN_INVITE, error: null, name: "lan.mailhub-invite" });
  localNetPerm = "denied_permanently";
  vpnActive = true;
  acceptImpl = async () => { throw new Error("LAN Hub could not redeem this invite: already used"); };
  await click(findButton("Continue"));
  await setInput("#ob-name", "Vpn Refused");
  await click(findButton("Continue"));
  await wait(60);
  assert.equal(acceptCalls.length, 1);
  assert.ok(!document.querySelector('[data-local-network]'), "hub refusal over VPN must not blame local network permission");
  assert.match(pageText(), /already used/i);

  // 5) Tailscale target: never prompts for local network permission
  await mountFresh({ platform: "android", shell: "android", os: "android" }, { text: TAILSCALE_INVITE, error: null, name: "ts.mailhub-invite" });
  localNetPerm = "can_ask";
  await click(findButton("Continue"));
  await setInput("#ob-name", "Ts User");
  await click(findButton("Continue"));
  await wait(60);
  assert.equal(requestLocalNetCalls, 0, "Tailscale target must not trigger local network permission prompt");
  assert.equal(acceptCalls.length, 1);
  assert.match(pageText(), /You've joined Tailscale Hub/);
});

test("review must-fix 2b: InviteFileModal shares the Android 17 local network check (VPN rule, LocalNetworkCard, Allow & resume)", async () => {
  const signedInAndroid = {
    me: { id: "alex", address: "alex.111111", name: "Alex", about: "" },
    recovery_saved: true,
    platform: "android",
    shell: "android",
    os: "android",
  };
  await mountFresh(signedInAndroid);
  localNetPerm = "can_ask";
  requestLocalNetImpl = async () => "can_ask";

  await act(async () => { openInviteFileDialog({ raw: LAN_INVITE, name: "lan.mailhub-invite" }); });
  await wait(40);
  const dlg = document.querySelector('[role="dialog"]');
  assert.ok(dlg, "InviteFileModal must open for signed-in Android user");
  await click(findButton("Join", dlg));
  await wait(60);

  assert.equal(requestLocalNetCalls, 1, "InviteFileModal must request local network permission before joining a LAN hub");
  assert.equal(acceptCalls.length, 0, "InviteFileModal must not call acceptHubInviteFile while blocked");
  assert.ok(dlg.querySelector('[data-local-network="can_ask"]'), "InviteFileModal must show LocalNetworkCard when refused");

  requestLocalNetImpl = async () => "granted";
  await click(findButton("Allow local network", dlg));
  await wait(60);
  assert.equal(acceptCalls.length, 1, "Allowing permission inside InviteFileModal must complete the join");
  assert.ok(!document.querySelector('[role="dialog"]'), "InviteFileModal closes after joining");

  // VPN rule inside InviteFileModal: denied_permanently + vpnActive=true succeeds without LocalNetworkCard
  await mountFresh(signedInAndroid);
  localNetPerm = "denied_permanently";
  vpnActive = true;
  await act(async () => { openInviteFileDialog({ raw: LAN_INVITE, name: "lan.mailhub-invite" }); });
  await wait(40);
  await click(findButton("Join", document.querySelector('[role="dialog"]')));
  await wait(60);
  assert.equal(acceptCalls.length, 1, "InviteFileModal must honor active VPN exemption");
  assert.ok(!document.querySelector('[role="dialog"]'));

  // denied_permanently inside InviteFileModal -> Open app settings + auto-retry on hc-resume
  await mountFresh(signedInAndroid);
  localNetPerm = "denied_permanently";
  await act(async () => { openInviteFileDialog({ raw: LAN_INVITE, name: "lan.mailhub-invite" }); });
  await wait(40);
  const dlg2 = document.querySelector('[role="dialog"]');
  await click(findButton("Join", dlg2));
  await wait(60);
  assert.equal(acceptCalls.length, 0);
  assert.ok(dlg2.querySelector('[data-local-network="denied_permanently"]'), "InviteFileModal must show permanent-denial card");
  await click(findButton("Open app settings", dlg2));
  assert.deepEqual(openAppCalls, ["app_settings"]);
  localNetPerm = "granted";
  await act(async () => { window.dispatchEvent(new window.Event("hc-resume")); });
  await wait(80);
  assert.equal(acceptCalls.length, 1, "InviteFileModal must auto-join on resume after permission is granted");
  assert.ok(!document.querySelector('[role="dialog"]'));
});

test("review should-fix 1: failed join keeps the invite on Add your hub and offers Try again next to the reason", async () => {
  await mountFresh({}, { text: VALID_INVITE, error: null, name: "team.mailhub-invite" });
  let failOnce = true;
  acceptImpl = async () => {
    if (failOnce) {
      failOnce = false;
      throw new Error(`Couldn't reach ${HUB_URL}: connection timed out`);
    }
    curState = { ...curState, hubs: [makeHub(HUB_URL, HUB_NAME)] };
    return {
      url: HUB_URL,
      hub_name: HUB_NAME,
      token_id: "tok_retry",
      kind: "member",
      label: "Test PC",
      already_connected: false,
      re_enabled: false,
    };
  };
  await click(findButton("Continue"));
  await setInput("#ob-name", "Alex Rivera");
  await click(findButton("Continue"));
  await wait(60);

  assert.equal(acceptCalls.length, 1);
  assert.match(pageText(), /Add your hub/, "title must stay Add your hub on failed join");
  assert.match(pageText(), /connection timed out/i);
  const errCard = document.querySelector(".probe-card.bad");
  assert.ok(errCard, "must show failure card");
  const retryBtn = findButton("Try again", errCard);
  assert.ok(retryBtn, "must offer Try again next to the failure reason");

  await click(retryBtn);
  await wait(60);
  assert.equal(acceptCalls.length, 2, "Try again must retry the kept invite file");
  assert.match(pageText(), /You've joined Team Hub/, "successful retry must update title to You've joined <hub>");
  assert.match(pageText(), /Add another hub if you use one, or continue to save your recovery words\./);
  assert.equal(findButton("Continue")?.disabled, false, "Continue must become enabled after retry succeeds");
  assertNoSecrets();
});

test("review should-fix 2: invite arriving while account creation is in flight (busy) is kept for later without replacing or corrupting the current flow", async () => {
  // Case A: normal new-account flow while createIdentity is in flight
  await mountFresh({ platform: "desktop", shell: "desktop" });
  let releaseCreate;
  createImpl = (id, name) => new Promise((resolve) => {
    releaseCreate = () => {
      const addr = `${id}.a1b2c3`;
      curState = { ...curState, me: { id, address: addr, name, about: "" } };
      resolve(addr);
    };
  });
  await click(findButton("Create a new identity"));
  await setInput("#ob-name", "Jordan");
  await click(findButton("Continue")); // starts createIdentity (busy=true, me=null)
  assert.equal(createCalls.length, 1);

  // Invite arrives mid-flight while me is still null
  await deliverPendingInvite({ text: VALID_INVITE, error: null, name: "team.mailhub-invite" });
  assert.ok(!document.querySelector(".invite-preview"), "must not overwrite in-flight creation step");

  // Finish account creation -> lands cleanly on "This is you" (never falsely says joining failed)
  await act(async () => { releaseCreate(); });
  await wait(60);
  assert.match(pageText(), /This is you/, "normal flow must proceed to This is you without false join failure");
  assert.doesNotMatch(pageText(), /couldn't join/i);

  // Continue to Add your hub -> held invite opens cleanly in InviteFileModal
  await click(findButton("Continue"));
  await wait(60);
  const dlgA = document.querySelector('[role="dialog"]');
  assert.ok(dlgA, "invite that arrived during busy account creation must be offered on Add your hub");
  assert.match(dlgA.textContent ?? "", /Team Hub/);

  // Case B: invite flow for Hub A while createIdentity is in flight, Hub B arrives mid-flight
  await mountFresh({ platform: "desktop", shell: "desktop" }, { text: VALID_INVITE, error: null, name: "a.mailhub-invite" });
  createImpl = (id, name) => new Promise((resolve) => {
    releaseCreate = () => {
      const addr = `${id}.a1b2c3`;
      curState = { ...curState, me: { id, address: addr, name, about: "" } };
      resolve(addr);
    };
  });
  await click(findButton("Continue"));
  await setInput("#ob-name", "Morgan");
  await click(findButton("Continue")); // starts createIdentity for Hub A invite flow
  await deliverPendingInvite({ text: VALID_INVITE_B, error: null, name: "b.mailhub-invite" });

  await act(async () => { releaseCreate(); });
  await wait(80);
  assert.equal(acceptCalls.length, 1, "must still join original Hub A");
  assert.equal(JSON.parse(acceptCalls[0][0]).hub_name, HUB_NAME);
  assert.match(pageText(), /You've joined Team Hub/);
  const dlgB = document.querySelector('[role="dialog"]');
  assert.ok(dlgB, "second invite arriving during account creation must be offered next on Add your hub");
  assert.match(dlgB.textContent ?? "", /Second Hub/);
  assertNoSecrets();
});
