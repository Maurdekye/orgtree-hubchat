// Android layout: a stack of full-screen screens. The system back button and
// Escape go up one screen (history entries mirror the stack); with the
// conversation's menu open they close the menu instead.
import { useCallback, useEffect, useRef, useState } from "react";
import type { Message } from "../api";
import { Icon } from "../lib/icons";
import { displayName, hubName, kindOf } from "../lib/peers";
import { getSnap, refreshThreads, useFeedRow, useSendRoute, useSnap } from "../lib/store";
import { closeDm, openDm } from "../lib/dm";
import { useNavigationIntent } from "../lib/navigationIntent";
import { chatLink, chatLinkGo } from "../lib/chatlink";
import { contactOf, isLeftover, threadOf } from "../lib/chatkey";
import { threadMention } from "../lib/orgtreeRefs";
import { findThread, leaveClosedThread, THREAD_NOT_HERE } from "../lib/threads";
import { chatLinkHere, closeThreadPictureModal, hasChat, newThreadEntry, setThreadOpen, threadPictureEntries, useDraftStart, useThreadDraft } from "../lib/threadui";
import { useNoticeAvatars } from "../lib/noticeAvatars";
import { useLauncherTheme } from "../lib/shortcutAvatars";
import { installKeyboardImages } from "../lib/keyboardImages";
import { startTake, useActive, useForeground, useLastChat, useMessage, usePendingLink, useReadTracking } from "../lib/visibility";
import { FileBackgroundBanner, HubBanner, NotifyBanner, RecoveryBanner, UpdateBanner } from "./Banners";
import { startTailnetWatch } from "../lib/tailnet";
import { startLocalNetworkWatch } from "../lib/localNetwork";
import { startUpdateChecks } from "../lib/updates";
import { isSetupLink, startSetup, useSetupChat } from "../lib/setup";
import { ChatRows, EmptyChats, feedMenuEntries, useFilteredChats, type ChatFilter } from "./ChatList";
import { ContactInfo } from "./ContactInfo";
import { blockEntry } from "./Block";
import { MARK_READ_LABEL, markChatRead } from "../lib/markread";
import { REFETCH_LABEL, refetchChat, refetchFeed } from "../lib/refetch";
import { FEED_REFETCH_LABEL, feedHeaderShape } from "../lib/feedview";
import { Conversation } from "./Conversation";
import { FeedView } from "./FeedView";
import { FeedInfo } from "./FeedInfo";
import { feedOf, isFeedKey } from "../lib/feedkey";
import { feedLinkTarget } from "../lib/feednotify";
import { openFeedTarget } from "../lib/feedopen";
import { Directory } from "./Directory";
import { ForwardTo } from "./ForwardTo";
import { hasChoice, HubSheet, routeLabel } from "./HubPicker";
import { MessageInfoBody, PostInfo } from "./MessageInfo";
import { MessageView } from "./MessageView";
import { NewChatInput, NewChatResults, useResolve } from "./NewChat";
import { api } from "../api";
import { JoinFlow } from "./JoinLink";
import { LinkDevice, type LinkTab } from "./LinkDevice";
import { endJoin, routeLink, startJoin, useJoin, type JoinReq } from "../lib/join";
import { copyText, errText } from "../lib/native";
import { mentionWireToken } from "../lib/mentions";
import { toast } from "../lib/toast";
import { closeMenu as closeContextMenu, type MenuItem } from "../lib/ctxmenu";
import { SettingsList, SettingsSection, TABS, type SetTab } from "./Settings";
import { ThreadPictureModalHost } from "./ThreadPictureModal";
import { ImageViewer } from "./AttImage";
import { SketchHost } from "./Sketch";
import { AppVersion, Toasts } from "./ui";
import { StatusButton } from "./StatusPicker";

type Scr =
  | { s: "chats" } | { s: "conv"; p: string } | { s: "msginfo"; id: string; p: string } | { s: "info"; p: string }
  | { s: "newchat" } | { s: "directory" } | { s: "settings" } | { s: "set"; tab: SetTab } | { s: "link"; tab?: LinkTab; input?: string }
  /** Forward to: these messages of the chat `p`. */
  | { s: "forward"; ids: string[]; p: string };

// MainActivity asks the page first: its visible route can still have a parent
// when WebView history is missing or skips an entry opened before a user tap.
// Overlay entries own Back before the route beneath them.
let closeOpenMenu: (() => boolean) | null = null;
let cancelPendingNavigation: (() => void) | null = null;
let backOpenScreen: (() => boolean) | null = null;
(window as unknown as { __hcBack: () => boolean }).__hcBack = () => {
  cancelPendingNavigation?.();
  if (closeContextMenu()) return true;
  if (closeThreadPictureModal()) return true;
  if (closeOpenMenu?.()) return true;
  const s = history.state as Record<string, unknown> | null;
  if (s && Object.keys(s).some((k) => k !== "hc")) { history.back(); return true; }
  if (backOpenScreen?.()) return true;
  if (s && typeof s.hc === "number" && s.hc > 1) { history.back(); return true; }
  return false;
};

export function Chats({ go, close, showQuestion }: { go: (s: Scr) => void; close: (peer: string) => void; /** open the chat, then show its pending question card */ showQuestion: (peer: string, id: string) => void }) {
  const [filter, setFilter] = useState<ChatFilter>("all");
  const [q, setQ] = useState("");
  const [searching, setSearching] = useState(false);
  const { rows, counts, total } = useFilteredChats(filter, q, null);
  const hasSystems = counts.systems > 0 || filter === "systems";
  const hasOther = counts.other > 0 || filter === "other";
  const hasFeeds = counts.feeds > 0 || filter === "feeds";
  // a thread is being named in the list: New chat steps aside (review 2026-12-04, @threads-neon: with the draft
  // row at the list's bottom edge the button lay over the row's own button)
  const drafting = !!useThreadDraft();
  const f = (k: ChatFilter, label: string) => <button className={"fchip" + (filter === k ? " on" : "")} onClick={() => setFilter(k)}>{label}</button>;
  return (
    <>
      <div className="appbar" role="banner">
        {searching ? <>
          <button className="icon-btn" onClick={() => { setSearching(false); setQ(""); }} aria-label="Close search"><Icon name="back" /></button>
          <label className="to-field" style={{ flex: 1, margin: "0 8px 0 0", height: 44 }}><input autoFocus value={q} onChange={(e) => setQ(e.target.value)} placeholder="Search chats" autoComplete="off" /></label>
        </> : <>
          <StatusButton size={32} onProfile={() => go({ s: "set", tab: "profile" })} />
          <div className="title" role="heading" aria-level={1}>Hubchat<AppVersion /></div>
          <button className="icon-btn" onClick={() => setSearching(true)} aria-label="Search"><Icon name="search" /></button>
          <button className="icon-btn" onClick={() => go({ s: "directory" })} aria-label="Directory"><Icon name="contacts" /></button>
          <button className="icon-btn" onClick={() => go({ s: "settings" })} aria-label="Settings"><Icon name="settings" /></button>
        </>}
      </div>
      <UpdateBanner />
      <NotifyBanner />
      <HubBanner />
      <FileBackgroundBanner />
      <RecoveryBanner onShow={() => go({ s: "set", tab: "recovery" })} />
      <div className="fchips">{f("all", "All")}{f("agents", "Agents")}{f("people", "People")}{hasSystems ? f("systems", "Systems") : null}{hasOther ? f("other", "Other") : null}{hasFeeds ? f("feeds", "Feeds") : null}</div>
      <div className="scr-body" role="main">
        {!total && !rows.length ? <EmptyChats onNew={() => go({ s: "newchat" })} />
          : rows.length ? <><ChatRows rows={rows} selected={null} onOpen={(p) => go({ s: "conv", p })} onOpenFeed={(k) => go({ s: "conv", p: k })} onInfo={(p) => go({ s: "info", p })} onCloseDm={close} onShowQuestion={showQuestion} /><div style={{ height: 90 }} /></>
          : <div className="empty"><b>No chats match</b>To reach someone new, use New chat and type their address.</div>}
      </div>
      {drafting ? null : <button className="fab" onClick={() => go({ s: "newchat" })} aria-label="New chat"><Icon name="new_chat" />New chat</button>}
    </>
  );
}

function NewChatScreen({ back, open, dir }: { back: () => void; open: (a: string) => void; dir: () => void }) {
  const [q, setQ] = useState("");
  const r = useResolve(q);
  return (
    <>
      <div className="appbar flat"><button className="icon-btn" onClick={back} aria-label="Back"><Icon name="back" /></button><div className="title">New chat</div></div>
      <NewChatInput q={q} setQ={setQ} onEnter={() => { if (r?.exact) open(r.exact.address); }} />
      <div className="scr-body"><NewChatResults q={q} r={r} onOpen={open} onOpenFeed={open} onDirectory={dir} /></div>
    </>
  );
}

/** `onShowReply`: one of its replies, shown in its chat. */
function MsgInfoScreen({ id, peer, back, onShowReply }: { id: string; peer: string; back: () => void; onShowReply: (id: string) => void }) {
  const m = useMessage(isFeedKey(peer) ? null : id, peer);
  const snap = useSnap();
  // the message's `peer` is its chat's key: who it is with is the key's contact (lib/chatkey.ts)
  const contact = contactOf(peer);
  const c = snap.byAddr.get(contact);
  const noop = useCallback(() => {}, []);
  return (
    <>
      <div className="appbar flat"><button className="icon-btn" onClick={back} aria-label="Back"><Icon name="back" /></button><div className="title">Message info</div></div>
      <div className="scr-body">
        {isFeedKey(peer) ? <PostInfo feedKey={peer} id={id} /> : m ? <>
          <div style={{ padding: "14px 12px 4px" }}><MessageView m={m} first peerName={displayName(c, contact)} peerKind={kindOf(c)} quoted={undefined} hover={false} mentionOpen={false} onReply={noop} onInfo={noop} onDelete={noop} onJump={noop} onOpenAddr={noop} /></div>
          <MessageInfoBody m={m} onShowReply={onShowReply} />
        </> : <div className="empty">This message is no longer on this device.</div>}
      </div>
    </>
  );
}

/** An open feed's ⋮ menu (Feeds B3): Feed info, then the header entries of the list's feed menu (Copy mention, Remove
 *  from list) with Re-fetch posts between them (K65: only here, where the feed's window is open; the order of Android's
 *  chat menu, 09:21Z), on the chat menu's sheet. */
export function FeedMenu({ feedKey, onInfo, onClose }: { feedKey: string; onInfo: () => void; onClose: () => void }) {
  const f = useFeedRow(feedKey);
  const hubs = useSnap().state?.hubs || [];
  // the list's feed menu without Open (one rule, feedMenuShape): a feed not created yet has no Remove from list (K60);
  // Re-fetch as the desktop header has it (feedHeaderShape: not for a feed not created yet, nor one that is gone)
  const refetch: MenuItem[] = f && feedHeaderShape(f).includes("refetch") ? [{ label: FEED_REFETCH_LABEL, icon: "history", run: () => void refetchFeed(f.key, hubName(hubs, f.hub), f) }] : [];
  // Re-fetch goes where the list's menu has its separator, before Remove from list (a feed with Re-fetch exists, so
  // its menu has one)
  const acts = !f ? [] : feedMenuEntries(f).flatMap((e): MenuItem[] => (e === "sep" ? refetch : [e]));
  return (
    <>
      <div className="sheet-scrim" onClick={onClose} />
      <div className="sheet" role="menu" aria-label="Feed menu">
        <div className="grip" />
        <button className="mi" role="menuitem" onClick={onInfo}><Icon name="info" />Feed info</button>
        {acts.map((a) => <button key={a.label} className={"mi" + (a.label === "Remove from list" ? " bad" : "")} role="menuitem" onClick={() => { onClose(); a.run(); }}>{a.icon ? <Icon name={a.icon} /> : null}{a.label}</button>)}
      </div>
    </>
  );
}

/** The conversation's ⋮ menu: a bottom sheet (the prototype's conv-menu). */
export function ConvMenu({ peer, onContact, onClose, onCloseDm }: { peer: string; onContact: () => void; onClose: () => void; onCloseDm: () => void }) {
  const snap = useSnap();
  const route = useSendRoute(peer);
  const unread = snap.chats.find((x) => x.peer === peer)?.unread ?? 0;
  const [hubSheet, setHubSheet] = useState(false);
  // `peer` is the chat's key (docs/threads.md): Mark read, Re-fetch and thread copy act on that chat; the hub pin,
  // "New thread…" and Block are its CONTACT's (covering the main chat and all threads); a thread adds Close or Reopen
  const contact = contactOf(peer);
  const threadName = threadOf(peer);
  const leftover = !!threadName && isLeftover(threadName);
  const c = snap.byAddr.get(contact);
  const thread = findThread(snap.threads, peer);
  const fresh = newThreadEntry(contact, c, snap.state?.hubs || []);
  const tMention = threadName && !leftover
    ? threadMention({ contact, contactKind: kindOf(c), me: snap.state?.me?.address, thread: threadName })
    : null;
  if (hubSheet && route) return <HubSheet peer={peer} route={route} who={displayName(c, contact)} onClose={onClose} />;
  return (
    <>
      <div className="sheet-scrim" onClick={onClose} />
      <div className="sheet" role="menu" aria-label="Chat menu">
        <div className="grip" />
        <button className="mi" role="menuitem" onClick={onContact}><Icon name="info" />Contact info</button>
        {hasChoice(route) ? <button className="mi" role="menuitem" onClick={() => setHubSheet(true)}><Icon name="dns" />Send through…<span className="s">{routeLabel(route, snap.state?.hubs || []).replace(/^via /, "")}</span></button> : null}
        {threadName ? (
          leftover ? null : (
            <>
              {tMention ? <button className="mi" role="menuitem" onClick={() => { onClose(); void copyText(tMention, "Mention copied"); }}><Icon name="copy" />Copy mention</button> : null}
              <button className="mi" role="menuitem" onClick={() => { onClose(); void copyText(chatLink(contact, threadName), "Link copied"); }}><Icon name="link" />Copy link</button>
            </>
          )
        ) : (
          <button className="mi" role="menuitem" onClick={() => { onClose(); void copyText(mentionWireToken(contact), "Mention copied"); }}><Icon name="copy" />Copy mention</button>
        )}
        {/* off, it says why under its name: a phone has no hover for a title (as Contact info does) */}
        <button className="mi" role="menuitem" disabled={fresh.disabled} title={fresh.title} onClick={() => { onClose(); fresh.run(); }}><Icon name="thread" />{fresh.label}{fresh.disabled && fresh.title ? <span className="s mi-why">{fresh.title}</span> : null}</button>
        {thread ? threadPictureEntries(thread, snap.state?.hubs || []).map((entry) => (
          <button key={entry.label} className="mi" role="menuitem" disabled={entry.disabled} title={entry.title} onClick={() => { onClose(); entry.run(); }}>
            {entry.icon ? <Icon name={entry.icon} /> : null}{entry.label}{entry.disabled && entry.title ? <span className="s mi-why">{entry.title}</span> : null}
          </button>
        )) : null}
        {thread ? <button className="mi" role="menuitem" onClick={() => { onClose(); void setThreadOpen(thread, !thread.open); }}><Icon name={thread.open ? "check_circle" : "restart"} />{thread.open ? "Close thread" : "Reopen thread"}</button> : null}
        {unread > 0 ? <button className="mi" role="menuitem" onClick={() => { onClose(); void markChatRead(peer); }}><Icon name="done_all" />{MARK_READ_LABEL}</button> : null}
        {leftover ? null : <button className="mi" role="menuitem" onClick={() => { onClose(); void refetchChat(peer); }}><Icon name="history" />{REFETCH_LABEL}</button>}
        <button className="mi" role="menuitem" onClick={onCloseDm}><Icon name="close" />Close DM</button>
        {(() => { const b = blockEntry(contact, snap.byAddr.get(contact), snap.state?.hubs || []); return <button className={"mi" + (b.bad ? " bad" : "")} role="menuitem" disabled={b.disabled} title={b.title} onClick={() => { onClose(); b.run(); }}><Icon name="block" />{b.label}</button>; })()}
      </div>
    </>
  );
}

export function Android() {
  useLauncherTheme();
  useNoticeAvatars();
  const intent = useNavigationIntent();
  const [stack, setStack] = useState<Scr[]>([{ s: "chats" }]);
  // the message a chat shows: `open` when it is where the chat opens (a waiting question, a forward), not a jump
  // the reader asked for (Contact info's "Show in chat"); see docs/follow-bottom.md
  const [fileJump, setFileJump] = useState<{ peer: string; id: string; open?: boolean } | null>(null);
  const [dir, setDir] = useState<"enter" | "back" | "">("");
  const depth = useRef(1);
  const top = stack[stack.length - 1];
  const fg = useForeground("android");
  useActive(fg);
  useReadTracking(top.s === "conv" ? top.p : null, fg);
  useEffect(() => { startUpdateChecks("android"); }, []);
  useEffect(() => { startTailnetWatch(); }, []);
  useEffect(() => { startLocalNetworkWatch(); }, []);
  // pictures from the keyboard go into the message box
  useEffect(() => { installKeyboardImages(); }, []);

  const stackRef = useRef(stack);
  stackRef.current = stack;
  const pendingFallback = useRef<{ stack: Scr[]; current: () => boolean } | null>(null);
  const commitStack = useCallback((next: Scr[]) => {
    stackRef.current = next;
    depth.current = next.length;
    setStack(next);
  }, []);
  // the open conversation's menu (its address); a screen change closes it
  const [menu, setMenu] = useState<string | null>(null);
  const menuRef = useRef<string | null>(null);
  const openMenu = useCallback((p: string) => { intent.invalidate(); menuRef.current = p; setMenu(p); }, [intent]);
  const closeMenu = useCallback(() => { menuRef.current = null; setMenu(null); }, []);
  useEffect(() => {
    closeOpenMenu = () => { if (!menuRef.current) return false; closeMenu(); return true; };
    cancelPendingNavigation = intent.invalidate;
    return () => { closeOpenMenu = null; cancelPendingNavigation = null; };
  }, [closeMenu, intent]);
  const navigate = useCallback((s: Scr) => {
    const st = stackRef.current;
    const t = st[st.length - 1];
    closeMenu();
    setDir("enter");
    // opening a chat from New chat / Directory replaces those screens
    if (s.s === "conv" && (t.s === "newchat" || t.s === "directory")) { commitStack([...st.slice(0, -1), s]); return; }
    history.pushState({ hc: st.length + 1 }, "");
    commitStack([...st, s]);
  }, [closeMenu, commitStack]);
  const go = useCallback((s: Scr) => {
    setFileJump(null);
    const current = intent.begin();
    // a feed has no DM to open: its view is shown at once (the core call that put it in the list was the caller's)
    if (s.s === "conv" && !isFeedKey(s.p)) void openDm(s.p).then(() => { if (current()) navigate(s); }, (e) => { if (current()) toast(errText(e)); });
    else navigate(s);
  }, [navigate, intent]);
  const close = useCallback((peer: string) => {
    const current = intent.begin();
    void closeDm(peer, () => {
      closeMenu();
      // Remove every conversation from the stack so Back cannot restore the closed DM.
      history.replaceState({ hc: 1 }, "");
      setDir("back");
      commitStack([{ s: "chats" }]);
    }, current);
  }, [closeMenu, commitStack, intent]);
  // "New thread…" puts its draft row in the chat list (user 2026-12-03 19:59Z): back to the list, whichever screen
  // or menu asked for it
  useDraftStart(() => {
    intent.invalidate();
    closeMenu();
    if (stackRef.current.length === 1 && stackRef.current[0].s === "chats") return;
    history.replaceState({ hc: 1 }, "");
    setDir("back");
    commitStack([{ s: "chats" }]);
  });
  const parent = useCallback((st: Scr[]) => {
    if (stackRef.current !== st || (st.length === 1 && st[0].s === "chats")) return false;
    closeMenu();
    setDir("back");
    commitStack(st.length > 1 ? st.slice(0, -1) : [{ s: "chats" }]);
    return true;
  }, [closeMenu, commitStack]);
  // Corner arrows navigate immediately. History is only a best-effort mirror;
  // a failed traversal must not trap a secondary screen.
  const back = useCallback(() => {
    intent.invalidate();
    const st = stackRef.current;
    const canTraverse = history.state?.hc === st.length && st.length > 1 && history.length > 1;
    if (!parent(st)) return;
    const next = stackRef.current;
    const sync = () => {
      if (stackRef.current === next && history.state?.hc !== next.length) history.replaceState({ hc: next.length }, "");
    };
    if (canTraverse) {
      try { history.back(); requestAnimationFrame(sync); } catch { sync(); }
    } else history.replaceState({ hc: next.length }, "");
  }, [intent, parent]);
  const systemBack = useCallback(() => {
    const st = stackRef.current;
    if (st.length === 1 && st[0].s === "chats") return false;
    intent.invalidate();
    const attempt = { stack: st, current: intent.capture() };
    pendingFallback.current = attempt;
    const fallback = () => {
      // A route-changing pop, newer navigation or unmount invalidates this attempt.
      if (pendingFallback.current === attempt && attempt.current() && parent(st)) history.replaceState({ hc: stackRef.current.length }, "");
      if (pendingFallback.current === attempt) pendingFallback.current = null;
    };
    if (history.state?.hc !== st.length || history.length <= 1) fallback();
    else {
      try { history.back(); requestAnimationFrame(fallback); } catch { fallback(); }
    }
    return true;
  }, [intent, parent]);
  useEffect(() => {
    backOpenScreen = systemBack;
    return () => { backOpenScreen = null; };
  }, [systemBack]);

  useEffect(() => {
    history.replaceState({ hc: 1 }, "");
    const pop = (e: PopStateEvent) => {
      // back with the menu open: close it and keep the screen (put back the
      // history entry the system back button took)
      if (menuRef.current) { intent.invalidate(); pendingFallback.current = null; closeMenu(); history.pushState({ hc: depth.current }, ""); return; }
      const d = (e.state && typeof e.state.hc === "number" ? e.state.hc : 1) as number;
      const st = stackRef.current;
      const attempt = pendingFallback.current;
      // A duplicate/skipped history entry can emit popstate without leaving
      // the route. Preserve only the still-current Back attempt across that
      // event; a newer intent must never be revived by a later pop.
      const unchanged = d >= st.length;
      const keepFallback = unchanged && attempt?.stack === st && attempt.current();
      intent.invalidate();
      if (keepFallback) attempt.current = intent.capture();
      else pendingFallback.current = null;
      setDir("back");
      if (!unchanged) commitStack(st.slice(0, Math.max(1, d)));
    };
    const key = (e: KeyboardEvent) => {
      if (e.key !== "Escape" || document.querySelector(".dialog")) return;
      intent.invalidate();
      if (menuRef.current) closeMenu(); else back();
    };
    window.addEventListener("popstate", pop);
    window.addEventListener("keydown", key);
    return () => { window.removeEventListener("popstate", pop); window.removeEventListener("keydown", key); };
  }, [back, closeMenu, commitStack, intent]);

  // a tapped message notification names a chat: open it (at start, and
  // whenever the app comes back to the foreground)
  useEffect(() => {
    const take = () => {
      if (document.visibilityState !== "visible") return;
      const current = intent.capture();
      return api.takePendingChat().then(async (p) => {
        if (!p || !current()) return false;
        // a tapped feed notification (K33): opened through the core by its hub's id, as a feed link is
        const tapped = feedOf(p);
        if (tapped) { openFeedTarget(tapped, (k) => go({ s: "conv", p: k }), current); return true; }
        // a thread this device does not have opens nothing in its place (docs/threads.md): the catalog is read once
        // more first, since the notification can arrive before the catalog's own event
        if (!isFeedKey(p) && threadOf(p) !== null && !hasChat(p)) {
          await refreshThreads();
          if (!current()) return false;
          if (!hasChat(p)) { toast(THREAD_NOT_HERE); return true; }
        }
        const t = stackRef.current[stackRef.current.length - 1];
        if (t.s !== "conv" || t.p !== p) go({ s: "conv", p });
        return true;
      }, () => false);
    };
    startTake(take());
    window.addEventListener("focus", take);
    document.addEventListener("visibilitychange", take);
    window.addEventListener("hc-pending", take); // a notification tapped with Hubchat in front
    return () => {
      window.removeEventListener("focus", take);
      document.removeEventListener("visibilitychange", take);
      window.removeEventListener("hc-pending", take);
    };
  }, [go, intent]);

  // a phone camera opened a hubchat:// link: a signed-in device's (role give)
  // is joined; a new device's (role take) is looked up on Link a device ›
  // Approve a code
  // Scan setup code opens the org's chat when it's done
  useSetupChat((p) => go({ s: "conv", p }));
  usePendingLink((input) => {
    if (isSetupLink(input)) { intent.invalidate(); startSetup(input); return; }
    // a profile QR's chat link opens that chat; your own opens your profile. A link may name a thread
    // (docs/threads.md): one this device has opens; one it does not have opens nothing in its place, never the main
    // conversation, and a line says the thread isn't here
    // THREADS-TODO(hubchat-ui): the contact's entry is not brought into view in the list here (desktop searches for it)
    const s = getSnap();
    const feedLink = feedLinkTarget(input, s.state?.me?.address ?? "");
    if (feedLink) { const current = intent.begin(); openFeedTarget(feedLink, (k) => go({ s: "conv", p: k }), current); return; }
    const link = chatLinkGo(input, s.state?.me?.address ?? "", hasChat);
    if (link) {
      if (link.go === "bad") toast("That chat link doesn't name an address.");
      else if (link.go === "contact") {
        // not here as far as this window knows: the catalog is read once more first (lib/threadui.ts `chatLinkHere`)
        const current = intent.begin();
        void chatLinkHere(input, s.state?.me?.address ?? "").then((again) => {
          if (!current() || !again) return;
          if (again.go === "chat") go({ s: "conv", p: again.key }); else toast(THREAD_NOT_HERE);
        });
      }
      else if (link.key === s.state?.me?.address) go({ s: "set", tab: "profile" });
      else go({ s: "conv", p: link.key });
      return;
    }
    const current = intent.begin();
    routeLink(input, "approve").then((r) => {
      if (!current()) return;
      if (r.k === "join") startJoin(r.p.code, r.p.hub, r.p.hubs, r.p.hub_name);
      else go({ s: "link", tab: "approve", input: r.input });
    }, (e) => { if (current()) toast(errText(e)); });
  });
  const join = useJoin();
  useEffect(() => { if (join) intent.invalidate(); }, [join, intent]);
  // the chat the stack is in (also under its info screens); the list alone is none
  const inChat = [...stack].reverse().find((s): s is { s: "conv"; p: string } => s.s === "conv")?.p ?? null;
  // restored over the list only; the back button then leads to the list
  useLastChat(inChat, stack.length > 1 || !!join, (p) => go({ s: "conv", p }));

  const onInfo = useCallback((m: Message) => go({ s: "msginfo", id: m.id, p: m.peer }), [go]);
  // Forward to, for the chat on top of the stack (one callback: the chat's rows hold it)
  const onForward = useCallback((ids: string[]) => { const t = stackRef.current[stackRef.current.length - 1]; if (t.s === "conv") go({ s: "forward", ids, p: t.p }); }, [go]);
  const openChat = useCallback((a: string) => go({ s: "conv", p: a }), [go]);
  const openContactInfo = useCallback((a: string) => go({ s: "info", p: a }), [go]);
  // after a forward the chat it went to takes the place of Forward to, at the forward (USER 2026-11-30
  // m532a18ff0027): Back from it goes to the chat it came from, as Back from Forward to did
  const forwarded = useCallback((first: { peer: string; id: string; open?: boolean }) => {
    intent.invalidate();
    closeMenu();
    const st = stackRef.current;
    const next: Scr[] = [...st.slice(0, -1), { s: "conv", p: first.peer }];
    history.replaceState({ hc: next.length }, "");
    setDir("enter");
    commitStack(next);
    // a post's own id is another once it is on its hub: the feed opens at its end, where it is
    if (!isFeedKey(first.peer)) setFileJump(first);
  }, [intent, closeMenu, commitStack]);

  // A closed thread on top gives way to its contact's main conversation, which TAKES ITS PLACE in the stack (review
  // 2026-12-04, @threads-neon HC-A2-6): pushed on top, Back returned to the closed thread, which pushed it again.
  // The same for a link or a mention that opened a closed thread. lib/threads.ts `leaveClosedThread` decides.
  const leaveClosed = useCallback((thread: string, contact: string) => {
    const main: Scr = { s: "conv", p: contact };
    const leave = () => {
      const how = leaveClosedThread(stackRef.current, thread, main);
      if (how.did === "back") back();
      else if (how.did === "replace") {
        intent.invalidate();
        closeMenu();
        setFileJump(null);
        history.replaceState({ hc: how.stack.length }, "");
        setDir("back");
        commitStack(how.stack);
      }
    };
    // the main conversation is opened first, as every chat is (`go`); a refusal still leaves the closed thread
    void openDm(contact).then(leave, leave);
  }, [back, intent, closeMenu, commitStack]);

  let screen;
  switch (top.s) {
    case "chats": screen = <Chats go={go} close={close} showQuestion={(p, id) => { go({ s: "conv", p }); setFileJump({ peer: p, id, open: true }); }} />; break;
    case "conv": {
      const p = top.p;
      const contact = () => go({ s: "info", p });
      // a feed (Feeds B3): its own view on the same screen of the stack; its info is the "info" screen
      if (isFeedKey(p)) {
        return (
          <Shell dir={dir} k={"conv:" + p}>
            <FeedView key={p} feedKey={p} reading={fg} onBack={back} onLeave={back} onOpenAddr={openChat} onOpenFeed={openChat} onContactInfo={openContactInfo} onFeedInfo={contact} onInfo={onInfo} onForward={onForward} onMenu={() => openMenu(p)} showPost={fileJump?.peer === p ? fileJump : null} />
            {menu === p ? <FeedMenu feedKey={p} onInfo={() => { closeMenu(); contact(); }} onClose={closeMenu} /> : null}
          </Shell>
        );
      }
      return (
        <Shell dir={dir} k={"conv:" + p}>
          <Conversation key={p} peer={p} showMessage={fileJump?.peer === p ? fileJump : null} onBack={back} onInfo={onInfo} onOpenAddr={openChat} onOpenFeed={openChat} onContactInfo={openContactInfo} onLeaveClosed={leaveClosed} onContact={contact} onMenu={() => openMenu(p)} onForward={onForward} />
          {menu === p ? <ConvMenu peer={p} onContact={contact} onClose={closeMenu} onCloseDm={() => close(p)} /> : null}
        </Shell>
      );
    }
    // a reply's link: back to the conversation under this screen when that is its chat (it always is: Message info
    // opens from it), where the reply is shown and highlighted, else that chat takes this screen's place
    case "msginfo": screen = <MsgInfoScreen id={top.id} peer={top.p} back={back} onShowReply={(id) => {
      const under = stack[stack.length - 2];
      if (under?.s === "conv" && under.p === top.p) { back(); setFileJump({ peer: top.p, id }); } else forwarded({ peer: top.p, id });
    }} />; break;
    // Contact info is the CONTACT's, also from one of its threads. "Show in chat" opens a file's message in its own
    // chat (docs/threads.md): back to the conversation under this screen when that is the one, else that chat takes
    // this screen's place, as the chat a forward went to does
    case "info": screen = isFeedKey(top.p) ? <FeedInfo feedKey={top.p} onClose={back} onContactInfo={openContactInfo} onShowPost={(id) => { const k = top.p; back(); setFileJump({ peer: k, id }); }} /> : <ContactInfo peer={contactOf(top.p)} onClose={back} onShowMessage={(id, key) => {
      const under = stack[stack.length - 2];
      if (under?.s === "conv" && under.p === key) { back(); setFileJump({ peer: key, id }); } else forwarded({ peer: key, id });
    }} />; break;
    case "newchat": screen = <NewChatScreen back={back} open={openChat} dir={() => go({ s: "directory" })} />; break;
    // back to the chat either way: sent, or given up
    case "forward": screen = <ForwardTo ids={top.ids} from={top.p} onClose={back} onDone={(first) => forwarded({ ...first, open: true })} />; break;
    case "directory": return <Shell dir={dir} k="directory"><Directory onOpen={openChat} onOpenFeed={openChat} onBack={back} /></Shell>;
    case "settings": return <Shell dir={dir} k="settings"><SettingsList onOpen={(tab) => go({ s: "set", tab })} onBack={back} /></Shell>;
    case "set": screen = (
      <>
        <div className="appbar flat"><button className="icon-btn" onClick={back} aria-label="Back"><Icon name="back" /></button><div className="title">{TABS.find((t) => t[0] === top.tab)![1]}</div></div>
        <div className="scr-body"><SettingsSection tab={top.tab} onLink={(tab, input) => go({ s: "link", tab, input })} onOpenChat={openChat} /></div>
      </>
    ); break;
    case "link": screen = (
      <>
        <div className="appbar flat"><button className="icon-btn" onClick={back} aria-label="Back"><Icon name="back" /></button><div className="title">Link a device</div></div>
        <div className="scr-body"><LinkDevice key={top.input || ""} initial={top.tab} input={top.input} onClose={back} onRecovery={() => go({ s: "set", tab: "recovery" })} /></div>
      </>
    ); break;
  }
  if (join) return <Shell dir="enter" k={"join" + join.n}><JoinScreen req={join} /></Shell>;
  return <Shell dir={dir} k={top.s + stack.length}><div className="scr">{screen}</div></Shell>;
}

/** Joining another identity's link, over the whole stack. It holds one
 *  history entry of its own, so the system back button leaves it. */
function JoinScreen({ req }: { req: JoinReq }) {
  const alive = useRef(false);
  useEffect(() => {
    alive.current = true;
    if (history.state?.join !== req.n) {
      const d = (history.state && typeof history.state.hc === "number" ? history.state.hc : 1) as number;
      history.pushState({ hc: d, join: req.n }, "");
    }
    const pop = () => { if (history.state?.join !== req.n) endJoin(); };
    window.addEventListener("popstate", pop);
    return () => {
      alive.current = false;
      window.removeEventListener("popstate", pop);
      // closed by a button: drop the entry (not on StrictMode's re-mount)
      setTimeout(() => { if (!alive.current && history.state?.join === req.n) history.back(); }, 0);
    };
  }, [req.n]);
  return <JoinFlow req={req} />;
}

/** The screen root; the inner .scr is keyed so a push or pop animates it. */
function Shell({ dir, k, children }: { dir: string; k: string; children: React.ReactNode }) {
  return (
    <div className="screen">
      <div className="viewport"><div key={k} className={"scr-anim " + dir} style={{ position: "absolute", inset: 0 }}>{children}</div></div>
      <ThreadPictureModalHost />
      <ImageViewer />
      <SketchHost />
      <Toasts />
    </div>
  );
}
