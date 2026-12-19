// A contact's hub chips, the one component every contact row uses (Directory, New chat, Forward to, Feed info's
// subscribers): up to two chips, past that the first and a "+N" chip (src/lib/hubchips.ts). On desktop "+N" shows the
// whole list in the app's popover (HubPicker's `pop hubpop`) while hovered or focused; on Android a tap opens it in a
// bottom sheet (HubPicker's HubSheet). A click, tap or key on "+N" never reaches the row (it would open the chat, or
// toggle a Forward to pick). Both are portalled to the body, as CtxMenu and EmojiPicker are; React still bubbles their
// events to the row, so each stops them.
import { useEffect, useLayoutEffect, useRef, useState, type SyntheticEvent } from "react";
import { createPortal } from "react-dom";
import type { HubStatus } from "../api";
import { hubChips, type ChipHub, type HubChipsMode } from "../lib/hubchips";
import { useBackCloses } from "./HubHelp";
import { usePlatform } from "./ui";

const chipTitle = (h: ChipHub) => "Reachable through " + h.name + (h.connected ? "" : " (not connected)");

// The chip's text in two parts: the first five characters never shrink, the rest shrinks to its sixth character and the
// ellipsis (CSS keeps a box's first character and clips the ellipsis instead, so the rest starts at the sixth). A short
// row cuts a chip to "riverb…" and no further (the lead 2026-12-19 m7727edd20a7f, m8d1138a55eb5); a name of six
// characters or fewer is one part, always in full.
function Chip({ h }: { h: ChipHub }) {
  const cs = [...h.name], cut = cs.length > 6, head = cut ? cs.slice(0, 5).join("") : h.name, tail = cut ? cs.slice(5).join("") : "";
  return (
    <span className={"chip hubchip" + (h.connected ? "" : " stale")} title={chipTitle(h)}>
      <span className={"hn" + (tail ? " split" : "")}><span className="h6">{head}</span>{tail ? <span className="hr">{tail}</span> : null}</span>
    </span>
  );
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

export function HubChips({ urls, hubs, mode = "normal" }: { urls: readonly string[]; hubs: readonly HubStatus[]; mode?: HubChipsMode }) {
  const platform = usePlatform();
  const { shown, more } = hubChips(urls, hubs, mode);
  const [open, setOpen] = useState(false);
  const [pos, setPos] = useState({ x: 0, y: 0 });
  const btn = useRef<HTMLButtonElement>(null);
  const popRef = useRef<HTMLDivElement>(null);
  const all = [...shown, ...more];
  const android = platform === "android";

  useEffect(() => { setOpen(false); }, [mode]);

  const show = () => {
    const r = btn.current?.getBoundingClientRect();
    if (r) setPos({ x: Math.max(8, Math.min(r.left, window.innerWidth - 328)), y: r.bottom + 6 });
    setOpen(true);
  };
  // the list opens below "+N"; when that would leave the window (a row near its bottom) it opens above
  useLayoutEffect(() => {
    if (!open || android) return;
    const r = btn.current?.getBoundingClientRect(), p = popRef.current?.getBoundingClientRect();
    if (!r || !p || p.bottom <= window.innerHeight - 8) return;
    const y = Math.max(8, r.top - 6 - p.height);
    if (y !== pos.y) setPos({ x: pos.x, y });
  }, [open, android, pos]);
  // Android's Back closes the sheet, as the app's other sheets do
  useBackCloses(open && android, () => setOpen(false));
  useEffect(() => {
    if (!open) return;
    const key = (e: KeyboardEvent) => { if (e.key === "Escape") { e.stopPropagation(); setOpen(false); } };
    window.addEventListener("keydown", key, true);
    return () => window.removeEventListener("keydown", key, true);
  }, [open]);

  if (!all.length) return null;
  const stop = (e: SyntheticEvent) => e.stopPropagation();
  const label = "Reachable through " + all.length + (all.length === 1 ? " hub: " : " hubs: ") + all.map((h) => h.name + (h.connected ? "" : " (not connected)")).join(", ");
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
        <div ref={popRef} className="pop hubpop hubs-pop" role="tooltip" style={{ left: pos.x, top: pos.y }} onClick={stop}>
          <div className="pop-h">Reachable through</div>
          <HubList all={all} />
        </div>
      ), document.body) : null}
    </>
  );
}
