// Offscreen Electron Session 0 visual proof for tools/proof-reactions-visual.mjs.
// Captures real rendered Chromium PNGs at desktop (1000x700) and phone (390x780) widths, dark & light themes.
// Strictly isolated: must run in Windows Session 0 (verifies SessionId === 0 for main & renderer PIDs),
// audio muted (--mute-audio + setAudioMuted(true)), http(s) blocked, every permission (clipboard included) denied.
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
        ["-NoProfile", "-NonInteractive", "-Command", `(Get-Process -Id ${pid}).SessionId`],
        { encoding: "utf8", windowsHide: true },
      ).trim(),
    );
  } catch {
    return null;
  }
};
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

app.whenReady().then(async () => {
  const s = session.defaultSession;
  s.setPermissionRequestHandler((_w, _p, cb) => cb(false));
  s.setPermissionCheckHandler(() => false);
  s.webRequest.onBeforeRequest({ urls: ["http://*/*", "https://*/*"] }, (_, cb) => cb({ cancel: true }));

  const mainPid = process.pid;
  const mainSession = sessionOf(mainPid);
  const results = [];

  for (const mode of ["desktop", "android", "web-mobile"]) {
    const platform = mode === "desktop" ? "desktop" : "android";
    for (const theme of ["dark", "light"]) {
      const checks = [];
      const check = (name, ok, detail) => checks.push({ name, ok: !!ok, ...(ok ? {} : { detail }) });
      const width = platform === "desktop" ? 1000 : 390;
      const height = platform === "desktop" ? 700 : 780;
      const win = new BrowserWindow({
        show: true,
        width,
        height,
        webPreferences: { backgroundThrottling: false, offscreen: true },
      });
      win.webContents.setAudioMuted(true);
      const js = (code) => win.webContents.executeJavaScript(code);
      const waitPaint = async () => {
        await js("new Promise(r => requestAnimationFrame(() => requestAnimationFrame(r)))");
        await sleep(250);
      };
      const shot = async (tag) => {
        win.webContents.invalidate();
        await waitPaint();
        const file = `after-${mode}-${tag}-${theme}.png`;
        fs.writeFileSync(path.join(out, file), (await win.webContents.capturePage()).toPNG());
        return file;
      };
      const measureBoxColor = async (rect) => {
        if (!rect || rect.width <= 0 || rect.height <= 0) return null;
        win.webContents.invalidate();
        await waitPaint();
        const img = await win.webContents.capturePage();
        const size = img.getSize();
        const bmp = img.toBitmap();
        const vw = await js("window.innerWidth");
        const scale = vw > 0 ? size.width / vw : 1;
        const x0 = Math.max(0, Math.floor(rect.left * scale));
        const y0 = Math.max(0, Math.floor(rect.top * scale));
        const x1 = Math.min(size.width, Math.ceil((rect.left + rect.width) * scale));
        const y1 = Math.min(size.height, Math.ceil((rect.top + rect.height) * scale));
        let total = 0, colorful = 0, red = 0, aqua = 0, yellow = 0;
        let aqua2x2 = 0, red2x2 = 0, yellow2x2 = 0;
        const pxAt = (x, y) => {
          const off = (y * size.width + x) * 4;
          return [bmp[off + 2], bmp[off + 1], bmp[off]];
        };
        const isRed = (r, g, b) => r >= 145 && r - g >= 55 && r - b >= 55;
        const isAqua = (r, g, b) => b >= 120 && g >= 110 && b - r >= 45;
        const isYellow = (r, g, b) => r >= 175 && g >= 140 && b <= 105;
        for (let y = y0; y < y1; y++) {
          for (let x = x0; x < x1; x++) {
            const [r, g, b] = pxAt(x, y);
            total++;
            const ch = Math.max(r, g, b) - Math.min(r, g, b);
            if (ch >= 45) colorful++;
            if (isRed(r, g, b)) red++;
            if (isAqua(r, g, b)) aqua++;
            if (isYellow(r, g, b)) yellow++;
            if (x + 1 < x1 && y + 1 < y1) {
              const p1 = pxAt(x + 1, y), p2 = pxAt(x, y + 1), p3 = pxAt(x + 1, y + 1);
              if (isAqua(r, g, b) && isAqua(...p1) && isAqua(...p2) && isAqua(...p3)) aqua2x2++;
              if (isRed(r, g, b) && isRed(...p1) && isRed(...p2) && isRed(...p3)) red2x2++;
              if (isYellow(r, g, b) && isYellow(...p1) && isYellow(...p2) && isYellow(...p3)) yellow2x2++;
            }
          }
        }
        return { total, colorful, red, aqua, yellow, aqua2x2, red2x2, yellow2x2 };
      };

      const shots = [];
      let error = null;
      let rendererPid = null;
      let rendererSession = null;
      try {
        await win.loadFile(path.join(out, mode + ".html"), { query: { mode, platform, theme } });
        await js(`(async () => {
          localStorage.setItem('hubchat.emoji.recent', JSON.stringify(['🚀', '👍', '❤️', '😂', '👀', '✅']));
          localStorage.setItem('hubchat.emoji.tone', '0');
          const d = performance.now() + 25000;
          while (!window.reactionsVisualReady) {
            if (window.reactionsVisualError) throw Error(window.reactionsVisualError);
            if (performance.now() > d) throw Error("Fixture timeout");
            await new Promise(r => setTimeout(r, 25));
          }
        })()`);
        rendererPid = win.webContents.getOSProcessId();
        rendererSession = sessionOf(rendererPid);
        await waitPaint();

        const baseMetrics = await js(`(() => {
          const badges = [...document.querySelectorAll('.react-badge')];
          const mine = badges.find(b => b.classList.contains('mine'));
          const peer = badges.find(b => !b.classList.contains('mine'));
          const mineCs = mine ? getComputedStyle(mine) : null;
          const peerCs = peer ? getComputedStyle(peer) : null;
          return {
            scrollW: document.documentElement.scrollWidth,
            innerW: window.innerWidth,
            badgeCount: badges.length,
            mineBorder: mineCs?.borderColor || null,
            peerBorder: peerCs?.borderColor || null,
            mineBg: mineCs?.backgroundColor || null,
            peerBg: peerCs?.backgroundColor || null,
            error: window.reactionsVisualError || null,
          };
        })()`);
        check("no horizontal overflow in chat", baseMetrics.scrollW <= baseMetrics.innerW + 1, baseMetrics);
        check("aggregated reaction pills rendered (peer + mine)", baseMetrics.badgeCount >= 4, baseMetrics);
        check("own reaction pill styled distinctly from peer pill", baseMetrics.mineBorder !== baseMetrics.peerBorder || baseMetrics.mineBg !== baseMetrics.peerBg, baseMetrics);

        // Verify offline flag font is declared and lazily unloaded before any flag character appears
        const lazyBeforeFlags = await js(`(() => {
          const ff = [...document.fonts].find(f => f.family.replace(/['"]/g, '') === 'Twemoji Country Flags');
          return { declared: Boolean(ff), status: ff ? ff.status : null, unicodeRange: ff ? ff.unicodeRange : null };
        })()`);
        check("Twemoji Country Flags font is declared and lazily unloaded before any flag renders", lazyBeforeFlags.declared && lazyBeforeFlags.status === "unloaded", lazyBeforeFlags);

        if (platform === "desktop") {
          // Open desktop reaction picker portal on first message
          const pickerMetrics = await js(`(async () => {
            const btn = document.querySelector('.msg[data-id="m-peer-1"] .msg-actions button[aria-label="React"]');
            if (!btn) return { found: false };
            btn.click();
            await new Promise(r => setTimeout(r, 120));
            const p = document.querySelector('.react-picker');
            if (!p) return { found: true, opened: false };
            const r = p.getBoundingClientRect();
            const cs = getComputedStyle(p);
            const actions = document.querySelector('.msg[data-id="m-peer-1"] .msg-actions');
            return {
              found: true,
              opened: true,
              inBody: p.parentElement === document.body,
              count: p.querySelectorAll('.react-pick').length,
              moreCount: p.querySelectorAll('.react-pick-more').length,
              top: r.top,
              left: r.left,
              right: r.right,
              bottom: r.bottom,
              bg: cs.backgroundColor,
              vis: cs.visibility,
              actionsVis: actions ? getComputedStyle(actions).visibility : null,
            };
          })()`);
          check("desktop picker portal opens in document.body with 7 quick emojis + '+'", pickerMetrics.opened && pickerMetrics.inBody && pickerMetrics.count === 7 && pickerMetrics.moreCount === 1, pickerMetrics);
          check("desktop picker stays below 32px titlebar and inside 1000x700 viewport", pickerMetrics.top >= 40 && pickerMetrics.left >= 8 && pickerMetrics.right <= width - 8 && pickerMetrics.bottom <= height - 8 && pickerMetrics.vis === "visible", pickerMetrics);
          check("desktop picker has non-transparent surface background and keeps msg-actions visible", pickerMetrics.bg && pickerMetrics.bg !== "rgba(0, 0, 0, 0)" && pickerMetrics.actionsVis === "visible", pickerMetrics);
          shots.push(await shot("chat-picker"));

          // Click '+' in .react-picker to open searchable full .emoji-picker
          const fullMetrics = await js(`(async () => {
            const more = document.querySelector('.react-picker .react-pick-more');
            if (!more) return { found: false };
            more.click();
            await new Promise(r => setTimeout(r, 150));
            const ep = document.querySelector('.emoji-picker');
            if (!ep) return { found: true, opened: false };
            const r = ep.getBoundingClientRect();
            const cs = getComputedStyle(ep);
            const inp = ep.querySelector('input[type="search"]');
            const recent = ep.querySelector('[data-emoji-cat="recent"]');
            const tabs = ep.querySelectorAll('[role="tab"]').length;
            const tones = ep.querySelectorAll('[role="radio"]').length;
            return {
              found: true,
              opened: true,
              inBody: ep.parentElement === document.body,
              focused: document.activeElement === inp,
              hasRecent: !!recent && recent.textContent.includes('🚀'),
              tabs,
              tones,
              top: r.top,
              left: r.left,
              right: r.right,
              bottom: r.bottom,
              width: r.width,
              height: r.height,
              bg: cs.backgroundColor,
              vis: cs.visibility,
            };
          })()`);
          check("desktop '+' opens searchable .emoji-picker with focused search, recents, tabs and 6 skin tones",
            fullMetrics.opened && fullMetrics.inBody && fullMetrics.focused && fullMetrics.hasRecent && fullMetrics.tabs === 10 && fullMetrics.tones === 6, fullMetrics);
          check("desktop .emoji-picker stays below 32px titlebar and inside 1000x700 viewport with opaque surface",
            fullMetrics.top >= 40 && fullMetrics.left >= 8 && fullMetrics.right <= width - 8 && fullMetrics.bottom <= height - 8 && fullMetrics.vis === "visible" && fullMetrics.bg !== "rgba(0, 0, 0, 0)", fullMetrics);
          shots.push(await shot("emoji-picker"));

          // Test search + skin tone in .emoji-picker
          const searchMetrics = await js(`(async () => {
            const ep = document.querySelector('.emoji-picker');
            const toneBtn = ep?.querySelector('[role="radio"][data-tone="3"]');
            toneBtn?.click();
            await new Promise(r => setTimeout(r, 80));
            const inp = ep?.querySelector('input[type="search"]');
            if (inp) {
              const setter = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set;
              setter.call(inp, 'thumbs');
              inp.dispatchEvent(new Event('input', { bubbles: true }));
            }
            await new Promise(r => setTimeout(r, 100));
            const cells = [...(ep?.querySelectorAll('.ep-cell') || [])].map(c => c.textContent);
            return { count: cells.length, first: cells[0] || null, hasToned: cells.includes('👍🏽') };
          })()`);
          check("desktop .emoji-picker search + Medium skin tone displays 👍🏽", searchMetrics.count > 0 && searchMetrics.hasToned, searchMetrics);
          shots.push(await shot("emoji-search"));

          // Clear search, switch to Flags tab, scroll Bahamas (🇧🇸) & Sark (🇨🇶) into view, hover Bahamas, and verify real color pixels
          const flagPickerGeom = await js(`(async () => {
            const ep = document.querySelector('.emoji-picker');
            const inp = ep?.querySelector('input[type="search"]');
            if (inp) {
              const setter = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set;
              setter.call(inp, '');
              inp.dispatchEvent(new Event('input', { bubbles: true }));
            }
            await new Promise(r => setTimeout(r, 80));
            ep?.querySelector('[role="tab"][aria-label="Flags"]')?.click();
            await new Promise(r => setTimeout(r, 120));
            const cells = [...(ep?.querySelectorAll('[data-emoji-cat="flags"] .ep-cell') || [])];
            const bs = cells.find(b => b.textContent === '🇧🇸');
            bs?.scrollIntoView({ block: 'center' });
            await document.fonts.ready;
            await new Promise(r => requestAnimationFrame(() => requestAnimationFrame(r)));
            if (bs) {
              bs.dispatchEvent(new MouseEvent('mouseover', { bubbles: true }));
              bs.dispatchEvent(new MouseEvent('mouseenter', { bubbles: false }));
              bs.focus();
            }
            await new Promise(r => setTimeout(r, 120));
            const cq = cells.find(b => b.textContent === '🇨🇶');
            const prev = ep?.querySelector('.ep-prev-em');
            const boxOf = (el) => {
              if (!el) return null;
              const r = el.getBoundingClientRect();
              return { left: r.left, top: r.top, width: r.width, height: r.height };
            };
            const ff = [...document.fonts].find(f => f.family.replace(/['"]/g, '') === 'Twemoji Country Flags');
            return {
              loaded: ff ? ff.status : null,
              bs: boxOf(bs),
              cq: boxOf(cq),
              prev: boxOf(prev),
              prevName: ep?.querySelector('.ep-prev-name')?.textContent || '',
            };
          })()`);
          shots.push(await shot("emoji-flags"));
          const bsColor = await measureBoxColor(flagPickerGeom.bs);
          const cqColor = await measureBoxColor(flagPickerGeom.cq);
          const prevColor = await measureBoxColor(flagPickerGeom.prev);
          check("Twemoji Country Flags loads locally when Flags tab opens", flagPickerGeom.loaded === "loaded", flagPickerGeom);
          check("desktop Flags tab renders Bahamas (🇧🇸) as color flag (not monochrome BS letters)", bsColor && bsColor.aqua2x2 >= 5 && bsColor.yellow2x2 >= 3, { bsColor, prevName: flagPickerGeom.prevName });
          check("desktop Flags tab renders Sark (🇨🇶, Unicode 16.0) as color flag", cqColor && cqColor.red2x2 >= 5, cqColor);
          check("desktop picker footer preview renders Bahamas flag in color", prevColor && prevColor.aqua2x2 >= 4 && prevColor.yellow2x2 >= 2, prevColor);

          const engRect = await js(`(async () => {
            const ep = document.querySelector('.emoji-picker');
            const eng = [...(ep?.querySelectorAll('[data-emoji-cat="flags"] .ep-cell') || [])].find(b => b.textContent === '🏴󠁧󠁢󠁥󠁮󠁧󠁿');
            eng?.scrollIntoView({ block: 'center' });
            await new Promise(r => requestAnimationFrame(() => requestAnimationFrame(r)));
            if (!eng) return null;
            const r = eng.getBoundingClientRect();
            return { left: r.left, top: r.top, width: r.width, height: r.height };
          })()`);
          const engColor = await measureBoxColor(engRect);
          check("desktop Flags tab renders England subdivision flag (🏴󠁧󠁢󠁥󠁮󠁧󠁿) with red cross", engColor && engColor.red2x2 >= 5, engColor);

          // Close picker, inject a message with flags + 🇧🇸 reaction pill + 🏴‍☠️ control, and verify message & pill rendering
          await js(`(async () => {
            window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
            await new Promise(r => setTimeout(r, 80));
            await window.reactionsVisual.addFlagMessage();
            for (let i = 0; i < 20; i++) {
              if (document.querySelector('.msg[data-id="m-flags-1"]')) break;
              await new Promise(r => setTimeout(r, 50));
            }
            const msg = document.querySelector('.msg[data-id="m-flags-1"]');
            msg?.scrollIntoView({ block: 'center' });
            await document.fonts.ready;
          })()`);
          shots.push(await shot("flag-message"));
          const msgFlagGeom = await js(`(() => {
            const msg = document.querySelector('.msg[data-id="m-flags-1"]');
            const bubble = msg?.querySelector('.bubble .mtext') || msg?.querySelector('.bubble');
            const pillEm = [...(msg?.querySelectorAll('.react-badge .react-em') || [])].find(el => el.textContent === '🇧🇸');
            const boxOf = (el) => {
              if (!el) return null;
              const r = el.getBoundingClientRect();
              return { left: r.left, top: r.top, width: r.width, height: r.height };
            };
            const rangeRectOf = (startNeedle, endNeedle) => {
              if (!bubble) return null;
              const w = document.createTreeWalker(bubble, NodeFilter.SHOW_TEXT);
              let n;
              while ((n = w.nextNode())) {
                const txt = n.nodeValue || '';
                const s = txt.indexOf(startNeedle);
                const e = txt.indexOf(endNeedle, s >= 0 ? s : 0);
                if (s >= 0 && e >= 0) {
                  const range = document.createRange();
                  range.setStart(n, s);
                  range.setEnd(n, e + endNeedle.length);
                  const r = range.getBoundingClientRect();
                  return { left: r.left, top: r.top, width: r.width, height: r.height };
                }
              }
              return null;
            };
            const widthOf = (needle) => {
              const r = rangeRectOf(needle, needle);
              return r ? r.width : 0;
            };
            const pirateW = widthOf('🏴‍☠️');
            const thumbsW = widthOf('👍');
            return {
              flagsSpan: rangeRectOf('🇧🇸', '🏴󠁧󠁢󠁥󠁮󠁧󠁿'),
              pill: boxOf(pillEm),
              pirateW,
              thumbsW,
              ratio: thumbsW > 0 ? Number((pirateW / thumbsW).toFixed(2)) : 99,
            };
          })()`);
          const msgBubbleColor = await measureBoxColor(msgFlagGeom.flagsSpan);
          const msgPillColor = await measureBoxColor(msgFlagGeom.pill);
          check("desktop message bubble renders regional & subdivision flags in color", msgBubbleColor && msgBubbleColor.aqua2x2 >= 4 && msgBubbleColor.red2x2 >= 5, msgBubbleColor);
          check("desktop reaction pill renders Bahamas flag in color", msgPillColor && msgPillColor.aqua2x2 >= 3, msgPillColor);
          check("desktop pirate flag 🏴‍☠️ stays a single glyph (not split into black flag + skull)", msgFlagGeom.ratio <= 1.45, msgFlagGeom);

          // Close picker and open right-click context menu on second message to verify quick emoji row + '+'
          const ctxMetrics = await js(`(async () => {
            window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
            await new Promise(r => setTimeout(r, 80));
            const b = document.querySelector('.msg[data-id="m-mine-1"] .bubble');
            if (!b) return { found: false };
            const br = b.getBoundingClientRect();
            b.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true, clientX: br.left + 20, clientY: br.top + 16 }));
            await new Promise(r => setTimeout(r, 120));
            const ctx = document.querySelector('.pop.ctx');
            if (!ctx) return { found: true, opened: false };
            const r = ctx.getBoundingClientRect();
            return {
              found: true,
              opened: true,
              reactBtns: ctx.querySelectorAll('.ctx-react').length,
              moreBtns: ctx.querySelectorAll('.ctx-react-more').length,
              mineBtns: ctx.querySelectorAll('.ctx-react.mine').length,
              top: r.top,
              right: r.right,
              bottom: r.bottom,
            };
          })()`);
          check("desktop context menu shows 7 quick reactions + '+' with own reaction highlighted", ctxMetrics.opened && ctxMetrics.reactBtns === 7 && ctxMetrics.moreBtns === 1 && ctxMetrics.mineBtns === 1 && ctxMetrics.top >= 32 && ctxMetrics.right <= width && ctxMetrics.bottom <= height, ctxMetrics);
          shots.push(await shot("ctx-menu"));
          await js(`window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }))`);

          // Switch to MessageInfo + Settings Notifications split view
          await js(`window.reactionsVisual.setScene('info-settings')`);
          await waitPaint();
          const infoMetrics = await js(`(() => {
            const text = document.body.textContent || "";
            const rows = [...document.querySelectorAll('.set-row')];
            const rRow = rows.find(r => r.textContent && r.textContent.includes('Reactions'));
            const sw = rRow ? rRow.querySelector('button[role="switch"]') : null;
            return {
              hasInfoReactions: text.includes('Reactions') && text.includes('Maya Lin') && text.includes('You'),
              reactSwitchChecked: sw ? sw.getAttribute('aria-checked') : null,
              reactSwitchDisabled: sw ? sw.disabled : null,
            };
          })()`);
          check("MessageInfo shows Reactions attribution with actor names", infoMetrics.hasInfoReactions, infoMetrics);
          check("Settings Reactions notification toggle defaults to OFF and enabled", infoMetrics.reactSwitchChecked === "false" && infoMetrics.reactSwitchDisabled === false, infoMetrics);
          shots.push(await shot("info-settings"));
        } else {
          // Phone (390x780): long-press bubble to open mobile .react-strip
          const stripMetrics = await js(`(async () => {
            const bubble = document.querySelector('.msg[data-id="m-peer-1"] .bubble');
            if (!bubble) return { found: false };
            const br = bubble.getBoundingClientRect();
            const cx = br.left + br.width / 2, cy = br.top + br.height / 2;
            bubble.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true, pointerType: 'touch', clientX: cx, clientY: cy }));
            await new Promise(r => setTimeout(r, 520));
            bubble.dispatchEvent(new PointerEvent('pointerup', { bubbles: true, pointerType: 'touch', clientX: cx, clientY: cy }));
            await new Promise(r => setTimeout(r, 120));
            const strip = document.querySelector('.react-strip');
            if (!strip) return { found: true, opened: false };
            const btns = [...strip.querySelectorAll('.react-strip-btn')];
            const more = strip.querySelector('.react-strip-more');
            const all = more ? [...btns, more] : btns;
            const rects = all.map(b => b.getBoundingClientRect());
            const sr = strip.getBoundingClientRect();
            return {
              found: true,
              opened: true,
              count: btns.length,
              moreCount: more ? 1 : 0,
              minW: Math.min(...rects.map(r => r.width)),
              minH: Math.min(...rects.map(r => r.height)),
              stripW: sr.width,
              scrollW: document.documentElement.scrollWidth,
              innerW: window.innerWidth,
            };
          })()`);
          check(`${mode} long-press opens mobile .react-strip with 7 emojis + '+'`, stripMetrics.opened && stripMetrics.count === 7 && stripMetrics.moreCount === 1, stripMetrics);
          check(`${mode} .react-strip buttons meet 44x44 touch target floor without page overflow`, stripMetrics.minW >= 44 && stripMetrics.minH >= 44 && stripMetrics.scrollW <= stripMetrics.innerW + 1, stripMetrics);
          shots.push(await shot("strip"));

          // Tap '+' on .react-strip to open touch-friendly .sheet.emoji-sheet
          const emojiSheetMetrics = await js(`(async () => {
            const more = document.querySelector('.react-strip .react-strip-more');
            if (!more) return { found: false };
            more.click();
            await new Promise(r => setTimeout(r, 80));
            const sheet = document.querySelector('.sheet.emoji-sheet');
            if (!sheet) return { found: true, opened: false };
            if (typeof sheet.getAnimations === 'function') {
              await Promise.race([
                Promise.allSettled(sheet.getAnimations().map(a => a.finished)),
                new Promise(r => setTimeout(r, 500)),
              ]);
            } else {
              await new Promise(r => setTimeout(r, 320));
            }
            const r = sheet.getBoundingClientRect();
            const cs = getComputedStyle(sheet);
            const inp = sheet.querySelector('input[type="search"]');
            const inpSize = inp ? parseFloat(getComputedStyle(inp).fontSize) : 0;
            const cells = [...sheet.querySelectorAll('.ep-cell')].slice(0, 12);
            const cellRects = cells.map(c => c.getBoundingClientRect());
            return {
              found: true,
              opened: true,
              width: r.width,
              bottom: r.bottom,
              height: r.height,
              bg: cs.backgroundColor,
              hasGrip: !!sheet.querySelector('.grip'),
              hasRecent: !!sheet.querySelector('[data-emoji-cat="recent"]'),
              tones: sheet.querySelectorAll('[role="radio"]').length,
              inpSize,
              minCellW: Math.min(...cellRects.map(c => c.width)),
              minCellH: Math.min(...cellRects.map(c => c.height)),
              scrollW: document.documentElement.scrollWidth,
              innerW: window.innerWidth,
            };
          })()`);
          check(`${mode} '+' opens touch-friendly .sheet.emoji-sheet with grip, recents, 6 tones, 44x44 cells and >=16px search font`,
            emojiSheetMetrics.opened && emojiSheetMetrics.hasGrip && emojiSheetMetrics.hasRecent && emojiSheetMetrics.tones === 6 && emojiSheetMetrics.minCellW >= 44 && emojiSheetMetrics.minCellH >= 44 && emojiSheetMetrics.inpSize >= 16, emojiSheetMetrics);
          check(`${mode} .sheet.emoji-sheet pins cleanly to 390px viewport bottom with opaque surface and no overflow`,
            emojiSheetMetrics.width >= width - 1 && emojiSheetMetrics.bottom <= height + 1 && emojiSheetMetrics.bg !== "rgba(0, 0, 0, 0)" && emojiSheetMetrics.scrollW <= emojiSheetMetrics.innerW + 1, emojiSheetMetrics);
          shots.push(await shot("emoji-sheet"));

          // Switch mobile emoji sheet to Flags tab and verify Bahamas flag renders in color
          const mobileFlagRect = await js(`(async () => {
            const sheet = document.querySelector('.sheet.emoji-sheet');
            sheet?.querySelector('[role="tab"][aria-label="Flags"]')?.click();
            await new Promise(r => setTimeout(r, 120));
            const bs = [...(sheet?.querySelectorAll('[data-emoji-cat="flags"] .ep-cell') || [])].find(b => b.textContent === '🇧🇸');
            bs?.scrollIntoView({ block: 'center' });
            await document.fonts.ready;
            await new Promise(r => requestAnimationFrame(() => requestAnimationFrame(r)));
            if (!bs) return null;
            const r = bs.getBoundingClientRect();
            return { left: r.left, top: r.top, width: r.width, height: r.height };
          })()`);
          shots.push(await shot("emoji-flags"));
          const mobileBsColor = await measureBoxColor(mobileFlagRect);
          check(`${mode} Flags tab renders Bahamas (🇧🇸) as color flag`, mobileBsColor && mobileBsColor.aqua2x2 >= 5 && mobileBsColor.yellow2x2 >= 3, mobileBsColor);

          // Close emoji sheet via scrim, then long-press a reaction badge to open .react-sheet attribution sheet
          const sheetMetrics = await js(`(async () => {
            const scrim = document.querySelector('.sheet-scrim');
            if (scrim) scrim.click();
            await new Promise(r => setTimeout(r, 120));
            const pill = document.querySelector('.react-badge');
            if (!pill) return { found: false };
            const pr = pill.getBoundingClientRect();
            const cx = pr.left + pr.width / 2, cy = pr.top + pr.height / 2;
            pill.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true, pointerType: 'touch', clientX: cx, clientY: cy }));
            await new Promise(r => setTimeout(r, 520));
            pill.dispatchEvent(new PointerEvent('pointerup', { bubbles: true, pointerType: 'touch', clientX: cx, clientY: cy }));
            await new Promise(r => setTimeout(r, 150));
            const sheet = document.querySelector('.react-sheet');
            if (!sheet) return { found: true, opened: false };
            const r = sheet.getBoundingClientRect();
            const cs = getComputedStyle(sheet);
            const txt = sheet.textContent || "";
            return {
              found: true,
              opened: true,
              width: r.width,
              bottom: r.bottom,
              height: r.height,
              bg: cs.backgroundColor,
              hasGrip: !!sheet.querySelector('.grip'),
              hasAttribution: txt.includes('Reactions') && txt.includes('Maya Lin') && txt.includes('You'),
            };
          })()`);
          check(`${mode} long-press on pill opens .react-sheet attribution sheet with grip`, sheetMetrics.opened && sheetMetrics.hasGrip && sheetMetrics.hasAttribution, sheetMetrics);
          check(`${mode} .react-sheet pins cleanly to 390px viewport bottom with opaque surface`, sheetMetrics.width >= width - 1 && sheetMetrics.bottom <= height + 1 && sheetMetrics.bg !== "rgba(0, 0, 0, 0)", sheetMetrics);
          shots.push(await shot("sheet"));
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
        mode,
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

  const passed = results.length === 6 && results.every((r) => r.verdict);
  const receipt = {
    passed,
    mainPid,
    mainSession,
    audioMuted: true,
    clipboardDenied: true,
    networkBlocked: true,
    results,
  };
  fs.writeFileSync(path.join(out, "result.json"), JSON.stringify(receipt, null, 2));
  console.log(JSON.stringify({ passed, mainSession, results: results.map((r) => ({ mode: r.mode, platform: r.platform, theme: r.theme, verdict: r.verdict, session: r.session, checks: r.checksCount, failed: r.failed, shots: r.shots, error: r.error })) }, null, 2));
  app.exit(passed ? 0 : 1);
});
