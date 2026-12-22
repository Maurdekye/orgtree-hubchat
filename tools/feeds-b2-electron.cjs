// Offscreen Electron for tools/proof-feeds-b2.mjs: each view loads the mounted fixture (tools/feeds-b2-entry.tsx),
// collects its checks, and (green) captures it, in dark and light. Muted, every permission (clipboard included)
// denied, http(s) blocked, input only to these offscreen windows. Records the Windows session of this process and of
// each renderer (both must be Session 0). chip-focus's forced focus state (DevTools) applies to that offscreen window only. HUBCHAT_PROOF_PHASE=red expects exactly the failures listed for the source
// before the piece under test (HUBCHAT_PROOF_RED names which list).
const fs=require('node:fs'),path=require('node:path'),{execFileSync}=require('node:child_process');const{app,BrowserWindow,session}=require('electron');
const out=process.env.HUBCHAT_RENDERER_OUT,red=process.env.HUBCHAT_PROOF_PHASE==='red',redSet=process.env.HUBCHAT_PROOF_RED||'';
const only=(process.env.HUBCHAT_PROOF_VIEWS||'').split(',').filter(Boolean);
app.commandLine.appendSwitch('mute-audio');app.disableHardwareAcceleration();app.setPath('userData',path.join(out,'user-data'));
app.on('window-all-closed',()=>{});
const sessionOf=pid=>{try{return Number(execFileSync('powershell',['-NoProfile','-NonInteractive','-Command',`(Get-Process -Id ${pid}).SessionId`],{encoding:'utf8',windowsHide:true}).trim());}catch{return null;}};
// [platform, view, extra query]
const all=[['desktop','dir-pic',''],['android','dir-pic',''],['desktop','dir-pic-long','long=1'],['desktop','dir-pic-fail','fail=1'],['desktop','newchat-pic','q=Design'],['android','newchat-pic','q=Design'],['desktop','chip-unlisted',''],['android','chip-unlisted',''],['desktop','composer-pic',''],['android','composer-pic',''],['desktop','dir-feeds',''],['android','dir-feeds',''],['desktop','dir-nofeeds','onehub=1'],['desktop','dir-twin','twin=1'],['desktop','dir-unanswered','unanswered=1'],['desktop','dir-all',''],['desktop','chip',''],['desktop','chip-picture',''],['android','chip-picture',''],['desktop','chip-menu',''],['desktop','chip-pending','hold=1'],['desktop','chip-focus',''],['desktop','previews',''],['android','chip-tap',''],
 ['desktop','list',''],['desktop','list-remove',''],['desktop','rows',''],['desktop','rail',''],['android','list',''],
 ['desktop','newchat',''],['desktop','newchat-taken','q=design'],['desktop','newchat-one','onehub=1'],['android','newchat',''],
 ['desktop','newchat-step',''],['desktop','newchat-step-one','onehub=1'],['android','newchat-step',''],['desktop','newchat-found','q=design'],['android','newchat-found','q=design'],
 ['desktop','composer',''],['android','composer',''],['desktop','pending',''],['android','pending','']];
const views=only.length?all.filter(([p,v])=>only.includes(p+'/'+v)):all;
// What the source before each piece fails, view by view (and nothing else).
const DIRRED=["a Feeds chip follows the kinds, after Systems","Feeds lists the feeds on your hubs and no contacts","one feed search for the visit, with nothing typed (each hub's list once)","the header counts feeds","a feed's row: its hexagon with its picture, its state badge when in your list, #slug and the hub","the hub filter narrows the feeds, asking nothing more","the search matches a feed's name or slug, one search per typed pause","a click opens the feed, inspected, as elsewhere"];
// K68 (a feed that isn't in your list shows its picture): before it, such a feed never asks and shows its initials
const K68RED={
  'desktop/dir-pic':["the Directory: a feed that isn't in your list shows its picture","asked once each, by the hub's picture_at","rows mounted again ask nothing more for pictures already shown"],
  'desktop/dir-pic-long':["a long list asks only for the rows on screen","more as the list scrolls, only for the rows on screen"],
  'desktop/dir-pic-fail':["a request that fails leaves the initials","it isn't repeated while the row stays mounted","it is tried again when the row is mounted anew"],
  'desktop/newchat-pic':["New chat: a found feed that isn't in your list shows its picture","asked once, by its picture_at"],
  'desktop/chip-unlisted':["a chip of a feed that isn't in your list shows its picture","a chip far up the timeline asks nothing","scrolled to, it asks once and shows its picture"],
};
K68RED['android/dir-pic']=K68RED['desktop/dir-pic'];K68RED['android/newchat-pic']=K68RED['desktop/newchat-pic'];K68RED['android/chip-unlisted']=K68RED['desktop/chip-unlisted'];
// K68 round 2 (the lead, 18:17Z): the composer's mention list, the fourth surface. Predicted at cefd17c
const K68MRED={
  'desktop/composer-pic':["the mention list: a found feed that isn't in your list shows its picture","the mention list: asked once, by its picture_at","the mention list: typing on asks nothing more"],
};
K68MRED['android/composer-pic']=K68MRED['desktop/composer-pic'];
const expectedRed={
 k68:K68RED,
 k68m:K68MRED,
 // the dwell, shown red with ON_SCREEN_MS = 0 on a commit that is on no branch (the rows seen in the middle ask, so
 // the later asks aren't only the bottom's either)
 dwell:{'desktop/dir-pic-long':["a row on screen for a moment (two frames) asks nothing","more as the list scrolls, only for the rows on screen"]},
 // the lead's round 2 on the Directory (mae773b875807): the header's total, narrowing at once, hub ids, a hub that
 // didn't answer. Predicted at 074b9b3
 dir2:{
  'desktop/dir-feeds':["the header keeps the visit's total while typing","typing narrows at once, by any part of a name"],
  'android/dir-feeds':["the header keeps the visit's total while typing","typing narrows at once, by any part of a name"],
  'desktop/dir-twin':["a hub chip filters by the hub, whichever of its addresses"],
  'desktop/dir-unanswered':["a hub that didn't answer says so in the Feeds list, as New chat does"],
 },
 // the Directory's Feeds filter (the user's request 2026-12-19 14:15:55Z): before it, there is no Feeds chip and All
 // has no feeds. Predicted at the chip fix
 dir:{
  'desktop/dir-feeds':DIRRED,
  'android/dir-feeds':DIRRED,
  'desktop/dir-nofeeds':["a hub without feeds adds nothing and says nothing"],
  'desktop/dir-all':["All has a Feeds section after the people","a search under All finds feeds too"],
 },
 // the user's alpha.5 report (2026-12-19): the chip draws what the core answered first (no picture, the old name),
 // not the feed the list holds. Predicted at c591a7d
 pic:{
  'desktop/chip-picture':[
   "a mention of a feed with a picture draws the picture in its hexagon",
   "after the feed is renamed, the chip already on screen shows the new name",
   "the chip shows the name the list holds, not an earlier answer",
  ],
  'android/chip-picture':[
   "a mention of a feed with a picture draws the picture in its hexagon",
   "after the feed is renamed, the chip already on screen shows the new name",
   "the chip shows the name the list holds, not an earlier answer",
  ],
 },
 // K60 before its fix (the list adds no pending row, and its menu offers Remove from list): predicted; the mock's
 // list of a feed whose first post waits is the core seat's (2b95b72) and already holds, as does Android's missing row
 k60:{
  'desktop/pending':[
   "K60: its right-click menu has Open and Copy mention only, no separator",
   "K60: open the feed again through New chat and its row is back, first and selected",
   "K60: the list's first row is the new feed, selected, with its name, the hexagon and No posts yet",
  ],
 },
 // before the chip's React part (FeedMention.tsx): md() writes the chip's link, nothing draws it or opens it. Observed at
 // 69a702f (+ edd17c2 d7fc2a3 for the runner). The selection check passes there: nothing hides the token yet
 chip:{
  'desktop/chip':[
   "a bare @feed:<slug> resolves on the message's hub and shows as a chip",
   "a feed that doesn't exist: muted, the grey dot, the reason on hover",
   "a feed that opens shows its display name in a chip with its hexagon's letters",
   "a feed with no display name shows #slug, letters from the slug",
   "a sent message's mention is a chip too",
   "an ambiguous hub part says so on hover",
   "clicking a chip opens the feed inspected, never subscribed",
   "one feedRefs request for the message's chips, each with the hub that carried it",
   "the chip has pointed ends (a hexagonal clip) and the feed tint",
   "the chip scales with the text: 1.6 times its font size high",
   "the hover: #slug, via the hub, Open feed",
   "the small avatar is the list's hexagon",
   "the token stays the link's text, out of sight",
  ],
  'desktop/chip-menu':[
   "on a chip that can't open, Open feed is off and Copy mention stays",
   "right-click on a chip offers Open feed and Copy mention",
  ],
  'desktop/chip-pending':[
   "then becomes its chip",
  ],
  'android/chip-tap':[
   "a feed chip shows on the phone",
   "tapping a chip that can't open says why once",
  ],
 },
 // before the list rows (ChatList.tsx feed rows, the Feeds filter chip, the remove confirm): observed at 97f2d70
 // (+ edd17c2 d7fc2a3)
 list:{
  'desktop/list':[
   "a Feeds filter chip beside the kind filters",
   "a feed row's menu: Open, Copy mention, Remove from list",
   "a feed's avatar is the hexagon at the list's size, with its initials",
   "a picture is cropped to the hexagon",
   "a subscribed feed: the bell on a solid disc",
   "an inspected feed: the crossed bell in a hollow ring",
   "both badges are neutral greys, never the accent",
   "feeds are rows among the contacts, by their sort time: the subscribed feed's newest post on top, the inspected feed where you left it",
   "initials from the slug when there is no display name",
   "the Feeds filter shows only feeds",
   "the badge sits outside the hexagon, at the lower right",
   "the last post as sender: text",
   "the name, else #slug",
   "the subscribed feed's unread count",
   "your own post of files: You: 2 files",
  ],
  'desktop/list-remove':[
   "removing a subscribed feed asks first, because it also unsubscribes",
   "removing an inspected feed asks nothing",
  ],
  'desktop/rows':[
   "a click or Enter on a feed row opens the feed through onOpenFeed, never onOpen",
  ],
  'desktop/rail':[
   "an inspected feed in the collapsed list: the crossed bell, no count",
   "the collapsed list shows a feed as its hexagon with its badge and unread count",
  ],
  'android/list':[
   "a Feeds filter chip beside the kind filters",
   "a feed's avatar is the hexagon at the list's size, with its initials",
   "a picture is cropped to the hexagon",
   "a subscribed feed: the bell on a solid disc",
   "an inspected feed: the crossed bell in a hollow ring",
   "both badges are neutral greys, never the accent",
   "feeds are rows among the contacts, by their sort time: the subscribed feed's newest post on top, the inspected feed where you left it",
   "initials from the slug when there is no display name",
   "the Feeds filter shows only feeds",
   "the badge sits outside the hexagon, at the lower right",
   "the last post as sender: text",
   "the name, else #slug",
   "the subscribed feed's unread count",
   "your own post of files: You: 2 files",
  ],
 },
 // before New chat's feed part (NewChat.tsx): observed at fe59266 (+ edd17c2 d7fc2a3)
 newchat:{
  'desktop/newchat':[
   "Create looks the slug up on the chosen hub, then opens the empty feed there, with the typed name, and nothing is posted",
   "Create opens the create step",
   "New chat lists the feeds found under their own heading",
   "a slug no feed has gives one Create #slug… entry",
   "choosing another hub changes the warning line",
   "several hubs with feeds: a Hub dropdown of exactly those, set to the first",
   "the name field holds what was typed, with the slug under it",
   "the warning line names the chosen hub",
  ],
  'desktop/newchat-taken':[
   "a typed slug a found feed has: no Create entry",
   "each feed found shows its #slug and its hub",
   "opening a found feed inspects it, never subscribes, never creates",
  ],
  'desktop/newchat-one':[
   "a slug that exists on the chosen hub: the step offers to open that feed instead",
   "one hub with feeds: a plain label, no dropdown",
  ],
  'android/newchat':[
   "Create looks the slug up on the chosen hub, then opens the empty feed there, with the typed name, and nothing is posted",
   "Create opens the create step",
   "New chat lists the feeds found under their own heading",
   "a slug no feed has gives one Create #slug… entry",
   "choosing another hub changes the warning line",
   "several hubs with feeds: a Hub dropdown of exactly those, set to the first",
   "the name field holds what was typed, with the slug under it",
   "the warning line names the chosen hub",
  ],
 },
 // the lead's follow-ups (m6911df84c2bd) before their fixes: predicted, replaced by the observed set after the red run
 followups:{
  'desktop/chip':[
   "a sent message's open chip shows its name in the feed tint, as a received one's",
   "only the messages with feed mentions listen for the core's answers",
   "the hover: #slug, via the hub, Open feed",
  ],
  'desktop/chip-focus':[
   "a focused chip: the focus ring follows its pointed outline, in the accent (an outline would be cut by the clip)",
  ],
  'desktop/previews':[
   "a reply's quote shows a feed mention as its name",
   "message info lists a reply with its feed mention as a name",
   "the reply banner shows a feed mention as its name",
   "the forward summary shows a feed mention as its name",
  ],
  'android/chip-tap':[
   "tapping a chip that can't open says why once, as a sentence",
  ],
  'desktop/list':[
   "a feed row's preview is flat text, as a chat row's: no Markdown source",
   "the last post as sender: text",
  ],
  'android/list':[
   "a feed row's preview is flat text, as a chat row's: no Markdown source",
   "the last post as sender: text",
  ],
  'desktop/list-remove':[
   "its Remove is the danger button, as Remove hub's",
  ],
  'desktop/newchat-one':[
   "Open it, when the feed doesn't open after all, says why",
  ],
 },
 // before the composer's feed list (Composer.tsx): observed at dca36c3 (+ edd17c2 d7fc2a3)
 composer:{
  'desktop/composer':[
   "# at a word's start opens the feed list",
   "@feed: narrows the list to feeds: your own first (next to the box), then the others on your hubs",
   "a feed in the list: its hexagon, its name, its mention",
   "a plain @ lists feeds among everything else",
   "picking it inserts the full @feed: mention",
  ],
  'android/composer':[
   "# at a word's start opens the feed list",
   "@feed: narrows the list to feeds: your own first (next to the box), then the others on your hubs",
   "a feed in the list: its hexagon, its name, its mention",
   "a plain @ lists feeds among everything else",
   "picking it inserts the full @feed: mention",
  ],
 },
};
const shots={'desktop/dir-pic':'desktop-dir-pic','android/dir-pic':'android-dir-pic','desktop/dir-pic-long':'desktop-dir-pic-long','desktop/newchat-pic':'desktop-newchat-pic','android/newchat-pic':'android-newchat-pic','desktop/chip-unlisted':'desktop-chip-unlisted','android/chip-unlisted':'android-chip-unlisted','desktop/composer-pic':'desktop-composer-pic','android/composer-pic':'android-composer-pic','desktop/dir-feeds':'desktop-dir-feeds','android/dir-feeds':'android-dir-feeds','desktop/dir-all':'desktop-dir-all','desktop/chip':'desktop-chip','desktop/chip-picture':'desktop-chip-picture','android/chip-picture':'android-chip-picture','desktop/chip-focus':'desktop-chip-focus','desktop/previews':'desktop-previews','desktop/newchat-step':'desktop-newchat-step','desktop/newchat-step-one':'desktop-newchat-step-one','android/newchat-step':'android-newchat-step','desktop/newchat-found':'desktop-newchat-found','android/newchat-found':'android-newchat-found','desktop/chip-menu':'desktop-chip-menu','android/chip-tap':'android-chip-tap','desktop/list':'desktop-list','desktop/list-remove':'desktop-list-remove','desktop/rail':'desktop-rail','android/list':'android-list','desktop/newchat-one':'desktop-newchat-taken','android/newchat':'android-newchat','desktop/composer':'desktop-composer','android/composer':'android-composer'};
app.whenReady().then(async()=>{
 session.defaultSession.setPermissionRequestHandler((_w,_p,cb)=>cb(false));session.defaultSession.setPermissionCheckHandler(()=>false);
 session.defaultSession.webRequest.onBeforeRequest({urls:['http://*/*','https://*/*']},(_,cb)=>cb({cancel:true}));
 const results=[];let win;
 try{
  for(const [platform,view,extra] of views){
   for(const theme of red?['dark']:['dark','light']){
    win=new BrowserWindow({show:false,width:platform==='desktop'?1000:390,height:690,webPreferences:{backgroundThrottling:false,offscreen:true}});
    win.webContents.setAudioMuted(true);
    const query={platform,view,theme};for(const kv of extra.split('&').filter(Boolean)){const [k,v]=kv.split('=');query[k]=v;}
    await win.loadFile(path.join(out,platform+'.html'),{query});
    // a view that asks for a forced focus state (chip-focus): DevTools forces :focus and :focus-visible on its marked element,
    // in this offscreen window only (it never holds the OS focus, so no key press makes an element :focus-visible here)
    let forced=0;const forcer=setInterval(async()=>{try{if(forced===0&&win&&!win.isDestroyed()&&await win.webContents.executeJavaScript('window.feedsB2WantForce===true')){forced=1;const d=win.webContents.debugger;d.attach('1.3');await d.sendCommand('DOM.enable');await d.sendCommand('CSS.enable');const {root}=await d.sendCommand('DOM.getDocument');const {nodeId}=await d.sendCommand('DOM.querySelector',{nodeId:root.nodeId,selector:'[data-b2-force]'});await d.sendCommand('CSS.forcePseudoState',{nodeId,forcedPseudoClasses:['focus','focus-visible']});forced=2;}}catch(e){forced=-1;console.error('forcePseudoState: '+(e&&e.message));}},150);
    const r=await win.webContents.executeJavaScript(`(async()=>{
     document.documentElement.className='theme-'+${JSON.stringify(theme)};
     const deadline=performance.now()+25000;
     while(!window.feedsB2Result){if(window.feedsB2Error)throw Error(window.feedsB2Error);if(performance.now()>deadline)throw Error('No fixture verdict');await new Promise(r=>setTimeout(r,20));}
     await document.fonts.ready;await new Promise(r=>requestAnimationFrame(()=>requestAnimationFrame(r)));await new Promise(r=>setTimeout(r,120));
     return window.feedsB2Result;
    })()`);
    clearInterval(forcer);r.forced=forced;
    r.theme=theme;r.session={main:sessionOf(process.pid),renderer:sessionOf(win.webContents.getOSProcessId())};
    const key=platform+'/'+view,failed=r.checks.filter(c=>!c.ok).map(c=>c.name).sort();
    r.verdict=red?JSON.stringify(failed)===JSON.stringify([...((expectedRed[redSet]||{})[key]||[])].sort()):failed.length===0;
    if(!red&&shots[key]){
     win.webContents.invalidate();await new Promise(r=>setTimeout(r,250));
     fs.writeFileSync(path.join(out,shots[key]+'-'+theme+'.png'),(await win.webContents.capturePage()).toPNG());
     // K68: an enlarged crop of what the view names (window.feedsB2Zoom): the rows' or the chip's hexagons
     const zsel=await win.webContents.executeJavaScript('window.feedsB2Zoom||null');
     if(zsel){
      win.webContents.setZoomFactor(2);await new Promise(r=>setTimeout(r,400));win.webContents.invalidate();await new Promise(r=>setTimeout(r,250));
      const b=await win.webContents.executeJavaScript(`(()=>{const es=[...document.querySelectorAll(${JSON.stringify(zsel)})];if(!es.length)return null;const t=es[0].closest('.bubble')||es[0];t.scrollIntoView({block:'center'});const rs=es.map(e=>(e.closest('.bubble')||e).getBoundingClientRect());const x=Math.min(...rs.map(r=>r.x)),y=Math.min(...rs.map(r=>r.y));return {x,y,width:Math.min(Math.max(...rs.map(r=>r.right))-x,innerWidth),height:Math.min(Math.max(...rs.map(r=>r.bottom))-y,innerHeight),zoom:devicePixelRatio}})()`);
      await new Promise(r=>setTimeout(r,250));
      if(b){const s=b.zoom||2,pad=8,x=Math.max(0,Math.floor((b.x-pad)*s)),y=Math.max(0,Math.floor((b.y-pad)*s));
       const img=await win.webContents.capturePage();const size=img.getSize();
       fs.writeFileSync(path.join(out,shots[key]+'-'+theme+'-zoom.png'),img.crop({x:Math.min(x,size.width-1),y:Math.min(y,size.height-1),width:Math.max(1,Math.min(Math.ceil((b.width+pad*2)*s),size.width-x)),height:Math.max(1,Math.min(Math.ceil((b.height+pad*2)*s),size.height-y))}).toPNG());}
     }
     else if((platform==='desktop'&&(view==='chip'||view==='chip-focus'))||view==='chip-picture'){
      win.webContents.setZoomFactor(2);await new Promise(r=>setTimeout(r,400));win.webContents.invalidate();await new Promise(r=>setTimeout(r,250));
      const b=await win.webContents.executeJavaScript(`(()=>{const e=document.querySelector('a.fref[data-oref="@feed:96f6f426/design"]')?.closest('.bubble')||document.querySelector('.msg.in .bubble');if(!e)return null;e.scrollIntoView({block:'center'});const r=e.getBoundingClientRect();return {x:r.x,y:r.y,width:r.width,height:r.height,zoom:devicePixelRatio}})()`);
      await new Promise(r=>setTimeout(r,250));
      if(b){const s=b.zoom||2,pad=8,x=Math.max(0,Math.floor((b.x-pad)*s)),y=Math.max(0,Math.floor((b.y-pad)*s));
       const img=await win.webContents.capturePage();const size=img.getSize();
       fs.writeFileSync(path.join(out,shots[key]+'-'+theme+'-zoom.png'),img.crop({x:Math.min(x,size.width-1),y:Math.min(y,size.height-1),width:Math.min(Math.ceil((b.width+pad*2)*s),size.width-x),height:Math.min(Math.ceil((b.height+pad*2)*s),size.height-y)}).toPNG());}
     }
    }
    results.push(r);win.destroy();win=null;
   }
  }
  const passed=results.length>0&&results.every(r=>r.verdict&&r.session.renderer===0&&r.session.main===0);
  fs.writeFileSync(path.join(out,'result.json'),JSON.stringify({passed,phase:red?'matched red '+redSet:'green',results},null,2));
  console.log(JSON.stringify({passed,results:results.map(r=>({platform:r.platform,view:r.view,theme:r.theme,verdict:r.verdict,session:r.session,calls:r.calls,failed:r.checks.filter(c=>!c.ok).map(c=>c.name),checks:r.checks.length}))},null,1));
  app.exit(passed?0:1);
 }catch(e){if(win&&!win.isDestroyed())win.destroy();console.error(e.stack);app.exit(2);}
});
