// Offscreen Electron for tools/proof-sketch-wysiwyg.mjs (user 2026-12-07: "the text when typing a pin or text
// element should be the same color size and font as it appears on the sketch, and should be rendered in exactly
// the same position" + "remove the background color"). For a new text, a new pin, an existing pin's note and an
// existing text, on desktop and phone, at the device scale SKETCH_SCALE (1 or 2): the sheet is captured while the
// words are typed (caret and the field's outline hidden, nothing else) and again after Enter. The two must match:
// no pixel of the page differs, and the ink the edit adds sits in the same box within 1 CSS px. Also captured with
// the caret and outline showing, side by side with the committed page, for people to look at.
// Input only by sendInputEvent to its own window; muted, every permission denied (clipboard included), http(s)
// blocked; records the Windows session of this process and each renderer (both 0).
const fs = require('node:fs'), path = require('node:path'), { execFileSync } = require('node:child_process');
const { app, BrowserWindow, session } = require('electron');
const root = process.env.HUBCHAT_RENDERER_OUT, scale = Number(process.env.SKETCH_SCALE || 1), out = path.join(root, `scale-${scale}`);
fs.mkdirSync(out, { recursive: true });
app.commandLine.appendSwitch('mute-audio'); app.commandLine.appendSwitch('force-device-scale-factor', String(scale));
app.disableHardwareAcceleration(); app.setPath('userData', path.join(out, 'user-data'));
app.on('window-all-closed', () => {});
const sessionOf = pid => { try { return Number(execFileSync('powershell', ['-NoProfile', '-NonInteractive', '-Command', `(Get-Process -Id ${pid}).SessionId`], { encoding: 'utf8', windowsHide: true }).trim()); } catch { return null; } };
const sleep = ms => new Promise(r => setTimeout(r, ms));
const CASES = {
  'text-new': { scene: 'blank', words: 'Ship it Monday' },
  'pin-new': { scene: 'blank', words: 'make this bigger' },
  'pin-edit': { scene: 'reedit', words: 'use the brand red' },
  'text-edit': { scene: 'reedit', words: 'Login card v2' },
};
// the pin's × (delete) is editing chrome beside the words, not the words: hidden with the caret and outline
const HIDE = '.sk-inline>.sk-inline-in,.sk-inline-in{caret-color:transparent!important;outline:none!important}.sk-inline-del{visibility:hidden!important}';

app.whenReady().then(async () => {
  const s = session.defaultSession;
  s.setPermissionRequestHandler((_w, _p, cb) => cb(false)); s.setPermissionCheckHandler(() => false);
  s.webRequest.onBeforeRequest({ urls: ['http://*/*', 'https://*/*'] }, (_, cb) => cb({ cancel: true }));
  const results = [];
  for (const platform of ['desktop', 'android']) for (const [name, c] of Object.entries(CASES)) {
    const checks = [];
    const check = (n, ok, detail) => checks.push({ name: n, ok: !!ok, ...(detail === undefined ? {} : { detail }) });
    const W = platform === 'desktop' ? 1000 : 390, H = 720;
    const win = new BrowserWindow({ show: true, width: W, height: H, useContentSize: true, frame: false, enableLargerThanScreen: true, webPreferences: { backgroundThrottling: false, offscreen: { deviceScaleFactor: scale } } });
    win.setContentSize(W, H);
    win.webContents.setAudioMuted(true);
    const js = code => win.webContents.executeJavaScript(code);
    const call = (fn, ...args) => js(`window.sketchFixture[${JSON.stringify(fn)}](...${JSON.stringify(args)})`);
    let error = null, sess = null;
    try {
      await win.loadFile(path.join(root, platform + '.html'), { query: { platform, theme: 'light', scene: c.scene } });
      await js(`(async()=>{const d=performance.now()+25000;while(!window.sketchFixtureReady){if(window.sketchFixtureError)throw Error(window.sketchFixtureError);if(performance.now()>d)throw Error('No fixture');await new Promise(r=>setTimeout(r,25));}})()`);
      const viewport = await js('[innerWidth, innerHeight, devicePixelRatio]');
      check('the window is its size at this scale', viewport[0] === W && viewport[1] === H && viewport[2] === scale, viewport);
      const mouse = (type, x, y) => win.webContents.sendInputEvent({ type, x: Math.round(x), y: Math.round(y), button: 'left', clickCount: 1, ...(type === 'mouseMove' ? { modifiers: ['leftButtonDown'] } : {}) });
      const key = (k) => { win.webContents.sendInputEvent({ type: 'keyDown', keyCode: k }); win.webContents.sendInputEvent({ type: 'keyUp', keyCode: k }); };
      let page = null;
      const ready = async () => { await js(`(async()=>{const d=performance.now()+8000;while(!window.sketchFixture.page()){if(performance.now()>d)throw Error('no page');await new Promise(r=>setTimeout(r,25));}})()`); await sleep(350); page = await call('page'); };
      const tap = async ([cx, cy]) => { const x = page.x + cx * page.w / page.cw, y = page.y + cy * page.h / page.ch; mouse('mouseDown', x, y); await sleep(30); mouse('mouseUp', x, y); await sleep(250); };
      const use = async (tool, color) => {
        if (platform === 'android') { await call('pick', 'Tool'); await sleep(120); }
        await call('tool', tool);
        if (color) { if (platform === 'android') { await call('pick', 'Colour'); await sleep(120); } await call('color', color); }
        await sleep(120);
      };
      // the sheet, in device pixels (capturePage takes CSS px and returns device px)
      const grab = async () => {
        win.webContents.invalidate(); await sleep(400);
        const rect = { x: Math.floor(page.x), y: Math.floor(page.y), width: Math.floor(page.w), height: Math.floor(page.h) };
        const img = await win.webContents.capturePage(rect);
        return { img, size: img.getSize(), bmp: img.toBitmap() };
      };
      // pixels that differ by more than 40 in any channel, and the box they span (device px)
      const diff = (a, b) => {
        let n = 0, x0 = 1e9, y0 = 1e9, x1 = -1, y1 = -1;
        const w = a.size.width, h = a.size.height;
        if (w !== b.size.width || h !== b.size.height) return { n: -1, sizes: [a.size, b.size] };
        for (let y = 0; y < h; y++) for (let x = 0; x < w; x++) {
          const i = (y * w + x) * 4;
          if (Math.abs(a.bmp[i] - b.bmp[i]) > 40 || Math.abs(a.bmp[i + 1] - b.bmp[i + 1]) > 40 || Math.abs(a.bmp[i + 2] - b.bmp[i + 2]) > 40) {
            n++; if (x < x0) x0 = x; if (y < y0) y0 = y; if (x > x1) x1 = x; if (y > y1) y1 = y;
          }
        }
        return n ? { n, box: [x0, y0, x1, y1] } : { n: 0, box: null };
      };
      await call(c.scene === 'blank' ? 'blank' : 'reedit'); await ready();
      const P = (fx, fy) => [page.cw * fx, page.ch * fy];
      if (name === 'text-new') await use('Text', 'Black');
      if (name === 'pin-new') await use('Pin', 'Red');
      // Undo and Redo look disabled while there is nothing to undo or redo (user 2026-12-07 m801c3ca9d8c3), with the
      // app's disabled look (opacity .45, as .btn[disabled] and .msg-actions); after a step Undo is plain again
      const hist = () => js(`[...document.querySelectorAll('.sk-history button')].map(b=>({label:b.getAttribute('aria-label'),disabled:b.disabled,opacity:Number(getComputedStyle(b).opacity)}))`);
      const h0 = await hist();
      if (c.scene === 'blank') check('on open Undo and Redo are disabled and look it', h0.length === 2 && h0.every(x => x.disabled && x.opacity <= 0.5), h0);
      const before = await grab();
      // start the edit: a tap where a new one goes, or on pin 2 / the text "Login card" of tools/sketch-entry.tsx
      await tap(name === 'text-new' ? P(0.2, 0.3) : name === 'pin-new' ? P(0.25, 0.62) : name === 'pin-edit' ? [820, 640] : [300, 215]);
      const field = await js(`(()=>{const e=document.querySelector('.sk-inline-in');if(!e)return null;const cs=getComputedStyle(e);return {bg:cs.backgroundColor,color:cs.color,border:cs.borderTopWidth,shadow:cs.boxShadow}})()`);
      check('the field typed in place is open', !!field, field);
      check('the field has no background, border or shadow (user: "remove the background color")',
        !!field && /rgba\(0, 0, 0, 0\)|transparent/.test(field.bg) && field.border === '0px' && field.shadow === 'none', field);
      await call('typeInline', c.words); await sleep(150);
      // what people see while typing: caret and outline
      const shown = await grab();
      await js(`(()=>{const s=document.createElement('style');s.id='wys-hide';s.textContent=${JSON.stringify(HIDE)};document.head.append(s)})()`);
      const typing = await grab();
      await js(`document.getElementById('wys-hide')?.remove()`);
      key('Enter'); await sleep(300);
      check('Enter commits (the field closes)', !(await js(`!!document.querySelector('.sk-inline-in')`)));
      const committed = await grab();
      const h1 = await hist();
      check('after the edit Undo is enabled and plain, Redo still disabled', h1[0]?.disabled === false && h1[0]?.opacity === 1 && h1[1]?.disabled === true && h1[1]?.opacity <= 0.5, h1);
      const d = diff(typing, committed), ti = diff(before, typing), ci = diff(before, committed);
      const tol = Math.ceil(scale); // 1 CSS px in device px
      const near = !!ti.box && !!ci.box && ti.box.every((v, i) => Math.abs(v - ci.box[i]) <= tol);
      check('typing and committed pages are the same picture (no pixel differs; caret, outline and × hidden)', d.n === 0, d);
      check('the ink the edit adds sits in the same box while typing and once committed, within 1 CSS px', near, { typing: ti.box, committed: ci.box, tol });
      check('the edit drew something', ci.n > 0, ci);
      check('the captures are the sheet at this scale', committed.size.width === Math.floor(page.w) * scale, { size: committed.size, w: page.w });
      fs.writeFileSync(path.join(out, `${name}-${platform}-typing.png`), shown.img.toPNG());
      fs.writeFileSync(path.join(out, `${name}-${platform}-committed.png`), committed.img.toPNG());
      // side by side for people: typing (caret, outline) | committed
      const pw = Math.ceil((shown.size.width * 2 + 12 * scale) / scale), ph = Math.ceil(shown.size.height / scale);
      const pair = new BrowserWindow({ show: true, width: pw, height: ph, useContentSize: true, frame: false, enableLargerThanScreen: true, webPreferences: { offscreen: { deviceScaleFactor: scale } } });
      pair.setContentSize(pw, ph);
      const img = (x) => `<img style="width:${x.size.width / scale}px;height:${x.size.height / scale}px;display:block" src="${x.img.toDataURL()}">`;
      await pair.loadURL('data:text/html,' + encodeURIComponent(`<body style="margin:0;background:#888;display:flex;gap:12px">${img(shown)}${img(committed)}</body>`));
      pair.webContents.invalidate(); await sleep(500);
      fs.writeFileSync(path.join(out, `${name}-${platform}-side-by-side.png`), (await pair.webContents.capturePage()).toPNG());
      pair.destroy();
      sess = { main: sessionOf(process.pid), renderer: sessionOf(win.webContents.getOSProcessId()) };
    } catch (e) { error = String(e.stack || e); }
    const pageErr = await js('window.sketchFixtureError || null').catch(() => null);
    results.push({ scale, platform, name, checks, error: error || pageErr, session: sess, passed: !error && !pageErr && checks.length > 0 && checks.every(x => x.ok) && sess?.main === 0 && sess?.renderer === 0 });
    win.destroy();
  }
  const passed = results.length === 8 && results.every(r => r.passed);
  fs.writeFileSync(path.join(out, 'result.json'), JSON.stringify({ scale, muted: true, clipboard: 'all permissions denied; never touched', passed, results }, null, 2));
  console.log(JSON.stringify({ scale, passed, results: results.map(r => [r.platform, r.name, r.passed, r.checks.filter(x => !x.ok).map(x => x.name + ' ' + JSON.stringify(x.detail ?? '').slice(0, 200)), r.error && r.error.slice(0, 300)]) }, null, 1));
  app.exit(passed ? 0 : 1);
});
