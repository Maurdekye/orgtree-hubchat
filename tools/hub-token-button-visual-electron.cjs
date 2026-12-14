// Session 0 offscreen Electron visual proof for Settings > Hubs icon-only key button.
// Strictly isolated: verifies SessionId === 0 for main & renderer PIDs before interacting,
// audio muted (--mute-audio + setAudioMuted(true)), all http(s)/ws(s) blocked,
// all permissions denied and Electron clipboard stubbed (clipboardCalls === 0),
// hover triggered strictly via CDP Input.dispatchMouseEvent on our own window.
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

  for (const platform of ["desktop", "android"]) {
    const width = platform === "desktop" ? 1000 : 390;
    const height = platform === "desktop" ? 700 : 760;
    for (const theme of ["dark", "light"]) {
      const checks = [];
      const check = (name, ok, detail) => checks.push({ name, ok: !!ok, ...(ok ? {} : { detail }) });
      const win = new BrowserWindow({
        width,
        height,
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
        if (level >= 3) consoleErrors.push(`${platform}/${theme}: ${message}`);
      });

      const js = (code) => wc.executeJavaScript(code);
      const waitPaint = async (ms = 220) => {
        await js("new Promise(r => requestAnimationFrame(() => requestAnimationFrame(r)))");
        await sleep(ms);
      };
      const shot = async (name) => {
        wc.invalidate();
        await waitPaint(220);
        const file = `${name}.png`;
        fs.writeFileSync(path.join(out, file), (await wc.capturePage()).toPNG());
        return file;
      };

      const shots = [];
      let error = null;
      let rendererPid = null;
      let rendererSession = null;
      try {
        await win.loadFile(path.join(out, platform + ".html"), { query: { platform, theme } });
        await js(`(async () => {
          const d = performance.now() + 15000;
          while (!window.hubTokenVisualReady) {
            if (window.hubTokenVisualError) throw Error(window.hubTokenVisualError);
            if (performance.now() > d) throw Error("Fixture timeout");
            await new Promise(r => setTimeout(r, 25));
          }
        })()`);
        rendererPid = wc.getOSProcessId();
        rendererSession = sessionOf(rendererPid);
        check("main and renderer both run in Session 0", mainSession === 0 && rendererSession === 0, { mainSession, rendererSession });
        await waitPaint(220);

        const rest = await js(`(() => {
          const measure = (sel) => {
            const el = document.querySelector(sel);
            if (!el) return null;
            const r = el.getBoundingClientRect();
            const cs = getComputedStyle(el);
            return {
              text: (el.textContent || "").trim(),
              cls: el.className,
              title: el.getAttribute("title"),
              ariaLabel: el.getAttribute("aria-label"),
              width: Math.round(r.width),
              height: Math.round(r.height),
              cx: Math.round(r.left + r.width / 2),
              cy: Math.round(r.top + r.height / 2),
              borderTop: cs.borderTopWidth,
              borderRight: cs.borderRightWidth,
              borderBottom: cs.borderBottomWidth,
              borderLeft: cs.borderLeftWidth,
              bg: cs.backgroundColor,
              color: cs.color,
            };
          };
          return {
            scrollW: document.documentElement.scrollWidth,
            innerW: window.innerWidth,
            officeKey: measure('button[aria-label="Token for hub Office"]'),
            officeTrash: measure('button[aria-label="Remove hub Office"]'),
            vaultKey: measure('button[aria-label="Set token for hub Vault"]'),
            vaultTrash: measure('button[aria-label="Remove hub Vault"]'),
          };
        })()`);

        const zeroBorder = (m) =>
          !!m && m.borderTop === "0px" && m.borderRight === "0px" && m.borderBottom === "0px" && m.borderLeft === "0px";

        check("no horizontal overflow", rest.scrollW <= rest.innerW + 1, { scrollW: rest.scrollW, innerW: rest.innerW });
        check("normal key button is icon-only, transparent, 0px border, matching trash size",
          !!rest.officeKey &&
          !!rest.officeTrash &&
          rest.officeKey.text === "" &&
          rest.officeKey.cls === "icon-btn" &&
          rest.officeKey.title === "Token" &&
          zeroBorder(rest.officeKey) &&
          rest.officeKey.bg === "rgba(0, 0, 0, 0)" &&
          rest.officeKey.width === rest.officeTrash.width &&
          rest.officeKey.height === rest.officeTrash.height,
          rest,
        );
        const wantAccentColor = theme === "dark" ? "rgb(231, 142, 112)" : "rgb(162, 68, 26)";
        check("token_required key button is icon-btn on, 0px border, accent tint/color, matching trash size",
          !!rest.vaultKey &&
          !!rest.vaultTrash &&
          rest.vaultKey.text === "" &&
          rest.vaultKey.cls === "icon-btn on" &&
          rest.vaultKey.title === "Set token" &&
          zeroBorder(rest.vaultKey) &&
          rest.vaultKey.bg === "rgba(217, 119, 87, 0.16)" &&
          rest.vaultKey.color === wantAccentColor &&
          rest.vaultKey.width === rest.vaultTrash.width &&
          rest.vaultKey.height === rest.vaultTrash.height,
          rest,
        );

        shots.push(await shot(`hubs-${platform}-${theme}`));

        if (platform === "desktop" && rest.officeKey) {
          wc.debugger.attach("1.3");
          try {
            await wc.debugger.sendCommand("Input.dispatchMouseEvent", {
              type: "mouseMoved",
              x: rest.officeKey.cx,
              y: rest.officeKey.cy,
            });
            await waitPaint(240);
            const hovered = await js(`(() => {
              const el = document.querySelector('button[aria-label="Token for hub Office"]');
              if (!el) return null;
              const cs = getComputedStyle(el);
              return {
                matchesHover: el.matches(":hover"),
                bg: cs.backgroundColor,
                color: cs.color,
                borderTop: cs.borderTopWidth,
              };
            })()`);
            const wantHoverBg = theme === "dark" ? "rgb(45, 45, 48)" : "rgb(232, 235, 239)";
            check("hovering normal key button via CDP shows icon-btn hover background with 0px border",
              !!hovered &&
              hovered.matchesHover &&
              hovered.bg === wantHoverBg &&
              hovered.borderTop === "0px",
              hovered,
            );
            shots.push(await shot(`hubs-${platform}-${theme}-hover`));
          } finally {
            if (wc.debugger.isAttached()) wc.debugger.detach();
          }
        }
      } catch (e) {
        error = e instanceof Error ? e.stack || e.message : String(e);
      } finally {
        win.destroy();
      }

      const failed = checks.filter((c) => !c.ok);
      const isolated = mainSession === 0 && rendererSession === 0;
      const verdict = !error && failed.length === 0 && isolated;
      results.push({
        platform,
        theme,
        width,
        height,
        verdict,
        isolated,
        session: { main: mainSession, renderer: rendererSession, mainPid, rendererPid },
        audioMuted: true,
        clipboardDenied: true,
        checksCount: checks.length,
        failed,
        shots,
        error,
      });
    }
  }

  const passed = results.length === 4 && results.every((r) => r.verdict) && clipboardCalls === 0 && consoleErrors.length === 0;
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
  console.log(JSON.stringify({ passed, mainSession, clipboardCalls, consoleErrors, results: results.map((r) => ({ platform: r.platform, theme: r.theme, verdict: r.verdict, session: r.session, checks: r.checksCount, failed: r.failed, shots: r.shots, error: r.error })) }, null, 2));
  app.exit(passed ? 0 : 1);
});
