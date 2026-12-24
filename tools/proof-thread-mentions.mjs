// Pictures and a mounted check of the message box's thread list (`@thread:`, `#`): the real App on the browser mock
// (tools/thread-mentions-entry.tsx), driven by tools/thread-mentions-electron.cjs in the desktop and the Android layout,
// dark and light. No hub, real data, media or network. Run in Session 0 with a new output folder under
// S:/orgtree/build (HUBCHAT_RENDERER_OUT). A package missing from HUBCHAT_DEPENDENCY_ROOT resolves from
// HUBCHAT_DOM_DEPENDENCY_ROOT (esbuild and electron come from there).
//   node tools/proof-thread-mentions.mjs [repo]   (default: the current folder)
import fs from 'node:fs'; import path from 'node:path'; import { createRequire } from 'node:module'; import { spawnSync } from 'node:child_process';
const repo = path.resolve(process.argv[2] || process.cwd()), out = path.resolve(process.env.HUBCHAT_RENDERER_OUT || '');
if (!/^(?:C:[\\/]orgtree-build|S:[\\/]orgtree[\\/]build)[\\/]/i.test(out)) throw Error('An output folder under S:/orgtree/build is required');
if (fs.existsSync(out)) throw Error('The output folder must be new: ' + out);
const deps = createRequire(path.join(process.env.HUBCHAT_DEPENDENCY_ROOT, 'package.json')), dom = createRequire(path.join(process.env.HUBCHAT_DOM_DEPENDENCY_ROOT, 'package.json'));
fs.mkdirSync(out, { recursive: true });
fs.writeFileSync(out + '/result.json', JSON.stringify({ passed: false, status: 'not executed' }));
try {
  await dom('esbuild').build({ entryPoints: [repo + '/tools/thread-mentions-entry.tsx'], outfile: out + '/entry.js', bundle: true, platform: 'browser', format: 'iife', jsx: 'automatic',
    loader: { '.md': 'text', '.svg': 'text', '.png': 'dataurl', '.woff2': 'file', '.woff': 'file', '.ttf': 'file' },
    plugins: [{ name: 'existing-dependencies', setup(b) { b.onResolve({ filter: /^[^./][^:]*/ }, a => { if (a.kind === 'url-token') return undefined; const n = a.path === 'qrcode' ? 'qrcode/lib/browser.js' : a.path; try { return { path: deps.resolve(n) }; } catch { return { path: dom.resolve(n) }; } }); } }] });
} finally { dom('esbuild').stop(); }
for (const platform of ['desktop', 'android']) {
  const names = ['tokens.css', 'base.css', 'app.css', ...(platform === 'desktop' ? ['desktop.css', 'app-desktop.css'] : ['mobile.css', 'app-mobile.css'])];
  fs.writeFileSync(out + '/' + platform + '.css', names.map(n => fs.readFileSync(repo + '/src/styles/' + n, 'utf8')).join('\n'));
  const own = fs.existsSync(out + '/entry.css') ? '<link rel="stylesheet" href="entry.css">' : '';
  fs.writeFileSync(out + '/' + platform + '.html', `<!doctype html><html class="theme-dark" data-platform="${platform}"><head><meta charset="utf-8"><link rel="stylesheet" href="${platform}.css">${own}</head><body><div id="root" style="height:100vh"></div><script>window.addEventListener('error',e=>window.threadFixtureError=e.message);</script><script src="entry.js"></script></body></html>`);
}
const env = { ...process.env }; delete env.ELECTRON_RUN_AS_NODE; delete env.NODE_OPTIONS;
const p = spawnSync(dom('electron'), [repo + '/tools/thread-mentions-electron.cjs'], { env, encoding: 'utf8', windowsHide: true, timeout: 240000, maxBuffer: 4e6 });
fs.writeFileSync(out + '/electron.log', (p.stdout || '') + (p.stderr || '') + (p.error ? String(p.error) : ''));
fs.rmSync(path.join(out, 'user-data'), { recursive: true, force: true });
console.log(JSON.stringify({ status: p.status, signal: p.signal, error: p.error?.message || null })); console.log((p.stdout + p.stderr).slice(-3000));
const verdict = JSON.parse(fs.readFileSync(out + '/result.json', 'utf8')); process.exitCode = p.status === 0 && verdict.passed ? 0 : p.status || 2;
