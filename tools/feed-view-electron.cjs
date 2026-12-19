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
const STEPS=['subscribed-header','posts','info-panel','info-subscribers','info-look','info-picture','info-picture-states','info-name','feed-menu','feed-link','open-from-list','open-from-newchat','open-from-chip','feed-open-reading','inspecting-header','divider','scroll-to-divider','jump','jump-to-the-end','show-skipped','left-the-list','taken-post-reads','discard-failed-post','typing-renders','create-pending','info-look-pending','create-info-stays','pending-discard','header-buttons','header-pending','header-narrow-sub','header-narrow-inspect','header-default','chat-header-narrow','chat-header-default','head-row-feed-1120','head-row-feed-1070','head-row-chat-990','head-row-thread-fits','head-row-thread-short','head-row-thread-kindoff','head-row-thread-gone','head-row-thread-focus','head-row-thread-tab','head-row-thread-band','head-row-clip','sweep-feed','sweep-chat','sweep-thread','sweep-reopen-verdict','since-in-front','reopen-on-hub','stale','viewing','restart-restore'];
const SHOTS=new Set(['subscribed-header','inspecting-header','divider','jump']);
const COUNT={desktop:132,android:89};
// the whole Feed info, at the 352 px panel on desktop and 360 px wide on Android; closed again after the capture
const INFO_SHOTS=new Set(['info-look','info-look-pending']);
// the feed header with the info panel open: at 960 px (subscribed, inspecting) and at the app's default 1180 px; desktop
const HEAD_SHOTS={'header-narrow-sub':[960,720],'header-narrow-inspect':[960,720],'header-default':[1180,760],'chat-header-narrow':[900,720],'chat-header-default':[1180,760],'head-row-feed-1120':[1120,720],'head-row-feed-1070':[1070,720],'head-row-chat-990':[990,720],'head-row-thread-fits':[1300,720],'head-row-thread-short':[1260,720],'head-row-thread-kindoff':[1200,720],'head-row-thread-gone':[1100,720],'head-row-thread-focus':[1300,720],'head-row-thread-tab':[1100,720],'head-row-thread-band':[1400,720],'head-row-clip':[990,720]};
// the width sweep, desktop: the header beside its panel from 1400 px down to the window's minimum 760, 10 px a step;
// a capture where a step begins (avatar hidden, label hidden) and at the first width that no longer fits
const SWEEPS={'sweep-feed':'prep-feed','sweep-chat':'prep-chat','sweep-thread':'prep-thread'};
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
   r.sweeps={};
   for(const step of STEPS){
    if(SWEEPS[step]){if(platform!=='desktop')continue;
     win.setSize(1400,720);await sleep(300);
     try{await js(`window.feedFixture.step(${JSON.stringify(SWEEPS[step])})`);}catch(e){r.sweeps[step]={error:String(e)};continue;}
     const marks=[];let prev=null;
     for(let w=1400;w>=760;w-=10){win.setSize(w,720);await sleep(120);
      const h=await js('window.feedFixture.head()');const k=[h.avatar,h.label,h.inside&&h.apart&&h.hits,h.row].join();
      if(prev===null||k!==prev){marks.push({width:w,...h});win.webContents.invalidate();await sleep(300);
       fs.writeFileSync(path.join(out,`${red?'before':'after'}-${platform}-${step}-${w}.png`),(await win.webContents.capturePage()).toPNG());}
      prev=k;
      try{await js('window.feedFixture.step("reopen-info")');}catch{}}
     r.sweeps[step]=marks;
     try{await js('window.feedFixture.step("close-info")');}catch{}
     win.setSize(1000,720);await sleep(300);continue;}
    const look=INFO_SHOTS.has(step)||(platform==='desktop'&&!!HEAD_SHOTS[step]);
    if(look){const z=HEAD_SHOTS[step]??[platform==='desktop'?1000:360,1800];win.setSize(z[0],z[1]);await sleep(300);}
    let state;try{state=await js(`window.feedFixture.step(${JSON.stringify(step)})`);}catch(e){state={error:String(e)};}
    // the thread chip with keyboard focus: an offscreen window's key presses don't make Chromium's focus the keyboard's,
    // so the chip (focused by the step) gets :focus-visible forced over CDP, to this window only; then the check and
    // the capture
    if(step==='head-row-thread-focus'&&platform==='desktop'){const dbg=win.webContents.debugger;let forced=null;
     try{dbg.attach('1.3');const {root}=await dbg.sendCommand('DOM.getDocument',{depth:-1});
      const {nodeId}=await dbg.sendCommand('DOM.querySelector',{nodeId:root.nodeId,selector:'section.conv .conv-head .n1 > .tname-btn'});
      await dbg.sendCommand('CSS.enable');await dbg.sendCommand('CSS.forcePseudoState',{nodeId,forcedPseudoClasses:['focus','focus-visible']});forced=nodeId>0;}catch(e){forced=String(e);}
     try{state={focus:state,forced,check:await js('window.feedFixture.step("head-row-thread-focus-check")')};}catch(e){state={error:String(e)};}
     win.webContents.invalidate();await sleep(400);
     fs.writeFileSync(path.join(out,`${red?'before':'after'}-${platform}-${step}-focused.png`),(await win.webContents.capturePage()).toPNG());
     try{dbg.detach();}catch{}}
    r.actions.push({step,state});
    if(look){win.webContents.invalidate();await sleep(400);
     const rect=platform==='desktop'&&!HEAD_SHOTS[step]?await js(`(()=>{const b=document.querySelector('.feed-info')?.getBoundingClientRect();return b?{x:Math.round(b.left),y:Math.round(b.top),width:Math.round(b.width),height:Math.round(b.height)}:null})()`):null;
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
