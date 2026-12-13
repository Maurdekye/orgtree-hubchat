// Hubchat 1.8.0 "Options" attachment mounted UI proof (docket hubchat-options-attachment-people-can-ask-questi).
// Real Conversation, Composer, OptionsComposer, ChatRows, MessageView and CtxMenu mounted in an isolated jsdom
// with a synthetic API: no window, no network, no live data or real clipboard.
// Run under the repository Job limiter (HUBCHAT_JOB_CONTAINED=1, assigned S:/orgtree/build output).
import { boot } from './symmetry-s4-harness.mjs';

const { mod, h, act, checks, settle, render, finish, document, window } = await boot('options-entry.tsx');
const { api, store, answers, Conversation, ChatRows, CtxMenu, closeMenu, OsCtx, PlatformCtx, WebCtx, ToastProbe, clearToastLog } = mod;

for (const k of ['getComputedStyle', 'MutationObserver', 'history']) {
  Object.defineProperty(globalThis, k, {
    value: k === 'getComputedStyle' ? window[k].bind(window) : window[k],
    configurable: true,
  });
}
Object.defineProperty(globalThis, 'requestAnimationFrame', { value: f => setTimeout(f, 0), configurable: true, writable: true });
Object.defineProperty(globalThis, 'cancelAnimationFrame', { value: clearTimeout, configurable: true, writable: true });
window.HTMLElement.prototype.scrollIntoView = function () {};
Object.defineProperty(window.navigator, 'clipboard', { value: { writeText: async () => {} }, configurable: true });
if (!URL.createObjectURL) URL.createObjectURL = () => 'blob:fake-preview';
if (!URL.revokeObjectURL) URL.revokeObjectURL = () => {};

const HUB = 'https://hub.invalid';
const MAYA = 'maya.e71f2b';
const AGENT = 'acme.77aa11';

const hubs = [
  { url: HUB, name: 'main', state: 'connected', error: null, retry_at_ms: null, max_attachment_bytes: 1e9, features: ['sync', 'delete', 'cancel_send'] },
];
const directory = [
  { address: MAYA, kind: 'person', org_name: '', username: 'maya', blurb: '', online: true, last_seen: null, hubs: [HUB] },
  { address: AGENT, kind: 'org', org_name: 'Acme Org', username: '', blurb: '', online: true, last_seen: null, hubs: [HUB], locked_down: true },
];

const mkMsg = (id, peer, body, opts = {}) => ({
  id,
  peer,
  outgoing: opts.outgoing ?? true,
  body,
  hub: opts.hub === undefined ? HUB : opts.hub,
  kind: opts.kind ?? null,
  reply_to: opts.reply_to ?? null,
  replies: opts.replies,
  question: opts.question,
  answers: opts.answers,
  created_at: `2026-12-13T12:00:${String(opts.sec ?? 10).padStart(2, '0')}Z`,
  sent_at: null,
  received_at: null,
  state: opts.state ?? 'sent',
  attachments: opts.attachments ?? [],
  error: opts.error ?? null,
  seen: opts.seen ?? true,
  fetched_at: null,
  delivered_at: opts.state === 'delivered' || opts.state === 'read' ? '2026-12-13T12:00:12Z' : null,
  read_at: opts.state === 'read' ? '2026-12-13T12:00:15Z' : null,
});

const listeners = new Set();
const emit = (ev) => { for (const fn of [...listeners]) fn(ev); };

let platform = 'desktop';
let os = 'windows';
let isWebMode = false;
let chatMsgs = {};
let drafts = {};
let draftAnswers = {};
const sentLog = [];
const cancelCalls = [];

const resetData = () => {
  platform = 'desktop';
  os = 'windows';
  isWebMode = false;
  sentLog.length = 0;
  cancelCalls.length = 0;
  drafts = {};
  draftAnswers = {};
  chatMsgs = {
    [MAYA]: [
      mkMsg('m-in', MAYA, 'hello from maya', { outgoing: false, state: 'received', seen: true, sec: 1 }),
      mkMsg('m-q-in', MAYA, 'Deploy tonight?', { outgoing: false, state: 'received', seen: true, kind: 'question', question: { options: ['Yes', 'Wait'], multiple: false }, sec: 2 }),
      mkMsg('m-prev', MAYA, 'earlier sent message', { outgoing: true, state: 'sent', sec: 3 }),
    ],
    [AGENT]: [
      mkMsg('m-org-q', AGENT, 'Which release line?', { outgoing: true, state: 'sent', kind: 'question', question: { options: ['4.12.0', '4.11.3'], multiple: false }, sec: 4 }),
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
  state: async () => ({ me: { id: 'me', address: 'scratch.123456', name: 'Me', about: '' }, hubs, platform, recovery_saved: true, file_background_hint: null }),
  chats: async () => chatSummaries(),
  directory: async () => directory,
  threads: async () => [],
  transfers: async () => ({ rows: [], next: null }),
  onEvent: async (fn) => { listeners.add(fn); return () => { listeners.delete(fn); }; },
  draft: async (peer) => drafts[peer] ?? '',
  setDraft: async (peer, body) => { drafts[peer] = body; },
  draftAnswers: async (peer) => draftAnswers[peer] ?? { replies: [], picks: {} },
  setDraftAnswers: async (peer, a) => { draftAnswers[peer] = a; },
  cardAnswers: async (peer, ids) => {
    const set = new Set(ids || []);
    return (chatMsgs[peer] ?? []).filter(m => {
      if (set.has(m.id) && m.kind === 'question') return true;
      const rids = m.replies?.length > 1 ? m.replies : (m.reply_to ? [m.reply_to] : []);
      return rids.some(id => set.has(id)) || (m.answers ?? []).some(a => set.has(a.question));
    }).map(m => ({ ...m }));
  },
  setupStatus: async () => null,
  sendRoute: async () => ({ pinned: null, automatic: HUB, next: HUB, hubs: [{ url: HUB, name: 'main', max_attachment_bytes: 1e9, ok: true }] }),
  loadOlder: async () => ({ added: 0, more: [], unreachable: [] }),
  composing: async () => {},
  setDraftCaptures: async () => {},
  chat: async (p, opts) => {
    const list = (chatMsgs[p] ?? []).map(m => ({ ...m }));
    if (opts?.before) {
      const idx = list.findIndex(m => m.id === opts.before.id);
      return idx <= 0 ? [] : list.slice(0, idx);
    }
    return list;
  },
  message: async (id) => {
    for (const list of Object.values(chatMsgs)) {
      const hit = list.find(m => m.id === id);
      if (hit) return { ...hit };
    }
    return null;
  },
  send: async (m) => {
    sentLog.push({ ...m });
    const stored = mkMsg(m.id, m.peer, m.body, {
      outgoing: true,
      state: 'sent',
      kind: m.kind ?? null,
      question: m.question,
      reply_to: m.reply_to ?? null,
      replies: m.replies,
      answers: m.answers,
      attachments: (m.attachments ?? []).map((a, i) => ({
        local_id: 'att-sent-' + i,
        hub_id: 'h-' + i,
        hub: HUB,
        name: a.name,
        bytes: a.bytes,
        state: 'ready',
        saved_path: null,
        source: a.source,
        error: null,
      })),
      sec: 20 + sentLog.length,
    });
    chatMsgs[m.peer] = [...(chatMsgs[m.peer] ?? []), stored];
    emit({ type: 'chat', peer: m.peer });
    emit({ type: 'chats' });
  },
  cancelMessage: async (id) => {
    cancelCalls.push(id);
    for (const [peer, list] of Object.entries(chatMsgs)) {
      const idx = list.findIndex(m => m.id === id);
      if (idx >= 0) {
        const [removed] = list.splice(idx, 1);
        emit({ type: 'chat_filled', peer });
        return {
          peer,
          body: removed.body,
          kind: removed.kind ?? null,
          question: removed.question ?? null,
          reply_to: removed.reply_to ?? null,
          replies: removed.replies ?? [],
          answers: removed.answers ?? [],
          attachments: (removed.attachments ?? []).map(a => ({ name: a.name, bytes: a.bytes, source: a.source || ('C:/staged/' + a.name) })),
          missing_attachments: [],
        };
      }
    }
    throw new Error('Message not found');
  },
  markRead: async () => {},
  localOrgtreeOrgs: async () => [],
  orgtreeLinks: async () => false,
  fileInfo: async (src) => ({ name: src.split(/[\\/]/).pop() || 'file.bin', bytes: 420 }),
  filePreview: async () => new Uint8Array([137, 80, 78, 71]).buffer,
  attachmentPreview: async () => new Uint8Array([137, 80, 78, 71]).buffer,
  mediaUrl: async () => 'data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==',
});

await act(async () => { await store.startStore(); });
await store.refreshAll();

const wait = (ms = 50) => act(async () => { await new Promise(r => setTimeout(r, ms)); });
const noop = () => {};
const check = (name, ok) => { checks.push({ name, ok: !!ok }); console.log((ok ? 'PASS ' : 'FAIL ') + name); };
const items = () => [...document.querySelectorAll('[role="menuitem"]')];
const labels = () => items().map(e => e.textContent.trim());
const pick = (label) => items().find(e => e.textContent.trim() === label);
const composerTa = () => document.querySelector('.composer textarea');
const sendBtn = () => document.querySelector('.composer .sendbtn');
const attachBtn = () => document.querySelector('.composer button[aria-haspopup="menu"]');

const clickEl = async (el) => {
  if (!el) return false;
  await act(async () => { el.click(); });
  await settle();
  return true;
};

const rightClick = async (el) => {
  await act(async () => { el.dispatchEvent(new window.MouseEvent('contextmenu', { bubbles: true, cancelable: true, clientX: 40, clientY: 40 })); });
  await settle();
};

const setInputValue = async (el, val) => {
  const proto = el instanceof window.HTMLTextAreaElement ? window.HTMLTextAreaElement.prototype : window.HTMLInputElement.prototype;
  const setter = Object.getOwnPropertyDescriptor(proto, 'value').set;
  await act(async () => {
    setter.call(el, val);
    el.dispatchEvent(new window.Event('input', { bubbles: true }));
    el.dispatchEvent(new window.Event('change', { bubbles: true }));
  });
  await settle();
};

const keyOn = async (el, key, opts = {}) => {
  await act(async () => {
    el.dispatchEvent(new window.KeyboardEvent('keydown', { key, bubbles: true, cancelable: true, ...opts }));
  });
  await settle();
};

const LiveChatRows = ({ selected }) => {
  const snap = store.useSnap();
  return h('div', { id: 'proof-chat-rows' }, h(ChatRows, { rows: snap.chats, selected, onOpen: noop, onInfo: noop, onCloseDm: noop }));
};

const wrap = (children) => h(OsCtx.Provider, { value: os },
  h(PlatformCtx.Provider, { value: platform },
    h(WebCtx.Provider, { value: isWebMode }, h('div', null, children, h(CtxMenu), h(ToastProbe)))));

const mountConv = async (peer = MAYA) => {
  await render(wrap(h('div', null,
    h(LiveChatRows, { selected: peer }),
    h(Conversation, { peer, onBack: noop, onContact: noop, onMenu: noop, onOpenAddr: noop, onContactInfo: noop }),
  )));
  await wait(80);
};

const group = async (id, fn) => {
  try { await fn(); }
  catch (e) { check(id + ' threw: ' + (e?.message || e), false); }
  finally {
    await act(async () => { closeMenu(); });
    clearToastLog();
    answers.forgetDraftAnswers();
    resetData();
    await act(async () => {
      await store.refreshAll();
      emit({ type: 'chat_filled', peer: MAYA });
      emit({ type: 'chat_filled', peer: AGENT });
    });
    await render(null);
    await wait(40);
  }
};

// O1: Attach button tooltip & menu order (Decision 5)
await group('O1-attach-menu', async () => {
  await mountConv(MAYA);
  const clip = attachBtn();
  const titleOk = clip?.getAttribute('title') === 'Attach' && clip?.getAttribute('aria-label') === 'Attach';
  await clickEl(clip);
  const L = labels();
  const optItem = pick('Options');
  const hasBallot = !!optItem?.querySelector('svg path[d^="M13 9.5h5v-2h-5"]');
  check('O1 paperclip says "Attach" and menu places "Options" (ballot icon) right after "New Sketch"',
    titleOk && L.indexOf('New Sketch') >= 0 && L.indexOf('Options') === L.indexOf('New Sketch') + 1 && hasBallot);
  await clickEl(optItem);
  await clickEl(attachBtn());
  check('O1b menu label updates to "Edit options" once Options is attached', labels().includes('Edit options'));
});

// O2: Desktop 0-option plain question + outgoing "Waiting for answer" + chat list preview (Decisions 1A, 7, USER 15:32Z)
await group('O2-zero-option-plain-question', async () => {
  await mountConv(MAYA);
  await clickEl(attachBtn());
  await clickEl(pick('Options'));
  const card = document.querySelector('[data-options-card="1"]');
  const placeholderOk = composerTa()?.getAttribute('placeholder')?.includes('question');
  check('O2a Desktop Options opens inline card and updates placeholder', !!card && !!placeholderOk && sendBtn()?.disabled === true);

  await setInputValue(composerTa(), 'When should we ship?');
  check('O2b 0-option plain question enables Send with text', sendBtn()?.disabled === false);
  await clickEl(sendBtn());
  await wait(80);
  const sent = sentLog[0];
  const row = sent ? document.getElementById('m-' + sent.id) : null;
  await act(async () => { await store.refreshChats(); });
  await settle();
  const prevRow = document.querySelector(`#proof-chat-rows [data-chat="${MAYA}"] .crow-prev`);
  const prevParts = [
    prevRow?.querySelector('.you')?.textContent?.trim(),
    prevRow?.querySelector('.q')?.textContent?.trim(),
    prevRow?.querySelector('.t')?.textContent?.trim(),
  ].filter(Boolean).join(' ');
  check('O2c 0-option send emits kind="question" without question payload, renders Question + Waiting for answer, and chat list shows "You: Question ·"',
    sent?.kind === 'question'
    && sent?.question === undefined
    && sent?.body === 'When should we ship?'
    && !document.querySelector('[data-options-card="1"]')
    && !!row?.textContent?.includes('Question')
    && !!row?.textContent?.includes('Waiting for answer')
    && prevParts === 'You: Question · When should we ship?');
});

// O3: Validation (1 option blocked, duplicates blocked, >100 chars blocked), 2+ options + multi-select + paste
await group('O3-validation-and-multi-card', async () => {
  await mountConv(MAYA);
  await clickEl(attachBtn());
  await clickEl(pick('Options'));
  await setInputValue(composerTa(), 'Pick build targets');
  const firstIn = () => document.querySelectorAll('.opt-card input.opt-in');
  await setInputValue(firstIn()[0], 'Windows');
  check('O3a single option blocks Send and shows 2-option validation message',
    sendBtn()?.disabled === true && document.querySelector('.opt-card')?.textContent?.includes('2'));

  // Duplicate check
  await setInputValue(firstIn()[1], 'windows');
  check('O3b duplicate option (case-insensitive) blocks Send with row alert',
    sendBtn()?.disabled === true && !!document.querySelector('.opt-row-err'));

  // Fix 2nd option -> valid, Allow multiple toggle appears
  await setInputValue(firstIn()[1], 'Linux');
  const multiSwitch = document.querySelector('.opt-card [role="switch"]');
  check('O3c 2 distinct options enable Send and show Allow multiple switch',
    sendBtn()?.disabled === false && !!multiSwitch);
  await clickEl(multiSwitch);

  // Over 100 chars blocks Send
  await setInputValue(firstIn()[2], 'x'.repeat(101));
  check('O3d >100-char option blocks Send with char counter error',
    sendBtn()?.disabled === true && !!document.querySelector('.opt-cnt.bad'));

  // Remove 3rd option and send
  const remove3 = document.querySelector('button[aria-label="Remove option 3"]');
  await clickEl(remove3);
  await clickEl(sendBtn());
  await wait(80);
  const sent = sentLog[0];
  const row = sent ? document.getElementById('m-' + sent.id) : null;
  const optBtns = [...(row?.querySelectorAll('.q-opt') ?? [])];
  check('O3e sends multiple-choice question card with disabled outgoing buttons and Waiting for answer',
    sent?.kind === 'question'
    && JSON.stringify(sent?.question) === JSON.stringify({ options: ['Windows', 'Linux'], multiple: true })
    && optBtns.length === 2
    && optBtns.every(b => b.disabled)
    && !!row?.textContent?.includes('Waiting for answer'));
});

// O4: Decision 2B empty text allowed when file/sketch attached
await group('O4-empty-text-with-attachment', async () => {
  await mountConv(MAYA);
  await clickEl(attachBtn());
  await clickEl(pick('Options'));
  const ins = () => document.querySelectorAll('.opt-card input.opt-in');
  await setInputValue(ins()[0], 'Look A');
  await setInputValue(ins()[1], 'Look B');
  check('O4a empty text without attachments disables Send', sendBtn()?.disabled === true);

  // Paste a synthetic image file into the composer -> attaches via api.savePasted + api.fileInfo
  await act(async () => {
    const fakeFile = { name: 'mockup.png', type: 'image/png', size: 4, arrayBuffer: async () => new Uint8Array([1, 2, 3, 4]).buffer };
    const dt = { files: [fakeFile], items: [], types: [], getData: () => '' };
    const ev = new window.Event('paste', { bubbles: true, cancelable: true });
    Object.defineProperty(ev, 'clipboardData', { value: dt });
    api.savePasted = async (name) => 'C:/staged/' + name;
    composerTa().dispatchEvent(ev);
  });
  await wait(80);
  check('O4b empty text WITH attached image enables Send', sendBtn()?.disabled === false);
  await clickEl(sendBtn());
  await wait(80);
  const sent = sentLog[0];
  check('O4c sends question with empty body, attachment, and 2 options',
    sent?.kind === 'question'
    && sent?.body === ''
    && sent?.attachments?.length === 1
    && sent?.question?.options?.length === 2);
});

// O5: Decision 3 — Options combine freely with single reply, multi-reply, AND picked card answer
await group('O5-decision3-combinations', async () => {
  await mountConv(MAYA);
  // Pick "Yes" on Maya's open question card m-q-in, and add reply to m-in
  const qBtn = [...document.querySelectorAll('#m-m-q-in .q-opt')].find(b => b.textContent.trim() === 'Yes');
  await clickEl(qBtn);
  await act(async () => { answers.addReplies(MAYA, ['m-in']); });
  await wait(40);
  // Also attach Options
  await clickEl(attachBtn());
  await clickEl(pick('Options'));
  const ins = () => document.querySelectorAll('.opt-card input.opt-in');
  await setInputValue(ins()[0], 'Morning');
  await setInputValue(ins()[1], 'Afternoon');
  await setInputValue(composerTa(), 'When tomorrow?');
  await clickEl(sendBtn());
  await wait(80);
  const sent = sentLog[0];
  check('O5 combined send carries kind="question", question, reply_to, replies, and answers together',
    sent?.kind === 'question'
    && JSON.stringify(sent?.question) === JSON.stringify({ options: ['Morning', 'Afternoon'], multiple: false })
    && sent?.reply_to === 'm-in'
    && JSON.stringify(sent?.replies) === JSON.stringify(['m-in', 'm-q-in'])
    && JSON.stringify(sent?.answers) === JSON.stringify([{ question: 'm-q-in', picked: ['Yes'] }]));
});

// O6: Android hybrid UX — 1 tap attaches compact chip (0 options), dialog edits 2+ options (Decision 1A)
await group('O6-android-hybrid', async () => {
  platform = 'android';
  await mountConv(MAYA);
  await clickEl(attachBtn());
  await clickEl(pick('Options'));
  const chip = document.querySelector('[data-options-chip="1"]');
  const dialogBefore = document.querySelector('.opt-dialog');
  check('O6a Android 1-tap attaches "Question · Open" chip without forcing modal open',
    !!chip && chip.textContent.includes('Question · Open') && !dialogBefore);

  // Send 0-option plain question directly in 1 tap
  await setInputValue(composerTa(), 'Mobile plain question?');
  await clickEl(sendBtn());
  await wait(80);
  check('O6b Android sends 0-option plain question immediately',
    sentLog[0]?.kind === 'question' && sentLog[0]?.question === undefined);

  // Re-attach and tap "Add options" to open modal dialog
  await clickEl(attachBtn());
  await clickEl(pick('Options'));
  const addBtn = document.querySelector('.opt-chip-act');
  await clickEl(addBtn);
  const dlg = document.querySelector('.opt-dialog');
  check('O6c Android "Add options" opens modal dialog sheet', !!dlg);
  const ins = () => document.querySelectorAll('.opt-dialog input.opt-in');
  await setInputValue(ins()[0], 'Tea');
  await setInputValue(ins()[1], 'Coffee');
  const doneBtn = [...document.querySelectorAll('.opt-dialog button')].find(b => b.textContent.trim() === 'Done');
  await clickEl(doneBtn);
  check('O6d Android Done closes dialog and updates chip to "Question · 2 options"',
    !document.querySelector('.opt-dialog') && !!document.querySelector('[data-options-chip="1"]')?.textContent?.includes('Question · 2 options'));
  await setInputValue(composerTa(), 'Drink?');
  await clickEl(sendBtn());
  await wait(80);
  check('O6e Android sends 2-option question card',
    sentLog[1]?.kind === 'question' && JSON.stringify(sentLog[1]?.question) === JSON.stringify({ options: ['Tea', 'Coffee'], multiple: false }));
});

// O7: Unsend restores outgoing question options & Ctrl+Z guard protects attached Options draft
await group('O7-unsend-and-ctrlz-guard', async () => {
  chatMsgs[MAYA] = [
    mkMsg('m-prev', MAYA, 'earlier unread', { outgoing: true, state: 'sent', sec: 1 }),
    mkMsg('m-out-q', MAYA, 'Pick colour', { outgoing: true, state: 'sent', kind: 'question', question: { options: ['Red', 'Blue'], multiple: true }, sec: 2 }),
  ];
  await act(async () => { await store.refreshAll(); emit({ type: 'chat_filled', peer: MAYA }); });
  await mountConv(MAYA);

  // Unsend m-out-q
  await rightClick(document.getElementById('m-m-out-q')?.querySelector('.bubble'));
  await clickEl(pick('Unsend'));
  await wait(120);
  const optInputs = [...document.querySelectorAll('.opt-card input.opt-in')].map(i => i.value);
  const multiOn = document.querySelector('.opt-card [role="switch"]')?.getAttribute('aria-checked') === 'true';
  check('O7a Unsend restores outgoing question text, options, and multiple toggle into expanded Desktop card',
    composerTa()?.value === 'Pick colour'
    && optInputs[0] === 'Red' && optInputs[1] === 'Blue'
    && multiOn);

  // Clear text while Options remains attached -> Ctrl+Z MUST NOT unsend m-prev!
  cancelCalls.length = 0;
  await setInputValue(composerTa(), '');
  await keyOn(composerTa(), 'z', { ctrlKey: true });
  await wait(80);
  check('O7b Ctrl+Z with empty text + attached Options draft does NOT unsend earlier message',
    cancelCalls.length === 0 && !!document.getElementById('m-m-prev') && !!document.querySelector('[data-options-card="1"]'));
});

// O8: Decision 4b plain "Answer: <opt>" settlement + skip settlement + lockdown visibility
await group('O8-settlement-and-lockdown', async () => {
  chatMsgs[MAYA] = [
    mkMsg('m-q-single', MAYA, 'Ship today?', { outgoing: true, state: 'read', kind: 'question', question: { options: ['Yes', 'Wait'], multiple: false }, sec: 1 }),
    mkMsg('m-ans-single', MAYA, 'Answer: Yes', { outgoing: false, state: 'received', reply_to: 'm-q-single', sec: 2 }),
    mkMsg('m-q-multi', MAYA, 'Choose platforms', { outgoing: true, state: 'read', kind: 'question', question: { options: ['Win', 'Mac', 'Linux'], multiple: true }, sec: 3 }),
    mkMsg('m-ans-multi', MAYA, 'Answer: Win, Linux', { outgoing: false, state: 'received', reply_to: 'm-q-multi', sec: 4 }),
    mkMsg('m-q-overlap', MAYA, 'Pick overlapping', { outgoing: true, state: 'read', kind: 'question', question: { options: ['A', 'B', 'A, B'], multiple: true }, sec: 5 }),
    mkMsg('m-ans-overlap', MAYA, 'Answer: A, B, A', { outgoing: false, state: 'received', reply_to: 'm-q-overlap', sec: 6 }),
    mkMsg('m-q-skip', MAYA, 'Optional feedback?', { outgoing: true, state: 'read', kind: 'question', question: { options: ['A', 'B'], multiple: false }, sec: 7 }),
    mkMsg('m-ans-skip', MAYA, '', { outgoing: false, state: 'received', reply_to: 'm-q-skip', sec: 8 }),
  ];
  await act(async () => { await store.refreshAll(); emit({ type: 'chat_filled', peer: MAYA }); });
  await mountConv(MAYA);

  const singleRow = document.getElementById('m-m-q-single');
  const singlePicked = [...(singleRow?.querySelectorAll('.q-opt.on') ?? [])].map(b => b.textContent.trim());
  const multiRow = document.getElementById('m-m-q-multi');
  const multiPicked = [...(multiRow?.querySelectorAll('.q-opt.on') ?? [])].map(b => b.textContent.trim());
  const overlapRow = document.getElementById('m-m-q-overlap');
  const overlapPicked = [...(overlapRow?.querySelectorAll('.q-opt.on') ?? [])].map(b => b.textContent.trim());
  const skipRow = document.getElementById('m-m-q-skip');
  check('O8a Decision 4b settles outgoing cards from plain "Answer: <opt>" (single, multi & overlapping comma labels) and empty-text skip',
    singleRow?.textContent?.includes('Answered') && JSON.stringify(singlePicked) === JSON.stringify(['Yes'])
    && multiRow?.textContent?.includes('Answered') && JSON.stringify(multiPicked) === JSON.stringify(['Win', 'Linux'])
    && overlapRow?.textContent?.includes('Answered') && JSON.stringify(overlapPicked) === JSON.stringify(['A', 'A, B'])
    && skipRow?.textContent?.includes('Skipped'));

  // Lockdown chat keeps outgoing question card visible
  await mountConv(AGENT);
  const orgRow = document.getElementById('m-m-org-q');
  check('O8b outgoing question card remains visible in a locked-down chat',
    !!orgRow && orgRow.textContent.includes('Which release line?') && orgRow.textContent.includes('Waiting for answer'));
});

await finish('hubchat-1.8.0-options-attachment');
