// Offscreen Electron for tools/proof-sketch.mjs: the mounted sketch sheet (tools/sketch-entry.tsx) on desktop (1000 px)
// and phone (390 px), dark and light. Input only by sendInputEvent to its own window; muted, every permission denied
// (clipboard included), http(s) blocked; records the Windows session of this process and each renderer (both 0).
// Each scenario loads a fresh page and checks visible facts; result.json lists them, after-*.png shows them.
const fs = require('node:fs'), path = require('node:path'), { execFileSync } = require('node:child_process');
const { app, BrowserWindow, session } = require('electron');
const out = process.env.HUBCHAT_RENDERER_OUT;
app.commandLine.appendSwitch('mute-audio'); app.disableHardwareAcceleration(); app.setPath('userData', path.join(out, 'user-data'));
app.on('window-all-closed', () => {});
const sessionOf = pid => { try { return Number(execFileSync('powershell', ['-NoProfile', '-NonInteractive', '-Command', `(Get-Process -Id ${pid}).SessionId`], { encoding: 'utf8', windowsHide: true }).trim()); } catch { return null; } };
const sleep = ms => new Promise(r => setTimeout(r, ms));
const SCENARIOS = ['menus', 'crafted', 'draw', 'reedit', 'undo', 'cases', 'crop', 'chip'];
const FIXTURE_SCENE = { menus: 'menu', crafted: 'crafted', draw: 'blank', reedit: 'reedit', undo: 'reedit', cases: 'menu', crop: 'blank', chip: 'blank' };

app.whenReady().then(async () => {
  const s = session.defaultSession;
  s.setPermissionRequestHandler((_w, _p, cb) => cb(false)); s.setPermissionCheckHandler(() => false);
  s.webRequest.onBeforeRequest({ urls: ['http://*/*', 'https://*/*'] }, (_, cb) => cb({ cancel: true }));
  const results = [];
  for (const platform of ['desktop', 'android']) for (const theme of ['dark', 'light']) for (const scenario of SCENARIOS) {
    const checks = [];
    const check = (name, ok, detail) => checks.push({ name, ok: !!ok, ...(ok ? {} : { detail }) });
    const win = new BrowserWindow({ show: true, width: platform === 'desktop' ? 1000 : 390, height: 720, webPreferences: { backgroundThrottling: false, offscreen: true } });
    win.webContents.setAudioMuted(true);
    const js = code => win.webContents.executeJavaScript(code);
    const call = (name, ...args) => js(`window.sketchFixture[${JSON.stringify(name)}](...${JSON.stringify(args)})`);
    const shot = async (tag) => { win.webContents.invalidate(); await sleep(350); fs.writeFileSync(path.join(out, `after-${scenario}-${tag}-${platform}-${theme}.png`), (await win.webContents.capturePage()).toPNG()); };
    let error = null, sess = null;
    try {
      await win.loadFile(path.join(out, platform + '.html'), { query: { platform, theme, scene: FIXTURE_SCENE[scenario] } });
      await js(`(async()=>{const d=performance.now()+25000;while(!window.sketchFixtureReady){if(window.sketchFixtureError)throw Error(window.sketchFixtureError);if(performance.now()>d)throw Error('No fixture');await new Promise(r=>setTimeout(r,25));}})()`);
      // a move carries the held button (without it Chromium reports buttons 0 and pointer capture never starts)
      const mouse = (type, x, y) => win.webContents.sendInputEvent({ type, x: Math.round(x), y: Math.round(y), button: 'left', clickCount: 1, ...(type === 'mouseMove' ? { modifiers: ['leftButtonDown'] } : {}) });
      const key = (k) => { win.webContents.sendInputEvent({ type: 'keyDown', keyCode: k }); win.webContents.sendInputEvent({ type: 'keyUp', keyCode: k }); };
      let page = null;
      const toWin = ([cx, cy]) => [page.x + cx * page.w / page.cw, page.y + cy * page.h / page.ch];
      const drag = async (pts, release = true) => {
        page = await call('page');
        const [x0, y0] = toWin(pts[0]); mouse('mouseDown', x0, y0); await sleep(20);
        for (const q of pts.slice(1)) { const [x, y] = toWin(q); mouse('mouseMove', x, y); await sleep(14); }
        if (release) { const [x1, y1] = toWin(pts[pts.length - 1]); mouse('mouseUp', x1, y1); }
        await sleep(100);
      };
      const line = (a, b, n = 8) => Array.from({ length: n + 1 }, (_, i) => [a[0] + (b[0] - a[0]) * i / n, a[1] + (b[1] - a[1]) * i / n]);
      const tap = (pt) => drag([pt]);
      const use = async (tool, color) => {
        if (platform === 'android') { await call('pick', 'Tool'); await sleep(120); }
        await call('tool', tool);
        if (color) { if (platform === 'android') { await call('pick', 'Colour'); await sleep(120); } await call('color', color); }
        await sleep(80);
      };
      const label = async (pt, text) => { await tap(pt); await sleep(150); await call('typeInline', text); await sleep(60); key('Enter'); await sleep(150); };
      const ready = async () => { await js(`(async()=>{const d=performance.now()+8000;while(!window.sketchFixture.page()){if(performance.now()>d)throw Error('no page');await new Promise(r=>setTimeout(r,25));}})()`); await sleep(350); page = await call('page'); };
      // the committed page's colour at a canvas point (the lower canvas)
      const pixel = ([x, y]) => js(`(()=>{const c=document.querySelector('.sk-sheet canvas');const d=c.getContext('2d').getImageData(${Math.round(x)},${Math.round(y)},1,1).data;return [d[0],d[1],d[2]];})()`);
      // a pin's disc, left of its white number: 0.55 of its radius (pin width 2.2 * longer side / 500, radius 5 widths)
      const disc = ([x, y]) => [x - 0.55 * 5 * 2.2 * Math.max(page.cw, page.ch) / 500, y];
      const isRed = (p) => p[0] > 180 && p[1] < 110 && p[2] < 110, isWhite = (p) => p[0] > 235 && p[1] > 235 && p[2] > 235;
      const attach = async () => { await call('attach'); await js(`(async()=>{const d=performance.now()+6000;while(document.querySelector('.modal.sketch,.sketch-scr')){if(performance.now()>d)throw Error('sheet still open');await new Promise(r=>setTimeout(r,25));}})()`); await sleep(300); };

      if (scenario === 'menus') {
        await call('menu', 'm-ksk'); await sleep(200);
        const sk = await call('menuLabels');
        check('a sketch made in Hubchat offers Edit sketch and not Sketch on it', sk.includes('Edit sketch') && !sk.includes('Sketch on it'), sk);
        await shot('sketch-menu');
        await call('closeMenu'); await sleep(150);
        await call('menu', 'm-shot'); await sleep(200);
        const ph = await call('menuLabels');
        check('a photo offers Sketch on it and not Edit sketch', ph.includes('Sketch on it') && !ph.includes('Edit sketch'), ph);
        await call('closeMenu'); await sleep(150);
        await call('clip'); await sleep(200);
        const clip = await call('menuLabels');
        check('the paperclip folds out Attach files and New Sketch (user 2026-12-07)', clip.includes('Attach files') && clip.includes('New Sketch') && !clip.includes('Sketch'), clip);
        await shot('clip');
      }
      if (scenario === 'crafted') {
        for (const id of ['m-bomb', 'm-long']) {
          await call('menu', id); await sleep(200);
          const l = await call('menuLabels');
          check(`a crafted png (${id}) is not a sketch: only Sketch on it`, l.includes('Sketch on it') && !l.includes('Edit sketch'), l);
          await call('closeMenu'); await sleep(150);
        }
        check('the crafted pngs crashed nothing', !(await js('window.sketchFixtureError || null')) && await js('!!document.querySelector(".comp-box")'));
        await shot('crafted');
      }
      if (scenario === 'draw') {
        await call('blank'); await ready();
        const P = (fx, fy) => [page.cw * fx, page.ch * fy];
        await use('Box', 'Green'); await drag(line(P(0.16, 0.22), P(0.72, 0.65)));
        const boxOpts = await call('options');
        check('a box offers colour and width', platform === 'desktop' ? boxOpts.right.includes('Thick') && boxOpts.right.includes('Red') : boxOpts.pickers.includes('Thickness') && boxOpts.pickers.includes('Colour'), boxOpts);
        await use('Pin', 'Red');
        const pinOpts = await call('options');
        check('a pin offers colour only (and Clear)', platform === 'desktop' ? !pinOpts.right.includes('Thick') && pinOpts.right.includes('Red') && pinOpts.right.includes('Clear') : !pinOpts.pickers.includes('Thickness') && pinOpts.pickers.includes('Colour'), pinOpts);
        await label(P(0.26, 0.3), 'make this bigger');
        await label(P(0.5, 0.5), 'wrong colour');
        const before = await pixel(disc(P(0.5, 0.5)));
        await drag(line(P(0.5, 0.5), P(0.62, 0.8), 10));
        const left = await pixel(disc(P(0.5, 0.5))), landed = await pixel(disc(P(0.62, 0.8)));
        check('a pin drags to where it is let go', isRed(before) && isWhite(left) && isRed(landed), { before, left, landed });
        await shot('pins');
        await tap(P(0.26, 0.3)); await sleep(200); await call('delPin'); await sleep(200);
        check('the × deletes pin 1', isWhite(await pixel(disc(P(0.26, 0.3)))));
        await attach();
        const text = await call('composerText');
        // pin notes never go into the message box: they travel in the png (user 2026-12-07 ma72307ab8a62)
        check('Attach: one attachment, and the message box text is untouched', (await call('composerAtts')) === 1 && text === '', { text });
        await shot('attached');
      }
      if (scenario === 'reedit') {
        await call('reedit'); await ready();
        check('a received sketch opens as Edit sketch', (await call('sheetTitle')) === 'Edit sketch');
        await tap([820, 640]); await sleep(150);
        await call('typeInline', 'use the brand red'); await sleep(60);
        await shot('edit-note');
        key('Enter'); await sleep(150);
        await attach();
        const text = await call('composerText');
        check('Edit sketch writes no pin note into the message box (user 2026-12-07)', text === '', { text });
      }
      if (scenario === 'undo') {
        // a sketch opened again comes back as its steps (user 2026-12-07 mc8d6a4c101d3): Undo takes away its shapes one
        // at a time, newest first (pin 3, pin 2, ... the box), then is disabled; Redo puts them back in order
        await call('reedit'); await ready();
        const btn = (l) => js(`(()=>{const b=document.querySelector('.sk-history button[aria-label="${l}"]');return b?!b.disabled:null})()`);
        check('Edit sketch opens with Undo available, Redo not', (await btn('Undo')) === true && (await btn('Redo')) === false);
        const pin3 = [420 - 0.55 * 35, 560], pin2 = [820 - 0.55 * 35, 640], boxEdge = [260, 520];
        const isBlue = (p) => p[2] > 180 && p[0] < 110, isGreen = (p) => p[1] > 120 && p[0] < 90 && p[2] < 120;
        check('before: pin 3 and the box are drawn', isBlue(await pixel(pin3)) && isGreen(await pixel(boxEdge)), { pin3: await pixel(pin3), box: await pixel(boxEdge) });
        const undo = async () => { await js(`document.querySelector('.sk-history button[aria-label="Undo"]').click()`); await sleep(150); };
        await undo();
        check('one Undo takes away only the newest shape (pin 3)', isWhite(await pixel(pin3)) && isRed(await pixel(pin2)) && isGreen(await pixel(boxEdge)), { pin3: await pixel(pin3), pin2: await pixel(pin2) });
        await undo();
        check('the next takes away pin 2', isWhite(await pixel(pin2)) && isGreen(await pixel(boxEdge)));
        for (let i = 0; i < 5; i++) await undo();
        check('seven Undos take the page back to blank, and Undo is then disabled', isWhite(await pixel(boxEdge)) && (await btn('Undo')) === false && (await btn('Redo')) === true, { box: await pixel(boxEdge) });
        await shot('undone');
        await js(`document.querySelector('.sk-history button[aria-label="Redo"]').click()`); await sleep(150);
        check('Redo puts the first shape (the box) back', isGreen(await pixel(boxEdge)) && isWhite(await pixel(pin3)));
      }
      if (scenario === 'cases') {
        // the user's Edit sketch cases (2026-12-07): each made through this sheet, attached, then sent and received
        const P = (fx, fy) => [page.cw * fx, page.ch * fy];
        const made = {};
        const box = async () => { await use('Box', 'Red'); await drag(line(P(0.3, 0.3), P(0.6, 0.6))); };
        // (1) a sketch from a blank canvas
        await call('blank'); await ready(); await box(); await attach(); made.blank = await call('lastSaved');
        // (2) a photo uploaded into the message box, sketched on before sending (the pencil on its thumbnail)
        await call('pastePhoto'); await sleep(900); await call('chipPencil'); await ready(); await box(); await attach(); made.upload = await call('lastSaved');
        // (3) a received photo, sketched on (Sketch on it) and sent
        await call('over'); await ready(); await box(); await attach(); made.received = await call('lastSaved');
        check('each case attached a png', Object.values(made).every(x => typeof x === 'string' && x.length > 100), Object.keys(made));
        await win.loadFile(path.join(out, platform + '.html'), { query: { platform, theme, scene: 'echo' } });
        await js(`window.__echo=${JSON.stringify(made)}`);
        await js(`(async()=>{const d=performance.now()+25000;while(!window.sketchFixtureReady){if(window.sketchFixtureError)throw Error(window.sketchFixtureError);if(performance.now()>d)throw Error('No fixture');await new Promise(r=>setTimeout(r,25));}})()`);
        await sleep(600);
        for (const k of Object.keys(made)) for (const dir of ['out', 'in']) {
          const labels = await call('menuOf', `m-${dir}-${k}`); await call('closeMenu'); await sleep(150);
          check(`${dir === 'out' ? 'sent' : "the recipient's copy of"} ${k}: its menu offers Edit sketch (not Sketch on it)`, !!labels && labels.includes('Edit sketch') && !labels.includes('Sketch on it'), labels);
        }
        // the received photo sketched on, reopened from the sent message: the picture under it, the box undoable
        await call('openOn', 'm-out-received'); await ready();
        check('it opens as Edit sketch', (await call('sheetTitle')) === 'Edit sketch');
        const at = P(0.3, 0.45), photoAt = P(0.8, 0.15);
        const nonWhite = (p) => !isWhite(p);
        check('the picture is under the page again and the box is drawn', isRed(await pixel(at)) && nonWhite(await pixel(photoAt)), { box: await pixel(at), photo: await pixel(photoAt) });
        await js(`document.querySelector('.sk-history button[aria-label="Undo"]').click()`); await sleep(200);
        check('Undo takes the box away and leaves the picture', !isRed(await pixel(at)) && nonWhite(await pixel(photoAt)), { box: await pixel(at), photo: await pixel(photoAt) });
        await shot('case3-undone');
      }
      if (scenario === 'crop') {
        await call('over'); await ready();
        const w0 = (await call('pageSize')).w;
        await use('Pan and crop');
        const h = await js(`(()=>{const r=document.querySelector('.sk-handle.h-e').getBoundingClientRect();return {x:r.left+r.width/2,y:r.top+r.height/2};})()`);
        mouse('mouseDown', h.x, h.y); await sleep(20);
        for (let i = 1; i <= 8; i++) { mouse('mouseMove', h.x - i * (platform === 'desktop' ? 22 : 9), h.y); await sleep(14); }
        mouse('mouseUp', h.x - 8 * (platform === 'desktop' ? 22 : 9), h.y); await sleep(200);
        const w1 = (await call('pageSize')).w;
        check('the east handle shrinks the page', w1 < w0 - 50, { w0, w1 });
        await shot('crop');
        await js(`document.querySelector('[aria-label="Undo"]').click()`); await sleep(200);
        check('Undo puts the page size back', (await call('pageSize')).w === w0);
      }
      if (scenario === 'chip') {
        await call('pastePhoto'); await sleep(900);
        check('a pasted photo is attached', (await call('composerAtts')) === 1);
        await call('chipPencil'); await ready();
        check("the pencil on an attached photo opens Sketch on it", (await call('sheetTitle')) === 'Sketch on it');
        const P = (fx, fy) => [page.cw * fx, page.ch * fy];
        await use('Box', 'Yellow'); await drag(line(P(0.3, 0.3), P(0.6, 0.6)));
        await shot('photo-sheet');
        await attach();
        check('saving replaces the attached photo (still one attachment)', (await call('composerAtts')) === 1);
      }
      sess = { main: sessionOf(process.pid), renderer: sessionOf(win.webContents.getOSProcessId()) };
    } catch (e) { error = String(e.stack || e); }
    const pageErr = await js('window.sketchFixtureError || null').catch(() => null);
    results.push({ platform, theme, scenario, checks, error: error || pageErr, session: sess, passed: !error && !pageErr && checks.length > 0 && checks.every(c => c.ok) && sess?.main === 0 && sess?.renderer === 0 });
    win.destroy();
  }
  const passed = results.every(r => r.passed);
  fs.writeFileSync(path.join(out, 'result.json'), JSON.stringify({ passed, results }, null, 2));
  console.log(JSON.stringify({ passed, results: results.map(r => [r.platform, r.theme, r.scenario, r.passed, r.checks.filter(c => !c.ok).map(c => c.name + ' ' + JSON.stringify(c.detail ?? '').slice(0, 160)), r.error && r.error.slice(0, 300)]) }, null, 1));
  app.exit(passed ? 0 : 1);
});
