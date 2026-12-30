// Router: onboarding until an identity exists (and its last step is done),
// then the platform's layout.
import React, { useEffect, useState } from "react";
import { Android } from "./components/Android";
import { CtxMenu } from "./components/CtxMenu";
import { BlockConfirm } from "./components/Block";
import { FeedRemoveConfirm } from "./components/ChatList";
import { Desktop } from "./components/Desktop";
import { InviteFileModal, requestPendingInviteFile, syncInviteFileGate } from "./components/InviteFileModal";
import { LostKey, Onboarding } from "./components/Onboarding";
import { SetupFlow } from "./components/SetupFlow";
import { OsCtx, PlatformCtx, Toasts, WebCtx, detectOs } from "./components/ui";
import { TitleBar } from "./components/TitleBar";
import { isWeb } from "./api";
import { onContextMenu } from "./lib/ctxmenu";
import { Logo } from "./lib/icons";
import { isFileDragEvent } from "./lib/inviteFile";
import { syncSetupGate, useSetup } from "./lib/setup";
import { isMismatchState } from "./lib/mismatchFlow";
import { startStore, useSnap } from "./lib/store";
import { toast } from "./lib/toast";
import { useShortcutTaskIcons } from "./lib/shortcutIcons";
import { usePendingInviteFile } from "./lib/visibility";

export default function App() {
  const snap = useSnap();
  const setup = useSetup();
  // the lost-key screen's choice: linking or recovery words (Back returns to it)
  const [lostPick, setLostPick] = useState<"method" | "restore" | null>(null);
  const [lostErr, setLostErr] = useState<string | null>(null);
  useEffect(() => { void startStore(); }, []);
  const mismatch = isMismatchState(snap.state);
  const lostKey = Boolean(snap.state && !snap.state.me && snap.state.key_lost);
  const canOpenSetup = Boolean(snap.ready && snap.state?.me && !snap.onboarding && !mismatch);
  const canOpenHeldInvite = Boolean(snap.ready && snap.state?.me && !snap.onboarding && !mismatch && !setup);
  useEffect(() => {
    if (snap.ready) {
      syncSetupGate(mismatch, canOpenSetup);
      syncInviteFileGate(mismatch, canOpenHeldInvite, Boolean(snap.state?.me), lostKey, Boolean(setup));
    }
  }, [snap.ready, mismatch, lostKey, canOpenSetup, canOpenHeldInvite, snap.state?.me, setup]);
  usePendingInviteFile((file) => requestPendingInviteFile(file));
  const platform = snap.state?.platform ?? "desktop";
  // Hubchat Web: the state says so; before there is one, the page's own mark does
  const web = snap.state ? snap.state.shell === "web" : isWeb;
  // Hubchat Web: prevent unhandled file drops anywhere on the page from navigating away
  useEffect(() => {
    if (!web) return;
    const preventFileNav = (e: DragEvent) => {
      if (isFileDragEvent(e.dataTransfer)) e.preventDefault();
    };
    document.addEventListener("dragover", preventFileNav);
    document.addEventListener("drop", preventFileNav);
    return () => {
      document.removeEventListener("dragover", preventFileNav);
      document.removeEventListener("drop", preventFileNav);
    };
  }, [web]);
  // desktop: Hubchat's own right-click menus, never the WebView's (user
  // 2026-10-09 05:54Z); Android keeps its own long-press behaviour
  const desktop = snap.state?.platform === "desktop";
  useShortcutTaskIcons(desktop);
  useEffect(() => {
    if (!desktop) return;
    document.addEventListener("contextmenu", onContextMenu);
    return () => document.removeEventListener("contextmenu", onContextMenu);
  }, [desktop]);

  // Desktop windows are frameless: our own title bar sits on top of everything.
  // (A browser tab has its own frame: no title bar there.)
  const framed = (content: React.ReactNode) =>
    platform === "desktop" ? <div className="win">{web ? null : <TitleBar />}<div className="win-body">{content}</div></div> : content;
  if (!snap.ready || !snap.state) {
    return framed(
      <div className="boot">
        <Logo size={56} />
        {snap.error ? <div className="err">Hubchat couldn't start its core: {snap.error}</div> : <span>Starting…</span>}
      </div>
    );
  }
  let body;
  const lost = snap.state.me ? null : snap.state.key_lost;
  if (lost && !lostPick) body = <><LostKey lost={lost} err={mismatch ? lostErr : null} onPick={(s) => { setLostErr(null); setLostPick(s); }} /><Toasts /></>;
  else if (snap.onboarding || !snap.state.me) body = <><Onboarding key={lostPick ?? "new"} start={lost ? lostPick ?? undefined : undefined} home={lost ? () => setLostPick(null) : undefined} onMismatchRefused={mismatch ? (msg) => { setLostErr(msg); setLostPick(null); toast(msg); } : undefined} /><Toasts /></>;
  // keyed by address: after switching identity the layout starts afresh
  else body = platform === "android" ? <Android key={snap.state.me.address} /> : <Desktop key={snap.state.me.address} />;
  // Scan setup code: a screen over everything on Android, a modal on desktop
  if (setup && !mismatch) body = <>{body}<SetupFlow key={setup.n} req={setup} /></>;
  const os = snap.state.os ?? detectOs(platform);
  return <WebCtx.Provider value={web}><PlatformCtx.Provider value={platform}><OsCtx.Provider value={os}>{framed(<>{body}<InviteFileModal /><CtxMenu /><BlockConfirm /><FeedRemoveConfirm /></>)}</OsCtx.Provider></PlatformCtx.Provider></WebCtx.Provider>;
}
