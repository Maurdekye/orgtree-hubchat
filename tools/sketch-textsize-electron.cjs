// Offscreen Electron for tools/proof-sketch-textsize.mjs (user 2026-12-07 m8a299d2ba642: "add a font size option for
// text"). Desktop and phone, device scale SKETCH_SCALE (1):
//   new     a text offers Text size (Small, Medium, Large, Extra large; Medium chosen); four texts typed at the four
//           sizes draw growing in that order; the sent png carries each one's size.
//   resize  Edit sketch on a sketch; its text "Login card" tapped shows its size (Medium); Large chosen with real
//           pointer input keeps the field open and focused and draws the text larger while it is typed; Enter commits
//           exactly that picture; one Undo restores the page as it was, Redo the larger text; the sent png carries Large.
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
const SIZES = [[1.4, 'Small'], [2.2, 'Medium'], [3.4, 'Large'], [5, 'Extra large']];
const HIDE = '.sk-inline-in{caret-color:transparent!important;outline:none!important}';

app.whenReady().then(async () => {
  const s = session.defaultSession;
  s.setPermissionRequestHandler((_w, _p, cb) => cb(false)); s.setPermissionCheckHandler(() => false);
  s.webRequest.onBeforeRequest({ urls: ['http://*/*', 'https://*/*'] }, (_, cb) => cb({ cancel: true }));
  const results = [];
  for (const platform of ['desktop', 'android']) for (const name of ['new', 'resize']) {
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
      await win.loadFile(path.join(root, platform + '.html'), { query: { platform, theme: 'light', scene: name === 'new' ? 'blank' : 'reedit' } });
      await js(`(async()=>{const d=performance.now()+25000;while(!window.sketchFixtureReady){if(window.sketchFixtureError)throw Error(window.sketchFixtureError);if(performance.now()>d)throw Error('No fixture');await new Promise(r=>setTimeout(r,25));}})()`);
      const viewport = await js('[innerWidth, innerHeight, devicePixelRatio]');
      check('the window is its size at this scale', viewport[0] === W && viewport[1] === H && viewport[2] === scale, viewport);
      const mouse = (type, x, y) => win.webContents.sendInputEvent({ type, x: Math.round(x), y: Math.round(y), button: 'left', clickCount: 1 });
      const click = async (x, y) => { mouse('mouseMove', x, y); mouse('mouseDown', x, y); await sleep(30); mouse('mouseUp', x, y); await sleep(200); };
      const key = (k) => { win.webContents.sendInputEvent({ type: 'keyDown', keyCode: k }); win.webContents.sendInputEvent({ type: 'keyUp', keyCode: k }); };
      let page = null;
      const ready = async () => { await js(`(async()=>{const d=performance.now()+8000;while(!window.sketchFixture.page()){if(performance.now()>d)throw Error('no page');await new Promise(r=>setTimeout(r,25));}})()`); await sleep(350); page = await call('page'); };
      const tap = async ([cx, cy]) => click(page.x + cx * page.w / page.cw, page.y + cy * page.h / page.ch);
      // a control pressed with real pointer input (focus moves as it would for a person)
      const press = async (sel) => { const r = await call('rectOf', sel); if (!r) return false; await click(r.x, r.y); return true; };
      const chooseSize = async (label) => {
        if (platform === 'android') { if (!(await press('.sk-pickbtn[aria-label="Text size"]'))) return false; await sleep(120); }
        return press(`.sk-size[aria-label="${label}"]`);
      };
      const sizeLabels = () => js(`[...document.querySelectorAll('.sk-size')].map(b=>b.getAttribute('aria-label'))`);
      const grab = async () => {
        win.webContents.invalidate(); await sleep(400);
        const rect = { x: Math.floor(page.x), y: Math.floor(page.y), width: Math.floor(page.w), height: Math.floor(page.h) };
        const img = await win.webContents.capturePage(rect);
        return { img, size: img.getSize(), bmp: img.toBitmap() };
      };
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
      const hidden = async (f) => { await js(`(()=>{const s=document.createElement('style');s.id='ts-hide';s.textContent=${JSON.stringify(HIDE)};document.head.append(s)})()`); const r = await f(); await js(`document.getElementById('ts-hide')?.remove()`); return r; };
      const attachDoc = async () => { await call('attach'); await sleep(900); return call('savedDoc'); };
      await call(name === 'new' ? 'blank' : 'reedit'); await ready();
      const unit = (u) => Math.max(1, u * Math.max(page.cw, page.ch) / 500);
      if (name === 'new') {
        if (platform === 'android') { await call('pick', 'Tool'); await sleep(120); }
        await call('tool', 'Text'); await sleep(120);
        if (platform === 'android') { await call('pick', 'Colour'); await sleep(120); await call('color', 'Black'); await sleep(120); } else { await call('color', 'Black'); await sleep(120); }
        const opts = await call('options');
        check('a text offers Text size, not a thickness', platform === 'desktop' ? !opts.right.includes('Thick') && opts.right.includes('Large') : opts.pickers.includes('Text size') && !opts.pickers.includes('Thickness'), opts);
        if (platform === 'android') { await call('pick', 'Text size'); await sleep(150); }
        check('the sizes are Small, Medium, Large, Extra large', JSON.stringify(await sizeLabels()) === JSON.stringify(SIZES.map(x => x[1])), await sizeLabels());
        check('Medium is chosen at first', JSON.stringify(await call('pressed')) === '["Medium"]', await call('pressed'));
        // the options as people see them (the phone's Text size picker open)
        win.webContents.invalidate(); await sleep(400);
        fs.writeFileSync(path.join(out, `options-${platform}.png`), (await win.webContents.capturePage()).toPNG());
        if (platform === 'android') { await call('pick', 'Text size'); await sleep(150); }
        const heights = [];
        for (const [i, [, label]] of SIZES.entries()) {
          await chooseSize(label); await sleep(150);
          const before = await grab();
          await tap([page.cw * 0.06, page.ch * (0.14 + i * 0.22)]);
          await call('typeInline', 'Hg'); await sleep(120); key('Enter'); await sleep(300);
          const d = diff(before, await grab());
          heights.push(d.box ? d.box[3] - d.box[1] + 1 : 0);
        }
        check('the four texts grow Small < Medium < Large < Extra large', heights.every((h, i) => h > 0 && (i === 0 || h > heights[i - 1])), heights);
        const ratio = heights[3] / heights[0];
        check('Extra large is drawn about 5/1.4 times Small (within 15%)', Math.abs(ratio / (5 / 1.4) - 1) < 0.15, { ratio, heights });
        fs.writeFileSync(path.join(out, `new-${platform}.png`), (await grab()).img.toPNG());
        const doc = await attachDoc();
        const texts = (doc?.strokes || []).filter(x => x.tool === 'text');
        check('the sent png carries each text at its size', texts.length === 4 && texts.every((t, i) => Math.abs(t.width - unit(SIZES[i][0]) * doc.w / page.cw) < 0.01), { texts: texts.map(t => t.width), page: [page.cw, page.ch], doc: doc && [doc.w, doc.h] });
      } else {
        const orig = await grab();
        await tap([300, 215]); // "Login card" in tools/sketch-entry.tsx (width 7 on 1600: Medium)
        check('tapping the text opens its field', await js(`!!document.querySelector('.sk-inline-in')`));
        const opts = await call('options');
        check('a text being edited offers Text size', platform === 'desktop' ? opts.right.includes('Large') && !opts.right.includes('Thick') : opts.pickers.includes('Text size'), opts);
        if (platform === 'android') { await call('pick', 'Text size'); await sleep(150); }
        check('its size shows as chosen (Medium)', JSON.stringify(await call('pressed')) === '["Medium"]', await call('pressed'));
        if (platform === 'android') { await press('.sk-pickbtn[aria-label="Text size"]'); await sleep(150); }
        check('opening the picker kept the field open', await js(`!!document.querySelector('.sk-inline-in')`));
        await chooseSize('Large'); await sleep(250);
        check('choosing Large keeps the field open and focused', await js(`!!document.querySelector('.sk-inline-in')`) && await call('focusIsField'));
        const typing = await hidden(grab);
        const grew = diff(orig, typing);
        check('while it is typed the text is drawn larger', grew.n > 0, grew);
        key('Enter'); await sleep(300);
        check('Enter commits (the field closes)', !(await js(`!!document.querySelector('.sk-inline-in')`)));
        const committed = await grab();
        check('the committed page is the picture that was typed', diff(typing, committed).n === 0, diff(typing, committed));
        fs.writeFileSync(path.join(out, `resize-${platform}.png`), committed.img.toPNG());
        await press('.sk-history button[aria-label="Undo"]'); await sleep(300);
        check('one Undo restores the page as it was', diff(orig, await grab()).n === 0, diff(orig, await grab()));
        await press('.sk-history button[aria-label="Redo"]'); await sleep(300);
        check('Redo puts the larger text back', diff(committed, await grab()).n === 0, diff(committed, await grab()));
        const doc = await attachDoc();
        const t = (doc?.strokes || []).find(x => x.tool === 'text' && x.text === 'Login card');
        check('the sent png carries the text at Large', !!t && Math.abs(t.width - unit(3.4) * doc.w / page.cw) < 0.01, { width: t?.width, want: unit(3.4) * (doc?.w || 0) / page.cw });
      }
      sess = { main: sessionOf(process.pid), renderer: sessionOf(win.webContents.getOSProcessId()) };
    } catch (e) { error = String(e.stack || e); }
    const pageErr = await js('window.sketchFixtureError || null').catch(() => null);
    results.push({ scale, platform, name, checks, error: error || pageErr, session: sess, passed: !error && !pageErr && checks.length > 0 && checks.every(x => x.ok) && sess?.main === 0 && sess?.renderer === 0 });
    win.destroy();
  }
  const passed = results.length === 4 && results.every(r => r.passed);
  fs.writeFileSync(path.join(out, 'result.json'), JSON.stringify({ scale, muted: true, clipboard: 'all permissions denied; never touched', passed, results }, null, 2));
  console.log(JSON.stringify({ scale, passed, results: results.map(r => [r.platform, r.name, r.passed, r.checks.filter(x => !x.ok).map(x => x.name + ' ' + JSON.stringify(x.detail ?? '').slice(0, 200)), r.error && r.error.slice(0, 300)]) }, null, 1));
  app.exit(passed ? 0 : 1);
});
