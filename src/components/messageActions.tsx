// What a person can do with the messages of an open conversation, in one place for a chat (Conversation.tsx) and a feed
// (FeedView.tsx), so that the two cannot drift apart (user 2026-12-23 m71649c570f90): selecting (Android's long press,
// desktop's Ctrl+click), swiping right to reply, the bar over a selection with its quick reactions, the full emoji
// picker, forwarding, and the keyboard's walk over the bubbles. MessageView draws the bubble's own menu and hover bar.
import { useCallback, useEffect, useMemo, useRef, useState, type RefObject } from "react";
import type { Message } from "../api";
import { recordRecentEmoji, type AnchorRect } from "../lib/emojiPicker";
import { FORWARD_MAX_MESSAGES } from "../lib/forward";
import { Icon } from "../lib/icons";
import { copyText } from "../lib/native";
import { QUICK_EMOJIS, nextReactionOp, type ReactGateResult } from "../lib/reactions";
import { isLocalId } from "../lib/store";
import { toast } from "../lib/toast";
import { shownText } from "../lib/translation";
import { EmojiPicker } from "./EmojiPicker";

/** What is selected and highlighted: apart from the actions, for the view's own work above them (it drops no loaded
 *  message while one is). Both belong to the chat or feed on screen (`id`). */
export function useMessageSelection(id: string) {
  // selected messages, in the order they were picked (Android long-press, desktop Ctrl+click)
  const [sel, setSel] = useState<string[]>([]);
  // desktop keyboard: the message Shift+Tab has highlighted (R replies to it)
  const [hl, setHl] = useState<string | null>(null);
  const clear = useCallback(() => setSel([]), []);
  useEffect(() => { setSel([]); setHl(null); }, [id]);
  return { sel, setSel, hl, setHl, clear };
}

interface Options {
  selection: ReturnType<typeof useMessageSelection>;
  /** The chat or feed on screen. */
  id: string;
  platform: "desktop" | "android";
  /** The messages that can be acted on, oldest first (a removed post is none of them). */
  msgs: Message[];
  me: string | null;
  timeline: RefObject<HTMLElement | null>;
  /** Bring a row into view as the reader's own step (follow-bottom `step`). */
  step: (row: string) => void;
  focusBox: () => void;
  onReply: (m: Message) => void;
  /** Answer the selected messages; false: not now, the selection stays. */
  replySelected: (ids: string[]) => boolean;
  /** One reply answers several messages (a chat's), or only one (a post's). */
  multiReply: boolean;
  sendReaction: (m: Message, emoji: string, op: "add" | "remove") => void;
  /** Copy a message's text, when that is more than what is loaded (a feed's long post). */
  copy?: (m: Message) => void;
  onInfo?: (m: Message) => void;
  onForward?: (ids: string[], done: () => void) => void;
  /** Load what lies above the oldest loaded message; null when there is nothing. */
  older: (() => void) | null;
  /** Escape with nothing highlighted or selected: drop a prepared reply. True when there was one. */
  cancelReply: () => boolean;
}

export function useMessageActions(options: Options) {
  // the rows' callbacks live as long as the view: one that changed would re-render every row
  const o = useRef(options);
  o.current = options;
  const { id, platform, msgs, step } = options;
  const { sel, setSel, hl, setHl, clear } = options.selection;
  const hlRef = useRef(hl);
  hlRef.current = hl;
  const [picker, setPicker] = useState<{ msg: Message; rect: AnchorRect } | null>(null);
  useEffect(() => { setPicker(null); }, [id]);
  // one that is gone (unsent, removed, no longer loaded) is not selected any more
  useEffect(() => {
    if (msgs.length) setSel((s) => { const left = s.filter((x) => msgs.some((m) => m.id === x)); return left.length === s.length ? s : left; });
  }, [msgs]);

  const toggle = useCallback((m: Message) => setSel((s) => (s.includes(m.id) ? s.filter((x) => x !== m.id) : [...s, m.id])), []);
  const react = useCallback((m: Message, emoji: string) => {
    const op = nextReactionOp(m, emoji, o.current.me);
    if (op === "add") recordRecentEmoji(emoji);
    o.current.sendReaction(m, emoji, op);
  }, []);
  const openPicker = useCallback((m: Message, rect: AnchorRect) => setPicker({ msg: m, rect }), []);
  const closePicker = useCallback(() => setPicker(null), []);
  const info = useCallback((m: Message) => { setSel([]); o.current.onInfo?.(m); }, []);
  const forwardOne = useCallback((m: Message) => o.current.onForward?.([m.id], () => setSel([])), []);
  const forwardSelected = () => {
    const ids = msgs.filter((m) => sel.includes(m.id) && !isLocalId(m.id)).map((m) => m.id);
    if (!ids.length) { toast("These messages are not sent yet."); return; }
    if (ids.length > FORWARD_MAX_MESSAGES) { toast("Forward at most " + FORWARD_MAX_MESSAGES + " messages at once."); return; }
    options.onForward?.(ids, () => setSel([]));
  };
  const replySelected = () => {
    const ids = msgs.filter((m) => sel.includes(m.id)).map((m) => m.id);
    if (ids.length && options.replySelected(ids)) { setSel([]); options.focusBox(); }
  };

  // ------------------------------------- desktop: Shift+Tab walks the bubbles
  // (user 2026-10-09 08:38Z). From the message box the first Shift+Tab
  // highlights the newest message and the focus moves to the timeline, so R
  // and the other keys never type into the box; Shift+Tab goes older, Tab
  // newer, Tab past the newest and Esc go back to the box, R replies. Only
  // bubbles count (msgs): no day lines, "new messages" line or system notes.
  const growFrom = useRef<string | null>(null);
  const show = useCallback((m: string) => {
    setHl(m);
    // into view if it is not, as the reader's own scrolling with the keys: a step up reads there, a step back down
    // to the newest message follows again; a message already in view changes nothing
    step("m-" + m);
  }, [step]);
  const leave = () => { growFrom.current = null; setHl(null); };
  const backToBox = () => { leave(); options.focusBox(); };
  // the right-click menu of the highlighted message, from the keyboard (Menu key, Shift+F10)
  const menu = () => {
    const bub = hlRef.current ? document.querySelector<HTMLElement>("#m-" + hlRef.current + " .bubble") : null;
    const view = options.timeline.current?.getBoundingClientRect();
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
    if (!cur && e.key === "Escape" && !document.querySelector(".modal, .dialog") && options.cancelReply()) { e.preventDefault(); e.stopPropagation(); return; }
    const tl = options.timeline.current;
    if (!cur) {
      // the default order would go to the attach button: never from here
      if (e.key === "Tab" && e.shiftKey && t.matches(".composer textarea")) {
        e.preventDefault();
        const last = msgs[msgs.length - 1];
        if (last) { show(last.id); tl?.focus({ preventScroll: true }); }
      }
      return;
    }
    if (!tl?.contains(t)) return;
    const i = msgs.findIndex((m) => m.id === cur);
    if (i < 0) { leave(); return; }
    if (e.key === "Tab") {
      e.preventDefault(); growFrom.current = null;
      if (e.shiftKey) {
        if (i > 0) show(msgs[i - 1].id);
        // at the oldest loaded one: fetch the next page now (scrolling to it
        // may not move anything, so the scroll handler wouldn't), and step
        // onto its newest message once it is in
        else if (options.older) { growFrom.current = msgs[0].id; options.older(); }
      } else if (i < msgs.length - 1) show(msgs[i + 1].id);
      else backToBox();
    } else if (e.key === "ContextMenu" || (e.key === "F10" && e.shiftKey)) {
      e.preventDefault(); menu();
    } else if (e.key === "Escape") {
      // only the highlight goes, not the info panel behind it
      e.preventDefault(); e.stopPropagation(); backToBox();
    } else if (e.key.toLowerCase() === "r" && e.key.length === 1) {
      e.preventDefault();
      options.onReply(msgs[i]); backToBox();
    }
  };
  useEffect(() => {
    const from = growFrom.current;
    if (!from || !hlRef.current || msgs[0]?.id === from) return;
    growFrom.current = null;
    const j = msgs.findIndex((m) => m.id === from);
    if (j > 0) show(msgs[j - 1].id);
  }, [msgs, show]);

  // ------------------------------------------- android: long-press / swipe
  const gesture = useRef<{ id: string; row: HTMLElement; ic: HTMLElement | null; x: number; y: number; dx: number; swiping: boolean; lp: ReturnType<typeof setTimeout>; done: boolean } | null>(null);
  const suppressClick = useRef(false);
  const endGesture = () => {
    const g = gesture.current; if (!g) return;
    clearTimeout(g.lp);
    suppressClick.current = g.done || g.swiping;
    g.row.style.transition = "transform .18s"; g.row.style.transform = "";
    if (g.ic) g.ic.style.opacity = "0";
    setTimeout(() => { g.row.style.transition = ""; }, 200);
    if (g.swiping && g.dx > 56) { const m = msgs.find((x) => x.id === g.id); if (m) options.onReply(m); }
    gesture.current = null;
  };
  const timelineProps = platform === "android" ? {
    onPointerDown: (e: React.PointerEvent) => {
      const t = e.target as HTMLElement;
      const msg = t.closest(".msg") as HTMLElement | null;
      // a player's controls and card (inline video and audio) are no swipe or long-press either
      if (!msg || t.closest("button, a, .att-file, .quote, .att-media, video, audio")) return;
      const mid = msg.dataset.id!;
      // (a feed's removed post has no actions)
      if (!msgs.some((m) => m.id === mid)) return;
      // a long-press on a picture opens its menu instead (MessageView); a swipe from it still replies
      const pic = !!t.closest(".att-img");
      gesture.current = { id: mid, row: msg.querySelector(".row") as HTMLElement, ic: msg.querySelector(".swipe-ic"), x: e.clientX, y: e.clientY, dx: 0, swiping: false, done: false,
        lp: setTimeout(() => { const g = gesture.current; if (g && !g.swiping && !pic) { g.done = true; setSel((s) => (s.includes(mid) ? s : [...s, mid])); } }, 450) };
    },
    onPointerMove: (e: React.PointerEvent) => {
      const g = gesture.current; if (!g) return;
      const dx = e.clientX - g.x; const dy = e.clientY - g.y;
      if (!g.swiping && Math.abs(dy) > 8) { clearTimeout(g.lp); gesture.current = null; return; }
      if (!g.swiping && dx > 10) { g.swiping = true; clearTimeout(g.lp); }
      if (g.swiping) { g.dx = Math.max(0, Math.min(84, dx)); g.row.style.transform = "translateX(" + g.dx + "px)"; if (g.ic) g.ic.style.opacity = String(Math.min(1, g.dx / 60)); }
    },
    onPointerUp: endGesture,
    onPointerCancel: endGesture,
    onClick: (e: React.MouseEvent) => {
      // the click that ends a long-press (or a swipe) is not a tap
      if (suppressClick.current) { suppressClick.current = false; return; }
      if (!sel.length || (e.target as HTMLElement).closest("button, a, .att-media, video, audio")) return;
      const msg = (e.target as HTMLElement).closest(".msg") as HTMLElement | null;
      const m = msg ? msgs.find((x) => x.id === msg.dataset.id) : undefined;
      if (m) toggle(m);
    },
  } : {
    tabIndex: -1,
    onContextMenu: (e: React.MouseEvent) => { if (hlRef.current && e.target === e.currentTarget) { e.preventDefault(); menu(); } },
    onMouseDown: () => { if (hlRef.current) leave(); },
    onBlur: (e: React.FocusEvent) => { if (hlRef.current && document.hasFocus() && !e.currentTarget.contains(e.relatedTarget as Node | null)) leave(); },
  };

  const pickerMsg = picker ? msgs.find((m) => m.id === picker.msg.id) ?? picker.msg : null;
  const me = options.me;
  const pickerMine = useMemo(() => new Set((pickerMsg?.reactions ?? []).filter((r) => r.by === me).map((r) => r.emoji)), [pickerMsg, me]);
  const pickerNode = picker && pickerMsg ? <EmojiPicker anchorRect={picker.rect} mine={pickerMine} onPick={(emoji) => react(pickerMsg, emoji)} onClose={closePicker} /> : null;

  return {
    options, sel, clear, toggle, react, openPicker, pickerNode, info, keys, timelineProps, replySelected, forwardSelected,
    forwardOne: options.onForward ? forwardOne : undefined,
  };
}
type Actions = ReturnType<typeof useMessageActions>;

/** Android: the app bar over a selection, and for one message its quick reactions. `last`: what takes the message back. */
export function SelectAppbar({ a, gate, last }: { a: Actions; gate: (m: Message) => ReactGateResult; last: (m: Message) => { label: string; icon: "undo" | "delete"; run: () => void } | null }) {
  const { msgs, me, multiReply, onForward, onInfo, copy } = a.options;
  const one = a.sel.length === 1 ? msgs.find((m) => m.id === a.sel[0]) : undefined;
  const back = one ? last(one) : null;
  return (
    <>
      <div className="appbar select">
        <button className="icon-btn" onClick={a.clear} aria-label="Cancel"><Icon name="close" /></button>
        <div className="title">{a.sel.length} selected</div>
        {one || multiReply ? <button className="icon-btn" onClick={a.replySelected} aria-label="Reply"><Icon name="reply" /></button> : null}
        {onForward ? <button className="icon-btn" onClick={a.forwardSelected} aria-label="Forward"><Icon name="forward" /></button> : null}
        {one ? <>
          <button className="icon-btn" onClick={() => { if (copy) copy(one); else void copyText(shownText(one), "Copied"); a.clear(); }} aria-label="Copy"><Icon name="copy" /></button>
          {onInfo ? <button className="icon-btn" onClick={() => a.info(one)} aria-label="Message info"><Icon name="info" /></button> : null}
          {back ? <button className="icon-btn" onClick={back.run} aria-label={back.label} title={back.label}><Icon name={back.icon} /></button> : null}
        </> : null}
      </div>
      {one && gate(one).ok ? (
        <div className="react-strip" role="toolbar" aria-label="Quick reactions">
          {QUICK_EMOJIS.map((emoji) => {
            const mine = !!(me && one.reactions?.some((r) => r.by === me && r.emoji === emoji));
            return (
              <button key={emoji} type="button" className={"react-strip-btn" + (mine ? " mine" : "")} aria-pressed={mine} aria-label={(mine ? "Remove " : "React with ") + emoji}
                onClick={() => { a.react(one, emoji); a.clear(); }}>
                {emoji}
              </button>
            );
          })}
          <button type="button" className="react-strip-more" aria-label="More reactions" title="More reactions"
            onClick={(e) => {
              const r = e.currentTarget.getBoundingClientRect();
              a.openPicker(one, { left: r.left, right: r.right, top: r.top, bottom: r.bottom });
              a.clear();
            }}>
            <Icon name="add" />
          </button>
        </div>
      ) : null}
    </>
  );
}

/** Desktop: the bar over the message box while messages are selected. */
export function SelectBar({ a }: { a: Actions }) {
  if (!a.sel.length) return null;
  return (
    <div className="selbar" role="toolbar" aria-label="Selected messages">
      <span className="sb-n">{a.sel.length} selected</span>
      <span className="sb-hint">Ctrl+click adds or removes a message</span>
      {a.sel.length === 1 || a.options.multiReply ? <button className="btn sm" onClick={a.replySelected}><Icon name="reply" />Reply</button> : null}
      {a.options.onForward ? <button className="btn sm" onClick={a.forwardSelected}><Icon name="forward" />Forward</button> : null}
      <button className="icon-btn" onClick={a.clear} title="Clear selection (Esc)" aria-label="Clear selection"><Icon name="close" /></button>
    </div>
  );
}
