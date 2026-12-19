// Offscreen Electron for tools/proof-hubchips.mjs: each view loads the mounted fixture (tools/hubchips-entry.tsx), runs
// its steps and captures. No input, no media, no network: http(s) is blocked and every permission denied. Muted, no
// clipboard. Records the Windows session of this process and of each renderer. HUBCHAT_PROOF_PHASE=red: the checks
// marked red must all fail (the source before the collapse); the others are reported as they come out.
const fs=require('node:fs'),path=require('node:path'),{execFileSync}=require('node:child_process');const{app,BrowserWindow,session}=require('electron');
const out=process.env.HUBCHAT_RENDERER_OUT,red=process.env.HUBCHAT_PROOF_PHASE==='red';
app.commandLine.appendSwitch('mute-audio');app.disableHardwareAcceleration();app.setPath('userData',path.join(out,'user-data'));
app.on('window-all-closed',()=>{});
const sessionOf=pid=>{try{return Number(execFileSync('powershell',['-NoProfile','-NonInteractive','-Command',`(Get-Process -Id ${pid}).SessionId`],{encoding:'utf8',windowsHide:true}).trim());}catch{return null;}};
const sleep=ms=>new Promise(r=>setTimeout(r,ms));
const views=[
 {platform:'desktop',width:760,script:[['step','layout'],['shot','desktop-760'],['step','hover'],['shot','desktop-760-hover'],['step','unhover'],['step','bottom'],['shot','desktop-760-bottom'],['step','unbottom']]},
 {platform:'android',width:360,script:[['step','layout'],['shot','android-360'],['step','tap'],['shot','android-360-sheet'],['step','untap'],['step','back']]},
 {platform:'android',width:320,script:[['step','layout'],['shot','android-320']]},
];
app.whenReady().then(async()=>{
 const s=session.defaultSession;
 s.setPermissionRequestHandler((_w,_p,cb)=>cb(false));s.setPermissionCheckHandler(()=>false);
 s.webRequest.onBeforeRequest({urls:['http://*/*','https://*/*']},(_,cb)=>cb({cancel:true}));
 const results=[];let win;
 try{
  for(const v of views){
   win=new BrowserWindow({show:true,width:v.width,height:720,useContentSize:true,webPreferences:{backgroundThrottling:false,offscreen:true}});
   win.webContents.setAudioMuted(true);
   const consoleLines=[];win.webContents.on('console-message',(_e,level,message)=>{if(level>=2)consoleLines.push(message);});
   await win.loadFile(path.join(out,v.platform+'.html'),{query:{platform:v.platform}});
   const js=code=>win.webContents.executeJavaScript(code);
   await js(`(async()=>{const d=performance.now()+25000;while(!window.hubchipsFixture){if(window.hubchipsFixtureError)throw Error(window.hubchipsFixtureError);if(performance.now()>d)throw Error('No fixture');await new Promise(r=>setTimeout(r,20));}})()`);
   const r={platform:v.platform,width:v.width,innerWidth:await js('innerWidth'),actions:[]};
   for(const [act,arg] of v.script){
    if(act==='step')r.actions.push({step:arg,state:await js(`window.hubchipsFixture.step(${JSON.stringify(arg)})`)});
    else{win.webContents.invalidate();await sleep(350);fs.writeFileSync(path.join(out,(red?'before-':'after-')+arg+'.png'),(await win.webContents.capturePage()).toPNG());}
   }
   r.checks=await js('window.hubchipsFixture.checks');r.console=consoleLines;
   r.session={main:sessionOf(process.pid),renderer:sessionOf(win.webContents.getOSProcessId())};
   r.failed=r.checks.filter(c=>!c.ok).map(c=>c.name);
   const redOnes=r.checks.filter(c=>c.red);
   r.verdict=red?redOnes.length>0&&redOnes.every(c=>!c.ok):r.failed.length===0;
   results.push(r);win.destroy();win=null;
  }
  const passed=results.every(r=>r.verdict&&r.session.renderer===0&&r.session.main===0);
  fs.writeFileSync(path.join(out,'result.json'),JSON.stringify({passed,phase:red?'red':'green',results},null,2));
  console.log(JSON.stringify({passed,phase:red?'red':'green',results:results.map(r=>({platform:r.platform,width:r.width,innerWidth:r.innerWidth,verdict:r.verdict,session:r.session,checks:r.checks.length,failed:r.failed,console:r.console}))},null,1));
  app.exit(passed?0:1);
 }catch(e){if(win&&!win.isDestroyed())win.destroy();console.error(e.stack);app.exit(2);}
});
