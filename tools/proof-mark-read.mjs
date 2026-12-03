// "Mark read" context-menu entry for DMs in Hubchat (docket mark-read-context-menu-entry-for-dms-in-hubchat-a).
// Real ChatRows, RailRows, Conversation, Chats, ConvMenu, ContactRow and MessageView mounted in an isolated DOM
// with a synthetic API: nothing is opened, no window, no network, no live data or real clipboard.
// Run under the repository Job limiter (HUBCHAT_JOB_CONTAINED=1, an assigned C:/orgtree-build or S:/orgtree/build output).
// Phase green: every check passes. Phase red (HUBCHAT_PROOF_PHASE=red): M1-M9 fail and controls CT1-CT2 pass.
import fs from 'node:fs';
import path from 'node:path';
import {boot} from './symmetry-s4-harness.mjs';

const {mod, h, act, checks, settle, render, document, window} = await boot('mark-read-entry.tsx');
const {api, store, Chats, ChatRows, RailRows, ContactRow, Conversation, ConvMenu, MessageView, CtxMenu, closeMenu, PlatformCtx, WebCtx, ToastProbe} = mod;
for (const k of ['getComputedStyle', 'MutationObserver']) Object.defineProperty(globalThis, k, {value: k === 'getComputedStyle' ? window[k].bind(window) : window[k], configurable: true});
Object.defineProperty(globalThis, 'requestAnimationFrame', {value: f => setTimeout(f, 0), configurable: true, writable: true});
Object.defineProperty(globalThis, 'cancelAnimationFrame', {value: clearTimeout, configurable: true, writable: true});
window.HTMLElement.prototype.scrollIntoView = function () {};
Object.defineProperty(window.navigator, 'clipboard', {value: {writeText: async () => {}}, configurable: true});

const HUB = 'https://fixture.invalid';
const MAYA = 'maya.e71f2b', ORG = 'acme.4f2a9c', AGENT = 'claude.9b8a7c', READ_PEER = 'dan.112233';
const hubs = [{url: HUB, name: 'office', state: 'connected', error: null, retry_at_ms: null, max_attachment_bytes: 1e9, features: []}];
const directory = [
  {address: MAYA, kind: 'person', org_name: '', username: 'maya', blurb: '', online: true, last_seen: null, hubs: [HUB]},
  {address: ORG, kind: 'org', org_name: 'Alpha Works', username: '', blurb: '', online: true, last_seen: null, hubs: [HUB]},
  {address: AGENT, kind: 'chat', org_name: '', username: 'Claude Session', blurb: '', online: true, last_seen: null, hubs: [HUB]},
  {address: READ_PEER, kind: 'person', org_name: '', username: 'dan', blurb: '', online: true, last_seen: null, hubs: [HUB]},
];

const mkMsg = (id, peer, body, seen = false, outgoing = false, sec = 10) => ({
  id, peer, outgoing, body, hub: HUB, kind: null, reply_to: null,
  created_at: `2026-11-29T10:00:${String(sec).padStart(2, '0')}Z`,
  sent_at: null, received_at: null, state: outgoing ? 'sent' : 'received',
  attachments: [], error: null, seen, fetched_at: null, delivered_at: null, read_at: seen ? '2026-11-29T10:01:00Z' : null,
});

const listeners = new Set();
const emit = (ev) => { for (const fn of [...listeners]) fn(ev); };

let platform = 'desktop';
let failMarkRead = null;
const markReadCalls = [];
let chatMsgs = {};
const resetData = () => {
  markReadCalls.length = 0;
  failMarkRead = null;
  chatMsgs = {
    [MAYA]: [mkMsg('m1', MAYA, 'old read', true, false, 10), mkMsg('m2', MAYA, 'unread from maya 1', false, false, 20), mkMsg('m3', MAYA, 'unread from maya 2', false, false, 30)],
    [ORG]: [mkMsg('o1', ORG, 'unread from org', false, false, 25)],
    [AGENT]: [mkMsg('a1', AGENT, 'unread from agent', false, false, 28)],
    [READ_PEER]: [mkMsg('d1', READ_PEER, 'already read', true, false, 15)],
  };
};
resetData();

const unreadOf = (peer) => (chatMsgs[peer] ?? []).filter(m => !m.outgoing && !m.seen).length;
const chatSummaries = () => Object.entries(chatMsgs).map(([peer, list]) => ({
  peer, last: list[list.length - 1] ?? null, unread: unreadOf(peer), needs_answer: 0,
}));

Object.assign(api, {
  state: async () => ({me: {id: 'me', address: 'scratch.123456', name: 'Me', about: ''}, hubs, platform, recovery_saved: true, file_background_hint: null}),
  chats: async () => chatSummaries(),
  directory: async () => directory,
  transfers: async () => ({rows: [], next: null}),
  onEvent: async (fn) => { listeners.add(fn); return () => { listeners.delete(fn); }; },
  draft: async () => '',
  setDraft: async () => {},
  draftAnswers: async () => null,
  setDraftAnswers: async () => {},
  cardAnswers: async () => [],
  setupStatus: async () => null,
  sendRoute: async () => ({pinned: null, automatic: null, next: null, hubs: []}),
  loadOlder: async () => ({added: 0, more: [], unreachable: []}),
  chat: async (p, opts) => {
    const list = (chatMsgs[p] ?? []).map(m => ({...m}));
    if (opts?.before) {
      const idx = list.findIndex(m => m.id === opts.before.id);
      return idx <= 0 ? [] : list.slice(0, idx);
    }
    return list;
  },
  send: async () => {},
  markRead: async (peer) => {
    markReadCalls.push(peer);
    if (failMarkRead) throw new Error(failMarkRead);
    for (const m of chatMsgs[peer] ?? []) {
      if (!m.outgoing && !m.seen) { m.seen = true; m.read_at = '2026-11-29T10:05:00Z'; }
    }
    emit({type: 'chat', peer});
  },
  localOrgtreeOrgs: async () => [],
  orgtreeLinks: async () => false,
});

await act(async () => { await store.startStore(); });
await store.refreshAll();

const wait = (ms = 50) => act(async () => { await new Promise(r => setTimeout(r, ms)); });
const items = () => [...document.querySelectorAll('[role="menuitem"]')];
const labels = () => items().map(e => e.textContent.trim());
const pick = (label) => items().find(e => e.textContent.trim() === label);
const hasDoneAllIcon = (el) => !!el?.querySelector('svg path[d^="M18 7l-1.41-1.41-6.34 6.34"]');
const toasts = () => document.getElementById('toasts')?.textContent ?? '';
const json = JSON.stringify;
const noop = () => {};
const check = (name, ok) => { checks.push({name, ok: !!ok}); console.log((ok ? 'PASS ' : 'FAIL ') + name); };
const group = async (id, fn) => {
  try { await fn(); }
  catch (e) { check(id + ' threw: ' + (e?.message || e), false); }
  finally {
    await act(async () => { closeMenu(); });
    resetData();
    await act(async () => { await store.refreshAll(); });
  }
};
const rightClick = async (el) => {
  await act(async () => { el.dispatchEvent(new window.MouseEvent('contextmenu', {bubbles: true, cancelable: true, clientX: 30, clientY: 30})); });
  await settle();
};
const clickEl = async (el) => {
  if (!el) return;
  await act(async () => { el.click(); await Promise.resolve(); });
  await wait(60);
};
const rowByName = (name) => [...document.querySelectorAll('.crow')].find(r => r.textContent.includes(name));

// M1: Desktop chat-list row with unread > 0 (person, org, agent): placement, icon, effect, no open
await group('M1', async () => {
  platform = 'desktop';
  const opened = [];
  const renderRows = async () => {
    await render(h(PlatformCtx.Provider, {value: 'desktop'}, h(CtxMenu), h(ToastProbe),
      h(ChatRows, {rows: store.getSnap().chats, selected: null, onOpen: p => opened.push(p), onInfo: noop, onCloseDm: noop})));
    await wait();
  };
  await renderRows();
  await rightClick(rowByName('maya'));
  const got = labels();
  const mr = pick('Mark read');
  check('M1 desktop unread chat-row menu puts Mark read first in chat block (above Re-fetch older messages)',
    json(got) === '["Open","Contact info","Copy mention","New thread…","Mark read","Re-fetch older messages","Close DM","Block"]');
  check('M1 Mark read shows the existing read double-check icon (done_all)', hasDoneAllIcon(mr));
  await clickEl(mr);
  await renderRows();
  check('M1 selecting Mark read calls api.markRead(person), clears unread, leaves others unread, opens nothing',
    json(markReadCalls) === json([MAYA]) && unreadOf(MAYA) === 0 && unreadOf(ORG) === 1 && unreadOf(AGENT) === 1 && opened.length === 0);

  // Org and Agent chats alike
  await rightClick(rowByName('Alpha Works'));
  check('M1 unread org chat row offers Mark read above Re-fetch older messages', labels()[3] === 'Mark read' && labels()[4] === 'Re-fetch older messages');
  await clickEl(pick('Mark read'));
  await renderRows();
  await rightClick(rowByName('Claude Session'));
  check('M1 unread agent chat row offers Mark read above Re-fetch older messages', labels()[3] === 'Mark read' && labels()[4] === 'Re-fetch older messages');
  await clickEl(pick('Mark read'));
  check('M1 org and agent Mark read clear unread without opening',
    json(markReadCalls) === json([MAYA, ORG, AGENT]) && unreadOf(ORG) === 0 && unreadOf(AGENT) === 0 && opened.length === 0);
});

// M2: Desktop chat-list row with unread === 0 hides Mark read completely
await group('M2', async () => {
  platform = 'desktop';
  await render(h(PlatformCtx.Provider, {value: 'desktop'}, h(CtxMenu),
    h(ChatRows, {rows: store.getSnap().chats, selected: null, onOpen: noop, onInfo: noop, onCloseDm: noop})));
  await wait();
  await rightClick(rowByName('dan'));
  check('M2 read chat row hides Mark read (not disabled, absent)',
    json(labels()) === '["Open","Contact info","Copy mention","New thread…","Re-fetch older messages","Close DM","Block"]');
  await act(async () => { closeMenu(); });
  // After marking maya read, re-opening her menu hides Mark read too
  await rightClick(rowByName('maya'));
  const before = labels();
  await clickEl(pick('Mark read'));
  await render(h(PlatformCtx.Provider, {value: 'desktop'}, h(CtxMenu),
    h(ChatRows, {rows: store.getSnap().chats, selected: null, onOpen: noop, onInfo: noop, onCloseDm: noop})));
  await wait();
  await rightClick(rowByName('maya'));
  check('M2 after Mark read, menu hides Mark read', before.includes('Mark read') && !labels().includes('Mark read'));
});

// M3: Desktop collapsed rail row
await group('M3', async () => {
  platform = 'desktop';
  const opened = [];
  await render(h(PlatformCtx.Provider, {value: 'desktop'}, h(CtxMenu),
    h(RailRows, {rows: store.getSnap().chats, selected: null, onOpen: p => opened.push(p), onInfo: noop, onCloseDm: noop})));
  await wait();
  const mayaRail = document.querySelector('.rrow[title="maya"]');
  const danRail = document.querySelector('.rrow[title="dan"]');
  await rightClick(mayaRail);
  check('M3 unread rail row puts Mark read above Re-fetch older messages with done_all icon',
    json(labels()) === '["Open","Contact info","Copy mention","New thread…","Mark read","Re-fetch older messages","Close DM","Block"]' && hasDoneAllIcon(pick('Mark read')));
  await clickEl(pick('Mark read'));
  check('M3 rail Mark read calls api.markRead and opens nothing', json(markReadCalls) === json([MAYA]) && unreadOf(MAYA) === 0 && opened.length === 0);
  await rightClick(danRail);
  check('M3 read rail row hides Mark read', !labels().includes('Mark read'));
});

// M4: Desktop chat header menu (who + avatar), clears unread and .newmark without scrolling
await group('M4', async () => {
  platform = 'desktop';
  await render(h(PlatformCtx.Provider, {value: 'desktop'}, h(CtxMenu), h(ToastProbe),
    h(Conversation, {key: 'hdr-maya', peer: MAYA, onBack: noop, onInfo: noop, onOpenAddr: noop, onContact: noop, onCloseDm: noop})));
  await wait(80);
  const tl = document.querySelector('.timeline');
  tl.scrollTop = 123;
  check('M4 precondition: open unread chat renders .newmark', !!document.querySelector('.newmark'));
  await rightClick(document.querySelector('.conv-head .who'));
  check('M4 header .who menu puts Mark read above Re-fetch older messages with done_all icon',
    json(labels()) === '["Contact info","Copy mention","New thread…","Mark read","Re-fetch older messages","Close DM","Block"]' && hasDoneAllIcon(pick('Mark read')));
  await act(async () => { closeMenu(); });
  await rightClick(document.querySelector('.conv-head .conv-av'));
  check('M4 header avatar menu offers the same Mark read entry',
    json(labels()) === '["Contact info","Copy mention","New thread…","Mark read","Re-fetch older messages","Close DM","Block"]');
  await clickEl(pick('Mark read'));
  check('M4 header Mark read calls api.markRead, clears .newmark, and does not scroll',
    json(markReadCalls) === json([MAYA]) && unreadOf(MAYA) === 0 && !document.querySelector('.newmark') && tl.scrollTop === 123);
  await rightClick(document.querySelector('.conv-head .who'));
  check('M4 header menu hides Mark read once unread is 0',
    json(labels()) === '["Contact info","Copy mention","New thread…","Re-fetch older messages","Close DM","Block"]');
});

// M5: Android chat-list long-press sheet
await group('M5', async () => {
  platform = 'android';
  await act(async () => { await store.refreshAll(); });
  const went = [];
  await render(h(PlatformCtx.Provider, {value: 'android'}, h(CtxMenu), h(ToastProbe),
    h(Chats, {key: 'and-chats', go: s => went.push(s), close: noop})));
  await wait(80);
  await rightClick(rowByName('maya'));
  check('M5 Android long-press sheet on unread row puts Mark read above Re-fetch older messages with done_all icon',
    !!document.querySelector('.sheet') && json(labels()) === '["Open","Contact info","Copy mention","New thread…","Mark read","Re-fetch older messages","Close DM","Block"]' && hasDoneAllIcon(pick('Mark read')));
  await clickEl(pick('Mark read'));
  check('M5 Android long-press Mark read calls api.markRead, clears unread, does not navigate',
    json(markReadCalls) === json([MAYA]) && unreadOf(MAYA) === 0 && went.length === 0);
  await rightClick(rowByName('dan'));
  check('M5 Android long-press sheet on read row hides Mark read', !labels().includes('Mark read'));
});

// M6: Android chat More menu (ConvMenu)
await group('M6', async () => {
  platform = 'android';
  await act(async () => { await store.refreshAll(); });
  let closed = 0;
  await render(h(PlatformCtx.Provider, {value: 'android'}, h(ToastProbe),
    h(ConvMenu, {peer: MAYA, onContact: noop, onClose: () => { closed++; }, onCloseDm: noop})));
  await wait(50);
  const got = labels();
  const mrIdx = got.indexOf('Mark read');
  const rfIdx = got.indexOf('Re-fetch older messages');
  check('M6 Android ConvMenu on unread chat shows Mark read right above Re-fetch older messages with done_all icon',
    mrIdx >= 0 && rfIdx === mrIdx + 1 && hasDoneAllIcon(pick('Mark read')));
  await clickEl(pick('Mark read'));
  check('M6 Android ConvMenu Mark read closes sheet, calls api.markRead, clears unread',
    closed === 1 && json(markReadCalls) === json([MAYA]) && unreadOf(MAYA) === 0);

  await render(h(PlatformCtx.Provider, {value: 'android'}, h(ToastProbe),
    h(ConvMenu, {peer: READ_PEER, onContact: noop, onClose: noop, onCloseDm: noop})));
  await wait(50);
  check('M6 Android ConvMenu on read chat hides Mark read', !labels().includes('Mark read'));
});

// M7: Hubchat Web (same shared menu block on desktop & mobile layouts)
await group('M7', async () => {
  platform = 'desktop';
  const opened = [];
  await render(h(WebCtx.Provider, {value: true}, h(PlatformCtx.Provider, {value: 'desktop'}, h(CtxMenu), h(ToastProbe),
    h(ChatRows, {rows: store.getSnap().chats, selected: null, onOpen: p => opened.push(p), onInfo: noop, onCloseDm: noop}))));
  await wait();
  await rightClick(rowByName('maya'));
  check('M7 Hubchat Web desktop chat row offers Mark read when unread',
    json(labels()) === '["Open","Contact info","Copy mention","New thread…","Mark read","Re-fetch older messages","Close DM","Block"]');
  await clickEl(pick('Mark read'));
  check('M7 Hubchat Web Mark read clears unread without opening', json(markReadCalls) === json([MAYA]) && unreadOf(MAYA) === 0 && opened.length === 0);

  platform = 'android';
  await render(h(WebCtx.Provider, {value: true}, h(PlatformCtx.Provider, {value: 'android'}, h(ToastProbe),
    h(ConvMenu, {peer: ORG, onContact: noop, onClose: noop, onCloseDm: noop}))));
  await wait();
  check('M7 Hubchat Web mobile ConvMenu offers Mark read above Re-fetch older messages',
    labels().indexOf('Mark read') >= 0 && labels().indexOf('Re-fetch older messages') === labels().indexOf('Mark read') + 1);
});

// M8: Opening a chat after marking it read via row menu shows no .newmark divider
await group('M8', async () => {
  platform = 'desktop';
  await render(h(PlatformCtx.Provider, {value: 'desktop'}, h(CtxMenu),
    h(ChatRows, {rows: store.getSnap().chats, selected: null, onOpen: noop, onInfo: noop, onCloseDm: noop})));
  await wait();
  await rightClick(rowByName('maya'));
  await clickEl(pick('Mark read'));
  await render(h(PlatformCtx.Provider, {value: 'desktop'}, h(CtxMenu),
    h(Conversation, {key: 'after-mr', peer: MAYA, onBack: noop, onInfo: noop, onOpenAddr: noop, onContact: noop, onCloseDm: noop})));
  await wait(80);
  check('M8 opening chat after Mark read shows no .newmark divider and unread is 0',
    unreadOf(MAYA) === 0 && !document.querySelector('.newmark'));
});

// M9: Failure toast and state preservation when api.markRead fails
await group('M9', async () => {
  platform = 'desktop';
  failMarkRead = 'database locked';
  await render(h(PlatformCtx.Provider, {value: 'desktop'}, h(CtxMenu), h(ToastProbe),
    h(Conversation, {key: 'fail-maya', peer: MAYA, onBack: noop, onInfo: noop, onOpenAddr: noop, onContact: noop, onCloseDm: noop})));
  await wait(80);
  await rightClick(document.querySelector('.conv-head .who'));
  await clickEl(pick('Mark read'));
  check('M9 failed markRead shows error toast and keeps unread + .newmark',
    /database locked/.test(toasts()) && unreadOf(MAYA) === 2 && !!document.querySelector('.newmark'));
});

// CT1: Control — individual message bubble never gets "Mark read"
await group('CT1', async () => {
  platform = 'desktop';
  await render(h(PlatformCtx.Provider, {value: 'desktop'}, h(CtxMenu),
    h(MessageView, {m: chatMsgs[MAYA][1], first: true, peerName: 'maya', peerKind: 'person', quoted: undefined, hover: false,
      onReply: noop, onInfo: noop, onDelete: noop, onJump: noop, onOpenAddr: noop})));
  await wait();
  await rightClick(document.querySelector('.bubble'));
  check('CT1 message bubble context menu never includes Mark read', labels().length > 0 && !labels().includes('Mark read'));
});

// CT2: Control — Directory / New chat ContactRow never gets "Mark read" even when peer has unread chat
await group('CT2', async () => {
  platform = 'desktop';
  await render(h(PlatformCtx.Provider, {value: 'desktop'}, h(CtxMenu),
    h(ContactRow, {c: directory[0], hubs, onOpen: noop, onInfo: noop})));
  await wait();
  await rightClick(document.querySelector('.nc-row'));
  check('CT2 Directory ContactRow menu stays Message, Contact info, Copy mention, Block (no Mark read)',
    json(labels()) === '["Message","Contact info","Copy mention","New thread…","Block"]');
});

const out = process.env.HUBCHAT_RENDERER_OUT;
if (process.env.HUBCHAT_RENDERER_EVIDENCE) fs.writeFileSync(process.env.HUBCHAT_RENDERER_EVIDENCE, JSON.stringify({checks}, null, 2));
fs.writeFileSync(path.join(out, 'result.json'), JSON.stringify({
  passed: checks.every(c => c.ok), checks,
  scope: 'Mounted Hubchat desktop, rail, header, Android sheet, ConvMenu, Web and controls with synthetic API; no live hub or OS window',
}, null, 2));
const failed = [...new Set(checks.filter(c => !c.ok).map(c => c.name.split(' ')[0]))].sort();
const expectedRed = ['M1', 'M2', 'M3', 'M4', 'M5', 'M6', 'M7', 'M8', 'M9'];
console.log('failed ids: ' + json(failed));
await act(async () => { closeMenu(); });
window.close();
process.exit(process.env.HUBCHAT_PROOF_PHASE === 'red' ? (json(failed) === json(expectedRed) ? 0 : 1) : (checks.every(c => c.ok) ? 0 : 1));
