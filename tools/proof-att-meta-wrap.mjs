// Session 0 muted offscreen Electron proof for narrow attachment metadata wrapping
// (desktop 1028x760 with Contact info open + after fullscreen Escape, 1080x760 with Contact info,
// 1180x760 with Contact info, 1280x800 wide, and Android 390x800).
// Session 0 only, muted, clipboard & network blocked, synthetic data + silent 1 s synthetic MP4 deleted after run.
//   HUBCHAT_RENDERER_OUT=<own output folder> HUBCHAT_DEPENDENCY_ROOT=... HUBCHAT_DOM_DEPENDENCY_ROOT=...
//   node tools/proof-att-meta-wrap.mjs [repo]
import fs from 'node:fs';
import path from 'node:path';
import { createRequire } from 'node:module';
import { spawnSync, execFileSync } from 'node:child_process';

const repo = path.resolve(process.argv[2] || process.cwd());
const out = path.resolve(process.env.HUBCHAT_RENDERER_OUT || '');
if (!out) throw Error('HUBCHAT_RENDERER_OUT is required');
const sid = Number(execFileSync('powershell.exe', ['-NoProfile', '-Command', '(Get-Process -Id ' + process.pid + ').SessionId'], { encoding: 'utf8' }).trim());
if (sid !== 0) throw Error('Session 0 only (this runs in session ' + sid + ')');

const deps = createRequire(path.join(process.env.HUBCHAT_DEPENDENCY_ROOT, 'package.json'));
const dom = createRequire(path.join(process.env.HUBCHAT_DOM_DEPENDENCY_ROOT, 'package.json'));
fs.mkdirSync(out, { recursive: true });

// Tiny silent synthetic MP4 (no audio track) so <video> loads a real first frame with 640x360 dimensions.
const clipPath = path.join(out, 'clip.mp4');
const ffCandidates = [process.env.FFMPEG, 'ffmpeg', 'C:/ffmpeg/bin/ffmpeg.exe'].filter(Boolean);
let madeClip = false;
for (const ff of ffCandidates) {
  const p = spawnSync(ff, [
    '-hide_banner', '-loglevel', 'error', '-y',
    '-f', 'lavfi', '-i', 'testsrc2=size=640x360:rate=10', '-t', '1', '-an',
    '-c:v', 'libx264', '-pix_fmt', 'yuv420p', '-movflags', '+faststart', clipPath,
  ], { encoding: 'utf8', windowsHide: true, timeout: 30000 });
  if (p.status === 0 && fs.existsSync(clipPath) && fs.statSync(clipPath).size > 0) {
    madeClip = true;
    break;
  }
}
if (!madeClip) throw Error('ffmpeg could not build silent synthetic clip.mp4');

try {
  await dom('esbuild').build({
    entryPoints: [path.join(repo, 'tools/att-meta-wrap-entry.tsx')],
    outfile: path.join(out, 'entry.js'),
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
  fs.writeFileSync(path.join(out, platform + '.css'), names.map((n) => fs.readFileSync(path.join(repo, 'src/styles', n), 'utf8')).join('\n'));
  const own = fs.existsSync(path.join(out, 'entry.css')) ? '<link rel="stylesheet" href="entry.css">' : '';
  fs.writeFileSync(
    path.join(out, platform + '.html'),
    `<!doctype html><html class="theme-dark" data-platform="${platform}"><head><meta charset="utf-8"><link rel="stylesheet" href="${platform}.css">${own}</head><body style="margin:0"><div id="root" style="height:100vh;display:flex;flex-direction:column"></div><script>window.addEventListener('error',e=>window.attMetaError=e.message);</script><script src="entry.js"></script></body></html>`,
  );
}

const VIEWS = {
  'desktop-1028-info': { platform: 'desktop', w: 1028, h: 760, info: '1', escapeTest: true },
  'desktop-1080-info': { platform: 'desktop', w: 1080, h: 760, info: '1', escapeTest: false },
  'desktop-1180-info': { platform: 'desktop', w: 1180, h: 760, info: '1', escapeTest: false },
  'desktop-1280':      { platform: 'desktop', w: 1280, h: 800, info: '0', escapeTest: false },
  'android-390':       { platform: 'android', w: 390,  h: 800, info: '0', escapeTest: false },
};

fs.writeFileSync(path.join(out, 'electron.cjs'), `const fs=require('node:fs'),path=require('node:path'),{execFileSync}=require('node:child_process');
const {app,BrowserWindow,session,protocol}=require('electron');
const out=${JSON.stringify(out)},clipPath=${JSON.stringify(clipPath)},VIEWS=${JSON.stringify(VIEWS)};
protocol.registerSchemesAsPrivileged([{scheme:'hcmedia',privileges:{standard:true,secure:true,stream:true,supportFetchAPI:true}}]);
const sleep=(ms)=>new Promise(r=>setTimeout(r,ms));
const sessionOf=(pid)=>{try{return Number(execFileSync('powershell',['-NoProfile','-NonInteractive','-Command','(Get-Process -Id '+pid+').SessionId'],{encoding:'utf8',windowsHide:true}).trim());}catch{return null;}};
app.commandLine.appendSwitch('mute-audio');
app.commandLine.appendSwitch('force-device-scale-factor','1');
app.disableHardwareAcceleration();
app.setPath('userData',path.join(out,'user-data'));
app.on('window-all-closed',()=>{});
const clipData=fs.readFileSync(clipPath);
function answer(req){
  const total=clipData.length,range=req.headers.get('range');
  const m=/^bytes=(\\d*)-(\\d*)/i.exec(range||'bytes=0-');
  let start=0,end=total-1;
  if(m&&m[1]!==''){start=+m[1];if(m[2]!=='')end=Math.min(+m[2],total-1);}else if(m&&m[2]!==''){start=Math.max(0,total-+m[2]);}
  if(start>=total)return new Response(null,{status:416,headers:{'Content-Range':'bytes */'+total}});
  const slice=clipData.subarray(start,end+1);
  return new Response(slice,{status:206,headers:{'Content-Type':'video/mp4','Content-Range':'bytes '+start+'-'+end+'/'+total,'Content-Length':String(slice.length),'Accept-Ranges':'bytes','Cache-Control':'no-store'}});
}
app.whenReady().then(async()=>{
  const s=session.defaultSession;
  s.setPermissionRequestHandler((_w,p,cb)=>cb(p==='fullscreen'));
  s.setPermissionCheckHandler((_w,p)=>p==='fullscreen');
  s.webRequest.onBeforeRequest({urls:['http://*/*','https://*/*','ws://*/*','wss://*/*']},(_,cb)=>cb({cancel:true}));
  s.protocol.handle('hcmedia',answer);
  const results=[],shots={},failed=[];
  try{
    for(const [view,cfg] of Object.entries(VIEWS)){
      const win=new BrowserWindow({show:true,width:cfg.w,height:cfg.h,useContentSize:true,frame:false,enableLargerThanScreen:true,webPreferences:{backgroundThrottling:false,offscreen:true}});
      win.setContentSize(cfg.w,cfg.h);
      win.webContents.setAudioMuted(true);
      const js=(code,gesture=false)=>win.webContents.executeJavaScript(code,gesture);
      await win.loadFile(path.join(out,cfg.platform+'.html'),{query:{platform:cfg.platform,info:cfg.info}});
      await js(\`(async()=>{const d=performance.now()+20000;while(!window.attMetaFixture){if(window.attMetaError)throw Error(window.attMetaError);if(performance.now()>d)throw Error('fixture timeout');await new Promise(r=>setTimeout(r,20));}})()\`);
      const viewport=await js('[innerWidth,innerHeight]');
      const initial=await js('window.attMetaFixture.measure("initial")');
      win.webContents.invalidate();await sleep(300);
      const img=await win.webContents.capturePage();
      fs.writeFileSync(path.join(out,view+'.png'),img.toPNG());
      shots[view]=img.getSize();
      const viewChecks=[...initial.checks];
      let escaped=null;
      if(cfg.escapeTest){
        await js(\`(document.querySelector('.att-media[data-att="vid"] video')?.requestFullscreen()??Promise.reject()).then(()=>true,()=>false)\`,true);
        let entered=false;
        for(let i=0;i<30&&!(entered=await js('!!document.fullscreenElement'));i++)await sleep(80);
        const fsRect=entered?await js(\`(()=>{const r=document.fullscreenElement.getBoundingClientRect();return {w:Math.round(r.width),h:Math.round(r.height),vw:innerWidth,vh:innerHeight};})()\`):null;
        viewChecks.push({name:'escape: fullscreen video fills the full viewport (not clipped by container-type)',ok:entered&&!!fsRect&&fsRect.w>=fsRect.vw-2&&fsRect.h>=fsRect.vh-2&&fsRect.w>=800,detail:{entered,fsRect,cfg}});
        win.webContents.sendInputEvent({type:'keyDown',keyCode:'Escape'});
        win.webContents.sendInputEvent({type:'keyUp',keyCode:'Escape'});
        let left=false;
        for(let i=0;i<30&&!(left=await js('!document.fullscreenElement'));i++)await sleep(80);
        await sleep(300);
        viewChecks.push({name:'escape: entered and left fullscreen cleanly',ok:entered&&left,detail:{entered,left}});
        escaped=await js('window.attMetaFixture.measure("after-escape")');
        viewChecks.push(...escaped.checks);
        win.webContents.invalidate();await sleep(300);
        const img2=await win.webContents.capturePage();
        fs.writeFileSync(path.join(out,view+'-escaped.png'),img2.toPNG());
        shots[view+'-escaped']=img2.getSize();
      }
      const sess={main:sessionOf(process.pid),renderer:sessionOf(win.webContents.getOSProcessId())};
      if(sess.main!==0||sess.renderer!==0)failed.push(view+': not Session 0 '+JSON.stringify(sess));
      if(viewport[0]!==cfg.w||viewport[1]!==cfg.h)failed.push(view+': viewport '+viewport.join('x')+' != '+cfg.w+'x'+cfg.h);
      for(const c of viewChecks)if(!c.ok)failed.push(view+': '+c.name);
      results.push({view,platform:cfg.platform,viewport,session:sess,cards:initial.cards,escapedCards:escaped?.cards??null,checks:viewChecks});
      win.destroy();
    }
    fs.writeFileSync(path.join(out,'result.json'),JSON.stringify({passed:failed.length===0,session:${sid},muted:true,clipboardBlocked:true,shots,failed,results},null,2));
    console.log(JSON.stringify({passed:failed.length===0,failedCount:failed.length,failed},null,1));
    app.exit(failed.length?1:0);
  }catch(e){console.error(e.stack);app.exit(2);}
});`);

const env = { ...process.env };
delete env.ELECTRON_RUN_AS_NODE;
delete env.NODE_OPTIONS;
let p;
try {
  p = spawnSync(dom('electron'), [path.join(out, 'electron.cjs')], { env, encoding: 'utf8', windowsHide: true, timeout: 120000, maxBuffer: 4e6 });
  fs.writeFileSync(path.join(out, 'electron.log'), (p.stdout || '') + (p.stderr || '') + (p.error ? String(p.error) : ''));
  console.log(JSON.stringify({ status: p.status, signal: p.signal }));
  console.log(((p.stdout || '') + (p.stderr || '')).slice(-4000));
} finally {
  fs.rmSync(clipPath, { force: true });
  fs.rmSync(path.join(out, 'user-data'), { recursive: true, force: true });
}
let verdict = null;
try { verdict = JSON.parse(fs.readFileSync(path.join(out, 'result.json'), 'utf8')); } catch {}
const complete = !!verdict && verdict.results.length === Object.keys(VIEWS).length;
console.log(JSON.stringify({ complete, passed: verdict?.passed ?? false, failedCount: verdict?.failed?.length ?? null }));
process.exitCode = !complete ? 2 : (p?.status ?? 2);
