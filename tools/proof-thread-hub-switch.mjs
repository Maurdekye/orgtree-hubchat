// Session 0 muted offscreen capture proof of automatic thread hub switch UI
// (docket threads-switching-a-thread-s-pinned-hub-moves-th):
// desktop 1280x800 + android 412x800, capturing BOTH the "Move to <hub>" banner AND the HubPicker.
// Session 0 only, muted, network and every permission (clipboard included) refused, synthetic data only.
// HUBCHAT_THREAD_SWITCH_OUT=<own output folder> HUBCHAT_DEPENDENCY_ROOT / HUBCHAT_DOM_DEPENDENCY_ROOT=<checkouts>
// HUBCHAT_PROOF_PHASE=red|green node tools/proof-thread-hub-switch.mjs (in a kernel Job)
import fs from 'node:fs';
import path from 'node:path';
import { createRequire } from 'node:module';
import { spawnSync, execFileSync } from 'node:child_process';

const repo = process.cwd();
const out = process.env.HUBCHAT_THREAD_SWITCH_OUT;
if (!out) throw Error('HUBCHAT_THREAD_SWITCH_OUT is required');
const sid = Number(execFileSync('powershell.exe', ['-NoProfile', '-Command', '(Get-Process -Id ' + process.pid + ').SessionId'], { encoding: 'utf8' }).trim());
if (sid !== 0) throw Error('Session 0 only (this runs in session ' + sid + ')');

const deps = createRequire(path.join(process.env.HUBCHAT_DEPENDENCY_ROOT, 'package.json'));
const dom = createRequire(path.join(process.env.HUBCHAT_DOM_DEPENDENCY_ROOT, 'package.json'));
fs.mkdirSync(out, { recursive: true });

try {
  await dom('esbuild').build({
    entryPoints: [repo + '/tools/thread-hub-switch-entry.tsx'],
    outfile: out + '/entry.js',
    bundle: true,
    platform: 'browser',
    format: 'iife',
    jsx: 'automatic',
    define: { 'process.env.NODE_ENV': '"production"' },
    loader: { '.md': 'text', '.svg': 'text', '.png': 'dataurl', '.woff2': 'file', '.woff': 'file', '.ttf': 'file' },
    plugins: [{
      name: 'existing-dependencies',
      setup(b) {
        b.onResolve({ filter: /^[^./][^:]*/ }, (a) => {
          if (a.kind === 'url-token') return undefined;
          const n = a.path === 'qrcode' ? 'qrcode/lib/browser.js' : a.path;
          try { return { path: deps.resolve(n) }; } catch { return { path: dom.resolve(n) }; }
        });
      },
    }],
  });
} finally {
  dom('esbuild').stop();
}

for (const platform of ['desktop', 'android']) {
  const names = ['tokens.css', 'base.css', 'app.css', ...(platform === 'desktop' ? ['desktop.css', 'app-desktop.css'] : ['mobile.css', 'app-mobile.css'])];
  fs.writeFileSync(out + '/' + platform + '.css', names.map((n) => fs.readFileSync(repo + '/src/styles/' + n, 'utf8')).join('\n'));
  fs.writeFileSync(
    out + '/' + platform + '.html',
    `<!doctype html><html class="theme-dark" data-platform="${platform}"><head><meta charset="utf-8"><link rel="stylesheet" href="${platform}.css"></head><body style="margin:0"><div id="root" style="height:100vh;display:flex;flex-direction:column"></div><script>window.addEventListener('error',e=>window.threadSwitchError=e.message);</script><script src="entry.js"></script></body></html>`,
  );
}

const SIZES = { desktop: [1280, 800], android: [412, 800] };
fs.writeFileSync(out + '/electron.cjs', `const fs=require('node:fs'),path=require('node:path');
const {app,BrowserWindow,session}=require('electron');
const out=${JSON.stringify(out)},SIZES=${JSON.stringify(SIZES)};
const sleep=(ms)=>new Promise(r=>setTimeout(r,ms));
app.commandLine.appendSwitch('mute-audio');app.commandLine.appendSwitch('force-device-scale-factor','1');app.disableHardwareAcceleration();app.setPath('userData',path.join(out,'user-data'));
app.on('window-all-closed',()=>{});
app.whenReady().then(async()=>{
 const s=session.defaultSession;
 s.setPermissionRequestHandler((_w,_p,cb)=>cb(false));
 s.setPermissionCheckHandler(()=>false);
 s.webRequest.onBeforeRequest({urls:['http://*/*','https://*/*','ws://*/*','wss://*/*']},(_,cb)=>cb({cancel:true}));
 const results=[],shots={},failed=[];
 try {
  for(const platform of ['desktop','android']){
   const [w,h]=SIZES[platform];
   const win=new BrowserWindow({show:true,width:w,height:h,useContentSize:true,frame:false,enableLargerThanScreen:true,webPreferences:{backgroundThrottling:false,offscreen:true}});
   win.setContentSize(w,h);
   win.webContents.setAudioMuted(true);
   win.webContents.on('console-message',(_e,_l,m)=>console.log(platform+' page:',m));
   await win.loadFile(path.join(out,platform+'.html'),{query:{platform}});
   const r=await win.webContents.executeJavaScript(\`(async()=>{
     const deadline=performance.now()+20000;
     while(!window.threadSwitchReady){
       if(window.threadSwitchError)throw Error(window.threadSwitchError);
       if(performance.now()>deadline)throw Error('fixture did not finish');
       await new Promise(r=>setTimeout(r,20));
     }
     return {...window.threadSwitchReady,viewport:[innerWidth,innerHeight]};
   })()\`);
   win.webContents.invalidate();await sleep(350);
   const img1=await win.webContents.capturePage();const sz1=img1.getSize();
   fs.writeFileSync(path.join(out,platform+'-banner.png'),img1.toPNG());
   shots[platform+'-banner']={size:sz1,expected:{width:w,height:h}};
   if(sz1.width!==w||sz1.height!==h)failed.push(platform+'-banner: screenshot is '+sz1.width+'x'+sz1.height+', not '+w+'x'+h);
   if(r.viewport[0]!==w||r.viewport[1]!==h)failed.push(platform+': viewport is '+r.viewport.join('x')+', not '+w+'x'+h);

   const pickerChecks=await win.webContents.executeJavaScript('window.openPickerForCapture()');
   win.webContents.invalidate();await sleep(350);
   const img2=await win.webContents.capturePage();const sz2=img2.getSize();
   fs.writeFileSync(path.join(out,platform+'-picker.png'),img2.toPNG());
   shots[platform+'-picker']={size:sz2,expected:{width:w,height:h}};
   if(sz2.width!==w||sz2.height!==h)failed.push(platform+'-picker: screenshot is '+sz2.width+'x'+sz2.height+', not '+w+'x'+h);

   const postChecks=await win.webContents.executeJavaScript('window.verifyRemainingStates()');
   r.checks=[...r.checks,...pickerChecks,...postChecks];
   results.push(r);
   failed.push(...r.checks.filter(c=>!c.ok).map(c=>platform+': '+c.name));
   win.destroy();
  }
  fs.writeFileSync(path.join(out,'result.json'),JSON.stringify({session:${sid},muted:true,clipboardBlocked:true,shots,results,failed},null,2));
  console.log(JSON.stringify({failed,shots,results}));
  app.exit(failed.length?1:0);
 } catch(e){console.error(e.stack);app.exit(2);}
});`);

const env = { ...process.env };
delete env.ELECTRON_RUN_AS_NODE;
const p = spawnSync(dom('electron'), [out + '/electron.cjs'], { env, encoding: 'utf8', windowsHide: true, timeout: 60000, maxBuffer: 4e6 });
fs.writeFileSync(out + '/electron.log', (p.stdout || '') + (p.stderr || '') + (p.error ? String(p.error) : ''));
console.log(JSON.stringify({ phase: process.env.HUBCHAT_PROOF_PHASE || '', status: p.status, signal: p.signal }));
console.log((p.stdout + p.stderr).slice(-4000));
let verdict = null;
try { verdict = JSON.parse(fs.readFileSync(out + '/result.json', 'utf8')); } catch {}
const needed = ['desktop-banner', 'desktop-picker', 'android-banner', 'android-picker'];
const complete = !!verdict && verdict.results.length === 2 && needed.every((k) => verdict.shots[k] && fs.existsSync(out + '/' + k + '.png'));
console.log(JSON.stringify({ complete, failed: verdict?.failed ?? null }));
process.exitCode = !complete ? 2 : (p.status ?? 2);
