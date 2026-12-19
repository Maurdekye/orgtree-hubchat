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
