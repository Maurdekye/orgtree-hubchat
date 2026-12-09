// The pages of the follow-bottom fixture (tools/follow-bottom-entry.tsx), one per layout, around a bundle that is
// already in `out` as entry.js (a classic script) with the stylesheet the components import. Shared by the Windows
// proof (tools/proof-follow-bottom.mjs, bundled with esbuild) and the Linux job (tools/follow-bottom-page.mjs,
// bundled with this repository's Vite), so both engines load the same page.
import fs from "node:fs";
import path from "node:path";

// the page's clipboard is a recorder: nothing reaches the real one
const CLIPBOARD = "<script>window.__copied=[];try{Object.defineProperty(navigator,'clipboard',{configurable:true,value:{writeText:async(t)=>{window.__copied.push(String(t))},readText:async()=>{throw Error('clipboard denied')},read:async()=>{throw Error('clipboard denied')},write:async()=>{throw Error('clipboard denied')}}});}catch{}</script>";

/** Writes desktop.html and android.html (with desktop.css and android.css) into `out`. `own`: the file name of the
 *  bundle's own stylesheet in `out`, if it has one. */
export function writeFollowPages(repo, out, own = fs.existsSync(path.join(out, "entry.css")) ? "entry.css" : null) {
  for (const platform of ["desktop", "android"]) {
    // the desktop and Android sheets share class names, so a page loads one of them (as src/boot.tsx does)
    const names = ["tokens.css", "base.css", "app.css", ...(platform === "desktop" ? ["desktop.css", "app-desktop.css"] : ["mobile.css", "app-mobile.css"])];
    fs.writeFileSync(path.join(out, platform + ".css"), names.map((n) => fs.readFileSync(path.join(repo, "src/styles", n), "utf8")).join("\n"));
    const link = own ? `<link rel="stylesheet" href="${own}">` : "";
    fs.writeFileSync(path.join(out, platform + ".html"), `<!doctype html><html class="theme-dark" data-platform="${platform}"><head><meta charset="utf-8"><link rel="stylesheet" href="${platform}.css">${link}</head><body style="margin:0"><div id="root" style="height:100vh"></div><script>window.addEventListener('error',e=>window.followFixtureError=e.message);</script>${CLIPBOARD}<script src="entry.js"></script></body></html>`);
  }
}
