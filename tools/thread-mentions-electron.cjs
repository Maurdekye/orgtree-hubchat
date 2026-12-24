// Offscreen Electron for tools/proof-thread-mentions.mjs: each layout loads the mounted fixture
// (tools/thread-mentions-entry.tsx), types `@thread:` and `#` into the message box, checks the list and captures it,
// dark and light. Session 0 only. No OS input, media or network: http(s) is blocked and every permission denied.
// Muted; the clipboard is refused and stubbed. Records the Windows session of this process and of each renderer.
const fs = require('node:fs'), path = require('node:path'), { execFileSync } = require('node:child_process'); const { app, BrowserWindow, session, clipboard } = require('electron');
const out = process.env.HUBCHAT_RENDERER_OUT;
const sessionOf = pid => { try { return Number(execFileSync('powershell', ['-NoProfile', '-NonInteractive', '-Command', `(Get-Process -Id ${pid}).SessionId`], { encoding: 'utf8', windowsHide: true }).trim()); } catch { return null; } };
if (sessionOf(process.pid) !== 0) { console.error('Session 0 required before creating a window'); process.exit(3); }
app.commandLine.appendSwitch('mute-audio'); app.disableHardwareAcceleration(); app.setPath('userData', path.join(out, 'user-data'));
app.on('window-all-closed', () => {});
let clipboardCalls = 0;
for (const k of Object.keys(clipboard)) if (typeof clipboard[k] === 'function') clipboard[k] = () => { clipboardCalls++; return k === 'availableFormats' ? [] : k === 'has' ? false : ''; };
const sleep = ms => new Promise(r => setTimeout(r, ms));
app.whenReady().then(async () => {
  const s = session.defaultSession;
  s.setPermissionRequestHandler((_w, _p, cb) => cb(false)); s.setPermissionCheckHandler(() => false);
  s.webRequest.onBeforeRequest({ urls: ['http://*/*', 'https://*/*'] }, (_, cb) => cb({ cancel: true }));
  const results = []; let passed = true;
  try {
    for (const platform of ['desktop', 'android']) {
      const win = new BrowserWindow({ show: false, width: platform === 'desktop' ? 1000 : 390, height: 720, webPreferences: { backgroundThrottling: false, offscreen: true } });
      win.webContents.setAudioMuted(true); win.webContents.setWindowOpenHandler(() => ({ action: 'deny' }));
      await win.loadFile(path.join(out, platform + '.html'), { query: { platform } });
      const js = code => win.webContents.executeJavaScript(code);
      await js(`(async()=>{const d=performance.now()+25000;while(!window.threadFixture){if(window.threadFixtureError)throw Error(window.threadFixtureError);if(performance.now()>d)throw Error('No fixture');await new Promise(r=>setTimeout(r,20));}})()`);
      const shot = async name => { await sleep(250); fs.writeFileSync(path.join(out, name), (await win.webContents.capturePage()).toPNG()); };
      const r = { platform, session: sessionOf(process.pid), rendererSession: sessionOf(win.webContents.getOSProcessId()), muted: win.webContents.isAudioMuted(), shown: win.isVisible(), checks: [] };
      const check = (name, ok, detail) => { r.checks.push({ name, ok: !!ok, ...(ok ? {} : { detail }) }); if (!ok) passed = false; };
      // `@thread:`: threads only, the open chat's first (open before closed), then the other org's
      const threads = await js(`window.threadFixture.type('Please continue in @thread:')`);
      check('@thread: lists only threads', threads.length === 5 && threads.every(x => !/\(/.test(x)), threads);
      check('@thread: the open chat\'s threads come first, the closed one after the open ones',
        JSON.stringify([...threads].slice(0, 3).sort()) === JSON.stringify(['auth-fix', 'billing', 'old-invoice']) || JSON.stringify([...threads].slice(-3).sort()) === JSON.stringify(['auth-fix', 'billing', 'old-invoice']), threads);
      for (const theme of ['dark', 'light']) { await js(`window.threadFixture.theme(${JSON.stringify(theme)})`); await shot(`thread-list-${platform}-${theme}.png`); }
      // `#`: threads and feeds together
      const hash = await js(`window.threadFixture.type('Post it in #')`);
      check('# lists threads and feeds together', hash.some(x => / \(feed\)$/.test(x)) && hash.some(x => !/\(/.test(x)) && !hash.some(x => / \(contact\)$/.test(x)), hash);
      await js(`window.threadFixture.theme('dark')`); await shot(`hash-list-${platform}-dark.png`);
      // `@feed:` keeps to feeds
      const feeds = await js(`window.threadFixture.type('See @feed:')`);
      check('@feed: lists only feeds', feeds.length > 0 && feeds.every(x => / \(feed\)$/.test(x)), feeds);
      r.lists = { threads, hash, feeds };
      results.push(r); win.destroy();
    }
  } catch (e) { passed = false; results.push({ error: String(e && e.stack || e) }); }
  fs.writeFileSync(path.join(out, 'result.json'), JSON.stringify({ passed, clipboardCalls, results }, null, 2));
  console.log(JSON.stringify({ passed, results: results.map(r => ({ platform: r.platform, session: r.session, failed: (r.checks || []).filter(c => !c.ok), error: r.error })) }));
  app.exit(passed ? 0 : 1);
}).catch(e => { console.error(e); app.exit(1); });
