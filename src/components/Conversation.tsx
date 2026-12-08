import { FileBackgroundBanner } from "./Banners";
// A conversation: header, hub banner, timeline (oldest to newest, day
// dividers, grouped bubbles) and the composer. On desktop, files dropped on
// it are attached.
import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { api, type Message, type SetupState } from "../api";
import { shownText } from "../lib/translation";
import { Icon } from "../lib/icons";
import { useFileDrop } from "../lib/drop";
import { bytes, dayLabel, dayStart, MAX_FILES } from "../lib/format";
import { copyText, errText } from "../lib/native";
import { isOverlayOrMenuOpen, openMenu } from "../lib/ctxmenu";
import { mentionWireToken } from "../lib/mentions";
import { displayName, hubByUrl, hubName, hubStatusText, kindInfo, kindOf, limitFor, msgTime, notOnYourHubs, offlineNote, peerHubs, dmPresence, preview, threadLastSeen, viaHub } from "../lib/peers";
import { scanSetup } from "../lib/setup";
import { getSnap, isLocalId, refreshChats, useMessages, useSendRoute, useSnap, useTyping } from "../lib/store";
import { FORWARD_MAX_MESSAGES } from "../lib/forward";
import { replyIds } from "../lib/replies";
import { cardOf, answerNotes, cardKnown, isOpen, isSettled, settlement, type CardState } from "../lib/questions";
import { addReplies, loadDraftAnswers, noteThreadOf, pick, removeReply, sentDraftAnswers, setReplies, unpick, useDraftAnswers } from "../lib/answers";
import { toast } from "../lib/toast";
import { UNSEND_LABEL, canCancelMessage, cancelSend } from "../lib/cancelsend";
import { markReadEntry, onMarkedRead } from "../lib/markread";
import { REFETCH_LABEL, refetchChat } from "../lib/refetch";
import { Composer, type ComposerApi } from "./Composer";
import { BlockBar, LockBar, blockEntry } from "./Block";
import { canMessage } from "../lib/lockdown";
import { refreshKey, useRestoredRefreshState, useRefreshState } from "../lib/refresh";
import { HubHelpLink } from "./HubHelp";
import { HubChip, pickMoveTarget, routeLabel, routeVia } from "./HubPicker";
import { MessageView } from "./MessageView";
import { Addr, KindChip, KindGlyph, NoteCard, PeerAvatar, PresText, ThreadMark, pressKeys, useIsWindowsDesktop, useNow, useOs, usePlatform, useSeenTick } from "./ui";
import { contactOf, isLeftover, shownThread, threadOf } from "../lib/chatkey";
import { chatLink } from "../lib/chatlink";
import { useLocalOrgtree } from "../lib/localOrgtree";
import { threadMention } from "../lib/orgtreeRefs";
import { QUICK_EMOJIS, canReactOn, nextReactionOp } from "../lib/reactions";
import { recordRecentEmoji, type AnchorRect } from "../lib/emojiPicker";
import { EmojiPicker } from "./EmojiPicker";
import { findThread, threadNames, threadPictureWhyNot, threadStatus, THREAD_CLOSED_NOTE, THREAD_GONE_NOTE, THREAD_LEFT_NOTE } from "../lib/threads";
import { newThreadEntry, openThreadPictureModal, setThreadOpen, threadOpenEntry, threadPictureEntries } from "../lib/threadui";

const GROUP_GAP = 5 * 60000;
/** Loaded rows past which returning to the newest message drops the older ones, and how many it keeps. */
export const TRIM_AT = 300;
export const TRIM_KEEP = 100;
const NONE: Message[] = [];

interface Props {
  peer: string;
  onBack?: () => void;
  onInfo: (m: Message) => void;
  onOpenAddr: (address: string) => void;
  /** This chat (`thread`, its key) is a thread that is closed: show its contact's main conversation (`contact`) IN
   *  ITS PLACE. A window with a screen stack gives it (Android.tsx): opening the main conversation on top would
   *  leave the closed thread under it for Back to return to. Without it the contact's conversation is opened as any
   *  other is. */
  onLeaveClosed?: (thread: string, contact: string) => void;
  /** Desktop: an address in a message offers that contact's Contact info. */
  onContactInfo?: (address: string) => void;
  /** Contact info: desktop toggles the panel, Android opens the screen. */
  onContact?: () => void;
  /** Desktop: the info panel is open (its header button shows it). */
  infoOn?: boolean;
  /** Android: the app bar's menu (Contact info, Copy address). */
  onMenu?: () => void;
  /** Close this DM while retaining its history. */
  onCloseDm?: () => void;
  /** Forward these messages (timeline order) to other chats: the layout opens Forward to. `done` runs once they
   *  were sent, so the selection they came from goes. */
  onForward?: (ids: string[], done: () => void) => void;
  /** Contact info requests a scroll/highlight, including an older page. A new
   *  object permits repeating the same target after reopening the panel. */
  showMessage?: { id: string } | null;
}

export function Conversation({ peer, onBack, onInfo, onOpenAddr, onLeaveClosed, onContactInfo, onContact, infoOn, onMenu, onCloseDm, onForward, showMessage }: Props) {
  const platform = usePlatform();
  const isWin = useIsWindowsDesktop();
  const localOrgs = useLocalOrgtree(platform === "desktop").orgs;
  const snap = useSnap();
  const hubs = snap.state?.hubs || [];
  // The chat is the contact's main conversation or one of its threads (lib/chatkey.ts, docs/threads.md): `peer` is
  // its key, and whatever is about the CONTACT (name, picture, presence, blocks) goes by the contact's address.
  const contact = contactOf(peer), threadName = threadOf(peer);
  const c = snap.byAddr.get(contact);
  const name = displayName(c, contact);
  // a thread as our hubs know it; once the catalog was read without it, none of them holds it any more (history only)
  const threadInfo = threadName ? findThread(snap.threads, peer) : undefined;
  const threadGone = !!threadName && snap.threadsReady && !threadInfo;
  // Closed, or nothing (lib/threads.ts): beside the thread's name; the presence and "last seen" stay the contact's
  const tstatus = threadName && (threadInfo || snap.threadsReady) ? threadStatus(threadInfo) : null;
  // Only open threads show (user 2026-12-04: "if its visible on hubchat, its open, if its not open, it isnt
  // visible"): a thread that is closed while it is on screen, or that a link opened closed, gives way to its
  // contact's main conversation. (A thread no hub holds any more is history, not a closed thread: it stays.)
  const closedNow = !!threadName && !!threadInfo && !threadInfo.open;
  useEffect(() => {
    if (!closedNow) return;
    if (onLeaveClosed) onLeaveClosed(peer, contact); else onOpenAddr?.(contact);
  }, [closedNow, peer, contact, onOpenAddr, onLeaveClosed]);
  // `@thread:` chips (lib/orgtreeRefs.ts): who is reading, and which threads this device has with this contact. One
  // object for the rows until a thread's NAME joins or leaves: a status that moves must not re-render every row.
  const myAddress = snap.state?.me?.address ?? "";
  const threadKeys = threadNames(snap.threads, contact).join("\n");
  const ownThreads = useMemo(() => { const names = new Set(threadKeys ? threadKeys.split("\n") : []); return { me: myAddress, has: (t: string) => names.has(t) }; }, [threadKeys, myAddress]);
  // they are writing to us now (hub feature `typing`)
  const typingNow = useTyping(peer);
  const kind = kindOf(c);
  const refreshId = refreshKey("timeline", snap.state?.me?.address ?? "", peer);
  const refreshed = useRestoredRefreshState<{count:number;top:number;pinned:boolean}>(refreshId);
  const restoreScroll = useRef(refreshed);
  const { msgs, loaded, reload, refresh, more, loadingOlder, loadOlder, unreachable, retryOlder, trim } = useMessages(peer, refreshed?.count || undefined);
  // what the next message answers: the messages it replies to and the
  // options picked on question cards, kept per chat across restarts
  const pending = useDraftAnswers(peer);
  useEffect(() => { void loadDraftAnswers(peer); }, [peer]);
  // selected messages, in the order they were picked (Android long-press, desktop Ctrl+click)
  const [sel, setSel] = useState<string[]>([]);
  // desktop keyboard: the message Shift+Tab has highlighted (R replies to it)
  const [hl, setHl] = useState<string | null>(null);
  const hlRef = useRef(hl);
  hlRef.current = hl;
  const [extra, setExtra] = useState<Record<string, Message | null>>({});
  const tl = useRef<HTMLDivElement>(null);
  const pinned = useRef(true);
  const lastTop = useRef(0); // the timeline's scrollTop at its last scroll event
  const jumpHold = useRef(false);
  // the user's own scrolling gesture (touch, wheel, keys, the scrollbar) and its momentum: while it lasts, a scroll
  // event is the user's, however small (docket hubchat-mobile-chat-sticks-to-the-bottom-too-har)
  const touching = useRef(false);
  const gestureUntil = useRef(0);
  useRefreshState(refreshId, () => ({count:msgs.length,top:tl.current?.scrollTop ?? 0,pinned:pinned.current}));
  const [far, setFar] = useState(false);
  const newMark = useRef<{ peer: string; id: string | null } | null>(null);
  const [, setNewMarkCleared] = useState(0);
  useEffect(() => onMarkedRead(peer, () => {
    newMark.current = { peer, id: null };
    setNewMarkCleared((n) => n + 1);
  }), [peer]);

  useEffect(() => { setSel([]); setHl(null); pinned.current = true; }, [peer]);

  // Scan setup code: where linking this address with the org stands (a
  // chat-level note, hubchat-opus 11:38Z), read again as messages come
  const [setup, setSetup] = useState<SetupState | null>(null);
  useEffect(() => {
    // linking is the org's own conversation: a thread shows no setup note
    if (threadName) return;
    let live = true;
    api.setupStatus(contact).then((s) => { if (live) setSetup(s); }, () => {});
    return () => { live = false; };
  }, [contact, threadName, msgs.length]);

  // "N new messages": where the unread messages began when the chat opened
  // (taken from the chat list's count, which a quick mark-read can't race)
  const [unreadAtOpen] = useState(() => snap.chats.find((x) => x.peer === peer)?.unread ?? 0);
  if (loaded && newMark.current?.peer !== peer) {
    const inc = msgs.filter((m) => !m.outgoing);
    const firstUnseen = msgs.find((m) => !m.outgoing && !m.seen)?.id ?? null;
    newMark.current = { peer, id: unreadAtOpen > 0 && inc.length >= unreadAtOpen ? inc[inc.length - unreadAtOpen].id : firstUnseen };
  }

  // reply quotes: from this chat, else fetched once by id
  const byId = useMemo(() => new Map(msgs.map((m) => [m.id, m])), [msgs]);
  const pos = useMemo(() => new Map(msgs.map((m, i) => [m.id, i])), [msgs]);
  useEffect(() => {
    const want = [...msgs.flatMap(replyIds), ...pending.replies, ...Object.keys(pending.picks)];
    const missing = [...new Set(want)].filter((id) => !byId.has(id) && !(id in extra));
    if (!missing.length) return;
    let live = true;
    Promise.all(missing.map((id) => api.message(id).then((r) => [id, r] as const, () => [id, null] as const))).then((rs) => {
      if (live) setExtra((x) => ({ ...x, ...Object.fromEntries(rs) }));
    });
    return () => { live = false; };
  }, [msgs, byId, extra, pending]);
  // a multi-reply's quotes, made once per change so the bubbles stay memoized
  const quoteLists = useMemo(() => {
    const out = new Map<string, (Message | null | undefined)[]>();
    for (const m of msgs) { const ids = replyIds(m); if (ids.length > 1) out.set(m.id, ids.map((id) => byId.get(id) ?? extra[id])); }
    return out;
  }, [msgs, byId, extra]);
  // question cards: each one's state, from the page and from the store's
  // first answer to every card held here (a card or its answer may lie
  // beyond the page), and what each reply did to them
  const asked = useMemo(() => [...new Set([
    ...Object.keys(pending.picks), ...pending.replies, ...msgs.flatMap(replyIds),
    ...msgs.filter((m) => m.kind === "question").map((m) => m.id).reverse(),
  ])], [msgs, pending]);
  const [found, setFound] = useState<{ peer: string; msgs: Message[] }>({ peer: "", msgs: NONE });
  useEffect(() => {
    let live = true;
    // nothing new (no cards yet: NONE again) keeps the state, so no re-render
    (asked.length ? api.cardAnswers(peer, asked) : Promise.resolve(NONE)).then((r) => { if (live) setFound((f) => (f.peer === peer && f.msgs === r ? f : { peer, msgs: r })); }, (e) => console.warn("hc_card_answers", e));
    return () => { live = false; };
  }, [peer, asked]);
  const held = found.peer === peer ? found.msgs : NONE;
  const settled = useMemo(() => settlement(msgs, held), [msgs, held]);
  // a card whose state didn't change keeps its object, so its row doesn't
  // re-render when another message comes (every question row did)
  const lastCards = useRef(settled.states);
  const cards = useMemo(() => {
    const prev = lastCards.current, next = new Map(settled.states);
    for (const [id, st] of next) { const old = prev.get(id); if (old && sameCard(old, st)) next.set(id, old); }
    lastCards.current = next;
    return next;
  }, [settled]);
  const notes = useMemo(() => answerNotes(msgs, cards, held), [msgs, cards, held]);
  const open = useCallback((id: string) => isOpen(settled, id), [settled]);
  const cardState = useCallback((id: string) => cardKnown(settled, id), [settled]);
  const replies = useMemo(() => pending.replies.map((id) => byId.get(id) ?? extra[id]).filter((m): m is Message => !!m), [pending.replies, byId, extra]);
  // picks wait only on cards the store shows open: one answered meanwhile
  // (say on another device) drops them, one not known yet waits
  const picked = useMemo(() => Object.entries(pending.picks).flatMap(([id, labels]) => {
    const m = byId.get(id) ?? extra[id], card = m ? cardOf(m) : null;
    if (!m || !card || m.outgoing || !open(id)) return [];
    const l = card.options.filter((o) => labels.includes(o));
    return l.length ? [{ card: m, labels: l }] : [];
  }), [pending.picks, byId, extra, open]);
  useEffect(() => {
    const done = Object.keys(pending.picks).filter((id) => isSettled(settled, id));
    if (done.length) unpick(peer, done);
  }, [settled, pending.picks, peer]);
  // The rows' callbacks read the latest draft and messages through a ref: a
  // callback that changed with every new message would re-render every row.
  const latest = useRef({ pending, byId, extra });
  latest.current = { pending, byId, extra };
  const onPick = useCallback((m: Message, label: string) => {
    const { pending, byId, extra } = latest.current;
    const targets = [...pending.replies, ...Object.keys(pending.picks)].map(id => byId.get(id) ?? extra[id]);
    if (m.peer !== peer || targets.some(q => !q || q.peer !== peer)) { toast("A multi-reply can only answer messages in this chat."); return; }
    const card = cardOf(m); if (card) pick(peer, m.id, label, card.multiple);
  }, [peer]);

  // keep pinned to the newest message while at the bottom
  useLayoutEffect(() => {
    const el = tl.current; if (!el || !loaded) return;
    if (restoreScroll.current) {
      const saved = restoreScroll.current; restoreScroll.current = undefined;
      pinned.current = saved.pinned; el.scrollTop = saved.pinned ? el.scrollHeight : saved.top;
      el.dataset.opened = peer; return;
    }
    const nm = newMark.current?.id && document.getElementById("m-" + newMark.current.id);
    if (nm && pinned.current === true && el.dataset.opened !== peer) { el.scrollTop = Math.max(0, nm.offsetTop - 120); pinned.current = false; }
    else if (pinned.current) el.scrollTop = el.scrollHeight;
    el.dataset.opened = peer;
  }, [msgs, loaded, peer, replies]);
  useEffect(() => {
    const el = tl.current; if (!el || !window.ResizeObserver) return;
    const ro = new ResizeObserver(() => { if (pinned.current) el.scrollTop = el.scrollHeight; });
    ro.observe(el); if (el.firstElementChild) ro.observe(el.firstElementChild);
    return () => ro.disconnect();
  }, [peer]);
  // older history a page at a time, as the top comes near (user 23:46Z),
  // keeping what is on screen where it was
  // The anchor is the first message in view and how far below the top it
  // sits: it stays there however the rest of the timeline changes height
  // meanwhile. (Keeping the distance from the bottom lost a jump's original
  // when rows below it changed in the same commit, coordinator 2026-11-23.)
  // It holds until the older page is in (the oldest row changes).
  // the message a jump just showed: an older page arriving during the jump's smooth scroll keeps it centred
  // (restoring the anchor stops the smooth scroll midway: a question card was left ~59 px above the top,
  // docket hubchat-desktop-jumping-to-a-waiting-question-ca)
  const flashed = useRef<{ el: HTMLElement; until: number } | null>(null);
  // `done`: the page is in. An anchor whose page brought no row of its own (every row was shown already: a row
  // sync moved earlier, a hub's clock ahead of ours) goes then, or it would hold every later change of the list
  // (a send) where the page was asked for (docket hubchat-on-the-frame-sending-a-message-jumps-the).
  const anchor = useRef<({ id: string; off: number } | { h: number; t: number }) & { first: string | undefined; done?: boolean } | null>(null);
  const olderBusy = useRef(false);
  const oldest = useRef<string | undefined>(undefined);
  oldest.current = msgs[0]?.id;
  const older = useCallback(() => {
    const el = tl.current; if (!el || olderBusy.current) return;
    olderBusy.current = true;
    const top = el.getBoundingClientRect().top;
    const inView = [...el.querySelectorAll<HTMLElement>(".tl-inner > [id^='m-']")].find((r) => r.getBoundingClientRect().bottom > top);
    anchor.current = inView ? { id: inView.id, off: inView.getBoundingClientRect().top - top, first: oldest.current } : { h: el.scrollHeight, t: el.scrollTop, first: oldest.current };
    void loadOlder().then((p) => { if (!p.length) anchor.current = null; else if (anchor.current) anchor.current.done = true; }).finally(() => { olderBusy.current = false; });
  }, [loadOlder]);
  useLayoutEffect(() => {
    const el = tl.current, a = anchor.current;
    if (!el || !a) return;
    if (msgs[0]?.id !== a.first) anchor.current = null;
    else if (a.done) { anchor.current = null; return; }
    if ("id" in a) {
      const row = document.getElementById(a.id);
      if (row) el.scrollTop += row.getBoundingClientRect().top - el.getBoundingClientRect().top - a.off;
    } else el.scrollTop = el.scrollHeight - a.h + a.t;
    const f = flashed.current;
    if (f && jumpHold.current && f.el.isConnected && performance.now() < f.until) f.el.scrollIntoView({ block: "center", behavior: "auto" });
  }, [msgs]);
  // a hub whose older messages couldn't be loaded is back: go on from it
  const backOnline = unreachable.some((u) => hubByUrl(hubs, u)?.state === "connected");
  useEffect(() => {
    if (!backOnline) return;
    retryOlder();
    // at the top of a full view no scroll would ask: load now
    const el = tl.current;
    if (el && el.scrollTop < 400) older();
  }, [backOnline]); // eslint-disable-line react-hooks/exhaustive-deps
  // a short page that doesn't fill the view: the next one, so it can scroll
  useEffect(() => {
    const el = tl.current;
    if (el && loaded && more && !loadingOlder && el.scrollHeight <= el.clientHeight + 40) older();
  }, [loaded, more, loadingOlder, msgs, older]);
  // Back at the newest message after scrolling far back: the older pages are
  // dropped again (they load again on scroll), so a long history read once
  // doesn't stay mounted and slow everything after (user 2026-11-23). Not while
  // a selection, a highlighted message or a jump needs older rows.
  const trimNow = () => {
    if (pinned.current && msgs.length > TRIM_AT && !sel.length && !hl && !jumpTo.current && !loadingOlder && !olderBusy.current) trim(TRIM_KEEP);
  };
  const trimRef = useRef(trimNow);
  trimRef.current = trimNow;
  useEffect(() => { trimRef.current(); }, [msgs.length, sel.length, hl, loadingOlder]);
  const onScroll = () => {
    const el = tl.current; if (!el) return;
    const gap = el.scrollHeight - el.scrollTop - el.clientHeight;
    // after a jump the view stays where the jump put it until the user moves
    // it: the smooth scroll's first event comes still at the bottom, and a
    // resize meanwhile would pull it back down (and trimming could follow)
    // Only the view moving up unpins it (user 2026-11-27 "it always starts scrolled a little bit up from the
    // bottom"): a scroll event that didn't move up is the pin's own, arriving after content below grew in the
    // meantime (pictures, mention marks, a narrower window), so it follows the new bottom instead.
    const movedUp = el.scrollTop < lastTop.current - 1;
    const wentUp = el.scrollTop < lastTop.current;
    const wentDown = el.scrollTop > lastTop.current;
    lastTop.current = el.scrollTop;
    if (touching.current || performance.now() < gestureUntil.current) {
      // The user's gesture (user 2026-11-28 "too sticky to the bottom now"): any step up off the bottom unpins at
      // once, however small (a slow touch drag moves well under a pixel per event; a 3 px move must not be pulled
      // back either), and nothing pulls the view back until the user moves down to the bottom again (under 1 px:
      // a fractional zoom can leave a sub-pixel gap at the true bottom). An event that didn't move changes nothing.
      // Momentum keeps the gesture going.
      gestureUntil.current = Math.max(gestureUntil.current, performance.now() + 300);
      if (wentUp && gap > 0) pinned.current = false;
      else if (wentDown && gap < 1) pinned.current = true;
      setFar(gap > 300);
    } else if (pinned.current && !movedUp && !jumpHold.current) {
      if (gap > 1) { el.scrollTop = el.scrollHeight; lastTop.current = el.scrollTop; }
      setFar(false);
    } else { pinned.current = gap < 80 && !jumpHold.current; setFar(gap > 300); }
    if (el.scrollTop < 400 && more && !loadingOlder) older();
    trimNow();
  };
  const toBottom = () => { const el = tl.current; if (el) { jumpHold.current = false; el.scrollTop = el.scrollHeight; pinned.current = true; setFar(false); } };
  const userMoves = () => { jumpHold.current = false; gestureUntil.current = performance.now() + 1000; };
  const gestureHandlers = {
    onTouchStart: () => { touching.current = true; userMoves(); },
    onTouchEnd: () => { touching.current = false; userMoves(); },
    onTouchCancel: () => { touching.current = false; userMoves(); },
    onWheel: (e: React.WheelEvent) => { userMoves(); if (e.deltaY < 0 && (tl.current?.scrollTop ?? 0) > 0) pinned.current = false; },
  };

  const flash = (el: HTMLElement, smooth = true) => {
    jumpHold.current = true;
    flashed.current = { el, until: performance.now() + 1500 };
    el.scrollIntoView({ block: "center", behavior: smooth ? "smooth" : "auto" });
    el.classList.remove("flash"); void el.offsetWidth; el.classList.add("flash");
    setTimeout(() => el.classList.remove("flash"), 1500);
  };
  // a reply's original further back: older pages until it shows
  const jumpTo = useRef<string | null>(null);
  const jumpEpoch = useRef(0);
  useEffect(() => () => { jumpEpoch.current++; jumpTo.current = null; }, [peer, showMessage]);
  const jump = useCallback(async (id: string) => {
    const mine = ++jumpEpoch.current;
    const el = document.getElementById("m-" + id);
    if (el) { jumpTo.current = null; pinned.current = false; flash(el); return; }
    jumpTo.current = id;
    let before: Message | undefined;
    for (let i = 0; i < 400; i++) {
      const p = await loadOlder(before);
      if (mine !== jumpEpoch.current) return;
      if (!p.length || p.some((m) => m.id === id)) { if (!p.some((m) => m.id === id)) { jumpTo.current = null; toast("That message isn't in this chat on this device"); } break; }
      before = p[0];
    }
  }, [loadOlder]);
  const handledJump = useRef<typeof showMessage>(null);
  useEffect(() => {
    if (!showMessage || handledJump.current === showMessage || !loaded || loadingOlder) return;
    handledJump.current = showMessage;
    void jump(showMessage.id);
  }, [showMessage, loaded, loadingOlder, jump]);
  useLayoutEffect(() => {
    const id = jumpTo.current; if (!id) return;
    const el = document.getElementById("m-" + id);
    if (el) { jumpTo.current = null; pinned.current = false; flash(el, false); }
  }, [msgs]);
  const del = useCallback((m: Message) => {
    api.deleteMessage(m.id).then(() => { reload(); void refreshChats(); setSel([]); }, (e) => toast(errText(e)));
  }, [reload]);
  const onUnsentRemoved = useCallback((id: string) => {
    setFound((f) => (f.msgs.some((x) => x.id === id) ? { ...f, msgs: f.msgs.filter((x) => x.id !== id) } : f));
    setSel((s) => (s.includes(id) ? s.filter((x) => x !== id) : s));
  }, []);
  const cancelOne = useCallback((m: Message) => {
    void cancelSend(m, { of: threadInfo?.of, onRemoved: onUnsentRemoved }).then((ok) => { if (ok) reload(); });
  }, [reload, threadInfo?.of, onUnsentRemoved]);
  const unsendLast = useCallback((m: Message) => {
    void cancelSend(m, { of: threadInfo?.of, onRemoved: onUnsentRemoved }).then((ok) => { if (ok) reload(); });
  }, [reload, threadInfo?.of, onUnsentRemoved]);
  const os = useOs();
  const msgsRef = useRef(msgs);
  msgsRef.current = msgs;
  const unsendLastRef = useRef(unsendLast);
  unsendLastRef.current = unsendLast;
  // Conversation-level Ctrl+Z (Cmd+Z on macOS) for desktop and Web: works even when focus
  // left the composer textarea (e.g. onto the timeline or body right after using a bubble's
  // right-click menu), while leaving text undo in non-empty boxes, other inputs, and modals alone.
  useEffect(() => {
    if (platform === "android") return;
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.defaultPrevented || e.shiftKey || e.altKey || e.repeat || e.isComposing) return;
      const undoMod = os === "macos" ? e.metaKey && !e.ctrlKey : e.ctrlKey && !e.metaKey;
      if (!undoMod || e.key.toLowerCase() !== "z") return;
      const target = e.target as HTMLElement | null;
      if (target && (target.tagName === "INPUT" || target.tagName === "TEXTAREA" || target.tagName === "SELECT"
        || target.isContentEditable || !!target.closest?.("[contenteditable='true']"))) {
        return;
      }
      if (isOverlayOrMenuOpen(e)) {
        return;
      }
      if (!comp.current?.canUndoLast()) return;
      const list = msgsRef.current;
      for (let i = list.length - 1; i >= 0; i--) {
        if (list[i].outgoing) {
          e.preventDefault();
          e.stopPropagation();
          unsendLastRef.current(list[i]);
          break;
        }
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [platform, os]);
  // Reply adds one message; selection Reply merges every selected message
  // into this draft (user/coordinator 2026-10-14 multi-reply ruling).
  // (the box takes the focus only then: replies saved from before don't open the keyboard)
  const collectReplies = useCallback((ids: string[]) => {
    const { pending, byId, extra } = latest.current;
    const all = [...new Set([...pending.replies, ...Object.keys(pending.picks), ...ids])].map(id => byId.get(id) ?? extra[id]);
    if (all.some(m => !m)) { toast("Wait for the reply targets to load before adding another."); return false; }
    if (all.some(m => m!.peer !== peer)) { toast("A multi-reply can only answer messages in this chat."); return false; }
    addReplies(peer, ids); return true;
  }, [peer]);
  const reply = useCallback((m: Message) => { if (collectReplies([m.id])) { setSel([]); comp.current?.focus(); } },[collectReplies]);
  const meRef = useRef<string | null>(null);
  meRef.current = snap.state?.me?.address ?? null;
  const [fullPicker, setFullPicker] = useState<{ msg: Message; rect: AnchorRect } | null>(null);
  useEffect(() => { setFullPicker(null); }, [peer]);
  const openFullPicker = useCallback((m: Message, rect: AnchorRect) => {
    setFullPicker({ msg: m, rect });
  }, []);
  const closeFullPicker = useCallback(() => setFullPicker(null), []);
  const react = useCallback((m: Message, emoji: string) => {
    const op = nextReactionOp(m, emoji, meRef.current);
    if (op === "add") recordRecentEmoji(emoji);
    api.react(m.id, emoji, op).catch((e) => toast(errText(e)));
  }, []);
  const toggleSel = useCallback((m: Message) => setSel((s) => (s.includes(m.id) ? s.filter((x) => x !== m.id) : [...s, m.id])), []);
  const replySel = () => { const ids = msgs.filter((m) => sel.includes(m.id)).map((m) => m.id); if (ids.length && collectReplies(ids)) { setSel([]); comp.current?.focus(); } };
  const info = useCallback((m: Message) => { setSel([]); onInfo(m); }, [onInfo]);
  // Forward: one message from its menu or hover button, or every selected one in timeline order. The rows get one
  // callback for the life of the chat, whatever the layout passes on each of its renders: a callback that changed
  // would re-render every row.
  const forwardRef = useRef(onForward);
  forwardRef.current = onForward;
  const canForwardHere = !!onForward;
  const forwardOne = useCallback((m: Message) => forwardRef.current?.([m.id], () => setSel([])), []);
  const forwardSel = () => {
    const ids = msgs.filter((m) => sel.includes(m.id) && !isLocalId(m.id)).map((m) => m.id);
    if (!ids.length) { toast("These messages are not sent yet."); return; }
    if (ids.length > FORWARD_MAX_MESSAGES) { toast("Forward at most " + FORWARD_MAX_MESSAGES + " messages at once."); return; }
    onForward?.(ids, () => setSel([]));
  };

  // ------------------------------------- desktop: Shift+Tab walks the bubbles
  // (user 2026-10-09 08:38Z). From the message box the first Shift+Tab
  // highlights the newest message and the focus moves to the timeline, so R
  // and the other keys never type into the box; Shift+Tab goes older, Tab
  // newer, Tab past the newest and Esc go back to the box, R replies. Only
  // bubbles count (msgs): no day lines, "new messages" line or system notes.
  const growFrom = useRef<string | null>(null);
  const show = useCallback((id: string) => {
    setHl(id);
    document.getElementById("m-" + id)?.scrollIntoView({ block: "nearest" });
  }, []);
  const leaveHl = () => { growFrom.current = null; setHl(null); };
  const backToBox = () => { leaveHl(); comp.current?.focus(); };
  // the right-click menu of the highlighted message, from the keyboard (Menu key, Shift+F10)
  const menuOnHl = () => {
    const bub = hlRef.current ? document.querySelector<HTMLElement>("#m-" + hlRef.current + " .bubble") : null;
    const view = tl.current?.getBoundingClientRect();
    if (!bub || !view) return;
    const r = bub.getBoundingClientRect();
    bub.dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, cancelable: true, clientX: Math.round(r.left + 24), clientY: Math.round(Math.min(Math.max(r.top, view.top) + 24, view.bottom - 8)) }));
  };
  const keys = (e: React.KeyboardEvent) => {
    if (platform !== "desktop") return;
    if (e.nativeEvent.isComposing || e.ctrlKey || e.altKey || e.metaKey) return;
    const t = e.target as HTMLElement, cur = hlRef.current;
    if (!cur && e.key === "Escape" && sel.length) { e.preventDefault(); e.stopPropagation(); setSel([]); return; }
    // Escape anywhere in the conversation cancels a prepared reply, as its ×
    // does (user 2026-10-13); the highlight and a selection go first, an open
    // modal keeps the key, and with no reply Escape keeps its old meaning
    if (!cur && e.key === "Escape" && replies.length && !comp.current?.busy() && !document.querySelector(".modal, .dialog")) {
      e.preventDefault(); e.stopPropagation(); setReplies(peer, []); return;
    }
    if (!cur) {
      // the default order would go to the attach button: never from here
      if (e.key === "Tab" && e.shiftKey && t.matches(".composer textarea")) {
        e.preventDefault();
        const last = msgs[msgs.length - 1];
        if (last) { show(last.id); tl.current?.focus({ preventScroll: true }); }
      }
      return;
    }
    if (!tl.current?.contains(t)) return;
    const i = msgs.findIndex((m) => m.id === cur);
    if (i < 0) { leaveHl(); return; }
    if (e.key === "Tab") {
      e.preventDefault(); growFrom.current = null;
      if (e.shiftKey) {
        if (i > 0) show(msgs[i - 1].id);
        // at the oldest loaded one: fetch the next page now (scrolling to it
        // may not move anything, so the scroll handler wouldn't), and step
        // onto its newest message once it is in
        else if (more) { growFrom.current = msgs[0].id; older(); }
      } else if (i < msgs.length - 1) show(msgs[i + 1].id);
      else backToBox();
    } else if (e.key === "ContextMenu" || (e.key === "F10" && e.shiftKey)) {
      e.preventDefault(); menuOnHl();
    } else if (e.key === "Escape") {
      // only the highlight goes, not the info panel behind it
      e.preventDefault(); e.stopPropagation(); backToBox();
    } else if (e.key.toLowerCase() === "r" && e.key.length === 1) {
      e.preventDefault();
      reply(msgs[i]); backToBox();
    }
  };
  // screen readers: what the highlight is on, and the newest incoming message
  // of the open chat (not for history, not in the background, one every 4 s)
  const [said, setSaid] = useState("");
  const lastIn = useRef<string | null | undefined>(undefined);
  const saidAt = useRef(0);
  useEffect(() => { lastIn.current = undefined; }, [peer]);
  useEffect(() => {
    if (!loaded) return;
    const inc = [...msgs].reverse().find((m) => !m.outgoing);
    if (lastIn.current === undefined) { lastIn.current = inc?.id ?? null; return; }
    if (!inc || inc.id === lastIn.current) return;
    lastIn.current = inc.id;
    if (document.visibilityState !== "visible" || Date.now() - saidAt.current < 4000) return;
    saidAt.current = Date.now();
    setSaid(name + ": " + preview(inc).slice(0, 200));
  }, [msgs, loaded]);
  useEffect(() => {
    const m = hl ? msgs.find((x) => x.id === hl) : null;
    if (m) setSaid((m.outgoing ? "You" : name) + ": " + preview(m).slice(0, 200));
  }, [hl]);
  useEffect(() => {
    const from = growFrom.current;
    if (!from || !hlRef.current || msgs[0]?.id === from) return;
    growFrom.current = null;
    const j = msgs.findIndex((m) => m.id === from);
    if (j > 0) show(msgs[j - 1].id);
  }, [msgs, show]);

  // the banner: none of this peer's hubs is connected
  const ph = peerHubs(c, hubs);
  const down = ph.length && !ph.some((h) => h.state === "connected") ? ph[0] : null;
  const now = useNow(!!down);
  // the hub the core really sends through (the hub picker), not a guess
  const route = useSendRoute(peer);
  const routed = routeVia(route);
  const via = (routed && hubByUrl(hubs, routed)) || viaHub(c, hubs) || ph[0];
  const viaLabel = routed ? routeLabel(route, hubs) : via ? "via " + via.name : "";
  const line = useRef<HTMLDivElement>(null);
  const parts = useLineParts(line, peer + "|" + (routed || "") + "|" + (via?.name || ""));

  // ------------------------------------------------------------ timeline
  const rows: React.ReactNode[] = [];
  if (loadingOlder) rows.push(<div className="tl-older" key="older" aria-label="Loading earlier messages"><span className="spin" /></div>);
  if (unreachable.length && !loadingOlder) {
    const names = unreachable.map((u) => hubByUrl(hubs, u)?.name || u);
    const list = names.length > 1 ? names.slice(0, -1).join(", ") + " and " + names[names.length - 1] : names[0];
    rows.push(<div className="tl-gap" key="gap" role="note">Older messages through {list} are not loaded yet. They load when {names.length > 1 ? "those hubs are" : "it is"} back online.</div>);
  }
  if (loaded && !msgs.length && !more && !unreachable.length) {
    const k = kindInfo(kind);
    rows.push(
      <div className="chat-start" key="start">
        <PeerAvatar address={contact} c={c} hubs={hubs} size={72} withPres={false} />
        <b>{name}</b>
        <div className="mono" style={{ fontSize: 12.5, overflowWrap: "anywhere" }}>@net:{contact}</div>
        {/* one plain line (user 2026-10-09 07:26Z) */}
        {threadName ? <NoteCard icon="thread">Thread <b>{shownThread(threadName)}</b> with {name}. Nothing has been written in it yet.</NoteCard>
          : <NoteCard icon={c ? k.icon : "search"}>{c ? k.intro : "Not on any mail hub you're connected to."}</NoteCard>}
      </div>,
    );
  }
  // The messages' rows, built again only when what they show changes: typing
  // re-renders this view (the draft is in the store), and with a long loaded
  // history a fresh list of every row on each keystroke lagged (user 2026-11-23).
  const newId = newMark.current?.id;
  // in lockdown without us on their list: their question cards can't be answered (review I8)
  // (nor can anything be sent in a thread none of our hubs holds any more)
  const closed = !canMessage(c) || threadGone;
  const blocked = !!(c?.blocked || c?.blocked_by);
  const lockedClosed = !canMessage(c) && !blocked;
  const leftoverHere = !!threadName && isLeftover(threadName);
  const meAddr = snap.state?.me?.address ?? null;
  const pinnedHub = route?.pinned ?? null;
  const reactCtx = useMemo(
    () => ({ hubs, pinnedHub, blocked, lockedClosed, leftover: leftoverHere, threadGone, me: meAddr }),
    [hubs, pinnedHub, blocked, lockedClosed, leftoverHere, threadGone, meAddr],
  );
  const msgRows = useMemo(() => {
    const out: React.ReactNode[] = [];
    const quotedOf = (id: string | null) => (id ? byId.get(id) ?? extra[id] : undefined);
    let day = 0; let prev: Message | null = null;
    for (const m of msgs) {
      const t = msgTime(m); const d = dayStart(t);
      if (d !== day) { out.push(<div className="day" key={"d" + d}><span>{dayLabel(t)}</span></div>); day = d; prev = null; }
      if (newId === m.id) {
        const n = msgs.filter((x) => !x.outgoing && msgTime(x) >= t).length;
        out.push(<div className="newmark" key="new">{n} new message{n > 1 ? "s" : ""}</div>);
      }
      const first = !prev || prev.outgoing !== m.outgoing || t - msgTime(prev) > GROUP_GAP || (!m.outgoing && m.kind === "question");
      out.push(
        <MessageView key={m.id} m={m} first={first} peerName={name} peerKind={kind} ownThreads={ownThreads} reactCtx={reactCtx} quoted={quotedOf(m.reply_to)} quotes={quoteLists.get(m.id)} card={cards.get(m.id)} picks={pending.picks[m.id]} notes={notes.get(m.id)} hover={platform === "desktop"} selected={sel.includes(m.id)} highlighted={hl === m.id} canCancel={canCancelMessage(m, hubs)}
          onReply={reply} onReact={react} onMoreReact={openFullPicker} onForward={canForwardHere ? forwardOne : undefined} onSelect={toggleSel} onPick={closed ? undefined : onPick} closed={closed} onInfo={info} onDelete={del} onCancel={cancelOne} onJump={jump} onOpenAddr={onOpenAddr} onContactInfo={onContactInfo} />,
      );
      prev = m;
      if (setup?.reply_id === m.id) out.push(setupNote(setup, platform, isWin));
    }
    return out;
  }, [msgs, newId, name, kind, byId, extra, quoteLists, cards, pending.picks, notes, platform, sel, hl, hubs, reply, react, openFullPicker, canForwardHere, forwardOne, toggleSel, onPick, info, del, cancelOne, jump, onOpenAddr, onContactInfo, setup, isWin, closed, ownThreads, reactCtx]);
  rows.push(...msgRows);
  if (setup && (!setup.outcome || !msgs.some((m) => m.id === setup.reply_id))) rows.push(setupNote(setup, platform, isWin));
  const p = dmPresence(c, hubs, threadInfo);
  useSeenTick(p.ticks);
  if (p.state === "offline" && msgs.some((m) => m.outgoing && m.state === "sent")) {
    rows.push(<div className="sysnote" key="pend"><Icon name="schedule" />{offlineNote(name, threadLastSeen(c, threadInfo, hubs))}. Your message waits on hub {via?.name} and is delivered when they reconnect.</div>);
  }
  const waiting = msgs.some((m) => m.outgoing && (m.state === "queued" || m.state === "sending"));
  const waitingReaction = msgs.some((m) => (m.pending_reactions?.length ?? 0) > 0);
  const reactionNotOnPin = msgs.some((m) => m.pending_reactions?.some((r) => r.not_on_pinned_hub));
  const pinHub = route?.pinned ? hubByUrl(hubs, route.pinned) : undefined;
  const moveState = threadName && !leftoverHere && !threadGone && route?.pinned && !route.next ? route.thread_move ?? null : null;
  const moveTarget = threadName && !leftoverHere && !threadGone && threadInfo?.open && route && !route.pinned && !route.next
    ? pickMoveTarget(route, hubs)
    : null;
  if (moveState && route?.pinned) {
    const pin = hubName(hubs, route.pinned);
    const why = moveState.state === "refused"
      ? <>Can't move this thread to {pin}: {moveState.error || "the hub refused it"}</>
      : moveState.state === "moving"
      ? <>Moving this thread to {pin}…{moveState.error ? " (" + moveState.error + ")" : ""}</>
      : pinHub?.state === "disabled"
      ? <>Waiting to move this thread to {pin} until you enable it on this device.</>
      : <>Waiting to move this thread to {pin} until it's back.</>;
    rows.push(
      <div className="sysnote" key="pinwait" data-pinwait="1" data-thread-move={moveState.state}>
        <Icon name={moveState.state === "refused" ? "error_outline" : "schedule"} />
        {why} <button className="link" onClick={() => api.setSendHub(peer, null).catch((e) => toast(errText(e)))}>Use Automatic</button>
      </div>,
    );
  } else if (waiting && route?.pinned && !route.next) {
    // a pinned hub that can't reach them (or doesn't hold this thread): say why, never switch on our own
    const pin = hubName(hubs, route.pinned);
    const onPin = !threadName || route.hubs.some((h) => h.url === route.pinned);
    const contactOnPin = (route.contact_hubs?.length ? route.contact_hubs : route.hubs).some((h) => h.url === route.pinned);
    const why = pinHub?.state === "disabled"
      ? <>Messages to {name} wait until you enable hub {pin} on this device.</>
      : pinHub?.state !== "connected"
      ? <>Messages to {name} wait until hub {pin} is back.</>
      : threadName && !onPin && contactOnPin
      ? <>Messages in this thread wait: hub {pin} doesn't hold this thread.</>
      : <>Messages to {name} wait: hub {pin} doesn't list them.</>;
    rows.push(<div className="sysnote" key="pinwait" data-pinwait="1"><Icon name="schedule" />{why} <button className="link" onClick={() => api.setSendHub(peer, null).catch((e) => toast(errText(e)))}>Use Automatic</button></div>);
  } else if (waitingReaction && route?.pinned && (reactionNotOnPin || !route.next || pinHub?.state !== "connected")) {
    const pin = hubName(hubs, route.pinned);
    const why = reactionNotOnPin
      ? <>A queued reaction waits: hub {pin} doesn't hold that message.</>
      : pinHub?.state === "disabled"
      ? <>A queued reaction waits until you enable hub {pin} on this device.</>
      : pinHub?.state !== "connected"
      ? <>A queued reaction waits until hub {pin} is back.</>
      : <>A queued reaction waits for hub {pin}.</>;
    rows.push(<div className="sysnote" key="pinwait" data-pinwait="1"><Icon name="schedule" />{why} <button className="link" onClick={() => api.setSendHub(peer, null).catch((e) => toast(errText(e)))}>Use Automatic</button></div>);
  } else if (moveTarget) {
    const downNames = route!.hubs.map((h) => hubName(hubs, h.url));
    const downLabel = downNames.length > 1
      ? downNames.slice(0, -1).join(", ") + " and " + downNames[downNames.length - 1]
      : downNames[0] || "its hub";
    const why = waiting
      ? <>Messages in this thread wait: {downLabel} {downNames.length > 1 ? "aren't" : "isn't"} connected.</>
      : <>This thread's hub ({downLabel}) {downNames.length > 1 ? "aren't" : "isn't"} connected.</>;
    rows.push(
      <div className="sysnote" key="moveoffer" data-thread-move-offer={moveTarget.url}>
        <Icon name="schedule" />{why}{" "}
        <button className="link" onClick={() => api.setSendHub(peer, moveTarget.url).catch((e) => toast(errText(e)))}>Move to {moveTarget.name}</button>
      </div>,
    );
  } else if (waiting && (!viaHub(c, hubs) || (threadName && route && !route.next))) {
    rows.push(<div className="sysnote" key="wait"><Icon name="schedule" />Waiting for a connection. Queued messages go out on their own.</div>);
  }

  // ------------------------------------------- android: long-press / swipe
  const gesture = useRef<{ id: string; row: HTMLElement; ic: HTMLElement | null; x: number; y: number; dx: number; swiping: boolean; lp: ReturnType<typeof setTimeout>; done: boolean } | null>(null);
  const suppressClick = useRef(false);
  const touch = platform === "android" ? {
    onPointerDown: (e: React.PointerEvent) => {
      const t = e.target as HTMLElement;
      const msg = t.closest(".msg") as HTMLElement | null;
      // a player's controls (inline video and audio) are no swipe or long-press either
      if (!msg || t.closest("button, a, .att-file, .quote, video, audio")) return;
      const id = msg.dataset.id!;
      // a long-press on a picture opens its menu instead (MessageView); a swipe from it still replies
      const pic = !!t.closest(".att-img");
      gesture.current = { id, row: msg.querySelector(".row") as HTMLElement, ic: msg.querySelector(".swipe-ic"), x: e.clientX, y: e.clientY, dx: 0, swiping: false, done: false,
        lp: setTimeout(() => { const g = gesture.current; if (g && !g.swiping && !pic) { g.done = true; setSel((s) => (s.includes(id) ? s : [...s, id])); } }, 450) };
    },
    onPointerMove: (e: React.PointerEvent) => {
      const g = gesture.current; if (!g) return;
      const dx = e.clientX - g.x; const dy = e.clientY - g.y;
      if (!g.swiping && Math.abs(dy) > 8) { clearTimeout(g.lp); gesture.current = null; return; }
      if (!g.swiping && dx > 10) { g.swiping = true; clearTimeout(g.lp); }
      if (g.swiping) { g.dx = Math.max(0, Math.min(84, dx)); g.row.style.transform = "translateX(" + g.dx + "px)"; if (g.ic) g.ic.style.opacity = String(Math.min(1, g.dx / 60)); }
    },
    onPointerUp: () => endGesture(),
    onPointerCancel: () => endGesture(),
    onClick: (e: React.MouseEvent) => {
      // the click that ends a long-press (or a swipe) is not a tap
      if (suppressClick.current) { suppressClick.current = false; return; }
      if (!sel.length || (e.target as HTMLElement).closest("button, a, video, audio")) return;
      const msg = (e.target as HTMLElement).closest(".msg") as HTMLElement | null;
      const m = msg ? byId.get(msg.dataset.id!) : undefined;
      if (m) toggleSel(m);
    },
  } : {};
  function endGesture() {
    const g = gesture.current; if (!g) return;
    clearTimeout(g.lp);
    suppressClick.current = g.done || g.swiping;
    g.row.style.transition = "transform .18s"; g.row.style.transform = "";
    if (g.ic) g.ic.style.opacity = "0";
    setTimeout(() => { g.row.style.transition = ""; }, 200);
    if (g.swiping && g.dx > 56) { const m = byId.get(g.id); if (m) reply(m); }
    gesture.current = null;
  }

  // no hub you're connected to lists this address: nothing can reach it
  // (an empty directory, say before any hub answered, blocks nothing)
  const off = !c && snap.directory.length > 0 ? notOnYourHubs(name) : null;
  const comp = useRef<ComposerApi>(null);
  const conv = useRef<HTMLElement>(null);
  const dragging = useFileDrop(conv, platform === "desktop" && !off, (paths) => comp.current?.addFiles(paths));
  // Another thread under the same name is another conversation: its box starts empty (a new box, `key`), and the
  // old box's last save says which thread it was for. `n` moves only then, never on a change of chat.
  const box = useRef<{ peer: string; of: string | undefined; n: number }>({ peer, of: threadInfo?.of, n: 0 });
  if (box.current.peer !== peer) box.current = { peer, of: threadInfo?.of, n: box.current.n };
  else if (threadInfo?.of && !box.current.of) box.current.of = threadInfo.of;
  else if (threadInfo?.of && box.current.of !== threadInfo.of) box.current = { peer, of: threadInfo.of, n: box.current.n + 1 };
  noteThreadOf(peer, threadInfo?.of);
  const composer = <Composer key={box.current.n} of={box.current.of} via={route?.pinned ?? route?.next ?? null} ref={comp} peer={peer} c={c} hubs={hubs} msgs={msgs} replies={replies} picked={picked} cardState={cardState} pos={pos} onRemoveReply={(id) => removeReply(peer, id)} onUnpick={(id) => unpick(peer, [id])} onCancelReply={() => setReplies(peer, [])}
    onSent={(m) => { sentDraftAnswers(peer, m); pinned.current = true; refresh(); }} onUnsendLast={unsendLast} off={off} />;
  // either side blocks the other (Mail hub 2.6.0): the composer gives way to the bar that says so
  // a block wins; then a lockdown that doesn't list us (Mail hub 2.6.0): they can't be messaged
  const blockBar = c?.blocked || c?.blocked_by ? <BlockBar peer={contact} c={c} /> : !canMessage(c) ? <LockBar peer={contact} c={c} /> : null;
  // A thread none of our hubs holds any more cannot be written in: the bar says so in place of the box. A closed
  // thread keeps its box, under one line that says sending reopens it (the hub does that): nothing is disabled.
  const threadBar = (text: string) => <div className="block-bar lock" role="status" data-thread-note={threadGone ? "gone" : "closed"}><Icon name="thread" /><span>{text}</span></div>;
  // what is left of a removed thread: its note in place of the box. The draft that was being written in it is
  // there as an unsent message (the core keeps it so, store_threads.rs `dissolve`), to read and copy
  const leftover = !!threadName && isLeftover(threadName);
  const leftBar = threadBar(THREAD_LEFT_NOTE);
  const bottom = blockBar ?? (leftover ? leftBar : threadGone ? threadBar(THREAD_GONE_NOTE) : threadInfo && !threadInfo.open ? <>{threadBar(THREAD_CLOSED_NOTE)}{composer}</> : composer);
  const jumpBtn = <button className={"jump" + (far ? "" : " hide")} onClick={toBottom} title="Jump to the newest message" aria-label="Jump to the newest message"><Icon name="arrow_down" /></button>;
  const copyAddr = () => copyText("@net:" + contact, "Address copied");
  // desktop right-click on the header's avatar or name (user 2026-11-10): what a click does, Copy mention, Mark read (when unread), Re-fetch, Close DM
  // Inside a thread: Copy mention (org-contact, non-leftover threads only) right next to Copy link (non-leftover).
  const headMenu = (e: { preventDefault(): void; clientX: number; clientY: number }) => {
    e.preventDefault();
    const unread = getSnap().chats.find((x) => x.peer === peer)?.unread ?? 0;
    const tMention = threadName && !leftover
      ? threadMention({ contact, contactKind: kind, me: myAddress, thread: threadName, orgs: localOrgs })
      : null;
    openMenu(e.clientX, e.clientY, [
      ...(onContact ? [{ label: "Contact info", icon: "info" as const, run: onContact }] : []),
      ...(threadName
        ? (leftover ? [] : [
          ...(tMention ? [{ label: "Copy mention", icon: "copy" as const, run: () => void copyText(tMention, "Mention copied") }] : []),
          { label: "Copy link", icon: "link" as const, run: () => void copyText(chatLink(contact, threadName), "Link copied") },
        ])
        : [{ label: "Copy mention", icon: "copy" as const, run: () => void copyText(mentionWireToken(contact), "Mention copied") }]),
      // "New thread…" with this contact, and for a thread its Close or Reopen (docs/threads.md); Mark read and
      // Re-fetch act on the chat on screen, Close DM on the contact with its threads
      newThreadEntry(contact, c, hubs),
      ...(unread > 0 ? [markReadEntry(peer)] : []),
      // (what is left of a removed thread is on no hub: there is nothing to fetch again)
      ...(leftover ? [] : [{ label: REFETCH_LABEL, icon: "history" as const, run: () => void refetchChat(peer) }]),
      ...(threadInfo ? [...threadPictureEntries(threadInfo, hubs), threadOpenEntry(threadInfo)] : []),
      ...(onCloseDm ? [{ label: "Close DM", icon: "close" as const, run: onCloseDm }] : []),
      "sep" as const,
      blockEntry(contact, c, hubs),
    ]);
  };

  const picOff = threadInfo ? threadPictureWhyNot(threadInfo, hubs) : null;
  const threadChip = threadName ? (
    threadInfo ? (
      <button
        type="button"
        className={"tname tname-btn" + (picOff ? " off" : "")}
        title={picOff ? "Thread " + shownThread(threadName) + " · " + picOff : "Thread " + shownThread(threadName) + " · Edit thread picture"}
        aria-label={"Thread " + shownThread(threadName) + (picOff ? "" : ", edit thread picture")}
        onClick={(e) => {
          e.stopPropagation();
          if (picOff) toast(picOff);
          else openThreadPictureModal(threadInfo.contact, threadInfo.thread);
        }}
      >
        <ThreadMark t={threadInfo} size="chip" />
        <span className="ell">{shownThread(threadName)}</span>
      </button>
    ) : (
      <span className="tname" title={"Thread " + shownThread(threadName)}><Icon name="thread" /><span className="ell">{shownThread(threadName)}</span></span>
    )
  ) : null;

  const fullPickerMsg = fullPicker ? (byId.get(fullPicker.msg.id) ?? fullPicker.msg) : null;
  const fullPickerMine = useMemo(() => {
    const s = new Set<string>();
    if (fullPickerMsg && meAddr && fullPickerMsg.reactions) {
      for (const r of fullPickerMsg.reactions) if (r.by === meAddr) s.add(r.emoji);
    }
    return s;
  }, [fullPickerMsg, meAddr]);
  const fullPickerNode = fullPicker && fullPickerMsg ? (
    <EmojiPicker
      anchorRect={fullPicker.rect}
      mine={fullPickerMine}
      onPick={(emoji) => react(fullPickerMsg, emoji)}
      onClose={closeFullPicker}
    />
  ) : null;

  if (platform === "android") {
    const selMsg = sel.length === 1 ? byId.get(sel[0]) : undefined;
    const selReactGate = selMsg ? canReactOn(selMsg, { hubs, pinnedHub, local: isLocalId(selMsg.id), blocked, lockedClosed, leftover: leftoverHere, threadGone }) : { ok: false };
    return (
      <div className="scr" role="main">
        {sel.length ? (
          <>
          <div className="appbar select">
            <button className="icon-btn" onClick={() => setSel([])} aria-label="Cancel"><Icon name="close" /></button>
            <div className="title">{sel.length} selected</div>
            <button className="icon-btn" onClick={replySel} aria-label="Reply"><Icon name="reply" /></button>
            {onForward ? <button className="icon-btn" onClick={forwardSel} aria-label="Forward"><Icon name="forward" /></button> : null}
            {selMsg ? <>
              <button className="icon-btn" onClick={() => { void copyText(shownText(selMsg), "Copied"); setSel([]); }} aria-label="Copy"><Icon name="copy" /></button>
              <button className="icon-btn" onClick={() => info(selMsg)} aria-label="Message info"><Icon name="info" /></button>
              {canCancelMessage(selMsg, hubs) ? <button className="icon-btn" onClick={() => cancelOne(selMsg)} aria-label={UNSEND_LABEL} title={UNSEND_LABEL}><Icon name="undo" /></button> : null}
            </> : null}
          </div>
          {selMsg && selReactGate.ok ? (
            <div className="react-strip" role="toolbar" aria-label="Quick reactions">
              {QUICK_EMOJIS.map((emoji) => {
                const mine = !!(meAddr && selMsg.reactions?.some((r) => r.by === meAddr && r.emoji === emoji));
                return (
                  <button
                    key={emoji}
                    type="button"
                    className={"react-strip-btn" + (mine ? " mine" : "")}
                    aria-pressed={mine}
                    aria-label={(mine ? "Remove " : "React with ") + emoji}
                    onClick={() => { react(selMsg, emoji); setSel([]); }}
                  >
                    {emoji}
                  </button>
                );
              })}
              <button
                type="button"
                className="react-strip-more"
                aria-label="More reactions"
                title="More reactions"
                onClick={(e) => {
                  const r = e.currentTarget.getBoundingClientRect();
                  openFullPicker(selMsg, { left: r.left, right: r.right, top: r.top, bottom: r.bottom });
                  setSel([]);
                }}
              >
                <Icon name="add" />
              </button>
            </div>
          ) : null}
          </>
        ) : (
          <div className="appbar">
            <button className="icon-btn" onClick={onBack} aria-label="Back"><Icon name="back" /></button>
            <div className="who" onClick={onContact} role="button" tabIndex={0} title="Contact info" onKeyDown={onContact ? pressKeys(onContact) : undefined}>
              <PeerAvatar address={contact} c={c} hubs={hubs} size={40} dm thread={threadInfo} />
              <div className="t">
                <span className="n"><span className="ell">{name}</span> <KindGlyph kind={kind} />{threadChip}</span>
                <span className="s">{p.state === "disconnected" ? <Icon name="cloud_off" /> : null}{p.short}{tstatus ? " · " + tstatus.text : ""}{viaLabel && hubs.length > 1 ? " · " + viaLabel : ""}</span>
              </div>
            </div>
            <button className="icon-btn" onClick={onMenu} aria-label="More"><Icon name="more_vert" /></button>
          </div>
        )}
        {down ? (
          <div className={"strip warn" + (down.state === "refused" ? " bad" : "")}>
            <Icon name="warning" /><span><b>{down.state === "disabled" ? down.name + " is disabled on this device" : down.state === "connecting" ? "Connecting to " + down.name + "…" : "Can't reach hub " + down.name}</b>{down.state === "disconnected" ? " · " + hubStatusText(down, now).replace("Can't reach this hub · ", "") : down.state === "refused" ? " · " + (down.error || "refused") : ""}</span>
            {down.state === "disconnected" ? <HubHelpLink /> : null}{down.state === "disabled" ? <button className="link" onClick={() => api.setHubEnabled(down.url, true).catch((e) => toast(errText(e)))}>Enable</button> : down.state !== "connecting" ? <button className="link" onClick={() => api.retryNow()}>Retry</button> : null}
          </div>
        ) : null}
        <FileBackgroundBanner />
        <div className="tl-wrap">
          <div className="timeline" ref={tl} onScroll={onScroll} {...touch} {...gestureHandlers}><div>{rows}{typingNow ? <TypingRow name={name} /> : null}</div></div>
          {jumpBtn}
        </div>
        {bottom}
        {fullPickerNode}
      </div>
    );
  }

  return (
    <section className="conv" role="main" ref={conv} onKeyDown={keys}>
      <div className="conv-head">
        <span className="conv-av" onClick={onContact} onContextMenu={headMenu} title="Contact info"><PeerAvatar address={contact} c={c} hubs={hubs} size={40} dm thread={threadInfo} /></span>
        <div className="who" onClick={onContact} onContextMenu={headMenu} title="Contact info">
          <div className="n1"><span className="name">{name}</span>{c ? <KindChip kind={kind} /> : null}
            {threadChip}
            {tstatus ? <span className={"crow-tstat " + tstatus.kind}>{tstatus.text}</span> : null}</div>
          <div className="n2" ref={line}>
            <PresText c={c} hubs={hubs} dm thread={threadInfo} />
            <span className={"sep" + gone(parts.addr)} />
            <span className={"mono ell" + gone(parts.addr)}><Addr a={contact} net /></span>
            {routed ? <><span className={"sep" + gone(parts.hub)} /><HubChip peer={peer} route={route} who={name} /></>
              : via ? <><span className={"sep" + gone(parts.hub)} /><span className="chip hubchip" title={"Messages go through hub " + via.name}>via {via.name}</span></> : null}
          </div>
        </div>
        {threadName && isLeftover(threadName) ? null : <button className="icon-btn" onClick={() => void refetchChat(peer)} title={REFETCH_LABEL} aria-label={REFETCH_LABEL}><Icon name="history" /></button>}
        <button className="icon-btn" onClick={copyAddr} title="Copy address" aria-label="Copy address"><Icon name="copy" /></button>
        <button className={"icon-btn" + (infoOn ? " on" : "")} onClick={onContact} title="Contact info (Ctrl+I)" aria-label="Contact info" aria-pressed={!!infoOn}><Icon name="info" /></button>
        {threadInfo ? <button className="icon-btn" onClick={() => void setThreadOpen(threadInfo, !threadInfo.open)} title={threadInfo.open ? "Close thread (for both sides)" : "Reopen thread"} aria-label={threadInfo.open ? "Close thread" : "Reopen thread"}><Icon name={threadInfo.open ? "check_circle" : "restart"} /></button> : null}
        {onCloseDm ? <button className="icon-btn" onClick={onCloseDm} title="Close DM (keep history)" aria-label="Close DM"><Icon name="close" /></button> : null}
      </div>
      <div className="tl-wrap">
        <div className="timeline scroll" ref={tl} onScroll={onScroll} tabIndex={platform === "desktop" ? -1 : undefined} role="region" aria-label={"Messages with " + name}
          onContextMenu={(e) => { if (hlRef.current && e.target === e.currentTarget) { e.preventDefault(); menuOnHl(); } }}
          onMouseDown={() => { userMoves(); if (hlRef.current) leaveHl(); }} {...gestureHandlers} onKeyDown={userMoves}
          onBlur={(e) => { if (hlRef.current && document.hasFocus() && !e.currentTarget.contains(e.relatedTarget as Node | null)) leaveHl(); }}><div className="tl-inner">{rows}{typingNow ? <TypingRow name={name} /> : null}</div></div>
        {jumpBtn}
        {dragging ? <DropZone lim={limitFor(c, hubs, threadName ? threadInfo?.hubs ?? [] : null, route?.pinned ?? route?.next)} /> : null}
      </div>
      {sel.length ? (
        <div className="selbar" role="toolbar" aria-label="Selected messages">
          <span className="sb-n">{sel.length} selected</span>
          <span className="sb-hint">Ctrl+click adds or removes a message</span>
          <button className="btn sm" onClick={replySel}><Icon name="reply" />Reply</button>
          {onForward ? <button className="btn sm" onClick={forwardSel}><Icon name="forward" />Forward</button> : null}
          <button className="icon-btn" onClick={() => setSel([])} title="Clear selection (Esc)" aria-label="Clear selection"><Icon name="close" /></button>
        </div>
      ) : null}
      {bottom}
      {fullPickerNode}
      <div className="sr" role="status" aria-live="polite">{said}</div>
    </section>
  );
}

/** Under the newest message while the peer is writing to us (hub feature
 *  `typing`): its name and three dots, announced politely. */
/** The chat header's status line shows whole parts after the state: the hub chip (whole), then the address (at
 *  least ADDR_MIN wide), each with its separator, or neither; a separator never ends the line (a trailing "•" beside
 *  Contact info, coordinator 2026-10-31). A part that gives way stays measurable (`.n2-off`), so no width depends
 *  on what is shown. */
const ADDR_MIN = 40;
const gone = (on: boolean) => (on ? "" : " n2-off");
function useLineParts(line: React.RefObject<HTMLDivElement | null>, key: string) {
  const [parts, setParts] = useState({ addr: true, hub: true });
  useLayoutEffect(() => {
    const el = line.current; if (!el) return;
    const fit = () => {
      const w = (sel: string) => el.querySelector<HTMLElement>(sel)?.offsetWidth ?? 0;
      const sep = w(".sep") + 2 * (parseFloat(getComputedStyle(el).columnGap) || 0), chip = w(".hubchip");
      let room = el.clientWidth - w(".ptext");
      const hub = chip > 0 && room >= sep + chip; if (hub) room -= sep + chip;
      const addr = room >= sep + ADDR_MIN;
      setParts((p) => (p.addr === addr && p.hub === hub ? p : { addr, hub }));
    };
    fit();
    if (!window.ResizeObserver) return;
    const ro = new ResizeObserver(fit);
    ro.observe(el); el.querySelectorAll(".ptext, .hubchip").forEach((e) => ro.observe(e));
    return () => ro.disconnect();
  }, [line, key]);
  return parts;
}

function TypingRow({ name }: { name: string }) {
  return (
    <div className="typing-row" role="status" aria-live="polite" data-typing="1">
      <span className="typing-dots" aria-hidden="true"><i /><i /><i /></span>
      <span>{name} is typing…</span>
    </div>
  );
}

/** Shown over the timeline while files are dragged over the chat. */
function DropZone({ lim }: { lim: ReturnType<typeof limitFor> }) {
  return (
    <div className="dropzone">
      <Icon name="upload" />Drop files to attach
      <span>Up to {MAX_FILES} files{lim ? <> and {bytes(lim.bytes)} per message on hub {lim.hub.name}, text included</> : " per message"}</span>
    </div>
  );
}

/** The setup note: waiting for the org's answer, Linked, or the code didn't work. */
/** The same card state: same settlement, by the same message, same picks. */
function sameCard(a: CardState, b: CardState): boolean {
  if (a.st !== b.st) return false;
  if (a.st === "open" || b.st === "open") return true;
  if (a.by !== b.by) return false;
  if (a.st === "skipped" || b.st === "skipped") return true;
  return JSON.stringify(a.picked) === JSON.stringify(b.picked);
}

function setupNote(s: SetupState, platform: string, isWin: boolean) {
  if (s.outcome === "linked") return <div className="sysnote linked" key="setup" data-setup="linked"><Icon name="link" />Linked — {s.orgname} knows this address is you.</div>;
  if (s.outcome === "expired") {
    return (
      <div className="sysnote setup-bad" key="setup" data-setup="expired"><Icon name="error_outline" />That setup code didn't work. It may have expired or already been used. Show a new code on {isWin ? "your PC" : "your other device"}, then scan again.
        {platform === "android" ? <div><button className="btn sm" onClick={() => void scanSetup()}><Icon name="qr" />Scan again</button></div> : null}
      </div>
    );
  }
  return <div className="sysnote" key="setup" data-setup="pending"><Icon name="schedule" />Waiting for {s.orgname} to confirm…</div>;
}
