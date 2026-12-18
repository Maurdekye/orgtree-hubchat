// The right-click menu (desktop; lib/ctxmenu.ts): at the pointer, kept
// inside the window, in the design's popover style (.pop). It never takes
// the focus, so a text field keeps its caret and selection: the arrow keys,
// Enter and Escape work through a window listener while it is open. On
// desktop, a click elsewhere, the mouse wheel, resizing or leaving the window
// closes it; a scroll the app makes itself (older history loading, a new
// message) doesn't. On mobile (android), it is a modal bottom sheet over
// .sheet-scrim: the scrim handles outside taps on click (matching ConvMenu
// without premature unmount on mousedown), and soft-keyboard dismissal
// (resize, blur, wheel or IME teardown keys) leaves the sheet open.
import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { closeMenu, markMenuConsumedKey, useOpenMenu, type MenuItem } from "../lib/ctxmenu";
import { Icon } from "../lib/icons";
import { usePlatform } from "./ui";

export function CtxMenu() {
  const android = usePlatform() === "android";
  const m = useOpenMenu();
  const ref = useRef<HTMLDivElement>(null);
  const scrimDown = useRef(false);
  const ignoreScrimClick = useRef(false);
  const [pos, setPos] = useState<{ x: number; y: number } | null>(null);
  const [active, setActive] = useState(-1);
  const activeRef = useRef(active);
  activeRef.current = active;

  useEffect(() => {
    scrimDown.current = false;
    ignoreScrimClick.current = false;
  }, [m]);

  useLayoutEffect(() => {
    setActive(-1);
    if (!m || !ref.current || android) { setPos(null); return; }
    const r = ref.current.getBoundingClientRect();
    const x = m.x + r.width > innerWidth - 8 ? Math.max(8, innerWidth - r.width - 8) : m.x;
    // flipped above the pointer near the bottom, but never under the title bar
    const y = m.y + r.height > innerHeight - 8 ? Math.max(40, m.y - r.height) : m.y;
    setPos({ x, y });
  }, [m, android]);

  useEffect(() => {
    if (!m) return;
    const enabled = m.items.map((e, i) => (e !== "sep" && !e.disabled ? i : -1)).filter((i) => i >= 0);
    const run = (it: MenuItem) => { closeMenu(); it.run(); };
    const down = (e: MouseEvent) => { if (!ref.current?.contains(e.target as Node)) closeMenu(); };
    const key = (e: KeyboardEvent) => {
      if (e.isComposing || e.key === "Process" || e.key === "Unidentified") return;
      const at = enabled.indexOf(activeRef.current);
      const isUndo = (e.ctrlKey || e.metaKey) && !e.shiftKey && !e.altKey && e.key.toLowerCase() === "z";
      // stopImmediatePropagation: another window listener (the image viewer's, or Ctrl+Z unsend)
      // must not act on the same Escape or Ctrl/Cmd+Z keypress that closes this menu.
      if (e.key === "Escape" || isUndo) {
        e.preventDefault();
        e.stopImmediatePropagation();
        markMenuConsumedKey(e);
        closeMenu();
      } else if (e.key === "ArrowDown" || e.key === "ArrowUp") {
        e.preventDefault(); e.stopPropagation();
        if (!enabled.length) return;
        const n = at < 0 ? (e.key === "ArrowDown" ? 0 : enabled.length - 1) : (at + (e.key === "ArrowDown" ? 1 : enabled.length - 1)) % enabled.length;
        setActive(enabled[n]);
      } else if (e.key === "Home" || e.key === "End") {
        e.preventDefault(); e.stopPropagation();
        if (enabled.length) setActive(enabled[e.key === "Home" ? 0 : enabled.length - 1]);
      } else if (e.key === "Enter" || e.key === " ") {
        const it = m.items[activeRef.current];
        if (it && it !== "sep" && !it.disabled) { e.preventDefault(); e.stopPropagation(); run(it); }
      } else if (!android && e.key !== "Shift" && e.key !== "Control" && e.key !== "Alt" && e.key !== "Meta") {
        markMenuConsumedKey(e);
        closeMenu();
      }
    };
    window.addEventListener("keydown", key, true);
    if (android) {
      return () => {
        window.removeEventListener("keydown", key, true);
      };
    }
    const away = () => closeMenu();
    window.addEventListener("mousedown", down, true);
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
  }, [m, android]);

  if (!m) return null;
  return createPortal(
    <>
    {android && (
      <div
        className="sheet-scrim"
        onContextMenu={(e) => e.preventDefault()}
        onPointerDown={() => { scrimDown.current = true; ignoreScrimClick.current = false; }}
        onPointerUp={() => { if (!scrimDown.current) ignoreScrimClick.current = true; scrimDown.current = false; }}
        onClick={() => { if (ignoreScrimClick.current) { ignoreScrimClick.current = false; return; } closeMenu(); }}
      />
    )}
    <div className={android ? "sheet contact-file-menu" : "pop ctx"} role="menu" ref={ref} onContextMenu={(e) => e.preventDefault()}
      style={android ? undefined : { left: pos?.x ?? m.x, top: pos?.y ?? m.y, visibility: pos ? "visible" : "hidden" }}>
      {m.reactions ? (
        <>
          <div className="ctx-reacts" role="group" aria-label="Quick reactions">
            {m.reactions.emojis.map((emoji) => {
              const mine = m.reactions!.mine.has(emoji);
              return (
                <button
                  key={emoji}
                  type="button"
                  tabIndex={-1}
                  className={"ctx-react" + (mine ? " mine" : "")}
                  disabled={m.reactions!.disabled}
                  aria-pressed={mine}
                  aria-label={(mine ? "Remove " : "React with ") + emoji}
                  title={m.reactions!.title ?? ((mine ? "Remove " : "React with ") + emoji)}
                  onMouseDown={(ev) => ev.preventDefault()}
                  onClick={() => {
                    if (!m.reactions!.disabled) {
                      const fn = m.reactions!.onPick;
                      closeMenu();
                      fn(emoji);
                    }
                  }}
                >
                  {emoji}
                </button>
              );
            })}
            {m.reactions.onMore ? (
              <button
                type="button"
                tabIndex={-1}
                className="ctx-react-more"
                disabled={m.reactions.disabled}
                aria-label="More reactions"
                title={m.reactions.title ?? "More reactions"}
                onMouseDown={(ev) => ev.preventDefault()}
                onClick={(ev) => {
                  if (!m.reactions!.disabled && m.reactions!.onMore) {
                    const r = ev.currentTarget.getBoundingClientRect();
                    const fn = m.reactions!.onMore;
                    closeMenu();
                    fn({ left: r.left, right: r.right, top: r.top, bottom: r.bottom });
                  }
                }}
              >
                <Icon name="add" />
              </button>
            ) : null}
          </div>
          {m.items.length ? <div className="sep" role="separator" /> : null}
        </>
      ) : null}
      {m.items.map((e, i) => (e === "sep"
        ? <div className="sep" role="separator" key={i} />
        : <button key={i} type="button" role={e.checked === undefined ? "menuitem" : "menuitemradio"} aria-checked={e.checked} tabIndex={-1} className={"mi" + (e.bad ? " bad" : "") + (i === active ? " on" : "")}
            aria-disabled={e.disabled || undefined} disabled={e.disabled} title={e.title}
            onMouseDown={(ev) => ev.preventDefault()} onMouseEnter={() => setActive(e.disabled ? -1 : i)}
            onClick={() => { if (!e.disabled) { closeMenu(); e.run(); } }}>
            <Icon name={e.icon} />{e.label}
          </button>))}
    </div>
    </>,
    document.body,
  );
}
