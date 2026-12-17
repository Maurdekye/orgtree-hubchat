// Touch in the sketch sheet (docs/sketches.md "Touch"; user 2026-12-08 "i cant draw on a sketch on hubuchat on my
// frame": touchscreen, Linux = WebKitGTK; "i can seemingly write text fine"). The real App on synthetic state
// (tools/sketch-entry.tsx), driven by tools/sketch-touch-electron.cjs in offscreen Electron windows: WebKitGTK's event
// order replayed (touch events only, then a late mouse press at the lift) and Chromium's own touch (CDP). Nothing here
// runs WebKitGTK itself. No hub, real data, media or network. Same contract as the other mounted proofs: run inside a
// kernel Job with HUBCHAT_JOB_CONTAINED=1, a new output folder under C:/orgtree-build (HUBCHAT_RENDERER_OUT),
// dependencies from HUBCHAT_DEPENDENCY_ROOT (a package missing there resolves from HUBCHAT_DOM_DEPENDENCY_ROOT). Red:
// the same proof over the parent commit's src/ (pointer events only). Verdict: scale-1/result.json.
//   node tools/proof-sketch-touch.mjs [repo]   (default: the current folder)
import fs from 'node:fs';import path from 'node:path';import{createRequire}from'node:module';import{spawnSync}from'node:child_process';
const repo=path.resolve(process.argv[2]||process.cwd()),out=path.resolve(process.env.HUBCHAT_RENDERER_OUT||'');
if(process.env.HUBCHAT_JOB_CONTAINED!=='1'||!/^(?:C:[\\/]orgtree-build|S:[\\/]orgtree[\\/]build)[\\/]/i.test(out))throw Error('Assigned C output and kernel Job required');
if(fs.existsSync(out))throw Error('The output folder must be new: '+out);
const deps=createRequire(path.join(process.env.HUBCHAT_DEPENDENCY_ROOT,'package.json')),dom=createRequire(path.join(process.env.HUBCHAT_DOM_DEPENDENCY_ROOT,'package.json'));
fs.mkdirSync(out,{recursive:true});
fs.writeFileSync(out+'/result.json',JSON.stringify({passed:false,status:'not executed'}));
try{await dom('esbuild').build({entryPoints:[repo+'/tools/sketch-entry.tsx'],outfile:out+'/entry.js',bundle:true,platform:'browser',format:'iife',jsx:'automatic',define:{'process.env.NODE_ENV':'"production"'},loader:{'.md':'text','.svg':'text','.png':'dataurl','.woff2':'file','.woff':'file','.ttf':'file'},plugins:[{name:'existing-dependencies',setup(b){b.onResolve({filter:/^[^./][^:]*/},a=>{if(a.kind==='url-token')return undefined;const n=a.path==='qrcode'?'qrcode/lib/browser.js':a.path;try{return{path:deps.resolve(n)};}catch{return{path:dom.resolve(n)};}});}}]});}finally{dom('esbuild').stop();}
for(const platform of ['desktop','android']){
 const names=['tokens.css','base.css','app.css',...(platform==='desktop'?['desktop.css','app-desktop.css']:['mobile.css','app-mobile.css'])];
 fs.writeFileSync(out+'/'+platform+'.css',names.map(n=>fs.readFileSync(repo+'/src/styles/'+n,'utf8')).join('\n'));
 const own=fs.existsSync(out+'/entry.css')?'<link rel="stylesheet" href="entry.css">':'';
 fs.writeFileSync(out+'/'+platform+'.html',`<!doctype html><html class="theme-dark" data-platform="${platform}"><head><meta charset="utf-8"><link rel="stylesheet" href="${platform}.css">${own}</head><body><div id="root" style="height:100vh"></div><script>window.addEventListener('error',e=>window.sketchFixtureError=e.message);</script><script src="entry.js"></script></body></html>`);
}
const env={...process.env};delete env.ELECTRON_RUN_AS_NODE;delete env.NODE_OPTIONS;
// verdicts from the result files, never an exit code alone: all four cases ran (2 platforms x webkit, cdp)
let passed=true;
for(const scale of [1]){
 const p=spawnSync(dom('electron'),[repo+'/tools/sketch-touch-electron.cjs'],{env:{...env,SKETCH_SCALE:String(scale)},encoding:'utf8',windowsHide:true,timeout:420000,maxBuffer:4e6});
 fs.writeFileSync(out+`/electron-${scale}.log`,(p.stdout||'')+(p.stderr||'')+(p.error?String(p.error):''));
 fs.rmSync(out+`/scale-${scale}/user-data`,{recursive:true,force:true});
 console.log(JSON.stringify({scale,status:p.status,signal:p.signal,error:p.error?.message||null}));console.log(((p.stdout||'')+(p.stderr||'')).slice(-5000));
 let v=null;try{v=JSON.parse(fs.readFileSync(out+`/scale-${scale}/result.json`,'utf8'));}catch{}
 if(!(p.status===0&&v&&v.passed&&v.results.length===4))passed=false;
}
fs.writeFileSync(out+'/result.json',JSON.stringify({passed,see:['scale-1/result.json']}));
process.exitCode=passed?0:1;
