// Unsend an unread message in Hubchat (docket cancel-sending-a-message-until-it-is-read-mail-h).
// Real Conversation, ChatRows, MessageView, Composer and CtxMenu mounted in an isolated DOM with a synthetic API:
// nothing is opened, no window, no network, no live data or real clipboard.
// Run under the repository Job limiter (HUBCHAT_JOB_CONTAINED=1, an assigned C:/orgtree-build or S:/orgtree/build output).
// Phase green: every check passes. Phase red (HUBCHAT_PROOF_PHASE=red): new checks fail and control CT1 passes.
import fs from 'node:fs';
import path from 'node:path';
import {boot} from './symmetry-s4-harness.mjs';

const {mod, h, act, checks, settle, render, document, window} = await boot('cancel-send-entry.tsx');
const {api, store, answers, cancelsend, Conversation, ChatRows, CtxMenu, closeMenu, OsCtx, PlatformCtx, WebCtx, ToastProbe, toastHistory, clearToastLog} = mod;
for (const k of ['getComputedStyle', 'MutationObserver']) Object.defineProperty(globalThis, k, {value: k === 'getComputedStyle' ? window[k].bind(window) : window[k], configurable: true});
Object.defineProperty(globalThis, 'requestAnimationFrame', {value: f => setTimeout(f, 0), configurable: true, writable: true});
Object.defineProperty(globalThis, 'cancelAnimationFrame', {value: clearTimeout, configurable: true, writable: true});
window.HTMLElement.prototype.scrollIntoView = function () {};
Object.defineProperty(window.navigator, 'clipboard', {value: {writeText: async () => {}}, configurable: true});
if (!URL.createObjectURL) URL.createObjectURL = () => 'blob:fake-preview';
if (!URL.revokeObjectURL) URL.revokeObjectURL = () => {};

const HUB_NEW = 'https://new-hub.invalid';
const HUB_OLD = 'https://old-hub.invalid';
const MAYA = 'maya.e71f2b';
const OLD_PEER = 'dan.112233';

const hubs = [
  {url: HUB_NEW, name: 'modern', state: 'connected', error: null, retry_at_ms: null, max_attachment_bytes: 1e9, features: ['sync', 'delete', 'cancel_send']},
  {url: HUB_OLD, name: 'legacy', state: 'connected', error: null, retry_at_ms: null, max_attachment_bytes: 1e9, features: ['sync', 'delete']},
];
const directory = [
  {address: MAYA, kind: 'person', org_name: '', username: 'maya', blurb: '', online: true, last_seen: null, hubs: [HUB_NEW]},
  {address: OLD_PEER, kind: 'person', org_name: '', username: 'dan', blurb: '', online: true, last_seen: null, hubs: [HUB_OLD]},
];

const mkMsg = (id, peer, body, opts = {}) => ({
  id,
  peer,
  outgoing: opts.outgoing ?? true,
  body,
  hub: opts.hub === undefined ? HUB_NEW : opts.hub,
  kind: opts.kind ?? null,
  reply_to: opts.reply_to ?? null,
  replies: opts.replies,
  question: opts.question,
  answers: opts.answers,
  created_at: `2026-12-06T12:00:${String(opts.sec ?? 10).padStart(2, '0')}Z`,
  sent_at: null,
  received_at: null,
  state: opts.state ?? 'sent',
  attachments: opts.attachments ?? [],
  error: opts.error ?? null,
  seen: opts.seen ?? true,
  fetched_at: opts.state === 'fetched' ? '2026-12-06T12:00:11Z' : null,
  delivered_at: opts.state === 'delivered' || opts.state === 'read' ? '2026-12-06T12:00:12Z' : null,
  read_at: opts.read_at !== undefined ? opts.read_at : (opts.state === 'read' ? '2026-12-06T12:00:15Z' : null),
});

const photoAtt = (local_id, name = 'pic.png') => ({
  local_id,
  hub_id: 'h-' + local_id,
  hub: HUB_NEW,
  name,
  bytes: 1234,
  state: 'ready',
  saved_path: 'C:/fake/' + name,
  source: 'C:/fake/' + name,
  error: null,
});

const listeners = new Set();
const emit = (ev) => { for (const fn of [...listeners]) fn(ev); };

let platform = 'desktop';
let os = 'windows';
let isWebMode = false;
let cancelFail = null;
let cancelMissingAtts = [];
const cancelCalls = [];
let chatMsgs = {};
let drafts = {};
let draftAnswers = {};
let sendGate = null;

const resetData = () => {
  platform = 'desktop';
  os = 'windows';
  isWebMode = false;
  cancelCalls.length = 0;
  cancelFail = null;
  cancelMissingAtts = [];
  sendGate = null;
  drafts = {};
  draftAnswers = {};
  chatMsgs = {
    [MAYA]: [
      mkMsg('m-in', MAYA, 'hello from maya', {outgoing: false, state: 'received', seen: true, sec: 1}),
      mkMsg('m-q', MAYA, 'Ship today?', {outgoing: false, state: 'received', seen: true, kind: 'question', question: {options: ['Yes', 'Wait'], multiple: false}, sec: 2}),
      mkMsg('m-read', MAYA, 'already read msg', {outgoing: true, state: 'read', sec: 3}),
      mkMsg('m-fail', MAYA, 'failed msg', {outgoing: true, state: 'failed', error: 'hub refused', sec: 4}),
      mkMsg('m-queued', MAYA, 'queued msg', {outgoing: true, state: 'queued', hub: null, sec: 5}),
      mkMsg('m-sent', MAYA, 'sent unread msg', {outgoing: true, state: 'sent', sec: 6}),
      mkMsg('m-deliv', MAYA, 'delivered unread msg', {outgoing: true, state: 'delivered', sec: 7}),
      mkMsg('m-photo', MAYA, '', {outgoing: true, state: 'sent', attachments: [photoAtt('att-1')], sec: 8}),
      mkMsg('m-photo-read', MAYA, '', {outgoing: true, state: 'read', attachments: [photoAtt('att-2')], sec: 9}),
    ],
    [OLD_PEER]: [
      mkMsg('m-old-sent', OLD_PEER, 'old hub sent', {outgoing: true, state: 'sent', hub: HUB_OLD, sec: 1}),
      mkMsg('m-old-queued', OLD_PEER, 'old hub queued', {outgoing: true, state: 'queued', hub: null, sec: 2}),
    ],
  };
};
resetData();

const chatSummaries = () => Object.entries(chatMsgs)
  .filter(([, list]) => list.length > 0)
  .map(([peer, list]) => ({
    peer,
    last: list[list.length - 1],
    unread: list.filter(m => !m.outgoing && !m.seen).length,
    needs_answer: 0,
  }));

Object.assign(api, {
  state: async () => ({me: {id: 'me', address: 'scratch.123456', name: 'Me', about: ''}, hubs, platform, recovery_saved: true, file_background_hint: null}),
  chats: async () => chatSummaries(),
  directory: async () => directory,
  threads: async () => [],
  transfers: async () => ({rows: [], next: null}),
  onEvent: async (fn) => { listeners.add(fn); return () => { listeners.delete(fn); }; },
  draft: async (peer) => drafts[peer] ?? '',
  setDraft: async (peer, body) => { drafts[peer] = body; },
  draftAnswers: async (peer) => draftAnswers[peer] ?? {replies: [], picks: {}},
  setDraftAnswers: async (peer, a) => { draftAnswers[peer] = a; },
  cardAnswers: async (peer, ids) => {
    const set = new Set(ids || []);
    return (chatMsgs[peer] ?? []).filter(m => {
      if (set.has(m.id) && m.kind === 'question') return true;
      const rids = m.replies?.length > 1 ? m.replies : (m.reply_to ? [m.reply_to] : []);
      return rids.some(id => set.has(id)) || (m.answers ?? []).some(a => set.has(a.question));
    }).map(m => ({...m}));
  },
  setupStatus: async () => null,
  sendRoute: async () => ({pinned: null, automatic: null, next: null, hubs: []}),
  loadOlder: async () => ({added: 0, more: [], unreachable: []}),
  composing: async () => {},
  chat: async (p, opts) => {
    const list = (chatMsgs[p] ?? []).map(m => ({...m}));
    if (opts?.before) {
      const idx = list.findIndex(m => m.id === opts.before.id);
      return idx <= 0 ? [] : list.slice(0, idx);
    }
    return list;
  },
  message: async (id) => {
    for (const list of Object.values(chatMsgs)) {
      const hit = list.find(m => m.id === id);
      if (hit) return {...hit};
    }
    return null;
  },
  send: async (m) => {
    if (sendGate) await sendGate;
    chatMsgs[m.peer] = [...(chatMsgs[m.peer] ?? []), mkMsg(m.id, m.peer, m.body, {
      outgoing: true,
      state: 'sent',
      reply_to: m.reply_to ?? null,
      replies: m.replies,
      answers: m.answers,
      attachments: (m.attachments ?? []).map((a, i) => ({
        local_id: 'att-sent-' + i,
        hub_id: 'h-' + i,
        hub: HUB_NEW,
        name: a.name,
        bytes: a.bytes,
        state: 'uploaded',
        saved_path: null,
        source: a.source,
        error: null,
      })),
      sec: 50,
    })];
    emit({type: 'chat', peer: m.peer});
  },
  cancelMessage: async (id) => {
    cancelCalls.push(id);
    if (typeof cancelFail === 'function') return await cancelFail(id);
    if (cancelFail && typeof cancelFail === 'object') return cancelFail;
    if (cancelFail) throw new Error(cancelFail);
    for (const [peer, list] of Object.entries(chatMsgs)) {
      const idx = list.findIndex(m => m.id === id);
      if (idx >= 0) {
        const [removed] = list.splice(idx, 1);
        emit({type: 'chat_filled', peer});
        const keptAtts = (removed.attachments ?? [])
          .filter(a => !cancelMissingAtts.includes(a.name))
          .map(a => ({name: a.name, bytes: a.bytes, source: a.source || ('C:/staged/' + a.name)}));
        const missing = (removed.attachments ?? [])
          .filter(a => cancelMissingAtts.includes(a.name))
          .map(a => a.name);
        return {
          peer,
          body: removed.body,
          reply_to: removed.reply_to ?? null,
          replies: removed.replies ?? [],
          answers: removed.answers ?? [],
          attachments: keptAtts,
          missing_attachments: missing,
        };
      }
    }
    throw new Error('Message not found');
  },
  markRead: async () => {},
  localOrgtreeOrgs: async () => [],
  orgtreeLinks: async () => false,
  fileInfo: async (src) => ({name: src.split(/[\\/]/).pop() || 'file.bin', bytes: 321}),
  filePreview: async () => new Uint8Array([137, 80, 78, 71]).buffer,
  attachmentPreview: async () => new Uint8Array([137, 80, 78, 71]).buffer,
  mediaUrl: async () => 'data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==',
});

await act(async () => { await store.startStore(); });
await store.refreshAll();

const wait = (ms = 60) => act(async () => { await new Promise(r => setTimeout(r, ms)); });
const items = () => [...document.querySelectorAll('[role="menuitem"]')];
const labels = () => items().map(e => e.textContent.trim());
const pick = (label) => items().find(e => e.textContent.trim() === label);
const hasUndoIcon = (el) => !!el?.querySelector('svg path[d^="M12.5 8c-2.65 0-5.05.99-6.9 2.6L2 7v9h9"]');
const toasts = () => document.getElementById('toasts')?.textContent ?? '';
const composerTa = () => document.querySelector('.composer textarea');
const noop = () => {};
const check = (name, ok) => { checks.push({name, ok: !!ok}); console.log((ok ? 'PASS ' : 'FAIL ') + name); };

const group = async (id, fn) => {
  try { await fn(); }
  catch (e) { check(id + ' threw: ' + (e?.message || e), false); }
  finally {
    await act(async () => { closeMenu(); });
    answers.forgetDraftAnswers();
    resetData();
    await act(async () => {
      await store.refreshAll();
      emit({type: 'chat_filled', peer: MAYA});
      emit({type: 'chat_filled', peer: OLD_PEER});
    });
    await render(null);
    await wait(50);
  }
};

const rightClick = async (el) => {
  await act(async () => { el.dispatchEvent(new window.MouseEvent('contextmenu', {bubbles: true, cancelable: true, clientX: 40, clientY: 40})); });
  await settle();
};

const clickEl = async (el) => {
  if (!el) return;
  await act(async () => { el.click(); });
  await settle();
};

const typeInBox = async (val) => {
  const ta = composerTa();
  const setter = Object.getOwnPropertyDescriptor(window.HTMLTextAreaElement.prototype, 'value').set;
  await act(async () => {
    setter.call(ta, val);
    ta.dispatchEvent(new window.Event('input', {bubbles: true}));
  });
  await settle();
};

const keyInBox = async (key, opts = {}) => {
  const ta = composerTa();
  await act(async () => {
    ta.dispatchEvent(new window.KeyboardEvent('keydown', {key, bubbles: true, cancelable: true, ...opts}));
  });
  await settle();
};

const LiveChatRows = ({selected}) => {
  const snap = store.useSnap();
  return h('div', {id: 'proof-chat-rows'}, h(ChatRows, {rows: snap.chats, selected, onOpen: noop, onInfo: noop, onCloseDm: noop}));
};

const wrap = (children) => h(OsCtx.Provider, {value: os},
  h(PlatformCtx.Provider, {value: platform},
    h(WebCtx.Provider, {value: isWebMode}, h('div', null, children, h(CtxMenu), h(ToastProbe)))));

const mountConv = async (peer = MAYA) => {
  await render(wrap(h('div', null,
    h(LiveChatRows, {selected: peer}),
    h(Conversation, {peer, onBack: noop, onContact: noop, onMenu: noop, onOpenAddr: noop, onContactInfo: noop}),
  )));
  await wait(80);
};

// CT1: Positive control — desktop right-click has standard entries and hover bar stays clean (no Unsend)
await group('CT1', async () => {
  await mountConv(MAYA);
  const row = document.getElementById('m-m-sent');
  const bubble = row?.querySelector('.bubble');
  const hoverTitles = [...(row?.querySelectorAll('.msg-actions button') ?? [])].map(b => b.getAttribute('title'));
  await rightClick(bubble);
  const L = labels();
  check('CT1 control: desktop menu has Reply, Copy text, Message info; hover bar has no Unsend',
    L.includes('Reply') && L.includes('Copy text') && L.includes('Message info') && !hoverTitles.includes('Unsend'));
});

// C1: Desktop right-click shows "Unsend" (undo icon, danger/bad style) on queued, sent, delivered
await group('C1', async () => {
  await mountConv(MAYA);
  for (const id of ['m-queued', 'm-sent', 'm-deliv']) {
    const bubble = document.getElementById('m-' + id)?.querySelector('.bubble');
    await rightClick(bubble);
    const L = labels();
    const item = pick('Unsend');
    const infoIdx = L.indexOf('Message info');
    const unsendIdx = L.indexOf('Unsend');
    check(`C1 ${id}: shows "Unsend" with undo icon & danger class after Message info`,
      !!item && unsendIdx > infoIdx && hasUndoIcon(item) && item.classList.contains('bad'));
    await act(async () => { closeMenu(); });
  }
});

// C2: Hidden on read, failed, incoming, and sent on older hub without cancel_send (still shown on queued)
await group('C2', async () => {
  await mountConv(MAYA);
  for (const id of ['m-read', 'm-fail', 'm-in']) {
    const bubble = document.getElementById('m-' + id)?.querySelector('.bubble');
    await rightClick(bubble);
    check(`C2 ${id}: "Unsend" hidden`, !pick('Unsend'));
    await act(async () => { closeMenu(); });
  }
  await mountConv(OLD_PEER);
  await rightClick(document.getElementById('m-m-old-sent')?.querySelector('.bubble'));
  check('C2 old-hub sent without cancel_send feature: "Unsend" hidden', !pick('Unsend'));
  await act(async () => { closeMenu(); });
  await rightClick(document.getElementById('m-m-old-queued')?.querySelector('.bubble'));
  check('C2 old-hub queued (local only): "Unsend" shown', !!pick('Unsend'));
});

// C3: Clicking "Unsend" acts immediately (no modal), removes row completely (no placeholder),
// falls back chat preview, toasts "Message unsent", and restores text + attachments + replies + question picks!
await group('C3', async () => {
  chatMsgs[MAYA] = [
    mkMsg('m-in', MAYA, 'hello from maya', {outgoing: false, state: 'received', seen: true, sec: 1}),
    mkMsg('m-q', MAYA, 'Ship today?', {outgoing: false, state: 'received', seen: true, kind: 'question', question: {options: ['Yes', 'Wait'], multiple: false}, sec: 2}),
    mkMsg('m-prev', MAYA, 'previous message', {outgoing: true, state: 'read', sec: 3}),
    mkMsg('m-last', MAYA, 'unsend me @net:maya.e71f2b', {
      outgoing: true,
      state: 'delivered',
      reply_to: 'm-in',
      replies: ['m-in', 'm-q'],
      answers: [{question: 'm-q', picked: ['Yes']}],
      attachments: [photoAtt('att-restore', 'diagram.png')],
      sec: 4,
    }),
  ];
  await act(async () => {
    await store.refreshAll();
    emit({type: 'chat_filled', peer: MAYA});
  });
  await mountConv(MAYA);
  const bubble = document.getElementById('m-m-last')?.querySelector('.bubble');
  await rightClick(bubble);
  await clickEl(pick('Unsend'));
  await wait(140);
  const timelineText = document.querySelector('.timeline')?.textContent || '';
  const listText = document.getElementById('proof-chat-rows')?.textContent || '';
  const replyText = document.querySelector('.composer .replybar')?.textContent || '';
  const ansText = document.querySelector('.composer .ansrow')?.textContent || '';
  const hasAtt = !!document.querySelector('.composer .attrow [title*="diagram.png"]');
  const c3Parts = {
    call: cancelCalls.length === 1 && cancelCalls[0] === 'm-last',
    gone: !document.getElementById('m-m-last'),
    noDialog: !document.querySelector('[role="dialog"]'),
    noTimelineText: !timelineText.includes('unsend me'),
    previewFallback: listText.includes('previous message') && !listText.includes('unsend me'),
    boxText: composerTa()?.value === 'unsend me @net:maya.e71f2b',
    reply: replyText.includes('hello from maya'),
    ans: ansText.includes('Yes'),
    att: hasAtt,
    toast: toasts().includes('Message unsent'),
  };
  if (!Object.values(c3Parts).every(Boolean)) console.log('C3_DEBUG', JSON.stringify({c3Parts, box: composerTa()?.value, listText, replyText, ansText, toasts: toasts()}));
  check('C3 unsend removes row (no modal/placeholder), falls back preview, restores text/att/reply/question pick',
    Object.values(c3Parts).every(Boolean));
});

// C3b: Unsend OVERWRITES any existing draft in the composer (text, replies, picks) per user ruling m3bfa9e7ca7ad
await group('C3b', async () => {
  await mountConv(MAYA);
  await typeInBox('newer draft text');
  await act(async () => { answers.addReplies(MAYA, ['m-in']); });
  await wait(40);
  const bubble = document.getElementById('m-m-sent')?.querySelector('.bubble');
  await rightClick(bubble);
  await clickEl(pick('Unsend'));
  await wait(120);
  check('C3b unsend overwrites existing draft text and clears unrelated draft replies (no merge, no undo toast)',
    composerTa()?.value === 'sent unread msg'
    && !document.querySelector('.composer .replybar')
    && !toasts().toLowerCase().includes('undo'));
});

// C3c: Unsend with a missing local attachment copy names which attachment couldn't be restored
await group('C3c', async () => {
  cancelMissingAtts = ['gone.pdf'];
  chatMsgs[MAYA] = [
    mkMsg('m-att-miss', MAYA, 'with files', {
      outgoing: true,
      state: 'sent',
      attachments: [photoAtt('a1', 'kept.png'), photoAtt('a2', 'gone.pdf')],
      sec: 5,
    }),
  ];
  await act(async () => {
    await store.refreshAll();
    emit({type: 'chat_filled', peer: MAYA});
  });
  await mountConv(MAYA);
  await rightClick(document.getElementById('m-m-att-miss')?.querySelector('.bubble'));
  await clickEl(pick('Unsend'));
  await wait(120);
  check('C3c missing attachment copy names which attachment could not be restored while restoring kept ones',
    composerTa()?.value === 'with files'
    && !!document.querySelector('.composer .attrow [title*="kept.png"]')
    && !document.querySelector('.composer .attrow [title*="gone.pdf"]')
    && toasts().includes('gone.pdf'));
});

// C4: Hub 409 refusals ("Already read..." and "Already delivered...") keep row intact, keep composer untouched, toast exact reason
await group('C4', async () => {
  await mountConv(MAYA);
  await typeInBox('keep my draft');
  for (const [id, msg] of [
    ['m-sent', "Already read, so it can't be unsent"],
    ['m-deliv', "Already delivered, so it can't be unsent"],
  ]) {
    cancelFail = msg;
    await rightClick(document.getElementById('m-' + id)?.querySelector('.bubble'));
    await clickEl(pick('Unsend'));
    await wait(80);
    check(`C4 ${id} refusal: keeps row, preserves composer, and shows exact toast`,
      !!document.getElementById('m-' + id) && composerTa()?.value === 'keep my draft' && toasts().includes(msg));
  }
});

// C5: Android single-message selection bar shows "Unsend" (undo icon) on cancellable outgoing, hides on read
await group('C5', async () => {
  platform = 'android';
  await mountConv(MAYA);
  const sentBubble = document.getElementById('m-m-sent')?.querySelector('.bubble');
  await act(async () => {
    sentBubble.dispatchEvent(new window.MouseEvent('pointerdown', {bubbles: true, cancelable: true, clientX: 20, clientY: 20}));
  });
  await wait(520);
  await act(async () => {
    sentBubble.dispatchEvent(new window.MouseEvent('pointerup', {bubbles: true, cancelable: true, clientX: 20, clientY: 20}));
  });
  const btn = document.querySelector('.appbar.select button[aria-label="Unsend"]');
  check('C5 android selection bar: shows Unsend button with undo icon for outgoing unread',
    !!btn && hasUndoIcon(btn));
  if (btn) {
    await clickEl(btn);
    await wait(100);
  }
  check('C5 android unsend: unsends immediately, restores text into box, and clears selection',
    cancelCalls.includes('m-sent') && !document.getElementById('m-m-sent') && composerTa()?.value === 'sent unread msg' && !document.querySelector('.appbar.select'));

  const readBubble = document.getElementById('m-m-read')?.querySelector('.bubble');
  await act(async () => {
    readBubble.dispatchEvent(new window.MouseEvent('pointerdown', {bubbles: true, cancelable: true, clientX: 20, clientY: 20}));
  });
  await wait(520);
  await act(async () => {
    readBubble.dispatchEvent(new window.MouseEvent('pointerup', {bubbles: true, cancelable: true, clientX: 20, clientY: 20}));
  });
  check('C5 android selection bar: hidden on read message',
    !!document.querySelector('.appbar.select') && !document.querySelector('.appbar.select button[aria-label="Unsend"]'));
});

// C6: Android picture long-press sheet shows Unsend on unread outgoing photo and hides on read photo
await group('C6', async () => {
  platform = 'android';
  await mountConv(MAYA);
  const unreadPic = document.querySelector('#m-m-photo .att-img[data-att]');
  await rightClick(unreadPic);
  check('C6 android picture sheet: shows Unsend on unread outgoing photo', !!pick('Unsend'));
  await act(async () => { closeMenu(); });
  const readPic = document.querySelector('#m-m-photo-read .att-img[data-att]');
  await rightClick(readPic);
  check('C6 android picture sheet: hides Unsend on read outgoing photo', !pick('Unsend'));
});

// C7: Local optimistic message (submitted before api.send resolves) unsends cleanly and restores into box
await group('C7', async () => {
  let releaseSend = null;
  sendGate = new Promise(r => { releaseSend = r; });
  await mountConv(MAYA);
  await act(async () => {
    store.submitOutgoing({id: 'm-opt', peer: MAYA, body: 'optimistic msg', attachments: []});
  });
  await wait(60);
  const optBubble = document.getElementById('m-m-opt')?.querySelector('.bubble');
  await rightClick(optBubble);
  const btn = pick('Unsend');
  check('C7 optimistic row: shows Unsend while sending', !!btn);
  if (btn) {
    const p = clickEl(btn);
    releaseSend();
    await p;
    await wait(120);
  } else {
    releaseSend();
  }
  check('C7 optimistic row: unsent cleanly and restored text into composer',
    !document.getElementById('m-m-opt') && composerTa()?.value === 'optimistic msg' && toasts().includes('Message unsent'));
});

// C8: Ctrl+Z (Cmd+Z on macOS) in EMPTY box unsends latest outgoing message silently; Up arrow left untouched
await group('C8', async () => {
  // C8a: Desktop Windows Ctrl+Z in empty box unsends newest outgoing unread message
  chatMsgs[MAYA] = [
    mkMsg('m-prev', MAYA, 'older read', {outgoing: true, state: 'read', sec: 1}),
    mkMsg('m-latest', MAYA, 'latest unread', {outgoing: true, state: 'sent', sec: 2}),
    mkMsg('m-reply', MAYA, 'peer replied after', {outgoing: false, state: 'received', sec: 3}),
  ];
  await act(async () => { await store.refreshAll(); emit({type: 'chat_filled', peer: MAYA}); });
  await mountConv(MAYA);
  // Up arrow must NOT unsend (left untouched per m19676d17bbd9)
  await keyInBox('ArrowUp');
  await wait(60);
  check('C8e ArrowUp in empty box leaves messages untouched', cancelCalls.length === 0 && !!document.getElementById('m-m-latest'));

  // With text in box, Ctrl+Z must NOT unsend (keeps normal undo)
  await typeInBox('typing something');
  await keyInBox('z', {ctrlKey: true});
  await wait(60);
  check('C8b Ctrl+Z with text in box does not unsend', cancelCalls.length === 0 && !!document.getElementById('m-m-latest'));

  // Clear box -> empty -> Ctrl+Z unsends m-latest and restores it into box
  await typeInBox('');
  await keyInBox('z', {ctrlKey: true});
  await wait(120);
  check('C8a Ctrl+Z in empty box unsends most recent outgoing message and restores it',
    cancelCalls.length === 1 && cancelCalls[0] === 'm-latest' && !document.getElementById('m-m-latest') && composerTa()?.value === 'latest unread');
});

await group('C8c-att-blocks-ctrlz', async () => {
  // With an attachment already in the box (no text), box is NOT empty -> Ctrl+Z must NOT unsend
  chatMsgs[MAYA] = [
    mkMsg('m-att1', MAYA, '', {outgoing: true, state: 'sent', attachments: [photoAtt('a-keep', 'first.png')], sec: 1}),
    mkMsg('m-other', MAYA, 'second unread', {outgoing: true, state: 'sent', sec: 2}),
  ];
  await act(async () => { await store.refreshAll(); emit({type: 'chat_filled', peer: MAYA}); });
  await mountConv(MAYA);
  // Unsend m-att1 via menu so the composer now holds an attachment with empty text
  await rightClick(document.getElementById('m-m-att1')?.querySelector('.bubble'));
  await clickEl(pick('Unsend'));
  await wait(120);
  cancelCalls.length = 0;
  // Now box has text === '' and 1 attachment (first.png) -> Ctrl+Z must NOT unsend m-other
  await keyInBox('z', {ctrlKey: true});
  await wait(80);
  check('C8c Ctrl+Z with attachment in box (no text) does not unsend',
    cancelCalls.length === 0 && !!document.getElementById('m-m-other') && !!document.querySelector('.composer .attrow [title*="first.png"]'));
});

await group('C8-mac-web', async () => {
  // macOS Cmd+Z on Web
  os = 'macos';
  isWebMode = true;
  chatMsgs[MAYA] = [
    mkMsg('m-mac', MAYA, 'sent on mac web', {outgoing: true, state: 'delivered', sec: 1}),
  ];
  await act(async () => { await store.refreshAll(); emit({type: 'chat_filled', peer: MAYA}); });
  await mountConv(MAYA);
  await keyInBox('z', {metaKey: true});
  await wait(120);
  check('C8a-mac Cmd+Z in empty box on macOS Web unsends and restores',
    cancelCalls.length === 1 && cancelCalls[0] === 'm-mac' && composerTa()?.value === 'sent on mac web');
});

await group('C8d-read-refusal', async () => {
  // Ctrl+Z when latest outgoing was read 10 s ago MUST show the refusal notice
  const tenSecAgo = new Date(Date.now() - 10_000).toISOString();
  chatMsgs[MAYA] = [
    mkMsg('m-read-only', MAYA, 'already read', {outgoing: true, state: 'read', read_at: tenSecAgo, sec: 1}),
  ];
  await act(async () => { await store.refreshAll(); emit({type: 'chat_filled', peer: MAYA}); });
  await mountConv(MAYA);
  await wait(40);
  await keyInBox('z', {ctrlKey: true});
  await wait(80);
  check('C8d Ctrl+Z when latest outgoing was read 10s ago shows refusal toast',
    !!document.getElementById('m-m-read-only') && composerTa()?.value === '' && toasts().includes("Already read, so it can't be unsent"));
});

await group('C9-silent-old-read', async () => {
  // Docket unsend-no-refusal-notification-when-the-message-w (USER 2026-12-07 19:27:57Z m422e7808991a):
  // Already-read refusal is silent when read >60s ago; notice still shows when <=60s or read_at unknown,
  // and non-already_read refusals keep their notice.

  // C9a: Desktop Ctrl+Z (composer + body) on message read 90s ago -> NO toast, message stays
  const ninetySecAgo = new Date(Date.now() - 90_000).toISOString();
  chatMsgs[MAYA] = [
    mkMsg('m-read-90s', MAYA, 'read 90s ago', {outgoing: true, state: 'read', read_at: ninetySecAgo, sec: 1}),
  ];
  await act(async () => { await store.refreshAll(); emit({type: 'chat_filled', peer: MAYA}); });
  await mountConv(MAYA);
  clearToastLog();
  await keyInBox('z', {ctrlKey: true});
  await wait(80);
  const compSilent = !!document.getElementById('m-m-read-90s') && composerTa()?.value === '' && toastHistory().length === 0;
  composerTa().blur();
  await act(async () => {
    document.body.dispatchEvent(new window.KeyboardEvent('keydown', {key: 'z', ctrlKey: true, bubbles: true, cancelable: true}));
  });
  await wait(80);
  const bodySilent = !!document.getElementById('m-m-read-90s') && toastHistory().length === 0;
  check('C9a desktop Ctrl+Z on message read 90s ago is silent and keeps message', compSilent && bodySilent);

  // C9b: Desktop Ctrl+Z on message read with UNKNOWN read_at (null) -> shows refusal toast
  chatMsgs[MAYA] = [
    mkMsg('m-read-unknown', MAYA, 'read time unknown', {outgoing: true, state: 'read', read_at: null, sec: 2}),
  ];
  await act(async () => { await store.refreshAll(); emit({type: 'chat_filled', peer: MAYA}); });
  await wait(40);
  clearToastLog();
  await keyInBox('z', {ctrlKey: true});
  await wait(80);
  check('C9b desktop Ctrl+Z on read message with unknown read_at shows refusal toast',
    !!document.getElementById('m-m-read-unknown') && toastHistory().includes("Already read, so it can't be unsent"));

  // C9c: Desktop menu Unsend racing hub 409 already_read (90s -> silent; 10s -> notice; unknown -> notice)
  chatMsgs[MAYA] = [
    mkMsg('m-race-90', MAYA, 'menu race 90s', {outgoing: true, state: 'delivered', read_at: null, sec: 3}),
    mkMsg('m-race-10', MAYA, 'menu race 10s', {outgoing: true, state: 'delivered', read_at: null, sec: 4}),
    mkMsg('m-race-unk', MAYA, 'menu race unknown', {outgoing: true, state: 'delivered', read_at: null, sec: 5}),
    mkMsg('m-race-deliv', MAYA, 'menu race already_delivered', {outgoing: true, state: 'delivered', read_at: null, sec: 6}),
  ];
  const hubNow = Date.now();
  cancelFail = (id) => {
    if (id === 'm-race-90') {
      return {refused: true, reason: 'already_read', detail: "Already read, so it can't be unsent", read_at: new Date(hubNow - 90_000).toISOString(), now: hubNow, silent: true};
    }
    if (id === 'm-race-10') {
      return {refused: true, reason: 'already_read', detail: "Already read, so it can't be unsent", read_at: new Date(hubNow - 10_000).toISOString(), now: hubNow, silent: false};
    }
    if (id === 'm-race-unk') {
      return {refused: true, reason: 'already_read', detail: "Already read, so it can't be unsent", read_at: null, now: hubNow, silent: false};
    }
    throw new Error("Already delivered, so it can't be unsent");
  };
  await act(async () => { await store.refreshAll(); emit({type: 'chat_filled', peer: MAYA}); });
  await wait(40);

  clearToastLog();
  await rightClick(document.getElementById('m-m-race-90')?.querySelector('.bubble'));
  await clickEl(pick('Unsend'));
  await wait(80);
  const menu90Silent = cancelCalls.includes('m-race-90') && !!document.getElementById('m-m-race-90') && toastHistory().length === 0;

  clearToastLog();
  await rightClick(document.getElementById('m-m-race-10')?.querySelector('.bubble'));
  await clickEl(pick('Unsend'));
  await wait(80);
  const menu10Notice = cancelCalls.includes('m-race-10') && !!document.getElementById('m-m-race-10') && toastHistory().includes("Already read, so it can't be unsent");

  clearToastLog();
  await rightClick(document.getElementById('m-m-race-unk')?.querySelector('.bubble'));
  await clickEl(pick('Unsend'));
  await wait(80);
  const menuUnkNotice = cancelCalls.includes('m-race-unk') && !!document.getElementById('m-m-race-unk') && toastHistory().includes("Already read, so it can't be unsent");

  clearToastLog();
  await rightClick(document.getElementById('m-m-race-deliv')?.querySelector('.bubble'));
  await clickEl(pick('Unsend'));
  await wait(80);
  const menuDelivNotice = cancelCalls.includes('m-race-deliv') && !!document.getElementById('m-m-race-deliv') && toastHistory().includes("Already delivered, so it can't be unsent");

  check('C9c desktop menu hub 409 already_read: 90s silent, 10s notice, unknown notice, already_delivered stays noisy',
    menu90Silent && menu10Notice && menuUnkNotice && menuDelivNotice);
});

await group('C9-android-and-web', async () => {
  const hubNow = Date.now();
  // Android selection bar Unsend: 90s -> silent; 10s -> notice
  platform = 'android';
  chatMsgs[MAYA] = [
    mkMsg('m-and-90', MAYA, 'android 90s', {outgoing: true, state: 'delivered', read_at: null, sec: 1}),
    mkMsg('m-and-10', MAYA, 'android 10s', {outgoing: true, state: 'delivered', read_at: null, sec: 2}),
  ];
  cancelFail = (id) => id === 'm-and-90'
    ? {refused: true, reason: 'already_read', detail: "Already read, so it can't be unsent", read_at: new Date(hubNow - 90_000).toISOString(), now: hubNow, silent: true}
    : {refused: true, reason: 'already_read', detail: "Already read, so it can't be unsent", read_at: new Date(hubNow - 10_000).toISOString(), now: hubNow, silent: false};
  await act(async () => { await store.refreshAll(); emit({type: 'chat_filled', peer: MAYA}); });
  await mountConv(MAYA);

  // Long-press m-and-90 and tap selection bar Unsend
  clearToastLog();
  const b90 = document.getElementById('m-m-and-90')?.querySelector('.bubble');
  await act(async () => { b90.dispatchEvent(new window.MouseEvent('pointerdown', {bubbles: true, cancelable: true, clientX: 20, clientY: 20})); });
  await wait(520);
  await act(async () => { b90.dispatchEvent(new window.MouseEvent('pointerup', {bubbles: true, cancelable: true, clientX: 20, clientY: 20})); });
  const btn90 = document.querySelector('.appbar.select button[aria-label="Unsend"]');
  if (btn90) await clickEl(btn90);
  await wait(80);
  const and90Silent = !!btn90 && cancelCalls.includes('m-and-90') && !!document.getElementById('m-m-and-90') && toastHistory().length === 0;

  // Exit selection, long-press m-and-10 and tap selection bar Unsend
  const backBtn = document.querySelector('.appbar.select button[aria-label="Clear selection"], .appbar.select button.icon-btn');
  if (backBtn) await clickEl(backBtn);
  await wait(40);
  clearToastLog();
  const b10 = document.getElementById('m-m-and-10')?.querySelector('.bubble');
  await act(async () => { b10.dispatchEvent(new window.MouseEvent('pointerdown', {bubbles: true, cancelable: true, clientX: 20, clientY: 20})); });
  await wait(520);
  await act(async () => { b10.dispatchEvent(new window.MouseEvent('pointerup', {bubbles: true, cancelable: true, clientX: 20, clientY: 20})); });
  const btn10 = document.querySelector('.appbar.select button[aria-label="Unsend"]');
  if (btn10) await clickEl(btn10);
  await wait(80);
  const and10Notice = !!btn10 && cancelCalls.includes('m-and-10') && !!document.getElementById('m-m-and-10') && toastHistory().includes("Already read, so it can't be unsent");
  check('C9d android selection bar hub 409 already_read: 90s silent, 10s notice', and90Silent && and10Notice);

  // Web Cmd+Z on macOS: read 90s ago -> silent
  platform = 'desktop';
  os = 'macos';
  isWebMode = true;
  cancelFail = null;
  chatMsgs[MAYA] = [
    mkMsg('m-web-90', MAYA, 'web 90s', {outgoing: true, state: 'read', read_at: new Date(Date.now() - 90_000).toISOString(), sec: 3}),
  ];
  await act(async () => { await store.refreshAll(); emit({type: 'chat_filled', peer: MAYA}); });
  await mountConv(MAYA);
  clearToastLog();
  await keyInBox('z', {metaKey: true});
  await wait(80);
  check('C9e Web Cmd+Z on message read 90s ago is silent and keeps message',
    !!document.getElementById('m-m-web-90') && composerTa()?.value === '' && toastHistory().length === 0);

  // C9f: Threshold & clock-skew helper checks (hub now exact >60s; client clock adds 5s tolerance; unknown never silent)
  const baseMs = Date.parse('2026-12-07T19:28:00.000Z');
  const iso = (deltaMs) => new Date(baseMs + deltaMs).toISOString();
  const helperOk =
    cancelsend.isAlreadyReadSilent(iso(-90_000), baseMs, baseMs) === true &&
    cancelsend.isAlreadyReadSilent(iso(-61_000), baseMs, baseMs) === true &&
    cancelsend.isAlreadyReadSilent(iso(-60_000), baseMs, baseMs) === false &&
    cancelsend.isAlreadyReadSilent(iso(-10_000), baseMs, baseMs) === false &&
    cancelsend.isAlreadyReadSilent(iso(5_000), baseMs, baseMs) === false &&
    cancelsend.isAlreadyReadSilent(null, baseMs, baseMs) === false &&
    cancelsend.isAlreadyReadSilent('', baseMs, baseMs) === false &&
    cancelsend.isAlreadyReadSilent(iso(-90_000), undefined, baseMs) === true &&
    cancelsend.isAlreadyReadSilent(iso(-66_000), undefined, baseMs) === true &&
    cancelsend.isAlreadyReadSilent(iso(-62_000), undefined, baseMs) === false &&
    cancelsend.isAlreadyReadSilent(iso(-60_000), undefined, baseMs) === false &&
    cancelsend.isAlreadyReadSilent(iso(-10_000), undefined, baseMs) === false &&
    cancelsend.isAlreadyReadSilent(iso(5_000), undefined, baseMs) === false;
  check('C9f isAlreadyReadSilent enforces >60s with hub now, +5s client skew tolerance, and unknown->notice', helperOk);
});

await group('C8d-409-refusal', async () => {
  // Ctrl+Z on hub 409 refusal MUST show the exact refusal toast (never silent) and keep row intact
  chatMsgs[MAYA] = [
    mkMsg('m-norr', MAYA, 'delivered no-rr', {outgoing: true, state: 'delivered', sec: 1}),
  ];
  cancelFail = "Already delivered, so it can't be unsent";
  await act(async () => { await store.refreshAll(); emit({type: 'chat_filled', peer: MAYA}); });
  await mountConv(MAYA);
  await keyInBox('z', {ctrlKey: true});
  await wait(80);
  check('C8d-409 Ctrl+Z on hub 409 refusal shows exact refusal toast and keeps row',
    cancelCalls.includes('m-norr') && !!document.getElementById('m-m-norr') && composerTa()?.value === '' && toasts().includes("Already delivered, so it can't be unsent"));
});

await group('C8f-outside-focus', async () => {
  // Right after right-clicking a bubble and clicking Unsend, focus is outside the textarea (e.g. body/timeline).
  // Pressing Ctrl+Z with an empty box must still unsend / show refusal, while a non-empty box or another input stays untouched.
  chatMsgs[MAYA] = [
    mkMsg('m-out-1', MAYA, 'unsend from body focus', {outgoing: true, state: 'sent', sec: 1}),
  ];
  await act(async () => { await store.refreshAll(); emit({type: 'chat_filled', peer: MAYA}); });
  await mountConv(MAYA);
  // Put an unrelated <input> in DOM and verify Ctrl+Z inside it does NOT hijack undo
  const search = document.createElement('input');
  search.id = 'other-input';
  search.value = 'search query';
  document.body.appendChild(search);
  search.focus();
  await act(async () => {
    search.dispatchEvent(new window.KeyboardEvent('keydown', {key: 'z', ctrlKey: true, bubbles: true, cancelable: true}));
  });
  await wait(60);
  const untouchedFromOtherInput = cancelCalls.length === 0 && !!document.getElementById('m-m-out-1');
  search.remove();

  // With text in the composer, Ctrl+Z from document.body must NOT destroy the draft
  await typeInBox('draft stays');
  composerTa().blur();
  await act(async () => {
    document.body.dispatchEvent(new window.KeyboardEvent('keydown', {key: 'z', ctrlKey: true, bubbles: true, cancelable: true}));
  });
  await wait(60);
  const untouchedWithDraft = cancelCalls.length === 0 && composerTa()?.value === 'draft stays';

  // Clear box, blur textarea (body focus) -> Ctrl+Z unsends m-out-1 and restores it!
  await typeInBox('');
  composerTa().blur();
  await act(async () => {
    document.body.dispatchEvent(new window.KeyboardEvent('keydown', {key: 'z', ctrlKey: true, bubbles: true, cancelable: true}));
  });
  await wait(120);
  const unsentFromBody = cancelCalls.includes('m-out-1') && !document.getElementById('m-m-out-1') && composerTa()?.value === 'unsend from body focus';

  check('C8f Ctrl+Z works from outside textarea when box is empty, and ignores non-empty box or other inputs',
    untouchedFromOtherInput && untouchedWithDraft && unsentFromBody);
});

await group('C8g-open-menu-and-dialog', async () => {
  // Bounce 2 ruling (mc010b539f064): while a menu or dialog is open, Ctrl+Z belongs to it
  // (may close the menu, never unsends on that same keypress) across both window and composer routes.
  chatMsgs[MAYA] = [
    mkMsg('m-open-menu', MAYA, 'keep while menu open', {outgoing: true, state: 'sent', sec: 1}),
  ];
  await act(async () => { await store.refreshAll(); emit({type: 'chat_filled', peer: MAYA}); });
  await mountConv(MAYA);

  // 1) Bubble context menu open with Unsend visible; Ctrl+Z dispatched from the menu must close
  //    the menu and NEVER unsend on that same keypress.
  const bubble = document.getElementById('m-m-open-menu')?.querySelector('.bubble');
  await rightClick(bubble);
  const menu1 = document.querySelector('[role="menu"]');
  const hadUnsend1 = !!pick('Unsend');
  await act(async () => {
    (menu1 || document.body).dispatchEvent(new window.KeyboardEvent('keydown', {key: 'z', ctrlKey: true, bubbles: true, cancelable: true}));
  });
  await wait(80);
  const menuClosedNoUnsend = hadUnsend1
    && !document.querySelector('[role="menu"]')
    && cancelCalls.length === 0
    && !!document.getElementById('m-m-open-menu')
    && composerTa()?.value === '';
  check('C8g-menu Ctrl+Z with context menu open closes menu without unsending', menuClosedNoUnsend);

  // 2) Composer-owned route: empty textarea keeps focus while CtxMenu is open; Ctrl+Z on textarea
  //    must close the menu and NEVER unsend on that same keypress.
  composerTa().focus();
  await rightClick(bubble);
  const hadUnsend2 = !!pick('Unsend');
  await keyInBox('z', {ctrlKey: true});
  await wait(80);
  const compMenuNoUnsend = hadUnsend2
    && !document.querySelector('[role="menu"]')
    && cancelCalls.length === 0
    && !!document.getElementById('m-m-open-menu')
    && composerTa()?.value === '';
  check('C8g-composer-menu Ctrl+Z in composer with context menu open does not unsend', compMenuNoUnsend);

  // 3) Composer-owned route with a dialog open: Ctrl+Z on textarea must NEVER unsend.
  const dlg = document.createElement('div');
  dlg.className = 'modal';
  dlg.setAttribute('role', 'dialog');
  dlg.setAttribute('aria-modal', 'true');
  document.body.appendChild(dlg);
  composerTa().focus();
  await keyInBox('z', {ctrlKey: true});
  await wait(80);
  const compDialogNoUnsend = cancelCalls.length === 0
    && !!document.getElementById('m-m-open-menu')
    && composerTa()?.value === '';
  dlg.remove();
  check('C8g-composer-dialog Ctrl+Z in composer with dialog open does not unsend', compDialogNoUnsend);

  // 4) Positive control: once menu and dialog are gone, Ctrl+Z unsends m-open-menu normally.
  const beforeReady = cancelCalls.length === 0 && !!document.getElementById('m-m-open-menu') && composerTa()?.value === '';
  await keyInBox('z', {ctrlKey: true});
  await wait(120);
  check('C8g-control Ctrl+Z unsends normally once menu and dialog are closed',
    beforeReady && cancelCalls.length === 1 && cancelCalls[0] === 'm-open-menu' && !document.getElementById('m-m-open-menu') && composerTa()?.value === 'keep while menu open');
});

// C9: somebody had read it on a hub that couldn't be asked, so it comes back: the box is emptied, but only if it still
// holds exactly what the unsend put there
const unsendRow = async (id) => {
  await rightClick(document.getElementById('m-' + id)?.querySelector('.bubble'));
  await clickEl(pick('Unsend'));
  await wait(120);
};
const comesBack = async (msg) => {
  await act(async () => {
    chatMsgs[MAYA] = [...chatMsgs[MAYA], {...msg, state: 'read', read_at: '2026-12-06T12:00:15Z'}];
    emit({type: 'chat', peer: MAYA});
  });
  await wait(120);
};
const held = (id) => ({...chatMsgs[MAYA].find(m => m.id === id)});
const chips = () => (document.querySelector('.composer .attrow [title*="pic.png"]') ? 1 : 0);

await group('C9', async () => {
  await mountConv(MAYA);
  const was = held('m-sent');
  await unsendRow('m-sent');
  const put = composerTa()?.value === 'sent unread msg' && !document.getElementById('m-m-sent');
  await act(async () => { emit({type: 'chat', peer: MAYA}); });
  await wait();
  check('C9 other news of the chat leaves the unsent text in the box', put && composerTa()?.value === 'sent unread msg');
  await comesBack(was);
  check('C9 the message is back and the box is empty, also its saved draft', put && !!document.getElementById('m-m-sent') && composerTa()?.value === '' && drafts[MAYA] === '');
});
for (const [name, change] of [['changed', 'sent unread msg, again'], ['shortened', 'sent'], ['replaced', 'something else']]) await group('C9 ' + name, async () => {
  await mountConv(MAYA);
  const was = held('m-sent');
  await unsendRow('m-sent');
  const put = composerTa()?.value === 'sent unread msg';
  await typeInBox(change);
  await comesBack(was);
  check(`C9 ${name} text stays in the box`, put && !!document.getElementById('m-m-sent') && composerTa()?.value === change);
});
await group('C9 reply', async () => {
  Object.assign(chatMsgs[MAYA].find(m => m.id === 'm-sent'), {reply_to: 'm-in'});
  await mountConv(MAYA);
  const was = held('m-sent');
  await unsendRow('m-sent');
  const put = draftAnswers[MAYA]?.replies?.[0] === 'm-in';
  await comesBack(was);
  check('C9 what it replied to goes with the text', put && composerTa()?.value === '' && draftAnswers[MAYA].replies.length === 0);
});
await group('C9 reply added', async () => {
  await mountConv(MAYA);
  const was = held('m-sent');
  await unsendRow('m-sent');
  const put = composerTa()?.value === 'sent unread msg';
  await act(async () => { answers.addReplies(MAYA, ['m-in']); });
  await comesBack(was);
  check('C9 a reply chosen since then keeps the text too', put && composerTa()?.value === 'sent unread msg' && draftAnswers[MAYA].replies.length === 1);
});
await group('C9 photo', async () => {
  await mountConv(MAYA);
  const was = held('m-photo');
  await unsendRow('m-photo');
  const put = chips() === 1;
  await comesBack(was);
  check('C9 an attachment goes from the box as well', put && chips() === 0);
});
await group('C9 photo with words', async () => {
  await mountConv(MAYA);
  const was = held('m-photo');
  await unsendRow('m-photo');
  const put = chips() === 1;
  await typeInBox('with words now');
  await comesBack(was);
  check('C9 words added to an attachment keep both', put && chips() === 1 && composerTa()?.value === 'with words now');
});
for (const [name, change, left] of [['untouched', null, ''], ['changed', 'sent unread msg, again', 'sent unread msg, again']]) await group('C9 left ' + name, async () => {
  await mountConv(MAYA);
  const was = held('m-sent');
  await unsendRow('m-sent');
  const put = composerTa()?.value === 'sent unread msg';
  if (change) await typeInBox(change);
  await mountConv(OLD_PEER);
  const kept = drafts[MAYA] === (change ?? 'sent unread msg');
  await comesBack(was);
  const saved = drafts[MAYA];
  await mountConv(MAYA);
  check(`C9 the chat isn't open, ${name}: its saved draft is ${left ? 'kept' : 'emptied'}`, put && kept && saved === left && composerTa()?.value === left);
});
for (const [name, id] of [['words', 'm-sent'], ['picture', 'm-photo']]) await group('C9 left meanwhile, ' + name, async () => {
  if (id === 'm-sent') Object.assign(chatMsgs[MAYA].find(m => m.id === id), {reply_to: 'm-in'});
  drafts[MAYA] = 'written before';
  await mountConv(MAYA);
  const was = held(id);
  const real = api.cancelMessage;
  let answer;
  const asked = new Promise(r => { answer = r; });
  api.cancelMessage = async (x) => { await asked; return real(x); };
  try {
    await unsendRow(id);
    await mountConv(OLD_PEER);
    await act(async () => { answer(); });
    await wait(120);
  } finally { api.cancelMessage = real; }
  const gone = !chatMsgs[MAYA].some(m => m.id === id);
  await comesBack(was);
  await mountConv(MAYA);
  check(`C9 the chat was left while the unsend was under way (${name}): the box is as before it`,
    gone && !!document.getElementById('m-' + id) && composerTa()?.value === 'written before' && chips() === 0 && !(draftAnswers[MAYA]?.replies ?? []).length);
});
await group('C9 sent again', async () => {
  await mountConv(MAYA);
  const was = held('m-sent');
  await unsendRow('m-sent');
  await typeInBox('a new thought');
  await keyInBox('Enter');
  await wait(120);
  await typeInBox('and one more');
  await comesBack(was);
  check('C9 a text written after sending stays', composerTa()?.value === 'and one more');
});

const out = process.env.HUBCHAT_RENDERER_OUT;
const passed = checks.every(c => c.ok);
const phase = process.env.HUBCHAT_PROOF_PHASE || 'green';
fs.writeFileSync(path.join(out, 'result.json'), JSON.stringify({phase, passed, checks}, null, 2));
console.log(JSON.stringify({phase, passed, total: checks.length, failed: checks.filter(c => !c.ok).map(c => c.name)}));
process.exit(passed ? 0 : 1);
