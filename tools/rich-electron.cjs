// Offscreen Electron for tools/proof-rich.mjs: each layout (desktop 1100 px, Android 390 px) and theme (dark, light)
// loads the mounted fixture (tools/rich-entry.tsx), reads its checks from <pre id="rich-result"> and captures the
// chat. No OS input, media or network: http(s) is blocked and every permission (clipboard included) denied. Muted.
// Records the Windows session of this process and of each renderer (both must be 0). Red (the source before rich
// messages, 6492578) expects exactly the failures below; green expects none.
const fs=require('node:fs'),path=require('node:path'),{execFileSync}=require('node:child_process');const{app,BrowserWindow,session}=require('electron');
const out=process.env.HUBCHAT_RENDERER_OUT,red=process.env.HUBCHAT_PROOF_PHASE==='red';
app.commandLine.appendSwitch('mute-audio');app.disableHardwareAcceleration();app.setPath('userData',path.join(out,'user-data'));
app.on('window-all-closed',()=>{});
const sessionOf=pid=>{try{return Number(execFileSync('powershell',['-NoProfile','-NonInteractive','-Command',`(Get-Process -Id ${pid}).SessionId`],{encoding:'utf8',windowsHide:true}).trim());}catch{return null;}};
const sleep=ms=>new Promise(r=>setTimeout(r,ms));
// Before rich messages only the plain-text safety checks and the cost check hold (a stock renderer has no extensions).
const HOLD_AT_RED=['look-alikes stay as typed: comparisons, unknown classes and kinds, code, a typed tag','no message markup carries a style attribute','each adversarial 64 KB message renders in under 2 s (no ReDoS)'];
const COUNT=13;
app.whenReady().then(async()=>{
 const s=session.defaultSession;
 s.setPermissionRequestHandler((_w,_p,cb)=>cb(false));s.setPermissionCheckHandler(()=>false);
 s.webRequest.onBeforeRequest({urls:['http://*/*','https://*/*']},(_,cb)=>cb({cancel:true}));
 const results=[];let win;
 try{
  for(const platform of ['desktop','android'])for(const theme of ['dark','light']){
   win=new BrowserWindow({show:true,width:platform==='desktop'?1100:390,height:1000,webPreferences:{backgroundThrottling:false,offscreen:true}});
   win.webContents.setAudioMuted(true);
   await win.loadFile(path.join(out,platform+'.html'),{query:{platform,theme}});
   const js=code=>win.webContents.executeJavaScript(code);
   const raw=await js(`(async()=>{const d=performance.now()+60000;for(;;){const e=document.getElementById('rich-result');if(e)return e.textContent;if(window.richFixtureError)throw Error(window.richFixtureError);if(performance.now()>d)throw Error('No result');await new Promise(r=>setTimeout(r,25));}})()`);
   const r={platform,theme,...JSON.parse(raw)};
   win.webContents.invalidate();await sleep(400);
   fs.writeFileSync(path.join(out,`${red?'before':'after'}-${platform}-${theme}.png`),(await win.webContents.capturePage()).toPNG());
   r.session={main:sessionOf(process.pid),renderer:sessionOf(win.webContents.getOSProcessId())};
   const names=(r.checks||[]).map(c=>c.name);r.failedNames=(r.checks||[]).filter(c=>!c.ok).map(c=>c.name).sort();
   r.verdict=!r.error&&names.length===COUNT&&(red?names.every(n=>HOLD_AT_RED.includes(n)!==r.failedNames.includes(n)):r.failedNames.length===0);
   results.push(r);win.destroy();win=null;
  }
  const passed=results.length===4&&results.every(r=>r.verdict&&r.session.renderer===0&&r.session.main===0);
  fs.writeFileSync(path.join(out,'result.json'),JSON.stringify({passed,phase:red?'matched red':'green',results},null,2));
  console.log(JSON.stringify({passed,results:results.map(r=>({platform:r.platform,theme:r.theme,verdict:r.verdict,session:r.session,checks:(r.checks||[]).length,failed:r.failedNames,error:r.error||null,costMs:r.costMs}))},null,1));
  app.exit(passed?0:1);
 }catch(e){if(win&&!win.isDestroyed())win.destroy();console.error(e.stack);app.exit(2);}
});
