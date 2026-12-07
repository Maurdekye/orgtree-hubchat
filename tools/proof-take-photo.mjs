// Isolated mounted JSDOM proof for Hubchat "Take a photo" in Composer attachments menu
// (Android app + Hubchat Web installed on a phone; docket hubchat-android-take-a-photo-entry-in-the-attach).
// Run under a contained kernel Job. No live app, camera, hub, clipboard, or PNG reads.
for (const k of ['HUBCHAT_DEPENDENCY_ROOT', 'HUBCHAT_DOM_DEPENDENCY_ROOT', 'HUBCHAT_RENDERER_OUT', 'HUBCHAT_JOB_CONTAINED']) {
  if (!process.env[k]) throw Error('Use the contained runner; missing ' + k);
}
import fs from 'node:fs';
import path from 'node:path';
import { createRequire } from 'node:module';
import { pathToFileURL } from 'node:url';

const repo = process.cwd();
const deps = createRequire(path.join(process.env.HUBCHAT_DEPENDENCY_ROOT, 'package.json'));
const orgdeps = createRequire(path.join(process.env.HUBCHAT_DOM_DEPENDENCY_ROOT, 'package.json'));
const esbuild = orgdeps('esbuild');
const out = process.env.HUBCHAT_RENDERER_OUT;
fs.mkdirSync(out, { recursive: true });

await esbuild.build({
  entryPoints: [path.join(repo, 'tools/take-photo-entry.tsx')],
  outfile: path.join(out, 'entry.mjs'),
  bundle: true,
  format: 'esm',
  platform: 'browser',
  loader: { '.md': 'text', '.svg': 'text', '.png': 'dataurl' },
  jsx: 'automatic',
  plugins: [
    {
      name: 'existing-dependencies',
      setup(b) {
        b.onResolve({ filter: /\.css$/ }, () => ({ path: 'stub.css', namespace: 'empty-css' }));
        b.onLoad({ filter: /.*/, namespace: 'empty-css' }, () => ({ contents: '', loader: 'js' }));
        b.onResolve({ filter: /^[^./][^:]*/ }, (a) => {
          if (a.kind === 'url-token') return undefined;
          const n = a.path === 'qrcode' ? 'qrcode/lib/browser.js' : a.path;
          try {
            return { path: deps.resolve(n) };
          } catch {
            return { path: orgdeps.resolve(n) };
          }
        });
      },
    },
  ],
});
esbuild.stop();

const { JSDOM } = orgdeps('jsdom');
const dom = new JSDOM('<!doctype html><div id="root"></div>', { url: 'https://hubchat.invalid' });
for (const key of [
  'window', 'document', 'navigator', 'innerWidth', 'innerHeight', 'Node', 'Element', 'Document',
  'HTMLElement', 'HTMLButtonElement', 'HTMLInputElement', 'HTMLTextAreaElement',
  'localStorage', 'sessionStorage', 'location', 'getComputedStyle',
  'Event', 'CustomEvent', 'MouseEvent', 'KeyboardEvent', 'MutationObserver',
]) {
  if (key in dom.window) {
    Object.defineProperty(globalThis, key, {
      value: key === 'getComputedStyle' ? dom.window[key].bind(dom.window) : dom.window[key],
      configurable: true,
    });
  }
}
globalThis.IS_REACT_ACT_ENVIRONMENT = true;
globalThis.requestAnimationFrame = (f) => setTimeout(f, 0);
globalThis.cancelAnimationFrame = clearTimeout;
URL.createObjectURL = () => 'blob:synthetic-photo';
URL.revokeObjectURL = () => {};

const entryUrl = pathToFileURL(path.join(out, 'entry.mjs')).href;
const checks = [];
const check = (name, ok, detail) => {
  checks.push(detail === undefined ? { name, ok: !!ok } : { name, ok: !!ok, detail });
  console.log(`${ok ? 'PASS' : 'FAIL'} ${name}${detail === undefined ? '' : ' :: ' + JSON.stringify(detail)}`);
};
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

const PEER = 'maya.e71f2b';
const HUB = {
  url: 'https://hub.invalid',
  name: 'home',
  state: 'connected',
  error: null,
  retry_at_ms: null,
  max_attachment_bytes: 5 * 1024 * 1024,
  features: ['v2'],
  version: '2.9.0',
};
const CONTACT = {
  address: PEER,
  kind: 'person',
  org_name: '',
  username: 'Maya Lin',
  blurb: '',
  online: true,
  last_seen: null,
  hubs: [HUB.url],
};
const REPLY_MSG = {
  id: 'm-reply-1',
  peer: PEER,
  outgoing: false,
  hub: HUB.url,
  body: 'Send me a picture of the board',
  kind: null,
  reply_to: null,
  sent_at: '2026-12-07T12:00:00Z',
  received_at: '2026-12-07T12:00:01Z',
  created_at: '2026-12-07T12:00:00Z',
  state: 'received',
  fetched_at: null,
  delivered_at: null,
  read_at: null,
  error: null,
  seen: true,
  attachments: [],
};

function setBrowserEnv({ standalone = false, fullscreen = false, coarse = false, ua = '', uaMobile = undefined, iosStandalone = undefined } = {}) {
  dom.window.matchMedia = (q) => ({
    matches:
      (q === '(display-mode: standalone)' && standalone) ||
      (q === '(display-mode: fullscreen)' && fullscreen) ||
      (q === '(pointer: coarse)' && coarse),
    media: q,
    addEventListener() {},
    removeEventListener() {},
  });
  Object.defineProperty(dom.window.navigator, 'userAgent', { value: ua, configurable: true });
  Object.defineProperty(dom.window.navigator, 'userAgentData', {
    value: typeof uaMobile === 'boolean' ? { mobile: uaMobile } : undefined,
    configurable: true,
  });
  Object.defineProperty(dom.window.navigator, 'standalone', { value: iosStandalone, configurable: true });
}

async function mountComposer(tag, { platform, web, isWebGlobal = false, env = {}, takePhotoImpl, fileInfos = {}, previewBytes = new Uint8Array([0xff, 0xd8, 0xff, 0xd9]) }) {
  if (isWebGlobal) globalThis.window.__HUBCHAT_WEB__ = true;
  else delete globalThis.window.__HUBCHAT_WEB__;
  setBrowserEnv(env);
  const m = await import(entryUrl + '?' + tag);
  const files = {
    'C:\\existing.txt': { name: 'existing.txt', bytes: 120 },
    ...fileInfos,
  };
  Object.assign(m.api, {
    state: async () => ({
      me: { id: 'alex', address: 'alex.111111', name: 'Alex', about: '' },
      recovery_saved: true,
      read_receipts: true,
      status: 'auto',
      language: '',
      notifications: { enabled: true, preview: true, sound: false, reactions: false },
      stay_connected: platform === 'android' ? true : null,
      push: null,
      file_background_hint: null,
      device_name: 'Test',
      device_maker: '',
      hubs: [HUB],
      platform,
      os: platform === 'android' ? 'android' : 'windows',
      shell: web ? 'web' : 'tauri',
      key_lost: null,
      key_restored: false,
    }),
    onEvent: async () => () => {},
    chats: async () => [],
    directory: async () => [CONTACT],
    threads: async () => [],
    transfers: async () => ({ rows: [], next: null }),
    draft: async () => null,
    setDraft: async () => {},
    composing: async () => {},
    fileInfo: async (src) => {
      if (files[src]) return files[src];
      throw new Error('unexpected fileInfo: ' + src);
    },
    filePreview: async () => previewBytes.buffer.slice(0),
    takePhoto: takePhotoImpl ?? (async () => null),
  });
  if (isWebGlobal && typeof m.native.installWebNative === 'function') {
    m.native.installWebNative({
      scanQr: async () => null,
      pickFiles: async () => [],
      pickKeyFile: async () => null,
      saveKeyFileTo: async () => null,
      suggestedHubs: async () => ({ listed: false, addresses: [] }),
      serverName: async () => '',
      newerBuild: async () => null,
      takePhoto: takePhotoImpl ?? (async () => null),
    });
  }
  await m.act(async () => { await m.store.startStore(); });
  const host = document.createElement('div');
  document.body.append(host);
  const root = m.createRoot(host);
  const composerRef = { current: null };
  await m.act(async () => {
    root.render(
      m.createElement(
        m.WebCtx.Provider,
        { value: web },
        m.createElement(
          m.PlatformCtx.Provider,
          { value: platform },
          m.createElement(
            m.OsCtx.Provider,
            { value: platform === 'android' ? 'android' : 'windows' },
            m.createElement(m.Composer, {
              ref: composerRef,
              peer: PEER,
              c: CONTACT,
              hubs: [HUB],
              msgs: [REPLY_MSG],
              replies: [REPLY_MSG],
              picked: [],
              cardState: () => 'settled',
              pos: new Map([[REPLY_MSG.id, 0]]),
              onRemoveReply() {},
              onUnpick() {},
              onCancelReply() {},
              onSent() {},
            }),
            m.createElement(m.CtxMenu, null),
          ),
        ),
      ),
    );
    await sleep(10);
  });
  const openClip = async () => {
    const btn = host.querySelector('.comp-box button[aria-haspopup="menu"]');
    await m.act(async () => { btn.click(); await sleep(10); });
    return [...document.querySelectorAll('[role="menu"] [role="menuitem"]')];
  };
  const cleanup = async () => {
    await m.act(async () => { m.closeMenu(); root.unmount(); });
    host.remove();
  };
  return { m, host, composerRef, openClip, cleanup };
}

// 1. Visibility across Android app, Desktop app, and Hubchat Web (desktop / plain phone tab / installed phone)
{
  const androidApp = await mountComposer('vis-android', { platform: 'android', web: false });
  const items = await androidApp.openClip();
  const labels = items.map((b) => b.textContent.trim());
  check('Android app clip menu shows Attach files, Take a photo, New Sketch', JSON.stringify(labels) === JSON.stringify(['Attach files', 'Take a photo', 'New Sketch']), labels);
  await androidApp.cleanup();

  const desktopApp = await mountComposer('vis-desktop', { platform: 'desktop', web: false });
  const dLabels = (await desktopApp.openClip()).map((b) => b.textContent.trim());
  check('Desktop app clip menu omits Take a photo', JSON.stringify(dLabels) === JSON.stringify(['Attach files', 'New Sketch']), dLabels);
  await desktopApp.cleanup();

  const webDesktop = await mountComposer('vis-web-desktop', {
    platform: 'desktop', web: true, isWebGlobal: true,
    env: { standalone: true, coarse: false, ua: 'Mozilla/5.0 (Windows NT 10.0; Win64; x64) Chrome/131.0', uaMobile: false },
  });
  const wdLabels = (await webDesktop.openClip()).map((b) => b.textContent.trim());
  check('Hubchat Web installed on desktop omits Take a photo', JSON.stringify(wdLabels) === JSON.stringify(['Attach files', 'New Sketch']), wdLabels);
  await webDesktop.cleanup();

  const webPhoneTab = await mountComposer('vis-web-phone-tab', {
    platform: 'android', web: true, isWebGlobal: true,
    env: { standalone: false, fullscreen: false, coarse: true, ua: 'Mozilla/5.0 (Linux; Android 15; Pixel 8) Mobile Safari/537.36', uaMobile: true },
  });
  const wptLabels = (await webPhoneTab.openClip()).map((b) => b.textContent.trim());
  check('Hubchat Web in plain phone browser tab omits Take a photo', JSON.stringify(wptLabels) === JSON.stringify(['Attach files', 'New Sketch']), wptLabels);
  await webPhoneTab.cleanup();

  const webPhoneInstalled = await mountComposer('vis-web-phone-pwa', {
    platform: 'android', web: true, isWebGlobal: true,
    env: { standalone: true, coarse: true, ua: 'Mozilla/5.0 (Linux; Android 15; Pixel 8) Mobile Safari/537.36', uaMobile: true },
  });
  const wpiLabels = (await webPhoneInstalled.openClip()).map((b) => b.textContent.trim());
  check('Hubchat Web installed on a phone (standalone) shows Take a photo', JSON.stringify(wpiLabels) === JSON.stringify(['Attach files', 'Take a photo', 'New Sketch']), wpiLabels);
  await webPhoneInstalled.cleanup();

  const webPhoneFullscreen = await mountComposer('vis-web-phone-fs', {
    platform: 'android', web: true, isWebGlobal: true,
    env: { fullscreen: true, coarse: true, ua: 'Mozilla/5.0 (iPhone; CPU iPhone OS 18_0 like Mac OS X) Mobile/15E148' },
  });
  const wpfLabels = (await webPhoneFullscreen.openClip()).map((b) => b.textContent.trim());
  check('Hubchat Web installed on a phone (fullscreen) shows Take a photo', JSON.stringify(wpfLabels) === JSON.stringify(['Attach files', 'Take a photo', 'New Sketch']), wpfLabels);
  await webPhoneFullscreen.cleanup();
}

// 2. Result handling: success (preserves text, reply, other attachments; thumbnail + Sketch pencil + remove + size limit), cancel, denied
{
  const PHOTO_URI = 'content://dev.orgtree.hubchat.test.fileprovider/camera/abc123/photo-20261207-143025.jpg';
  const HUGE_URI = 'content://dev.orgtree.hubchat.test.fileprovider/camera/def456/photo-20261207-143026.jpg';
  let mode = 'success';
  let androidCalls = 0;
  const h = await mountComposer('results-android', {
    platform: 'android',
    web: false,
    fileInfos: {
      [PHOTO_URI]: { name: 'photo-20261207-143025.jpg', bytes: 42000 },
      [HUGE_URI]: { name: 'photo-20261207-143026.jpg', bytes: 6 * 1024 * 1024 },
    },
    takePhotoImpl: async () => {
      androidCalls += 1;
      if (mode === 'success') return PHOTO_URI;
      if (mode === 'oversize') return HUGE_URI;
      if (mode === 'cancel') return null;
      throw 'Camera access is off. Allow it in Android settings to take photos.';
    },
  });

  // Seed text + existing attachment (reply bar is already mounted via props.replies)
  const ta = h.host.querySelector('.comp-box textarea');
  const setVal = Object.getOwnPropertyDescriptor(dom.window.HTMLTextAreaElement.prototype, 'value').set;
  await h.m.act(async () => {
    setVal.call(ta, 'Draft note kept');
    ta.dispatchEvent(new dom.window.Event('input', { bubbles: true }));
    await h.composerRef.current.addFiles(['C:\\existing.txt']);
    await sleep(20);
  });

  // 2a. Success
  const itemsOk = await h.openClip();
  const takeBtnOk = itemsOk.find((b) => b.textContent.trim() === 'Take a photo');
  check('Success setup: Take a photo button present', !!takeBtnOk);
  if (takeBtnOk) {
    await h.m.act(async () => { takeBtnOk.click(); await sleep(40); });
  }
  const thumb = h.host.querySelector('.attthumb');
  const thumbImg = thumb?.querySelector('img');
  const thumbEdit = thumb?.querySelector('button.att-edit');
  const thumbRemove = thumb?.querySelector('button[aria-label="Remove photo-20261207-143025.jpg"]');
  const existingChip = h.host.querySelector('.attchip');
  const replyBar = h.host.querySelector('.replybar');
  check('Success: photo attaches as thumbnail with photo-YYYYMMDD-HHMMSS.jpg, Sketch pencil, and Remove',
    !!thumb && thumbImg?.getAttribute('alt') === 'photo-20261207-143025.jpg' && thumbEdit?.getAttribute('title') === 'Sketch on it' && !!thumbRemove,
    { hasThumb: !!thumb, alt: thumbImg?.getAttribute('alt'), editTitle: thumbEdit?.getAttribute('title'), hasRemove: !!thumbRemove });
  check('Success: keeps existing text, reply target, and other attachments, with no error',
    ta.value === 'Draft note kept' && !!replyBar && existingChip?.textContent.includes('existing.txt') && !h.host.querySelector('.comp-err'),
    { text: ta.value, hasReply: !!replyBar, existing: existingChip?.textContent, err: h.host.querySelector('.comp-err')?.textContent ?? null });

  // Remove the photo and verify existing state stays
  if (thumbRemove) {
    await h.m.act(async () => { thumbRemove.click(); await sleep(20); });
  }
  check('Remove: drops photo while keeping existing attachment and draft text',
    !!thumbRemove && !h.host.querySelector('.attthumb') && !!h.host.querySelector('.attchip') && ta.value === 'Draft note kept');

  // 2a-bis. Hub size limit enforced on taken photo
  mode = 'oversize';
  const itemsBig = await h.openClip();
  const takeBtnBig = itemsBig.find((b) => b.textContent.trim() === 'Take a photo');
  if (takeBtnBig) {
    await h.m.act(async () => { takeBtnBig.click(); await sleep(40); });
  }
  const sendBtn = h.host.querySelector('.sendbtn');
  const overText = h.host.textContent ?? '';
  check('Size limit: oversized taken photo disables Send and explains hub limit',
    !!h.host.querySelector('.attthumb') && !!sendBtn?.disabled && overText.includes('takes up to'),
    { disabled: sendBtn?.disabled, hasThumb: !!h.host.querySelector('.attthumb') });
  const bigRemove = h.host.querySelector('button[aria-label="Remove photo-20261207-143026.jpg"]');
  if (bigRemove) {
    await h.m.act(async () => { bigRemove.click(); await sleep(20); });
  }

  // 2b. Cancel
  mode = 'cancel';
  const callsBeforeCancel = androidCalls;
  const itemsCancel = await h.openClip();
  const takeBtnCancel = itemsCancel.find((b) => b.textContent.trim() === 'Take a photo');
  if (takeBtnCancel) {
    await h.m.act(async () => { takeBtnCancel.click(); await sleep(30); });
  }
  check('Cancel: invokes camera, attaches nothing, shows no error, keeps text/reply/other attachments',
    !!takeBtnCancel && androidCalls === callsBeforeCancel + 1 && !h.host.querySelector('.attthumb') && !h.host.querySelector('.comp-err') && !!h.host.querySelector('.attchip') && !!h.host.querySelector('.replybar') && ta.value === 'Draft note kept',
    { calls: androidCalls - callsBeforeCancel, err: h.host.querySelector('.comp-err')?.textContent ?? null });

  // 2c. Permission denied
  mode = 'denied';
  const callsBeforeDenied = androidCalls;
  const itemsDenied = await h.openClip();
  const takeBtnDenied = itemsDenied.find((b) => b.textContent.trim() === 'Take a photo');
  if (takeBtnDenied) {
    await h.m.act(async () => { takeBtnDenied.click(); await sleep(30); });
  }
  const errText = h.host.querySelector('.comp-err')?.textContent?.trim() ?? '';
  check('Denied: shows exact inline camera error and leaves composer state unchanged',
    !!takeBtnDenied
      && androidCalls === callsBeforeDenied + 1
      && errText === 'Camera access is off. Allow it in Android settings to take photos.'
      && !h.host.querySelector('.attthumb')
      && !!h.host.querySelector('.attchip')
      && !!h.host.querySelector('.replybar')
      && ta.value === 'Draft note kept',
    { calls: androidCalls - callsBeforeDenied, errText, text: ta.value });

  await h.cleanup();
}

// 3. Installed phone Hubchat Web success + cancel keeps composer state
{
  const WEB_PHOTO = '/picked/abc/photo-20261207-143025.jpg';
  let webMode = 'success';
  let webCalls = 0;
  const h = await mountComposer('results-web', {
    platform: 'android',
    web: true,
    isWebGlobal: true,
    env: { standalone: true, coarse: true, ua: 'Mozilla/5.0 (Linux; Android 15; Pixel 8) Mobile Safari/537.36', uaMobile: true },
    fileInfos: {
      [WEB_PHOTO]: { name: 'photo-20261207-143025.jpg', bytes: 64000 },
    },
    takePhotoImpl: async () => {
      webCalls += 1;
      return webMode === 'success' ? WEB_PHOTO : null;
    },
  });
  const ta = h.host.querySelector('.comp-box textarea');
  const setVal = Object.getOwnPropertyDescriptor(dom.window.HTMLTextAreaElement.prototype, 'value').set;
  await h.m.act(async () => {
    setVal.call(ta, 'Web draft kept');
    ta.dispatchEvent(new dom.window.Event('input', { bubbles: true }));
    await h.composerRef.current.addFiles(['C:\\existing.txt']);
    await sleep(20);
  });

  const btn1 = (await h.openClip()).find((b) => b.textContent.trim() === 'Take a photo');
  if (btn1) await h.m.act(async () => { btn1.click(); await sleep(40); });
  check('Installed phone Web success: attaches photo thumbnail and keeps composer state',
    !!btn1 && webCalls === 1
      && h.host.querySelector('.attthumb img')?.getAttribute('alt') === 'photo-20261207-143025.jpg'
      && !!h.host.querySelector('.attchip')
      && !!h.host.querySelector('.replybar')
      && ta.value === 'Web draft kept');

  webMode = 'cancel';
  const btn2 = (await h.openClip()).find((b) => b.textContent.trim() === 'Take a photo');
  if (btn2) await h.m.act(async () => { btn2.click(); await sleep(30); });
  check('Installed phone Web cancel: invokes camera, attaches nothing, and shows no error',
    !!btn2 && webCalls === 2 && h.host.querySelectorAll('.attthumb').length === 1 && !h.host.querySelector('.comp-err'));

  await h.cleanup();
}

const failed = checks.filter((c) => !c.ok).map((c) => c.name);
const result = { passed: checks.length - failed.length, total: checks.length, failed, checks };
fs.writeFileSync(path.join(out, 'result.json'), JSON.stringify(result, null, 2));
console.log(`${result.passed}/${result.total} passed`);
dom.window.close();
process.exit(failed.length ? 1 : 0);
