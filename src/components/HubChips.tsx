// A contact's hub chips, the one component every contact row uses (Directory, New chat, Forward to, Feed info's
// subscribers): up to two chips, past that the first and a "+N" chip (src/lib/hubchips.ts). On desktop "+N" shows the
// whole list in the app's popover (HubPicker's `pop hubpop`) while hovered or focused; on Android a tap opens it in a
// bottom sheet (HubPicker's HubSheet). A click, tap or key on "+N" never reaches the row (it would open the chat, or
// toggle a Forward to pick). Both are portalled to the body, as CtxMenu and EmojiPicker are; React still bubbles their
// events to the row, so each stops them.
import { useEffect, useRef, useState, type SyntheticEvent } from "react";
import { createPortal } from "react-dom";
import type { HubStatus } from "../api";
import { hubChips, type ChipHub } from "../lib/hubchips";
import { usePlatform } from "./ui";

const chipTitle = (h: ChipHub) => "Reachable through " + h.name + (h.connected ? "" : " (not connected)");

function Chip({ h }: { h: ChipHub }) {
  return <span className={"chip hubchip" + (h.connected ? "" : " stale")} title={chipTitle(h)}><span className="hn">{h.name}</span></span>;
}

function HubList({ all }: { all: ChipHub[] }) {
  return (
    <ul className="hubs-all">
      {all.map((h) => (
        <li key={h.url} className={h.connected ? undefined : "stale"} title={chipTitle(h)}>
          <span className="hn">{h.name}</span>{h.connected ? null : <span className="hs">not connected</span>}
        </li>
      ))}
    </ul>
  );
}

export function HubChips({ urls, hubs }: { urls: readonly string[]; hubs: readonly HubStatus[] }) {
  const platform = usePlatform();
  const { shown, more } = hubChips(urls, hubs);
  const [open, setOpen] = useState(false);
  const [pos, setPos] = useState({ x: 0, y: 0 });
  const btn = useRef<HTMLButtonElement>(null);
  const all = [...shown, ...more];
  const android = platform === "android";

  const show = () => {
    const r = btn.current?.getBoundingClientRect();
    if (r) setPos({ x: Math.max(8, Math.min(r.left, window.innerWidth - 328)), y: r.bottom + 6 });
    setOpen(true);
  };
  useEffect(() => {
    if (!open) return;
    const key = (e: KeyboardEvent) => { if (e.key === "Escape") { e.stopPropagation(); setOpen(false); } };
    window.addEventListener("keydown", key, true);
    return () => window.removeEventListener("keydown", key, true);
  }, [open]);

  const stop = (e: SyntheticEvent) => e.stopPropagation();
  const label = "Reachable through " + all.length + " hubs: " + all.map((h) => h.name + (h.connected ? "" : " (not connected)")).join(", ");
  return (
    <>
      {shown.map((h) => <Chip key={h.url} h={h} />)}
      {more.length ? (
        <button ref={btn} type="button" className={"chip hubchip more" + (open ? " on" : "")} aria-label={label} aria-haspopup="dialog" aria-expanded={open}
          onClick={(e) => { e.stopPropagation(); if (android) setOpen((o) => !o); else if (!open) show(); }}
          onKeyDown={stop} onContextMenu={stop}
          onMouseEnter={android ? undefined : show} onMouseLeave={android ? undefined : () => setOpen(false)}
          onFocus={android ? undefined : show} onBlur={android ? undefined : () => setOpen(false)}>
          +{more.length}
        </button>
      ) : null}
      {open && more.length ? createPortal(android ? (
        <>
          <div className="sheet-scrim" onClick={(e) => { e.stopPropagation(); setOpen(false); }} />
          <div className="sheet hubs-sheet" role="dialog" aria-label="Reachable through" onClick={stop}>
            <div className="grip" />
            <h4>Reachable through</h4>
            <HubList all={all} />
          </div>
        </>
      ) : (
        <div className="pop hubpop hubs-pop" role="tooltip" style={{ left: pos.x, top: pos.y }} onClick={stop}>
          <div className="pop-h">Reachable through</div>
          <HubList all={all} />
        </div>
      ), document.body) : null}
    </>
  );
}
