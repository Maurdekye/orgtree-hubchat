// Offscreen Electron for tools/proof-feed-view.mjs: each layout loads the mounted fixture (tools/feed-view-entry.tsx), runs
// its steps and captures the open feed. No OS input, media or network: http(s) is blocked and every permission denied.
// Muted; the clipboard is never touched. Records the Windows session of this process and of each renderer. Red (the
// source before the feed view) expects every check to fail; green captures after-*.png.
const fs=require('node:fs'),path=require('node:path'),{execFileSync}=require('node:child_process');const{app,BrowserWindow,session}=require('electron');
const out=process.env.HUBCHAT_RENDERER_OUT,red=process.env.HUBCHAT_PROOF_PHASE==='red';
app.commandLine.appendSwitch('mute-audio');app.disableHardwareAcceleration();app.setPath('userData',path.join(out,'user-data'));
app.on('window-all-closed',()=>{});
const sessionOf=pid=>{try{return Number(execFileSync('powershell',['-NoProfile','-NonInteractive','-Command',`(Get-Process -Id ${pid}).SessionId`],{encoding:'utf8',windowsHide:true}).trim());}catch{return null;}};
const sleep=ms=>new Promise(r=>setTimeout(r,ms));
const STEPS=['subscribed-header','posts','info-panel','info-subscribers','info-look','info-picture','info-picture-states','info-name','feed-menu','feed-link','open-from-list','open-from-newchat','open-from-chip','feed-open-reading','inspecting-header','divider','scroll-to-divider','jump','jump-to-the-end','show-skipped','left-the-list','taken-post-reads','discard-failed-post','typing-renders','create-pending','info-look-pending','create-info-stays','pending-discard','header-buttons','header-pending','since-in-front','reopen-on-hub','stale','viewing','restart-restore'];
const SHOTS=new Set(['subscribed-header','inspecting-header','divider','jump']);
const COUNT={desktop:90,android:89};
// the whole Feed info, at the 352 px panel on desktop and 360 px wide on Android; closed again after the capture
const INFO_SHOTS=new Set(['info-look','info-look-pending']);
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
   await js(`(async()=>{const d=performance.now()+25000;while(!window.feedFixture){if(window.feedFixtureError)throw Error(window.feedFixtureError);if(performance.now()>d)throw Error('No fixture');await new Promise(r=>setTimeout(r,20));}})()`);
   const r={platform,actions:[]};
   for(const step of STEPS){
    const look=INFO_SHOTS.has(step);
    if(look){win.setSize(platform==='desktop'?1000:360,1800);await sleep(300);}
    let state;try{state=await js(`window.feedFixture.step(${JSON.stringify(step)})`);}catch(e){state={error:String(e)};}
    r.actions.push({step,state});
    if(look){win.webContents.invalidate();await sleep(400);
     const rect=platform==='desktop'?await js(`(()=>{const b=document.querySelector('.feed-info')?.getBoundingClientRect();return b?{x:Math.round(b.left),y:Math.round(b.top),width:Math.round(b.width),height:Math.round(b.height)}:null})()`):null;
     const img=rect?await win.webContents.capturePage(rect):await win.webContents.capturePage();
     fs.writeFileSync(path.join(out,`${red?'before':'after'}-${platform}-${step}.png`),img.toPNG());
     try{await js('window.feedFixture.step("close-info")');}catch{}
     win.setSize(platform==='desktop'?1000:390,720);await sleep(300);}
    if(SHOTS.has(step)){win.webContents.invalidate();await sleep(400);
     fs.writeFileSync(path.join(out,`${red?'before':'after'}-${platform}-${step}.png`),(await win.webContents.capturePage()).toPNG());}
   }
   r.checks=await js('window.feedFixture.checks');
   r.session={main:sessionOf(process.pid),renderer:sessionOf(win.webContents.getOSProcessId())};
   r.failed=r.checks.filter(c=>!c.ok).map(c=>c.name).sort();
   r.verdict=r.checks.length===COUNT[platform]&&(red?r.failed.length===COUNT[platform]:r.failed.length===0);
   results.push(r);win.destroy();win=null;
  }
  const passed=results.length===2&&results.every(r=>r.verdict&&r.session.renderer===0&&r.session.main===0);
  fs.writeFileSync(path.join(out,'result.json'),JSON.stringify({passed,phase:red?'matched red':'green',results},null,2));
  console.log(JSON.stringify({passed,results:results.map(r=>({platform:r.platform,verdict:r.verdict,session:r.session,checks:r.checks.length,failed:r.failed,actions:r.actions}))},null,1));
  app.exit(passed?0:1);
 }catch(e){if(win&&!win.isDestroyed())win.destroy();console.error(e.stack);app.exit(2);}
});
