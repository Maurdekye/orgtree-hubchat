// Offscreen Electron driver of tools/proof-follow-bottom.mjs: the desktop layout (1280x800) and the Android layout
// (412x800) at HUBCHAT_FOLLOW_SCALE (the offscreen window's deviceScaleFactor: the command-line switch alone leaves
// an offscreen page at 1, measured 2026-12-09; each result records the page's devicePixelRatio and a run whose
// ratio is not the asked scale fails). Session 0 only, muted, network blocked, every
// permission refused. At scale 1 it runs every step of the fixture (tools/follow-bottom-entry.tsx); at the other
// scales the steps that depend on how positions round. At every scale it then moves the view with REAL input: the
// browser's own wheel scrolling (scale 1) and its own touch scrolling, sent through the debugger protocol (no OS
// input). Red (the source before the fix) must fail exactly the checks named below, and captures before-*.png;
// green must pass them all, and captures after-*.png.
const fs = require("node:fs");
const path = require("node:path");
const { execFileSync } = require("node:child_process");
const { app, BrowserWindow, session } = require("electron");

const rootOut = process.env.HUBCHAT_RENDERER_OUT, subOut = process.env.HUBCHAT_FOLLOW_SUBOUT;
const scale = process.env.HUBCHAT_FOLLOW_SCALE || "1";
const red = process.env.HUBCHAT_PROOF_PHASE === "red";
const full = Number(scale) === 1;
app.commandLine.appendSwitch("mute-audio");
app.commandLine.appendSwitch("force-device-scale-factor", String(scale));
app.commandLine.appendSwitch("touch-events", "enabled");
app.disableHardwareAcceleration();
app.setPath("userData", path.join(subOut, "user-data"));
app.on("window-all-closed", () => {});
const sessionOf = (pid) => { try { return Number(execFileSync("powershell", ["-NoProfile", "-NonInteractive", "-Command", `(Get-Process -Id ${pid}).SessionId`], { encoding: "utf8", windowsHide: true }).trim()); } catch { return null; } };
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

// the steps whose outcome depends on how positions round
const SCALED = ["composer-resize", "return-short", "placeholder", "wheel-notch", "tiny-touch", "past-the-end", "no-input-up", "nudge-while-typing", "idle-writes", "android-keyboard"];
// What the source before the fix (integ/hubchat-1.7.2 a7185a1) fails: measured there on 2026-12-09, at every scale
// a check runs at. The other checks pass there too and are guards: every never-sticky check, the real wheel and the
// real finger, the reader's row under a late picture and an older page, and the short chat's older page (the old
// code pulled the view up and its own next scroll event put it back within the frame). HUBCHAT_FOLLOW_RED replaces it.
const RED = JSON.parse(process.env.HUBCHAT_FOLLOW_RED || "null") || {
  both: [
    "a move down that stops a pixel or two short of the end (a rounding gap) follows the next message",
    "a move down that stops 12 px short, inside the blank bottom padding, follows the next message",
    "a chat that fits its view, opened with an unread message, follows once messages overflow it",
    "a chat opened on its waiting question, which is its last message, follows the next message",
    "sending after a jump to a quoted message goes to the newest and follows the reply",
    "a picture's placeholder keeps its height until the picture has loaded, and the chat stays at its end",
    "a move up of 30 px that no input explains stays up (find in page, autoscroll, accessibility)",
    "a nudge up while the typing row shows stays up when the row ends and the message arrives; the jump control shows and counts it",
  ],
  desktop: [
    // after Tab back down the newest message's bottom is in view, 18 px of blank padding short of the end
    "Shift+Tab up through the messages reads there; Tab back down past the newest message follows again",
    "Settings > Developer > Copy scroll log copies the last scroll steps as numbers and fixed words, with nothing of the chats in it",
  ],
  // the old jump hold let the message slip 4 px when the next one arrived
  android: ["a jump to a quoted message in the last screen holds it there: messages arriving below do not move it, and the jump control shows"],
};
// One more is red by what its step measured. The source before the fix takes the whole-number end
// (scrollHeight - clientHeight) for the end: a move up that ends on that end, or still past it, is not seen there.
// Whether a scale has such a move depends on how its layout rounds (measured 2026-12-09: desktop at scale 1.5 rests
// 0.67 px past and the smallest move is 0.67 px, so it is red there; at 1.25 and 2.625 the move ends above the end).
const PAST = "a finger's smallest move up from a rest past the whole-number end (a fractional scale or zoom) stays there through arrivals";
const SIZES = { desktop: [1280, 800], android: [412, 800] };

app.whenReady().then(async () => {
  const s = session.defaultSession;
  s.setPermissionRequestHandler((_w, _p, cb) => cb(false));
  s.setPermissionCheckHandler(() => false);
  s.webRequest.onBeforeRequest({ urls: ["http://*/*", "https://*/*", "ws://*/*", "wss://*/*"] }, (_, cb) => cb({ cancel: true }));
  const results = [];
  let win;
  try {
    for (const platform of ["desktop", "android"]) {
      const [w, h] = SIZES[platform];
      // shown, but offscreen: no window appears; the page paints and its observers and scroll events run
      win = new BrowserWindow({ show: true, width: w, height: h, useContentSize: true, frame: false, enableLargerThanScreen: true, webPreferences: { backgroundThrottling: false, offscreen: { deviceScaleFactor: Number(scale) } } });
      win.setContentSize(w, h);
      win.webContents.setAudioMuted(true);
      win.webContents.on("console-message", (_e, _l, m) => { if (/error|warn/i.test(m)) console.log(platform + " page: " + String(m).slice(0, 300)); });
      await win.loadFile(path.join(rootOut, platform + ".html"), { query: { platform, scale } });
      const pid = { main: process.pid, renderer: win.webContents.getOSProcessId() };
      const sess = { main: sessionOf(pid.main), renderer: sessionOf(pid.renderer) };
      if (!pid.renderer || sess.main !== 0 || sess.renderer !== 0) throw Error("Session 0 required for both processes");
      const js = (code) => win.webContents.executeJavaScript(code);
      const recorder = await js("Object.hasOwn(navigator, 'clipboard') && window.__copied?.length === 0 && typeof window.require === 'undefined'");
      if (!recorder) throw Error("Missing isolated clipboard or unexpected native bridge");
      await js(`(async()=>{const d=performance.now()+25000;while(!window.followFixture){if(window.followFixtureError)throw Error(window.followFixtureError);if(performance.now()>d)throw Error('No fixture');await new Promise(r=>setTimeout(r,20));}})()`);
      const dpr = await js("window.devicePixelRatio"), viewport = await js("[window.innerWidth, window.innerHeight]");
      const all = await js("window.followFixture.steps");
      const steps = full ? all : all.filter((n) => SCALED.includes(n));
      const actions = [];
      for (const step of steps) {
        const state = await js(`window.followFixture.step(${JSON.stringify(step)})`);
        actions.push({ step, state });
        console.log(platform + " " + step + ": " + JSON.stringify(state).slice(0, 400));
      }
      // The browser's own scrolling: a real wheel (scale 1) and a real finger (every scale) over the timeline, sent
      // through the debugger protocol (Input.dispatchMouseEvent, Input.dispatchTouchEvent). They reach this window
      // only: no OS input. The engine turns the finger into its own touch, pointer and scroll events, in its own
      // order (a touch pointer's pointercancel comes when panning starts, the touchend when the finger lifts).
      // (Input.synthesizeScrollGesture ends an offscreen Electron 44 with exit -36861: measured 2026-12-09.)
      const real = {};
      {
        const read = () => js(`(()=>{const el=document.querySelector(".timeline");return {top:el.scrollTop,gap:el.scrollHeight-el.scrollTop-el.clientHeight,mode:el.dataset.follow||null}})()`);
        const arrive = () => js(`window.followFixture.step("real-arrive")`);
        const dbg = win.webContents.debugger;
        let at = null;
        const prepare = async () => { at = await js(`(async()=>{const f=window.followFixture;await f.step("real-prepare");const r=document.querySelector(".timeline").getBoundingClientRect();return {x:Math.round(r.left+r.width/2),y:Math.round(r.top+r.height/2),left:Math.round(r.left+24),bottom:Math.round(r.bottom)}})()`); };
        const report = async (r) => { real[r.kind] = r; await js(`window.followFixture.step("real-report:" + ${JSON.stringify(JSON.stringify(r))})`); };
        const touch = (type, x, y) => dbg.sendCommand("Input.dispatchTouchEvent", { type, touchPoints: type === "touchEnd" ? [] : [{ x, y, id: 1 }] });
        /** A finger down at (x, y), moved `dy` px (down the screen = toward older messages) in steps, rested, lifted. */
        const drag = async (x, y, dy, step, until) => {
          await touch("touchStart", x, y);
          const n = Math.ceil(Math.abs(dy) / step);
          for (let i = 1; i <= n; i++) { await sleep(16); await touch("touchMove", x, y + Math.sign(dy) * Math.min(Math.abs(dy), i * step)); if (until && await until()) break; }
          await sleep(180); // the finger rests: no fling follows
          await touch("touchEnd", x, y); await sleep(350);
        };
        try { dbg.attach("1.3"); } catch (e) { real.attach = String(e && e.message || e); }
        const wheel = async (dy) => { await dbg.sendCommand("Input.dispatchMouseEvent", { type: "mouseWheel", x: at.x, y: at.y, deltaX: 0, deltaY: dy }); await sleep(450); };
        const upDown = async (kind, up, down) => {
          await prepare();
          const start = await read();
          await up();
          const moved = await read();
          await arrive(); await arrive(); await sleep(1600); await arrive();
          const held = await read();
          for (let i = 0; i < 14 && (await read()).gap > 1; i++) await down();
          const back = await read();
          await arrive(); await sleep(300);
          const followed = await read();
          return { kind, ran: true, start, moved, held, back, followed, movedUp: moved.top < start.top - 0.2, stayed: Math.abs(held.top - moved.top) <= 0.5, returned: back.gap <= 1, follows: followed.gap <= 2 };
        };
        // Pushing on toward newer messages at the very end, where nothing can move. After an arrival the feed's own
        // write has put the view at its whole-number end; the thread that scrolls for a finger or a wheel may have an
        // end of its own, up to 1 px short of it, and take the view there (measured in Orgtree's chats panel).
        const push = async (how) => {
          await prepare(); await arrive(); await sleep(300);
          const start = await read();
          await how();
          const after = await read();
          await arrive(); await sleep(300);
          const arrived = await read();
          return { push: { start, after, arrived }, pushBy: Math.round((start.top - after.top) * 1000) / 1000, pushFollows: arrived.gap <= 2 };
        };
        if (full) await report(await (async () => {
          const r = await upDown("wheel", () => wheel(-120), () => wheel(240));
          return Object.assign(r, await push(() => wheel(240)));
        })().catch((e) => ({ kind: "wheel", ran: false, error: String(e && e.message || e) })));
        await report(await (async () => {
          // a drag of 40 px toward older messages, arrivals, then drags back to the end
          const r = await upDown("touch", () => drag(at.x, at.y, 40, 4), () => drag(at.x, at.y, -160, 8));
          // the smallest move a finger can make: it stops at the first scroll the engine reports
          await prepare();
          const t0 = await read();
          await drag(at.x, at.y, 48, 1, async () => (await read()).top < t0.top - 0.01);
          const t1 = await read();
          await arrive(); await arrive(); await sleep(1600); await arrive();
          const t2 = await read();
          Object.assign(r, { tiny: { start: t0, moved: t1, held: t2 }, tinyBy: Math.round((t0.top - t1.top) * 1000) / 1000, tinyMoved: t1.top < t0.top - 0.01, tinyStayed: Math.abs(t2.top - t1.top) <= 0.01 });
          // a tap whose finger drifts 5 px and scrolls nothing, then a clean tap, each at the end: still following
          // ("scrolls": the view moved up; a view that went down meanwhile followed content that grew)
          await prepare();
          const w0 = await read();
          await touch("touchStart", at.left, at.bottom - 16); await sleep(20); await touch("touchMove", at.left, at.bottom - 13); await sleep(20); await touch("touchMove", at.left, at.bottom - 11); await sleep(40); await touch("touchEnd", at.left, at.bottom - 11);
          await sleep(120);
          const w1 = await read();
          await arrive(); await sleep(500);
          const w2 = await read();
          await touch("touchStart", at.left, at.bottom - 8); await sleep(60); await touch("touchEnd", at.left, at.bottom - 8); await sleep(120);
          await arrive(); await sleep(300);
          const c2 = await read();
          Object.assign(r, { drift: { start: w0, after: w1, arrived: w2 }, driftScrolled: w1.top < w0.top - 0.01, driftFollows: w2.gap <= 2, tap: c2, tapFollows: c2.gap <= 2 });
          return Object.assign(r, await push(() => drag(at.x, at.y, -80, 8)));
        })().catch((e) => ({ kind: "touch", ran: false, error: String(e && e.message || e) })));
        try { dbg.detach(); } catch { /* already gone */ }
      }
      win.webContents.invalidate(); await sleep(300);
      if (full) fs.writeFileSync(path.join(subOut, `${red ? "before" : "after"}-${platform}.png`), (await win.webContents.capturePage()).toPNG());
      const checks = await js("window.followFixture.checks"), copied = await js("(window.__copied||[]).length");
      if (win.webContents.getOSProcessId() !== pid.renderer) throw Error("Renderer changed during proof");
      const failed = checks.filter((c) => !c.ok).map((c) => c.name);
      const past = (actions.find((a) => a.step === "past-the-end") || {}).state;
      const blind = !!past && past.found === true && past.rest + past.by >= -0.01;
      const expected = [...RED.both, ...RED[platform], ...(blind ? [PAST] : [])].filter((n) => checks.some((c) => c.name === n));
      // an offscreen window at a fractional scale is a pixel or two larger than asked (1282x801 at 1.5, measured)
      const sane = Math.abs(dpr - Number(scale)) < 0.02 && Math.abs(viewport[0] - w) <= 2 && Math.abs(viewport[1] - h) <= 2 && checks.length > 0;
      // red: exactly the expected checks fail; green: none
      const verdict = sane && (red ? expected.every((n) => failed.includes(n)) && failed.every((n) => expected.includes(n)) : failed.length === 0);
      results.push({ platform, scale: Number(scale), dpr, viewport, session: sess, pid, recorder, permissionsDenied: true, copied, verdict, failed, expected: red ? expected : undefined, real, checks, actions });
      win.destroy(); win = null;
    }
    const passed = results.length === 2 && results.every((r) => r.verdict && r.session.main === 0 && r.session.renderer === 0);
    fs.writeFileSync(path.join(subOut, "result.json"), JSON.stringify({ passed, scale: Number(scale), phase: red ? "matched red" : "green", results }, null, 2));
    app.exit(passed ? 0 : 1);
  } catch (e) {
    if (win && !win.isDestroyed()) win.destroy();
    console.error(e.stack || String(e));
    app.exit(2);
  }
});
