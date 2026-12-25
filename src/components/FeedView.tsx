// An open feed (Feeds B3; design 5.3, mockup sections 3 and 7): one board on one hub with many senders. A sibling of
// Conversation.tsx that shares its parts (Timeline.tsx, MessageView, Composer, the follow-bottom module) rather than a
// mode of it: a chat is bound to one contact all the way through, a feed has none. Where a feed deliberately differs
// from a chat: runs are one sender's posts (the sender's line over each, K24); no typing row, presence, route chip or
// question cards, and a reply answers one post. What can be done with a post is what can be done with a chat's message
// (messageActions.tsx, user 2026-12-23), but no translation and no read receipts: a hub has neither for posts. The header names the feed's hub and carries Subscribe; and the
// unread divider and the up jump exist only here (lib/feedview.ts).
//
// The timeline's scrollTop is the follow-bottom module's alone (lib/followbottom.ts, docs/follow-bottom.md): the first
// placement is feed.open, a jump feed.reveal, "to the newest" feed.follow. Loading under the divider is an older page
// arriving above the reader, whose row the module keeps.
import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { api, type FeedLoaded, type FeedPost, type Message } from "../api";
import { Icon } from "../lib/icons";
import { copyText, errText } from "../lib/native";
import { toast } from "../lib/toast";
import { openMenu } from "../lib/ctxmenu";
import { displayName, hubName, kindOf, preview } from "../lib/peers";
import { isLocalId, onFeedChange, onHubChange, useFeedRow, useFeedTimeline, useSnap } from "../lib/store";
import { useHeadFit } from "../lib/useHeadFit";
import { gone, useLineParts } from "../lib/useLineParts";
import { tellFeedViewing, useDocumentVisible } from "../lib/visibility";
import { refetchFeed } from "../lib/refetch";
import { useFollowBottom } from "../lib/usefollowbottom";
import { canReactOn } from "../lib/reactions";
import { countsSince, FEED_REFETCH_LABEL, feedHeaderShape, feedOpenOnStale, feedReopenOnHub, feedRows, feedStatusLine, feedSubscribeWhy, feedTitle, dividerText, fillAction, sinceText, SKIPPED_TEXT, subscribedMenu, subscribedPick, topAction, upJump } from "../lib/feedview";
import { postsById } from "../lib/feedpost";
import { useFeedPicture } from "../lib/pictures";
import { postsOnScreen } from "../lib/attops";
import { Composer, type ComposerApi } from "./Composer";
import { MessageView, REMOVE_POST, canRemovePost, type FeedBubble } from "./MessageView";
import { SelectAppbar, SelectBar, useMessageActions, useMessageSelection } from "./messageActions";
import { DayRow, JumpButton, useTimelineFit } from "./Timeline";
import { TRIM_AT, TRIM_KEEP } from "./Conversation";
import { feedCopyMentionEntry, feedRemoveEntry } from "./ChatList";
import { FeedAvatar, pressKeys, usePlatform } from "./ui";

const NO_POSTS: FeedPost[] = [];
/** How far under the feed's top edge a jump puts the post it lands on: clear of the up jump (12 px + 40 px). */
const LAND_OFFSET = 60;

interface Props {
  feedKey: string;
  /** The window is in front and in use: posts on screen count as read (the chat's reading rule, visibility.ts). */
  reading: boolean;
  /** Android: back to the list. */
  onBack?: () => void;
  /** The feed left your list while shown (Remove from list here, from its row or on another device): leave it, as
   *  closing a chat does (Android: back to the list; desktop: the empty state). */
  onLeave: () => void;
  /** Open a chat: "Message privately", an address in a post. */
  onOpenAddr: (key: string) => void;
  /** a feed mention chip in a post: show that feed (the core call was the chip's; B2's openFeedChip) */
  onOpenFeed: (key: string) => void;
  /** Open that address's Contact info (desktop panel, Android screen). */
  onContactInfo?: (address: string) => void;
  /** The feed's info: desktop toggles its panel, Android opens its screen. */
  onFeedInfo: () => void;
  /** Desktop: the info panel is open. */
  infoOn?: boolean;
  /** Android: the app bar's menu. */
  onMenu?: () => void;
  /** Message info for a post. */
  onInfo?: (m: Message) => void;
  /** Forward posts, named as the core takes them (`<feed key>/<post id>`): the layout opens Forward to. */
  onForward?: (ids: string[], done: () => void) => void;
  /** A post to show (the info panel's file "Show in chat"); a new object repeats the same post. */
  showPost?: { id: string } | null;
}

/** A post on screen for less than this hasn't been read (ms). */
const SEEN_MS = 250;

export function FeedView({ feedKey: key, reading, onBack, onLeave, onOpenAddr, onOpenFeed, onContactInfo, onFeedInfo, infoOn, onMenu, onInfo, onForward, showPost }: Props) {
  const platform = usePlatform();
  const snap = useSnap();
  const hubs = snap.state?.hubs || [];
  // the address book: the same map until the directory is re-read, so the rows and the quotes' names follow it
  const byAddr = snap.byAddr;
  // the list's row, or the core's while the feed is pending_create (K20: confirmed in the create step, not posted to)
  const f = useFeedRow(key);
  const picSrc = useFeedPicture(f?.key ?? null, f?.picture);
  // a feed that leaves your list while shown is left (onLeave), on both layouts
  const listed = !!f, wasListed = useRef(listed);
  useEffect(() => { if (wasListed.current && !listed) onLeave(); wasListed.current = listed; }, [listed, onLeave]);
  const tl = useFeedTimeline(key);
  const posts = tl?.posts ?? NO_POSTS;
  const unreadBehind = tl?.unread_behind ?? 0;
  const hubUrl = f?.hub ?? "";
  const hubLabel = hubName(hubs, hubUrl);
  const title = f ? feedTitle(f) : "";
  const me = snap.state?.me?.address ?? null;

  // K35: feedOpen means "the reader is looking at this feed now" (the core reads the newest page when its copy isn't
  // current, a read that marks what it returns, and records the visit): only while the window is read, once when the
  // feed opens read or when reading first starts, and again on each return to reading; never in a window nobody reads
  const wasReading = useRef(false);
  useEffect(() => { wasReading.current = false; }, [key]);
  useEffect(() => {
    if (reading && !wasReading.current) void api.feedOpen(key).catch((e) => toast(errText(e)));
    wasReading.current = reading;
  }, [key, reading]);
  // K52: an own post the hub took (queued or sending in the last timeline, in the outbox no more) while the window is
  // read asks feedOpen once more, so the window shows it where the hub has it with the posts made in between; only
  // for a feed you don't subscribe to (delivery brings a subscribed feed's post). A failed post that goes is no take,
  // and in a window nobody reads nothing is asked.
  const sendingIds = useRef<{ key: string; ids: Set<string> } | null>(null);
  const readingNow = useRef(reading);
  readingNow.current = reading;
  // K62 (added 08:13Z): a read window whose last load failed (its hub wasn't connected yet, as at a start before the
  // bundled hub runs) asks feedOpen again on any hub's event; once per event, only while the error stands
  const tlError = useRef<string | null>(null);
  tlError.current = tl && tl.key === key ? tl.error : null;
  useEffect(() => onHubChange(() => {
    if (feedReopenOnHub({ reading: readingNow.current, error: tlError.current })) void api.feedOpen(key).catch((e) => toast(errText(e)));
  }), [key]);
  // K66 V7: the core is told which feed's window is on screen (open, and the document visible, focused or not), and
  // null when the document is hidden, the window closes or another feed takes its place (this one unmounts first), or
  // the page goes. The core decides what it follows; the calls go one at a time, in order (tellFeedViewing)
  const onScreen = useDocumentVisible();
  useEffect(() => {
    if (!onScreen) return;
    tellFeedViewing(key);
    const off = () => tellFeedViewing(null);
    window.addEventListener("pagehide", off);
    return () => { window.removeEventListener("pagehide", off); off(); };
  }, [key, onScreen]);
  // K66 V5.3: the core's hole signal (`stale` on the feed event) asks feedOpen once at once while the window is read;
  // otherwise the next return to reading asks (the K35 effect above). The core keeps its one-per-10-s limit
  useEffect(() => onFeedChange(key, (_full, stale) => {
    if (feedOpenOnStale({ reading: readingNow.current, stale })) void api.feedOpen(key).catch((e) => toast(errText(e)));
  }), [key]);
  const subscribedNow = useRef(false);
  subscribedNow.current = f?.state === "subscribed";
  useEffect(() => {
    if (!tl || tl.key !== key) return;
    const sending = new Set<string>(), outbox = new Set<string>();
    for (const p of tl.posts) if (p.state) { outbox.add(p.id); if (p.state !== "failed") sending.add(p.id); }
    const had = sendingIds.current?.key === key ? sendingIds.current.ids : null;
    sendingIds.current = { key, ids: sending };
    if (!had || !readingNow.current || subscribedNow.current) return;
    if ([...had].some((id) => !outbox.has(id))) void api.feedOpen(key).catch((e) => toast(errText(e)));
  }, [tl, key]);

  // each post's message; one that didn't change keeps its object across re-reads, so its row doesn't re-render
  const lastMsgs = useRef<Map<string, Message> | undefined>(undefined);
  const msgs = useMemo(() => (lastMsgs.current = postsById(posts, hubUrl, lastMsgs.current)), [posts, hubUrl]);
  // K64: the posts that arrived in front of the reader (read, following the end) in this window: the since line doesn't
  // count them (FeedView is keyed on the feed, so they live as long as its window)
  const [inFront, setInFront] = useState<ReadonlySet<string>>(() => new Set());
  const rows = useMemo(() => feedRows({ posts, unread_behind: unreadBehind }, inFront), [posts, unreadBehind, inFront]);

  // ------------------------------------------------------------ the timeline and the follow-bottom module
  const selection = useMessageSelection(key);
  const { sel, hl } = selection;
  const tlEl = useRef<HTMLDivElement | null>(null);
  const afterScroll = useRef<() => void>(() => {});
  const feed = useFollowBottom({ identity: key, rows: ".tl-inner > [id^='m-']", onScroll: () => afterScroll.current() });
  const feedScroller = feed.scroller;
  const setTl = useCallback((el: HTMLDivElement | null) => { tlEl.current = el; feedScroller(el); }, [feedScroller]);
  const { changed: feedChanged, open: feedPlace, reveal: feedReveal } = feed;
  const followingNow = useRef(feed.following);
  followingNow.current = feed.following;
  useTimelineFit(tlEl, platform, feedChanged);

  // a jump the reader asked for (the up jump, a quote): the post it lands on, once its row is there
  const land = useRef<string | null>(null);
  const reveal = useCallback((id: string) => {
    const el = document.getElementById("m-" + id); if (!el) return false;
    feedReveal("m-" + id, { block: "start", offset: LAND_OFFSET });
    el.classList.remove("flash"); void el.offsetWidth; el.classList.add("flash");
    setTimeout(() => el.classList.remove("flash"), 1500);
    return true;
  }, [feedReveal]);

  const placed = useRef(false);
  const known = useRef<Set<string>>(new Set());
  useLayoutEffect(() => {
    if (!tl || (!placed.current && tl.loading && !posts.length)) { feedChanged(); return; }
    if (!placed.current) {
      // opens on the "N unread since you last looked" line, else at the newest (a chat's "new messages" line)
      placed.current = true;
      known.current = new Set(posts.map((p) => p.id));
      const first = posts.find((p) => countsSince(p, inFront));
      feedPlace(first ? { mark: "m-" + first.id, offset: 120 } : {});
      return;
    }
    // what came in at the tail (the down jump counts it for a reader further up): a page under the divider, a skipped
    // stretch filled in or our own post is none
    const arrived: string[] = [];
    let fresh = 0;
    for (let i = posts.length - 1; i >= 0 && !known.current.has(posts[i].id); i--) { fresh++; if (!posts[i].outgoing) arrived.push(posts[i].id); }
    if (fresh === posts.length) arrived.length = 0;
    known.current = new Set(posts.map((p) => p.id));
    // K64: came in while the reader reads at the end, so it is on screen as it comes: the since line doesn't count it
    if (arrived.length && readingNow.current && followingNow.current) setInFront((s) => new Set([...s, ...arrived]));
    feedChanged({ arrived });
    if (land.current && reveal(land.current)) land.current = null;
  }, [tl, posts, rows, feedChanged, feedPlace, reveal]);

  // ------------------------------------------------------------ loads
  const busy = useRef(false);
  const [loadingTop, setLoadingTop] = useState(false);
  const run = useCallback((what: () => Promise<FeedLoaded>, after?: (r: FeedLoaded) => void) => {
    if (busy.current) return;
    busy.current = true; setLoadingTop(true);
    void what().then((r) => after?.(r), (e) => toast(errText(e))).finally(() => { busy.current = false; setLoadingTop(false); });
  }, []);
  const loadUnread = useCallback(() => run(() => api.feedLoadUnread(key)), [run, key]);
  const loadOlder = useCallback(() => run(() => api.feedLoadOlder(key)), [run, key]);
  // the up jump: the next unread block, landing on its oldest unread post, so the reader reads downwards
  const jumpUp = useCallback(() => run(() => api.feedJump(key), (r) => { if (r.land && !reveal(r.land)) land.current = r.land; }), [run, key, reveal]);
  const showSkipped = useCallback((above: string) => run(() => api.feedShowSkipped(key, above)), [run, key]);
  // a quote's post: on screen, or loaded first (older pages, skipped stretches) by the core
  const jump = useCallback((id: string) => {
    if (reveal(id)) return;
    run(() => api.feedReveal(key, id), (r) => { if (!r.land) toast("That post isn't available"); else if (!reveal(r.land)) land.current = r.land; });
  }, [run, key, reveal]);

  // the info panel's "Show in chat": as a quote's jump
  const shown = useRef<typeof showPost>(null);
  useEffect(() => {
    if (!showPost || shown.current === showPost || !tl || tl.loading) return;
    shown.current = showPost;
    jump(showPost.id);
  }, [showPost, tl, jump]);

  // scrolling near the top: the next unread page on the reader's own way up while unread posts lie behind, else an
  // older page as in a chat; never both (lib/feedview.ts topAction)
  const prevTop = useRef(0);
  const trimNow = () => {
    if (posts.length > TRIM_AT && !sel.length && !hl && !busy.current && !land.current && feed.canTrim()) void api.feedTrim(key, TRIM_KEEP).catch(() => {});
  };
  const trimRef = useRef(trimNow);
  trimRef.current = trimNow;
  useEffect(() => { trimRef.current(); }, [posts.length]);
  afterScroll.current = () => {
    const el = tlEl.current; if (!el) return;
    const top = el.scrollTop;
    const act = topAction({ top, prevTop: prevTop.current, following: feed.state()?.mode === "following", unreadBehind, older: tl?.older ?? 0, busy: busy.current || !!tl?.loading });
    prevTop.current = top;
    if (act === "unread") loadUnread(); else if (act === "older") loadOlder();
    trimNow();
  };
  // a window too short to scroll: older pages until it can (never unread ones: they wait for the reader)
  useEffect(() => {
    const el = tlEl.current; if (!el || !tl) return;
    if (fillAction({ fits: el.scrollHeight <= el.clientHeight + 40, unreadBehind: tl.unread_behind, older: tl.older, busy: busy.current || tl.loading }) === "older") loadOlder();
  }, [tl, loadOlder]);

  // ------------------------------------------------------------ what is on screen
  // Posts on screen: their pictures may be fetched (design 5.3: a feed's files only when their post is on screen or
  // opened, never in the background), and while the window is read, delivered unread ones are marked (feedShown).
  const readingRef = useRef(reading);
  readingRef.current = reading;
  // each post on screen and since when; a post counts as seen after SEEN_MS in a window that is read
  const visible = useRef(new Map<string, number>());
  const readingSince = useRef(0);
  useEffect(() => { if (reading) readingSince.current = performance.now(); }, [reading]);
  const shownT = useRef<ReturnType<typeof setTimeout> | null>(null);
  const postsRef = useRef(posts);
  postsRef.current = posts;
  const flushShown = useCallback((since = Infinity) => {
    shownT.current = null;
    if (!readingRef.current) return;
    const unread = new Set(postsRef.current.filter((p) => p.unread).map((p) => p.id));
    const ids = [...visible.current].filter(([id, at]) => unread.has(id) && Math.max(at, readingSince.current) <= since).map(([id]) => id);
    if (ids.length) void api.feedShown(key, ids).catch(() => {});
  }, [key]);
  const io = useRef<IntersectionObserver | null>(null);
  useEffect(() => {
    const root = tlEl.current;
    if (!root || typeof IntersectionObserver === "undefined") return;
    const obs = new IntersectionObserver((entries) => {
      const seen: string[] = [];
      for (const e of entries) {
        const id = (e.target as HTMLElement).id.slice(2);
        if (e.isIntersecting) { if (!visible.current.has(id)) visible.current.set(id, performance.now()); seen.push(id); } else visible.current.delete(id);
      }
      if (seen.length) postsOnScreen(key, seen);
      if (!shownT.current) shownT.current = setTimeout(flushShown, SEEN_MS);
    }, { root });
    io.current = obs;
    // left while a busy window still owed the marking: what was on screen long enough is read
    return () => { obs.disconnect(); io.current = null; if (shownT.current) { clearTimeout(shownT.current); flushShown(performance.now() - SEEN_MS); } visible.current.clear(); };
  }, [key, flushShown]);
  useLayoutEffect(() => {
    const obs = io.current, root = tlEl.current; if (!obs || !root) return;
    root.querySelectorAll<HTMLElement>(".tl-inner > [id^='m-']").forEach((el) => obs.observe(el));
  }, [rows]);
  // coming back to reading (the window in front again, in use): what is on screen now counts
  useEffect(() => { if (reading && !shownT.current) shownT.current = setTimeout(flushShown, SEEN_MS); }, [reading, posts, flushShown]);

  // ------------------------------------------------------------ the posts' actions
  const comp = useRef<ComposerApi>(null);
  const [replyTo, setReplyTo] = useState<string | null>(null);
  useEffect(() => { setReplyTo(null); }, [key]);
  const reply = useCallback((m: Message) => { setReplyTo(m.id); selection.clear(); comp.current?.focus(); }, []);
  // the posts that can be acted on: a removed one is only its line
  const acting = useMemo(() => posts.filter((p) => !p.removed).map((p) => msgs.get(p.id)!), [posts, msgs]);
  const acts = useMessageActions({
    selection, id: key, platform, msgs: acting, me, timeline: tlEl, step: feed.step, focusBox: () => comp.current?.focus(),
    onReply: reply, replySelected: (ids) => { setReplyTo(ids[0]); return true; }, multiReply: false,
    sendReaction: (m, emoji, op) => { api.feedReact(key, m.id, emoji, op).catch((e) => toast(errText(e))); },
    // a long post is here as its start (P1): copying takes all of it
    copy: (m) => {
      if (posts.find((x) => x.id === m.id)?.body_bytes) api.feedBody(key, m.id).then((t) => copyText(t, "Copied"), (e) => toast(errText(e)));
      else void copyText(m.body, "Copied");
    },
    onInfo, onForward: onForward && ((ids, done) => onForward(ids.map((x) => key + "/" + x), done)),
    older: unreadBehind ? loadUnread : tl?.older ? loadOlder : null,
    cancelReply: () => { if (!replyTo || comp.current?.busy()) return false; setReplyTo(null); return true; },
  });
  const { react } = acts;
  const removePost = useCallback((m: Message) => { api.feedRemovePost(key, m.id).catch((e) => toast(errText(e))); }, [key]);
  // a failed own post's Delete drops it through the core; a sentence it answers (a try went out unanswered, or its key was
  // used) is said as a toast, as a refusal is
  const discardPost = useCallback((m: Message) => {
    api.feedDiscardPost(key, m.id).then((said) => { if (said) toast(said); }, (e) => toast(errText(e)));
  }, [key]);
  const openPrivately = useCallback((address: string) => onOpenAddr(address), [onOpenAddr]);
  const nameOf = useCallback((address: string) => displayName(byAddr.get(address), address), [byAddr]);
  // who wrote each post a quote may name: the loaded posts, and the quotes the core sent for posts not loaded
  const fromOf = useRef(new Map<string, string>());
  for (const p of posts) { fromOf.current.set(p.id, p.from); if (p.quote?.from) fromOf.current.set(p.quote.id, p.quote.from); }
  const quoteFrom = useCallback((q: Message) => (q.outgoing ? null : nameOf(fromOf.current.get(q.id) ?? "")), [nameOf]);

  // each post's quote: its loaded post, else the quote the core sent (its sender and text), else none it may show (A2)
  const quotes = useMemo(() => {
    const out = new Map<string, Message | null>();
    for (const p of posts) {
      if (!p.reply_to) continue;
      const loaded = msgs.get(p.reply_to);
      const q = p.quote;
      out.set(p.id, loaded ?? (!q || q.from === null || q.preview === null ? null : {
        id: q.id, peer: key, outgoing: q.from === me, hub: hubUrl, body: q.preview, kind: null, reply_to: null, sent_at: null, received_at: null,
        created_at: "", state: "received", fetched_at: null, delivered_at: null, read_at: null, error: null, seen: true, attachments: [],
      }));
    }
    return out;
  }, [posts, msgs, key, me, hubUrl]);

  // the rows' feed props: the SAME object per post until its message changes (MessageView is memoized)
  const bubbles = useRef(new Map<string, { m: Message; b: FeedBubble; quoteFrom: unknown; onPrivate: unknown; removePost: unknown }>());
  const bubbleOf = (p: FeedPost, m: Message): FeedBubble => {
    const had = bubbles.current.get(p.id);
    if (had && had.m === m && had.quoteFrom === quoteFrom && had.onPrivate === openPrivately && had.removePost === removePost) return had.b;
    const b: FeedBubble = {
      from: p.from, removed: p.removed, quoteFrom,
      onPrivate: openPrivately,
      onRemove: p.outgoing ? removePost : undefined,
      more: p.body_bytes ? { bytes: p.body_bytes, load: () => api.feedBody(key, p.id) } : undefined,
    };
    bubbles.current.set(p.id, { m, b, quoteFrom, onPrivate: openPrivately, removePost });
    return b;
  };
  const reactCtx = useMemo(() => ({ hubs, pinnedHub: null, blocked: false, lockedClosed: false, leftover: false, threadGone: !!f?.gone, me }), [hubs, f?.gone, me]);
  const canAct = !!f && !f.gone && !f.unavailable;

  // the rows, built once per change of what they show, as Conversation's msgRows: a fresh list of every row on each
  // keystroke (the box's draft is a new snapshot) lagged (user 2026-11-23). Names and kinds follow the address book.
  const older = loadingTop || !!(tl?.loading && posts.length);
  const desktop = platform === "desktop";
  const out = useMemo(() => {
    const out: React.ReactNode[] = [];
    if (older) out.push(<div className="tl-older" key="older" aria-label="Loading earlier posts"><span className="spin" /></div>);
    for (const r of rows) {
      if (r.k === "divider") {
        out.push(<button key="divider" className="newmark feed-divider" onClick={loadUnread} data-unread-behind={r.n}><Icon name="arrow_up" />{dividerText(r.n)}</button>);
      } else if (r.k === "day") {
        out.push(<DayRow key={"d" + r.t} t={r.t} />);
      } else if (r.k === "since") {
        out.push(<div key="since" className="feed-since" data-since={r.n}>{sinceText(r.n)}</div>);
      } else if (r.k === "skipped") {
        out.push(<div key={"gap-" + r.above} className="feed-gap" data-skipped-above={r.above}>{SKIPPED_TEXT} · <button onClick={() => showSkipped(r.above)}>Show</button></div>);
      } else {
        const p = r.post, m = msgs.get(p.id)!;
        const c = byAddr.get(p.from);
        out.push(
          <MessageView key={p.id} m={m} first={r.first} peerName={p.outgoing ? "You" : displayName(c, p.from)} peerKind={kindOf(c)} quoted={quotes.get(p.id)} hover={desktop}
            reactCtx={reactCtx} feed={bubbleOf(p, m)} selected={sel.includes(p.id)} highlighted={hl === p.id}
            onReply={reply} onReact={canAct ? react : undefined} onMoreReact={acts.openPicker} onForward={acts.forwardOne} onInfo={onInfo ? acts.info : undefined} onSelect={acts.toggle} onDelete={discardPost} onJump={jump} onOpenAddr={onOpenAddr} onOpenFeed={onOpenFeed} onContactInfo={onContactInfo} />,
        );
      }
    }
    return out;
  // bubbleOf keeps each post's feed prop in a ref, new when its message or a handler it holds changes: those are listed
  }, [older, rows, msgs, byAddr, quotes, desktop, reactCtx, canAct, reply, react, sel, hl, acts.openPicker, acts.toggle, acts.forwardOne, acts.info, onInfo, discardPost, jump, onOpenAddr, onOpenFeed, onContactInfo,
    loadUnread, showSkipped, quoteFrom, openPrivately, removePost, key]);

  // ------------------------------------------------------------ header, jump controls, box
  const up = upJump(unreadBehind);
  const upBtn = <JumpButton up show={up.show} count={up.count} onClick={jumpUp} icon="arrow_up" badge="data-unread-above" title="Jump to the unread posts further up" label={up.label} />;
  const downBtn = <JumpButton show={feed.showJump} count={feed.newBelow} onClick={() => feed.follow()} icon="arrow_down" badge="data-new-below" title="Jump to the newest post"
    label={"Jump to the newest post" + (feed.newBelow ? ", " + (feed.newBelow > 99 ? "99+" : feed.newBelow) + " new" : "")} />;
  const subscribed = f?.state === "subscribed";
  const subscribe = () => { api.feedSubscribe(key).catch((e) => toast(errText(e))); };
  const subMenu = (e: { currentTarget: HTMLElement }) => {
    const r = e.currentTarget.getBoundingClientRect();
    // 5b (K56 point 3): All posts, Only mentions and replies, then Unsubscribe; the current mode carries the check
    openMenu(r.left, r.bottom, subscribedMenu(f ?? {}).map((it) => (it === "sep" ? it : {
      label: it.label, icon: it.icon, disabled: it.disabled, title: it.title, checked: it.choice === "unsubscribe" ? undefined : it.current,
      run: () => {
        const go = subscribedPick(it);
        if (go === "unsubscribe") api.feedUnsubscribe(key).catch((er) => toast(errText(er)));
        else if (go) api.feedSetReferencesOnly(key, go.set).catch((er) => toast(errText(er)));
      },
    })));
  };
  const why = f?.unavailable ?? (f?.gone ? "This feed was removed from " + hubLabel + "." : null);
  // the button's own reason (K61): `why` and a pending feed's Subscribe, which is off until its first post; the box keeps `why`
  const subWhy = f ? feedSubscribeWhy(f, hubLabel) : null;
  // the header makes room in steps when its column is short (lib/headfit.ts, shared with the chat header): the name and
  // status line truncate, then the avatar hides, then Subscribe / Subscribed (its labelled button) shows only its icon
  const head = useRef<HTMLDivElement>(null);
  const fit = useHeadFit(head, key + "/" + (subscribed ? 1 : 0) + "/" + (f ? feedHeaderShape(f).join() : "-"));
  // the status line gives way as the chat header's does (lib/useLineParts.ts): the hub chip goes whole, with its dot
  const line = useRef<HTMLDivElement>(null);
  const parts = useLineParts(line, key + "/" + (hubLabel || ""));
  const subLabel = subscribed ? "Subscribed" : "Subscribe";
  // a phone's app bar shows it as its other icon buttons, coloured while subscribed (user 2026-12-23 m85a7625e2ed0)
  const phone = platform === "android";
  const subIconOnly = phone || fit >= 2;
  const subAttrs = { disabled: !!subWhy, title: subWhy ?? (subIconOnly ? subLabel : undefined), "aria-label": subIconOnly ? subLabel : undefined };
  const subText = phone ? null : <span className={"feed-sub-label head-lbl-t" + (subIconOnly ? " head-off" : "")}>{subLabel}</span>;
  const subBtn = !f ? null : subscribed
    ? <button className={phone ? "icon-btn feed-sub on" : "btn feed-sub head-lbl on"} onClick={subMenu} {...subAttrs} aria-haspopup="menu"><Icon name="check" />{subText}</button>
    : <button className={phone ? "icon-btn feed-sub" : "btn primary feed-sub head-lbl"} onClick={subscribe} {...subAttrs}><Icon name="bell" />{subText}</button>;
  const status = f ? feedStatusLine(f.state, f.references_only === true) : "";
  const avatar = <FeedAvatar name={f?.name ?? null} slug={f?.slug ?? ""} size={40} src={picSrc} />;
  const replies = replyTo && msgs.get(replyTo) ? [msgs.get(replyTo)!] : NO_MSGS;
  const pos = useMemo(() => new Map(posts.map((p, i) => [p.id, i])), [posts]);
  const list = useMemo(() => posts.map((p) => msgs.get(p.id)!), [posts, msgs]);
  // no feed, no box: a Composer for a feed key without its feed prop would be a chat's box and send to the key as a peer
  const box = !f ? null : <Composer ref={comp} peer={key} c={undefined} hubs={hubs} msgs={list} replies={replies} picked={NO_PICKS} cardState={settled} pos={pos}
    onRemoveReply={() => setReplyTo(null)} onUnpick={noop} onCancelReply={() => setReplyTo(null)} onSent={(m) => { setReplyTo((r) => (r && r !== m.reply_to && msgs.has(r) ? r : null)); feed.follow(); }}
    via={hubUrl || null} off={why} feed={{ slug: f.slug, hubName: hubLabel, replyTo: replyTo ? nameOf(fromOf.current.get(replyTo) ?? "") : "" }} />;
  const timeline = (
    <div className="tl-wrap">
      <div className="timeline scroll" ref={setTl} role="region" aria-label={"Posts in " + title} {...acts.timelineProps}><div className="tl-inner" ref={feed.content}>{out}</div></div>
      {upBtn}
      {downBtn}
    </div>
  );

  const hlMsg = hl ? msgs.get(hl) : undefined;

  if (platform === "android") {
    return (
      <div className="screen conv feed-view" data-feed={key}>
        {sel.length ? <SelectAppbar a={acts} gate={(m) => (canAct ? canReactOn(m, { ...reactCtx, local: isLocalId(m.id) }) : { ok: false })}
          last={(m) => (canRemovePost(m) ? { label: REMOVE_POST, icon: "delete", run: () => { removePost(m); acts.clear(); } } : null)} /> : <div className="appbar">
          <button className="icon-btn" onClick={onBack} aria-label="Back"><Icon name="back" /></button>
          <div className="who" onClick={onFeedInfo} role="button" tabIndex={0} title="Feed info" onKeyDown={pressKeys(onFeedInfo)}>
            {avatar}
            <div className="t">
              <span className="n"><span className="ell">{title}</span>{f?.name ? <span className="slug">#{f.slug}</span> : null}</span>
              <span className="s">{status}{hubLabel ? " · via " + hubLabel : ""}</span>
            </div>
          </div>
          {subBtn}
          <button className="icon-btn" onClick={onMenu} aria-label="More"><Icon name="more_vert" /></button>
        </div>}
        {timeline}
        {box}
        {acts.pickerNode}
      </div>
    );
  }
  return (
    <section className="conv feed-view" role="main" data-feed={key} onKeyDown={acts.keys}>
      <div className="conv-head" ref={head}>
        <span className={"conv-av" + (fit >= 1 ? " head-off" : "")} onClick={onFeedInfo} title="Feed info">{avatar}</span>
        <div className="who" onClick={onFeedInfo} title="Feed info">
          <div className="n1"><span className="name">{title}</span>{f?.name ? <span className="slug">#{f.slug}</span> : null}<span className="chip k-feed">Feed</span></div>
          <div className="n2" ref={line}><span className="ptext no-dot">{status}</span>{hubLabel ? <><span className={"sep" + gone(parts.hub)} /><span className="chip hubchip" title={"Posts go through hub " + hubLabel}>via {hubLabel}</span></> : null}</div>
        </div>
        {subBtn}
        {/* K65: the chat header's row after Subscribe, with its class, icons and order; which buttons follows the menu's
            one rule (feedHeaderShape). Copy mention and Remove from list are the list menu's own entries */}
        {!f ? null : feedHeaderShape(f).map((b) => b === "refetch" ? <button key={b} className="icon-btn" onClick={() => void refetchFeed(key, hubLabel, f)} title={FEED_REFETCH_LABEL} aria-label={FEED_REFETCH_LABEL}><Icon name="history" /></button>
          : b === "mention" ? <button key={b} className="icon-btn" onClick={() => feedCopyMentionEntry(f).run()} title="Copy mention" aria-label="Copy mention"><Icon name="copy" /></button>
          : b === "remove" ? <button key={b} className="icon-btn" onClick={() => feedRemoveEntry(f).run()} title="Remove from list" aria-label="Remove from list"><Icon name="close" /></button>
          : <button key={b} className={"icon-btn" + (infoOn ? " on" : "")} onClick={onFeedInfo} title="Feed info (Ctrl+I)" aria-label="Feed info" aria-pressed={!!infoOn}><Icon name="info" /></button>)}
        {f ? null : <button className={"icon-btn" + (infoOn ? " on" : "")} onClick={onFeedInfo} title="Feed info (Ctrl+I)" aria-label="Feed info" aria-pressed={!!infoOn}><Icon name="info" /></button>}
      </div>
      {timeline}
      <SelectBar a={acts} />
      {box}
      {acts.pickerNode}
      <div className="sr" role="status" aria-live="polite">{hlMsg ? (hlMsg.outgoing ? "You" : nameOf(fromOf.current.get(hlMsg.id) ?? "")) + ": " + preview(hlMsg, snap.feeds).slice(0, 200) : ""}</div>
    </section>
  );
}

const NO_MSGS: Message[] = [];
const NO_PICKS: { card: Message; labels: string[] }[] = [];
const noop = () => {};
const settled = () => "settled" as const;

