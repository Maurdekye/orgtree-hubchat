// Offscreen Electron Session 0 layout proof for tools/proof-system-filters.mjs.
// Captures and verifies desktop (1080x680, 336px sidebar) and phone (390x844, 360x800) Chats filter rows
// when all five buckets (All, Agents, People, Systems, Other) are present.
// Strictly isolated: requires Windows Session 0 (main & renderer), muted audio, blocked http(s), denied permissions/clipboard.
"use strict";
const fs = require("node:fs");
const path = require("node:path");
const { execFileSync } = require("node:child_process");
const { app, BrowserWindow, session } = require("electron");

const out = process.env.HUBCHAT_RENDERER_OUT;
app.commandLine.appendSwitch("mute-audio");
app.disableHardwareAcceleration();
app.setPath("userData", path.join(out, "user-data"));
app.on("window-all-closed", () => {});

const sessionOf = (pid) => {
  try {
    return Number(
      execFileSync(
        "powershell",
        ["-NoProfile", "-NonInteractive", "-Command", `(Get-Process -Id ${Number(pid)}).SessionId`],
        { encoding: "utf8", windowsHide: true },
      ).trim(),
    );
  } catch {
    return null;
  }
};
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

const mainSession = sessionOf(process.pid);
if (mainSession !== 0) {
  console.error("Session 0 required before creating a window; got SessionId=" + mainSession);
  app.exit(2);
}

app.whenReady().then(async () => {
  const s = session.defaultSession;
  s.setPermissionRequestHandler((_w, _p, cb) => cb(false));
  s.setPermissionCheckHandler(() => false);
  s.webRequest.onBeforeRequest({ urls: ["http://*/*", "https://*/*"] }, (_, cb) => cb({ cancel: true }));

  const errors = [];
  const checks = [];
  const shots = [];
  const details = {};
  const rendererSessions = [];
  let clipboardCalls = 0;
  let allMuted = true;
  const check = (name, ok, detail) => checks.push({ name, ok: !!ok, ...(ok ? {} : { detail }) });

  async function withWindow(platform, width, height, fn) {
    const win = new BrowserWindow({
      show: true,
      frame: false,
      enableLargerThanScreen: true,
      width,
      height,
      useContentSize: true,
      webPreferences: { backgroundThrottling: false, offscreen: true },
    });
    win.webContents.setAudioMuted(true);
    allMuted = allMuted && win.webContents.isAudioMuted();
    win.webContents.on("console-message", (ev) => {
      if (ev.level === "error") errors.push(`${platform}@${width}x${height}: ${ev.message}`);
    });
    const js = (code) => win.webContents.executeJavaScript(code);
    const wait = (expr) =>
      js(
        `new Promise((resolve, reject) => { const end = Date.now() + 12000; (function loop() { if (window.__sysFiltersError) return reject(Error(window.__sysFiltersError)); if (${expr}) return resolve(); if (Date.now() > end) return reject(Error('Timeout: ' + ${JSON.stringify(expr)})); setTimeout(loop, 25); })(); })`,
      );
    const paint = async () => {
      win.webContents.invalidate();
      await js("new Promise(r => requestAnimationFrame(() => requestAnimationFrame(r)))");
      await sleep(200);
    };
    const snap = async (name) => {
      await paint();
      fs.writeFileSync(path.join(out, name), (await win.webContents.capturePage()).toPNG());
      shots.push(name);
    };
    try {
      await win.loadFile(path.join(out, platform + ".html"), { query: { platform } });
      // Apply exact viewport dimensions AFTER first page load (Session 0 display is 1024x768).
      win.webContents.debugger.attach("1.3");
      await win.webContents.debugger.sendCommand("Emulation.setDeviceMetricsOverride", {
        width,
        height,
        deviceScaleFactor: 1,
        mobile: platform === "android",
      });
      await wait("window.__sysFilters && window.__sysFilters.ready");
      rendererSessions.push(sessionOf(win.webContents.getOSProcessId()));
      await fn({ js, wait, paint, snap });
      clipboardCalls += Number(await js("window.__clipboardCalls || 0"));
    } finally {
      try { if (!win.isDestroyed() && win.webContents.debugger.isAttached()) win.webContents.debugger.detach(); } catch {}
      if (!win.isDestroyed()) win.destroy();
    }
  }

  try {
    // 1. Desktop at 1080x680 (336px sidebar)
    await withWindow("desktop", 1080, 680, async ({ js, wait, snap }) => {
      await wait("document.querySelectorAll('.filters .fchip').length === 5 && document.querySelectorAll('.crow').length === 7");
      await snap("desktop-1080-all.png");
      const allState = await js("window.__sysFilters.inspect()");
      details.desktopAll = allState;

      check(
        "desktop-1080x680: exact 1080x680 viewport with 336px sidebar",
        allState.windowWidth === 1080 && allState.windowHeight === 680 && allState.boundsRect?.width === 336,
        { windowWidth: allState.windowWidth, windowHeight: allState.windowHeight, side: allState.boundsRect },
      );
      check(
        "desktop-1080x680: all 5 filter chips (All, Agents, People, Systems, Other) fit inside the 336px sidebar and are hit-testable",
        allState.allFullyVisible === true,
        { side: allState.boundsRect, chips: allState.chips },
      );
      check(
        "desktop-1080x680: sidebar and document have zero horizontal overflow",
        !allState.boundsOverflowX && !allState.docOverflowX,
        { boundsOverflowX: allState.boundsOverflowX, docOverflowX: allState.docOverflowX },
      );
      check(
        "desktop-1080x680: wrapped filter row does not overlap chat list",
        allState.noListOverlap === true,
        { containerRect: allState.containerRect, listTop: allState.listTop },
      );

      await js('window.__sysFilters.clickFilter("Systems")');
      await wait("document.querySelectorAll('.crow').length === 3");
      await snap("desktop-1080-systems.png");
      const sysState = await js("window.__sysFilters.inspect()");
      details.desktopSystems = sysState;
      check(
        "desktop-1080x680: Systems filter shows all 3 system chats with all 5 chips visible",
        sysState.allFullyVisible === true &&
          JSON.stringify(sysState.rowNames) === JSON.stringify(["Command Bot", "Weather Bot", "Deploy Bot"]),
        { rowNames: sysState.rowNames, chips: sysState.chips },
      );

      await js('window.__sysFilters.clickFilter("Other")');
      await wait("document.querySelectorAll('.crow').length === 1");
      await snap("desktop-1080-other.png");
      const otherState = await js("window.__sysFilters.inspect()");
      details.desktopOther = otherState;
      check(
        "desktop-1080x680: Other filter shows custom chat with all 5 chips visible",
        otherState.allFullyVisible === true &&
          JSON.stringify(otherState.rowNames) === JSON.stringify(["Slack Bridge"]),
        { rowNames: otherState.rowNames, chips: otherState.chips },
      );
    });

    // 2. Phone at 390x844
    await withWindow("android", 390, 844, async ({ js, wait, snap }) => {
      await wait("document.querySelectorAll('.fchips .fchip').length === 5 && document.querySelectorAll('.crow').length === 7");
      await js('window.__sysFilters.clickFilter("Systems")');
      await wait("document.querySelectorAll('.crow').length === 3");
      await snap("phone-390-systems.png");
      const p390 = await js("window.__sysFilters.inspect()");
      details.phone390 = p390;
      check(
        "phone-390x844: all 5 filter chips fit and Systems shows all 3 system chats without overflow",
        p390.allFullyVisible === true &&
          !p390.docOverflowX &&
          p390.noListOverlap === true &&
          JSON.stringify(p390.rowNames) === JSON.stringify(["Command Bot", "Weather Bot", "Deploy Bot"]),
        { rowNames: p390.rowNames, docOverflowX: p390.docOverflowX, chips: p390.chips },
      );
    });

    // 3. Narrow phone at 360x800
    await withWindow("android", 360, 800, async ({ js, wait, snap }) => {
      await wait("document.querySelectorAll('.fchips .fchip').length === 5 && document.querySelectorAll('.crow').length === 7");
      await js('window.__sysFilters.clickFilter("Other")');
      await wait("document.querySelectorAll('.crow').length === 1");
      await snap("phone-360-other.png");
      const p360 = await js("window.__sysFilters.inspect()");
      details.phone360 = p360;
      check(
        "phone-360x800: all 5 filter chips fit and Other shows custom chat without overflow",
        p360.allFullyVisible === true &&
          !p360.docOverflowX &&
          p360.noListOverlap === true &&
          JSON.stringify(p360.rowNames) === JSON.stringify(["Slack Bridge"]),
        { rowNames: p360.rowNames, docOverflowX: p360.docOverflowX, chips: p360.chips },
      );
    });

    const failed = checks.filter((c) => !c.ok).map((c) => c.name);
    const sessionsOk = mainSession === 0 && rendererSessions.length === 3 && rendererSessions.every((id) => id === 0);
    const passed = failed.length === 0 && errors.length === 0 && sessionsOk && allMuted && clipboardCalls === 0;
    const result = {
      passed,
      session: { main: mainSession, renderers: rendererSessions },
      muted: allMuted,
      clipboardCalls,
      shots,
      checks,
      failed,
      errors,
      details,
    };
    fs.writeFileSync(path.join(out, "result.json"), JSON.stringify(result, null, 2));
    console.log(JSON.stringify({ passed, session: result.session, muted: allMuted, clipboardCalls, shots, failed, errors }, null, 2));
    app.exit(passed ? 0 : 1);
  } catch (e) {
    console.error(e && e.stack ? e.stack : String(e));
    try {
      fs.writeFileSync(path.join(out, "result.json"), JSON.stringify({ passed: false, error: String(e), errors }, null, 2));
    } catch {}
    app.exit(2);
  }
});
