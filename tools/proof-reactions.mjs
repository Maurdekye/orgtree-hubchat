// Mounted proof for Hubchat 1.7.0 reactions (desktop + phone widths, zero windows, zero network,
// zero live data, zero real clipboard). Uses tools/symmetry-s4-harness.mjs inside a kernel Job.
import { boot } from "./symmetry-s4-harness.mjs";

const { mod, h, act, check, settle, click, render, finish, document, window } = await boot("reactions-entry.tsx");
const { api, store, Conversation, MessageInfoBody, SettingsSection, CtxMenu, closeMenu, OsCtx, PlatformCtx, WebCtx, ToastProbe } = mod;

for (const k of ["getComputedStyle", "MutationObserver", "HTMLMediaElement"]) {
  if (window[k]) Object.defineProperty(globalThis, k, { value: k === "getComputedStyle" ? window[k].bind(window) : window[k], configurable: true });
}
Object.defineProperty(globalThis, "requestAnimationFrame", { value: (f) => setTimeout(f, 0), configurable: true, writable: true });
Object.defineProperty(globalThis, "cancelAnimationFrame", { value: clearTimeout, configurable: true, writable: true });
window.HTMLElement.prototype.scrollIntoView = function () {};
Object.defineProperty(window.navigator, "clipboard", { value: { writeText: async () => {} }, configurable: true });
if (!window.matchMedia) {
  window.matchMedia = () => ({ matches: false, media: "", onchange: null, addListener() {}, removeListener() {}, addEventListener() {}, removeEventListener() {}, dispatchEvent() { return false; } });
}

const HUB_REACT = "https://react-hub.invalid";
const HUB_LEGACY = "https://legacy-hub.invalid";
const ME = "me.000001";
const MAYA = "maya.e71f2b";
const DAN = "dan.112233";

const hubs = [
  { url: HUB_REACT, name: "modern", state: "connected", error: null, retry_at_ms: null, max_attachment_bytes: 1e9, features: ["sync", "delete", "reactions"] },
  { url: HUB_LEGACY, name: "legacy", state: "connected", error: null, retry_at_ms: null, max_attachment_bytes: 1e9, features: ["sync", "delete"] },
];
const directory = [
  { address: MAYA, kind: "person", org_name: "", username: "maya", blurb: "", online: true, last_seen: null, hubs: [HUB_REACT] },
  { address: DAN, kind: "person", org_name: "", username: "dan", blurb: "", online: true, last_seen: null, hubs: [HUB_LEGACY] },
];

const mkMsg = (id, peer, body, opts = {}) => ({
  id,
  peer,
  outgoing: opts.outgoing ?? false,
  hub: opts.hub ?? HUB_REACT,
  body,
  kind: null,
  reply_to: null,
  sent_at: "2026-12-06T12:00:00Z",
  received_at: "2026-12-06T12:00:00Z",
  created_at: "2026-12-06T12:00:00Z",
  state: "sent",
  fetched_at: null,
  delivered_at: null,
  read_at: null,
  error: null,
  seen: true,
  attachments: [],
  reactions: opts.reactions ?? [],
});

const msgsByPeer = {
  [MAYA]: [
    mkMsg("m-peer-1", MAYA, "Ship it?", {
      outgoing: false,
      reactions: [
        { emoji: "👍", by: MAYA, at: "2026-12-06T12:01:00Z" },
        { emoji: "❤️", by: ME, at: "2026-12-06T12:02:00Z" },
      ],
    }),
    mkMsg("m-mine-1", MAYA, "Ready when you are", { outgoing: true, reactions: [] }),
  ],
  [DAN]: [
    mkMsg("m-legacy-1", DAN, "Old hub message", { outgoing: false, hub: HUB_LEGACY, reactions: [] }),
  ],
};

let notify = { enabled: true, preview: true, sound: false, reactions: false };
const reactCalls = [];
const notifyCalls = [];
let eventCb = null;

const fakeState = () => ({
  me: { address: ME, username: "me", org_name: "", blurb: "", status: "available", status_at: null, has_picture: false, picture_at: null },
  hubs,
  notifications: { ...notify },
  stay_connected: null,
  push: null,
  file_background_hint: null,
  key_lost: null,
  key_storage: "keyring",
});

// Wire synthetic API methods (no Tauri IPC, no network)
Object.assign(api, {
  state: async () => fakeState(),
  uiState: async () => {},
  directory: async () => directory,
  chats: async () => [
    { peer: MAYA, last: msgsByPeer[MAYA][1], unread: 0, needs_answer: 0 },
    { peer: DAN, last: msgsByPeer[DAN][0], unread: 0, needs_answer: 0 },
  ],
  threads: async () => [],
  transfers: async () => ({ rows: [], next: null }),
  chat: async (peer) => msgsByPeer[peer] || [],
  loadOlder: async () => ({ added: 0, more: false, unreachable: [] }),
  message: async (id) => [...msgsByPeer[MAYA], ...msgsByPeer[DAN]].find((m) => m.id === id) || null,
  sendRoute: async (peer) => {
    const url = peer === DAN ? HUB_LEGACY : HUB_REACT;
    return { pinned: null, automatic: url, next: url, hubs: [{ url, online: true }] };
  },
  markRead: async () => {},
  draft: async () => null,
  setDraft: async () => {},
  draftAnswers: async () => null,
  setDraftAnswers: async () => {},
  cardAnswers: async () => [],
  composing: async () => {},
  picture: async () => null,
  blocked: async () => [],
  ownLockdown: async () => [],
  onEvent: async (cb) => { eventCb = cb; return () => {}; },
  react: async (id, emoji, op) => { reactCalls.push({ id, emoji, op }); },
  setNotifications: async (n) => {
    notify = { ...notify, ...n };
    notifyCalls.push({ ...notify });
    await store.refreshState();
  },
});

await store.startStore();
await settle(6);

const wrap = (platform, node) =>
  h(PlatformCtx.Provider, { value: platform },
    h(OsCtx.Provider, { value: platform === "desktop" ? "windows" : "android" },
      h(WebCtx.Provider, { value: false },
        h("div", null, node, h(CtxMenu, null), h(ToastProbe, null)))));

// ---------- 1. DESKTOP WIDTH (1000x700) ----------
Object.defineProperty(window, "innerWidth", { value: 1000, configurable: true, writable: true });
Object.defineProperty(window, "innerHeight", { value: 700, configurable: true, writable: true });

await render(wrap("desktop", h(Conversation, { peer: MAYA, onBack: () => {}, onInfo: () => {} })));
await settle(8);

const reactBtns = document.querySelectorAll('.msg-actions button[aria-label="React"]');
check("desktop: React hover action rendered enabled on reactions-capable hub messages",
  reactBtns.length === 2 && [...reactBtns].every((b) => !b.disabled));

const pills = document.querySelectorAll(".react-badge");
check("desktop: existing reactions render as aggregated .react-badge pills", pills.length === 2);
const minePill = [...pills].find((el) => el.classList.contains("mine"));
const peerPill = [...pills].find((el) => !el.classList.contains("mine"));
check("desktop: own reaction pill carries .mine class and peer pill does not", !!minePill && !!peerPill);

// Click own pill -> remove; click peer pill -> add
await click(minePill);
check("desktop: clicking own pill sends remove",
  reactCalls.at(-1)?.id === "m-peer-1" && reactCalls.at(-1)?.emoji === "❤️" && reactCalls.at(-1)?.op === "remove");
await click(peerPill);
check("desktop: clicking peer pill sends add",
  reactCalls.at(-1)?.id === "m-peer-1" && reactCalls.at(-1)?.emoji === "👍" && reactCalls.at(-1)?.op === "add");

// Click [React] action -> portal .react-picker opens on document.body and picks emoji
await click(reactBtns[0]);
const picker = document.querySelector(".react-picker");
check("desktop: clicking [React] opens .react-picker portal on document.body",
  !!picker && picker.parentElement === document.body);
const eyesBtn = [...(picker?.querySelectorAll(".react-pick") || [])].find((b) => b.textContent?.includes("👀"));
await click(eyesBtn);
check("desktop: choosing emoji in picker calls api.react and closes picker",
  reactCalls.at(-1)?.id === "m-peer-1" && reactCalls.at(-1)?.emoji === "👀" && reactCalls.at(-1)?.op === "add" && !document.querySelector(".react-picker"));

// Right-click message -> .ctx-reacts quick strip inside CtxMenu
const firstBubble = document.querySelector('.msg[data-id="m-peer-1"] .bubble');
await act(async () => {
  firstBubble.dispatchEvent(new window.MouseEvent("contextmenu", { bubbles: true, cancelable: true, clientX: 200, clientY: 200 }));
});
await settle(4);
const ctxReacts = document.querySelector(".ctx-reacts");
check("desktop: right-click context menu shows .ctx-reacts quick strip",
  !!ctxReacts && ctxReacts.querySelectorAll(".ctx-react").length >= 6);
const laughBtn = [...(ctxReacts?.querySelectorAll(".ctx-react") || [])].find((b) => b.textContent?.includes("😂"));
await click(laughBtn);
check("desktop: clicking quick emoji in context menu calls api.react and closes menu",
  reactCalls.at(-1)?.emoji === "😂" && reactCalls.at(-1)?.op === "add" && !document.querySelector(".ctx-reacts"));

// ReactionFailed event surfaces toast
await act(async () => {
  eventCb?.({ type: "reaction_failed", peer: MAYA, message_id: "m-peer-1", reason: "Too many reactions" });
});
await settle(4);
check("desktop: reaction_failed event shows user toast",
  document.getElementById("toasts")?.textContent?.includes("Too many reactions"));

// Legacy hub without "reactions" feature shows disabled [React] with update hint and disabled .ctx-react
await render(wrap("desktop", h(Conversation, { peer: DAN, onBack: () => {}, onInfo: () => {} })));
await settle(6);
const legacyReactBtn = document.querySelector('.msg-actions button[aria-label="React"]');
check("desktop: legacy hub renders disabled [React] button with update hint",
  !!legacyReactBtn && legacyReactBtn.disabled === true && /legacy needs an update for reactions\./.test(legacyReactBtn.title));
const legacyBubble = document.querySelector('.msg[data-id="m-legacy-1"] .bubble');
await act(async () => {
  legacyBubble.dispatchEvent(new window.MouseEvent("contextmenu", { bubbles: true, cancelable: true, clientX: 200, clientY: 200 }));
});
await settle(4);
const legacyCtxBtns = [...document.querySelectorAll(".ctx-reacts .ctx-react")];
check("desktop: legacy hub disables quick emojis in context menu with hub update hint",
  legacyCtxBtns.length === 0 || legacyCtxBtns.every((b) => b.disabled === true));
await act(async () => { closeMenu(); });

// MessageInfo shows Reactions attribution section
await render(wrap("desktop", h(MessageInfoBody, { m: msgsByPeer[MAYA][0] })));
await settle(4);
const infoText = document.body.textContent || "";
check("desktop: MessageInfo lists Reactions section with emoji and actor attribution",
  infoText.includes("Reactions") && infoText.includes("👍") && infoText.includes("maya") && infoText.includes("You"));

// Settings -> Notifications shows Reactions toggle OFF by default, disabled when master OFF
await render(wrap("desktop", h(SettingsSection, { tab: "notifications" })));
await settle(6);
const switches = [...document.querySelectorAll('button[role="switch"]')];
const reactSwitchRow = [...document.querySelectorAll(".set-row")].find((r) => r.textContent?.includes("Reactions"));
const reactSwitch = reactSwitchRow?.querySelector('button[role="switch"]');
check("settings: Reactions notification switch defaults to OFF and enabled when master ON",
  !!reactSwitch && reactSwitch.getAttribute("aria-checked") === "false" && !reactSwitch.disabled);
await click(reactSwitch);
check("settings: toggling Reactions switch calls api.setNotifications with reactions=true",
  notifyCalls.at(-1)?.reactions === true);
// Turn master notifications OFF -> Reactions switch becomes disabled
const masterSwitch = switches[0];
await click(masterSwitch);
await settle(4);
const reactSwitchAfter = [...document.querySelectorAll(".set-row")].find((r) => r.textContent?.includes("Reactions"))?.querySelector('button[role="switch"]');
check("settings: turning master Notifications OFF disables Reactions switch",
  !!reactSwitchAfter && reactSwitchAfter.disabled === true);

// ---------- 2. PHONE WIDTH (390x844, platform="android") ----------
Object.defineProperty(window, "innerWidth", { value: 390, configurable: true, writable: true });
Object.defineProperty(window, "innerHeight", { value: 844, configurable: true, writable: true });
notify = { enabled: true, preview: true, sound: false, reactions: false };
await act(async () => { await store.refreshState(); });

await render(wrap("android", h(Conversation, { peer: MAYA, onBack: () => {}, onInfo: () => {} })));
await settle(8);
check("phone: desktop hover [React] action is not rendered on Android",
  document.querySelectorAll('.msg-actions button[aria-label="React"]').length === 0);

// Long-press (pointerdown >= 450ms) selects message and opens mobile .react-strip
const phoneBubble = document.querySelector('.msg[data-id="m-peer-1"] .bubble');
await act(async () => {
  phoneBubble.dispatchEvent(new window.Event("pointerdown", { bubbles: true }));
  await new Promise((r) => setTimeout(r, 500));
  phoneBubble.dispatchEvent(new window.Event("pointerup", { bubbles: true }));
});
await settle(4);
const strip = document.querySelector(".react-strip");
check("phone: selecting a message opens mobile .react-strip quick bar",
  !!strip && strip.querySelectorAll(".react-strip-btn").length >= 6);
const checkBtn = [...(strip?.querySelectorAll(".react-strip-btn") || [])].find((b) => b.textContent?.includes("✅"));
await click(checkBtn);
check("phone: tapping emoji in .react-strip sends api.react and exits selection",
  reactCalls.at(-1)?.id === "m-peer-1" && reactCalls.at(-1)?.emoji === "✅" && reactCalls.at(-1)?.op === "add" && !document.querySelector(".react-strip"));

// Long-pressing a reaction pill on mobile opens .react-sheet attribution sheet; scrim closes it
const phonePill = document.querySelector(".react-badge");
await act(async () => {
  phonePill.dispatchEvent(new window.Event("pointerdown", { bubbles: true }));
  await new Promise((r) => setTimeout(r, 500));
});
await settle(4);
const sheet = document.querySelector(".react-sheet");
check("phone: long-pressing reaction pill opens mobile .react-sheet attribution sheet",
  !!sheet && (sheet.textContent || "").includes("Reactions") && (sheet.textContent || "").includes("maya") && (sheet.textContent || "").includes("You"));
await click(document.querySelector(".sheet-scrim"));
check("phone: tapping .sheet-scrim closes .react-sheet", !document.querySelector(".react-sheet"));

// ---------- 3. FULL EMOJI PICKER ("+" on .react-picker, .ctx-reacts, .react-strip) ----------
// 3a. Desktop: "+" in .react-picker -> searchable picker with recents (incl. quick-7) + skin tone + Enter/Escape
Object.defineProperty(window, "innerWidth", { value: 1000, configurable: true, writable: true });
Object.defineProperty(window, "innerHeight", { value: 700, configurable: true, writable: true });
await render(wrap("desktop", h(Conversation, { peer: MAYA, onBack: () => {}, onInfo: () => {} })));
await settle(8);

const reactBtnFull = document.querySelector('.msg[data-id="m-peer-1"] .msg-actions button[aria-label="React"]');
await click(reactBtnFull);
const morePickBtn = document.querySelector(".react-picker button.react-pick-more");
check("desktop: .react-picker renders '+' button after the 7 quick emojis", !!morePickBtn);
if (morePickBtn) {
  await click(morePickBtn);
}
await settle(4);
const fullPicker = document.querySelector(".emoji-picker");
const searchInput = fullPicker?.querySelector('input[type="search"]');
check("desktop: clicking '+' in .react-picker opens .emoji-picker portal with focused search field",
  !!fullPicker && fullPicker.parentElement === document.body && !!searchInput && document.activeElement === searchInput && !document.querySelector(".react-picker"));
const recentSectionText = fullPicker?.querySelector('[data-emoji-cat="recent"]')?.textContent || "";
check("desktop: Recently used section appears first with earlier quick-seven reactions",
  recentSectionText.includes("✅") && recentSectionText.includes("😂") && recentSectionText.includes("👀"));

// Search "rocket" + Enter reacts with 🚀 and closes picker
if (searchInput) {
  await act(async () => {
    const setter = Object.getOwnPropertyDescriptor(window.HTMLInputElement.prototype, "value").set;
    setter.call(searchInput, "rocket");
    searchInput.dispatchEvent(new window.Event("input", { bubbles: true }));
  });
  await settle(3);
  await act(async () => {
    searchInput.dispatchEvent(new window.KeyboardEvent("keydown", { key: "Enter", bubbles: true, cancelable: true }));
  });
  await settle(4);
}
check("desktop: searching 'rocket' and pressing Enter reacts with 🚀 and closes picker",
  reactCalls.at(-1)?.id === "m-peer-1" && reactCalls.at(-1)?.emoji === "🚀" && reactCalls.at(-1)?.op === "add" && !document.querySelector(".emoji-picker"));

// Reopen via context menu .ctx-reacts "+" -> skin-tone change persists & applies to tone-capable emoji, Escape closes
const bubbleFull = document.querySelector('.msg[data-id="m-peer-1"] .bubble');
await act(async () => {
  bubbleFull.dispatchEvent(new window.MouseEvent("contextmenu", { bubbles: true, cancelable: true, clientX: 200, clientY: 200 }));
});
await settle(4);
const ctxMoreBtn = document.querySelector(".ctx-reacts button.ctx-react-more");
check("desktop: .ctx-reacts renders '+' button after the 7 quick emojis", !!ctxMoreBtn && !ctxMoreBtn.disabled);
if (ctxMoreBtn) await click(ctxMoreBtn);
await settle(4);
const fullFromCtx = document.querySelector(".emoji-picker");
const firstRecentCell = fullFromCtx?.querySelector('[data-emoji-cat="recent"] button.ep-cell');
check("desktop: '+' in .ctx-reacts opens .emoji-picker with 🚀 first in Recently used",
  !!fullFromCtx && !document.querySelector(".ctx-reacts") && firstRecentCell?.textContent?.includes("🚀"));

const toneMediumBtn = fullFromCtx?.querySelector('[role="radiogroup"] button[data-tone="3"]');
if (toneMediumBtn) await click(toneMediumBtn);
await settle(3);
const tonedThumbs = [...(fullFromCtx?.querySelectorAll('[data-emoji-cat="people"] button.ep-cell') || [])]
  .find((b) => b.textContent === "👍🏽");
check("desktop: selecting Medium skin tone applies to tone-capable emojis (👍 -> 👍🏽)",
  !!tonedThumbs && toneMediumBtn?.getAttribute("aria-checked") === "true");
if (tonedThumbs) await click(tonedThumbs);
await settle(4);
check("desktop: clicking toned emoji reacts with 👍🏽 and closes picker",
  reactCalls.at(-1)?.emoji === "👍🏽" && reactCalls.at(-1)?.op === "add" && !document.querySelector(".emoji-picker"));

// Reopen and verify Escape closes picker + tone persisted
await click(document.querySelector('.msg[data-id="m-peer-1"] .msg-actions button[aria-label="React"]'));
const moreAgain = document.querySelector(".react-picker button.react-pick-more");
if (moreAgain) await click(moreAgain);
await settle(3);
const persistedTone = document.querySelector('.emoji-picker [role="radiogroup"] button[data-tone="3"]');
check("desktop: selected skin tone persists across picker reopens",
  persistedTone?.getAttribute("aria-checked") === "true");
await act(async () => {
  window.dispatchEvent(new window.KeyboardEvent("keydown", { key: "Escape", bubbles: true, cancelable: true }));
});
await settle(3);
check("desktop: Escape closes .emoji-picker", !document.querySelector(".emoji-picker"));

// 3a-ii. Literal emoji search: saved-tone mismatch, Enter submits exact literal, and mixed-tone sequence
const setSearchVal = (inp, val) => {
  const setter = Object.getOwnPropertyDescriptor(window.HTMLInputElement.prototype, "value").set;
  setter.call(inp, val);
  inp.dispatchEvent(new window.Event("input", { bubbles: true }));
};

// Medium tone (3) is currently persisted from above: pasting untoned 👍 must render 👍 and Enter submits 👍
await click(document.querySelector('.msg[data-id="m-peer-1"] .msg-actions button[aria-label="React"]'));
await click(document.querySelector(".react-picker button.react-pick-more"));
await settle(3);
const litSearch1 = document.querySelector('.emoji-picker input[type="search"]');
await act(async () => { setSearchVal(litSearch1, "👍"); });
await settle(3);
const litFirst1 = document.querySelector(".emoji-picker button.ep-cell")?.textContent;
await act(async () => {
  litSearch1.dispatchEvent(new window.KeyboardEvent("keydown", { key: "Enter", bubbles: true, cancelable: true }));
});
await settle(4);
check("desktop: with Medium tone saved, literal 👍 renders 👍 and Enter submits exact 👍",
  litFirst1 === "👍" && reactCalls.at(-1)?.emoji === "👍" && !document.querySelector(".emoji-picker"));
if (document.querySelector(".emoji-picker")) {
  await act(async () => { window.dispatchEvent(new window.KeyboardEvent("keydown", { key: "Escape", bubbles: true, cancelable: true })); });
  await settle(2);
}

// Pasting mixed-tone 🫱🏻‍🫲🏿 under Medium tone (3) renders 🫱🏻‍🫲🏿, Enter submits exact 🫱🏻‍🫲🏿, and records in recents
await click(document.querySelector('.msg[data-id="m-peer-1"] .msg-actions button[aria-label="React"]'));
await click(document.querySelector(".react-picker button.react-pick-more"));
await settle(3);
const litSearchMixed = document.querySelector('.emoji-picker input[type="search"]');
await act(async () => { setSearchVal(litSearchMixed, "🫱🏻‍🫲🏿"); });
await settle(3);
const litFirstMixed = document.querySelector(".emoji-picker button.ep-cell")?.textContent;
await act(async () => {
  litSearchMixed.dispatchEvent(new window.KeyboardEvent("keydown", { key: "Enter", bubbles: true, cancelable: true }));
});
await settle(4);
check("desktop: pasting mixed-tone 🫱🏻‍🫲🏿 renders 🫱🏻‍🫲🏿 and Enter submits exact 🫱🏻‍🫲🏿",
  litFirstMixed === "🫱🏻‍🫲🏿" && reactCalls.at(-1)?.emoji === "🫱🏻‍🫲🏿" && !document.querySelector(".emoji-picker"));
if (document.querySelector(".emoji-picker")) {
  await act(async () => { window.dispatchEvent(new window.KeyboardEvent("keydown", { key: "Escape", bubbles: true, cancelable: true })); });
  await settle(2);
}

// Switch saved tone back to Default (0), reopen, confirm 🫱🏻‍🫲🏿 is first in recents, then paste 👍🏽 -> Enter submits 👍🏽
await click(document.querySelector('.msg[data-id="m-peer-1"] .msg-actions button[aria-label="React"]'));
await click(document.querySelector(".react-picker button.react-pick-more"));
await settle(3);
const mixedInRecents = document.querySelector('.emoji-picker [data-emoji-cat="recent"] button.ep-cell')?.textContent;
const toneDefaultBtn = document.querySelector('.emoji-picker [role="radiogroup"] button[data-tone="0"]');
if (toneDefaultBtn) await click(toneDefaultBtn);
await settle(3);
const litSearch2 = document.querySelector('.emoji-picker input[type="search"]');
await act(async () => { setSearchVal(litSearch2, "👍🏽"); });
await settle(3);
const litFirst2 = document.querySelector(".emoji-picker button.ep-cell")?.textContent;
await act(async () => {
  litSearch2.dispatchEvent(new window.KeyboardEvent("keydown", { key: "Enter", bubbles: true, cancelable: true }));
});
await settle(4);
check("desktop: with Default tone saved, literal 👍🏽 renders 👍🏽 and Enter submits exact 👍🏽 (and mixed-tone stays in recents)",
  mixedInRecents === "🫱🏻‍🫲🏿" && litFirst2 === "👍🏽" && reactCalls.at(-1)?.emoji === "👍🏽" && !document.querySelector(".emoji-picker"));
if (document.querySelector(".emoji-picker")) {
  await act(async () => { window.dispatchEvent(new window.KeyboardEvent("keydown", { key: "Escape", bubbles: true, cancelable: true })); });
  await settle(2);
}

// Legacy hub: .ctx-react-more is disabled with hub-update hint
await render(wrap("desktop", h(Conversation, { peer: DAN, onBack: () => {}, onInfo: () => {} })));
await settle(6);
await act(async () => {
  document.querySelector('.msg[data-id="m-legacy-1"] .bubble').dispatchEvent(
    new window.MouseEvent("contextmenu", { bubbles: true, cancelable: true, clientX: 200, clientY: 200 }),
  );
});
await settle(4);
const legacyMore = document.querySelector(".ctx-reacts button.ctx-react-more");
check("desktop: legacy hub disables '+' button in .ctx-reacts with hub update hint",
  !!legacyMore && legacyMore.disabled === true && /legacy needs an update for reactions\./.test(legacyMore.title));
await act(async () => { closeMenu(); });

// 3b. Phone / narrow Web: "+" in .react-strip opens touch-friendly .sheet.emoji-sheet
Object.defineProperty(window, "innerWidth", { value: 390, configurable: true, writable: true });
Object.defineProperty(window, "innerHeight", { value: 844, configurable: true, writable: true });
await render(wrap("android", h(Conversation, { peer: MAYA, onBack: () => {}, onInfo: () => {} })));
await settle(8);
const phoneBubble2 = document.querySelector('.msg[data-id="m-peer-1"] .bubble');
await act(async () => {
  phoneBubble2.dispatchEvent(new window.Event("pointerdown", { bubbles: true }));
  await new Promise((r) => setTimeout(r, 500));
  phoneBubble2.dispatchEvent(new window.Event("pointerup", { bubbles: true }));
});
await settle(4);
const stripMoreBtn = document.querySelector(".react-strip button.react-strip-more");
check("phone: .react-strip renders '+' button after the 7 quick emojis", !!stripMoreBtn);
if (stripMoreBtn) await click(stripMoreBtn);
await settle(4);
const emojiSheet = document.querySelector(".sheet.emoji-sheet");
check("phone: tapping '+' in .react-strip opens touch-friendly .sheet.emoji-sheet",
  !!emojiSheet && !document.querySelector(".react-strip"));
const partyCell = [...(emojiSheet?.querySelectorAll("button.ep-cell") || [])].find((b) => b.textContent === "🎉");
if (partyCell) await click(partyCell);
await settle(4);
check("phone: tapping emoji in .sheet.emoji-sheet calls api.react and closes sheet",
  reactCalls.at(-1)?.id === "m-peer-1" && reactCalls.at(-1)?.emoji === "🎉" && reactCalls.at(-1)?.op === "add" && !document.querySelector(".sheet.emoji-sheet"));

await finish("hubchat-reactions-mounted-desktop-and-phone");
