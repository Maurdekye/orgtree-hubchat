// Measures a ContactRow without DOM writes or mode feedback loops and picks the hub-chip step (lib/hubchips.ts
// `hubChipsFit`): display names get their full natural width first; chips take only the leftover space, stepping down
// from normal chips -> "+N" (N = total known hubs) -> hidden before the name ever truncates.
import { useLayoutEffect, useState, type RefObject } from "react";
import { hubChipsFit, type ChipHub, type HubChipsMode } from "./hubchips";

const CHIP_FONT_PX = 11;
const CHIP_CHROME_PX = 18; // 8px*2 padding + 1px*2 border (base.css .chip)
const CHIP_GAP_PX = 4; // .dir-row .via gap
const ANDROID_MORE_MIN_PX = 32; // mobile.css .chip.hubchip.more min-width
const R_WRAP_FLOOR_DESKTOP = 80; // keeps multi-word presence ("online · last seen 5 min ago") to 2-3 clean lines
const R_WRAP_FLOOR_ANDROID = 88;

let measureCtx: CanvasRenderingContext2D | null | undefined;
function canvasMeasure(text: string, font: string): number | null {
  if (!text) return 0;
  if (measureCtx === undefined) {
    try {
      measureCtx = document.createElement("canvas").getContext("2d");
    } catch {
      measureCtx = null;
    }
  }
  if (!measureCtx) return null;
  measureCtx.font = font;
  const w = measureCtx.measureText(text).width;
  return Number.isFinite(w) && w > 0 ? w : null;
}

function textWidth(el: HTMLElement): number {
  let w = 0;
  try {
    const rg = document.createRange();
    rg.selectNodeContents(el);
    w = rg.getBoundingClientRect().width;
  } catch { /* fallback below */ }
  if (!w) w = el.scrollWidth || el.offsetWidth;
  return w;
}

function boxWidth(el: HTMLElement | null): number {
  if (!el) return 0;
  return el.getBoundingClientRect().width || el.offsetWidth;
}

export type ContactRowFit = { mode: HubChipsMode; rWrap: boolean };

/** Measures `row` whenever it mounts, changes content (`key`), or resizes, returning the chip mode and whether the
 *  presence column wraps. Every measured input is independent of `mode`, so resizing cannot oscillate. */
export function useHubChipsFit(
  rowRef: RefObject<HTMLDivElement | null>,
  known: readonly ChipHub[],
  platform: "desktop" | "android",
  key: string,
): ContactRowFit {
  const [fit, setFit] = useState<ContactRowFit>(() => ({ mode: known.length ? "normal" : "none", rWrap: false }));

  useLayoutEffect(() => {
    if (!known.length) {
      setFit((p) => (p.mode === "none" && !p.rWrap ? p : { mode: "none", rWrap: false }));
      return;
    }
    const row = rowRef.current;
    if (!row) return;

    const measure = () => {
      const rowW = row.clientWidth;
      if (rowW <= 0) return;

      const cs = getComputedStyle(row);
      const pad = (parseFloat(cs.paddingLeft) || 0) + (parseFloat(cs.paddingRight) || 0);
      const rowGap = parseFloat(cs.columnGap) || 0;
      const t2 = row.querySelector<HTMLElement>(".t2");
      const monoFamily = (t2 ? getComputedStyle(t2).fontFamily : "") || cs.getPropertyValue("--mono").trim() || "monospace";
      const monoFont = `${CHIP_FONT_PX}px ${monoFamily}`;
      const mono = (s: string) => canvasMeasure(s, monoFont) ?? [...s].length * 6.6;
      const ch = mono("0");
      const minMore = platform === "android" ? ANDROID_MORE_MIN_PX : 0;
      const plusW = (n: number) => Math.max(minMore, CHIP_CHROME_PX + mono("+" + n));
      const chipMin = (h: ChipHub) => {
        const chars = [...h.name];
        if (chars.length <= 6) return CHIP_CHROME_PX + mono(h.name);
        return CHIP_CHROME_PX + mono(chars.slice(0, 5).join("")) + ch + CHIP_FONT_PX;
      };

      const normalMinRaw =
        known.length === 1
          ? chipMin(known[0])
          : known.length === 2
            ? Math.max(chipMin(known[0]), chipMin(known[1]))
            : chipMin(known[0]) + CHIP_GAP_PX + plusW(known.length - 1);
      const countMinRaw = plusW(known.length);
      // 1 px headroom keeps subpixel font rounding from ever clipping the display name to an ellipsis while chips show.
      const normalMin = Math.ceil(normalMinRaw + 1);
      const countMin = Math.ceil(countMinRaw + 1);

      const avW = boxWidth(row.querySelector<HTMLElement>(":scope > .av"));
      const pickEl = row.querySelector<HTMLElement>(":scope > .pick-mark");
      const pickW = boxWidth(pickEl);
      const rEl = row.querySelector<HTMLElement>(":scope > .r");
      const rText = rEl?.textContent ?? "";
      const rFont = rEl ? getComputedStyle(rEl).font : "";
      const rNat = rEl && rText ? (rFont ? canvasMeasure(rText, rFont) : null) ?? (rEl.scrollWidth || rEl.offsetWidth) : 0;
      const rFloor = platform === "android" ? R_WRAP_FLOOR_ANDROID : R_WRAP_FLOOR_DESKTOP;
      const rWrap = rNat > rFloor;
      const rReserve = Math.min(rNat, rFloor);

      const t1 = row.querySelector<HTMLElement>(".t1");
      const nm = t1?.querySelector<HTMLElement>(".nm") ?? null;
      const glyph = t1?.querySelector<HTMLElement>(".crow-kind") ?? null;
      const t1Gap = t1 ? parseFloat(getComputedStyle(t1).columnGap) || 0 : 0;
      const glyphW = boxWidth(glyph);
      const nameNeed = Math.ceil((nm ? textWidth(nm) : 0) + (glyphW > 0 ? t1Gap + glyphW : 0) + 1);

      let room: number;
      if (platform === "android") {
        // On Android .via sits inside .t below the address, so chips get .t's width (after avatar, presence, pick-mark).
        const items = 1 + (avW > 0 ? 1 : 0) + (rEl ? 1 : 0) + (pickEl ? 1 : 0);
        const gaps = Math.max(0, items - 1) * rowGap;
        const avail = rowW - pad - avW - pickW - gaps;
        const rActual = Math.min(rNat, Math.max(rReserve, avail - nameNeed));
        room = Math.floor(avail - Math.ceil(rActual));
      } else {
        // On desktop .via shares the horizontal flex row with .t, so reserve the extra flex gap .via occupies too.
        const itemsWithVia = 2 + (avW > 0 ? 1 : 0) + (rEl ? 1 : 0) + (pickEl ? 1 : 0);
        const gapsWithVia = Math.max(0, itemsWithVia - 1) * rowGap;
        room = Math.floor(rowW - pad - avW - pickW - Math.ceil(rReserve) - gapsWithVia - nameNeed);
      }

      const mode = hubChipsFit({ room, count: known.length, normalMin, countMin });
      setFit((p) => (p.mode === mode && p.rWrap === rWrap ? p : { mode, rWrap }));
    };

    measure();
    let live = true;
    const ro = typeof window.ResizeObserver !== "undefined" ? new window.ResizeObserver(measure) : null;
    ro?.observe(row);
    document.fonts?.ready.then(() => { if (live) measure(); }, () => {});
    return () => {
      live = false;
      ro?.disconnect();
    };
  }, [rowRef, known, platform, key]);

  return fit;
}
