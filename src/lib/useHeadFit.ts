// Measures a desktop conversation header and gives its step (the rule: lib/headfit.ts).
import { useLayoutEffect, useState, type RefObject } from "react";
import { headFit, type HeadFit } from "./headfit";

/** Measures the header `head` whenever it resizes (`key`: what changes its parts) and gives its step. */
export function useHeadFit(head: RefObject<HTMLElement | null>, key: string): HeadFit {
  const [step, setStep] = useState<HeadFit>(0);
  useLayoutEffect(() => {
    const el = head.current; if (!el) return;
    const fit = () => {
      // read every part at its own width: while the row overflows (the info panel just opened) flex squeezes the
      // avatar and the buttons, and their squeezed widths gave a step too small for the width (the lead's round 2)
      el.classList.add("head-measuring");
      const cs = getComputedStyle(el);
      const lbl = el.querySelector<HTMLElement>(":scope > .head-lbl"), t = lbl?.querySelector<HTMLElement>(".head-lbl-t");
      const tW = t ? t.offsetWidth + (parseFloat(getComputedStyle(lbl!).columnGap) || 0) : 0;
      const off = !!t?.classList.contains("head-off");
      const next = headFit({
        room: el.clientWidth,
        pad: (parseFloat(cs.paddingLeft) || 0) + (parseFloat(cs.paddingRight) || 0),
        gap: parseFloat(cs.columnGap) || 0,
        avatar: el.querySelector<HTMLElement>(":scope > .conv-av")?.offsetWidth ?? 0,
        buttons: [...el.querySelectorAll<HTMLElement>(":scope > button")].filter((b) => b !== lbl).map((b) => b.offsetWidth),
        label: lbl ? lbl.offsetWidth + (off ? tW : 0) : 0,
      });
      el.classList.remove("head-measuring");
      setStep((p) => (p === next ? p : next));
    };
    fit();
    if (!window.ResizeObserver) return;
    const ro = new ResizeObserver(fit);
    ro.observe(el);
    return () => ro.disconnect();
  }, [head, key]);
  return step;
}
