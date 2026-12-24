// Offscreen Electron for tools/proof-thread-mentions.mjs: each layout loads the mounted fixture
// (tools/thread-mentions-entry.tsx), types `@thread:` and `#` into the message box, checks the list's exact order,
// picks with Enter and with a click, sends text that must stay plain (`See #1`, `C#`, a heading, a link), and captures
// the lists, dark and light; the desktop layout also opens a feed's message box. Session 0 only. No OS input, media or
// network: http(s) is blocked and every permission denied. Muted; the clipboard is refused and stubbed. Records the
// Windows session of this process and of each renderer.
const fs = require('node:fs'), path = require('node:path'), { execFileSync } = require('node:child_process'); const { app, BrowserWindow, session, clipboard } = require('electron');
const out = process.env.HUBCHAT_RENDERER_OUT;
const sessionOf = pid => { try { return Number(execFileSync('powershell', ['-NoProfile', '-NonInteractive', '-Command', `(Get-Process -Id ${pid}).SessionId`], { encoding: 'utf8', windowsHide: true }).trim()); } catch { return null; } };
if (sessionOf(process.pid) !== 0) { console.error('Session 0 required before creating a window'); process.exit(3); }
app.commandLine.appendSwitch('mute-audio'); app.disableHardwareAcceleration(); app.setPath('userData', path.join(out, 'user-data'));
app.on('window-all-closed', () => {});
let clipboardCalls = 0;
for (const k of Object.keys(clipboard)) if (typeof clipboard[k] === 'function') clipboard[k] = () => { clipboardCalls++; return k === 'availableFormats' ? [] : k === 'has' ? false : ''; };
const sleep = ms => new Promise(r => setTimeout(r, ms));
const same = (a, b) => JSON.stringify(a) === JSON.stringify(b);
// the list is drawn bottom-up: the best row is the LAST one, next to the box. These are the rows top to bottom.
// In the org's chat: the other org's threads (by name, best lowest), then the open chat's closed thread, then its
// open ones. The person's thread `weekend` is never there.
const IN_CHAT = ['reading-list', 'benchmarks', 'old-invoice', 'phase-1', 'billing', 'auth-fix'];
// In a feed's box no thread is "the open chat's": the closed one, then every open one by name.
const IN_FEED = ['old-invoice', 'reading-list', 'phase-1', 'billing', 'benchmarks', 'auth-fix'];
app.whenReady().then(async () => {
  const s = session.defaultSession;
  s.setPermissionRequestHandler((_w, _p, cb) => cb(false)); s.setPermissionCheckHandler(() => false);
  s.webRequest.onBeforeRequest({ urls: ['http://*/*', 'https://*/*'] }, (_, cb) => cb({ cancel: true }));
  const results = []; let passed = true;
  const load = async (platform, open) => {
    const win = new BrowserWindow({ show: false, width: platform === 'desktop' ? 1000 : 390, height: 720, webPreferences: { backgroundThrottling: false, offscreen: true } });
    win.webContents.setAudioMuted(true); win.webContents.setWindowOpenHandler(() => ({ action: 'deny' }));
    await win.loadFile(path.join(out, platform + '.html'), { query: open ? { platform, open } : { platform } });
    const js = code => win.webContents.executeJavaScript(code);
    await js(`(async()=>{const d=performance.now()+25000;while(!window.threadFixture){if(window.threadFixtureError)throw Error(window.threadFixtureError);if(performance.now()>d)throw Error('No fixture');await new Promise(r=>setTimeout(r,20));}})()`);
    const shot = async name => { await sleep(250); fs.writeFileSync(path.join(out, name), (await win.webContents.capturePage()).toPNG()); };
    const r = { platform, open: open || 'chat', session: sessionOf(process.pid), rendererSession: sessionOf(win.webContents.getOSProcessId()), muted: win.webContents.isAudioMuted(), shown: win.isVisible(), checks: [] };
    const check = (name, ok, detail) => { r.checks.push({ name, ok: !!ok, ...(ok ? {} : { detail }) }); if (!ok) passed = false; };
    const type = text => js(`window.threadFixture.type(${JSON.stringify(text)})`);
    return { win, js, shot, r, check, type };
  };
  try {
    for (const platform of ['desktop', 'android']) {
      const { win, js, shot, r, check, type } = await load(platform);
      const me = await js('window.threadFixture.me');
      // `@thread:`: threads only, in exactly this order
      const threads = await type('Please continue in @thread:');
      check('@thread: lists exactly the threads a mention can name, in order (the person\'s thread is not offered)', same(threads, IN_CHAT), threads);
      for (const theme of ['dark', 'light']) { await js(`window.threadFixture.theme(${JSON.stringify(theme)})`); await shot(`thread-list-${platform}-${theme}.png`); }
      await js(`window.threadFixture.theme('dark')`);
      // Enter picks the marked row (the best one), and writes the full mention
      const picked = await js(`window.threadFixture.press('Enter')`);
      check('Enter picks the best row and writes its full mention', new RegExp('^Please continue in @thread:[a-z0-9-]+/' + me.replace(/\./g, '\\.') + '/auth-fix $').test(picked), { picked, me });
      check('the list closes after a pick', (await js('window.threadFixture.rows()')).length === 0);
      // a click picks the row clicked
      const narrowed = await type('@thread:bil');
      check('typing narrows to the thread', same(narrowed, ['billing']), narrowed);
      const clicked = await js(`window.threadFixture.click('billing')`);
      check('a click picks that row', new RegExp('^@thread:[a-z0-9-]+/' + me.replace(/\./g, '\\.') + '/billing $').test(clicked), clicked);
      // `#`: threads and feeds together
      const hash = await type('Post it in #');
      check('# lists threads and feeds together, no contacts', hash.some(x => / \(feed\)$/.test(x)) && same(hash.filter(x => !/\(/.test(x)), IN_CHAT) && !hash.some(x => / \(contact\)$/.test(x)), hash);
      await shot(`hash-list-${platform}-dark.png`);
      // `@feed:` keeps to feeds
      const feeds = await type('See @feed:');
      check('@feed: lists only feeds', feeds.length > 0 && feeds.every(x => / \(feed\)$/.test(x)), feeds);
      // what must stay plain text: no list, and (desktop, where Enter sends) the message goes out as written
      for (const text of ['See #1', 'C#', '# Title', 'see https://example.org/page#top', 'see #-']) {
        const rows = await type(text);
        check(`${JSON.stringify(text)} opens no list`, rows.length === 0, rows);
        if (platform === 'desktop') {
          const after = await js(`window.threadFixture.press('Enter')`);
          const sent = await js('window.threadFixture.sent()');
          check(`${JSON.stringify(text)} + Enter is sent as written`, after === '' && sent.includes(JSON.stringify(text).slice(1, -1)) && !sent.includes('@thread:'), { after, sent: sent.slice(-400) });
        }
      }
      check('@thread:1 still finds the numbered thread', same(await type('@thread:1'), ['phase-1']));
      // typed one key at a time, both ways (Orgtree kept its list from the keystroke before here; second look
      // 2026-12-24): the digit closes the list on that very keystroke, and the threads are back at a bare `#`
      const hasThreads = rows => rows.some(x => !/\(/.test(x));
      check('key by key: See # lists the threads', hasThreads(await type('See #')));
      const digit = await type('See #1');
      check('key by key: the digit closes the list at once', digit.length === 0, digit);
      if (platform === 'desktop') {
        const after = await js(`window.threadFixture.press('Enter')`);
        const sent = await js('window.threadFixture.sent()');
        check('key by key: See #1 + Enter is sent as written', after === '' && !sent.includes('@thread:'), { after, sent: sent.slice(-300) });
      }
      const word = await type('See #1a');
      check('key by key: See #1a asks for a word and names nothing here', word.length === 0, word);
      check('key by key: back at See #1 the list stays closed', (await type('See #1')).length === 0);
      const back = await type('See #');
      check('key by key: back at See # the threads are all there again', same(back.filter(x => !/\(/.test(x)), IN_CHAT), back);
      r.lists = { threads, hash, feeds };
      results.push(r); win.destroy();
    }
    // a feed's message box (desktop): no thread is the open chat's
    {
      const { win, js, shot, r, check, type } = await load('desktop', 'feed');
      const threads = await type('as discussed in @thread:');
      check('in a feed\'s box @thread: lists every nameable thread, none first for a contact', same(threads, IN_FEED), threads);
      await shot('thread-list-feed-desktop-dark.png');
      const hash = await type('see #');
      check('in a feed\'s box # lists threads and feeds', hash.some(x => / \(feed\)$/.test(x)) && hash.some(x => !/\(/.test(x)), hash);
      r.lists = { threads, hash };
      results.push(r); win.destroy();
    }
  } catch (e) { passed = false; results.push({ error: String(e && e.stack || e) }); }
  fs.writeFileSync(path.join(out, 'result.json'), JSON.stringify({ passed, clipboardCalls, results }, null, 2));
  console.log(JSON.stringify({ passed, results: results.map(r => ({ platform: r.platform, open: r.open, session: r.session, failed: (r.checks || []).filter(c => !c.ok), error: r.error })) }));
  app.exit(passed ? 0 : 1);
}).catch(e => { console.error(e); app.exit(1); });
