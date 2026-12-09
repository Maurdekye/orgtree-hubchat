// Offscreen Electron proof that the conversation follows its newest message and never sticks (docs/follow-bottom.md;
// Orgtree docket implement-unified-follow-bottom-feed-scrolling-i). It mounts the real App on synthetic chats
// (tools/follow-bottom-entry.tsx) in the desktop layout (1280x800, the Frame's window) and the Android layout
// (412x800), at device scale 1, 1.25, 1.5 and 2.625 (HUBCHAT_FOLLOW_SCALES). Session 0 only, muted, network and every
// permission refused, the clipboard replaced by a recorder. The runner and its Electron driver are adapted from
// @client-kinds-neon's parked harness (branch client-kinds-neon/stick-to-bottom-hubchat).
//   (inside a kernel Job, HUBCHAT_JOB_CONTAINED=1)
//   HUBCHAT_DEPENDENCY_ROOT=<hubchat deps> HUBCHAT_DOM_DEPENDENCY_ROOT=<esbuild + electron>
//   HUBCHAT_RENDERER_OUT=<a new folder under S:/orgtree/build or C:/orgtree-build>
//   [HUBCHAT_PROOF_PHASE=red] node tools/proof-follow-bottom.mjs [repo]
// HUBCHAT_PROOF_PHASE=red is for the source before the fix: every check named in tools/follow-bottom-electron.cjs
// as expected red must fail there (and the run then exits 0). Exit 0 passed, 1 a check failed, 2 it broke.
import fs from "node:fs";
import path from "node:path";
import { createRequire } from "node:module";
import { spawnSync, execFileSync } from "node:child_process";
import { writeFollowPages } from "./follow-bottom-pages.mjs";

const repo = path.resolve(process.argv[2] || process.cwd());
const out = path.resolve(process.env.HUBCHAT_RENDERER_OUT || "");
if (process.env.HUBCHAT_JOB_CONTAINED !== "1" || !/^(?:C:[\\/]orgtree-build|S:[\\/]orgtree[\\/]build)[\\/]/i.test(out)) throw Error("Assigned build output (S:/orgtree/build or C:/orgtree-build) and kernel Job required");
if (fs.existsSync(out)) throw Error("The output folder must be new: " + out);
const sid = Number(execFileSync("powershell.exe", ["-NoProfile", "-NonInteractive", "-Command", `(Get-Process -Id ${process.pid}).SessionId`], { encoding: "utf8", windowsHide: true }).trim());
if (sid !== 0) throw Error("Session 0 only (this runs in session " + sid + ")");
const deps = createRequire(path.join(process.env.HUBCHAT_DEPENDENCY_ROOT, "package.json"));
const dom = createRequire(path.join(process.env.HUBCHAT_DOM_DEPENDENCY_ROOT, "package.json"));
fs.mkdirSync(out, { recursive: true });
fs.writeFileSync(path.join(out, "result.json"), JSON.stringify({ passed: false, status: "not executed" }));
try {
  await dom("esbuild").build({
    entryPoints: [path.join(repo, "tools/follow-bottom-entry.tsx")], outfile: path.join(out, "entry.js"), bundle: true, platform: "browser", format: "iife", jsx: "automatic",
    define: { "process.env.NODE_ENV": '"production"' },
    loader: { ".md": "text", ".svg": "text", ".png": "dataurl", ".woff2": "file", ".woff": "file", ".ttf": "file" },
    plugins: [{ name: "existing-dependencies", setup(b) { b.onResolve({ filter: /^[^./][^:]*/ }, (a) => { if (a.kind === "url-token") return undefined; const n = a.path === "qrcode" ? "qrcode/lib/browser.js" : a.path; try { return { path: deps.resolve(n) }; } catch { return { path: dom.resolve(n) }; } }); } }],
  });
} finally { dom("esbuild").stop(); }
writeFollowPages(repo, out);
const scales = (process.env.HUBCHAT_FOLLOW_SCALES || "1,1.25,1.5,2.625").split(",").map((s) => s.trim()).filter(Boolean);
const phase = process.env.HUBCHAT_PROOF_PHASE === "red" ? "red" : "green";
const runs = [], logs = [];
let allOk = true;
for (const scale of scales) {
  const sub = path.join(out, "dsf-" + scale.replace(".", "_"));
  fs.mkdirSync(sub, { recursive: true });
  const env = { ...process.env, HUBCHAT_RENDERER_OUT: out, HUBCHAT_FOLLOW_SUBOUT: sub, HUBCHAT_FOLLOW_SCALE: scale };
  delete env.ELECTRON_RUN_AS_NODE; delete env.NODE_OPTIONS;
  const p = spawnSync(dom("electron"), [path.join(repo, "tools/follow-bottom-electron.cjs")], { env, encoding: "utf8", windowsHide: true, timeout: 420000, maxBuffer: 8e6 });
  logs.push(`=== scale ${scale} (exit=${p.status}, signal=${p.signal}) ===\n${p.stdout || ""}${p.stderr || ""}${p.error ? String(p.error) : ""}`);
  fs.rmSync(path.join(sub, "user-data"), { recursive: true, force: true });
  let res = null;
  try { res = JSON.parse(fs.readFileSync(path.join(sub, "result.json"), "utf8")); } catch { /* the run broke */ }
  const ok = p.status === 0 && !!res && res.passed === true;
  if (!ok) allOk = false;
  runs.push({ scale: Number(scale), status: p.status, signal: p.signal, error: p.error?.message || null, res });
}
fs.writeFileSync(path.join(out, "electron.log"), logs.join("\n"));
fs.writeFileSync(path.join(out, "result.json"), JSON.stringify({ passed: allOk, phase, session: sid, scales: scales.map(Number), runs }, null, 2));
console.log(JSON.stringify({ passed: allOk, phase, session: sid, runs: runs.map((r) => ({ scale: r.scale, status: r.status, passed: r.res?.passed ?? false,
  results: r.res?.results?.map((x) => ({ platform: x.platform, dpr: x.dpr, viewport: x.viewport, session: x.session, copied: x.copied, verdict: x.verdict, checks: x.checks?.length, failed: x.failed, real: x.real })) })) }, null, 1));
const broke = runs.some((r) => !r.res);
process.exitCode = allOk ? 0 : broke ? 2 : 1;
