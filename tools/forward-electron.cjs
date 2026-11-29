// Offscreen Electron for tools/proof-forward.mjs: each layout loads the mounted fixture (tools/forward-entry.tsx), runs
// its steps and (green) captures what they show. No OS input, media or network: http(s) is blocked and every permission
// denied (clipboard included). Muted. Records the Windows session of this process and of each renderer: both must be 0.
const fs = require('node:fs'), path = require('node:path'), { execFileSync } = require('node:child_process');
const { app, BrowserWindow, session } = require('electron');
const out = process.env.HUBCHAT_RENDERER_OUT, red = process.env.HUBCHAT_PROOF_PHASE === 'red';
app.commandLine.appendSwitch('mute-audio'); app.disableHardwareAcceleration(); app.setPath('userData', path.join(out, 'user-data'));
app.on('window-all-closed', () => {});
const sessionOf = (pid) => { try { return Number(execFileSync('powershell', ['-NoProfile', '-NonInteractive', '-Command', `(Get-Process -Id ${pid}).SessionId`], { encoding: 'utf8', windowsHide: true }).trim()); } catch { return null; } };
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const script = (p) => [
  ['step', 'header'], ['shot', p + '-01-forwarded-lines'], ['theme', 'light'], ['shot', p + '-01b-light-forwarded-lines'], ['theme', 'dark'],
  ['step', 'layout'], ['step', 'menu'], ['step', 'menu-open'], ['shot', p + '-02-forward-in-the-message-menu'], ['step', 'menu-close'],
  ['step', 'select'], ['shot', p + '-03-two-selected-the-bar-offers-forward'],
  ['step', 'picker'], ['shot', p + '-04-forward-to'],
  ['step', 'pick'], ['shot', p + '-05-two-chats-picked-with-a-note'],
  ['step', 'send'],
  ['step', 'arrived'], ['shot', p + '-06-the-forwarded-messages-and-the-note'],
  ['step', 'preview'], ['shot', p + '-07-the-chat-list-says-forwarded'],
  ['step', 'info'], ['shot', p + '-08-message-info-of-a-forward'], ['step', 'info-close'],
  ['step', 'refused'], ['shot', p + '-09-a-refused-forward-keeps-the-note'], ['step', 'refused-close'],
];
// HUBCHAT_PROOF_PHASE=red expects exactly the failures measured on the source before the feature (the controls pass)
const expectedRed = {
  desktop: [
    "Forward opens Forward to",
    "Forward to closes and says what went",
    "Message info says who wrote a forward's original and that nobody checked it",
    "Send says how many messages go to how many chats",
    "a contact in lockdown is off, with the chat's own words",
    "a contact who blocked you is off, with the chat's own words",
    "a file that is nowhere any more is left out, and it says so",
    "a file that is only on a hub is downloaded first, and it says so",
    "a forward from a contact reads Forwarded from <name>, the name a link to them",
    "a forward of the sender's own message reads Forwarded",
    "a forward that fails says so and keeps Forward to open with the note",
    "a forward whose author this device does not know reads Forwarded, and names nobody",
    "a message's menu offers Forward right after Reply",
    "a picked row is a checked checkbox with a check mark",
    "beside the bubble: Reply, Forward, Copy text, Message info",
    "each message goes to each chat in order, the note after them as a message of its own",
    "nothing is picked: Send is off",
    "one message is forwarded from its own entry",
    "one message to one chat: Forward to 1 chat",
    "open chats first, then the others on your hubs",
    "the chat list says Forwarded: before a forwarded message's text",
    "the chat list shows the new chat with its last message",
    "the chat the messages are in cannot be picked, and says why",
    "the core is asked first, with the messages in the order they were written",
    "the files that could go went, the one that was gone did not",
    "the forwarded text is the original's",
    "the selection bar offers Forward beside Reply",
    "the selection is gone",
    "the user's own forwarded bubbles name who wrote the original; the note is an ordinary message",
    "two chats are picked; a press on a row that is off picks nothing",
    "what is forwarded is named",
  ],
  android: [
    "Forward opens Forward to",
    "Forward to closes and says what went",
    "Message info says who wrote a forward's original and that nobody checked it",
    "Send says how many messages go to how many chats",
    "a contact in lockdown is off, with the chat's own words",
    "a contact who blocked you is off, with the chat's own words",
    "a file that is nowhere any more is left out, and it says so",
    "a file that is only on a hub is downloaded first, and it says so",
    "a forward from a contact reads Forwarded from <name>, the name a link to them",
    "a forward of the sender's own message reads Forwarded",
    "a forward that fails says so and keeps Forward to open with the note",
    "a forward whose author this device does not know reads Forwarded, and names nobody",
    "a picked row is a checked checkbox with a check mark",
    "each message goes to each chat in order, the note after them as a message of its own",
    "nothing is picked: Send is off",
    "one message is forwarded from its own entry",
    "one message to one chat: Forward to 1 chat",
    "open chats first, then the others on your hubs",
    "the chat list says Forwarded: before a forwarded message's text",
    "the chat list shows the new chat with its last message",
    "the chat the messages are in cannot be picked, and says why",
    "the core is asked first, with the messages in the order they were written",
    "the files that could go went, the one that was gone did not",
    "the forwarded text is the original's",
    "the selection bar offers Forward beside Reply",
    "the selection is gone",
    "the user's own forwarded bubbles name who wrote the original; the note is an ordinary message",
    "two chats are picked; a press on a row that is off picks nothing",
    "what is forwarded is named",
  ],
};
const counts = { desktop: 40, android: 37 };
app.whenReady().then(async () => {
  const s = session.defaultSession;
  s.setPermissionRequestHandler((_w, _p, cb) => cb(false)); s.setPermissionCheckHandler(() => false);
  s.webRequest.onBeforeRequest({ urls: ['http://*/*', 'https://*/*'] }, (_, cb) => cb({ cancel: true }));
  const results = []; let win;
  try {
    for (const platform of ['desktop', 'android']) {
      win = new BrowserWindow({ show: true, width: platform === 'desktop' ? 1100 : 390, height: 760, webPreferences: { backgroundThrottling: false, offscreen: true } });
      win.webContents.setAudioMuted(true);
      await win.loadFile(path.join(out, platform + '.html'), { query: { platform } });
      const js = (code) => win.webContents.executeJavaScript(code);
      await js(`(async()=>{const d=performance.now()+25000;while(!window.forwardFixture){if(window.forwardFixtureError)throw Error(window.forwardFixtureError);if(performance.now()>d)throw Error('No fixture');await new Promise(r=>setTimeout(r,20));}})()`);
      const r = { platform, actions: [], shots: [] };
      for (const [act, arg] of script(platform)) {
        if (act === 'step') {
          let state; try { state = await js(`window.forwardFixture.step(${JSON.stringify(arg)})`); } catch (e) { state = { threw: String(e && e.message || e) }; }
          r.actions.push({ step: arg, state });
        } else if (act === 'theme') { await js(`document.documentElement.className='theme-${arg}'`); await sleep(200); }
        else if (!red) { win.webContents.invalidate(); await sleep(350); fs.writeFileSync(path.join(out, arg + '.png'), (await win.webContents.capturePage()).toPNG()); r.shots.push(arg); }
      }
      r.checks = await js('window.forwardFixture.checks');
      r.session = { main: sessionOf(process.pid), renderer: sessionOf(win.webContents.getOSProcessId()) };
      r.failed = r.checks.filter((c) => !c.ok).map((c) => c.name).sort();
      r.threw = r.actions.filter((a) => a.state && a.state.threw).map((a) => a.step + ': ' + a.state.threw);
      const want = expectedRed[platform];
      r.verdict = (counts[platform] === null || r.checks.length === counts[platform])
        && (red ? want !== null && JSON.stringify(r.failed) === JSON.stringify([...want].sort()) : r.failed.length === 0 && r.threw.length === 0);
      results.push(r); win.destroy(); win = null;
    }
    const passed = results.length === 2 && results.every((r) => r.verdict && r.session.renderer === 0 && r.session.main === 0);
    fs.writeFileSync(path.join(out, 'result.json'), JSON.stringify({ passed, phase: red ? 'matched red' : 'green', results }, null, 2));
    console.log(JSON.stringify({ passed, results: results.map((r) => ({ platform: r.platform, verdict: r.verdict, session: r.session, checks: r.checks.length, shots: r.shots.length, failed: r.failed, threw: r.threw })) }, null, 1));
    app.exit(passed ? 0 : 1);
  } catch (e) { if (win && !win.isDestroyed()) win.destroy(); console.error(e.stack); app.exit(2); }
});
