// The composer: per-chat drafts, the messages it replies to (one, or several),
// options picked on question cards, attachments (up to 10, picked or dropped
// on the chat) and a size check against the hub's limit before anything is
// sent.
import { useEffect, useImperativeHandle, useLayoutEffect, useMemo, useRef, useState, type MouseEvent as ReactMouseEvent, type Ref } from "react";
import { api, isWeb, newId, type Contact, type DraftQuestion, type HubStatus, type Message, type NewAttachment, type NewOutgoing } from "../api";
import { Icon } from "../lib/icons";
import { bytes, fileTitle, isLong, MAX_FILES, num, utf8Len } from "../lib/format";
import { optionsSuffix, validateOptionsDraft } from "../lib/optionsDraft";
import { OptionsChip, OptionsEditor } from "./OptionsComposer";
import { imageType, isImage, isPastedImage, MAX_PASTED_BYTES, needsNativePaste, pastedFiles, pastedName, thumbable, useFilePreview } from "../lib/images";
import { isOverlayOrMenuOpen, openMenu, pasteInto } from "../lib/ctxmenu";
import { errText, pickFiles, takePhoto } from "../lib/native";
import {
  canTakePhoto,
  clearFailedDraftCaptures,
  composerAttachEntries,
  forceSyncDraftCaptures,
  handoffDraftCapturesToSend,
  restoreDraftCapturesToComposer,
  setComposerDraftCaptures,
} from "../lib/photo";
import { displayName, kindOf, limitFor, msgTime, preview } from "../lib/peers";
// `peer` is the chat's key (docs/threads.md): drafts, sends and typing go by it; who the chat is with is its contact
import { contactOf, threadOf } from "../lib/chatkey";
import { findThread } from "../lib/threads";
import {
  activeMentionToken,
  completeMentionText,
  extractMentionRecency,
  filterMentionContacts,
  mentionContacts,
  MENU_STEP,
  useAccountMentions,
} from "../lib/mentions";
import { foldAt } from "../lib/replies";
import { cardOf, type CardKnown } from "../lib/questions";
import { feedFilesNote, feedPlaceholder } from "../lib/feedview";
import { VoiceNote } from "./VoiceNote";
import { refreshChats, noteDraft, usePreparation, getPreparation, submitOutgoing, clearPreparation, getSnap, useSnap, usePendingRestore, registerUnsentBox, takeRestore, holdsDraft } from "../lib/store";
import { addReplies, draftAnswersFromMessage, holdsAnswers, replaceDraftAnswers, sentDraftAnswers, setReplies } from "../lib/answers";
import { isSketchName, registerBox, requestSketch, type Made } from "../lib/sketch";
import { attachStep, sketchLanded } from "../lib/sketchAttach";
import { FeedAvatar, KindGlyph, PeerAvatar, ThreadMark, useOs, usePlatform, useWeb } from "./ui";
import { filterThreadMentions, hashMentionList, hashThreadQuery, threadMentionCatalog, threadMentionToken, type ThreadMentionRow } from "../lib/threadMentions";
import type { Thread } from "../api";
import { useLocalOrgtree } from "../lib/localOrgtree";
import { completeFeedMention, feedListQueries, feedMentionToken, rankFeedMentions, type FeedMentionRow } from "../lib/feedRefs";
import { useFeedPicture, useOnScreen } from "../lib/pictures";
import type { PictureMeta } from "../api";
import { refreshKey, useRestoredRefreshState, useRefreshState } from "../lib/refresh";
import { sendsOnEnter, useEnterKey } from "../lib/enterKey";

interface Props {
  peer: string;
  c: Contact | undefined;
  hubs: HubStatus[];
  /** Messages currently loaded in the open conversation, oldest first. */
  msgs?: readonly Message[];
  /** What the message replies to, oldest first. */
  replies: Message[];
  /** Options picked on open question cards. */
  picked: { card: Message; labels: string[] }[];
  /** Where a question card stands: open (the store knows it, and nothing
   *  answered or skipped it), settled, or unknown (the store hasn't said). */
  cardState: (id: string) => CardKnown;
  /** Where each loaded message sits in the chat, oldest first. */
  pos: Map<string, number>;
  onRemoveReply: (id: string) => void;
  onUnpick: (cardId: string) => void;
  /** Esc or the reply bar's close: reply to nothing. */
  onCancelReply: () => void;
  /** The message went (it is queued): what it carried, so that only that is
   *  cleared from the replies and picks. */
  onSent: (m: NewOutgoing) => void;
  ref?: Ref<ComposerApi>;
  /** For a thread: which thread the box is on (`Thread.of`; undefined until its hubs are known). */
  of?: string;
  /** The hub this chat's next message takes, as the core says it: its priority hub (also while a message
   *  waits for that hub), else the one Automatic picks (`SendRoute`). A thread on several hubs shows that hub's
   *  size limit (second review batch, finding 1). */
  via?: string | null;
  /** Why nothing can be sent here (no hub lists the address): shown instead of the box. */
  off?: string | null;
  /** Ctrl+Z (Cmd+Z on macOS) when the box is empty unsends the newest outgoing message (or shows its refusal). */
  onUnsendLast?: (m: Message) => void;
  /** Attached Options draft for asking a question (persisted beside replies/picks in DraftAnswers). */
  draftQuestion?: DraftQuestion | null;
  onChangeQuestion?: (q: DraftQuestion | null) => void;
  /** A feed's box (Feeds B3; `peer` is the feed's key): its own words, no typing heartbeats, no question options, and the
   *  post goes to the feed (`api.feedSend`). Absent in a chat, and then nothing here changes. */
  feed?: { slug: string; hubName: string; /** who wrote the post being answered */ replyTo: string };
}

/** For the conversation: files dropped on the chat join the attachments;
 *  the keyboard (R to reply, Esc) puts the cursor back in the box. */
export interface ComposerApi {
  addFiles: (sources: string[]) => void;
  focus: () => void;
  /** a send is in flight: the reply bar's × is disabled, so Escape waits too */
  busy: () => boolean;
  /** true when the box is active, empty (no text or attachments), and ready for Ctrl/Cmd+Z unsend */
  canUndoLast: () => boolean;
}

/** A file waiting to be sent: its name and size. */
function AttChip({ a, onRemove, disabled }: { a: NewAttachment; onRemove: () => void; disabled?: boolean }) {
  return (
    <span className="attchip" title={fileTitle(a.name, a.bytes)}>
      <Icon name={isImage(a.name) ? "image" : "file"} /><span className="ell">{a.name}</span> <span className="s">{bytes(a.bytes)}</span>
      <button className="icon-btn" title="Remove" aria-label={"Remove " + a.name} disabled={disabled} onClick={onRemove}><Icon name="close" /></button>
    </span>
  );
}

/** An image waiting to be sent, as a thumbnail (user 2026-10-09 07:06Z);
 *  the file chip if it can't be read. */
function AttThumb({ a, onRemove, onEdit, editLabel, disabled }: { a: NewAttachment; onRemove: () => void; onEdit?: () => void; editLabel?: string; disabled?: boolean }) {
  const url = useFilePreview(a.source, a.name);
  if (url === "failed") return <AttChip a={a} onRemove={onRemove} disabled={disabled} />;
  return (
    <span className="attthumb" title={fileTitle(a.name, a.bytes)}>
      {url ? <img src={url} alt={a.name} draggable={false} onClick={disabled ? undefined : onEdit} style={onEdit ? { cursor: "pointer" } : undefined} /> : <span className="ph"><Icon name="image" /></span>}
      {/* a picture attached here and not sent yet takes the pencil (user 2026-12-06 14:20Z, 14:33Z) */}
      {onEdit ? <button className="icon-btn att-edit" title={editLabel} aria-label={editLabel + " " + a.name} disabled={disabled} onClick={onEdit}><Icon name="edit" /></button> : null}
      <button className="icon-btn" title="Remove" aria-label={"Remove " + a.name} disabled={disabled} onClick={onRemove}><Icon name="close" /></button>
    </span>
  );
}

function keepMentionItemInView(listEl: HTMLElement, activeEl: HTMLElement | null): void {
  if (!activeEl) return;
  if (listEl.clientHeight > 0 && activeEl.offsetHeight > 0) {
    const itemTop = activeEl.offsetTop;
    const itemBottom = itemTop + activeEl.offsetHeight;
    if (itemTop < listEl.scrollTop) {
      listEl.scrollTop = itemTop;
    } else if (itemBottom > listEl.scrollTop + listEl.clientHeight) {
      listEl.scrollTop = itemBottom - listEl.clientHeight;
    }
    return;
  }
  activeEl.scrollIntoView?.({ block: "nearest" });
}

/** A row of the mention list: a contact, or a feed (Mail hub feeds, design 5.5). `id`: the address or the feed key. */
/** `thread`: a thread a mention can name (lib/threadMentions.ts); its `id` is the thread's chat key. */
interface MentionItem { id: string; contact?: Contact; feed?: FeedMentionRow; thread?: ThreadMentionRow<Thread> }

/** The other feeds on your hubs for the mention list's query (B1's `findFeeds`), asked a moment after typing stops;
 *  null while the list is closed (`q` null) or before the hubs answered. */
function useFeedFind(q: string | null): readonly FeedMentionRow[] | null {
  const [r, setR] = useState<{ q: string; rows: FeedMentionRow[] } | null>(null);
  useEffect(() => {
    if (q === null) return;
    let live = true;
    const t = setTimeout(() => { api.findFeeds(q).then((found) => { if (live) setR({ q, rows: found.hits.map((h) => ({ ...h, own: false })) }); }, () => {}); }, 180);
    return () => { live = false; clearTimeout(t); };
  }, [q]);
  return q !== null && r?.q === q ? r.rows : null;
}

function FeedMentionAvatar({ f, quiet }: { f: FeedMentionRow; quiet?: boolean }) {
  // a found feed (not in your list): its picture by the hub's picture_at, asked once its row is on screen (K68)
  const [av, setAv] = useState<HTMLSpanElement | null>(null);
  const onScreen = useOnScreen(f.own ? null : av?.closest(".mention-item") ?? null);
  const src = useFeedPicture(f.key, f.picture as PictureMeta | null, f.own ? undefined : { at: f.picture_at, onScreen });
  return <FeedAvatar ref={setAv} name={f.name} slug={f.slug} size={24} src={src} state={f.own ? f.state : null} quiet={quiet} />;
}

export function Composer({ peer, c, hubs, msgs, replies, picked, cardState, pos, onRemoveReply, onUnpick, onCancelReply, onSent, ref, off, of, via, onUnsendLast, draftQuestion = null, onChangeQuestion, feed }: Props) {
  // which thread each chat this box showed was (a draft save says it: one that comes after that thread went and
  // another took its name is not kept for the other; second review batch, finding 5)
  const ofs = useRef(new Map<string, string>());
  if (of) ofs.current.set(peer, of);
  const platform = usePlatform();
  const os = useOs();
  const web = useWeb() || isWeb;
  const enter = useEnterKey();
  const snap = useSnap();
  const [text, setText] = useState("");
  const [caret, setCaret] = useState(0);
  const [selection, setSelection] = useState<{ key: string | null; index: number; pick: string | null }>({
    key: null,
    index: -1,
    pick: null,
  });
  const [shownState, setShownState] = useState<{ key: string | null; count: number }>({
    key: null,
    count: MENU_STEP,
  });
  const [below, setBelow] = useState(false);
  const [dismissedAt, setDismissedAt] = useState<string | null>(null);
  const [atts, setAtts] = useState<NewAttachment[]>([]);
  const [err, setErr] = useState<string | null>(null);
  const [allReplies, setAllReplies] = useState(false);
  const [optionsOpen, setOptionsOpen] = useState(false);
  const [optionsFocusSeq, setOptionsFocusSeq] = useState(0);
  const draftQuestionRef = useRef<DraftQuestion | null>(draftQuestion);
  draftQuestionRef.current = draftQuestion;
  const preparation = usePreparation(peer);
  const sending = preparation?.phase === "preparing";
  const ta = useRef<HTMLTextAreaElement>(null);
  const listRef = useRef<HTMLDivElement>(null);
  const moreRef = useRef<HTMLDivElement>(null);
  const mentionSessionRef = useRef(0);
  const wasMentionOpenRef = useRef(false);
  const prevSessionKeyRef = useRef<string | null>(null);
  const prependAnchorRef = useRef<{ scrollHeight: number; scrollTop: number } | null>(null);
  const scrollSnapRef = useRef<{ scrollHeight: number; scrollTop: number } | null>(null);
  const userScrolledRef = useRef(false);
  const lastScrollSourceRef = useRef<"init" | "user" | "keyboard">("init");
  const programmaticScrollTopRef = useRef<number | null>(null);
  const keyMoveSeqRef = useRef(0);
  const ackedKeyMoveSeqRef = useRef(0);
  const saveT = useRef<ReturnType<typeof setTimeout> | null>(null);
  const textRef = useRef(text);
  textRef.current = text;
  const refreshId = refreshKey("composer", getSnap().state?.me?.address ?? "", peer);
  const retainedRefresh = useRestoredRefreshState<{text:string;atts:NewAttachment[];draftQuestion?:DraftQuestion|null}>(refreshId);
  useRefreshState(refreshId, () => {
    if (sending) throw Error("Wait for the message to finish preparing before refreshing.");
    return {text:textRef.current,atts:attsRef.current,draftQuestion:draftQuestionRef.current};
  });
  // typing heartbeats while our user writes (hub feature `typing`, user
  // 2026-10-13 22:33Z): an edit with text tells the core, at most every
  // 250 ms; a cleared box, a sent message, another chat or the app leaving
  // the front stops it. The core sends only the address, never the draft.
  const typingOn = useRef(false);
  const typingAt = useRef(0);
  const composing = (on: boolean, to = peer) => {
    if (feed) return; // a feed has no typing (design 5.3)
    if (!on) {
      if (typingOn.current) { typingOn.current = false; void api.composing(to, false).catch(() => {}); }
      return;
    }
    const t = performance.now();
    if (typingOn.current && t - typingAt.current < 250) return;
    typingOn.current = true; typingAt.current = t;
    void api.composing(to, true).catch(() => {});
  };
  const composingRef = useRef(composing);
  composingRef.current = composing;
  useEffect(() => {
    const away = () => { if (document.visibilityState !== "visible" || (platform === "desktop" && !document.hasFocus())) composingRef.current(false); };
    const gone = () => composingRef.current(false);
    window.addEventListener("blur", away); document.addEventListener("visibilitychange", away); window.addEventListener("pagehide", gone);
    return () => { window.removeEventListener("blur", away); document.removeEventListener("visibilitychange", away); window.removeEventListener("pagehide", gone); };
  }, [platform]);

  // load this chat's draft; flush the previous chat's on switch
  useEffect(() => {
    let live = true;
    setText(""); setCaret(0); setSelection({ key: null, index: -1, pick: null }); setShownState({ key: null, count: MENU_STEP }); setDismissedAt(null); setAtts([]); setErr(null); setOptionsOpen(false);
    const saved = getPreparation(peer);
    const refreshed = retainedRefresh;
    if (refreshed) {
      setText(refreshed.text); setAtts(refreshed.atts); noteDraft(peer, refreshed.text);
      if (refreshed.draftQuestion !== undefined) onChangeQuestion?.(refreshed.draftQuestion);
      void api.setDraft(peer, refreshed.text, ofs.current.get(peer)).catch(() => {});
    } else if (saved && saved.phase !== "queued") {
      const draft = saved.retainedDraft ?? saved.message;
      setText(draft.body); setAtts(draft.attachments ?? []);
    }
    else api.draft(peer).then((d) => { if (live && d && !getPreparation(peer) && !holdsDraft(peer, d)) { setText(d); noteDraft(peer, d); } }, () => {});
    return () => {
      live = false;
      // leaving the chat ends its typing
      composingRef.current(false, peer);
      if (saveT.current) { clearTimeout(saveT.current); saveT.current = null; void api.setDraft(peer, textRef.current, ofs.current.get(peer)).catch(() => {}); }
    };
  }, [peer]);
  // Queued messages empty the box. Legacy retained preparation state remains
  // readable. Replies are left to onSent: Reply in the
  // chat still works while the files are prepared, and a reply chosen then
  // isn't part of this message (review R3)
  useEffect(() => {
    if (preparation?.phase !== "queued") return;
    setText(preparation.retainedDraft?.body ?? "");
    setCaret(0); setSelection({ key: null, index: -1, pick: null }); setShownState({ key: null, count: MENU_STEP }); setDismissedAt(null);
    setAtts(preparation.retainedDraft?.attachments ?? []); setErr(null);
    clearPreparation(peer);
    onSent(preparation.message);
    if (platform !== "android" || document.activeElement === ta.current) ta.current?.focus();
  }, [preparation, peer, onSent, platform]);

  useLayoutEffect(() => {
    const t = ta.current; if (!t) return;
    t.style.height = "auto";
    t.style.height = Math.min(platform === "android" ? 132 : 200, t.scrollHeight) + "px";
  }, [text, platform]);

  const change = (v: string) => {
    if (sending) return;
    composing(!!v.trim());
    clearPreparation(peer);
    setText(v); setErr(null);
    noteDraft(peer, v);
    if (saveT.current) clearTimeout(saveT.current);
    saveT.current = setTimeout(() => { saveT.current = null; void api.setDraft(peer, v, ofs.current.get(peer)).catch(() => {}); }, 400);
  };

  const syncCaret = () => {
    const el = ta.current;
    if (el) setCaret(el.selectionStart ?? textRef.current.length);
  };
  // feeds (Mail hub feeds, design 5.5): `@feed:` and `#` open a list of feeds only; a plain `@` lists the feeds of your
  // list after the contacts (never `@net:`, which is addresses, nor a kind filter word)
  // threads (lib/threadMentions.ts): `@thread:` opens a list of threads only, `#` lists threads and feeds together, and
  // a plain `@` lists the threads after the contacts, as it lists the feeds
  const threadTok = sending ? null : threadMentionToken(text, caret);
  const feedTok = sending || threadTok ? null : feedMentionToken(text, caret);
  const contactTok = sending || feedTok || threadTok ? null : activeMentionToken(text, caret);
  const mentionTok = feedTok || threadTok ? null : contactTok;
  const listTok: { start: number; end: number } | null = threadTok ?? feedTok ?? mentionTok;
  const mentionKey = threadTok ? `thread:${threadTok.start}:${threadTok.query}` : feedTok ? `feed:${feedTok.start}:${feedTok.by}:${feedTok.query}` : mentionTok ? `${mentionTok.start}:${mentionTok.kind ?? ""}:${mentionTok.query}` : null;
  const canShowMention = !sending && listTok !== null && dismissedAt !== mentionKey;
  // K36: a plain @ lists the feeds of your list only and asks no hub; @feed: and # search the hubs too
  const feedQ = !canShowMention ? { query: null, search: null } : feedListQueries(feedTok,
    mentionTok && !mentionTok.kind && !/^@net:/i.test(text.slice(mentionTok.start, mentionTok.end)) ? mentionTok.query : null);
  const feedQuery = feedQ.query;
  // the thread list's query: `@thread:`, `#` (not `@feed:`, which lists feeds only), or the plain `@` the feeds follow
  // (`#` and digits only, `See #1`: no thread is offered, so Enter sends the text; lib/threadMentions.ts `hashThreadQuery`)
  const threadQuery = !canShowMention ? null : threadTok ? threadTok.query : feedTok ? (feedTok.by === "hash" ? hashThreadQuery(feedTok.query) : null) : feedQuery;
  const localOrgs = useLocalOrgtree(platform === "desktop").orgs;
  const foundFeeds = useFeedFind(feedQ.search);
  const contacts = useMemo(
    () => mentionContacts(snap),
    [snap.directory, snap.chats, snap.byAddr, snap.state?.me?.address],
  );
  const recencySessionRef = useRef<{
    start: number;
    msgs: readonly Message[] | undefined;
    contacts: Contact[];
    recency: ReadonlyMap<string, number>;
  } | null>(null);
  if (!canShowMention || !mentionTok) {
    recencySessionRef.current = null;
  } else if (
    recencySessionRef.current === null ||
    recencySessionRef.current.start !== mentionTok.start ||
    recencySessionRef.current.msgs !== msgs ||
    recencySessionRef.current.contacts !== contacts
  ) {
    recencySessionRef.current = {
      start: mentionTok.start,
      msgs,
      contacts,
      recency: extractMentionRecency(msgs ?? [], contacts, snap),
    };
  }
  const activeRecency = recencySessionRef.current?.recency;
  // only the contact list ranks by who was mentioned: `@thread:`, `@feed:` and `#` must not read every chat for it
  const mentioned = useAccountMentions(canShowMention && mentionTok !== null, snap.chats, contacts, peer, msgs, snap.state?.me?.address);
  // THE THREADS A MENTION CAN NAME, IN ORDER (lib/threadMentions.ts): worked out when the threads, the chats or the
  // open chat change, never on a keystroke. A thread's time is its chat's newest message; a feed's box has no contact.
  const isFeed = Boolean(feed);
  const myAddress = snap.state?.me?.address;
  const threadsWanted = threadQuery !== null;
  const threadCatalog = useMemo(() => {
    if (!threadsWanted) return [];
    const chatAt = new Map(snap.chats.map((x) => [x.peer, msgTime(x.last) || 0] as const));
    return threadMentionCatalog(snap.threads, {
      chat: isFeed ? null : contactOf(peer), me: myAddress, orgs: localOrgs,
      kindOf: (c) => snap.byAddr.get(c)?.kind ?? "", nameOf: (c) => displayName(snap.byAddr.get(c), c),
      at: (key) => chatAt.get(key) ?? 0,
    });
  }, [threadsWanted, snap.threads, snap.chats, snap.byAddr, myAddress, localOrgs, peer, isFeed]);
  // (your feeds' times, read only while `#` lists them beside the threads)
  const hashOpen = feedTok?.by === "hash";
  const feedAt = useMemo(() => (hashOpen ? new Map(snap.feeds.map((x) => [x.key, Date.parse(x.sort_at ?? "") || 0] as const)) : null), [hashOpen, snap.feeds]);
  const rankedMentions = useMemo((): MentionItem[] => [
    ...(canShowMention && mentionTok
      ? filterMentionContacts(contacts, hubs, snap.chats, mentionTok.query, activeRecency, mentioned, mentionTok.kind).map((c) => ({ id: c.address, contact: c }))
      : []),
    ...((): MentionItem[] => {
      const feeds = feedQuery !== null ? rankFeedMentions(snap.feeds, foundFeeds, feedQuery) : [];
      // a keystroke only narrows the catalog
      const threads = threadQuery !== null ? filterThreadMentions(threadCatalog, threadQuery) : [];
      // `#`: threads and feeds in one order (Orgtree's); elsewhere the threads, then the feeds
      if (hashOpen) return hashMentionList(threads, feeds, (key) => feedAt?.get(key) ?? 0);
      return [...threads.map((t) => ({ id: t.key, thread: t })), ...feeds.map((f) => ({ id: f.key, feed: f }))];
    })(),
  ], [canShowMention, mentionTok, contacts, hubs, snap.chats, activeRecency, mentioned, feedQuery, snap.feeds, foundFeeds, threadQuery, threadCatalog, feedAt, hashOpen]);
  const hasMentions = rankedMentions.length > 0;
  const sessionTokenKey = listTok && mentionKey ? `${text.slice(0, listTok.start)}:${mentionKey}` : null;
  if (!hasMentions || !mentionKey || !sessionTokenKey) {
    wasMentionOpenRef.current = false;
    prevSessionKeyRef.current = null;
  } else if (!wasMentionOpenRef.current || prevSessionKeyRef.current !== sessionTokenKey) {
    wasMentionOpenRef.current = true;
    prevSessionKeyRef.current = sessionTokenKey;
    mentionSessionRef.current += 1;
    prependAnchorRef.current = null;
    scrollSnapRef.current = null;
    userScrolledRef.current = false;
    lastScrollSourceRef.current = "init";
    programmaticScrollTopRef.current = null;
  }
  const sessionKey = hasMentions && mentionKey ? `${mentionSessionRef.current}:${mentionKey}` : null;
  const shown = sessionKey && shownState.key === sessionKey ? shownState.count : MENU_STEP;
  // Drawn bottom-up (the best match last, next to the box), oldest first.
  const mentionItems = useMemo(() => rankedMentions.slice(0, shown).reverse(), [rankedMentions, shown]);
  const mentionOpen = mentionItems.length > 0;
  const moreMentions = rankedMentions.length > shown;
  const capturePrependAnchor = () => {
    if (prependAnchorRef.current) return;
    const el = listRef.current;
    if (el) {
      prependAnchorRef.current = { scrollHeight: el.scrollHeight, scrollTop: el.scrollTop };
    } else if (scrollSnapRef.current) {
      prependAnchorRef.current = { ...scrollSnapRef.current };
    }
  };
  const extendMentions = () => {
    if (!sessionKey || rankedMentions.length <= shown) return;
    capturePrependAnchor();
    setShownState({ key: sessionKey, count: shown + MENU_STEP });
  };
  const hasExplicitSelection = sessionKey !== null && selection.key === sessionKey;
  const activeMentionIdx = useMemo(() => {
    if (mentionItems.length === 0) return 0;
    if (!hasExplicitSelection) return mentionItems.length - 1;
    if (selection.pick) {
      const found = mentionItems.findIndex((item) => item.id === selection.pick);
      if (found >= 0) return found;
    }
    if (selection.index >= 0 && selection.index < mentionItems.length) {
      return selection.index;
    }
    return mentionItems.length - 1;
  }, [mentionItems, hasExplicitSelection, selection]);

  useLayoutEffect(() => {
    if (!mentionOpen) {
      setBelow(false);
      return;
    }
    const el = ta.current;
    if (!el) return;
    const update = () => {
      const r = el.getBoundingClientRect();
      const viewHeight = (el.ownerDocument?.defaultView ?? window).innerHeight;
      if (!viewHeight || (r.top === 0 && r.bottom === 0 && r.height === 0)) {
        setBelow(false);
        return;
      }
      const aboveRoom = r.top;
      const belowRoom = viewHeight - r.bottom;
      setBelow(aboveRoom < 224 && belowRoom > aboveRoom);
    };
    update();
    window.addEventListener("resize", update);
    window.addEventListener("scroll", update, true);
    return () => {
      window.removeEventListener("resize", update);
      window.removeEventListener("scroll", update, true);
    };
  }, [mentionOpen, text]);

  useLayoutEffect(() => {
    if (!mentionOpen || !listRef.current) return;
    const listEl = listRef.current;
    const anchor = prependAnchorRef.current;
    prependAnchorRef.current = null;
    const hasKeyMove = keyMoveSeqRef.current !== ackedKeyMoveSeqRef.current;
    if (hasKeyMove) {
      ackedKeyMoveSeqRef.current = keyMoveSeqRef.current;
    }
    if (anchor && listEl.scrollHeight > anchor.scrollHeight) {
      listEl.scrollTop = anchor.scrollTop + (listEl.scrollHeight - anchor.scrollHeight);
      programmaticScrollTopRef.current = listEl.scrollTop;
    } else if (!hasExplicitSelection && !userScrolledRef.current) {
      const maxScroll = listEl.clientHeight > 0 ? Math.max(0, listEl.scrollHeight - listEl.clientHeight) : listEl.scrollHeight;
      listEl.scrollTop = below ? 0 : maxScroll;
      programmaticScrollTopRef.current = listEl.scrollTop;
    }
    if (hasKeyMove) {
      const active = listEl.querySelector(".mention-item.active") as HTMLElement | null;
      const prevTop = listEl.scrollTop;
      keepMentionItemInView(listEl, active);
      if (listEl.scrollTop !== prevTop) {
        programmaticScrollTopRef.current = listEl.scrollTop;
      }
    }
    scrollSnapRef.current = { scrollHeight: listEl.scrollHeight, scrollTop: listEl.scrollTop };
  }, [mentionOpen, sessionKey, mentionItems, activeMentionIdx, hasExplicitSelection, below]);

  const extendMentionsRef = useRef(extendMentions);
  extendMentionsRef.current = extendMentions;
  useEffect(() => {
    const root = listRef.current;
    const marker = moreRef.current;
    const Observer = root?.ownerDocument?.defaultView?.IntersectionObserver;
    if (!mentionOpen || !moreMentions || !root || !marker || !Observer) return;
    const seen = new Observer(
      (entries) => {
        if (entries.some((e) => e.isIntersecting) && lastScrollSourceRef.current !== "keyboard") {
          extendMentionsRef.current();
        }
      },
      { root },
    );
    seen.observe(marker);
    return () => seen.disconnect();
  }, [mentionOpen, moreMentions, mentionItems.length]);

  const pickMention = (item: MentionItem) => {
    if (!listTok || sending || !mentionKey) return;
    // a feed: its full `@feed:<hub>/<slug>` (what is sent is always that form); a contact: `@net:<address>`
    // a thread: its full `@thread:<org>/<my address>/<name>`, put in as a feed's mention is
    const res = item.thread ? completeFeedMention(text, listTok, item.thread.mention) : item.feed ? completeFeedMention(text, listTok, item.feed.mention) : mentionTok && item.contact ? completeMentionText(text, mentionTok, item.contact) : null;
    if (!res) return;
    change(res.text);
    setCaret(res.caret);
    setDismissedAt(mentionKey);
    queueMicrotask(() => {
      const el = ta.current;
      if (el) {
        try {
          el.focus();
          el.setSelectionRange(res.caret, res.caret);
        } catch {}
      }
    });
  };

  const replyMetaIds = useMemo(() => {
    const ids = replies.map((r) => r.id);
    for (const p of picked) if (!ids.includes(p.card.id)) ids.push(p.card.id);
    return ids;
  }, [replies, picked]);
  const pickedMetaAnswers = useMemo(
    () => picked.map((p) => ({ question: p.card.id, picked: p.labels })),
    [picked],
  );
  const optVal = useMemo(
    () => (draftQuestion ? validateOptionsDraft(draftQuestion, replyMetaIds, pickedMetaAnswers) : null),
    [draftQuestion, replyMetaIds, pickedMetaAnswers],
  );
  // (a thread's message goes through a hub that holds the thread: that hub's limit. A feed's key holds a "/" too, but
  // its post goes to the feed's own hub, `via`)
  const inThread = !feed && !!threadOf(peer);
  const lim = limitFor(c, hubs, inThread ? findThread(snap.threads, peer)?.hubs ?? [] : null, via);
  const suffixBytes = optVal?.question ? utf8Len(optionsSuffix(optVal.question)) : 0;
  const total = utf8Len(text) + suffixBytes + atts.reduce((n, a) => n + a.bytes, 0);
  const over = lim ? total > lim.bytes : false;
  const overNote = lim ? "This message is " + bytes(total) + ". Hub " + lim.hub.name + " takes up to " + bytes(lim.bytes) + " per message, text and files together." : "";
  // a message may go with no text when it answers or skips a question card
  // (user 2026-10-11 22:42Z): a picked option answers even without text, a
  // plain reply to an open card with no text skips it (files or not):
  // each must be known first, or that message waits and retains its draft
  // (review R2). Picks and text are exclusive per card, not per send.
  const plain = replies.filter((r) => !!cardOf(r) && !r.outgoing);
  const skips = plain.filter((r) => cardState(r.id) === "open").length;
  const checking = text.trim() ? 0 : plain.filter((r) => cardState(r.id) === "unknown").length;
  const answersCard = picked.length > 0 || skips > 0;
  // Decision 2B: when Options is attached, text lives in the main box and empty text is allowed when a file or sketch is attached.
  const can = (draftQuestion
    ? (!!text.trim() || atts.length > 0) && !!optVal?.valid
    : (!!text.trim() || atts.length > 0 || answersCard)) && !checking && !over && !sending;

  const attsRef = useRef(atts);
  attsRef.current = atts;
  const addFiles = async (sources: string[]) => {
    if (getPreparation(peer)?.phase === "preparing") return null;
    clearPreparation(peer);
    setErr(null);
    const next = [...attsRef.current];
    for (const source of sources) {
      if (next.length >= MAX_FILES) { setErr("Up to " + MAX_FILES + " files per message."); break; }
      if (next.some((a) => a.source === source)) continue;
      try { const info = await api.fileInfo(source); next.push({ name: info.name, bytes: info.bytes, source }); }
      catch (e) { setErr("Can't attach " + ((!source.startsWith("content://") && source.split(/[\\/]/).pop()) || "that file") + ": " + errText(e)); }
    }
    setAtts(next);
    return next;
  };
  useImperativeHandle(ref, () => ({
    addFiles: (sources) => { if (!document.querySelector(".modal.sketch, .sketch-scr")) void addFiles(sources); },
    focus: () => ta.current?.focus(),
    busy: () => sending,
    canUndoLast: () => !sending && !off && !mentionOpen && textRef.current === "" && attsRef.current.length === 0 && !draftQuestionRef.current,
  }));
  // a file pasted into the box joins the attachments, an image since user 23:40Z and any file now (symmetry audit
  // ux10 S4, as Orgtree's composer); text still pastes as text. A file is read into memory to hand it to the app, so
  // one over MAX_PASTED_BYTES is refused with a pointer to the picker.
  const paste = async (files: File[]) => {
    const when = new Date();
    const paths: string[] = [];
    for (const [i, f] of files.entries()) {
      const image = isPastedImage(f) && !isSketchName(f.name);
      const name = image ? pastedName(f.type, when, i + 1) : f.name || "pasted-file";
      const label = image ? "pasted image" : "\u201c" + name + "\u201d";
      if (f.size > MAX_PASTED_BYTES) { setErr("Can't attach " + label + ": it is too large to paste (over " + bytes(MAX_PASTED_BYTES) + "). Attach it with the paperclip or drop it on the chat."); continue; }
      try { paths.push(await api.savePasted(name, new Uint8Array(await f.arrayBuffer()))); }
      catch (e) { setErr("Can't attach " + label + ": " + errText(e)); }
    }
    if (paths.length) await addFiles(paths);
  };
  // sketches (docs/sketches.md): the sheet at the layout root hands its png here, and stays open until it is taken
  // sketches attached here and not sent yet, by file: what they were made from, so a tap reopens them (user 14:20Z)
  const [voiceOpen, setVoiceOpen] = useState(false);
  const peerRef = useRef(peer);
  peerRef.current = peer;
  useEffect(() => { peerRef.current = peer; return () => { peerRef.current = ""; }; }, [peer]);
  const made = useRef(new Map<string, Made & { reply: string | null }>());
  const takeSketch = async (png: File, reply: string | null, m: Made, signal?: AbortSignal) => {
    const targetPeer = peer;
    const stale = () => Boolean(signal?.aborted || peerRef.current !== targetPeer);
    if (stale()) return;
    if (sending) throw new Error("the message is being sent");
    // what this sketch takes the place of: the picture it was opened from, or its own sheet's earlier Attach
    const place = () => attsRef.current.find((a) => a.source === m.replaces?.source || (!!m.sheet && made.current.get(a.source)?.sheet === m.sheet)) ?? null;
    const replaced = place();
    if (!replaced && attsRef.current.length >= MAX_FILES) throw new Error("up to " + MAX_FILES + " files per message: remove one first");
    const bytes = new Uint8Array(await png.arrayBuffer());
    if (stale()) return;
    attachStep("save");
    const path = await api.savePasted(png.name, bytes);
    if (stale()) return;
    attachStep("read");
    const info = await api.fileInfo(path);
    if (stale()) return;
    const current = attsRef.current;
    const curReplaced = place();
    if (!curReplaced && current.length >= MAX_FILES) throw new Error("up to " + MAX_FILES + " files per message: remove one first");
    const att = { name: info.name, bytes: info.bytes, source: path };
    setAtts(curReplaced ? current.map((a) => (a.source === curReplaced.source ? att : a)) : [...current, att]);
    if (curReplaced) made.current.delete(curReplaced.source);
    made.current.set(path, { ...m, reply });
    attachStep("shown");
    // a sketch on a picture answers the message the picture came in
    if (reply) addReplies(peer, [reply]);
    // what is being written stays as it is: pin notes travel in the png (user 2026-12-07 ma72307ab8a62).
    // On Android, focusing the composer textarea while .sketch-scr is still closing summons the soft keyboard behind it.
    if (platform !== "android") ta.current?.focus();
  };
  // every picture attached and not sent yet takes the pencil (user 2026-12-06 14:33Z): a sketch made here opens again
  // (Edit sketch); any other picture opens Sketch on it, and saving replaces it (Cancel keeps it)
  const reopen = (a: NewAttachment) => {
    const m = made.current.get(a.source);
    if (m) {
      requestSketch({ peer, mode: "edit", doc: m.doc, reply: m.reply, attached: { source: a.source },
        ...(m.picture ? { picture: { url: URL.createObjectURL(m.picture.blob), name: m.picture.name, bg: m.picture.bg } } : {}) });
      return;
    }
    void api.filePreview(a.source, a.name).then((buf) => {
      const url = URL.createObjectURL(new Blob([buf], { type: imageType(a.name) }));
      requestSketch({ peer, mode: "over", url, name: a.name, reply: null, attached: { source: a.source } });
    }, (e) => setErr("Can't open " + a.name + ": " + errText(e)));
  };
  // the picture is in the box: its sheet is done, whatever became of its own ending (lib/sketchAttach.ts)
  useEffect(() => { for (const a of atts) { const id = made.current.get(a.source)?.sheet; if (id) sketchLanded(id); } }, [atts]);
  const takeRef = useRef(takeSketch);
  takeRef.current = takeSketch;
  useEffect(() => (off ? undefined : registerBox(peer, (png, reply, m, signal) => takeRef.current(png, reply, m, signal))), [peer, off]);
  // the paperclip folds out: attach files, take a photo (Android / installed phone Web), or new sketch
  const [draftKey] = useState(() => "composer:" + newId());
  const syncDrafts = (sources: string[], sending: string[]) => api.setDraftCaptures(sources, sending);
  useEffect(() => { void setComposerDraftCaptures(draftKey, atts.map((a) => a.source), syncDrafts); }, [atts, draftKey]);
  useEffect(() => () => { void setComposerDraftCaptures(draftKey, [], syncDrafts); }, [draftKey]);
  const openOptions = () => {
    if (sending) return;
    setErr(null);
    if (!draftQuestionRef.current) {
      onChangeQuestion?.({ options: [], multiple: false });
      // Decision 1A: Desktop opens inline card immediately; Android attaches compact chip so 0-option questions take 1 tap.
      if (platform !== "android") {
        setOptionsOpen(true);
        setOptionsFocusSeq((n) => n + 1);
      } else {
        setOptionsOpen(false);
      }
      return;
    }
    setOptionsOpen(true);
    setOptionsFocusSeq((n) => n + 1);
  };
  const removeOptions = () => {
    setOptionsOpen(false);
    setErr(null);
    onChangeQuestion?.(null);
    ta.current?.focus();
  };
  const clip = (e: ReactMouseEvent<HTMLButtonElement>) => {
    const r = e.currentTarget.getBoundingClientRect();
    openMenu(r.left, r.top, composerAttachEntries({
      showTakePhoto: canTakePhoto(platform, web),
      onAttach: () => void attach(),
      onTakePhoto: () => void capturePhoto(),
      onSketch: () => requestSketch({ peer, mode: "blank" }),
      onOptions: feed ? undefined : openOptions,
      hasOptions: !!draftQuestionRef.current,
    }));
    // On mobile layouts, dismiss the soft keyboard once the tap lands so the
    // bottom sheet sits cleanly at the bottom (and is not covered on iOS web).
    if (platform === "android") ta.current?.blur();
  };
  const attach = async () => {
    setErr(null);
    let picked: string[];
    try { picked = await pickFiles(); } catch (e) { setErr(errText(e)); return; }
    await addFiles(picked);
  };
  const capturePhoto = async () => {
    if (sending) return;
    const targetPeer = peer;
    setErr(null);
    let source: string | null;
    try { source = await takePhoto(); } catch (e) {
      if (peerRef.current === targetPeer) setErr(errText(e));
      return;
    }
    if (!source) return;
    if (peerRef.current !== targetPeer) { void forceSyncDraftCaptures(syncDrafts); return; }
    const added = await addFiles([source]);
    if (!added?.some((a) => a.source === source)) { void forceSyncDraftCaptures(syncDrafts); }
  };

  /** What the next message answers. Every card answered is also replied to; the whole set goes oldest first. */
  const answering = (): Pick<NewOutgoing, "reply_to" | "replies" | "answers"> => {
    const all = [...replies];
    for (const p of picked) if (!all.some((r) => r.id === p.card.id)) all.push(p.card);
    all.sort((a, b) => (pos.get(a.id) ?? -1) - (pos.get(b.id) ?? -1) || msgTime(a) - msgTime(b));
    const ids = all.map((r) => r.id);
    return { reply_to: ids[0] ?? null, replies: ids.length > 1 ? ids : undefined, answers: picked.length ? picked.map((p) => ({ question: p.card.id, picked: p.labels })) : undefined };
  };

  const feedPost = (m: NewOutgoing) => api.feedSend({ id: m.id, key: m.peer, body: m.body, reply_to: m.reply_to ?? null, attachments: m.attachments ?? [] });

  const send = async () => {
    if (!can) {
      if (over) setErr(overNote);
      else if (draftQuestion && optVal && !optVal.valid && optVal.error) setErr(optVal.error);
      return;
    }
    composing(false);
    if (saveT.current) { clearTimeout(saveT.current); saveT.current = null; }
    const goes = answering(), prev = preparation?.retainedDraft ? undefined : preparation?.message;
    const message: NewOutgoing = {
      id: newId(), peer, body: text.trim(), attachments: atts, of: ofs.current.get(peer),
      ...(draftQuestion ? { kind: "question" } : {}),
      ...(draftQuestion && optVal?.question ? { question: optVal.question } : {}),
      ...(goes.reply_to || !prev ? goes : { reply_to: prev.reply_to ?? null, replies: prev.replies, answers: prev.answers }),
    };
    // The bubble shows and the box empties at once; the draft save, the send and the draft clear run after, unwaited.
    setText(""); setCaret(0); setSelection({ key: null, index: -1, pick: null }); setShownState({ key: null, count: MENU_STEP }); setDismissedAt(null);
    setAtts([]); setErr(null); setOptionsOpen(false);
    void handoffDraftCapturesToSend(draftKey, message.id, (message.attachments ?? []).map((a) => a.source), syncDrafts);
    noteDraft(peer, "");
    if (feed) {
      // a feed's post: the core keeps it (queued, sending, failed) and the feed's window shows it; a refusal before it is
      // kept puts the draft back into an empty box
      const kept = { body: text, atts };
      void feedPost(message).catch((e) => {
        if (peerRef.current !== peer) return;
        setErr(errText(e));
        if (!textRef.current && !attsRef.current.length) { setText(kept.body); setAtts(kept.atts); }
      });
    } else submitOutgoing(message);
    onSent(message);
    if (platform !== "android" || document.activeElement === ta.current) ta.current?.focus();
  };
  // A discarded failed message restores into an EMPTY box only (`overwrite: false`).
  // An unsent message restores its full state (text, attachments, replies, question picks)
  // and overwrites any existing draft (`overwrite: true`, user ruling 2026-12-06 m3bfa9e7ca7ad).
  const restore = usePendingRestore(peer);
  useEffect(() => {
    if (!restore) return;
    takeRestore(peer);
    // (never one written in another thread of this name: `discardLocal` keeps those where they are)
    if (restore.msg.of && restore.msg.of !== ofs.current.get(peer)) { void clearFailedDraftCaptures(restore.msg.id, syncDrafts); return; }
    if (!restore.overwrite && (textRef.current.trim() !== "" || attsRef.current.length > 0 || draftQuestionRef.current !== null)) { void clearFailedDraftCaptures(restore.msg.id, syncDrafts); return; }
    if (saveT.current) { clearTimeout(saveT.current); saveT.current = null; }
    clearPreparation(peer);
    const m = restore.msg;
    setText(m.body);
    setCaret(m.body.length);
    setSelection({ key: null, index: -1, pick: null });
    setShownState({ key: null, count: MENU_STEP });
    setDismissedAt(null);
    setAtts(m.attachments ?? []);
    void restoreDraftCapturesToComposer(draftKey, m.id, (m.attachments ?? []).map((a) => a.source), syncDrafts);
    setErr(null);
    noteDraft(peer, m.body);
    if (restore.overwrite) {
      void api.setDraft(peer, m.body, ofs.current.get(peer)).catch(() => {});
      setOptionsOpen(platform !== "android" && m.kind === "question");
    } else {
      const ids = m.replies ?? (m.reply_to ? [m.reply_to] : []);
      if (ids.length) setReplies(peer, ids);
      if (m.kind === "question") {
        onChangeQuestion?.(m.question ? { options: [...m.question.options], multiple: m.question.multiple } : { options: [], multiple: false });
        if (platform !== "android") setOptionsOpen(true);
      }
    }
    const el = ta.current;
    if (el) {
      el.focus();
      try { el.setSelectionRange(m.body.length, m.body.length); } catch {}
    }
  }, [restore, peer]);
  // The unsent message came back, since somebody had read it: its text goes from the box, or it is easily sent twice.
  // Only if the box still holds exactly what the unsend put there; anything changed or added stays (coordinator 2026-12-24)
  useEffect(() => registerUnsentBox(peer, (m) => {
    const put = m.attachments ?? [], has = attsRef.current;
    if (m.of && m.of !== ofs.current.get(peer)) return;
    if (textRef.current !== m.body || has.length !== put.length || has.some((a, i) => a.source !== put[i].source)) return;
    if (!holdsAnswers(peer, draftAnswersFromMessage(m))) return;
    if (saveT.current) { clearTimeout(saveT.current); saveT.current = null; }
    composingRef.current(false);
    setText(""); setCaret(0); setSelection({ key: null, index: -1, pick: null }); setShownState({ key: null, count: MENU_STEP }); setDismissedAt(null);
    setAtts([]); setErr(null); setOptionsOpen(false);
    replaceDraftAnswers(peer, { replies: [], picks: {} });
    noteDraft(peer, "");
    void api.setDraft(peer, "", ofs.current.get(peer)).catch(() => {});
  }), [peer]);

  const one = replies.length === 1 ? replies[0] : null;
  const who = one ? (one.outgoing ? "yourself" : feed ? feed.replyTo : displayName(c, contactOf(peer))) : "";
  const fold = foldAt(replies.length), folded = !allReplies && fold < replies.length;
  const mentionList = mentionOpen ? (
    <div
      ref={listRef}
      className={"mention-list" + (below ? " below" : "")}
      role="listbox"
      aria-label={threadTok ? "Mention a thread" : feedTok?.by === "hash" ? "Mention a thread or a feed" : feedTok ? "Mention a feed" : "Mention a contact"}
      onScroll={(e) => {
        const el = e.currentTarget;
        if (programmaticScrollTopRef.current !== null && Math.abs(el.scrollTop - programmaticScrollTopRef.current) <= 1) {
          programmaticScrollTopRef.current = null;
          scrollSnapRef.current = { scrollHeight: el.scrollHeight, scrollTop: el.scrollTop };
          return;
        }
        programmaticScrollTopRef.current = null;
        userScrolledRef.current = true;
        lastScrollSourceRef.current = "user";
        scrollSnapRef.current = { scrollHeight: el.scrollHeight, scrollTop: el.scrollTop };
        if (el.scrollTop <= 40) extendMentions();
      }}
    >
      {moreMentions ? <div ref={moreRef} className="mention-more" aria-hidden="true" /> : null}
      {mentionItems.map((item, idx) => {
        const active = idx === activeMentionIdx;
        const c = item.contact, f = item.feed, th = item.thread;
        return (
          <button
            key={item.id}
            type="button"
            role="option"
            aria-selected={active}
            data-mention-address={c ? c.address : undefined}
            data-mention-feed={f ? f.key : undefined}
            data-mention-thread={th ? th.key : undefined}
            title={th ? th.mention : undefined}
            className={"mention-item" + (f ? " feed" : "") + (th ? " thread" : "") + (active ? " active" : "")}
            onMouseDown={(e) => e.preventDefault()}
            onClick={() => pickMention(item)}
          >
            {c ? <>
              <PeerAvatar c={c} address={c.address} hubs={hubs} size={24} />
              <span className="mention-name ell">{displayName(c, c.address)}</span>
              <KindGlyph kind={kindOf(c)} />
              <span className="mention-addr mono ell">{"@net:" + c.address}</span>
            </> : f ? <>
              <FeedMentionAvatar f={f} quiet={f.own && snap.feeds.find((x) => x.key === f.key)?.references_only === true} />
              <span className="mention-name ell">{f.name || "#" + f.slug}</span>
              <span className="mention-addr mono ell">{f.mention}</span>
            </> : th ? <>
              {/* a thread: its mark (its picture, else the thread icon), its name, then whose thread it is */}
              <span className="mention-thread-mark"><ThreadMark t={th.source} /></span>
              <span className="mention-name ell">{th.thread}</span>
              <span className="mention-addr ell">{th.contactName}{th.open ? "" : " · Closed"}</span>
            </> : null}
          </button>
        );
      })}
    </div>
  ) : null;
  const top = (
    <>
      {one ? (
        <div className="replybar">
          {platform === "desktop" ? <Icon name="reply" className="lead" /> : null}
          <div className="rb-t"><span className="rb-who">{platform === "android" ? <Icon name="reply" style={{ width: 16, height: 16 }} /> : null}Replying to {who}</span><span className="rb-txt" dir="auto">{preview(one, snap.feeds)}</span></div>
          <button className="icon-btn" disabled={sending} onClick={onCancelReply} title="Cancel reply (Esc)" aria-label="Cancel reply"><Icon name="close" /></button>
        </div>
      ) : replies.length ? (
        <div className="replybar multi">
          {platform === "desktop" ? <Icon name="reply" className="lead" /> : null}
          <div className="rb-t">
            <span className="rb-who">{platform === "android" ? <Icon name="reply" style={{ width: 16, height: 16 }} /> : null}Replying to {replies.length} messages</span>
            {(folded ? replies.slice(0, fold) : replies).map((r) => (
              <span className="rb-item" key={r.id}>
                <span className="rb-txt" dir="auto"><b>{r.outgoing ? "You" : displayName(c, contactOf(peer))}:</b> {preview(r, snap.feeds)}</span>
                <button className="icon-btn" disabled={sending} onClick={() => onRemoveReply(r.id)} title="Don't reply to this one" aria-label={"Don't reply to: " + preview(r, snap.feeds).slice(0, 60)}><Icon name="close" /></button>
              </span>
            ))}
            {folded ? <button className="link rb-more" onClick={() => setAllReplies(true)}>and {replies.length - fold} more</button> : null}
          </div>
          <button className="icon-btn" disabled={sending} onClick={onCancelReply} title="Cancel reply (Esc)" aria-label="Cancel reply"><Icon name="close" /></button>
        </div>
      ) : null}
      {picked.length ? (
        <div className="ansrow" aria-label="Answers to send">
          {picked.map((p) => (
            <span className="anschip" key={p.card.id} title={preview(p.card, snap.feeds)}>
              <Icon name="check_circle" />
              <span className="ell"><span className="aq" dir="auto">{preview(p.card, snap.feeds)}</span> <b dir="auto">{p.labels.join(", ")}</b></span>
              <button className="icon-btn" disabled={sending} onClick={() => onUnpick(p.card.id)} title="Remove this answer" aria-label={"Remove the answer to: " + preview(p.card, snap.feeds).slice(0, 60)}><Icon name="close" /></button>
            </span>
          ))}
        </div>
      ) : null}
      {draftQuestion && optVal && platform !== "android" && optionsOpen ? (
        <OptionsEditor
          draft={draftQuestion}
          validation={optVal}
          platform={platform}
          disabled={sending}
          focusSeq={optionsFocusSeq}
          onChange={(next) => { setErr(null); onChangeQuestion?.(next); }}
          onRemove={removeOptions}
          onClose={() => setOptionsOpen(false)}
          onFocusComposer={() => ta.current?.focus()}
        />
      ) : null}
      {atts.length || (draftQuestion && optVal && (platform === "android" || !optionsOpen)) ? (
        <div className="attrow">
          {draftQuestion && optVal && (platform === "android" || !optionsOpen) ? (
            <OptionsChip
              draft={draftQuestion}
              validation={optVal}
              platform={platform}
              disabled={sending}
              onOpen={() => { setOptionsOpen(true); setOptionsFocusSeq((n) => n + 1); }}
              onRemove={removeOptions}
            />
          ) : null}
          {atts.map((a) => {
            const remove = () => { clearPreparation(peer); setAtts(atts.filter((x) => x !== a)); };
            const edit = () => reopen(a);
            return thumbable(a.name, a.bytes) ? <AttThumb key={a.source} a={a} onRemove={remove} onEdit={edit} editLabel={made.current.has(a.source) ? "Edit sketch" : "Sketch on it"} disabled={sending} /> : <AttChip key={a.source} a={a} onRemove={remove} disabled={sending} />;
          })}
        </div>
      ) : null}
      {draftQuestion && optVal && platform === "android" && optionsOpen ? (
        <OptionsEditor
          draft={draftQuestion}
          validation={optVal}
          platform={platform}
          disabled={sending}
          focusSeq={optionsFocusSeq}
          onChange={(next) => { setErr(null); onChangeQuestion?.(next); }}
          onRemove={removeOptions}
          onClose={() => setOptionsOpen(false)}
          onFocusComposer={() => ta.current?.focus()}
        />
      ) : null}
      {sending && preparation.total > 0 ? <div className="comp-preparing" role="status" aria-live="polite">
        <span className="spin" /><span><b>Preparing files...</b> {bytes(preparation.done)} / {bytes(preparation.total)}<br /><small>{preparation.name}. Your message will queue when its files are ready.</small></span>
      </div> : sending ? <div className="comp-preparing" role="status">Queuing message...</div> : null}
      {err || preparation?.error ? <div className="comp-err" role="alert"><Icon name="error" />{err || preparation?.error}</div> : null}
      {!below ? mentionList : null}
    </>
  );
  const meta = over
    ? <span style={{ color: "var(--bad)" }}>{overNote}</span>
    : <>
        {platform === "desktop" && !(feed && voiceOpen) ? (enter === "newline"
          ? <span><kbd>Ctrl</kbd>+<kbd>Enter</kbd> send · <kbd>Enter</kbd> new line</span>
          : <span><kbd>Enter</kbd> send · <kbd>Shift</kbd>+<kbd>Enter</kbd> new line</span>) : null}
        {feed && (atts.length || voiceOpen) ? <span className="feed-files-note">{feedFilesNote(feed.hubName)}</span> : null}
        {picked.length ? <span className="answer-note">Picked cards use their options; other reply targets use your message.</span> : null}
        {checking ? <span className="skipnote">Checking whether {checking === 1 ? "the question you reply to is" : checking + " questions you reply to are"} still open</span>
          : skips && !text.trim() ? <span className="skipnote">Sending with no text skips {skips === 1 ? "the question" : skips + " questions"} you reply to</span> : null}
        {isLong(text) ? <span className="count">{num(text.length)} characters · shows collapsed</span> : null}
      </>;
  const row = (
    <div className="comp-row">
      <div className="comp-box">
        {/* keep focus through mousedown (as Send does) so a soft keyboard cannot hide mid-press and shift the button */}
        <button className="icon-btn" disabled={sending} onMouseDown={(e) => e.preventDefault()} onClick={clip} title="Attach" aria-label="Attach" aria-haspopup="menu"><Icon name="attach" /></button>
        <textarea disabled={sending} ref={ta} rows={1} value={text} spellCheck dir="auto" aria-label={feed ? feedPlaceholder(feed.slug) : draftQuestion ? "Ask " + displayName(c, contactOf(peer)) + " a question" : "Message " + displayName(c, contactOf(peer))} placeholder={feed ? feedPlaceholder(feed.slug) : draftQuestion ? "Ask " + displayName(c, contactOf(peer)) + " a question…" : "Message " + displayName(c, contactOf(peer))}
          onChange={(e) => { setCaret(e.target.selectionStart ?? e.target.value.length); setDismissedAt(null); change(e.target.value); }}
          onSelect={syncCaret}
          onClick={syncCaret}
          onKeyUp={syncCaret}
          onPaste={(e) => {
            const pasted = pastedFiles(e.clipboardData);
            if (pasted.length) { e.preventDefault(); void paste(pasted); return; }
            // Linux: WebKitGTK's paste event holds no picture; read the clipboard natively, as right-click Paste does
            if (needsNativePaste(e.clipboardData, os, platform === "desktop", web)) {
              e.preventDefault();
              const f = e.currentTarget;
              void pasteInto(f, f.selectionStart ?? f.value.length, f.selectionEnd ?? f.value.length, true);
            }
          }}
          onKeyDown={(e) => {
            if (mentionOpen && !e.nativeEvent.isComposing) {
              if (e.key === "ArrowDown" || e.key === "ArrowUp") {
                e.preventDefault();
                e.stopPropagation();
                const step = (e.key === "ArrowDown") === !below ? 1 : -1;
                if (step === 1) {
                  if (activeMentionIdx >= mentionItems.length - 1) return;
                  const next = activeMentionIdx + 1;
                  lastScrollSourceRef.current = "keyboard";
                  keyMoveSeqRef.current += 1;
                  setSelection({ key: sessionKey, index: next, pick: mentionItems[next]?.id ?? null });
                  return;
                }
                if (activeMentionIdx > 0) {
                  const next = activeMentionIdx - 1;
                  lastScrollSourceRef.current = "keyboard";
                  keyMoveSeqRef.current += 1;
                  setSelection({ key: sessionKey, index: next, pick: mentionItems[next]?.id ?? null });
                  return;
                }
                if (sessionKey && rankedMentions.length > shown) {
                  const nextCount = shown + MENU_STEP;
                  const nextLen = Math.min(rankedMentions.length, nextCount);
                  const nextTarget = rankedMentions[shown];
                  const nextIdx = Math.max(0, nextLen - 1 - shown);
                  capturePrependAnchor();
                  lastScrollSourceRef.current = "keyboard";
                  keyMoveSeqRef.current += 1;
                  setShownState({ key: sessionKey, count: nextCount });
                  setSelection({ key: sessionKey, index: nextIdx, pick: nextTarget?.id ?? null });
                }
                return;
              }
              if ((e.key === "Tab" && !e.shiftKey) || (e.key === "Enter" && !e.shiftKey && !e.ctrlKey && !e.metaKey && !e.altKey)) {
                const chosen = mentionItems[activeMentionIdx];
                if (chosen) { e.preventDefault(); e.stopPropagation(); pickMention(chosen); return; }
              }
              if (e.key === "Escape") {
                e.preventDefault();
                e.stopPropagation();
                setSelection({ key: null, index: -1, pick: null });
                if (mentionKey) setDismissedAt(mentionKey);
                return;
              }
            }
            // Ctrl+Z (Cmd+Z on macOS) in an EMPTY box (no text, no attachments) unsends your
            // most recent message in this chat or thread, or shows the same refusal notice as the
            // menu (never silent); with text it keeps normal undo, and ArrowUp is untouched.
            const undoMod = os === "macos" ? e.metaKey && !e.ctrlKey : e.ctrlKey && !e.metaKey;
            if (!e.defaultPrevented && undoMod && !e.shiftKey && !e.altKey && !e.repeat && !e.nativeEvent.isComposing && !mentionOpen && !sending
              && !isOverlayOrMenuOpen(e.nativeEvent)
              && e.key.toLowerCase() === "z" && text === "" && atts.length === 0 && !draftQuestion && onUnsendLast && msgs?.length) {
              for (let i = msgs.length - 1; i >= 0; i--) {
                if (msgs[i].outgoing) {
                  e.preventDefault();
                  e.stopPropagation();
                  onUnsendLast(msgs[i]);
                  break;
                }
              }
              return;
            }
            if (platform === "desktop" && sendsOnEnter(enter, { key: e.key, shiftKey: e.shiftKey, ctrlKey: e.ctrlKey, metaKey: e.metaKey, isComposing: e.nativeEvent.isComposing })) { e.preventDefault(); void send(); }
            // Escape cancels the reply as its × does; an IME composition or an
            // open modal keeps the key
            else if (e.key === "Escape" && replies.length && !sending && !e.nativeEvent.isComposing
              && !document.querySelector(".modal, .dialog")) { e.stopPropagation(); e.preventDefault(); onCancelReply(); }
          }} />
      </div>
      <VoiceNote key={JSON.stringify([peer, of])} peer={peer} of={of} onOpen={setVoiceOpen}
        disabled={sending || (inThread && !of)} limit={Math.min(MAX_PASTED_BYTES, lim?.bytes ?? Infinity)}
        typed={!!text.trim()} answering={answering}
        // (also when another chat has taken this one's place: the replies are cleared in the chat they belong to)
        post={feed ? feedPost : api.send}
        // (a feed's window holds its reply itself, and goes to the new post, unless another view has its place by now)
        queued={(m) => {
          if (!feed) { sentDraftAnswers(m.peer, m); void refreshChats(); }
          else if (peerRef.current === m.peer) onSent(m);
        }} />
      {/* pressing Send leaves the focus (and Android's keyboard) in the message box */}
      <button className="sendbtn" disabled={!can} onMouseDown={(e) => e.preventDefault()} onClick={send}title={platform === "desktop" ? (enter === "newline" ? "Send (Ctrl+Enter)" : "Send (Enter)") : "Send"} aria-label="Send"><Icon name="send" /></button>
    </div>
  );
  if (off && !sending) {
    const note = <div className="comp-off" role="status"><Icon name="cloud_off" /><span>{off}</span></div>;
    return platform === "android" ? <div className="composer">{note}</div> : <div className="composer"><div className="composer-in">{note}</div></div>;
  }
  if (platform === "android") return <div className="composer">{top}{row}{below ? mentionList : null}<div className="comp-meta">{meta}</div></div>;
  return <div className="composer"><div className="composer-in">{top}{row}{below ? mentionList : null}<div className="comp-meta">{meta}</div></div></div>;
}
