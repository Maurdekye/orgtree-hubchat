// Session 0 isolated offscreen Electron proof for Hubchat mobile Hubs responsive card layout
// (@ticket:orgtree/hubchat-mobile-hubs-screen-give-hub-details-room).
// Bundles tools/mobile-hubs-layout-entry.tsx against [repo] (default cwd) with the repo's real styles
// and runs tools/mobile-hubs-layout-electron.cjs in Session 0.
//
// Usage:
//   HUBCHAT_JOB_CONTAINED=1 HUBCHAT_RENDERER_OUT=<new folder under S:/orgtree/build> \
//   HUBCHAT_DEPENDENCY_ROOT=<hubchat checkout with node_modules> \
//   HUBCHAT_DOM_DEPENDENCY_ROOT=<orgtree checkout with node_modules> \
//   [HUBCHAT_PROOF_PHASE=red] [HUBCHAT_CAPTURE_SUFFIX=before|after] \
//   node tools/proof-mobile-hubs-layout.mjs [repo]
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
fs.writeFileSync(path.join(out, "result.json"), JSON.stringify({ passed: false, status: "not executed" }));

const esbuild = dom("esbuild");
try {
  await esbuild.build({
    entryPoints: [path.join(repo, "tools/mobile-hubs-layout-entry.tsx")],
    outfile: path.join(out, "entry.js"),
    bundle: true,
    platform: "browser",
    format: "iife",
    jsx: "automatic",
    define: { "process.env.NODE_ENV": '"production"' },
    loader: { ".md": "text", ".svg": "text", ".png": "dataurl", ".jpg": "dataurl", ".woff2": "file", ".woff": "file", ".ttf": "file", ".css": "empty" },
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
            if (a.kind === "url-token") return undefined;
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
  esbuild.stop();
}

for (const platform of ["desktop", "android"]) {
  const names = [
    "src/styles/tokens.css",
    "src/styles/base.css",
    "src/styles/app.css",
    ...(platform === "desktop"
      ? ["src/styles/desktop.css", "src/styles/app-desktop.css"]
      : ["src/styles/mobile.css", "src/styles/app-mobile.css"]),
  ];
  fs.writeFileSync(
    path.join(out, platform + ".css"),
    names.map((n) => fs.readFileSync(path.join(repo, n), "utf8")).join("\n"),
  );
  fs.writeFileSync(
    path.join(out, platform + ".html"),
    `<!doctype html><html class="theme-dark" data-platform="${platform}"><head><meta charset="utf-8"><link rel="stylesheet" href="${platform}.css"></head><body style="margin:0;overflow:hidden"><div id="root" style="height:100vh"></div><script>window.addEventListener('error',e=>window.mobileHubsError=e.message);</script><script src="entry.js"></script></body></html>`,
  );
}

const env = { ...process.env };
delete env.ELECTRON_RUN_AS_NODE;
delete env.NODE_OPTIONS;
const p = spawnSync(dom("electron"), [path.join(repo, "tools/mobile-hubs-layout-electron.cjs")], {
  env,
  encoding: "utf8",
  windowsHide: true,
  timeout: 180000,
  maxBuffer: 4e6,
});
fs.writeFileSync(path.join(out, "electron.log"), (p.stdout || "") + (p.stderr || "") + (p.error ? String(p.error) : ""));
fs.rmSync(path.join(out, "user-data"), { recursive: true, force: true });
console.log(JSON.stringify({ status: p.status, signal: p.signal, error: p.error?.message || null }));
console.log(((p.stdout || "") + (p.stderr || "")).slice(-6000));
const verdict = JSON.parse(fs.readFileSync(path.join(out, "result.json"), "utf8"));
process.exitCode = p.status === 0 && verdict.passed ? 0 : p.status || 2;
