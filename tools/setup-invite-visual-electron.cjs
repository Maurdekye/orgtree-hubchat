// Session 0 offscreen Electron visual proof for Hubchat's first-screen invite-file setup flow.
// Strictly isolated: verifies SessionId === 0 for main & renderer PIDs before interacting,
// audio muted (--mute-audio + setAudioMuted(true)), all http(s)/ws(s) blocked,
// all permissions denied and Electron clipboard stubbed (clipboardCalls === 0).
const fs = require("node:fs");
const path = require("node:path");
const { execFileSync } = require("node:child_process");
const { app, BrowserWindow, session, clipboard } = require("electron");

const out = process.env.HUBCHAT_RENDERER_OUT;
app.commandLine.appendSwitch("mute-audio");
app.disableHardwareAcceleration();
app.setPath("userData", path.join(out, "user-data"));
app.on("window-all-closed", () => {});

const sessionOf = (pid) => {
  try {
    return Number(
      execFileSync(
        "powershell.exe",
        ["-NoProfile", "-NonInteractive", "-Command", `(Get-Process -Id ${Number(pid)}).SessionId`],
        { encoding: "utf8", windowsHide: true },
      ).trim(),
    );
  } catch {
    return null;
  }
};

let clipboardCalls = 0;
for (const k of Object.keys(clipboard)) {
  if (typeof clipboard[k] === "function") {
    clipboard[k] = () => {
      clipboardCalls++;
      return k === "availableFormats" ? [] : k === "has" ? false : "";
    };
  }
}

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

const CASES = [
  { id: "welcome-desktop-dark", platform: "desktop", theme: "dark", scene: "welcome", width: 1180, height: 760 },
  { id: "welcome-desktop-light", platform: "desktop", theme: "light", scene: "welcome", width: 1180, height: 760 },
  { id: "welcome-phone-dark", platform: "android", theme: "dark", scene: "welcome", width: 390, height: 844 },
  { id: "welcome-phone-light", platform: "android", theme: "light", scene: "welcome", width: 390, height: 844 },
  { id: "preview-desktop-dark", platform: "desktop", theme: "dark", scene: "preview", width: 1180, height: 760 },
  { id: "hubdone-desktop-dark", platform: "desktop", theme: "dark", scene: "hubdone", width: 1180, height: 760 },
];

app.whenReady().then(async () => {
  const mainPid = process.pid;
  const mainSession = sessionOf(mainPid);
  if (mainSession !== 0) {
    const err = `Session 0 required before creating any window (measured SessionId=${mainSession})`;
    fs.writeFileSync(path.join(out, "result.json"), JSON.stringify({ passed: false, mainPid, mainSession, error: err }, null, 2));
    console.error(err);
    app.exit(2);
    return;
  }

  const s = session.defaultSession;
  s.setPermissionCheckHandler(() => false);
  s.setPermissionRequestHandler((_w, _p, cb) => cb(false));
  s.webRequest.onBeforeRequest({ urls: ["http://*/*", "https://*/*", "ws://*/*", "wss://*/*"] }, (_d, cb) => cb({ cancel: true }));

  const results = [];
  const consoleErrors = [];

  for (const c of CASES) {
    const checks = [];
    const check = (name, ok, detail) => checks.push({ name, ok: !!ok, ...(ok ? {} : { detail }) });
    const win = new BrowserWindow({
      width: c.width,
      height: c.height,
      show: false,
      frame: false,
      webPreferences: {
        offscreen: true,
        backgroundThrottling: false,
        nodeIntegration: false,
        contextIsolation: true,
        sandbox: true,
      },
    });
    const wc = win.webContents;
    wc.setAudioMuted(true);
    for (const k of ["copy", "cut", "paste", "pasteAndMatchStyle"]) {
      wc[k] = () => { throw Error("Clipboard denied"); };
    }
    wc.on("console-message", (_e, level, message) => {
      if (level >= 3) consoleErrors.push(`${c.id}: ${message}`);
    });

    const js = (code) => wc.executeJavaScript(code);
    const waitPaint = async (ms = 220) => {
      await js("new Promise(r => requestAnimationFrame(() => requestAnimationFrame(r)))");
      await sleep(ms);
    };

    let error = null;
    let rendererPid = null;
    let rendererSession = null;
    const shotFile = `${c.id}.png`;

    try {
      await win.loadFile(path.join(out, c.platform + ".html"), {
        query: { platform: c.platform, theme: c.theme, scene: c.scene },
      });
      await js(`(async () => {
        const d = performance.now() + 15000;
        while (!window.setupInviteVisualReady) {
          if (window.setupInviteVisualError) throw Error(window.setupInviteVisualError);
          if (performance.now() > d) throw Error("Fixture timeout");
          await new Promise(r => setTimeout(r, 25));
        }
      })()`);
      rendererPid = wc.getOSProcessId();
      rendererSession = sessionOf(rendererPid);
      check("main and renderer both run in Session 0", mainSession === 0 && rendererSession === 0, { mainSession, rendererSession });
      await waitPaint(240);

      const m = await js(`(() => {
        const opts = [...document.querySelectorAll(".fork .fork-opt")].map((b) => {
          const r = b.getBoundingClientRect();
          return { text: (b.textContent || "").trim(), top: Math.round(r.top), bottom: Math.round(r.bottom), width: Math.round(r.width), height: Math.round(r.height) };
        });
        const card = document.querySelector(".ob-card");
        const cr = card ? card.getBoundingClientRect() : null;
        return {
          scrollW: document.documentElement.scrollWidth,
          innerW: window.innerWidth,
          innerH: window.innerHeight,
          cardTop: cr ? Math.round(cr.top) : null,
          cardBottom: cr ? Math.round(cr.bottom) : null,
          opts,
          text: document.body.textContent || "",
          hasSecret: document.documentElement.outerHTML.includes("mhi1_"),
        };
      })()`);

      check("no horizontal overflow", m.scrollW <= m.innerW + 1, { scrollW: m.scrollW, innerW: m.innerW });
      check("invite secret never appears in DOM", !m.hasSecret);
      if (c.platform === "desktop") {
        check("desktop onboarding card top is not clipped", m.cardTop !== null && m.cardTop >= 0, { cardTop: m.cardTop, cardBottom: m.cardBottom });
      }
      if (c.scene === "welcome") {
        const wantCount = c.platform === "android" ? 4 : 3;
        check("expected choice count on first screen", m.opts.length === wantCount, m.opts);
        const inv = m.opts.find((o) => o.text.includes("I have an invite file"));
        check("invite choice has exact subtitle",
          !!inv && inv.text.includes("Someone sent you a .mailhub-invite file. Hubchat joins their mail hub for you."),
          inv,
        );
        if (c.platform === "desktop") {
          check("all desktop choices fit above the fold at default 1180x760 window",
            m.opts.every((o) => o.bottom <= m.innerH - 8),
            { innerH: m.innerH, opts: m.opts },
          );
        } else {
          check("invite choice fits cleanly on phone screen",
            !!inv && inv.bottom <= m.innerH,
            { innerH: m.innerH, inv },
          );
        }
      } else if (c.scene === "preview") {
        check("preview shows plain user wording, hub name, address, expiry, and privacy note",
          m.text.includes("Check who this invite is from. Hubchat joins this hub after you've chosen your name.") &&
          !m.text.toLowerCase().includes("redeemed") &&
          m.text.includes("Team Mail Hub") &&
          m.text.includes("https://team.hub.example:7378") &&
          m.text.includes("2099") &&
          m.text.includes("The hub can read your messages."),
          m.text,
        );
      } else if (c.scene === "hubdone") {
        check("joined hub step shows You've joined <hub>, lead, address, Copy address, joined hub, and Add another hub",
          m.text.includes("You've joined Team Mail Hub") &&
          m.text.includes("Add another hub if you use one, or continue to save your recovery words.") &&
          m.text.includes("@net:alex-rivera.a1b2c3") &&
          m.text.includes("Copy address") &&
          m.text.includes("Team Mail Hub") &&
          m.text.includes("Add another hub"),
          m.text,
        );
      }

      wc.invalidate();
      await waitPaint(220);
      fs.writeFileSync(path.join(out, shotFile), (await wc.capturePage()).toPNG());
    } catch (e) {
      error = e instanceof Error ? e.stack || e.message : String(e);
    } finally {
      win.destroy();
    }

    const failed = checks.filter((x) => !x.ok);
    const isolated = mainSession === 0 && rendererSession === 0;
    results.push({
      id: c.id,
      platform: c.platform,
      theme: c.theme,
      scene: c.scene,
      width: c.width,
      height: c.height,
      verdict: !error && failed.length === 0 && isolated,
      isolated,
      session: { main: mainSession, renderer: rendererSession, mainPid, rendererPid },
      audioMuted: true,
      clipboardDenied: true,
      checksCount: checks.length,
      failed,
      shot: shotFile,
      error,
    });
  }

  const passed = results.length === CASES.length && results.every((r) => r.verdict) && clipboardCalls === 0 && consoleErrors.length === 0;
  const receipt = {
    passed,
    mainPid,
    mainSession,
    audioMuted: true,
    clipboardDenied: true,
    clipboardCalls,
    networkBlocked: true,
    consoleErrors,
    results,
  };
  fs.writeFileSync(path.join(out, "result.json"), JSON.stringify(receipt, null, 2));
  console.log(JSON.stringify({
    passed,
    mainSession,
    clipboardCalls,
    consoleErrors,
    results: results.map((r) => ({ id: r.id, verdict: r.verdict, session: r.session, checks: r.checksCount, failed: r.failed, shot: r.shot, error: r.error })),
  }, null, 2));
  app.exit(passed ? 0 : 1);
});
