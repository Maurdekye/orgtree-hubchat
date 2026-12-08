// Reaction picker popover (desktop) and attribution sheet (mobile / touch).
// Never closes on mouseleave (closes only on outside click, Escape, scroll,
// resize, or window blur) and always clamps below the 32 px desktop title bar.
import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import type { Contact, Reaction } from "../api";
import { dayLabel, ms, timeSec } from "../lib/format";
import { QUICK_EMOJIS, clampPickerRect, reactionAttributionRows } from "../lib/reactions";
import type { AnchorRect } from "../lib/emojiPicker";
import { Icon } from "../lib/icons";

export function ReactionPicker({
  anchor,
  mine,
  onPick,
  onMore,
  onClose,
}: {
  anchor: HTMLElement;
  mine: ReadonlySet<string>;
  onPick: (emoji: string) => void;
  onMore?: (anchorRect: AnchorRect) => void;
  onClose: () => void;
}) {
  const ref = useRef<HTMLDivElement>(null);
  const [pos, setPos] = useState<{ x: number; y: number } | null>(null);

  useLayoutEffect(() => {
    const el = ref.current;
    if (!el || !anchor.isConnected) return;
    const ar = anchor.getBoundingClientRect();
    const pr = el.getBoundingClientRect();
    setPos(
      clampPickerRect(
        { left: ar.left, right: ar.right, top: ar.top, bottom: ar.bottom },
        { width: pr.width, height: pr.height },
        { width: window.innerWidth, height: window.innerHeight },
      ),
    );
  }, [anchor]);

  useEffect(() => {
    const down = (e: MouseEvent) => {
      const target = e.target as Node | null;
      if (target && (ref.current?.contains(target) || anchor.contains(target))) return;
      onClose();
    };
    const key = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.preventDefault();
        e.stopImmediatePropagation();
        onClose();
      }
    };
    const away = () => onClose();
    window.addEventListener("mousedown", down, true);
    window.addEventListener("keydown", key, true);
    window.addEventListener("blur", away);
    window.addEventListener("resize", away);
    window.addEventListener("wheel", away, { capture: true, passive: true });
    return () => {
      window.removeEventListener("mousedown", down, true);
      window.removeEventListener("keydown", key, true);
      window.removeEventListener("blur", away);
      window.removeEventListener("resize", away);
      window.removeEventListener("wheel", away, true);
    };
  }, [anchor, onClose]);

  return createPortal(
    <div
      ref={ref}
      className="pop react-picker"
      role="toolbar"
      aria-label="Add a reaction"
      style={{
        left: pos?.x ?? 0,
        top: pos?.y ?? 40,
        visibility: pos ? "visible" : "hidden",
      }}
      onMouseDown={(e) => e.preventDefault()}
    >
      {QUICK_EMOJIS.map((emoji) => {
        const active = mine.has(emoji);
        return (
          <button
            key={emoji}
            type="button"
            className={"react-pick" + (active ? " mine" : "")}
            aria-pressed={active}
            aria-label={(active ? "Remove " : "React with ") + emoji}
            title={(active ? "Remove " : "React with ") + emoji}
            onClick={(e) => {
              e.stopPropagation();
              onPick(emoji);
              onClose();
            }}
          >
            {emoji}
          </button>
        );
      })}
      {onMore ? (
        <button
          type="button"
          className="react-pick-more"
          aria-label="More reactions"
          title="More reactions"
          onClick={(e) => {
            e.stopPropagation();
            const r = anchor.getBoundingClientRect();
            onClose();
            onMore({ left: r.left, right: r.right, top: r.top, bottom: r.bottom });
          }}
        >
          <Icon name="add" />
        </button>
      ) : null}
    </div>,
    document.body,
  );
}

/** Mobile / touch bottom sheet listing every person/org who reacted. */
export function ReactionSheet({
  reactions,
  byAddr,
  me,
  onClose,
}: {
  reactions: readonly Reaction[];
  byAddr: ReadonlyMap<string, Contact>;
  me: string | null | undefined;
  onClose: () => void;
}) {
  const rows = reactionAttributionRows(reactions, byAddr, me);
  useEffect(() => {
    const key = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.preventDefault();
        e.stopImmediatePropagation();
        onClose();
      }
    };
    window.addEventListener("keydown", key, true);
    return () => window.removeEventListener("keydown", key, true);
  }, [onClose]);

  const when = (s: string) => {
    const t = ms(s);
    return t ? timeSec(t) + " · " + dayLabel(t) : "";
  };

  return createPortal(
    <>
      <div className="sheet-scrim react-sheet-scrim" onClick={onClose} />
      <div className="sheet react-sheet" role="dialog" aria-label="Reactions">
        <div className="grip" />
        <h4>Reactions</h4>
        <div className="react-info-list">
          {rows.map((r) => (
            <div className="react-info-row" key={r.by + ":" + r.emoji}>
              <span className="react-info-em">{r.emoji}</span>
              <div className="react-info-who">
                <div className="react-info-name">{r.name}</div>
                {!r.isMe ? <div className="react-info-addr mono">@net:{r.by}</div> : null}
              </div>
              <span className="react-info-at">{when(r.at)}</span>
            </div>
          ))}
        </div>
      </div>
    </>,
    document.body,
  );
}
