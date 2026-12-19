// The status line of a desktop conversation header gives way in whole parts (chat/DM/thread header, feed header).
import { useLayoutEffect, useState, type RefObject } from "react";

/** A conversation header's status line (the chat header's, and the feed header's: hub chip only) shows whole parts
 *  after the state: the hub chip (whole), then the address (at
 *  least ADDR_MIN wide), each with its separator, or neither; a separator never ends the line (a trailing "•" beside
 *  Contact info, coordinator 2026-10-31). A part that gives way stays measurable (`.n2-off`), so no width depends
 *  on what is shown. */
const ADDR_MIN = 40;
export const gone = (on: boolean) => (on ? "" : " n2-off");
export function useLineParts(line: RefObject<HTMLDivElement | null>, key: string) {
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

/** A thread header's name row: the kind chip gives way before the thread chip (the lead's round 4, 2026-12-19). It is
 *  off when the name at its full width, the kind chip and the thread chip's floor (its flex-basis: its mark and about
 *  six characters with the ellipsis) don't fit the row together; the thread's status goes with it. The rest gives way
 *  by the row's wrap (desktop.css). The thread chip itself is off when the name and its floor don't fit: it would leave
 *  by the wrap there, but a button on the hidden line still takes the focus, and the focus scrolls the row; off, it is
 *  hidden and can't (the lead's follow-up to round 4, 2026-12-19). A part that is off stays measurable (`.n1-off`),
 *  and nothing measured depends on what shows, so the answer follows the width alone. A row without a thread chip
 *  keeps its kind chip. */
export const gone1 = (on: boolean) => (on ? "" : " n1-off");
export function useKindPart(row: RefObject<HTMLDivElement | null>, key: string) {
  const [on, setOn] = useState({ kind: true, thread: true });
  useLayoutEffect(() => {
    const el = row.current; if (!el) return;
    const fit = () => {
      const t = el.querySelector<HTMLElement>(":scope > .tname"), k = el.querySelector<HTMLElement>(":scope > .chip"), n = el.querySelector<HTMLElement>(":scope > .name");
      let kind = true, thread = true;
      if (t && n) {
        const cs = getComputedStyle(el), gap = parseFloat(cs.columnGap) || 0;
        const room = el.clientWidth - (parseFloat(cs.paddingLeft) || 0) - (parseFloat(cs.paddingRight) || 0);
        const floor = Math.min(parseFloat(getComputedStyle(t).flexBasis) || 90, t.scrollWidth);
        thread = n.scrollWidth + gap + floor <= room + 0.5;
        if (k) kind = n.scrollWidth + gap + k.offsetWidth + gap + floor <= room + 0.5;
      }
      setOn((p) => (p.kind === kind && p.thread === thread ? p : { kind, thread }));
    };
    fit();
    if (!window.ResizeObserver) return;
    const ro = new ResizeObserver(fit);
    ro.observe(el);
    return () => ro.disconnect();
  }, [row, key]);
  return on;
}
