// Offscreen Electron for tools/proof-open-unread.mjs: each layout loads the mounted fixture (tools/open-unread-entry.tsx),
// runs its steps and captures the chat opened at its new message. No OS input, media or network: http(s) is blocked
// and every permission denied. Muted. Records the Windows session of this process and of each renderer. Red (the
// source before the fix, 57ef2d5) expects exactly the failure below and captures before-*.png; green captures after-*.png.
const fs=require('node:fs'),path=require('node:path'),{execFileSync}=require('node:child_process');const{app,BrowserWindow,session}=require('electron');
const out=process.env.HUBCHAT_RENDERER_OUT,red=process.env.HUBCHAT_PROOF_PHASE==='red';
app.commandLine.appendSwitch('mute-audio');app.disableHardwareAcceleration();app.setPath('userData',path.join(out,'user-data'));
app.on('window-all-closed',()=>{});
const sessionOf=pid=>{try{return Number(execFileSync('powershell',['-NoProfile','-NonInteractive','-Command',`(Get-Process -Id ${pid}).SessionId`],{encoding:'utf8',windowsHide:true}).trim());}catch{return null;}};
const sleep=ms=>new Promise(r=>setTimeout(r,ms));
// Red: the source before the question-jump fix (2d47d19, docket hubchat-desktop-jumping-to-a-waiting-question-ca),
// measured: desktop fails only the long chat (its card 40 px above the top), Android fails nothing (it landed right).
// The red of the unread fix (6377be6) is in this file's history.
const expectedRedBy={desktop:["a long chat with a question waiting opens with the whole question in view, highlighted"],android:[]};
const STEPS=['question-chat','plain-chat','several','question-only','question-long'],COUNT=5;
app.whenReady().then(async()=>{
 const s=session.defaultSession;
 s.setPermissionRequestHandler((_w,_p,cb)=>cb(false));s.setPermissionCheckHandler(()=>false);
 s.webRequest.onBeforeRequest({urls:['http://*/*','https://*/*']},(_,cb)=>cb({cancel:true}));
 const results=[];let win;
 try{
  for(const platform of ['desktop','android']){
   win=new BrowserWindow({show:true,width:platform==='desktop'?1000:390,height:720,webPreferences:{backgroundThrottling:false,offscreen:true}});
   win.webContents.setAudioMuted(true);
   await win.loadFile(path.join(out,platform+'.html'),{query:{platform}});
   const js=code=>win.webContents.executeJavaScript(code);
   await js(`(async()=>{const d=performance.now()+25000;while(!window.unreadFixture){if(window.unreadFixtureError)throw Error(window.unreadFixtureError);if(performance.now()>d)throw Error('No fixture');await new Promise(r=>setTimeout(r,20));}})()`);
   const r={platform,actions:[]};
   for(const step of STEPS){
    r.actions.push({step,state:await js(`window.unreadFixture.step(${JSON.stringify(step)})`)});
    if(step!=='plain-chat'&&step!=='several'){win.webContents.invalidate();await sleep(400);
     fs.writeFileSync(path.join(out,`${red?'before':'after'}-${platform}-${step}.png`),(await win.webContents.capturePage()).toPNG());}
   }
   r.checks=await js('window.unreadFixture.checks');
   r.session={main:sessionOf(process.pid),renderer:sessionOf(win.webContents.getOSProcessId())};
   r.failed=r.checks.filter(c=>!c.ok).map(c=>c.name).sort();
   const expectedRed=expectedRedBy[platform];
   r.verdict=r.checks.length===COUNT&&(red?expectedRed.every(n=>r.failed.includes(n))&&r.failed.every(n=>expectedRed.includes(n)):r.failed.length===0);
   results.push(r);win.destroy();win=null;
  }
  const passed=results.length===2&&results.every(r=>r.verdict&&r.session.renderer===0&&r.session.main===0);
  fs.writeFileSync(path.join(out,'result.json'),JSON.stringify({passed,phase:red?'matched red':'green',results},null,2));
  console.log(JSON.stringify({passed,results:results.map(r=>({platform:r.platform,verdict:r.verdict,session:r.session,checks:r.checks.length,failed:r.failed,actions:r.actions}))},null,1));
  app.exit(passed?0:1);
 }catch(e){if(win&&!win.isDestroyed())win.destroy();console.error(e.stack);app.exit(2);}
});
