// Session 0 offscreen Electron visual proof for Hubchat's first-screen invite-file setup flow
// (desktop 1000x760 & phone 390x844 in dark/light, plus invite preview & Add your hub).
// Run ONLY from Windows Session 0 inside a kernel Job with HUBCHAT_JOB_CONTAINED=1,
// a new output folder under S:/orgtree/build or C:/orgtree-build (HUBCHAT_RENDERER_OUT),
// and dependencies from HUBCHAT_DEPENDENCY_ROOT + HUBCHAT_DOM_DEPENDENCY_ROOT.
import fs from "node:fs";
import path from "node:path";
import { createRequire } from "node:module";
import { spawnSync } from "node:child_process";

const repo = path.resolve(process.argv[2] || process.cwd());
const out = path.resolve(process.env.HUBCHAT_RENDERER_OUT || "");
if (process.env.HUBCHAT_JOB_CONTAINED !== "1" || !/^(?:C:[\\/]orgtree-build|S:[\\/]orgtree[\\/]build)[\\/]/i.test(out)) {
  throw Error("Assigned build output (C:/orgtree-build or S:/orgtree/build) and kernel Job required");
}
if (fs.existsSync(out)) throw Error("The output folder must be new: " + out);

const deps = createRequire(path.join(process.env.HUBCHAT_DEPENDENCY_ROOT, "package.json"));
const dom = createRequire(path.join(process.env.HUBCHAT_DOM_DEPENDENCY_ROOT, "package.json"));
fs.mkdirSync(out, { recursive: true });
fs.writeFileSync(out + "/result.json", JSON.stringify({ passed: false, status: "not executed" }));

try {
  await dom("esbuild").build({
    entryPoints: [repo + "/tools/setup-invite-visual-entry.tsx"],
    outfile: out + "/entry.js",
    bundle: true,
    platform: "browser",
    format: "iife",
    jsx: "automatic",
    define: { "process.env.NODE_ENV": '"production"' },
    loader: { ".md": "text", ".svg": "text", ".png": "dataurl", ".jpg": "dataurl", ".css": "empty" },
    plugins: [
      {
        name: "raw-query",
        setup(b) {
          b.onResolve({ filter: /\?raw$/ }, (args) => ({
            path: path.resolve(args.resolveDir, args.path.replace(/\?raw$/, "")),
            namespace: "raw-file",
          }));
          b.onLoad({ filter: /.*/, namespace: "raw-file" }, (args) => ({
            contents: fs.readFileSync(args.path, "utf8"),
            loader: "text",
          }));
        },
      },
      {
        name: "existing-dependencies",
        setup(b) {
          b.onResolve({ filter: /^[^./][^:]*/ }, (a) => {
            const n = a.path === "qrcode"
              ? "qrcode/lib/browser.js"
              : a.path === "katex/contrib/copy-tex"
                ? "katex/dist/contrib/copy-tex.mjs"
                : a.path;
            try { return { path: deps.resolve(n) }; } catch { return { path: dom.resolve(n) }; }
          });
        },
      },
    ],
  });
} finally {
  dom("esbuild").stop();
}

for (const platform of ["desktop", "android"]) {
  const names = [
    "src/styles/tokens.css",
    "src/styles/base.css",
    "src/styles/app.css",
    "src/styles/setup.css",
    ...(platform === "desktop"
      ? ["src/styles/desktop.css", "src/styles/app-desktop.css"]
      : ["src/styles/mobile.css", "src/styles/app-mobile.css"]),
  ];
  fs.writeFileSync(
    out + "/" + platform + ".css",
    names.map((n) => fs.readFileSync(repo + "/" + n, "utf8")).join("\n"),
  );
  fs.writeFileSync(
    out + "/" + platform + ".html",
    `<!doctype html><html class="theme-dark" data-platform="${platform}"><head><meta charset="utf-8"><link rel="stylesheet" href="${platform}.css"></head><body style="margin:0;overflow:hidden"><div id="root" style="height:100vh"></div><script>window.addEventListener('error',e=>window.setupInviteVisualError=e.message);</script><script src="entry.js"></script></body></html>`,
  );
}

const env = { ...process.env };
delete env.ELECTRON_RUN_AS_NODE;
delete env.NODE_OPTIONS;
const p = spawnSync(dom("electron"), [repo + "/tools/setup-invite-visual-electron.cjs"], {
  env,
  encoding: "utf8",
  windowsHide: true,
  timeout: 180000,
  maxBuffer: 4e6,
});
fs.writeFileSync(out + "/electron.log", (p.stdout || "") + (p.stderr || "") + (p.error ? String(p.error) : ""));
fs.rmSync(path.join(out, "user-data"), { recursive: true, force: true });
console.log(JSON.stringify({ status: p.status, signal: p.signal, error: p.error?.message || null }));
console.log(((p.stdout || "") + (p.stderr || "")).slice(-4000));
const verdict = JSON.parse(fs.readFileSync(out + "/result.json", "utf8"));
process.exitCode = p.status === 0 && verdict.passed ? 0 : p.status || 2;
