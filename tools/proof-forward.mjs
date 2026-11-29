// Mounted desktop and Android check of forwarding (tools/forward-entry.tsx, driven by tools/forward-electron.cjs): the
// real App on synthetic state; no hub, real data, media or network. Run inside a kernel Job with HUBCHAT_JOB_CONTAINED=1
// and a NEW output folder under C:/orgtree-build or S:/orgtree/build (HUBCHAT_RENDERER_OUT). HUBCHAT_DEPENDENCY_ROOT is
// a checkout with the app's node modules, HUBCHAT_DOM_DEPENDENCY_ROOT one with esbuild and electron; both are read in
// place. HUBCHAT_PROOF_PHASE=red expects exactly the failures of the source before the feature. The page's clipboard
// is a stub; the real clipboard is never read or written. The window is offscreen, muted, and runs in Session 0.
//   node tools/proof-forward.mjs [repo]   (default: the current folder)
import fs from 'node:fs';
import path from 'node:path';
import { createRequire } from 'node:module';
import { spawnSync } from 'node:child_process';

const repo = path.resolve(process.argv[2] || process.cwd()), out = path.resolve(process.env.HUBCHAT_RENDERER_OUT || '');
if (process.env.HUBCHAT_JOB_CONTAINED !== '1' || !/^(C:[\\/]orgtree-build|S:[\\/]orgtree[\\/]build)[\\/]/i.test(out)) throw Error('Assigned output folder and kernel Job required');
if (fs.existsSync(out)) throw Error('The output folder must be new: ' + out);
const deps = createRequire(path.join(process.env.HUBCHAT_DEPENDENCY_ROOT, 'package.json')), dom = createRequire(path.join(process.env.HUBCHAT_DOM_DEPENDENCY_ROOT, 'package.json'));
fs.mkdirSync(out, { recursive: true });
fs.writeFileSync(out + '/result.json', JSON.stringify({ passed: false, status: 'not executed' }));
try {
  await dom('esbuild').build({ entryPoints: [repo + '/tools/forward-entry.tsx'], outfile: out + '/entry.js', bundle: true, platform: 'browser', format: 'iife', jsx: 'automatic',
    loader: { '.md': 'text', '.svg': 'text', '.png': 'dataurl', '.woff2': 'file', '.woff': 'file', '.ttf': 'file' }, define: { 'process.env.NODE_ENV': '"test"' },
    // a package comes from the app's own modules, else from the DOM dependency checkout (tools/proof-math.mjs); a
    // stylesheet's url() is a file beside it, not a package
    plugins: [{ name: 'existing-dependencies', setup(b) {
      // count the message rows whose memo misses, by the prop that changed (window.__memoMiss), as
      // tools/proof-long-chat.mjs does: a layout that re-renders must not re-render every row
      b.onLoad({ filter: /MessageView\.tsx$/ }, (a) => {
        const src = fs.readFileSync(a.path, 'utf8');
        const hook = 'const __diff = (f: any) => memo(f, (x: any, y: any) => { let same = true; for (const k of new Set([...Object.keys(x), ...Object.keys(y)])) if (x[k] !== y[k]) { same = false; const w = window as any; (w.__memoMiss ??= {})[k] = ((w.__memoMiss[k] ?? 0) + 1); if (typeof x[k] !== "function" && (w.__memoLog ??= []).length < 40) w.__memoLog.push(k + " " + (y.m && y.m.id) + " " + String(x[k]) + " -> " + String(y[k])); } return same; });\n';
        const hooked = src.replace('export const MessageView = memo(function MessageView(', hook + 'export const MessageView = __diff(function MessageView(');
        if (hooked === src) throw Error('MessageView memo not found');
        return { contents: hooked, loader: 'tsx' };
      });
      b.onResolve({ filter: /^[^./][^:]*/ }, (a) => {
      if (a.kind === 'url-token') return undefined;
      const n = a.path === 'qrcode' ? 'qrcode/lib/browser.js' : a.path;
      try { return { path: deps.resolve(n) }; } catch { return { path: dom.resolve(n) }; }
    }); } }] });
} finally { dom('esbuild').stop(); }
for (const platform of ['desktop', 'android']) {
  const names = ['tokens.css', 'base.css', 'app.css', ...(platform === 'desktop' ? ['desktop.css', 'app-desktop.css'] : ['mobile.css', 'app-mobile.css'])];
  fs.writeFileSync(out + '/' + platform + '.css', names.map((n) => fs.readFileSync(repo + '/src/styles/' + n, 'utf8')).join('\n'));
  const own = fs.existsSync(out + '/entry.css') ? '<link rel="stylesheet" href="entry.css">' : '';
  fs.writeFileSync(out + '/' + platform + '.html', `<!doctype html><html class="theme-dark" data-platform="${platform}"><head><meta charset="utf-8"><link rel="stylesheet" href="${platform}.css">${own}</head><body><div id="root" style="height:100vh"></div><script>window.addEventListener('error',e=>window.forwardFixtureError=e.message);</script><script src="entry.js"></script></body></html>`);
}
const env = { ...process.env }; delete env.ELECTRON_RUN_AS_NODE; delete env.NODE_OPTIONS;
const p = spawnSync(dom('electron'), [repo + '/tools/forward-electron.cjs'], { env, encoding: 'utf8', windowsHide: true, timeout: 240000, maxBuffer: 4e6 });
fs.writeFileSync(out + '/electron.log', (p.stdout || '') + (p.stderr || '') + (p.error ? String(p.error) : ''));
fs.rmSync(path.join(out, 'user-data'), { recursive: true, force: true });
console.log(JSON.stringify({ status: p.status, signal: p.signal, error: p.error?.message || null }));
console.log((p.stdout + p.stderr).slice(-7000));
const verdict = JSON.parse(fs.readFileSync(out + '/result.json', 'utf8'));
process.exitCode = p.status === 0 && verdict.passed ? 0 : p.status || 2;
