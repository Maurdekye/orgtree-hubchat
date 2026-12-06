// Session 0 offscreen Electron layout proof for Hubchat Chats filter wrapping (desktop 1080x680 + phone 390x844 & 360x800).
// Verifies that all five filter chips (All, Agents, People, Systems, Other) fit inside the 336px desktop sidebar
// and narrow phone viewports without clipping or being covered by the conversation pane, and remain clickable.
// Run ONLY from Windows Session 0 inside a kernel Job with HUBCHAT_JOB_CONTAINED=1, a new output folder under
// S:/orgtree/build or C:/orgtree-build (HUBCHAT_RENDERER_OUT), and dependencies from HUBCHAT_DEPENDENCY_ROOT + HUBCHAT_DOM_DEPENDENCY_ROOT.
// Muted (--mute-audio + setAudioMuted(true)), http(s) blocked, clipboard denied.
//   node tools/proof-system-filters.mjs [repo]
import fs from "node:fs";
import path from "node:path";
import zlib from "node:zlib";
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

function makeSamplePngBase64(size = 64) {
  const crcTable = new Uint32Array(256);
  for (let n = 0; n < 256; n++) {
    let c = n;
    for (let k = 0; k < 8; k++) c = (c & 1) ? (0xedb88320 ^ (c >>> 1)) : (c >>> 1);
    crcTable[n] = c >>> 0;
  }
  const crc32 = (buf) => {
    let c = 0xffffffff;
    for (let i = 0; i < buf.length; i++) c = crcTable[(c ^ buf[i]) & 0xff] ^ (c >>> 8);
    return (c ^ 0xffffffff) >>> 0;
  };
  const chunk = (type, data) => {
    const t = Buffer.from(type, "ascii");
    const len = Buffer.alloc(4);
    len.writeUInt32BE(data.length, 0);
    const crc = Buffer.alloc(4);
    crc.writeUInt32BE(crc32(Buffer.concat([t, data])), 0);
    return Buffer.concat([len, t, data, crc]);
  };
  const raw = Buffer.alloc(size * (1 + size * 4));
  for (let y = 0; y < size; y++) {
    const row = y * (1 + size * 4);
    raw[row] = 0;
    for (let x = 0; x < size; x++) {
      const i = row + 1 + x * 4;
      const diag = ((x + y) % 16) < 8;
      raw[i] = diag ? 235 : 54;
      raw[i + 1] = diag ? 175 : 138;
      raw[i + 2] = diag ? 58 : 162;
      raw[i + 3] = 255;
    }
  }
  const ihdr = Buffer.alloc(13);
  ihdr.writeUInt32BE(size, 0);
  ihdr.writeUInt32BE(size, 4);
  ihdr[8] = 8;
  ihdr[9] = 6;
  ihdr[10] = 0;
  ihdr[11] = 0;
  ihdr[12] = 0;
  const sig = Buffer.from([137, 80, 78, 71, 13, 10, 26, 10]);
  return Buffer.concat([sig, chunk("IHDR", ihdr), chunk("IDAT", zlib.deflateSync(raw)), chunk("IEND", Buffer.alloc(0))]).toString("base64");
}

const samplePngB64 = makeSamplePngBase64(64);

try {
  await dom("esbuild").build({
    entryPoints: [repo + "/tools/system-filters-entry.tsx"],
    outfile: out + "/entry.js",
    bundle: true,
    platform: "browser",
    format: "iife",
    jsx: "automatic",
    define: {
      "process.env.NODE_ENV": '"production"',
      "window.__SYS_PNG_B64": JSON.stringify(samplePngB64),
    },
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

const clipboardStub = "<script>window.__clipboardCalls=0;try{Object.defineProperty(navigator,'clipboard',{configurable:true,value:{readText:async()=>{window.__clipboardCalls++;throw Error('clipboard denied')},writeText:async()=>{window.__clipboardCalls++;throw Error('clipboard denied')},read:async()=>{window.__clipboardCalls++;throw Error('clipboard denied')},write:async()=>{window.__clipboardCalls++;throw Error('clipboard denied')}}});}catch{}</script>";

for (const platform of ["desktop", "android"]) {
  const names = [
    "tokens.css",
    "base.css",
    "app.css",
    ...(platform === "desktop" ? ["desktop.css", "app-desktop.css"] : ["mobile.css", "app-mobile.css"]),
  ];
  fs.writeFileSync(
    out + "/" + platform + ".css",
    names.map((n) => fs.readFileSync(repo + "/src/styles/" + n, "utf8")).join("\n"),
  );
  const own = fs.existsSync(out + "/entry.css") ? '<link rel="stylesheet" href="entry.css">' : "";
  fs.writeFileSync(
    out + "/" + platform + ".html",
    `<!doctype html><html class="theme-dark" data-theme="dark" data-platform="${platform}"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1"><meta http-equiv="Content-Security-Policy" content="default-src 'self' data: blob:; style-src 'self' 'unsafe-inline'; img-src 'self' data: blob:; script-src 'self' 'unsafe-inline'"><link rel="stylesheet" href="${platform}.css">${own}</head><body style="margin:0;overflow:hidden"><div id="root" style="height:100vh"></div><script>window.addEventListener('error',e=>window.__sysFiltersError=e.message);</script>${clipboardStub}<script src="entry.js"></script></body></html>`,
  );
}

const env = { ...process.env };
delete env.ELECTRON_RUN_AS_NODE;
delete env.NODE_OPTIONS;
const p = spawnSync(dom("electron"), [repo + "/tools/system-filters-electron.cjs"], {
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
