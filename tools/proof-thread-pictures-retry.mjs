// Mounted component proof for useThreadPicture / usePicture retry when a connected hub gains picture features.
for (const k of ['HUBCHAT_DEPENDENCY_ROOT', 'HUBCHAT_DOM_DEPENDENCY_ROOT', 'HUBCHAT_RENDERER_OUT', 'HUBCHAT_RENDERER_EVIDENCE', 'HUBCHAT_JOB_CONTAINED']) {
  if (!process.env[k]) throw Error('Use kernel Job wrapper; missing ' + k);
}
import fs from 'node:fs';
import path from 'node:path';
import { createRequire } from 'node:module';
import { pathToFileURL } from 'node:url';

const deps = createRequire(path.join(process.env.HUBCHAT_DEPENDENCY_ROOT, 'package.json'));
const orgdeps = createRequire(path.join(process.env.HUBCHAT_DOM_DEPENDENCY_ROOT, 'package.json'));
const esbuild = orgdeps('esbuild');
const out = process.env.HUBCHAT_RENDERER_OUT;
fs.mkdirSync(out, { recursive: true });
await esbuild.build({
  entryPoints: [path.join(process.cwd(), 'tools/thread-pictures-retry-entry.tsx')],
  outfile: path.join(out, 'entry.mjs'),
  bundle: true,
  format: 'esm',
  platform: 'browser',
  loader: { '.md': 'text', '.svg': 'text', '.png': 'dataurl', '.woff2': 'file', '.woff': 'file', '.ttf': 'file' },
  jsx: 'automatic',
  plugins: [{
    name: 'existing-dependencies',
    setup(b) {
      b.onResolve({ filter: /^[^./][^:]*/ }, (a) => {
        if (a.kind === 'url-token') return undefined;
        const n = a.path === 'qrcode' ? 'qrcode/lib/browser.js' : a.path;
        try { return { path: deps.resolve(n) }; } catch { return { path: orgdeps.resolve(n) }; }
      });
    },
  }],
});
esbuild.stop();

const { JSDOM } = orgdeps('jsdom');
const dom = new JSDOM('<!doctype html><div id="root"></div>', { url: 'http://scratch.invalid' });
for (const key of ['window', 'document', 'navigator', 'HTMLElement', 'HTMLInputElement', 'localStorage', 'location', 'Event', 'MouseEvent', 'KeyboardEvent', 'MutationObserver']) {
  Object.defineProperty(globalThis, key, { value: dom.window[key], configurable: true });
}
globalThis.IS_REACT_ACT_ENVIRONMENT = true;

const { api, store, Avatar, ThreadMark, act, createElement, createRoot } = await import(pathToFileURL(path.join(out, 'entry.mjs')));

const owner = 'frame-user.123456';
const peer = 'primordial-engine.org.ce07d8';
const pngB64 = 'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+j2ioAAAAASUVORK5CYII=';
const threadMeta = { revision: '00000000000000000005-00000000000000000000000000000005', sha256: 'b'.repeat(64), width: 1, height: 1, bytes: 68 };
const threadRec = { ...threadMeta, data: pngB64 };
const profMeta = { picture_owner: '1'.repeat(64), revision: '00000000000000000001-00000000000000000000000000000001', sha256: 'a'.repeat(64), width: 1, height: 1, bytes: 68 };
const profRec = { ...profMeta, data: pngB64 };
const threadRow = {
  key: `${peer}/world-creation`,
  contact: peer,
  thread: 'world-creation',
  open: true,
  of: 'of-1',
  hubs: ['http://primordial.invalid:8765'],
  active: false,
  active_at: null,
  active_hub: null,
  closed_dm: false,
  created_by: null,
  created_at: null,
  state_by: null,
  state_at: null,
  picture: threadMeta,
};

let state = {
  me: { address: owner, name: 'Frame User', id: 'frame-user', picture: null },
  hubs: [{
    url: 'http://primordial.invalid:8765',
    name: 'Primordial',
    state: 'connected',
    error: null,
    retry_at_ms: null,
    max_attachment_bytes: 1000000,
    features: ['v2', 'sync', 'threads'],
    version: '2.8.0',
  }],
  platform: 'desktop',
};

let threadPicCalls = 0;
let profPicCalls = 0;
Object.assign(api, {
  state: async () => state,
  chats: async () => [],
  directory: async () => [],
  threads: async () => [threadRow],
  transfers: async () => ({ rows: [], next: null }),
  onEvent: async () => () => {},
  threadPicture: async () => {
    threadPicCalls++;
    return state.hubs[0].features.includes('thread_pictures') ? threadRec : null;
  },
  picture: async () => {
    profPicCalls++;
    return state.hubs[0].features.includes('profile_pictures') ? profRec : null;
  },
});

await act(async () => { await store.startStore(); });
const root = createRoot(document.getElementById('root'));
const checks = [];
const check = (name, ok) => {
  ok = !!ok;
  checks.push({ name, ok });
  console.log(`${ok ? 'PASS' : 'FAIL'} ${name}`);
};

await act(async () => {
  root.render(createElement('div', null,
    createElement(ThreadMark, { t: threadRow, size: 'row' }),
    createElement(Avatar, { kind: 'org', name: 'Primordial Engine', size: 40, address: peer, picture: profMeta }),
  ));
});
check('ThreadMark stays icon while connected hub lacks thread_pictures', threadPicCalls === 1 && !document.querySelector('img.tpic'));
check('Avatar stays initials while connected hub lacks profile_pictures', profPicCalls === 1 && !document.querySelector('.av img'));

state = {
  ...state,
  hubs: [{ ...state.hubs[0], features: ['v2', 'sync', 'threads', 'thread_pictures'], version: '2.9.0' }],
};
await act(async () => { await store.refreshState(); });
check('ThreadMark retries and renders PNG when connected hub gains thread_pictures',
  threadPicCalls === 2 && document.querySelector('img.tpic')?.getAttribute('src')?.startsWith('data:image/png;base64,'));
check('Avatar does not spuriously refetch when only thread_pictures changed',
  profPicCalls === 1 && !document.querySelector('.av img'));

state = {
  ...state,
  hubs: [{ ...state.hubs[0], features: ['v2', 'sync', 'threads', 'thread_pictures', 'profile_pictures'], version: '2.9.0' }],
};
await act(async () => { await store.refreshState(); });
check('Avatar retries and renders PNG when connected hub gains profile_pictures',
  profPicCalls === 2 && document.querySelector('.av img')?.getAttribute('src')?.startsWith('data:image/png;base64,'));
check('ThreadMark stays cached without extra fetch when profile_pictures is added',
  threadPicCalls === 2 && document.querySelector('img.tpic')?.getAttribute('src')?.startsWith('data:image/png;base64,'));

await act(async () => { root.unmount(); });
dom.window.close();
fs.writeFileSync(process.env.HUBCHAT_RENDERER_EVIDENCE, JSON.stringify({
  scope: 'mounted ThreadMark and Avatar with synthetic native command seam',
  checks,
}, null, 2));
process.exit(checks.every((c) => c.ok) ? 0 : 1);
