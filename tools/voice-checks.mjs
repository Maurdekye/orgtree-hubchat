// Run in a fresh, muted Chromium on an isolated desktop, with fake media
// devices, clipboard denied and all network requests blocked. See voice-notes.md.
export async function verifyVoice({ rpc, evaluate, check, shot, save }) {
  const wait = async expr => evaluate(`new Promise((resolve,reject)=>{
    const timer=setTimeout(()=>reject(Error(${JSON.stringify(expr)})),4000);
    function frame(){if(${expr}){clearTimeout(timer);resolve(true)}else requestAnimationFrame(frame)}
    frame()
  })`);
  await evaluate(`window.q=s=>document.querySelector(s);window.btn=s=>q('[aria-label="'+s+'"]');
    window.idle=()=>!!btn('Record voice note');window.preview=()=>!!btn('Send voice note');
    window.stopped=()=>streams.every(s=>s.getTracks().every(t=>t.readyState==='ended'));
    window.bounds=()=>{let r=q('.voice-start').getBoundingClientRect();return {x:r.x+r.width/2,y:r.y+r.height/2}};
    window.clipBytes=async()=>Array.from(new Uint8Array(await(await fetch(q('.voice audio').src)).arrayBuffer()));true`);
  await wait('idle() && q("textarea").value===""');
  await check("no eager capture", "streams.length===0 && sent.length===0");
  const mouse=(type,p)=>rpc("Input.dispatchMouseEvent",{type,...p,button:"left",buttons:type==="mouseReleased"?0:1,clickCount:1});
  const key=async(key,code,modifiers=0)=>{for(const type of ["keyDown","keyUp"]) await rpc("Input.dispatchKeyEvent",{type,key,code,modifiers,windowsVirtualKeyCode:key===" "?32:key==="Escape"?27:82})};
  const duration=async()=>evaluate('new Promise(r=>setTimeout(()=>r(true),850))');
  await check("WebM voice and ordinary video use different players", 'format("voice-note-123.webm")[0]==="audio" && format("video.webm")[0]==="video"');
  await evaluate('composer.addFiles(["fixture/retain.txt"])');
  await wait('!!btn("Remove retain.txt")');
  await shot("ready");
  await evaluate('q("textarea").focus()');
  for (const [label, modifiers] of [["Ctrl", 3], ["Shift", 9], ["Meta", 5]]) {
    await key("r", "KeyR", modifiers);
    await check(label + "+Alt+R leaves microphone alone", "idle() && micRequests===0");
  }
  await check("AltGraph R stays available to the keyboard layout", `(() => {
    const e = new KeyboardEvent("keydown", { code: "KeyR", key: "r", altKey: true,
      modifierAltGraph: true, bubbles: true, cancelable: true });
    return e.getModifierState("AltGraph") && q("textarea").dispatchEvent(e) && micRequests === 0;
  })()`);
  for (const tag of ["input", "textarea", "div"]) {
    await evaluate('window.other=document.body.appendChild(document.createElement("' + tag + '")); other.contentEditable="true"; other.focus()');
    await key("r", "KeyR", 1);
    await check("unrelated " + tag + " retains shortcut", "document.activeElement===other && idle() && micRequests===0");
    await evaluate("other.remove()");
  }

  await mouse("mousePressed",await evaluate("bounds()"));
  await wait('q(".voice-stop") && !q(".voice-stop").disabled');
  await duration();
  await shot("hold");
  await mouse("mouseReleased",{x:4,y:200});
  await wait("preview()");
  await check("release outside previews with microphone off", "stopped() && !sent.length && !staged.length");
  await shot("preview");
  const bytes=await evaluate("clipBytes()");
  await check("playback", `(async()=>{const a=q('.voice audio');a.muted=true;const p=new Promise(r=>a.onplaying=()=>r(!a.paused&&a.muted));btn("Play voice note").click();return p})()`);
  await evaluate('btn("Pause").click();q(".voice input").focus();true');
  await rpc("Input.dispatchKeyEvent",{type:"keyDown",key:"ArrowRight",code:"ArrowRight",windowsVirtualKeyCode:39});
  await check("seek", 'q(".voice audio").currentTime>0');
  await evaluate('fail=true;btn("Send voice note").click()');
  await wait('!!q(".voice-error") && preview()');
  await evaluate('fail=false;btn("Send voice note").click()');
  await wait("idle()");
  await check("failed send retries one unchanged file and ID", `sent.length===2 && sent[0].id===sent[1].id && staged.length===1 && sent[1].attachments.length===1 && sent[1].body==="" && !sent[1].of && sent[1].peer==="org.note.123456" && format(staged[0].name)[0]==="audio" && !window.saved && !window.consumed`);
  const staged=await evaluate("Array.from(staged[0].bytes)");
  if (JSON.stringify(staged)!==JSON.stringify(bytes)) throw Error("clip bytes changed");
  save(await evaluate("staged[0].name"),staged);
  await check("attachment draft retained", 'q("textarea").value==="" && !!btn("Remove retain.txt")');
  await evaluate("renderChat(true)");
  await wait('q("textarea").value===""');
  await rpc("Emulation.setTouchEmulationEnabled",{enabled:true});
  const touch=(type,p)=>rpc("Input.dispatchTouchEvent",{type,touchPoints:p?[{...p,id:1}]:[]});
  await touch("touchStart",await evaluate("bounds()"));
  await touch("touchEnd");
  await wait('q(".voice-stop") && !q(".voice-stop").disabled');
  await duration();
  await check("tap keeps recording", "!stopped() && streams.length===2");
  await evaluate('btn("Stop recording").click()');
  await wait("preview()");
  await evaluate('btn("Send voice note").click()');
  await wait("idle()");
  await check("thread identity and empty body", 'sent.length===3 && sent[2].peer==="org.note.123456/notes" && sent[2].of==="first" && sent[2].body==="" && stopped()');
  await touch("touchStart",await evaluate("bounds()"));
  await wait("!stopped()");
  await touch("touchCancel");
  await wait("stopped() && idle()");
  await touch("touchStart",await evaluate("bounds()"));
  await duration();
  await touch("touchMove", { x: 290, y: 30 });
  await touch("touchEnd");
  await wait("preview()");
  await check("touch hold does not send", "sent.length===3 && stopped()");
  await evaluate('btn("Discard voice note").click()');
  await wait("idle()");
  await evaluate('q("textarea").focus();window.before=micRequests;window.deny=true');
  await key("r","KeyR",1);
  await wait('!!q(".voice-error")');
  await check("plain Alt+R in composer requests once", "micRequests===before+1");
  await check("denial offers retry",'q(".voice-error").textContent.includes("blocked")');
  await evaluate('deny=false;q(".voice .link").click()');
  await wait('document.activeElement===btn("Stop recording") && !stopped()');
  await duration();
  await key(" ","Space");
  await wait("preview()");
  await key("Escape","Escape");
  await wait("idle()");
  await key("r","KeyR",1);
  await wait("!stopped()");
  await duration();
  await evaluate('renderChat(true,"second")');
  await wait("idle() && stopped()");
  await evaluate('renderChat(true,"first")');
  await wait("preview()");
  await check("a recording left unsent waits in its chat", "stopped() && sent.length===3 && staged.length===2 && !q('.voice-error')");
  await evaluate("window.kept=clipBytes();true");
  await evaluate('renderChat(false)');
  await wait("idle()");
  await evaluate('renderChat(true,"first")');
  await wait("preview()");
  await check("the same one each time", "(async()=>JSON.stringify(await kept)===JSON.stringify(await clipBytes()))()");
  await shot("left-unsent");
  await evaluate('btn("Discard voice note").click()');
  await wait("idle()");
  await evaluate('renderChat(true,"second")');
  await wait("idle()");
  await evaluate('renderChat(true,"first")');
  await wait("idle()");
  await check("discarded means gone", "!preview()");
  await evaluate('renderChat(true,"second")');
  await wait("idle()");
  await check("switch, discard and cancellation never stage", "sent.length===3 && staged.length===2 && !window.consumed");
  await evaluate("window.defer=true;window.count=streams.length");
  await key("r","KeyR",1);
  await wait("!!window.resume");
  await key("Escape","Escape");
  await evaluate("resume()");
  await wait("streams.length>count && stopped() && idle()");
  await check("late permission releases tracks", "sent.length===3 && staged.length===2");
  await evaluate("defer=false");
  await check("recording over limit is refused", '(async()=>String(await smallLimit()).includes("too large") && stopped() && staged.length===2)()');
  await evaluate("showFiles()");
  await wait('document.querySelectorAll(".att-media audio").length===2 && [...document.querySelectorAll(".att-media audio")].every(a=>a.readyState>=1)');
  await check("both show only their player, no autoplay", 'document.querySelectorAll(".att-media > .voice-player").length===2 && !document.querySelector(".att-media > button") && [...document.querySelectorAll("audio")].every(a=>a.paused)');
  await evaluate('document.querySelectorAll(".voice-player button")[0].click()');
  await wait('!q("audio").paused');
  await evaluate('document.querySelectorAll(".voice-player button")[1].click()');
  await wait('q("audio").paused && !document.querySelectorAll("audio")[1].paused');
  await check("single muted player, narrow fit", 'document.body.scrollWidth<=320 && [...document.querySelectorAll("audio")].every(a=>a.muted)');
  await shot("received");
}
