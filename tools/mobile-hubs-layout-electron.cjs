// Session 0 isolated offscreen Electron runner for tools/proof-mobile-hubs-layout.mjs.
// Strictly isolated: verifies SessionId === 0 on main and renderer PIDs before interacting,
// audio muted (--mute-audio + setAudioMuted(true)), all http(s)/ws(s) blocked,
// all permissions denied and Electron clipboard stubbed (clipboardCalls === 0),
// zero OS input.
const fs = require("node:fs");
const path = require("node:path");
const { execFileSync } = require("node:child_process");
const { app, BrowserWindow, session, clipboard } = require("electron");

const out = process.env.HUBCHAT_RENDERER_OUT;
const suffix = process.env.HUBCHAT_CAPTURE_SUFFIX ? `-${process.env.HUBCHAT_CAPTURE_SUFFIX}` : "";
const expectRed = process.env.HUBCHAT_PROOF_PHASE === "red";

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

const VIEWS = [
  { id: "mobile-portrait-390", platform: "android", theme: "dark", width: 390, height: 760, mode: "stacked", interactive: true, scrollShot: true },
  { id: "mobile-portrait-390-light", platform: "android", theme: "light", width: 390, height: 760, mode: "stacked", interactive: false, scrollShot: false },
  { id: "mobile-narrow-320-largefont", platform: "android", theme: "dark", width: 320, height: 760, largefont: "1", mode: "stacked", interactive: false, scrollShot: true },
  { id: "mobile-narrow-320-lan-denied", platform: "android", theme: "dark", width: 320, height: 760, lan: "denied", mode: "stacked", interactive: false, scrollShot: false },
  { id: "mobile-wide-720", platform: "android", theme: "dark", width: 720, height: 680, mode: "side-by-side", interactive: false, scrollShot: false },
  { id: "desktop-1000", platform: "desktop", theme: "dark", width: 1000, height: 700, mode: "side-by-side", interactive: true, scrollShot: false },
];

const HUB_NAMES = [
  "studio-hub",
  "Northwind Research Collective Primary Relay",
  "Example Public Hub",
  "archive-backup-secondary-relay-east-01",
  "Vault Hub",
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

  for (const view of VIEWS) {
    const checks = [];
    const check = (name, ok, detail, redExpected = false) =>
      checks.push({ name, ok: !!ok, redExpected, ...(ok ? {} : { detail }) });

    const win = new BrowserWindow({
      width: view.width,
      height: view.height,
      useContentSize: true,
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
      if (level >= 3) consoleErrors.push(`${view.id}: ${message}`);
    });

    const js = (code) => wc.executeJavaScript(code);
    const waitPaint = async (ms = 220) => {
      await js("new Promise(r => requestAnimationFrame(() => requestAnimationFrame(r)))");
      await sleep(ms);
    };
    const shot = async (name) => {
      wc.invalidate();
      await waitPaint(220);
      const file = `${name}${suffix}.png`;
      fs.writeFileSync(path.join(out, file), (await wc.capturePage()).toPNG());
      return file;
    };

    const shots = [];
    let error = null;
    let rendererPid = null;
    let rendererSession = null;
    let measured = null;

    try {
      const query = { platform: view.platform, theme: view.theme };
      if (view.largefont) query.largefont = view.largefont;
      if (view.lan) query.lan = view.lan;

      await win.loadFile(path.join(out, view.platform + ".html"), { query });
      await js(`(async () => {
        const d = performance.now() + 20000;
        while (!window.mobileHubsReady) {
          if (window.mobileHubsError) throw Error(window.mobileHubsError);
          if (performance.now() > d) throw Error("Fixture timeout");
          await new Promise(r => setTimeout(r, 25));
        }
      })()`);

      rendererPid = wc.getOSProcessId();
      rendererSession = sessionOf(rendererPid);
      check("main and renderer run in Session 0", mainSession === 0 && rendererSession === 0, { mainSession, rendererSession });
      await waitPaint(220);

      // Capture top view before any interactive mutations
      shots.push(await shot(view.id));

      // Measure every hub row's exact layout geometry
      measured = await js(`(() => {
        const scroller = document.querySelector(".scr-body, .set-body");
        const rectOf = (el) => {
          if (!el) return null;
          const r = el.getBoundingClientRect();
          return { left: +r.left.toFixed(1), right: +r.right.toFixed(1), top: +r.top.toFixed(1), bottom: +r.bottom.toFixed(1), width: +r.width.toFixed(1), height: +r.height.toFixed(1) };
        };
        const rows = [...document.querySelectorAll(".set-row, .li")].filter((el) => el.querySelector(".hubst"));
        const hubs = rows.map((row) => {
          row.scrollIntoView({ block: "center" });
          const card = row.closest(".card") || row;
          const t1 = row.querySelector(".t1");
          const t2 = row.querySelector(".t2");
          const urlEl = row.querySelector(".hub-url") || row.querySelector(".t2 .mono");
          const stEl = row.querySelector(".hubst");
          const dotEl = row.querySelector(".hubst .dot");
          const metaEl = row.querySelector(".hub-meta") || row.querySelector(".t2 .dim");
          const sepEl = row.querySelector(".hub-meta-sep");
          const sw = row.querySelector('[role="switch"]');
          const keyBtn = [...row.querySelectorAll("button")].find((b) => b.querySelector('svg.ic path[d^="M12.65 10"]')) || null;
          const trashBtn = row.querySelector('button[aria-label^="Remove hub "]');
          const actionBtn = [...row.querySelectorAll("button.btn")][0] || null;
          const actionsWrap = row.querySelector(".hub-actions") || (sw ? sw.parentElement : null);
          const buttons = [sw, keyBtn, actionBtn, trashBtn].filter(Boolean).map((b) => ({
            label: b.getAttribute("aria-label") || (b.textContent || "").trim(),
            cls: b.className,
            rect: rectOf(b),
            scrollW: b.scrollWidth,
            clientW: b.clientWidth,
          }));
          // Hit-test vertical touch target of switch while row is centered in view
          let switchTopHit = null;
          let switchBottomHit = null;
          if (sw) {
            const sr = sw.getBoundingClientRect();
            const cx = sr.left + sr.width / 2;
            const topEl = document.elementFromPoint(cx, sr.top - 8);
            const botEl = document.elementFromPoint(cx, sr.bottom + 8);
            switchTopHit = !!topEl && (topEl === sw || sw.contains(topEl));
            switchBottomHit = !!botEl && (botEl === sw || sw.contains(botEl));
          }
          const rowRect = rectOf(row);
          const cardRect = rectOf(card);
          const t1Rect = rectOf(t1);
          const t2Rect = rectOf(t2);
          const urlRect = rectOf(urlEl);
          const stRect = rectOf(stEl);
          const dotRect = rectOf(dotEl);
          const actionsRect = rectOf(actionsWrap);
          return {
            name: (t1?.textContent || "").trim(),
            t1FontSize: t1 ? parseFloat(getComputedStyle(t1).fontSize) : 0,
            metaVisibleStartsWithDot: metaEl
              ? (sepEl && getComputedStyle(sepEl).display === "none"
                  ? false
                  : (metaEl.textContent || "").trim().startsWith("·"))
              : false,
            cardRect,
            rowRect,
            t1Rect,
            t2Rect,
            urlRect,
            stRect,
            dotRect,
            actionsRect,
            buttons,
            keyRect: rectOf(keyBtn),
            trashRect: rectOf(trashBtn),
            actionBtnRect: rectOf(actionBtn),
            actionBtnLabel: actionBtn ? (actionBtn.textContent || "").trim() : null,
            actionBtnClipped: actionBtn ? actionBtn.scrollWidth > actionBtn.clientWidth + 1 : false,
            switchRect: rectOf(sw),
            switchTopHit,
            switchBottomHit,
          };
        });
        if (scroller) scroller.scrollTop = 0;
        return {
          innerWidth: window.innerWidth,
          docScrollWidth: document.documentElement.scrollWidth,
          scrollerScrollWidth: scroller ? scroller.scrollWidth : 0,
          scrollerClientWidth: scroller ? scroller.clientWidth : 0,
          hubs,
        };
      })()`);

      check("all 5 synthetic hub cards rendered", measured.hubs.length === HUB_NAMES.length, { count: measured.hubs.length });
      check(
        "no horizontal overflow on document or scroll container",
        measured.docScrollWidth <= measured.innerWidth + 1 &&
          measured.scrollerScrollWidth <= measured.scrollerClientWidth + 1,
        {
          innerWidth: measured.innerWidth,
          docScrollWidth: measured.docScrollWidth,
          scrollerScrollWidth: measured.scrollerScrollWidth,
          scrollerClientWidth: measured.scrollerClientWidth,
        },
        view.mode === "stacked",
      );

      for (const h of measured.hubs) {
        const pfx = `${h.name}: `;
        const detailsBottom = Math.max(h.t1Rect.bottom, h.t2Rect.bottom);
        const detailsRight = Math.max(h.t1Rect.right, h.t2Rect.right);

        // Status dot must remain circular (never squished into a sliver)
        check(
          pfx + "status dot is circular and un-squished",
          !!h.dotRect && Math.abs(h.dotRect.width - h.dotRect.height) <= 0.6 && h.dotRect.width >= 7,
          h.dotRect,
          view.mode === "stacked",
        );

        // Every button must stay inside card bounds and not overlap any sibling button
        const insideCard = h.buttons.every(
          (b) =>
            b.rect.left >= h.cardRect.left - 1 &&
            b.rect.right <= h.cardRect.right + 1 &&
            b.rect.top >= h.cardRect.top - 1 &&
            b.rect.bottom <= h.cardRect.bottom + 1,
        );
        let overlapPair = null;
        for (let i = 0; i < h.buttons.length; i++) {
          for (let j = i + 1; j < h.buttons.length; j++) {
            const a = h.buttons[i].rect;
            const b = h.buttons[j].rect;
            if (a.left < b.right - 0.5 && a.right > b.left + 0.5 && a.top < b.bottom - 0.5 && a.bottom > b.top + 0.5) {
              overlapPair = [h.buttons[i].label, h.buttons[j].label, a, b];
            }
          }
        }
        check(
          pfx + "all actions stay inside card bounds without overlapping each other",
          insideCard && !overlapPair,
          {
            cardRect: h.cardRect,
            buttons: h.buttons,
            overlapPair,
          },
          view.mode === "stacked",
        );

        if (h.actionBtnRect) {
          check(
            pfx + "contextual action button label is not clipped",
            !h.actionBtnClipped,
            {
              label: h.actionBtnLabel,
              rect: h.actionBtnRect,
            },
            view.mode === "stacked",
          );
        }

        if (view.mode === "stacked") {
          const widthRatio = h.t2Rect.width / h.cardRect.width;
          check(
            pfx + "details column gets >= 75% of card width on narrow screen",
            widthRatio >= 0.75,
            { t2Width: h.t2Rect.width, cardWidth: h.cardRect.width, widthRatio: +widthRatio.toFixed(3) },
            true,
          );
          check(
            pfx + "action group sits beneath details without overlapping",
            h.actionsRect.top >= detailsBottom - 1,
            { detailsBottom, actionsTop: h.actionsRect.top },
            true,
          );
          check(
            pfx + "mobile key and remove icon buttons have >= 40x40 touch targets and equal size",
            !!h.keyRect &&
              !!h.trashRect &&
              h.keyRect.width >= 40 &&
              h.keyRect.height >= 40 &&
              h.trashRect.width >= 40 &&
              h.trashRect.height >= 40 &&
              Math.abs(h.keyRect.width - h.trashRect.width) <= 0.5 &&
              Math.abs(h.keyRect.height - h.trashRect.height) <= 0.5,
            { keyRect: h.keyRect, trashRect: h.trashRect },
            true,
          );
          if (h.actionBtnRect) {
            check(
              pfx + "mobile contextual button has >= 40px touch target height",
              h.actionBtnRect.height >= 40,
              h.actionBtnRect,
              true,
            );
          }
          check(
            pfx + "mobile enable switch has >= 40px hit target via vertical hit-test",
            h.switchTopHit && h.switchBottomHit,
            { switchRect: h.switchRect, switchTopHit: h.switchTopHit, switchBottomHit: h.switchBottomHit },
            true,
          );
          check(
            pfx + "stacked metadata omits leading separator dot",
            !h.metaVisibleStartsWithDot,
            { metaVisibleStartsWithDot: h.metaVisibleStartsWithDot },
            true,
          );
          if (view.largefont) {
            check(
              pfx + "increased root font size scales hub title >= 20px",
              h.t1FontSize >= 20,
              { t1FontSize: h.t1FontSize },
              true,
            );
          }
          if (view.lan === "denied" && h.name === "studio-hub") {
            check(
              pfx + "Android 17 LAN blocked hub renders Open settings cleanly",
              h.actionBtnLabel === "Open settings",
              { actionBtnLabel: h.actionBtnLabel },
            );
          }
        } else {
          // Wider mobile (720px) and desktop (1000px): side-by-side preserved with generous room
          check(
            pfx + "actions stay side-by-side to the right of details on wider view",
            h.actionsRect.left >= detailsRight - 2 &&
              h.actionsRect.top < detailsBottom &&
              h.actionsRect.bottom > h.t1Rect.top,
            { detailsRight, detailsTop: h.t1Rect.top, detailsBottom, actionsRect: h.actionsRect },
          );
          check(
            pfx + "details retain >= 260px width on wider view",
            h.t2Rect.width >= 260,
            { t2Width: h.t2Rect.width, cardWidth: h.cardRect.width },
          );
          if (view.platform === "desktop" && h.actionBtnLabel) {
            check(pfx + 'desktop retains "Retry now" button label', h.actionBtnLabel === "Retry now", { actionBtnLabel: h.actionBtnLabel });
          }
        }
      }

      if (view.scrollShot) {
        await js("window.mobileHubsHarness.scrollBody(9999)");
        shots.push(await shot(`${view.id}-scrolled`));
        await js("window.mobileHubsHarness.scrollBody(0)");
      }

      // Verify current interactive action behavior on both narrow mobile (390) and desktop (1000)
      if (view.interactive) {
        const actRes = await js(`(async () => {
          const wait = (ms = 60) => new Promise((r) => setTimeout(r, ms));
          window.mobileHubsHarness.resetCalls();

          // 1. Toggle Example Public Hub off then back on
          const sw = document.querySelector('[role="switch"][aria-label="Enable hub Example Public Hub"]');
          const beforeChecked = sw?.getAttribute("aria-checked");
          sw?.click();
          await wait(80);
          const afterDisableChecked = sw?.getAttribute("aria-checked");
          const rowDisabledText = sw?.closest(".li, .set-row")?.textContent || "";
          sw?.click();
          await wait(80);
          const afterReenableChecked = sw?.getAttribute("aria-checked");

          // 2. Click Retry on studio-hub
          const studioRow = [...document.querySelectorAll(".li, .set-row")].find((r) => r.querySelector(".t1")?.textContent?.trim() === "studio-hub");
          const retryBtn = studioRow?.querySelector("button.btn");
          retryBtn?.click();
          await wait(50);

          // 3. Click credentials (key) button on Vault Hub -> opens Access token dialog, then Cancel
          const keyBtn = document.querySelector('button[aria-label="Set token for hub Vault Hub"]');
          keyBtn?.click();
          await wait(60);
          const tokDlg = document.querySelector(".modal.confirm, .dialog");
          const tokOpen = !!tokDlg && /Access token/.test(tokDlg.textContent || "") && /Vault Hub/.test(tokDlg.textContent || "");
          [...(tokDlg?.querySelectorAll("button") || [])].find((b) => b.textContent?.trim() === "Cancel")?.click();
          await wait(60);
          const tokClosed = !document.querySelector(".modal.confirm, .dialog");

          // 4. Click Remove hub on archive-backup-secondary-relay-east-01 -> opens Confirm dialog, then Cancel
          const rmBtn = document.querySelector('button[aria-label="Remove hub archive-backup-secondary-relay-east-01"]');
          rmBtn?.click();
          await wait(60);
          const rmDlg = document.querySelector(".modal.confirm, .dialog");
          const rmOpen = !!rmDlg && /Remove hub archive-backup-secondary-relay-east-01\?/.test(rmDlg.textContent || "");
          [...(rmDlg?.querySelectorAll("button") || [])].find((b) => b.textContent?.trim() === "Cancel")?.click();
          await wait(60);
          const rmClosed = !document.querySelector(".modal.confirm, .dialog");

          return {
            beforeChecked,
            afterDisableChecked,
            showsDisabled: /Disabled on this device/.test(rowDisabledText),
            afterReenableChecked,
            tokOpen,
            tokClosed,
            rmOpen,
            rmClosed,
            calls: window.mobileHubsHarness.getCalls(),
          };
        })()`);

        check(
          "toggle switch disables and re-enables hub via api.setHubEnabled",
          actRes.beforeChecked === "true" &&
            actRes.afterDisableChecked === "false" &&
            actRes.showsDisabled &&
            actRes.afterReenableChecked === "true" &&
            actRes.calls.setHubEnabled.length === 2 &&
            actRes.calls.setHubEnabled[0].enabled === false &&
            actRes.calls.setHubEnabled[1].enabled === true,
          actRes,
        );
        check("Retry button invokes api.retryNow()", actRes.calls.retryNow === 1, actRes.calls);
        check("credentials key button opens and closes Access token dialog", actRes.tokOpen && actRes.tokClosed, actRes);
        check("remove button opens and cancels Remove hub confirmation without removing", actRes.rmOpen && actRes.rmClosed && actRes.calls.removeHub.length === 0, actRes);
      }
    } catch (e) {
      error = e instanceof Error ? e.stack || e.message : String(e);
    } finally {
      win.destroy();
    }

    const failed = checks.filter((c) => !c.ok);
    const failedRed = failed.filter((c) => c.redExpected);
    const failedNonRed = failed.filter((c) => !c.redExpected);
    const isolated = mainSession === 0 && rendererSession === 0;
    const verdict = expectRed
      ? !error && isolated && failedNonRed.length === 0 && (view.mode !== "stacked" || failedRed.length > 0)
      : !error && isolated && failed.length === 0;

    results.push({
      id: view.id,
      platform: view.platform,
      theme: view.theme,
      width: view.width,
      height: view.height,
      mode: view.mode,
      verdict,
      isolated,
      session: { main: mainSession, renderer: rendererSession, mainPid, rendererPid },
      audioMuted: true,
      clipboardDenied: true,
      checksTotal: checks.length,
      checksPassed: checks.length - failed.length,
      checksFailed: failed.length,
      failed,
      shots,
      summaryHubs: measured
        ? measured.hubs.map((h) => ({
            name: h.name,
            cardW: h.cardRect.width,
            t2W: h.t2Rect.width,
            t2Ratio: +(h.t2Rect.width / h.cardRect.width).toFixed(3),
            detailsBottom: Math.max(h.t1Rect.bottom, h.t2Rect.bottom),
            actionsTop: h.actionsRect.top,
            actionsLeft: h.actionsRect.left,
            dot: h.dotRect ? `${h.dotRect.width}x${h.dotRect.height}` : null,
            keySize: h.keyRect ? `${h.keyRect.width}x${h.keyRect.height}` : null,
            actionBtn: h.actionBtnRect ? `${h.actionBtnLabel} ${h.actionBtnRect.width}x${h.actionBtnRect.height}` : null,
            t1FontSize: h.t1FontSize,
          }))
        : [],
      error,
    });
  }

  const passed =
    results.length === VIEWS.length &&
    results.every((r) => r.verdict) &&
    clipboardCalls === 0 &&
    consoleErrors.length === 0;

  const receipt = {
    passed,
    phase: expectRed ? "red" : "green",
    mainPid,
    mainSession,
    audioMuted: true,
    clipboardDenied: true,
    clipboardCalls,
    consoleErrors,
    results,
    scope:
      "Mounted Settings > Hubs in isolated Session 0 offscreen Electron across narrow portrait (390 dark/light, 320 large font, 320 Android LAN denied), wider mobile (720), and desktop (1000) with synthetic hubs; no live hub or physical phone WebView.",
  };

  fs.writeFileSync(path.join(out, "result.json"), JSON.stringify(receipt, null, 2));
  console.log(
    JSON.stringify(
      {
        passed,
        phase: receipt.phase,
        clipboardCalls,
        consoleErrors,
        views: results.map((r) => ({
          id: r.id,
          verdict: r.verdict,
          session: r.session,
          checks: `${r.checksPassed}/${r.checksTotal}`,
          shots: r.shots,
          summaryHubs: r.summaryHubs,
          failedSample: r.failed.slice(0, 5).map((f) => f.name),
        })),
      },
      null,
      2,
    ),
  );
  app.exit(passed ? 0 : 1);
});
