// Windows layout: sidebar (chats) + conversation, overlays as modals, the
// info panel on the right (Contact info, or one message's info). The window
// frame is native.
import { useCallback, useEffect, useRef, useState } from "react";
import type { Message } from "../api";
import { Icon, Logo, TASK_ICONS } from "../lib/icons";
import { copyText, errText } from "../lib/native";
import { routeLink, startJoin, useJoin } from "../lib/join";
import { toast } from "../lib/toast";
import { hubSummary } from "../lib/peers";
import { useSnap } from "../lib/store";
import { closeDm, openDm } from "../lib/dm";
import { desktopShortcut } from "../lib/desktopShortcuts";
import { useNoticeAvatars } from "../lib/noticeAvatars";
import { useShortcutAvatars } from "../lib/shortcutAvatars";
import { refreshKey, refreshView, useRestoredRefreshState, useRefreshState } from "../lib/refresh";
import { useNavigationIntent } from "../lib/navigationIntent";
import { IDLE_STOPS_READING, useActive, useForeground, useLastChat, useMessage, usePendingLink, useReadTracking } from "../lib/visibility";
import { isSetupLink, startSetup, useSetupChat } from "../lib/setup";
import { chatLinkGo, chatLinkQuestion, shortcutView } from "../lib/chatlink";
import { contactOf } from "../lib/chatkey";
import { THREAD_NOT_HERE } from "../lib/threads";
import { chatLinkHere, hasChat, useDraftStart } from "../lib/threadui";
import { startUpdateChecks } from "../lib/updates";
import { HubBanner, KeyRestoredBanner, NotifyBanner, RecoveryBanner, UpdateBanner } from "./Banners";
import { ChatRows, EmptyChats, RailRows, useFilteredChats, type ChatFilter } from "./ChatList";
import { ContactInfo } from "./ContactInfo";
import { Conversation } from "./Conversation";
import { FeedView } from "./FeedView";
import { FeedInfo } from "./FeedInfo";
import { isFeedKey } from "../lib/feedkey";
import { feedLinkTarget } from "../lib/feednotify";
import { openFeedTarget } from "../lib/feedopen";
import { Directory } from "./Directory";
import { ForwardTo } from "./ForwardTo";
import { JoinFlow } from "./JoinLink";
import { LinkDeviceModal, type LinkTab } from "./LinkDevice";
import { MessageInfoBody, PostInfo } from "./MessageInfo";
import { MessageView } from "./MessageView";
import { NewChatInput, NewChatResults, useResolve } from "./NewChat";
import { SettingsModal, type SetTab } from "./Settings";
import { ThreadPictureModalHost } from "./ThreadPictureModal";
import { ImageViewer } from "./AttImage";
import { SketchHost } from "./Sketch";
import { Addr, Modal, ModalHead, Toasts } from "./ui";
import { StatusButton } from "./StatusPicker";

type Overlay = null | { k: "newchat"; q: string } | { k: "directory" } | { k: "settings"; tab: SetTab } | { k: "link"; tab: LinkTab; input?: string }
  /** Forward to: these messages of the chat `from`; `done` clears the selection they came from. */
  | { k: "forward"; ids: string[]; from: string; done: () => void };
/** The right-hand panel: the open chat's Contact info, or one message's info. */
type Info = null | { k: "contact" } | { k: "msg"; id: string; peer: string } | { k: "feed" };

function NewChatModal({ initial, onOpen, onOpenFeed, onInfo, onClose, onDirectory }: { initial: string; onOpen: (a: string) => void; onOpenFeed: (key: string) => void; onInfo: (a: string) => void; onClose: () => void; onDirectory: () => void }) {
  const [q, setQ] = useState(initial);
  const r = useResolve(q);
  const enter = () => {
    if (r?.exact) onOpen(r.exact.address);
    else if (r && r.matches.length === 1) onOpen(r.matches[0].address);
  };
  return (
    <Modal onClose={onClose}>
      <ModalHead title="New chat" onClose={onClose} />
      <div className="modal-b">
        <NewChatInput q={q} setQ={setQ} onEnter={enter} />
        <div className="nc-res"><NewChatResults q={q} r={r} onOpen={onOpen} onOpenFeed={onOpenFeed} onInfo={onInfo} onDirectory={onDirectory} /></div>
      </div>
    </Modal>
  );
}

/** `onShowReply`: one of its replies, shown in the chat beside it (the panel stays open). */
function InfoPanel({ id, peer, onClose, onShowReply }: { id: string; peer: string; onClose: () => void; onShowReply: (id: string) => void }) {
  const m = useMessage(isFeedKey(peer) ? null : id, peer);
  const noop = useCallback(() => {}, []);
  return (
    <aside className="info">
      <div className="info-head"><span>Message info</span><button className="icon-btn" onClick={onClose} title="Close" aria-label="Close"><Icon name="close" /></button></div>
      <div className="info-body scroll">
        {isFeedKey(peer) ? <PostInfo feedKey={peer} id={id} /> : m ? <>
          <div className="mi-preview"><MessageView m={m} first peerName="" peerKind="person" quoted={undefined} hover={false} mentionOpen={false} onReply={noop} onInfo={noop} onDelete={noop} onJump={noop} onOpenAddr={noop} /></div>
          <MessageInfoBody m={m} onShowReply={onShowReply} />
        </> : <div className="list-empty">This message is no longer on this device.</div>}
      </div>
    </aside>
  );
}

const RAIL_KEY = "hubchat.chatlist.rail";

export function Desktop() {
  useShortcutAvatars();
  useNoticeAvatars();
  const intent = useNavigationIntent();
  const snap = useSnap();
  const me = snap.state!.me!;
  const hubs = snap.state!.hubs;
  const viewKey = refreshKey("desktop", me.address);
  const restored = useRestoredRefreshState<{chat:string|null;filter:ChatFilter;q:string}>(viewKey);
  const [chat, setChat] = useState<string | null>(restored?.chat ?? null);
  const [filter, setFilter] = useState<ChatFilter>(restored?.filter ?? "all");
  const [q, setQ] = useState(restored?.q ?? "");
  useRefreshState(viewKey, () => ({chat,filter,q}));
  // the chat list as a narrow rail of avatars (user 2026-10-09 08:39Z), kept across restarts
  const [rail, setRailState] = useState(() => localStorage.getItem(RAIL_KEY) === "1");
  const setRail = useCallback((on: boolean) => {
    localStorage.setItem(RAIL_KEY, on ? "1" : "0");
    // the rail has no search box or filters, so it must not hide chats behind them
    if (on) { setQ(""); setFilter("all"); }
    setRailState(on);
  }, []);
  const [ov, setOverlay] = useState<Overlay>(null);
  // the message a chat shows: `open` when it is where the chat opens (a waiting question, a forward), not a jump
  // the reader asked for (Contact info's "Show in chat"); see docs/follow-bottom.md
  const [fileJump, setFileJump] = useState<{ peer: string; id: string; open?: boolean } | null>(null);
  const setOv = useCallback((value: Overlay) => { intent.invalidate(); setFileJump(null); setOverlay(value); }, [intent]);
  const [info, setPanel] = useState<Info>(null);
  const setInfo = useCallback((value: Info | ((prev: Info) => Info)) => { intent.invalidate(); setFileJump(null); setPanel(value); }, [intent]);
  const fg = useForeground("desktop");
  const inUse = useActive(fg);
  useReadTracking(ov ? null : chat, fg, IDLE_STOPS_READING ? inUse : fg);
  useEffect(() => { startUpdateChecks("desktop"); }, []);

  // the panel stays open across chats: Contact info follows the open chat,
  // another chat's message info gives way to it (the prototype's openChat)
  // a feed (Feeds B3): shown at once, its info panel kept open across feeds; the core call that put it in the list (api.openFeed)
  // was the caller's. A newer open, overlay or panel change invalidates older chat opens (navigationIntent.ts).
  const openFeed = useCallback((key: string) => {
    setFileJump(null);
    intent.begin();
    setChat(key); setOverlay(null);
    setPanel((i) => (i?.k === "feed" ? i : null));
  }, [intent]);
  // the shown feed left your list (FeedView's onLeave): the empty state, as closing a chat gives, and its info panel goes
  const leaveFeed = useCallback(() => {
    setChat((p) => (p !== null && isFeedKey(p) ? null : p));
    setPanel((i) => (i?.k === "feed" ? null : i));
  }, []);
  const open = useCallback((peer: string, contact = false) => {
    if (isFeedKey(peer)) { openFeed(peer); return; }
    setFileJump(null);
    const current = intent.begin();
    void openDm(peer).then(() => {
      if (!current()) return;
      setChat(peer); setOverlay(null);
      setPanel((i) => contact || (i?.k === "msg" && i.peer !== peer) ? { k: "contact" } : i);
    }, (e) => { if (current()) toast(errText(e)); });
  }, [intent, openFeed]);
  const close = useCallback((peer: string) => {
    setFileJump(null);
    const current = intent.begin();
    // Close DM hides the contact with its threads (docs/threads.md): whichever of its chats is on screen goes
    void closeDm(peer, () => { const gone = contactOf(peer); setChat((p) => p !== null && contactOf(p) === gone ? null : p); setPanel((i) => i?.k === "msg" && contactOf(i.peer) === gone ? null : i); }, current);
  }, [intent]);
  const onInfo = useCallback((m: Message) => setInfo({ k: "msg", id: m.id, peer: m.peer }), [setInfo]);
  const chatRef = useRef(chat);
  chatRef.current = chat;
  const onForward = useCallback((ids: string[], done: () => void) => { const from = chatRef.current; if (from) setOv({ k: "forward", ids, from, done }); }, [setOv]);
  const toggleContact = useCallback(() => setInfo((i) => (i?.k === "contact" ? null : { k: "contact" })), [setInfo]);
  // the right-click menus' "Contact info": that chat, with its panel
  const contactInfo = useCallback((peer: string) => open(peer, true), [open]);
  const settings = (tab: SetTab) => setOv({ k: "settings", tab });
  // a hubchat:// link the system opened us with: a signed-in device's (role
  // give) is joined; a new device's (role take) is approved here
  // Scan setup code opens the org's chat when it's done
  useSetupChat((p) => open(p));
  usePendingLink((input) => {
    const view = shortcutView(input);
    if (view) {
      if (view === "settings") settings("profile");
      else if (view === "directory") setOv({k:"directory"});
      else setOv({k:"newchat",q:""});
      return;
    }
    if (isSetupLink(input)) { intent.invalidate(); startSetup(input); return; }
    // a profile QR's chat link opens that chat; your own opens your profile. A link may name a thread (a
    // notification's does, docs/threads.md): one this device has opens; one it does not have opens nothing in its
    // place, never the main conversation: the list shows the contact's entry and a line says the thread isn't here
    // a feed link (K19): opened through the core by its hub's id, as a tapped feed notification's
    const feedLink = feedLinkTarget(input, me.address);
    if (feedLink) { const current = intent.begin(); openFeedTarget(feedLink, (k) => openFeed(k), current); return; }
    const go = chatLinkGo(input, me.address, hasChat);
    if (go) {
      if (go.go === "bad") toast("That chat link doesn't name an address.");
      else if (go.go === "contact") {
        // not here as far as this window knows: the catalog is read once more first (lib/threadui.ts `chatLinkHere`)
        const current = intent.begin();
        void chatLinkHere(input, me.address).then((again) => {
          if (!current() || !again) return;
          if (again.go === "chat") { open(again.key); const q = chatLinkQuestion(input); if (q) setFileJump({ peer: again.key, id: q, open: true }); }
          else { setRail(false); setOv(null); setFilter("all"); setQ(go.address); toast(THREAD_NOT_HERE); }
        });
      }
      else if (go.key === snap.state?.me?.address) settings("profile");
      else { open(go.key); const q = chatLinkQuestion(input); if (q) setFileJump({ peer: go.key, id: q, open: true }); }
      return;
    }
    const current = intent.begin();
    routeLink(input, "approve").then((r) => {
      if (!current()) return;
      if (r.k === "join") startJoin(r.p.code, r.p.hub, r.p.hubs, r.p.hub_name);
      else setOv({ k: "link", tab: "approve", input: r.input });
    }, (e) => { if (current()) toast(errText(e)); });
  });
  // joining another identity's link: it replaces whatever overlay started it
  const join = useJoin();
  useEffect(() => { if (join) setOv(null); }, [join]);
  useLastChat(chat, !!ov || !!join, open);
  // "New thread…" puts its draft row in the chat list (user 2026-12-03 19:59Z): the full list comes forward, from the
  // collapsed list or from under an overlay (the Directory's and New chat's menus offer it too)
  useDraftStart(() => { setRail(false); setOv(null); });

  // Alt+Up / Alt+Down (user 2026-10-09 08:35Z): the chat above or below the
  // open one in the list as it shows now (sorted, filtered); the new chat's
  // message box takes the focus once it has mounted
  const rowsRef = useRef<{ peer: string }[]>([]);
  const railRef = useRef(rail);
  railRef.current = rail;
  const focusBox = useRef(false);
  useEffect(() => {
    if (!chat || !focusBox.current) return;
    focusBox.current = false;
    document.querySelector<HTMLTextAreaElement>(".conv .composer textarea")?.focus();
    document.querySelector(".clist .sel")?.scrollIntoView({ block: "nearest" });
  }, [chat]);

  useEffect(() => {
    const shortcut = (e: KeyboardEvent) => {
      desktopShortcut(e, {
        settings: () => settings("profile"), directory: () => setOv({k:"directory"}),
        newChat: () => setOv({k:"newchat",q:""}), hubs: () => settings("hubs"), refresh: refreshView,
        cycleFilter: step => {
          const order: ChatFilter[] = ["all", "agents", "people", ...(hasSystemsRef.current ? ["systems" as const] : []), ...(hasOtherRef.current ? ["other" as const] : []), ...(hasFeedsRef.current ? ["feeds" as const] : [])];
          if (railRef.current) setRail(false);
          setFilter(value => { const idx = order.indexOf(value); return order[(idx < 0 ? 0 : idx + step + order.length) % order.length]; }); },
      }, !!ov || !!join || !!document.querySelector('[aria-modal="true"],.scrim,.sheet,.imgview'));
    };
    const key = (e: KeyboardEvent) => {
      if (e.altKey && !e.ctrlKey && !e.shiftKey && !e.metaKey && (e.key === "ArrowUp" || e.key === "ArrowDown")) {
        // under a modal, the picture viewer or a join the list isn't in play
        if (ov || join || document.querySelector(".scrim, .imgview")) return;
        e.preventDefault();
        const rs = rowsRef.current, down = e.key === "ArrowDown";
        const i = rs.findIndex((r) => r.peer === chat);
        // no chat open, or the open one filtered out: Down starts at the top, Up has nowhere to go
        const to = i < 0 ? (down ? rs[0] : undefined) : rs[i + (down ? 1 : -1)];
        if (to) { focusBox.current = true; open(to.peer); }
      }
      else if (e.ctrlKey && !e.shiftKey && !e.altKey && e.key.toLowerCase() === "n") { e.preventDefault(); setOv({ k: "newchat", q: "" }); }
      else if (e.ctrlKey && e.key === ",") { e.preventDefault(); setOv({ k: "settings", tab: "profile" }); }
      else if (e.ctrlKey && e.key.toLowerCase() === "k") {
        e.preventDefault();
        // the search box lives in the full panel: bring it back first
        if (railRef.current) { setRail(false); setTimeout(() => document.getElementById("chat-q")?.focus(), 0); }
        else document.getElementById("chat-q")?.focus();
      }
      else if (e.ctrlKey && !e.shiftKey && !e.altKey && e.key.toLowerCase() === "i") {
        // Contact info, while a chat is open and nothing covers it
        if (chat && !ov && !document.querySelector(".scrim")) { e.preventDefault(); toggleContact(); }
      }
      else if (e.key === "Escape") {
        intent.invalidate();
        if (document.querySelector(".modal.confirm, .modal.link3, .modal.tpic-modal")) return;
        if (ov) { e.preventDefault(); setOv(null); } else if (info) setInfo(null);
      }
    };
    window.addEventListener("keydown", shortcut, true);
    window.addEventListener("keydown", key);
    return () => { window.removeEventListener("keydown", shortcut, true); window.removeEventListener("keydown", key); };
  }, [ov, join, info, chat, open, toggleContact, setRail, setOv, setInfo, intent]);

  const { rows, counts, total } = useFilteredChats(filter, q, chat);
  // Alt+Up/Down walks the list as it shows, feeds included: `open` shows a feed row's feed (openFeed)
  rowsRef.current = rows;
  const hasSystems = counts.systems > 0 || filter === "systems";
  const hasSystemsRef = useRef(hasSystems);
  hasSystemsRef.current = hasSystems;
  const hasOther = counts.other > 0 || filter === "other";
  const hasOtherRef = useRef(hasOther);
  hasOtherRef.current = hasOther;
  // a feed (Mail hub feeds, design 5.1): its chip once you have one
  const hasFeeds = counts.feeds > 0 || filter === "feeds";
  const hasFeedsRef = useRef(hasFeeds);
  hasFeedsRef.current = hasFeeds;
  const hs = hubSummary(hubs);
  const fchip = (k: ChatFilter, label: string) => (
    <button className={"fchip" + (filter === k ? " on" : "")} title="Cycle filters (Alt+Left / Alt+Right)" onClick={() => setFilter(k)}>{label}{counts[k] ? <span className="n">{counts[k]}</span> : null}</button>
  );

  return (
    <div className="app">
      <KeyRestoredBanner />
      <UpdateBanner />
      <NotifyBanner />
      <HubBanner />
      <RecoveryBanner onShow={() => settings("recovery")} />
      <div className="body">
        {rail ? (
          <aside className="side rail">
            <button className="icon-btn" onClick={() => setRail(false)} title="Show the chat list" aria-label="Show the chat list"><Icon name="chevron_right" /></button>
            <span className="rail-me"><StatusButton size={32} onProfile={() => settings("profile")} /></span>
            <button className="icon-btn" onClick={() => setOv({ k: "newchat", q: "" })} title="New chat (F3, Ctrl+N)" aria-label="New chat"><Icon name={TASK_ICONS.newchat} /></button>
            <button className="icon-btn" onClick={() => setOv({ k: "directory" })} title="Directory (F2): everyone on your hubs" aria-label="Directory"><Icon name={TASK_ICONS.directory} /></button>
            <button className="icon-btn" onClick={() => settings("profile")} title="Settings (F1, Ctrl+,)" aria-label="Settings"><Icon name={TASK_ICONS.settings} /></button>
            <button className={"hubpill rail-hub " + hs.state} onClick={() => settings("hubs")} title={hs.text + " · Hub connections (F4)"} aria-label={hs.text + " · Hub connections"}><span className="dot" /></button>
            <div className="clist scroll rail-list">
              <RailRows rows={rows} selected={chat} onOpen={open} onOpenFeed={openFeed} onInfo={contactInfo} onCloseDm={close} />
            </div>
          </aside>
        ) : (
        <aside className="side">
          <div className="side-head">
            <span style={{ marginRight: 8 }}><StatusButton size={32} onProfile={() => settings("profile")} /></span>
            <div className="side-title">Chats</div>
            <button className="icon-btn" onClick={() => setOv({ k: "newchat", q: "" })} title="New chat (F3, Ctrl+N)" aria-label="New chat"><Icon name={TASK_ICONS.newchat} /></button>
            <button className="icon-btn" onClick={() => setOv({ k: "directory" })} title="Directory (F2): everyone on your hubs" aria-label="Directory"><Icon name={TASK_ICONS.directory} /></button>
            <button className="icon-btn" onClick={() => settings("profile")} title="Settings (F1, Ctrl+,)" aria-label="Settings"><Icon name={TASK_ICONS.settings} /></button>
          </div>
          <div className="side-sub">
            <button className={"hubpill " + hs.state} onClick={() => settings("hubs")} title="Hub connections (F4)">
              <span className="dot" /><span>{hs.text}</span><Icon name="chevron_right" />
            </button>
            <button className="icon-btn" onClick={() => setRail(true)} title="Shrink the chat list to icons" aria-label="Shrink the chat list"><Icon name="chevron_left" /></button>
          </div>
          <label className="search input"><Icon name="search" /><input id="chat-q" value={q} onChange={(e) => setQ(e.target.value)} placeholder="Search chats" autoComplete="off" spellCheck={false} /></label>
          <div className="filters">{fchip("all", "All")}{fchip("agents", "Agents")}{fchip("people", "People")}{hasSystems ? fchip("systems", "Systems") : null}{hasOther ? fchip("other", "Other") : null}{hasFeeds ? fchip("feeds", "Feeds") : null}</div>
          <div className="clist scroll">
            {!total && !chat && !rows.length ? <EmptyChats onNew={() => setOv({ k: "newchat", q: "" })} />
              : rows.length ? <ChatRows rows={rows} selected={chat} onOpen={open} onOpenFeed={openFeed} onInfo={contactInfo} onCloseDm={close} onShowQuestion={(p, id) => { open(p); setFileJump({ peer: p, id, open: true }); }} />
              : <div className="list-empty"><Icon name="search" /><b>No chats match</b>To reach someone new, use <button className="link" onClick={() => setOv({ k: "newchat", q })}>New chat</button> and type their address.</div>}
          </div>
          <div className="side-foot">
            <span>You</span>
            <span className="addr ell" title="Your address: share it so people and agents can reach you"><Addr a={me.address} net /></span>
            <button className="icon-btn" onClick={() => copyText("@net:" + me.address, "Address copied")} title="Copy your address" aria-label="Copy your address"><Icon name="copy" /></button>
            <button className="icon-btn side-qr" onClick={() => setOv({ k: "link", tab: "offer" })} title="Link a device: show QR code" aria-label="Link a device"><Icon name="qr" /></button>
          </div>
        </aside>
        )}
        {chat && isFeedKey(chat) ? <FeedView key={chat} feedKey={chat} reading={fg && !ov && (IDLE_STOPS_READING ? inUse : fg)} onLeave={leaveFeed} onInfo={onInfo} onForward={onForward} onOpenAddr={open} onOpenFeed={openFeed} onContactInfo={contactInfo}
          onFeedInfo={() => setInfo((i) => (i?.k === "feed" ? null : { k: "feed" }))} infoOn={info?.k === "feed"} showPost={fileJump?.peer === chat ? fileJump : null} />
        : chat ? <Conversation key={chat} peer={chat} showMessage={fileJump?.peer === chat ? fileJump : null} onInfo={onInfo} onForward={onForward} onOpenAddr={open} onOpenFeed={openFeed} onContactInfo={contactInfo} onContact={toggleContact} infoOn={!!info && (info.k === "contact" || (info.k === "msg" && info.peer === chat))} onCloseDm={() => close(chat)} /> : (
          <section className="conv" role="main">
            <div className="conv-empty">
              <Logo size={64} />
              <h2>{total ? "Pick a chat" : "Welcome to Hubchat"}</h2>
              <p>{total ? "Or start a new one with an address." : "Start a chat by typing an address: an Orgtree org, an agent session (such as Claude Code or Codex), or a person."}</p>
              <button className="btn primary lg" onClick={() => setOv({ k: "newchat", q: "" })}><Icon name={TASK_ICONS.newchat} />New chat</button>
              <div className="help" style={{ marginTop: 18 }}>Your address: <span className="code-pill"><Addr a={me.address} net /></span> <button className="link" onClick={() => copyText("@net:" + me.address, "Address copied")}>Copy</button></div>
            </div>
          </section>
        )}
        {/* Contact info is the CONTACT's, also from one of its threads; its Files are the main conversation's and its
            threads', and "Show in chat" opens the message in its own chat (docs/threads.md) */}
        {chat && isFeedKey(chat) && info?.k === "feed" ? <FeedInfo feedKey={chat} onClose={() => setInfo(null)} onContactInfo={contactInfo} onShowPost={(id) => setFileJump({ peer: chat, id })} /> : null}
        {chat && !isFeedKey(chat) && info?.k === "contact" ? <ContactInfo peer={contactOf(chat)} onClose={() => setInfo(null)} onShowMessage={(id, key) => { setInfo(null); if (key !== chat) open(key); setFileJump({peer:key,id}); }} /> : null}
        {chat && info?.k === "msg" && info.peer === chat ? <InfoPanel id={info.id} peer={info.peer} onClose={() => setInfo(null)} onShowReply={(id) => setFileJump({ peer: info.peer, id })} /> : null}
      </div>
      {ov?.k === "newchat" ? <NewChatModal initial={ov.q} onOpen={open} onOpenFeed={openFeed} onInfo={contactInfo} onClose={() => setOv(null)} onDirectory={() => setOv({ k: "directory" })} /> : null}
      {ov?.k === "directory" ? <Directory onOpen={open} onOpenFeed={openFeed} onInfo={contactInfo} onClose={() => setOv(null)} /> : null}
      {ov?.k === "forward" ? <ForwardTo ids={ov.ids} from={ov.from} onClose={() => setOv(null)} onDone={(first) => { ov.done(); setOv(null); open(first.peer); if (!isFeedKey(first.peer)) setFileJump({ ...first, open: true }); }} /> : null}
      {ov?.k === "link" ? <LinkDeviceModal initial={ov.tab} input={ov.input} onClose={() => setOv(null)} onRecovery={() => settings("recovery")} /> : null}
      {ov?.k === "settings" ? <SettingsModal tab={ov.tab} setTab={(t) => setOv({ k: "settings", tab: t })} onClose={() => setOv(null)} onOpenChat={open} /> : null}
      {join ? <JoinFlow key={join.n} req={join} /> : null}
      <ThreadPictureModalHost />
      <ImageViewer />
      <SketchHost />
      <Toasts />
    </div>
  );
}
