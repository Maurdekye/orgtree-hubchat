// Sending lands on the sent message (tools/send-scroll-entry.tsx; docket hubchat-on-the-frame-sending-a-message-jumps-the).
// Desktop at the Frame's window size (1280x800) and the Android layout (412x800), each in its own offscreen Electron
// window, captured as desktop.png and android.png at exactly that size (red too): Session 0 only, muted, network and every permission (clipboard too) refused, synthetic chat only.
// HUBCHAT_SEND_SCROLL_OUT=<own output folder> HUBCHAT_DEPENDENCY_ROOT / HUBCHAT_DOM_DEPENDENCY_ROOT=<dependency
// checkouts> HUBCHAT_PROOF_PHASE=red|green node tools/proof-send-scroll.mjs (in a kernel Job)
import fs from 'node:fs';
import path from 'node:path';
import {createRequire} from 'node:module';
import {spawnSync, execFileSync} from 'node:child_process';
const repo=process.cwd(),out=process.env.HUBCHAT_SEND_SCROLL_OUT;
if(!out)throw Error('HUBCHAT_SEND_SCROLL_OUT is required');
const sid=Number(execFileSync('powershell.exe',['-NoProfile','-Command','(Get-Process -Id '+process.pid+').SessionId'],{encoding:'utf8'}).trim());
if(sid!==0)throw Error('Session 0 only (this runs in session '+sid+')');
const deps=createRequire(path.join(process.env.HUBCHAT_DEPENDENCY_ROOT,'package.json'));
const dom=createRequire(path.join(process.env.HUBCHAT_DOM_DEPENDENCY_ROOT,'package.json'));
fs.mkdirSync(out,{recursive:true});
try{await dom('esbuild').build({entryPoints:[repo+'/tools/send-scroll-entry.tsx'],outfile:out+'/entry.js',bundle:true,platform:'browser',format:'iife',jsx:'automatic',define:{'process.env.NODE_ENV':'"production"'},loader:{'.md':'text','.svg':'text','.png':'dataurl','.woff2':'file','.woff':'file','.ttf':'file'},plugins:[{name:'existing-dependencies',setup(b){b.onResolve({filter:/^[^./][^:]*/},a=>{if(a.kind==='url-token')return undefined;const n=a.path==='qrcode'?'qrcode/lib/browser.js':a.path;try{return{path:deps.resolve(n)};}catch{return{path:dom.resolve(n)};}});}}]});}finally{dom('esbuild').stop();}
for(const platform of ['desktop','android']){
 const names=['tokens.css','base.css','app.css',...(platform==='desktop'?['desktop.css','app-desktop.css']:['mobile.css','app-mobile.css'])];
 fs.writeFileSync(out+'/'+platform+'.css',names.map(n=>fs.readFileSync(repo+'/src/styles/'+n,'utf8')).join('\n'));
 fs.writeFileSync(out+'/'+platform+'.html',`<!doctype html><html class="theme-dark" data-platform="${platform}"><head><meta charset="utf-8"><link rel="stylesheet" href="${platform}.css"></head><body style="margin:0"><div id="root" style="height:100vh;display:flex;flex-direction:column"></div><script>window.addEventListener('error',e=>window.sendScrollError=e.message);</script><script src="entry.js"></script></body></html>`);
}
// one OFFSCREEN window per layout at its own size: the Frame's Hubchat window as a 1280x800 desktop, and a
// phone-sized Android layout. (A hidden ordinary window is clamped by Session 0's display and paints no new frame.)
const SIZES={desktop:[1280,800],android:[412,800]};
fs.writeFileSync(out+'/electron.cjs',`const fs=require('node:fs'),path=require('node:path');
const {app,BrowserWindow,session}=require('electron');
const out=${JSON.stringify(out)},SIZES=${JSON.stringify(SIZES)};
const sleep=(ms)=>new Promise(r=>setTimeout(r,ms));
app.commandLine.appendSwitch('mute-audio');app.commandLine.appendSwitch('force-device-scale-factor','1');app.disableHardwareAcceleration();app.setPath('userData',path.join(out,'user-data'));
// one window at a time: closing the first must not quit the app before the second runs
app.on('window-all-closed',()=>{});
app.whenReady().then(async()=>{
 const s=session.defaultSession;s.setPermissionRequestHandler((_w,_p,cb)=>cb(false));s.setPermissionCheckHandler(()=>false);
 s.webRequest.onBeforeRequest({urls:['http://*/*','https://*/*','ws://*/*','wss://*/*']},(_,cb)=>cb({cancel:true}));
 const results=[],shots={},failed=[];
 try {
  for(const platform of ['desktop','android']){
   const [w,h]=SIZES[platform];
   // shown, but offscreen: no window appears; the page paints and its observers and scroll events run
   const win=new BrowserWindow({show:true,width:w,height:h,useContentSize:true,frame:false,enableLargerThanScreen:true,webPreferences:{backgroundThrottling:false,offscreen:true}});
   // Session 0's display is 1024x768: a window is clamped to it unless sized past the screen after it exists
   win.setContentSize(w,h);
   win.webContents.setAudioMuted(true);
   win.webContents.on('console-message',(_e,_l,m)=>console.log(platform+' page:',m));
   await win.loadFile(path.join(out,platform+'.html'),{query:{platform}});
   const r=await win.webContents.executeJavaScript(\`(async()=>{
     const deadline=performance.now()+20000;
     while(!window.sendScrollResult){
       if(window.sendScrollError)throw Error(window.sendScrollError);
       if(performance.now()>deadline)throw Error('fixture did not finish: '+window.sendScrollProgress);
       await new Promise(r=>setTimeout(r,20));
     }
     return {...window.sendScrollResult,viewport:[innerWidth,innerHeight]};
   })()\`);
   win.webContents.invalidate();await sleep(400);
   const img=await win.webContents.capturePage();const size=img.getSize();
   fs.writeFileSync(path.join(out,platform+'.png'),img.toPNG());
   shots[platform]={size,expected:{width:w,height:h}};
   if(size.width!==w||size.height!==h)failed.push(platform+': screenshot is '+size.width+'x'+size.height+', not '+w+'x'+h);
   if(r.viewport[0]!==w||r.viewport[1]!==h)failed.push(platform+': viewport is '+r.viewport.join('x')+', not '+w+'x'+h);
   results.push(r);failed.push(...r.checks.filter(c=>!c.ok).map(c=>platform+': '+c.name));
   win.destroy();
  }
  fs.writeFileSync(path.join(out,'result.json'),JSON.stringify({session:${sid},muted:true,shots,results,failed},null,2));
  console.log(JSON.stringify({failed,shots,results}));app.exit(failed.length?1:0);
 } catch(e){console.error(e.stack);app.exit(2);}
});`);
const env={...process.env};delete env.ELECTRON_RUN_AS_NODE;
const p=spawnSync(dom('electron'),[out+'/electron.cjs'],{env,encoding:'utf8',windowsHide:true,timeout:60000,maxBuffer:4e6});
fs.writeFileSync(out+'/electron.log',(p.stdout||'')+(p.stderr||'')+(p.error?String(p.error):''));
console.log(JSON.stringify({phase:process.env.HUBCHAT_PROOF_PHASE||'',status:p.status,signal:p.signal}));console.log((p.stdout+p.stderr).slice(-4000));
// the verdict is result.json's, never the exit code alone: both layouts measured and captured at their size
let verdict=null;try{verdict=JSON.parse(fs.readFileSync(out+'/result.json','utf8'));}catch{}
const complete=!!verdict&&verdict.results.length===2&&['desktop','android'].every(k=>verdict.shots[k]&&fs.existsSync(out+'/'+k+'.png'));
console.log(JSON.stringify({complete,failed:verdict?.failed??null}));
process.exitCode=!complete?2:(p.status??2);
