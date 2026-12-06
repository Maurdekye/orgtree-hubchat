// Sending lands on the sent message (tools/send-scroll-entry.tsx; docket hubchat-on-the-frame-sending-a-message-jumps-the).
// Desktop at the Frame's window size and the Android layout, side by side, in one hidden Electron window: Session 0
// only, muted, network and every permission (clipboard too) refused, synthetic chat only.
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
 fs.writeFileSync(out+'/'+platform+'.html',`<!doctype html><html class="theme-dark" data-platform="${platform}"><head><link rel="stylesheet" href="${platform}.css"></head><body style="margin:0"><div id="root" style="height:100vh;display:flex;flex-direction:column"></div><script>window.addEventListener('error',e=>window.sendScrollError=e.message);</script><script src="entry.js"></script></body></html>`);
}
// the Frame's Hubchat window as a 1280x800 desktop, beside a phone-sized Android layout
fs.writeFileSync(out+'/capture.html','<!doctype html><html><body style="margin:0;background:#181818;color:#eee;font:14px sans-serif;display:flex;gap:8px"><iframe style="width:1280px;height:800px;border:0" src="desktop.html?platform=desktop"></iframe><iframe style="width:412px;height:800px;border:0" src="android.html?platform=android"></iframe></body></html>');
fs.writeFileSync(out+'/electron.cjs',`const fs=require('node:fs'),path=require('node:path');
const {app,BrowserWindow,session}=require('electron');
const out=${JSON.stringify(out)};
app.commandLine.appendSwitch('mute-audio');app.disableHardwareAcceleration();app.setPath('userData',path.join(out,'user-data'));
app.whenReady().then(async()=>{
 const s=session.defaultSession;s.setPermissionRequestHandler((_w,_p,cb)=>cb(false));s.setPermissionCheckHandler(()=>false);
 s.webRequest.onBeforeRequest({urls:['http://*/*','https://*/*','ws://*/*','wss://*/*']},(_,cb)=>cb({cancel:true}));
 const win=new BrowserWindow({show:false,width:1710,height:810,webPreferences:{backgroundThrottling:false}});
 win.webContents.setAudioMuted(true);
 win.webContents.on('console-message',(_e,_l,m)=>console.log('page:',m));
 try {
  await win.loadFile(path.join(out,'capture.html'));
  const results=await win.webContents.executeJavaScript(\`(async()=>{
    const frames=[...document.querySelectorAll('iframe')];
    const deadline=performance.now()+20000;
    while(frames.some(f=>!f.contentWindow.sendScrollResult)){
      const failed=frames.find(f=>f.contentWindow.sendScrollError);
      if(failed)throw Error(failed.src+': '+failed.contentWindow.sendScrollError);
      if(performance.now()>deadline)throw Error('fixture did not finish: '+JSON.stringify(frames.map(f=>({src:f.src,progress:f.contentWindow.sendScrollProgress}))));
      await new Promise(r=>setTimeout(r,20));
    }
    await new Promise(r=>setTimeout(r,150));
    return frames.map(f=>f.contentWindow.sendScrollResult);
  })()\`);
  fs.writeFileSync(path.join(out,'result.json'),JSON.stringify({session:${sid},muted:win.webContents.isAudioMuted(),results},null,2));
  fs.writeFileSync(path.join(out,'after-send.png'),(await win.webContents.capturePage()).toPNG());
  const failed=results.flatMap(r=>r.checks.filter(c=>!c.ok).map(c=>r.platform+': '+c.name));
  console.log(JSON.stringify({failed,results}));app.exit(failed.length?1:0);
 } catch(e){console.error(e.stack);app.exit(2);}
});`);
const env={...process.env};delete env.ELECTRON_RUN_AS_NODE;
const p=spawnSync(dom('electron'),[out+'/electron.cjs'],{env,encoding:'utf8',windowsHide:true,timeout:60000,maxBuffer:4e6});
fs.writeFileSync(out+'/electron.log',(p.stdout||'')+(p.stderr||'')+(p.error?String(p.error):''));
console.log(JSON.stringify({phase:process.env.HUBCHAT_PROOF_PHASE||'',status:p.status,signal:p.signal}));console.log((p.stdout+p.stderr).slice(-4000));
process.exitCode=p.status??2;
