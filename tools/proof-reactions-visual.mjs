// Session 0 offscreen Electron visual proof for Hubchat 1.7.0 reactions (desktop 1000x700 + phone 390x780, dark & light).
// Run ONLY from Windows Session 0 inside a kernel Job with HUBCHAT_JOB_CONTAINED=1, a new output folder under
// S:/orgtree/build or C:/orgtree-build (HUBCHAT_RENDERER_OUT), and dependencies from HUBCHAT_DEPENDENCY_ROOT + HUBCHAT_DOM_DEPENDENCY_ROOT.
// Muted (--mute-audio + setAudioMuted(true)), http(s) blocked, clipboard denied.
//   node tools/proof-reactions-visual.mjs [repo]
import fs from "node:fs";
import path from "node:path";
import { createRequire } from "node:module";
import { spawnSync } from "node:child_process";

const repo = path.resolve(process.argv[2] || process.cwd());
const out = path.resolve(process.env.HUBCHAT_RENDERER_OUT || "");
if (process.env.HUBCHAT_JOB_CONTAINED !== "1" || !/^(?:C:[\\/]orgtree-build|S:[\\/]orgtree[\\/]build)[\\/]/i.test(out)) {
  throw Error("Assigned build output and kernel Job required");
}
if (fs.existsSync(out)) throw Error("The output folder must be new: " + out);

const deps = createRequire(path.join(process.env.HUBCHAT_DEPENDENCY_ROOT, "package.json"));
const dom = createRequire(path.join(process.env.HUBCHAT_DOM_DEPENDENCY_ROOT, "package.json"));
fs.mkdirSync(out, { recursive: true });
fs.writeFileSync(out + "/result.json", JSON.stringify({ passed: false, status: "not executed" }));

try {
  await dom("esbuild").build({
    entryPoints: [repo + "/tools/reactions-visual-entry.tsx"],
    outfile: out + "/entry.js",
    bundle: true,
    platform: "browser",
    format: "iife",
    jsx: "automatic",
    define: { "process.env.NODE_ENV": '"production"' },
    loader: { ".md": "text", ".svg": "text", ".png": "dataurl", ".woff2": "file", ".woff": "file", ".ttf": "file" },
    plugins: [
      {
        name: "existing-dependencies",
        setup(b) {
          b.onResolve({ filter: /^[^./][^:]*/ }, (a) => {
            if (a.kind === "url-token") return undefined;
            const n = a.path === "qrcode" ? "qrcode/lib/browser.js" : a.path;
            try { return { path: deps.resolve(n) }; } catch { return { path: dom.resolve(n) }; }
          });
        },
      },
    ],
  });
} finally {
  dom("esbuild").stop();
}

for (const mode of ["desktop", "android", "web-mobile"]) {
  const isDesktop = mode === "desktop";
  const names = [
    "src/styles/tokens.css",
    "src/styles/base.css",
    "src/styles/app.css",
    ...(isDesktop
      ? ["src/styles/desktop.css", "src/styles/app-desktop.css"]
      : ["src/styles/mobile.css", "src/styles/app-mobile.css"]),
    ...(mode === "web-mobile" ? ["src/web/web.css"] : []),
  ];
  fs.writeFileSync(
    out + "/" + mode + ".css",
    names.map((n) => fs.readFileSync(repo + "/" + n, "utf8")).join("\n"),
  );
  const own = fs.existsSync(out + "/entry.css") ? '<link rel="stylesheet" href="entry.css">' : "";
  const dataPlat = isDesktop ? "desktop" : "android";
  fs.writeFileSync(
    out + "/" + mode + ".html",
    `<!doctype html><html class="theme-dark" data-platform="${dataPlat}"><head><meta charset="utf-8"><link rel="stylesheet" href="${mode}.css">${own}</head><body style="margin:0;overflow:hidden"><div id="root" style="height:100vh"></div><script>window.addEventListener('error',e=>window.reactionsVisualError=e.message);</script><script src="entry.js"></script></body></html>`,
  );
}

const env = { ...process.env };
delete env.ELECTRON_RUN_AS_NODE;
delete env.NODE_OPTIONS;
const p = spawnSync(dom("electron"), [repo + "/tools/reactions-visual-electron.cjs"], {
  env,
  encoding: "utf8",
  windowsHide: true,
  timeout: 240000,
  maxBuffer: 4e6,
});
fs.writeFileSync(out + "/electron.log", (p.stdout || "") + (p.stderr || "") + (p.error ? String(p.error) : ""));
fs.rmSync(path.join(out, "user-data"), { recursive: true, force: true });
console.log(JSON.stringify({ status: p.status, signal: p.signal, error: p.error?.message || null }));
console.log((p.stdout + p.stderr).slice(-6000));
const verdict = JSON.parse(fs.readFileSync(out + "/result.json", "utf8"));
process.exitCode = p.status === 0 && verdict.passed ? 0 : p.status || 2;
