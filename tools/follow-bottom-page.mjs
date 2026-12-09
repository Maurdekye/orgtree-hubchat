// Builds the follow-bottom fixture's pages with this repository's own Vite, for the Linux job that runs them in a
// real WebKitGTK web view (.github/workflows/build-linux.yml, tools/follow-bottom-webkitgtk.py). The Windows proof
// (tools/proof-follow-bottom.mjs) bundles the same entry with esbuild; both write the same pages
// (tools/follow-bottom-pages.mjs). One classic script, so the pages load from file:// on any engine.
//   node tools/follow-bottom-page.mjs <output folder>
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { build } from "vite";
import react from "@vitejs/plugin-react";
import { writeFollowPages } from "./follow-bottom-pages.mjs";

const repo = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
if (!process.argv[2]) throw Error("usage: node tools/follow-bottom-page.mjs <output folder>");
const out = path.resolve(process.argv[2]);

await build({
  configFile: false, root: repo, logLevel: "warn", plugins: [react()],
  // a library build leaves process.env alone; React and the app read NODE_ENV
  define: { "process.env.NODE_ENV": '"production"' },
  build: {
    outDir: out, emptyOutDir: true, minify: false, cssCodeSplit: false, copyPublicDir: false,
    lib: { entry: path.join(repo, "tools/follow-bottom-entry.tsx"), formats: ["iife"], name: "followFixturePage", fileName: () => "entry.js" },
  },
});
if (!fs.existsSync(path.join(out, "entry.js"))) throw Error("the build wrote no entry.js: " + fs.readdirSync(out).join(", "));
// the components' own stylesheet: its name is the bundler's choice
const sheets = fs.readdirSync(out).filter((n) => n.endsWith(".css"));
if (sheets.length > 1) throw Error("more than one stylesheet: " + sheets.join(", "));
writeFollowPages(repo, out, sheets[0] ?? null);
console.log("follow-bottom pages in " + out + ": " + fs.readdirSync(out).join(", "));
