// Mounted desktop/Android check of the open feed (Feeds B3; tools/feed-view-entry.tsx, driven by tools/feed-view-electron.cjs):
// the real App on the browser mock's feeds; no hub, real data, media or network. Run inside a kernel Job with
// HUBCHAT_JOB_CONTAINED=1 and a new output folder under S:/orgtree/build or C:/orgtree-build (HUBCHAT_RENDERER_OUT).
// HUBCHAT_PROOF_PHASE=red expects every check to fail (the source before the feed view). A package missing from
// HUBCHAT_DEPENDENCY_ROOT resolves from HUBCHAT_DOM_DEPENDENCY_ROOT.
//   node tools/proof-feed-view.mjs [repo]   (default: the current folder)
import fs from 'node:fs';import path from 'node:path';import{createRequire}from'node:module';import{spawnSync}from'node:child_process';
const repo=path.resolve(process.argv[2]||process.cwd()),out=path.resolve(process.env.HUBCHAT_RENDERER_OUT||'');
if(process.env.HUBCHAT_JOB_CONTAINED!=='1'||!/^(?:C:[\\/]orgtree-build|S:[\\/]orgtree[\\/]build)[\\/]/i.test(out))throw Error('Assigned C output and kernel Job required');
if(fs.existsSync(out))throw Error('The output folder must be new: '+out);
const deps=createRequire(path.join(process.env.HUBCHAT_DEPENDENCY_ROOT,'package.json')),dom=createRequire(path.join(process.env.HUBCHAT_DOM_DEPENDENCY_ROOT,'package.json'));
fs.mkdirSync(out,{recursive:true});
// typing-renders counts the post rows and the sender lines that render (window.__renders) and, for a row whose memo
// missed, the props that changed (window.__memoMiss, as proof-long-chat does); the product source is otherwise as it is
function countRenders(src){
 const count=(what)=>`{ const w = window as any; w.__renders = w.__renders ?? { row: 0, sender: 0 }; w.__renders.${what}++; }\n`;
 const marks=[
  ['export const MessageView = memo(function MessageView(','const __diff = (f: any) => memo(f, (x: any, y: any) => { let same = true; for (const k of new Set([...Object.keys(x), ...Object.keys(y)])) if (x[k] !== y[k]) { same = false; const w = window as any; (w.__memoMiss ??= {})[k] = ((w.__memoMiss[k] ?? 0) + 1); } return same; });\nexport const MessageView = __diff(function MessageView('],
  ['onContactInfo, closed = false, feed }: Props) {\n','onContactInfo, closed = false, feed }: Props) {\n'+count('row')],
 ];
 let s=src.replace(/^(function SenderLine\(.*\) \{\n)/m,(m)=>m+count('sender'));
 if(s===src)throw Error('SenderLine not found');
 for(const [x,y] of marks){if(s.split(x).length!==2)throw Error('MessageView mark not found: '+x.slice(0,40));s=s.replace(x,()=>y);}
 return{contents:s,loader:'tsx'};
}
fs.writeFileSync(out+'/result.json',JSON.stringify({passed:false,status:'not executed'}));
try{await dom('esbuild').build({entryPoints:[repo+'/tools/feed-view-entry.tsx'],outfile:out+'/entry.js',bundle:true,platform:'browser',format:'iife',jsx:'automatic',loader:{'.md':'text','.svg':'text','.png':'dataurl','.woff2':'file','.woff':'file','.ttf':'file'},plugins:[{name:'existing-dependencies',setup(b){b.onLoad({filter:/MessageView\.tsx$/},a=>countRenders(fs.readFileSync(a.path,'utf8')));b.onResolve({filter:/^[^./][^:]*/},a=>{if(a.kind==='url-token')return undefined;const n=a.path==='qrcode'?'qrcode/lib/browser.js':a.path;try{return{path:deps.resolve(n)};}catch{return{path:dom.resolve(n)};}});}}]});}finally{dom('esbuild').stop();}
for(const platform of ['desktop','android']){
 const names=['tokens.css','base.css','app.css',...(platform==='desktop'?['desktop.css','app-desktop.css']:['mobile.css','app-mobile.css'])];
 fs.writeFileSync(out+'/'+platform+'.css',names.map(n=>fs.readFileSync(repo+'/src/styles/'+n,'utf8')).join('\n'));
 const own=fs.existsSync(out+'/entry.css')?'<link rel="stylesheet" href="entry.css">':'';
 fs.writeFileSync(out+'/'+platform+'.html',`<!doctype html><html class="theme-dark" data-platform="${platform}"><head><meta charset="utf-8"><link rel="stylesheet" href="${platform}.css">${own}</head><body><div id="root" style="height:100vh"></div><script>window.addEventListener('error',e=>window.feedFixtureError=e.message);</script><script src="entry.js"></script></body></html>`);
}
const env={...process.env};delete env.ELECTRON_RUN_AS_NODE;delete env.NODE_OPTIONS;
const p=spawnSync(dom('electron'),[repo+'/tools/feed-view-electron.cjs'],{env,encoding:'utf8',windowsHide:true,timeout:180000,maxBuffer:4e6});
fs.writeFileSync(out+'/electron.log',(p.stdout||'')+(p.stderr||'')+(p.error?String(p.error):''));
fs.rmSync(path.join(out,'user-data'),{recursive:true,force:true});
console.log(JSON.stringify({status:p.status,signal:p.signal,error:p.error?.message||null}));console.log((p.stdout+p.stderr).slice(-6000));
const verdict=JSON.parse(fs.readFileSync(out+'/result.json','utf8'));process.exitCode=p.status===0&&verdict.passed?0:p.status||2;
