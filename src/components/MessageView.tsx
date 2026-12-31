// One message: question tag, reply quotes, file cards, markdown body with the
// time and ticks, a question card's options, the failed line, and
// (desktop) the hover actions.
import { answerOptionsShown } from "../lib/lockdown";
import { memo, useCallback, useEffect, useMemo, useRef, useState, type KeyboardEvent, type MouseEvent, type PointerEvent } from "react";
import { api, isWeb, type Attachment, type HubStatus, type Message } from "../api";
import { Icon, iconHTML } from "../lib/icons";
import { bytes, fullWhen, isLong, ms, num, time } from "../lib/format";
import { esc, md } from "../lib/md";
import { copyText, errText, openFile, openLink } from "../lib/native";
import { attCancel, attCanRemove, attDownload, attOpen, attRemove, attRetrySend } from "../lib/attops";
import { attView, displayName, kindBase, kindInfo, msgTime, preview, tickInfo, type Kind } from "../lib/peers";
import { contactEntries, copyMentionEntry } from "./ChatList";
import { foldAt, replyIds } from "../lib/replies";
import { cardOf, type AnswerNote, type CardState } from "../lib/questions";
import { previewable } from "../lib/images";
import { isInvite } from "../lib/inviteCard";
import { isOrgtreeInvite } from "../lib/orgtreeInviteCard";
import { playable } from "../lib/media";
import { menuIsOpen, openMenu, selectionIn, type MenuEntry, type MenuReactions } from "../lib/ctxmenu";
import { QUICK_EMOJIS, aggregateReactions, canReactOn, reactionTooltip, type ReactGateResult } from "../lib/reactions";
import type { AnchorRect } from "../lib/emojiPicker";
import { ReactionPicker, ReactionSheet } from "./ReactionPicker";
import { mentionReach, mentionWireToken } from "../lib/mentions";
import { useLocalOrgtree } from "../lib/localOrgtree";
import { chipMention, chipOpen, chipOpenLabel, chipThread, orefContext, orgMenuEntry } from "../lib/orgtreeRefs";
import { attachmentMenu } from "../lib/attachmentActions";
import { discardLocal, isLocalId, retryLocal, useContact, useFeeds, useHubs, useSnap, useTransfer } from "../lib/store";
import { UNSEND_LABEL } from "../lib/cancelsend";
import { canForward, forwardHead, forwardLabel } from "../lib/forward";
import { toast } from "../lib/toast";
import { languageInEnglish, toggleOriginal, translatedText, untranslatedReason, useShowingOriginal } from "../lib/translation";
import { AttImage } from "./AttImage";
import { AttMedia } from "./AttMedia";
import { InviteCard } from "./InviteCard";
import { OrgtreeInviteCard } from "./OrgtreeInviteCard";
import { VoiceState } from "./VoiceState";
import { useMentionMarks, useThreadRefMarks } from "./MentionMark";
import { feedChipMenu, openFeedChip, useFeedMentionMarks } from "./FeedMention";
import { PeerAvatar, pressKeys, useIsWindowsDesktop, usePlatform } from "./ui";
import { chatKey, contactOf, isLeftover, threadOf } from "../lib/chatkey";

function metaHTML(m: Message): string {
  // the clock; its hover and spoken label carry the full date and time (a message with no time keeps a plain clock)
  const at = msgTime(m), full = esc(fullWhen(at));
  const clock = at ? '<time class="mt" datetime="' + new Date(at).toISOString() + '" title="' + full + '" aria-label="' + full + '">' + time(at) + "</time>" : '<span class="mt">' + time(at) + "</span>";
  let h = '<span class="meta">' + clock;
  if (m.outgoing) { const t = tickInfo(m); h += '<span class="tick ' + t.cls + '" title="' + esc(t.label) + '" role="img" aria-label="' + esc(t.label) + '">' + iconHTML(t.ic) + "</span>"; }
  return h + "</span>";
}

/** An attachment: an image shows as itself (falling back to its card), a
 *  video or audio file with its player above its card (lib/media.ts), a voice
 *  note with its player alone, a mail
 *  hub invite as the hub's card, anything else as a file card. */
export function AttCard({ a, m }: { a: Attachment; m: Message }) {
  const file = (note?: string) => <FileCard a={a} m={m} note={note} />;
  if (isInvite(a)) return <InviteCard a={a} m={m} fallback={file} />;
  if (isOrgtreeInvite(a)) return <OrgtreeInviteCard a={a} m={m} fallback={file} />;
  const card = <FileCard a={a} m={m} />;
  return playable(a) ? <AttMedia a={a} m={m} fallback={card} state={<VoiceState a={a} m={m} />} /> : previewable(a) ? <AttImage a={a} m={m} fallback={card} /> : card;
}

function FileCard({ a, m, note }: { a: Attachment; m: Message; note?: string }) {
  const platform = usePlatform();
  const prog = useTransfer(a.local_id);
  const v = attView(a, m, prog && (a.state === "uploading" || a.state === "downloading") ? prog : undefined);
  const remove = m.outgoing && m.state === "failed" && !a.download && !isLocalId(m.id) && attCanRemove(m);
  const download = () => attDownload(m, a).catch((e) => toast("Download failed: " + errText(e)));
  const click = () => {
    if (v.download || v.retry === "download") void download();
    else if (v.retry === "send") attRetrySend(m).catch((e) => toast(errText(e)));
    else if (v.open && a.local_path) attOpen(m, a, false).catch((e) => toast(errText(e)));
    else if (m.outgoing && a.source && v.st === "local" && !a.source.startsWith("content://")) openFile(a.source).catch(() => {});
  };
  const sub = v.sub + (v.retry ? " · Retry" : "");
  return (
    <div className={"att-file " + v.st} data-att={a.local_id} onClick={click} title={a.name} role="button" tabIndex={0} onKeyDown={pressKeys(click)}>
      <span className="att-ic"><Icon name={v.ic} /></span>
      <span className="att-t">
        <span className="att-n">{a.name}</span>
        <span className="att-s" title={sub}>{sub}</span>
        {note ? <span className="att-s">{note}</span> : null}
        {remove ? <button className="link" onClick={(e) => { e.stopPropagation(); attRemove(m, a).catch(err=>toast(errText(err))); }}>Remove file</button> : null}
        {v.bar != null ? <span className="att-bar"><i style={{ width: v.bar + "%" }} /></span> : null}
        {v.open && a.local_path && platform === "desktop" && !isWeb ? <button className="link" style={{ fontSize: 12, alignSelf: "flex-start", marginTop: 2 }} onClick={(e) => { e.stopPropagation(); attOpen(m, a, true).catch((err) => toast(errText(err))); }}>Show in folder</button> : null}
      </span>
      {v.download ? <span className="att-dl"><Icon name="download" /></span> : null}
      {v.cancel ? <button className="att-x" title={m.outgoing && !a.download ? "Cancel upload" : "Cancel download"} onClick={(e) => { e.stopPropagation(); attCancel(m, a).catch(e => toast(errText(e))); }}><Icon name="close" /></button> : null}
    </div>
  );
}

/** A forwarded message's first line: the forward mark and, when this device's address book holds them, who wrote the
 *  original (docs/question-cards.md). The name is the usual address link: the bubble's own click and menu handling
 *  open the chat or offer the contact's entries. It reads the store itself, so only forwarded bubbles follow it. */
function ForwardHeader({ m }: { m: Message }) {
  const snap = useSnap();
  const h = forwardHead(m, snap.state?.me?.address);
  if (!h) return null;
  const at = ms(m.forward?.at ?? null);
  const name = (a: string) => displayName(snap.byAddr.get(a), a);
  return (
    <div className="fwd-head" data-forward={h.who} title={at ? "Written " + fullWhen(at) + ", as its sender states" : undefined}>
      <Icon name="forward" />
      {h.who === "contact"
        ? <span>Forwarded from <a className="addr" data-slug={h.address} role="link" tabIndex={0} title={"@net:" + h.address}>{name(h.address)}</a></span>
        : <span>{forwardLabel(h, name)}</span>}
    </div>
  );
}

export interface MsgHandlers {
  onReply: (m: Message) => void;
  /** Toggle an emoji reaction on `m` (absent in read-only previews). */
  onReact?: (m: Message, emoji: string) => void;
  /** Open the searchable full emoji picker for `m` anchored at `rect`. */
  onMoreReact?: (m: Message, rect: AnchorRect) => void;
  /** Forward the message to other chats (absent where nothing can be forwarded, as in a Message info preview). */
  onForward?: (m: Message) => void;
  /** Add the message to the selection, or take it out. */
  onSelect?: (m: Message) => void;
  /** Pick (or unpick) an option of a question card. */
  onPick?: (m: Message, label: string) => void;
  /** the sender is in lockdown and doesn't list us (Mail hub 2.6.0): an open question shows no answer buttons */
  closed?: boolean;
  /** Message info (absent for a feed's post, which has none). */
  onInfo?: (m: Message) => void;
  onDelete: (m: Message) => void;
  /** Unsend an unread outgoing message (absent in read-only previews). */
  onCancel?: (m: Message) => void;
  onJump: (id: string) => void;
  onOpenAddr: (address: string) => void;
  /** A feed mention chip was clicked and its feed opened (inspected): show it (the layout's, B3). */
  onOpenFeed?: (key: string) => void;
  /** Open that address's Contact info (desktop panel or Android screen). */
  onContactInfo?: (address: string) => void;
}

interface Props extends MsgHandlers {
  m: Message;
  first: boolean;
  peerName: string;
  peerKind: Kind;
  quoted: Message | null | undefined;
  /** A multi-reply: one quote per message it answers (null: not on this device). */
  quotes?: (Message | null | undefined)[];
  /** A question card: where it stands. */
  card?: CardState;
  /** A question card: the options picked for the next message. */
  picks?: string[];
  /** A reply to question cards: what it did to each. */
  notes?: AnswerNote[];
  hover: boolean;
  selected?: boolean;
  /** Desktop: the keyboard's highlight (Shift+Tab walks it, R replies). */
  highlighted?: boolean;
  /** False in a Message info preview, where nothing can be opened: a mention's menu is only Copy mention. */
  mentionOpen?: boolean;
  /** Whether "Unsend" is offered for this message (`canCancelMessage(m, hubs)`). */
  canCancel?: boolean;
  /** For `@thread:` chips (lib/orgtreeRefs.ts `ownThread`): the reader's address, and whether this device has a
   *  thread of that name with this chat's contact. The SAME object until either changes: the rows are memoized.
   *  Absent (a preview): no reference is the reader's own. */
  ownThreads?: { me: string; has: (thread: string) => boolean };
  /** Reaction gating context for this chat (absent in MessageInfo preview). */
  reactCtx?: { hubs: readonly HubStatus[]; pinnedHub?: string | null; blocked: boolean; lockedClosed: boolean; leftover: boolean; threadGone: boolean; me: string | null };
  /** A feed's post (Feeds B3, FeedView.tsx): one board with many senders. Absent in a chat, and then nothing here changes. */
  feed?: FeedBubble;
}

/** What a feed's post adds to a chat's bubble (design 5.3). The SAME object until any of it changes: rows are memoized. */
export interface FeedBubble {
  /** Who wrote it: the sender's line (small avatar and name) above the first post of their run, not on your own. */
  from: string;
  /** A quoted post's sender, by the quote's message (a feed's quotes name their own sender, not the chat's contact). */
  quoteFrom: (q: Message) => string | null;
  /** Its author removed it: a "removed" line in its place. */
  removed: boolean;
  /** "Message privately": open your chat with the sender (another's post). */
  onPrivate?: (address: string) => void;
  /** "Remove for everyone" (your own post on the hub). */
  onRemove?: (m: Message) => void;
  /** A long post (P1): its size in bytes, and the whole text, fetched on demand. */
  more?: { bytes: number; load: () => Promise<string> };
}

/** A feed post's "removed" line, for your own post and anyone else's (design 5.3; wording: lead, clarification K24). */
export const REMOVED_POST = "Post removed";
/** Taking your own post back, for everyone: once it is on the hub (one not there yet is discarded instead). */
export const REMOVE_POST = "Remove for everyone";
export const canRemovePost = (m: Message): boolean => m.outgoing && !isLocalId(m.id) && !["failed", "queued", "sending"].includes(m.state);
/** A feed quote whose post can't be shown (removed, filtered or not loaded: contract A2). */
export const QUOTE_UNAVAILABLE = "Original post is not available";

/** The sender's line over a run of a feed's posts: their avatar at 24 px and their name, as their contact row draws them;
 *  a click or a right-click offers what a contact offers, "Message privately" first. Reads only its contact and the hubs from
 *  the store, so a keystroke (a new snapshot for the drafts) doesn't render it again. */
function SenderLine({ address, onPrivate, onContactInfo }: { address: string; onPrivate?: (a: string) => void; onContactInfo?: (a: string) => void }) {
  const c = useContact(address);
  const hubs = useHubs();
  const name = displayName(c, address);
  const menu = (e: MouseEvent<HTMLElement>) => {
    e.preventDefault(); e.stopPropagation();
    if (!onPrivate) return;
    openMenu(e.clientX, e.clientY, contactEntries(address, onPrivate, onContactInfo, "Message privately"));
  };
  return (
    <div className="msg-by" onClick={menu} onContextMenu={menu} role="button" tabIndex={0} title={name}
      onKeyDown={pressKeys(() => { if (onPrivate) onPrivate(address); })}>
      <PeerAvatar address={address} c={c} hubs={hubs} size={24} withPres={false} />
      <b className="ell">{name}</b>
    </div>
  );
}

/** Pill bar rendered beneath `.row` only when a message has >= 1 active or queued reaction.
 *  Reads `useSnap()` only when mounted so messages without reactions keep zero store subscriptions. */
function ReactionBar({ m, gate, onReact }: { m: Message; gate: ReactGateResult; onReact?: (m: Message, emoji: string) => void }) {
  const snap = useSnap();
  const platform = usePlatform();
  const me = snap.state?.me?.address;
  const pills = useMemo(() => aggregateReactions(m.reactions, me), [m.reactions, me]);
  const pending = m.pending_reactions ?? [];
  const pendingByEmoji = useMemo(() => new Map(pending.map((r) => [r.emoji, r])), [pending]);
  const extraPending = useMemo(
    () => pending.filter((r) => !pills.some((p) => p.emoji === r.emoji)),
    [pending, pills],
  );
  const [sheetOpen, setSheetOpen] = useState(false);
  const lpTimer = useRef<ReturnType<typeof setTimeout> | null>(null);
  const lpFired = useRef(false);

  if (!pills.length && !extraPending.length) return null;
  const interactive = !!onReact && gate.ok;

  const clearLp = () => {
    if (lpTimer.current) {
      clearTimeout(lpTimer.current);
      lpTimer.current = null;
    }
  };
  const onPillDown = (e: PointerEvent<HTMLButtonElement>) => {
    if (platform !== "android" && e.pointerType !== "touch") return;
    lpFired.current = false;
    clearLp();
    lpTimer.current = setTimeout(() => {
      lpTimer.current = null;
      lpFired.current = true;
      setSheetOpen(true);
    }, 450);
  };

  return (
    <>
      <div className="reacts" role="group" aria-label="Reactions">
        {pills.map((p) => {
          const pend = pendingByEmoji.get(p.emoji);
          const baseTip = gate.needsHubUpdate
            ? reactionTooltip(p, snap.byAddr, me, false) + " · " + gate.reason
            : reactionTooltip(p, snap.byAddr, me, interactive);
          const waitTip = pend
            ? pend.not_on_pinned_hub
              ? " · Waiting: this message isn't on the priority hub"
              : " · Waiting to send"
            : "";
          return (
            <button
              key={p.emoji}
              type="button"
              className={"react-badge" + (p.mine ? " mine" : "") + (pend ? " pending" + (pend.op === "remove" ? " removing" : "") : "")}
              data-pending={pend?.op}
              aria-pressed={p.mine}
              aria-label={p.emoji + (p.count >= 2 ? " " + p.count : "") + (p.mine ? ", you reacted" : "") + (pend ? ", waiting to send" : "")}
              title={baseTip + waitTip}
              disabled={!interactive}
              onPointerDown={onPillDown}
              onPointerUp={clearLp}
              onPointerCancel={clearLp}
              onPointerMove={clearLp}
              onClick={(e) => {
                e.stopPropagation();
                if (lpFired.current) { lpFired.current = false; return; }
                if (interactive) onReact!(m, p.emoji);
              }}
            >
              <span className="react-em">{p.emoji}</span>
              {p.count >= 2 ? <span className="react-n">{p.count}</span> : null}
              {pend ? <span className="react-pend" aria-hidden="true"><Icon name="schedule" /></span> : null}
            </button>
          );
        })}
        {extraPending.map((pend) => {
          const waitTip = pend.not_on_pinned_hub
            ? "Waiting: this message isn't on the priority hub"
            : "Waiting to send";
          const label = pend.op === "remove"
            ? "Removing your reaction · " + waitTip
            : "Your reaction · " + waitTip;
          return (
            <button
              key={"pend-" + pend.emoji}
              type="button"
              className={"react-badge mine pending" + (pend.op === "remove" ? " removing" : "")}
              data-pending={pend.op}
              aria-pressed={pend.op === "add"}
              aria-label={pend.emoji + ", " + label}
              title={label}
              disabled={!interactive}
              onClick={(e) => {
                e.stopPropagation();
                if (interactive) onReact!(m, pend.emoji);
              }}
            >
              <span className="react-em">{pend.emoji}</span>
              <span className="react-pend" aria-hidden="true"><Icon name="schedule" /></span>
            </button>
          );
        })}
      </div>
      {sheetOpen && m.reactions?.length ? (
        <ReactionSheet reactions={m.reactions} byAddr={snap.byAddr} me={me} onClose={() => setSheetOpen(false)} />
      ) : null}
    </>
  );
}

/** How long after a mobile link/file long-press a click on the bubble is the lift of that press, not a tap. */
const PRESS_CLICK_MS = 700;
/** How long after the finger went down a contextmenu is that press's own. */
const PRESS_AIM_MS = 2000;

const targetElement = (target: EventTarget | null): Element | null => {
  if (!target || typeof target !== "object") return null;
  if ("closest" in target && typeof (target as Element).closest === "function") return target as Element;
  if ("parentElement" in target) return (target as Node).parentElement ?? null;
  return null;
};

/** The voice note whose player this is on: it has no card, so its menu opens on all of it but its line's buttons. */
const voiceAt = (t: Element | null): HTMLElement | null =>
  t?.closest(".voice-state button") ? null : t?.closest<HTMLElement>(".voice-note[data-att]") ?? null;

/** A quote's line: the message as plain text, its feed mentions as names. Only a quote reads the store's feeds, so a
 *  bubble without one keeps no store subscription. */
function QuoteText({ m }: { m: Message }) {
  // the feeds alone, never the whole snapshot: a quote must not render again on every keystroke (long-chat)
  return <>{preview(m, useFeeds()).slice(0, 140)}</>;
}

export const MessageView = memo(function MessageView({ m, first, peerName, peerKind, quoted, quotes, card, picks, notes, hover, selected, highlighted, mentionOpen = true, canCancel = false, ownThreads, reactCtx, onReply, onReact, onMoreReact, onForward, onSelect, onPick, onInfo, onDelete, onCancel, onJump, onOpenAddr, onOpenFeed, onContactInfo, closed = false, feed }: Props) {
  const platform = usePlatform();
  const [open, setOpen] = useState(false);
  const [allQuotes, setAllQuotes] = useState(false);
  const [pickerAnchor, setPickerAnchor] = useState<HTMLElement | null>(null);
  const reactBtnRef = useRef<HTMLButtonElement>(null);
  const touchLp = useRef<{ t: ReturnType<typeof setTimeout>; x: number; y: number; pointerId: number } | null>(null);
  const lpHeld = useRef(false);
  const suppressClickUntil = useRef(0);
  const touchOpenedAt = useRef(0);
  const pressedOn = useRef<{ el: Element | null; at: number } | null>(null);
  // its translation for us (Mail hub 2.4.0): shown in place of the text, the original a click away
  const original = useShowingOriginal(m.id);
  const translated = translatedText(m);
  // a feed's long post (P1): its whole text once fetched ("Show more" asks for it)
  const [whole, setWhole] = useState<string | null>(null);
  const text = whole ?? (translated !== null && !original ? translated : m.body);
  const long = !!text && isLong(text);
  const bubble = useRef<HTMLDivElement>(null);
  const marks = useMentionMarks(bubble);
  // feed mention chips (FeedMention.tsx)
  const feedMarks = useFeedMentionMarks(bubble, m);
  // Orgtree mention chips (lib/orgtreeRefs.ts): this message's org, and whether
  // this PC's Orgtree can open what they name (user 2026-11-08)
  const desktop = platform === "desktop";
  const isWin = useIsWindowsDesktop();
  const localOrgtree = useLocalOrgtree(desktop);
  // (the message's org is its CONTACT, also in one of its threads, where `m.peer` is the chat's key; `ownThreads`
  // makes a `@thread:` reference to the reader's own thread with that org Hubchat's to open, on every platform)
  const oref = useMemo(() => orefContext({ peer: contactOf(m.peer), peerKind, peerName, outgoing: m.outgoing, desktop,
    links: localOrgtree.links, orgs: localOrgtree.orgs, windows: isWin, me: ownThreads?.me, threads: ownThreads?.has }), [m.peer, peerKind, peerName, m.outgoing, desktop, localOrgtree, isWin, ownThreads]);
  const threadMarks = useThreadRefMarks(bubble, oref);
  // a chip opens its target in Orgtree, navigation only; elsewhere a tap says where it opens. The reader's own
  // thread opens here, as its chat; one this device does not have opens nothing (never the main conversation)
  const openChip = (chip: HTMLElement) => {
    const own = chipThread(chip.dataset.oref || "", oref);
    if (own) {
      if (own.known) onOpenAddr(chatKey(own.contact, own.thread));
      else if (platform === "android") toast(chip.title);
      return;
    }
    const go = chipOpen(chip.dataset.oref, oref);
    if (go) void api.openOrgtreeLink(go.org, go.token).catch((e) => toast(errText(e)));
    else if (platform === "android") toast(chip.title);
  };

  // a mention opens its chat; one that none of my hubs lists opens nothing
  // (user 2026-10-29): its tooltip says why, and on Android a tap says it
  const openMention = (slug: string) => {
    const r = mentionReach(slug);
    if (r.state !== "off") onOpenAddr(slug);
    else if (platform === "android") toast(r.title);
  };

  const delegate = (e: MouseEvent<HTMLDivElement>) => {
    const t = e.target as HTMLElement;
    const copy = t.closest("[data-act=copy-code]");
    if (copy) { const pre = copy.closest(".code")?.querySelector("pre"); if (pre) void copyText(pre.innerText, "Code copied"); e.stopPropagation(); return; }
    const link = t.closest("a.md-a") as HTMLElement | null;
    if (link) { e.preventDefault(); void openLink(link.dataset.href || ""); return; }
    const fchip = t.closest("a.fref") as HTMLElement | null;
    if (fchip) { e.preventDefault(); openFeedChip(fchip, onOpenFeed, platform === "android", toast); return; }
    const chip = t.closest("a.oref") as HTMLElement | null;
    if (chip) { e.preventDefault(); openChip(chip); return; }
    const addr = t.closest("a.addr") as HTMLElement | null;
    if (addr) { e.preventDefault(); openMention(addr.dataset.slug || ""); return; }
    // desktop: Ctrl+click adds the message to the selection (multi-reply)
    if ((e.ctrlKey || e.metaKey) && platform === "desktop" && !t.closest("button, [data-att], .quote") && onSelect) { e.preventDefault(); onSelect(m); }
  };

  // a link or address (no href: it is opened by us) by keyboard
  const keyOpen = (e: KeyboardEvent<HTMLDivElement>) => {
    if (e.key !== "Enter" && e.key !== " ") return;
    const t = e.target as HTMLElement;
    if (t.matches("a.md-a")) { e.preventDefault(); void openLink(t.dataset.href || ""); }
    else if (t.matches("a.fref")) { e.preventDefault(); openFeedChip(t, onOpenFeed, platform === "android", toast); }
    else if (t.matches("a.oref")) { e.preventDefault(); openChip(t); }
    else if (t.matches("a.addr")) { e.preventDefault(); openMention(t.dataset.slug || ""); }
  };

  // what this reply did to a question card it answers
  const noteEl = (id: string) => {
    const n = notes?.find((x) => x.id === id);
    const t = !n ? "" : !n.counted ? "Not counted: answered earlier" : n.picked ? "Answer: " + n.picked.join(", ") : n.skipped ? "Skipped" : "";
    return t ? <span className={"q-ans" + (n?.counted ? "" : " stale")}>{t}</span> : null;
  };
  const quoteEl = (q: Message | null | undefined, id: string) => {
    if (q === null) return <div className="quote missing" key={id}>{feed ? QUOTE_UNAVAILABLE : "Original message is not on this device"}{noteEl(id)}</div>;
    if (!q) return null;
    const kc = q.outgoing ? "k-me" : feed ? "" : kindBase(peerKind) === "person" ? "" : kindInfo(peerKind).cls;
    return (
      <div className={"quote " + kc} key={id} onClick={(e) => { e.stopPropagation(); onJump(q.id); }} title="Show the original message" role="button" tabIndex={0} onKeyDown={pressKeys(() => onJump(q.id))}>
        <span className="q-who">{q.outgoing ? "You" : feed ? feed.quoteFrom(q) ?? "" : peerName}</span>
        <span className="q-txt" dir="auto"><QuoteText m={q} /></span>
        {noteEl(id)}
      </div>
    );
  };
  let quote = null;
  const ids = replyIds(m);
  if (ids.length > 1 && quotes) {
    // several: stacked, a long list folded (up to three show whole)
    const n = foldAt(quotes.length), folded = !allQuotes && n < quotes.length;
    quote = (
      <div className="quotes">
        {(folded ? quotes.slice(0, n) : quotes).map((q, i) => quoteEl(q, ids[i]))}
        {folded ? <button className="quote-more" onClick={(e) => { e.stopPropagation(); setAllQuotes(true); }}>and {quotes.length - n} more</button> : null}
      </div>
    );
  } else if (m.reply_to) quote = quoteEl(quoted, m.reply_to);

  // a question card: its header says how to answer, or how it was answered
  // (the hint starts a reply, user 2026-10-11 13:24Z); its options wait in
  // the composer until the next message goes (13:03Z)
  const qc = cardOf(m);
  const settled = card && card.st !== "open" ? card : null;
  const canPick = !!qc && !settled && !m.outgoing && !!onPick;
  let qhead = null, qopts = null, qfoot = null;
  if (qc) {
    qhead = (
      <div className="qhead">
        <div className="kchip kc-q">Question</div>
        {canPick ? <button className="q-hint" onClick={(e) => { e.stopPropagation(); onReply(m); }}>{qc.options.length ? "Reply to answer something else" : "Reply to answer"}</button>
          : settled ? <button className={"q-state " + settled.st} onClick={(e) => { e.stopPropagation(); onJump(settled.by.id); }} title="Show the answer">{settled.st === "skipped" ? "Skipped" : "Answered"} · {time(msgTime(settled.by))}</button>
          : m.outgoing ? <span className="q-state">Waiting for answer</span> : null}
      </div>
    );
    if (qc.options.length && (m.outgoing || answerOptionsShown({ settled: !!settled, closed }))) {
      const chosen = settled?.st === "answered" ? settled.picked ?? [] : canPick ? picks ?? [] : [];
      qopts = (
        <div className={"q-opts" + (qc.multiple ? " multi" : "")} role={qc.multiple ? "group" : "radiogroup"} aria-label={qc.multiple ? "Pick one or more" : "Pick one"}>
          {qc.options.map((o) => {
            const on = chosen.includes(o);
            return (
              <button key={o} className={"q-opt" + (on ? " on" : "")} role={qc.multiple ? "checkbox" : "radio"} aria-checked={on} disabled={!canPick} onClick={(e) => { e.stopPropagation(); onPick?.(m, o); }}>
                <span className="q-mark">{on ? <Icon name="check" /> : null}</span><span className="q-l" dir="auto">{o}</span>
              </button>
            );
          })}
        </div>
      );
      if (canPick) qfoot = <div className="q-note">{picks?.length ? "Send your picked answer" : qc.multiple ? "Pick one or more" : "Pick one"}</div>;
      else if (settled?.st === "answered" && !settled.picked) qfoot = <div className="q-note">Answered in a reply</div>;
    }
  }
  const metaLast = !!qopts;
  const meta = metaHTML(m);
  let body = null;
  if (text && long) {
    body = (
      <>
        <div className={"mbody" + (open ? "" : " clamp")} dir="auto" dangerouslySetInnerHTML={{ __html: md(text, oref) }} />
        {feed?.more && whole === null ? <button className="more" onClick={(e) => { e.stopPropagation(); void feed.more!.load().then((t) => { setWhole(t); setOpen(true); }, (er) => toast(errText(er))); }}>{"Show more · " + bytes(feed.more.bytes)}</button>
          : <button className="more" onClick={(e) => { e.stopPropagation(); setOpen(!open); }}>{open ? "Show less" : "Show more · " + num(text.length) + " characters"}</button>}
        {metaLast ? null : <div className="meta-line" dangerouslySetInnerHTML={{ __html: meta }} />}
      </>
    );
  } else if (text && metaLast) {
    body = <div className="mtext" dir="auto" dangerouslySetInnerHTML={{ __html: md(text, oref) }} />;
  } else if (text) {
    let h = md(text, oref);
    h = /<\/p>$/.test(h) ? h.slice(0, -4) + meta + "</p>" : h + '<div class="meta-line">' + meta + "</div>";
    body = <div className="mtext" dir="auto" dangerouslySetInnerHTML={{ __html: h }} />;
  } else if (!metaLast) {
    body = <div className="meta-line" dangerouslySetInnerHTML={{ __html: meta }} />;
  }

  // one small grey line under the text: which version shows, and the other a click away; or why it wasn't translated
  const toggleLabel = original ? "Show translation" : "Show original";
  const reason = untranslatedReason(m);
  const trLine = translated !== null ? (
    <div className="tr-line">
      <span>{original ? "Original" : "Translated" + (m.translation?.source_lang ? " from " + languageInEnglish(m.translation.source_lang) : "")}</span>
      {" · "}
      <button type="button" className="tr-toggle" onClick={(e) => { e.stopPropagation(); toggleOriginal(m.id); }}>{toggleLabel}</button>
    </div>
  ) : reason ? <div className="tr-line"><span>{reason}</span></div> : null;

  const failed = m.state === "failed";
  // a just-sent message the core has not stored yet: its Retry and Discard are the store's, not the core's
  const local = isLocalId(m.id);
  const reactGate: ReactGateResult = reactCtx
    ? canReactOn(m, { hubs: reactCtx.hubs, pinnedHub: reactCtx.pinnedHub, local, blocked: reactCtx.blocked, lockedClosed: reactCtx.lockedClosed, leftover: reactCtx.leftover, threadGone: reactCtx.threadGone })
    : { ok: false };
  const mineSet = useMemo(() => {
    const s = new Set<string>();
    const me = reactCtx?.me;
    if (me && m.reactions) {
      for (const r of m.reactions) if (r.by === me) s.add(r.emoji);
    }
    return s;
  }, [m.reactions, reactCtx?.me]);
  // a feed's long post is here as its start until it is opened (P1): copying takes all of it
  const copyAll = () => {
    if (feed?.more && whole === null) void feed.more.load().then((t) => { setWhole(t); return copyText(t, "Copied"); }, (er) => toast(errText(er)));
    else void copyText(text, "Copied");
  };
  const closePicker = useCallback(() => setPickerAnchor(null), []);
  // Forward: only a message the hub has (not one going out, failed, or not stored yet)
  const forward = onForward && !local && canForward(m) ? () => onForward(m) : null;
  // desktop right-click (user 2026-10-09 05:54Z): what was clicked first (a
  // link, an address, a picture or a file), then the message's own actions,
  // as its hover bar and failed line offer them
  // what a mention in the text offers (user 2026-11-10): what a left-click does first, then Copy mention. A contact
  // mention copies the resolved @net: address, a chip its token as written (a bare name of an org not on this PC, its text)
  const addrBlock = (addr: HTMLElement): MenuEntry[] => {
    const slug = addr.dataset.slug || "";
    // an address no hub of mine lists has no chat to open, so nothing to lead with
    if (!mentionOpen || mentionReach(slug).state === "off") return [copyMentionEntry(mentionWireToken(slug))];
    return contactEntries(slug, onOpenAddr, onContactInfo, "Open chat");
  };
  const chipBlock = (chip: HTMLElement): MenuEntry[] => {
    if (chip.classList.contains("fref")) return feedChipMenu(chip, onOpenFeed, platform === "android", toast, mentionOpen);
    const token = chip.dataset.oref;
    const copy = copyMentionEntry(chipMention(token, chip.textContent || ""));
    // the reader's own thread: what a click does (open it here), on every platform; off, with the chip's own words,
    // when this device does not have it
    const own = chipThread(token || "", oref);
    if (own) return mentionOpen ? [{ label: "Open thread", icon: "thread", disabled: !own.known, title: own.known ? undefined : chip.title, run: () => { if (own.known) onOpenAddr(chatKey(own.contact, own.thread)); } }, copy] : [copy];
    if (!mentionOpen || platform !== "desktop") return [copy];
    // the same entry a left-click is, only where it can run; the org entry is user ruling 2026-11-08 mb6a4bdb7c944
    const go = chipOpen(token, oref);
    const entry = orgMenuEntry(token, oref);
    const org = entry.org;
    return [
      ...(go ? [{ label: "Open " + chipOpenLabel(token) + " in Orgtree", icon: "open_in_new" as const,
        run: () => void api.openOrgtreeLink(go.org, go.token).catch((er) => toast(errText(er))) }] : []),
      { label: entry.label, icon: "open_in_new", disabled: !org, title: entry.title || undefined,
        run: () => { if (org) void api.openOrgtreeLink(org, null).catch((er) => toast(errText(er))); } },
      copy,
    ];
  };
  const linkBlock = (link: HTMLElement): MenuEntry[] => {
    const href = link.dataset.href || "";
    return [
      { label: "Open link", icon: "open_in_new", run: () => void openLink(href) },
      { label: "Copy link", icon: "link", run: () => void copyText(href, "Link copied") },
    ];
  };
  const onRemove = feed?.onRemove;
  const remove: MenuEntry[] = onRemove && canRemovePost(m) ? ["sep", { label: REMOVE_POST, icon: "delete", bad: true, run: () => onRemove(m) }] : [];
  const androidMenuItems = (t: Element | null): MenuEntry[] | null => {
    if (!t) return null;
    const link = t.closest("a.md-a") as HTMLElement | null;
    if (link) return linkBlock(link);
    const chip = t.closest("a.oref") as HTMLElement | null;
    if (chip) return chipBlock(chip);
    const addr = t.closest("a.addr") as HTMLElement | null;
    if (addr) return addrBlock(addr);
    const voice = voiceAt(t);
    if (!voice && t.closest("button")) return null;
    // a voice note fills its bubble as a picture does, so its sheet has the message's actions too
    const pic = voice ?? t.closest(".att-img[data-att]") as HTMLElement | null;
    if (pic) {
      const a = m.attachments.find((x) => x.local_id === pic.dataset.att);
      if (!a) return null;
      return [
        ...attachmentMenu(m, a, platform),
        "sep",
        { label: "Reply", icon: "reply", run: () => onReply(m) },
        ...(forward ? [{ label: "Forward", icon: "forward" as const, run: forward }] : []),
        ...(onSelect ? [{ label: selected ? "Unselect" : "Select", icon: "check_circle" as const, run: () => onSelect(m) }] : []),
        ...(canCancel && onCancel ? ["sep" as const, { label: UNSEND_LABEL, icon: "undo" as const, bad: true, run: () => onCancel(m) }] : []),
        ...remove,
      ];
    }
    const file = t.closest(".att-file[data-att]") as HTMLElement | null;
    if (file) {
      const a = m.attachments.find((x) => x.local_id === file.dataset.att);
      if (!a) return null;
      const entries = attachmentMenu(m, a, platform);
      return entries.length ? entries : null;
    }
    return null;
  };
  const androidMenuItemsRef = useRef(androidMenuItems);
  androidMenuItemsRef.current = androidMenuItems;
  const clearTouchLp = useCallback(() => {
    if (touchLp.current) {
      clearTimeout(touchLp.current.t);
      touchLp.current = null;
    }
  }, []);
  const liftShieldRef = useRef<(() => void) | null>(null);
  const detachLiftShield = useCallback(() => {
    const fn = liftShieldRef.current;
    if (!fn) return;
    liftShieldRef.current = null;
    fn();
  }, []);
  const armHeldRelease = useCallback((pointerId?: number) => {
    lpHeld.current = true;
    suppressClickUntil.current = Date.now() + PRESS_CLICK_MS;
    detachLiftShield();
    let held = true;
    let postLiftUntil = 0;
    let expireTimer: ReturnType<typeof setTimeout> | null = null;
    const matchesHeld = (e: globalThis.PointerEvent) =>
      e.isPrimary !== false && (pointerId === undefined || e.pointerId === pointerId);
    const disarm = () => {
      if (expireTimer !== null) {
        clearTimeout(expireTimer);
        expireTimer = null;
      }
      window.removeEventListener("pointerup", onUpOrCancel, true);
      window.removeEventListener("pointercancel", onUpOrCancel, true);
      window.removeEventListener("pointerdown", onDown, true);
      window.removeEventListener("keydown", onKey, true);
      window.removeEventListener("click", onClick, true);
      if (liftShieldRef.current === disarm) liftShieldRef.current = null;
    };
    const onUpOrCancel = (e: globalThis.PointerEvent) => {
      if (!held || !matchesHeld(e)) return;
      held = false;
      lpHeld.current = false;
      postLiftUntil = Date.now() + PRESS_CLICK_MS;
      suppressClickUntil.current = postLiftUntil;
      if (expireTimer !== null) clearTimeout(expireTimer);
      expireTimer = setTimeout(disarm, PRESS_CLICK_MS + 20);
    };
    const onDown = (e: globalThis.PointerEvent) => {
      if (e.isPrimary === false) return;
      if (held && (pointerId === undefined || e.pointerId === pointerId)) return;
      // A fresh primary press after lift (or a new primary pointer after a lost pointerup)
      // starts a deliberate tap and must disarm the lift-click shield immediately.
      held = false;
      lpHeld.current = false;
      suppressClickUntil.current = 0;
      disarm();
    };
    const onKey = () => {
      if (held) return;
      suppressClickUntil.current = 0;
      disarm();
    };
    const onClick = (e: globalThis.MouseEvent) => {
      if (!held && Date.now() > postLiftUntil) {
        disarm();
        return;
      }
      e.preventDefault();
      e.stopPropagation();
      e.stopImmediatePropagation();
      suppressClickUntil.current = 0;
      if (!held) disarm();
    };
    liftShieldRef.current = disarm;
    window.addEventListener("pointerup", onUpOrCancel, true);
    window.addEventListener("pointercancel", onUpOrCancel, true);
    window.addEventListener("pointerdown", onDown, true);
    window.addEventListener("keydown", onKey, true);
    window.addEventListener("click", onClick, true);
  }, [detachLiftShield]);
  const endTouchLp = useCallback((e: PointerEvent<HTMLDivElement>) => {
    if (e.isPrimary === false) return;
    // (a long-press's own contextmenu comes before the finger lifts; a cancel may come first)
    if (e.type === "pointerup") pressedOn.current = null;
    if (touchLp.current && e.pointerId === touchLp.current.pointerId) clearTouchLp();
  }, [clearTouchLp]);
  useEffect(() => () => {
    clearTouchLp();
    detachLiftShield();
  }, [clearTouchLp, detachLiftShield]);
  const menu = (e: MouseEvent<HTMLDivElement>) => {
    if (platform === "android") {
      // a long-press on a link, mention/chip, picture or file card (and only there; any other target is left alone)
      // opens its sheet; a picture's keeps the desktop picture block plus Reply/Forward/Select/Unsend (user 2026-11-25)
      // (Android aims a long-press at the nearest thing that can be pressed, also when the finger is on the text beside
      // it: the menu is for what the finger went down on)
      const from = pressedOn.current;
      const items = androidMenuItems(from && Date.now() - from.at < PRESS_AIM_MS ? from.el : targetElement(e.target));
      if (!items) return;
      e.preventDefault();
      e.stopPropagation();
      const activeHold = touchLp.current;
      clearTouchLp();
      suppressClickUntil.current = Date.now() + PRESS_CLICK_MS;
      if (activeHold) armHeldRelease(activeHold.pointerId);
      // If the touch-hold fallback already opened the sheet for this press, swallow the trailing native
      // contextmenu without flickering or resetting the open sheet.
      if (menuIsOpen() && (lpHeld.current || Date.now() - touchOpenedAt.current <= PRESS_CLICK_MS)) {
        if (!activeHold) return;
      }
      openMenu(e.clientX, e.clientY, items);
      return;
    }
    if (platform !== "desktop") return;
    e.preventDefault();
    const t = targetElement(e.target);
    const items: MenuEntry[] = [];
    const link = t?.closest("a.md-a") as HTMLElement | null;
    const addr = t?.closest("a.addr") as HTMLElement | null;
    const chip = t?.closest("a.oref") as HTMLElement | null;
    const att = t?.closest("[data-att]") as HTMLElement | null;
    if (link) {
      items.push(...linkBlock(link), "sep");
    } else if (chip) {
      items.push(...chipBlock(chip), "sep");
    } else if (addr) {
      items.push(...addrBlock(addr), "sep");
    } else if (att) {
      const a = m.attachments.find((x) => x.local_id === att.dataset.att);
      if (a) items.push(...attachmentMenu(m, a, platform), "sep");
    }
    const sel = selectionIn(e.currentTarget);
    items.push({ label: "Reply", icon: "reply", run: () => onReply(m) });
    if (forward) items.push({ label: "Forward", icon: "forward", run: forward });
    if (onSelect) items.push({ label: selected ? "Unselect" : "Select", icon: "check_circle", run: () => onSelect(m) });
    if (sel) items.push({ label: "Copy selection", icon: "copy", run: () => void copyText(sel, "Copied") });
    else if (text) items.push({ label: "Copy text", icon: "copy", run: copyAll });
    if (translated !== null) items.push({ label: toggleLabel, icon: "translate", run: () => toggleOriginal(m.id) });
    if (feed?.onPrivate && !m.outgoing) { const p = feed.onPrivate; items.push({ label: "Message privately", icon: "forum", run: () => p(feed.from) }); }
    if (onInfo) items.push({ label: "Message info", icon: "info", run: () => onInfo(m) });
    items.push(...remove);
    if (canCancel && onCancel) items.push("sep", { label: UNSEND_LABEL, icon: "undo", bad: true, run: () => onCancel(m) });
    if (failed) items.push("sep", { label: "Retry", icon: "refresh", run: () => (local ? retryLocal(m.id) : void attRetrySend(m).catch((er) => toast(errText(er)))) }, local ? { label: "Discard", icon: "delete", bad: true, run: () => discardLocal(m.id) } : { label: "Delete", icon: "delete", bad: true, run: () => onDelete(m) });
    const menuReactions: MenuReactions | undefined = onReact && (reactGate.ok || reactGate.needsHubUpdate)
      ? {
          emojis: QUICK_EMOJIS,
          mine: mineSet,
          onPick: (emoji) => onReact(m, emoji),
          onMore: onMoreReact ? (rect) => onMoreReact(m, rect) : undefined,
          disabled: !reactGate.ok,
          title: reactGate.ok ? undefined : reactGate.reason,
        }
      : undefined;
    openMenu(e.clientX, e.clientY, items, menuReactions);
  };
  const onBubbleClickCapture = (e: MouseEvent<HTMLDivElement>) => {
    if (platform !== "android") return;
    if (lpHeld.current || Date.now() <= suppressClickUntil.current) {
      suppressClickUntil.current = 0;
      e.preventDefault();
      e.stopPropagation();
    }
  };
  const onBubblePointerDown = (e: PointerEvent<HTMLDivElement>) => {
    if (platform === "android") {
      if (e.isPrimary === false) { clearTouchLp(); return; }
      if (!menuIsOpen()) {
        lpHeld.current = false;
        suppressClickUntil.current = 0;
        touchOpenedAt.current = 0;
        detachLiftShield();
      }
      const t = targetElement(e.target);
      const finger = e.pointerType === "touch" || e.pointerType === "pen";
      pressedOn.current = finger ? { el: t, at: Date.now() } : null;
      if (!finger) return;
      if (!androidMenuItems(t)) return;
      clearTouchLp();
      const x = e.clientX, y = e.clientY, pointerId = e.pointerId;
      touchLp.current = {
        x, y, pointerId,
        t: setTimeout(() => {
          touchLp.current = null;
          if (!t?.isConnected) return;
          const items = androidMenuItemsRef.current(t);
          if (!items) return;
          touchOpenedAt.current = Date.now();
          window.getSelection()?.removeAllRanges?.();
          armHeldRelease(pointerId);
          openMenu(x, y, items);
        }, 450),
      };
      return;
    }
    // Wide touch screens (iPad / touch desktop Web): long-press opens bubble menu with quick emoji strip.
    if (platform !== "desktop" || e.pointerType !== "touch") return;
    const t = targetElement(e.target);
    if (!t || t.closest("button, a, video, audio") || (t.closest(".att-media") && !t.closest(".att-file") && !voiceAt(t))) return;
    clearTouchLp();
    const x = e.clientX, y = e.clientY, pointerId = e.pointerId;
    const target = e.currentTarget;
    touchLp.current = {
      x, y, pointerId,
      t: setTimeout(() => {
        touchLp.current = null;
        // (what the finger is on, for a file's or voice note's own entries, as a right-click there)
        (t.isConnected ? t : target).dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, cancelable: true, clientX: x, clientY: y }));
      }, 450),
    };
  };
  const onBubblePointerMove = (e: PointerEvent<HTMLDivElement>) => {
    const lp = touchLp.current;
    if (lp && e.pointerId === lp.pointerId && (Math.abs(e.clientX - lp.x) > 8 || Math.abs(e.clientY - lp.y) > 8)) clearTouchLp();
  };
  // a feed's post its author removed: one muted line in its place, in its run (design 5.3)
  if (feed?.removed) {
    return (
      <div className={"msg " + (m.outgoing ? "out" : "in") + (first ? " first" : "") + " removed"} id={"m-" + m.id} data-id={m.id}>
        {first && !m.outgoing ? <SenderLine address={feed.from} onPrivate={feed.onPrivate} onContactInfo={onContactInfo} /> : null}
        <div className="row"><div className="bubble removed"><span className="removed-t">{REMOVED_POST}</span></div></div>
      </div>
    );
  }
  return (
    <div className={"msg " + (m.outgoing ? "out" : "in") + (first ? " first" : "") + (selected ? " sel" : "") + (highlighted ? " hl" : "") + (pickerAnchor ? " picker-open" : "")} id={"m-" + m.id} data-id={m.id}>
      {platform === "android" ? <span className="swipe-ic"><Icon name="reply" /></span> : null}
      {feed && first && !m.outgoing ? <SenderLine address={feed.from} onPrivate={feed.onPrivate} onContactInfo={onContactInfo} /> : null}
      <div className="row">
        <div ref={bubble} className={"bubble" + (m.attachments.length && !m.body ? " only-att" : "") + (m.reply_to ? " has-quote" : "") + (qc ? " qcard" : "")} onClickCapture={onBubbleClickCapture} onClick={delegate} onKeyDown={keyOpen} onContextMenu={menu} onPointerDown={onBubblePointerDown} onPointerMove={onBubblePointerMove} onPointerUp={endTouchLp} onPointerCancel={endTouchLp}>
          <span className="sr">{(m.outgoing ? "You" : peerName) + (qc ? ", Question" : "") + ": "}</span>
          {m.forward ? <ForwardHeader m={m} /> : null}
          {qhead}
          {quote}
          {m.attachments.length ? <div className="atts">{m.attachments.map((a) => <AttCard key={a.local_id} a={a} m={m} />)}</div> : null}
          {body}
          {trLine}
          {marks}
          {feedMarks}
          {threadMarks}
          {qopts}
          {qfoot}
          {metaLast ? <div className="meta-line" dangerouslySetInnerHTML={{ __html: meta }} /> : null}
        </div>
        {/* beside the bubble, in the empty space, never over its text (user 23:38Z) */}
        {hover ? (
          <div className="msg-actions">
            {onReact && (reactGate.ok || reactGate.needsHubUpdate) ? (
              <button
                ref={reactBtnRef}
                className="icon-btn"
                title={reactGate.ok ? "React" : reactGate.reason}
                aria-label="React"
                aria-expanded={!!pickerAnchor}
                disabled={!reactGate.ok}
                onClick={(e) => {
                  e.stopPropagation();
                  if (reactGate.ok) setPickerAnchor((cur) => (cur ? null : reactBtnRef.current));
                }}
              >
                <Icon name="add_reaction" />
              </button>
            ) : null}
            <button className="icon-btn" title="Reply" onClick={() => onReply(m)}><Icon name="reply" /></button>
            {forward ? <button className="icon-btn" title="Forward" onClick={forward}><Icon name="forward" /></button> : null}
            <button className="icon-btn" title="Copy text" onClick={copyAll}><Icon name="copy" /></button>
            {onInfo ? <button className="icon-btn" title="Message info" onClick={() => onInfo(m)}><Icon name="info" /></button> : null}
          </div>
        ) : null}
      </div>
      {(m.reactions?.length || m.pending_reactions?.length) ? <ReactionBar m={m} gate={reactGate} onReact={onReact} /> : null}
      {pickerAnchor && onReact && reactGate.ok ? (
        <ReactionPicker
          anchor={pickerAnchor}
          mine={mineSet}
          onPick={(emoji) => onReact(m, emoji)}
          onMore={onMoreReact ? (rect) => onMoreReact(m, rect) : undefined}
          onClose={closePicker}
        />
      ) : null}
      {failed ? (
        <div className="failed-line">
          <Icon name="error" />
          {/* the reason is a sentence of its own and may end with its period (review 2026-12-04: "sent..") */}
          <span>Not sent{m.error ? ": " + m.error.replace(/[.\s]+$/, "") : ""}.</span>
          {/* what is left of a removed thread takes no mail: nothing there can be sent again */}
          {isLeftover(threadOf(m.peer) ?? "") ? null
            : <button className="link" onClick={() => (local ? retryLocal(m.id) : void attRetrySend(m).catch((e) => toast(errText(e))))}>Retry</button>}
          <button className="link" onClick={() => (local ? discardLocal(m.id) : onDelete(m))}>{local ? "Discard" : "Delete"}</button>
        </div>
      ) : null}
    </div>
  );
});
