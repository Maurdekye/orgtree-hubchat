// The chat list rows (desktop sidebar and Android's first screen): a contact's row, its threads indented under it
// (Hubchat 1.6.0, docs/threads.md) and the draft row "New thread…" opens. What shows, in which order and with which
// counts is decided in lib/threads.ts (`chatList`, tools/threads-list.test.ts); these components draw it.
import { Fragment, useEffect, useLayoutEffect, useMemo, useRef, useState, useSyncExternalStore, type MouseEvent as ReactMouseEvent } from "react";
import { api, type Feed } from "../api";
import { feedMenuShape, feedRowView, withPendingFeed } from "../lib/feedList";
import { useFeedPicture } from "../lib/pictures";
import { toast } from "../lib/toast";
import { errText } from "../lib/native";
import { Icon, Logo } from "../lib/icons";
import { shortWhen } from "../lib/format";
import { displayName, isAgent, kindCategory, kindOf, msgTime, plainText, preview } from "../lib/peers";
import { getSnap, useFeedRow, useSnap, useTypingPeers } from "../lib/store";
import { blockEntry } from "./Block";
import { openMenu, type MenuEntry, type MenuItem } from "../lib/ctxmenu";
import { copyText } from "../lib/native";
import { mentionWireToken } from "../lib/mentions";
import { needsAnswerLabel, rowClick } from "../lib/asks";
import { markReadEntry } from "../lib/markread";
import { REFETCH_LABEL, refetchChat } from "../lib/refetch";
import { THREAD_NAME_MAX, contactOf, shownThread, threadOf } from "../lib/chatkey";
import { DRAFT_NOTE_SCROLLERS, chatList, draftKey, draftView, isFeedRow, isThreadRow, threadStatus, type ChatFilter, type DraftResult, type ListRow, type ThreadDraft } from "../lib/threads";
import { draftTell, foldThreads, newThreadEntry, submitThreadDraft, threadMenu, useDraftStarts, useFolded, useThreadDraft } from "../lib/threadui";
import { useLocalOrgtree } from "../lib/localOrgtree";
import { Addr, Confirm, FeedAvatar, KindGlyph, PeerAvatar, ThreadMark, Tick, pressKeys, usePlatform } from "./ui";

export type { ChatFilter };

/** The list's rows: each contact's row, then its thread rows (lib/threads.ts `chatList`). `open` is the chat on
 *  screen, by its key. A row is the core's chat summary with what the list adds, all of it optional. */
export function useFilteredChats(filter: ChatFilter, q: string, open: string | null) {
  const snap = useSnap();
  const folded = useFolded();
  const drafting = useThreadDraft()?.contact ?? null;
  const { chats, threads, byAddr } = snap;
  // K60: a feed confirmed in the create step and not posted to has a row while its window is open, the window's own
  // (useFeedRow); the list adds it only when its feeds don't hold that key. Android passes no open key.
  const pendingRow = useFeedRow(open?.startsWith("#") ? open : null);
  const feeds = useMemo(() => withPendingFeed(snap.feeds, pendingRow, open), [snap.feeds, pendingRow, open]);
  const list = useMemo(() => chatList({
    chats, threads, feeds, open, folded, draft: drafting, filter, q,
    name: (a) => displayName(byAddr.get(a), a),
    agent: (a) => isAgent(byAddr.get(a)),
    category: (a) => kindCategory(byAddr.get(a)),
  }), [chats, threads, feeds, byAddr, open, folded, drafting, filter, q]);
  return { rows: list.rows, counts: list.counts, total: chats.length + snap.feeds.length };
}

/** The "Copy mention" entry of every menu: copies exactly `mention`. */
export function copyMentionEntry(mention: string): MenuItem {
  return { label: "Copy mention", icon: "copy", run: () => void copyText(mention, "Mention copied") };
}

/** The contact block of every desktop menu on a contact: open its chat (what a left-click does), its Contact info, copy
 *  its mention (`@net:<address>`, the composer's own token). The chat list, the Directory, New chat and an address in a
 *  message all offer this one block (symmetry audit ux02 S4; "Copy address" became "Copy mention", USER 2026-11-10). */
export function contactEntries(peer: string, onOpen: (peer: string) => void, onInfo?: (peer: string) => void, open = "Open"): MenuEntry[] {
  return [
    { label: open, icon: "forum", run: () => onOpen(peer) },
    ...(onInfo ? [{ label: "Contact info", icon: "info" as const, run: () => onInfo(peer) }] : []),
    copyMentionEntry(mentionWireToken(peer)),
  ];
}

// ---------------------------------------------------------------- feeds (Mail hub feeds, design 5.1, 5.3, 5.5)

/** "Copy mention" on a feed: its full `@feed:<hub>/<slug>` (K18), never its display name. */
export const feedCopyMentionEntry = (feed: Feed): MenuItem => copyMentionEntry(feed.mention);

/** "Copy link" on a feed: `hubchat://feed?...` (`Feed.link`); Hubchat Web copies its own `#/feed/<hub_id>/<slug>`. */
export function feedCopyLinkEntry(feed: Feed, web: boolean): MenuItem {
  const link = web ? location.origin + location.pathname + "#/feed/" + feed.hub_id + "/" + feed.slug : feed.link;
  return { label: "Copy link", icon: "link", run: () => void copyText(link, "Link copied") };
}

// "Remove from list" asks first when you are subscribed, because it also unsubscribes (design 5.1); the one dialog,
// rendered once at the root (FeedRemoveConfirm), as Block's is
let removing: Feed | null = null;
const removeSubs = new Set<() => void>();
const removeEmit = () => removeSubs.forEach((f) => f());
const removeNow = (feed: Feed) => void api.feedRemoveFromList(feed.key).catch((e) => toast(errText(e)));

/** "Remove from list" on a feed: takes it out of your list on all your devices; a subscribed one asks first. */
export function feedRemoveEntry(feed: Feed): MenuItem {
  return { label: "Remove from list", icon: "close", run: () => { if (feed.state === "subscribed") { removing = feed; removeEmit(); } else removeNow(feed); } };
}

/** The one confirm dialog for removing a subscribed feed from the list, wherever it was asked. */
export function FeedRemoveConfirm() {
  const feed = useSyncExternalStore((f) => { removeSubs.add(f); return () => { removeSubs.delete(f); }; }, () => removing);
  if (!feed) return null;
  const close = () => { removing = null; removeEmit(); };
  const shown = feed.name || "#" + feed.slug;
  return (
    <Confirm title={"Remove " + shown + " from your list?"} okLabel="Remove" danger onCancel={close} onOk={() => { close(); removeNow(feed); }}>
      <p>You're subscribed to it. Removing it from your list also unsubscribes you, on all your devices.</p>
    </Confirm>
  );
}

/** A feed's menu (its row; the header without Open): Open, Copy mention, Remove from list. */
export function feedMenuEntries(feed: Feed, o: { open?: (key: string) => void } = {}): MenuEntry[] {
  // one rule (feedMenuShape): a feed not created yet has Open and Copy mention only (K60)
  return feedMenuShape(feed, !!o.open).map((k): MenuEntry => k === "open" ? { label: "Open", icon: "forum", run: () => o.open!(feed.key) }
    : k === "mention" ? feedCopyMentionEntry(feed) : k === "remove" ? feedRemoveEntry(feed) : "sep");
}

/** A feed row's avatar: the hexagon with the feed's picture or initials and its state badge. */
function FeedRowAvatar({ feed, size, badge = true }: { feed: Feed; size: number; badge?: boolean }) {
  const src = useFeedPicture(feed.key, feed.picture);
  return <FeedAvatar name={feed.name} slug={feed.slug} size={size} src={src} state={badge ? feed.state : null} quiet={feed.references_only === true} />;
}

/** Desktop right-click on a chat (user 2026-10-09 05:54Z): what the chat's
 *  header and Android's chat menu offer. `peer` is the CONTACT (a thread's row has its own menu, lib/threadui.ts). */
export function chatMenu(e: ReactMouseEvent, peer: string, onOpen: (peer: string) => void, onInfo?: (peer: string) => void, open = "Open", onCloseDm?: (peer: string) => void, unread?: number) {
  e.preventDefault();
  const snap = getSnap();
  const unreadCount = unread ?? (snap.chats.find((x) => x.peer === peer)?.unread ?? 0);
  const c = snap.byAddr.get(peer), hubs = snap.state?.hubs || [];
  openMenu(e.clientX, e.clientY, [
    ...contactEntries(peer, onOpen, onInfo, open),
    // "New thread…" (docs/threads.md): wherever a contact's menu is, off with the reason when no hub of it has threads
    newThreadEntry(peer, c, hubs),
    // a chat (not a Directory or New chat contact): Mark read (when unread), Re-fetch, then Close DM
    ...(onCloseDm ? [
      ...(unreadCount > 0 ? [markReadEntry(peer)] : []),
      { label: REFETCH_LABEL, icon: "history" as const, run: () => void refetchChat(peer) },
      { label: "Close DM", icon: "close" as const, run: () => onCloseDm(peer) },
    ] : []),
    "sep",
    // Block / Unblock (Mail hub 2.6.0), as the chat's header menu offers it
    blockEntry(peer, c, hubs),
  ]);
}

/** How long after a phone long-press a click on the row is the lift of that press, not a tap. */
const PRESS_CLICK_MS = 700;

/** What a chat's unread badge says to a screen reader and on hover; the rail's button says it too. */
type Coverage = ListRow["unread_coverage"];
const unreadLabel = (n: number, coverage?: Coverage) => n + " unread" +
  (coverage === "incomplete" ? " (some hub counts are unavailable)" :
   coverage === "provisional" ? " (estimated across hubs)" : "");
const unreadValue = (n: number, coverage?: Coverage) =>
  coverage === "incomplete" || coverage === "provisional" ? "\u2248" + n : n;

/** What a contact's fold arrow says: folding hides only the quiet threads (one with unread mail or a waiting
 *  question, and the one on screen, stay). */
const foldLabel = (f: { folded: boolean; hidden: number }) =>
  !f.folded ? "Hide quiet threads" : f.hidden ? "Show " + f.hidden + (f.hidden === 1 ? " more thread" : " more threads") : "Show threads";

/** The draft row under a contact (user 2026-12-03 19:59Z): a field for the new thread's name; Enter or the checkmark
 *  makes the thread, Escape or a click or tap anywhere else discards it. There is no × (user 2026-12-04 13:05Z:
 *  "remove the X to close the new thread draft, since clikcing off of pressing esc already closes it"). A name that
 *  is taken says nothing: Enter opens that thread, and the button shows an arrow in place of the checkmark (user
 *  2026-12-04 13:26Z). What it says, and when the button is on, is `draftView` (tools/threads-draft.test.ts); the
 *  field and its note are Onboarding's id field's (`.input.bad`, `.help.bad`). The note is no standing line: it is drawn only when there is something
 *  to say, OVER what lies below the row, so the list does not move (user 2026-12-04 12:47Z). */
function DraftRow({ draft, onOpen }: { draft: ThreadDraft; onOpen: (key: string) => void }) {
  const threads = useSnap().threads;
  const view = draftView(draft, threads);
  const field = useRef<HTMLInputElement>(null);
  const starts = useDraftStarts();
  // "New thread…" puts the cursor in the field, each time it is picked
  useEffect(() => {
    const el = field.current;
    if (!el) return;
    el.focus({ preventScroll: true });
    el.closest(".crow")?.scrollIntoView({ block: "nearest" });
  }, [starts]);
  const opened = (r: DraftResult) => { if (r.did === "open") onOpen(r.key); };
  const submit = () => void submitThreadDraft().then(opened);
  // a press on the row's own buttons leaves the cursor in the field (its blur would discard an empty draft)
  const keep = (e: ReactMouseEvent) => e.preventDefault();
  // The note is drawn below the row, over what lies there. Under the last contact of the list there is nothing
  // below but the list's edge, which would cut it off: there it is drawn above the row instead (review 2026-12-04,
  // @threads-neon HC-A2-2).
  const row = useRef<HTMLDivElement>(null);
  const [above, setAbove] = useState(false);
  useLayoutEffect(() => {
    // the box that scrolls the list: `.clist`/`.scroll` in the desktop and web windows, `.scr-body` on Android
    // (review 2026-12-04, @threads-neon HC-A2-5: without it the note was cut off under the last contact there)
    const el = row.current, list = el?.closest(DRAFT_NOTE_SCROLLERS);
    if (!el || !list || !view.note) return;
    setAbove(list.getBoundingClientRect().bottom - el.getBoundingClientRect().bottom < 76);
  }, [view.note, draft.contact]);
  return (
    // The ROW owns leaving and Escape, not the field alone: the cursor may be on the row's button (the keyboard),
    // and from there too Escape discards the draft and going elsewhere in the window does (review 2026-12-04,
    // @threads-neon HC-A2-1: with the handlers on the field only, a draft whose button had the cursor could not be
    // left). Within the row nothing happens; the whole window in the background keeps a draft with text.
    <div ref={row} className="crow thread draft" data-thread-draft={draft.contact}
      onBlur={(e) => {
        if (e.relatedTarget instanceof Node && e.currentTarget.contains(e.relatedTarget)) return;
        draftTell({ type: document.hasFocus() ? "outside" : "blur" });
      }}
      onKeyDown={(e) => {
        if (draftKey(e.key, e.nativeEvent.isComposing) !== "escape") return;
        e.preventDefault(); e.stopPropagation();
        draftTell({ type: "escape" });
      }}>
      <span className="crow-tmark"><Icon name="thread" /></span>
      <div className="crow-main">
        <div className="crow-l1">
          <label className={"input" + (view.bad ? " bad" : "")}>
            <input ref={field} value={draft.text} placeholder="Thread name" maxLength={THREAD_NAME_MAX} autoComplete="off" autoCapitalize="off" spellCheck={false} aria-label="Name of the new thread" readOnly={draft.busy}
              onChange={(e) => draftTell({ type: "input", text: e.target.value })}
              onKeyDown={(e) => {
                const k = draftKey(e.key, e.nativeEvent.isComposing);
                if (!k) return;
                // the key is the row's: not the layout's Escape, not the list's
                e.preventDefault(); e.stopPropagation();
                if (k === "submit") submit(); else draftTell({ type: "escape" });
              }} />
          </label>
          {view.exists
            ? <button type="button" className="icon-btn" disabled={!view.can} title="Open the thread (Enter)" aria-label="Open the thread" onMouseDown={keep} onClick={submit}><Icon name="arrow_forward" /></button>
            : <button type="button" className="icon-btn" disabled={!view.can} title="Create the thread (Enter)" aria-label="Create the thread" onMouseDown={keep} onClick={submit}><Icon name="check" /></button>}
        </div>
        <div className={"help" + (view.bad ? " bad" : "") + (above ? " above" : "")} role="status" hidden={!view.note}>{view.note}</div>
      </div>
    </div>
  );
}

export function ChatRows({ rows, selected, onOpen, onOpenFeed, onInfo, onCloseDm, onShowQuestion }: { rows: ListRow[]; selected: string | null; onOpen: (peer: string) => void; /** a feed row: show the feed (the layout's, B3) */ onOpenFeed?: (key: string) => void; onInfo?: (peer: string) => void; onCloseDm?: (peer: string) => void; /** open the chat, then scroll to the pending card and highlight it */ onShowQuestion?: (peer: string, id: string) => void }) {
  const snap = useSnap();
  const platform = usePlatform();
  const writing = useTypingPeers();
  const hubs = snap.state?.hubs || [];
  const draft = useThreadDraft();
  const localOrgs = useLocalOrgtree(platform === "desktop").orgs;
  // a phone's long-press (the WebView's contextmenu) may be followed by the click of the lift: it must not open the chat
  const pressedAt = useRef(0);
  return (
    <>
      {rows.map((c) => {
        // a feed's row (Mail hub feeds, design 5.1): among the contacts, its own words and menu; it never opens a chat
        if (c.feed) {
          const f = c.feed, v = feedRowView(f, (a) => displayName(snap.byAddr.get(a), a));
          const typed = c.peer !== selected ? snap.drafts[c.peer] : "";
          const hub = c.hubShown ? hubs.find((h) => h.url === f.hub)?.name ?? f.hub : null;
          const prev = typed ? <><span className="q" style={{ color: "var(--accent-text)" }}>Draft:</span> <span className="t" dir="auto">{typed}</span></>
            : v.muted ? <span className="t muted">{v.text}</span>
            : <>{v.sender ? <span className="you">{v.sender}:</span> : null}<span className="t" dir="auto">{plainText(v.text, snap.feeds)}</span></>;
          const open = () => { if (Date.now() - pressedAt.current <= PRESS_CLICK_MS) return; onOpenFeed?.(f.key); };
          return (
            <div key={c.peer} data-chat={c.peer} className={"crow feed" + (selected === c.peer ? " sel" : "") + (c.unread && !v.quiet ? " unread" : "") + (c.unread && v.quiet ? " quiet" : "")} onClick={open} role="button" tabIndex={0}
              onContextMenu={(e) => { e.preventDefault(); if (platform === "android") pressedAt.current = Date.now(); openMenu(e.clientX, e.clientY, feedMenuEntries(f, { open: onOpenFeed })); }}
              onKeyDown={pressKeys(() => onOpenFeed?.(f.key))}>
              <FeedRowAvatar feed={f} size={platform === "android" ? 52 : 44} />
              <div className="crow-main">
                <div className="crow-l1"><span className="crow-name" title={v.name}>{v.name}</span>{hub ? <span className="crow-hub">{hub}</span> : null}<span className="crow-time">{v.time ? shortWhen(Date.parse(v.time)) : ""}</span></div>
                <div className="crow-l2"><span className="crow-prev">{prev}</span>{c.unread ? <span className={"badge" + (v.quiet ? " quiet" : "")} title={unreadLabel(c.unread)} role="img" aria-label={unreadLabel(c.unread)}>{c.unread}</span> : null}</div>
              </div>
            </div>
          );
        }
        // a row is a contact's (its main conversation) or, indented under it, one of its threads: its key says which
        const contact = contactOf(c.peer), thread = threadOf(c.peer);
        const ct = snap.byAddr.get(contact);
        const m = c.last;
        const typed = c.peer !== selected ? snap.drafts[c.peer] : "";
        let prev;
        if (writing.has(c.peer)) prev = <span className="typing-prev">typing…</span>;
        else if (typed) prev = <><span className="q" style={{ color: "var(--accent-text)" }}>Draft:</span> <span className="t" dir="auto">{typed}</span></>;
        else if (!m) prev = <span className="t">No messages yet</span>;
        else if (m.outgoing) prev = <><Tick m={m} /><span className="you">You:</span>{m.kind === "question" ? <span className="q">Question ·</span> : null}<span className="t" dir="auto">{preview(m, snap.feeds)}</span></>;
        else prev = <>{m.kind === "question" ? <span className="q">Question ·</span> : null}{m.kind === "question" ? " " : null}<span className="t" dir="auto">{preview(m, snap.feeds)}</span></>;
        const cls = (selected === c.peer ? " sel" : "") + (c.unread ? " unread" : "") + (c.needs_answer ? " asks" : "");
        const click = () => { if (Date.now() - pressedAt.current <= PRESS_CLICK_MS) return; const go = rowClick(c, !!onShowQuestion); if (go.to === "question") onShowQuestion?.(c.peer, go.id); else onOpen(c.peer); };
        // each chat's own counts: a contact's row counts its main conversation, a thread's row the thread
        const line2 = <div className="crow-l2"><span className="crow-prev">{prev}</span>{c.needs_answer ? <span className="badge asks-badge" title={needsAnswerLabel(c.needs_answer)} role="img" aria-label={needsAnswerLabel(c.needs_answer)}>?</span> : null}{c.unread ? <span className="badge" title={unreadLabel(c.unread, c.unread_coverage)} role="img" aria-label={unreadLabel(c.unread, c.unread_coverage)}>{unreadValue(c.unread, c.unread_coverage)}</span> : null}</div>;
        const when = <span className="crow-time">{m ? shortWhen(msgTime(m)) : ""}</span>;
        if (thread !== null) {
          // Closed, or nothing (lib/threads.ts `threadStatus`: no Active or Inactive words, user 2026-12-04); the
          // presence dot stays on the contact
          const st = c.thread === undefined ? null : threadStatus(c.thread);
          return (
            <div key={c.peer} data-chat={c.peer} className={"crow thread" + cls + (c.closed ? " closed" : "")} onClick={click} role="button" tabIndex={0}
              onContextMenu={(e) => { if (platform === "android") pressedAt.current = Date.now(); threadMenu(e, c.peer, c.thread, c.unread, onOpen, localOrgs); }}
              onKeyDown={pressKeys(() => onOpen(c.peer))}>
              <span className={"crow-tmark" + (c.thread?.picture?.sha256 ? " has-pic" : "")}><ThreadMark t={c.thread} size="row" /></span>
              <div className="crow-main">
                <div className="crow-l1"><span className="crow-name" title={"Thread " + shownThread(thread)}>{shownThread(thread)}</span>{st ? <span className={"crow-tstat " + st.kind}>{st.text}</span> : null}{when}</div>
                {line2}
              </div>
            </div>
          );
        }
        const name = displayName(ct, contact);
        const fold = c.fold;
        return (
          <Fragment key={c.peer}>
            <div data-chat={c.peer} className={"crow" + cls} onClick={click} role="button" tabIndex={0}
              // a double click on a contact that has threads folds or unfolds them, as its chevron does (user
              // 2026-12-04 13:13Z: "add double-click the main hubchat entry to expand or collapse its threads")
              onDoubleClick={fold ? () => foldThreads(contact, !fold.folded) : undefined}
              onContextMenu={(e) => { if (platform === "android") pressedAt.current = Date.now(); chatMenu(e, c.peer, onOpen, onInfo, "Open", onCloseDm, c.unread); }}
              onKeyDown={pressKeys(() => onOpen(c.peer))}>
              <PeerAvatar address={contact} c={ct} hubs={hubs} size={platform === "android" ? 52 : 44} dm />
              <div className="crow-main">
                <div className="crow-l1"><span className="crow-name" title={name}>{name}</span><KindGlyph kind={kindOf(ct)} />{ct?.blocked ? <span className="crow-blocked">Blocked</span> : null}
                  {fold ? (
                    <button type="button" className={"crow-fold" + (fold.folded ? " folded" : "")} aria-expanded={!fold.folded} title={foldLabel(fold)} aria-label={foldLabel(fold)}
                      // (a double click on the arrow is two clicks of the arrow, not also the row's double click)
                      onDoubleClick={(e) => e.stopPropagation()}
                      onClick={(e) => { e.stopPropagation(); foldThreads(contact, !fold.folded); }}>
                      <Icon name={fold.folded ? "chevron_right" : "expand_more"} />{fold.folded && fold.hidden ? <span className="n">{fold.hidden}</span> : null}
                    </button>
                  ) : null}{when}</div>
                {line2}
              </div>
            </div>
            {draft && draft.contact === c.peer ? <DraftRow draft={draft} onOpen={onOpen} /> : null}
          </Fragment>
        );
      })}
    </>
  );
}

/** The collapsed chat list (desktop, user 2026-10-09 08:39Z): one avatar per
 *  contact with its presence dot and unread badge; the name shows on hover. The badge counts the contact's main
 *  conversation and all its threads, every message once; the avatar is selected while any of its chats is open, and
 *  a click opens its main conversation (docs/threads.md). */
export function RailRows({ rows, selected, onOpen, onOpenFeed, onInfo, onCloseDm }: { rows: ListRow[]; selected: string | null; onOpen: (peer: string) => void; onOpenFeed?: (key: string) => void; onInfo?: (peer: string) => void; onCloseDm?: (peer: string) => void }) {
  const snap = useSnap();
  const hubs = snap.state?.hubs || [];
  const on = selected ? contactOf(selected) : null;
  return (
    <>
      {rows.filter((c) => isFeedRow(c) || !isThreadRow(c)).map((c) => {
        if (c.feed) {
          const f = c.feed, name = f.name || "#" + f.slug;
          return (
            <button key={c.peer} className={"rrow" + (selected === c.peer ? " sel" : "") + (c.unread ? " unread" : "")} onClick={() => onOpenFeed?.(f.key)}
              title={name} aria-label={name + (c.unread ? ", " + unreadLabel(c.unread) : "")}
              onContextMenu={(e) => { e.preventDefault(); openMenu(e.clientX, e.clientY, feedMenuEntries(f, { open: onOpenFeed })); }}>
              <FeedRowAvatar feed={f} size={40} />
              {c.unread ? <span className="badge">{c.unread}</span> : null}
            </button>
          );
        }
        const ct = snap.byAddr.get(c.peer);
        const name = displayName(ct, c.peer);
        const all = c.all ?? c;
        return (
          <button key={c.peer} className={"rrow" + (on === c.peer ? " sel" : "") + (all.unread ? " unread" : "") + (all.needs_answer ? " asks" : "")} onClick={() => onOpen(c.peer)}
            title={name} aria-label={name + (all.unread ? ", " + unreadLabel(all.unread, all.unread_coverage) : "") + (all.needs_answer ? ", " + needsAnswerLabel(all.needs_answer) : "")}
            onContextMenu={(e) => chatMenu(e, c.peer, onOpen, onInfo, "Open", onCloseDm, c.unread)}>
            <PeerAvatar address={c.peer} c={ct} hubs={hubs} size={40} />
            {all.unread ? <span className="badge" title={unreadLabel(all.unread, all.unread_coverage)}>{unreadValue(all.unread, all.unread_coverage)}</span> : null}
          </button>
        );
      })}
    </>
  );
}

export function EmptyChats({ onNew }: { onNew: () => void }) {
  const snap = useSnap();
  const platform = usePlatform();
  const me = snap.state?.me;
  if (platform === "android") {
    return (
      <div className="empty"><Logo size={72} /><b>No chats yet</b>Start one with an address: an Orgtree org, an agent session (such as Claude Code or Codex) or a person.
        {me ? <div className="addr">Your address<br /><span className="code-pill"><Addr a={me.address} net /></span></div> : null}
      </div>
    );
  }
  return (
    <div className="list-empty"><Icon name="forum" /><b>No chats yet</b>Start one with an address: an Orgtree org, an agent session (such as Claude Code or Codex) or a person.
      <div style={{ marginTop: 14 }}><button className="btn primary" onClick={onNew}><Icon name="new_chat" />New chat</button></div>
    </div>
  );
}
