// Session 0 muted offscreen capture proof that a message's Info tab links every reply to it and each link jumps to
// its reply (docket hubchat-message-info-tab-link-to-every-message-t): desktop 1280x800, android 412x800.
// Session 0 only, muted, network and every permission (clipboard included) refused, synthetic data only.
// HUBCHAT_RENDERER_OUT=<own output folder> HUBCHAT_DEPENDENCY_ROOT / HUBCHAT_DOM_DEPENDENCY_ROOT=<checkouts>
// node tools/proof-info-replies.mjs (in a kernel Job). Verdict: result.json "failed" (empty = pass).
import fs from 'node:fs';
import path from 'node:path';
import { createRequire } from 'node:module';
import { spawnSync, execFileSync } from 'node:child_process';

const repo = process.cwd();
const out = process.env.HUBCHAT_RENDERER_OUT;
if (!out) throw Error('HUBCHAT_RENDERER_OUT is required');
const sid = Number(execFileSync('powershell.exe', ['-NoProfile', '-Command', '(Get-Process -Id ' + process.pid + ').SessionId'], { encoding: 'utf8' }).trim());
if (sid !== 0) throw Error('Session 0 only (this runs in session ' + sid + ')');

const deps = createRequire(path.join(process.env.HUBCHAT_DEPENDENCY_ROOT, 'package.json'));
const dom = createRequire(path.join(process.env.HUBCHAT_DOM_DEPENDENCY_ROOT, 'package.json'));
fs.mkdirSync(out, { recursive: true });

try {
  await dom('esbuild').build({
    entryPoints: [repo + '/tools/info-replies-entry.tsx'],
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
    `<!doctype html><html class="theme-dark" data-platform="${platform}"><head><meta charset="utf-8"><link rel="stylesheet" href="${platform}.css"></head><body style="margin:0"><div id="root" style="height:100vh;display:flex;flex-direction:column"></div><script>window.addEventListener('error',e=>window.infoRepliesError=e.message);</script><script src="entry.js"></script></body></html>`,
  );
}

const VIEWS = { desktop: [1280, 800], android: [412, 800] };
fs.writeFileSync(out + '/electron.cjs', `const fs=require('node:fs'),path=require('node:path');
const {app,BrowserWindow,session}=require('electron');
const out=${JSON.stringify(out)},VIEWS=${JSON.stringify(VIEWS)};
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
  for(const view of Object.keys(VIEWS)){
   const platform=view.startsWith('desktop')?'desktop':'android';
   const [w,h]=VIEWS[view];
   const win=new BrowserWindow({show:true,width:w,height:h,useContentSize:true,frame:false,enableLargerThanScreen:true,webPreferences:{backgroundThrottling:false,offscreen:true}});
   win.setContentSize(w,h);
   win.webContents.setAudioMuted(true);
   win.webContents.on('console-message',(_e,_l,m)=>console.log(view+' page:',m));
   await win.loadFile(path.join(out,platform+'.html'),{query:{platform}});
   const r=await win.webContents.executeJavaScript(\`(async()=>{
     const deadline=performance.now()+20000;
     while(!window.infoRepliesReady){
       if(window.infoRepliesError)throw Error(window.infoRepliesError);
       if(performance.now()>deadline)throw Error('fixture did not finish');
       await new Promise(r=>setTimeout(r,20));
     }
     return {...window.infoRepliesReady,viewport:[innerWidth,innerHeight]};
   })()\`);
   r.view=view;
   win.webContents.invalidate();await sleep(400);
   const img=await win.webContents.capturePage();const size=img.getSize();
   fs.writeFileSync(path.join(out,view+'.png'),img.toPNG());
   shots[view]={size,expected:{width:w,height:h}};
   if(size.width!==w||size.height!==h)failed.push(view+': screenshot is '+size.width+'x'+size.height+', not '+w+'x'+h);
   if(r.viewport[0]!==w||r.viewport[1]!==h)failed.push(view+': viewport is '+r.viewport.join('x')+', not '+w+'x'+h);
   const post=await win.webContents.executeJavaScript('window.infoRepliesAfter()');
   r.checks=[...r.checks,...post];
   results.push(r);
   failed.push(...r.checks.filter(c=>!c.ok).map(c=>view+': '+c.name));
   win.destroy();
  }
  fs.writeFileSync(path.join(out,'result.json'),JSON.stringify({session:${sid},muted:true,clipboardBlocked:true,shots,results,failed},null,2));
  console.log(JSON.stringify({failed}));
  app.exit(failed.length?1:0);
 } catch(e){console.error(e.stack);app.exit(2);}
});`);

const env = { ...process.env };
delete env.ELECTRON_RUN_AS_NODE;
const p = spawnSync(dom('electron'), [out + '/electron.cjs'], { env, encoding: 'utf8', windowsHide: true, timeout: 90000, maxBuffer: 4e6 });
fs.writeFileSync(out + '/electron.log', (p.stdout || '') + (p.stderr || '') + (p.error ? String(p.error) : ''));
console.log(JSON.stringify({ status: p.status, signal: p.signal }));
console.log((p.stdout + p.stderr).slice(-4000));
let verdict = null;
try { verdict = JSON.parse(fs.readFileSync(out + '/result.json', 'utf8')); } catch {}
const complete = !!verdict && verdict.results.length === Object.keys(VIEWS).length && Object.keys(VIEWS).every((k) => verdict.shots[k] && fs.existsSync(out + '/' + k + '.png'));
console.log(JSON.stringify({ complete, failed: verdict?.failed ?? null }));
process.exitCode = !complete ? 2 : (p.status ?? 2);
