// Real MessageView + shipping CSS in headless Edge/Chromium via CDP. Run in Session 0
// under the repository kernel Job (3072 MiB); dependencies are resolved in place.
// node tools/proof-rtl-bubble.mjs --out C:/orgtree-build/<agent>/<new-dir>
// Optional --source-ref <base-sha> reads product TS/CSS at that exact Git ref.
// --suite lists runs tools/rtl-lists-entry.tsx instead (right-to-left lists and blockquotes).
import fs from 'node:fs';
import path from 'node:path';
import { createRequire } from 'node:module';
import { spawn, spawnSync, execFileSync } from 'node:child_process';
import { pathToFileURL } from 'node:url';
import { once } from 'node:events';

const arg = name => { const i = process.argv.indexOf(name); return i < 0 ? null : process.argv[i + 1]; };
const repo = process.cwd(), out = path.resolve(arg('--out') || '');
const ref = arg('--source-ref');
const diagnostic = process.argv.includes('--diagnostic');
const lists = arg('--suite') === 'lists';
if (process.env.HUBCHAT_JOB_CONTAINED !== '1' || !/^(?:C:[\\/]orgtree-build|S:[\\/]orgtree[\\/]build)[\\/]/i.test(out)) throw Error('Kernel Job and assigned C output required');
const sessionOf = pid => Number(execFileSync('powershell', ['-NoProfile', '-NonInteractive', '-Command', `(Get-Process -Id ${pid}).SessionId`], { encoding: 'utf8', windowsHide: true }).trim());
if (sessionOf(process.pid) !== 0) throw Error('Test must run in Session 0');
if (fs.existsSync(out)) throw Error('Output directory must be new');
fs.mkdirSync(out, { recursive: true });
const result = { verdict: 'NOT_EXECUTED', ref, browser: null, rows: [] };
const save = () => fs.writeFileSync(path.join(out, 'result.json'), JSON.stringify(result, null, 2));
save();
const deps = createRequire(path.join(process.env.HUBCHAT_DEPENDENCY_ROOT, 'package.json'));
const dom = createRequire(path.join(process.env.HUBCHAT_DOM_DEPENDENCY_ROOT, 'package.json'));
function source(file) {
  if (!ref) return fs.readFileSync(path.join(repo, file), 'utf8');
  const p = spawnSync('git', ['show', `${ref}:${file}`], { cwd: repo, encoding: 'utf8', windowsHide: true });
  if (p.status !== 0) throw Error(p.stderr || String(p.error));
  return p.stdout;
}
const esbuild = dom('esbuild');
try {
  await esbuild.build({ entryPoints: [path.join(repo, lists ? 'tools/rtl-lists-entry.tsx' : 'tools/rtl-bubble-entry.tsx')], outfile: path.join(out, 'entry.js'), bundle: true,
    platform: 'browser', format: 'iife', jsx: 'automatic', metafile: true,
    loader: { '.md': 'text', '.svg': 'text', '.png': 'dataurl', '.woff2': 'file', '.woff': 'file', '.ttf': 'file' },
    plugins: [{ name: 'existing-dependencies-and-base-source', setup(b) {
      // a package missing from HUBCHAT_DEPENDENCY_ROOT (katex) resolves from HUBCHAT_DOM_DEPENDENCY_ROOT
      b.onResolve({ filter: /^[^./][^:]*/ }, a => {
        if (a.kind === 'url-token') return undefined;
        const n = a.path === 'qrcode' ? 'qrcode/lib/browser.js' : a.path;
        try { return { path: deps.resolve(n) }; } catch { return { path: dom.resolve(n) }; }
      });
      if (ref) b.onLoad({ filter: /[/\\]src[/\\].*\.(tsx?|css)$/ }, a => ({ contents: source(path.relative(repo, a.path).replaceAll('\\', '/')), loader: a.path.endsWith('.tsx') ? 'tsx' : a.path.endsWith('.css') ? 'css' : 'ts' }));
    } }],
  });
} finally { esbuild.stop(); }
for (const platform of ['desktop', 'android']) {
  const sheets = ['tokens.css', 'base.css', 'app.css', ...(platform === 'desktop' ? ['desktop.css', 'app-desktop.css'] : ['mobile.css', 'app-mobile.css'])];
  fs.writeFileSync(path.join(out, platform + '.css'), sheets.map(n => source('src/styles/' + n)).join('\n'));
  fs.writeFileSync(path.join(out, platform + '.html'), `<!doctype html><meta charset="utf-8"><meta http-equiv="Content-Security-Policy" content="default-src 'self' data:; style-src 'self' 'unsafe-inline'; connect-src 'none'">${fs.existsSync(path.join(out, 'entry.css')) ? '<link rel="stylesheet" href="entry.css">' : ''}<link rel="stylesheet" href="${platform}.css"><div id="root" style="margin:16px"></div><script src="entry.js"></script>`);
}
const browserPath = process.env.HUBCHAT_CHROMIUM || 'C:/Program Files (x86)/Microsoft/Edge/Application/msedge.exe';
const profile = path.join(out, 'browser-profile');
const browser = spawn(browserPath, ['--headless=new', '--mute-audio', '--disable-gpu', '--no-first-run', '--no-default-browser-check',
  '--disable-background-networking', '--disable-sync', '--disable-extensions', '--remote-debugging-port=0', '--remote-debugging-address=127.0.0.1',
  '--user-data-dir=' + profile, 'about:blank'], { windowsHide: true, stdio: ['ignore', 'pipe', 'pipe'] });
let logs = '', ws, target;
browser.stdout.on('data', d => { logs += d; });
browser.stderr.on('data', d => { logs += d; });
const closed = new Promise(resolve => { browser.once('exit', (code, signal) => resolve({ code, signal })); browser.once('error', error => resolve({ error: String(error) })); });
const timeout = (ms, message) => new Promise((_, reject) => { const t = setTimeout(() => reject(Error(message)), ms); t.unref(); });
try {
  const endpoint = await Promise.race([
    new Promise((resolve, reject) => {
      const read = () => { const m = logs.match(/DevTools listening on (ws:\/\/[^\s]+)/); if (m) resolve(m[1]); };
      browser.stderr.on('data', read); read();
      closed.then(r => reject(Error('Browser exited before CDP: ' + JSON.stringify(r))));
    }), timeout(25000, 'Browser startup timed out before CDP'),
  ]);
  result.browser = { path: browserPath, pid: browser.pid, session: sessionOf(browser.pid), muted: true };
  if (result.browser.session !== 0) throw Error('Child browser must be in Session 0');
  ws = new WebSocket(endpoint); await Promise.race([once(ws, 'open'), timeout(10000, 'CDP connection timeout')]);
  let seq = 0; const pending = new Map(), events = new Map();
  ws.addEventListener('message', e => { const m = JSON.parse(e.data); if (m.id) { const p = pending.get(m.id); if (p) { pending.delete(m.id); m.error ? p.reject(Error(JSON.stringify(m.error))) : p.resolve(m.result); } } else { events.get(m.sessionId + '/' + m.method)?.(m.params); } });
  const send = (method, params = {}, sessionId) => new Promise((resolve, reject) => { const id = ++seq; pending.set(id, { resolve, reject }); ws.send(JSON.stringify({ id, method, params, ...(sessionId ? { sessionId } : {}) })); });
  for (const name of ['clipboard-read', 'clipboard-write']) await send('Browser.setPermission', { permission: { name }, setting: 'denied' });
  result.clipboard = 'clipboard-read and clipboard-write denied before navigation; navigator.clipboard stubbed; no native bridge';
  target = await send('Target.createTarget', { url: 'about:blank' });
  const { sessionId } = await send('Target.attachToTarget', { targetId: target.targetId, flatten: true });
  const call = (method, params) => send(method, params, sessionId);
  await call('Page.enable'); await call('Runtime.enable'); await call('Network.enable');
  await call('Network.setBlockedURLs', { urls: ['http://*', 'https://*', 'ws://*', 'wss://*'] });
  await call('Page.addScriptToEvaluateOnNewDocument', { source: `Object.defineProperty(navigator, 'clipboard', {value:Object.freeze({read:()=>Promise.reject(Error('disabled')),readText:()=>Promise.reject(Error('disabled')),write:()=>Promise.reject(Error('disabled')),writeText:()=>Promise.reject(Error('disabled'))})});window.addEventListener('error',e=>window.rtlError=e.message);` });
  const evaluate = async expression => { const r = await call('Runtime.evaluate', { expression, awaitPromise: true, returnByValue: true }); if (r.exceptionDetails) throw Error(JSON.stringify(r.exceptionDetails)); return r.result.value; };
  for (const platform of ['desktop', 'android']) {
    await call('Emulation.setDeviceMetricsOverride', { width: 1000, height: 700, deviceScaleFactor: 1, mobile: false });
    const loaded = new Promise(resolve => events.set(sessionId + '/Page.loadEventFired', resolve));
    await call('Page.navigate', { url: pathToFileURL(path.join(out, platform + '.html')).href });
    await Promise.race([loaded, timeout(10000, 'Fixture navigation timeout')]);
    await evaluate(`new Promise((resolve,reject)=>{let n=0;const t=setInterval(()=>{if(window.rtlError){clearInterval(t);reject(Error(window.rtlError));}else if(window.rtlFixture){clearInterval(t);resolve(true);}else if(++n>200){clearInterval(t);reject(Error('fixture missing'));}},25)})`);
    const contexts = lists
      ? [{ theme: 'dark', width: platform === 'desktop' ? 568 : 320 }, { theme: 'light', width: platform === 'desktop' ? 880 : 390 }]
      : diagnostic
      ? [{ theme: 'dark', width: platform === 'desktop' ? 568 : 320 }, { theme: 'light', width: platform === 'desktop' ? 880 : 390, fontSize: 22 }]
      : ['dark', 'light'].flatMap(theme => (platform === 'desktop' ? [568, 880] : [320, 390]).map(width => ({ theme, width })));
    for (const { theme, width, fontSize } of contexts) {
      result.rows.push(...await evaluate(`window.rtlFixture.run(${JSON.stringify(platform)},${JSON.stringify(theme)},${width},${diagnostic},${fontSize || 'undefined'})`));
      if (lists || diagnostic || width === (platform === 'desktop' ? 568 : 320)) {
        const shot = await call('Page.captureScreenshot', { format: 'png', captureBeyondViewport: lists });
        fs.writeFileSync(path.join(out, platform + '-' + theme + (lists ? '-' + width : '') + '.png'), Buffer.from(shot.data, 'base64'));
      }
    }
  }
  result.failed = result.rows.flatMap(r => Object.entries(r.checks).filter(([, ok]) => !ok).map(([check]) => ({ id: r.id, platform: r.platform, theme: r.theme, width: r.width, check })));
  result.verdict = result.rows.length === (lists ? 136 : diagnostic ? 40 : 80) && result.failed.length === 0 ? 'PASS' : 'FAIL';
  await send('Browser.close');
  await Promise.race([closed, timeout(10000, 'Browser close timed out')]);
} catch (e) { result.error = String(e.stack || e); }
finally {
  ws?.close();
  if (browser.exitCode === null && browser.signalCode === null) browser.kill();
  result.exit = await Promise.race([closed, timeout(10000, 'Browser did not exit')]);
  fs.writeFileSync(path.join(out, 'browser.log'), logs); save();
}
console.log(JSON.stringify({ verdict: result.verdict, rows: result.rows.length, failed: result.failed?.slice(0, 12), failures: result.failed?.length, error: result.error, exit: result.exit }, null, 2));
process.exitCode = result.verdict === 'PASS' ? 0 : result.verdict === 'FAIL' ? 1 : 2;
