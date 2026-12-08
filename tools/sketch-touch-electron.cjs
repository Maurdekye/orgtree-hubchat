// Offscreen Electron for tools/proof-sketch-touch.mjs (user 2026-12-08: "i cant draw on a sketch on hubuchat on my
// frame", touchscreen, Linux = WebKitGTK; "i can seemingly write text fine"). Desktop and phone widths, dark:
//   webkit  WebKitGTK's sequence, replayed: a finger as synthetic touch events only (touchstart, touchmoves, touchend
//           on the page), then one mouse-type pointerdown/pointerup where it lifted. Pen: a red line is drawn along
//           the drag, and one Undo takes all of it away (one stroke, no extra dot). Text: a tap opens exactly one
//           field; typed and Enter, the text is drawn.
//   cdp     Chromium's own touch (CDP Input.dispatchTouchEvent: touch pointers AND touch events for each contact):
//           the same pen and text checks, so the touch path adds no second stroke or field where touch comes as
//           pointers.
// Nothing here runs WebKitGTK: "webkit" replays the event ORDER WebKit r279944 describes, on Chromium.
// Input only to its own window (CDP and in-page events); muted, every permission denied (clipboard included),
// http(s) blocked; records the Windows session of this process and each renderer (both 0).
const fs = require('node:fs'), path = require('node:path'), { execFileSync } = require('node:child_process');
const { app, BrowserWindow, session } = require('electron');
const root = process.env.HUBCHAT_RENDERER_OUT, out = path.join(root, 'scale-1');
fs.mkdirSync(out, { recursive: true });
app.commandLine.appendSwitch('mute-audio'); app.commandLine.appendSwitch('touch-events', 'enabled');
app.disableHardwareAcceleration(); app.setPath('userData', path.join(out, 'user-data'));
app.on('window-all-closed', () => {});
const sessionOf = pid => { try { return Number(execFileSync('powershell', ['-NoProfile', '-NonInteractive', '-Command', `(Get-Process -Id ${pid}).SessionId`], { encoding: 'utf8', windowsHide: true }).trim()); } catch { return null; } };
const sleep = ms => new Promise(r => setTimeout(r, ms));
const t0 = Date.now(), log = (...a) => console.log(`[${((Date.now() - t0) / 1000).toFixed(1)}s]`, ...a);
// a step that never settles fails its case instead of hanging the run
const within = (ms, p, what) => Promise.race([p, sleep(ms).then(() => { throw Error('timed out: ' + what); })]);
const SCENARIOS = ['webkit', 'cdp'];

app.whenReady().then(async () => {
  const s = session.defaultSession;
  s.setPermissionRequestHandler((_w, _p, cb) => cb(false)); s.setPermissionCheckHandler(() => false);
  s.webRequest.onBeforeRequest({ urls: ['http://*/*', 'https://*/*'] }, (_, cb) => cb({ cancel: true }));
  const results = [];
  for (const platform of ['desktop', 'android']) for (const scenario of SCENARIOS) {
    const checks = [];
    const check = (name, ok, detail) => checks.push({ name, ok: !!ok, ...(ok ? {} : { detail }) });
    const W = platform === 'desktop' ? 1000 : 390, H = 720;
    const win = new BrowserWindow({ show: true, width: W, height: H, useContentSize: true, frame: false, enableLargerThanScreen: true, webPreferences: { backgroundThrottling: false, offscreen: true } });
    win.setContentSize(W, H);
    win.webContents.setAudioMuted(true);
    const js = code => win.webContents.executeJavaScript(code);
    const call = (name, ...args) => js(`window.sketchFixture[${JSON.stringify(name)}](...${JSON.stringify(args)})`);
    const shot = async (tag) => { win.webContents.invalidate(); await sleep(350); fs.writeFileSync(path.join(out, `after-${scenario}-${tag}-${platform}.png`), (await win.webContents.capturePage()).toPNG()); };
    const dbg = win.webContents.debugger;
    let error = null, sess = null;
    try {
      log(platform, scenario, 'attach');
      dbg.attach('1.3');
      await within(10000, win.loadFile(path.join(root, platform + '.html'), { query: { platform, theme: 'dark', scene: 'blank' } }), 'load');
      log('loaded');
      await within(10000, dbg.sendCommand('Emulation.setTouchEmulationEnabled', { enabled: true, maxTouchPoints: 5 }), 'touch emulation');
      log('touch emulation on');
      await js(`(async()=>{const d=performance.now()+25000;while(!window.sketchFixtureReady){if(window.sketchFixtureError)throw Error(window.sketchFixtureError);if(performance.now()>d)throw Error('No fixture');await new Promise(r=>setTimeout(r,25));}})()`);
      const key = (k) => { win.webContents.sendInputEvent({ type: 'keyDown', keyCode: k }); win.webContents.sendInputEvent({ type: 'keyUp', keyCode: k }); };
      let page = null;
      const ready = async () => { await js(`(async()=>{const d=performance.now()+8000;while(!window.sketchFixture.page()){if(performance.now()>d)throw Error('no page');await new Promise(r=>setTimeout(r,25));}})()`); await sleep(350); page = await call('page'); };
      const toWin = ([cx, cy]) => [page.x + cx * page.w / page.cw, page.y + cy * page.h / page.ch];
      const P = (fx, fy) => [page.cw * fx, page.ch * fy];
      const line = (a, b, n = 10) => Array.from({ length: n + 1 }, (_, i) => [a[0] + (b[0] - a[0]) * i / n, a[1] + (b[1] - a[1]) * i / n]);
      // WebKitGTK's order, replayed in the page: touch events only, then the late mouse press and release at the lift
      const webkitDrag = async (pts) => {
        const win_ = pts.map(toWin);
        await js(`(async()=>{const c=document.querySelector('.sk-top');const pts=${JSON.stringify(win_)};
          const T=(x,y)=>new Touch({identifier:0,target:c,clientX:x,clientY:y});
          const te=(type,x,y,down)=>{const t=T(x,y);c.dispatchEvent(new TouchEvent(type,{bubbles:true,cancelable:true,touches:down?[t]:[],targetTouches:down?[t]:[],changedTouches:[t]}));};
          te('touchstart',pts[0][0],pts[0][1],true);
          for(const [x,y] of pts.slice(1)){await new Promise(r=>setTimeout(r,16));te('touchmove',x,y,true);}
          const [lx,ly]=pts[pts.length-1];await new Promise(r=>setTimeout(r,16));te('touchend',lx,ly,false);
          await new Promise(r=>setTimeout(r,30));
          const pe=(type)=>c.dispatchEvent(new PointerEvent(type,{bubbles:true,cancelable:true,pointerId:1,pointerType:'mouse',isPrimary:true,button:0,buttons:type==='pointerdown'?1:0,clientX:lx,clientY:ly}));
          pe('pointerdown');pe('pointerup');})()`);
        await sleep(150);
      };
      // Chromium's own touch: pointers and touch events for each contact
      const cdpDrag = async (pts) => {
        const w = pts.map(toWin).map(([x, y]) => ({ x: Math.round(x), y: Math.round(y) }));
        await within(5000, dbg.sendCommand('Input.dispatchTouchEvent', { type: 'touchStart', touchPoints: [{ ...w[0], id: 0 }] }), 'touchStart');
        for (const p of w.slice(1)) { await sleep(16); await within(5000, dbg.sendCommand('Input.dispatchTouchEvent', { type: 'touchMove', touchPoints: [{ ...p, id: 0 }] }), 'touchMove'); }
        await sleep(16); await within(5000, dbg.sendCommand('Input.dispatchTouchEvent', { type: 'touchEnd', touchPoints: [] }), 'touchEnd');
        await sleep(150);
      };
      const drag = scenario === 'webkit' ? webkitDrag : cdpDrag;
      const use = async (tool, color) => {
        if (platform === 'android') { await call('pick', 'Tool'); await sleep(120); }
        await call('tool', tool);
        if (color) { if (platform === 'android') { await call('pick', 'Colour'); await sleep(120); } await call('color', color); }
        await sleep(80);
      };
      const pixel = ([x, y]) => js(`(()=>{const c=document.querySelector('.sk-sheet canvas');const d=c.getContext('2d').getImageData(${Math.round(x)},${Math.round(y)},1,1).data;return [d[0],d[1],d[2]];})()`);
      const isRed = (p) => p[0] > 180 && p[1] < 110 && p[2] < 110, isWhite = (p) => p[0] > 235 && p[1] > 235 && p[2] > 235;
      const undo = async () => { await js(`document.querySelector('.sk-history button[aria-label="Undo"]').click()`); await sleep(200); };
      const undoOn = () => js(`!document.querySelector('.sk-history button[aria-label="Undo"]').disabled`);

      check('touch events are available in this window (Touch, TouchEvent)', await js(`typeof Touch==='function'&&typeof TouchEvent==='function'`));
      await call('blank'); await ready(); log('page', JSON.stringify(page));
      // the pen: a red line across the middle
      await use('Pen', 'Red');
      const a = P(0.2, 0.5), b = P(0.8, 0.5), mid = P(0.5, 0.5), start = P(0.25, 0.5);
      check('before: the page is white where the line goes', isWhite(await pixel(mid)) && isWhite(await pixel(start)));
      await drag(line(a, b)); log('dragged');
      const pm = await pixel(mid), ps = await pixel(start);
      check('Pen: a finger drag draws a red line along it (middle and near the start)', isRed(pm) && isRed(ps), { mid: pm, start: ps });
      await shot('pen');
      await undo();
      const um = await pixel(mid), ue = await pixel(b);
      check('one Undo takes the whole line away, the lift point included (one stroke, no extra dot)', isWhite(um) && isWhite(ue) && !(await undoOn()), { mid: um, end: ue });
      // the text: a tap opens exactly one field
      await use('Text', 'Red');
      const at = P(0.3, 0.3);
      await drag([at]);
      await sleep(200);
      const fields = await js(`document.querySelectorAll('.sk-inline-in').length`);
      check('Text: a tap opens exactly one field', fields === 1, { fields });
      await call('typeInline', 'Hello'); await sleep(60); key('Enter'); await sleep(250);
      const drawn = await js(`(()=>{const c=document.querySelector('.sk-sheet canvas');const g=c.getContext('2d');const [x,y]=${JSON.stringify(at)};const d=g.getImageData(Math.round(x),Math.round(y-30),Math.round(c.width*0.25),60).data;let n=0;for(let i=0;i<d.length;i+=4)if(d[i]>180&&d[i+1]<110&&d[i+2]<110)n++;return n;})()`);
      check('Text: typed and Enter, the text is drawn in red', drawn > 20, { redPixels: drawn });
      check('Text: one step of Undo history', (await undoOn()) === true && (await js(`document.querySelectorAll('.sk-inline-in').length`)) === 0);
      await shot('text');
      sess = { main: sessionOf(process.pid), renderer: sessionOf(win.webContents.getOSProcessId()) };
      check('runs in Session 0 (main and renderer)', sess.main === 0 && sess.renderer === 0, sess);
      check('no page error', !(await js('window.sketchFixtureError || null')));
    } catch (e) { error = String(e && e.stack || e); log('error', error); }
    try { dbg.detach(); } catch {}
    win.destroy();
    results.push({ platform, scenario, passed: !error && checks.length > 0 && checks.every((c) => c.ok), error, checks });
  }
  const passed = results.length === 4 && results.every((r) => r.passed);
  fs.writeFileSync(path.join(out, 'result.json'), JSON.stringify({ passed, results }, null, 1));
  console.log(JSON.stringify({ passed, failed: results.filter((r) => !r.passed).map((r) => ({ p: r.platform, s: r.scenario, e: r.error, c: r.checks.filter((c) => !c.ok) })) }));
  app.exit(passed ? 0 : 1);
});
