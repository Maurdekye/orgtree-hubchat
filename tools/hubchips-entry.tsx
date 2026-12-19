// Mounted check of a contact's hub chips (@ticket:orgtree/hubchat-collapse-a-contact-s-hub-chips-when-it-i; user
// 2026-12-19 m093c9b4426d8, m72dfb768c8f2): the real ContactRow (Directory, New chat, Forward to and Feed info's
// subscribers all use it) with the real styles, in the Directory's list and the 352 px info panel (desktop) or a
// phone screen (Android), for contacts on 1, 2 and 4 hubs. Driven by tools/hubchips-electron.cjs.
// ?platform=desktop|android
import { createRoot } from "react-dom/client";
import { api, type Contact, type HubStatus } from "../src/api";
import { mockApi } from "../src/lib/mock";
import { ContactRow } from "../src/components/Directory";
import { PlatformCtx } from "../src/components/ui";

type Check = { name: string; ok: boolean; red?: boolean; detail?: unknown };
declare global {
  interface Window {
    hubchipsFixture?: { checks: Check[]; step: (name: string) => Promise<unknown> };
    hubchipsFixtureError?: string;
  }
}
const sleep = (ms: number) => new Promise<void>((r) => setTimeout(r, ms));

const H = ["wss://maurdekye-net.invalid", "wss://primordial-hub.invalid", "wss://star-hub.invalid", "wss://neoja-public.invalid"];
const hub = (url: string, name: string, state = "connected"): HubStatus =>
  ({ url, name, state, error: null, retry_at_ms: null, max_attachment_bytes: 1 << 30, features: ["v2"] }) as HubStatus;
const hubs = [hub(H[0], "maurdekye-net"), hub(H[1], "primordial-hub"), hub(H[2], "star-hub", "offline"), hub(H[3], "Neoja Public Hub")];
const contact = (address: string, name: string, kind: "person" | "org", on: string[], blurb = ""): Contact =>
  ({ address, kind, org_name: kind === "org" ? name : "", username: kind === "org" ? "" : name, blurb, online: true, busy: false,
    last_seen: null, hubs: on, picture: null }) as Contact;
const ONE = contact("maya.111111", "Maya Lin", "person", [H[0]], "Designs things");
const TWO = contact("pat.222222", "Pat Two-Hubs", "person", [H[0], H[1]]);
const FOUR = contact("orgtree.333333", "Orgtree Agents Of Many Hubs", "org", H, "Answers outside mail");
const LONG = contact("maurdekye.444444", "Maurdekye With A Rather Long Display Name", "person", H);
const ROWS = [ONE, TWO, FOUR, LONG];

async function run() {
  const platform = new URLSearchParams(location.search).get("platform") === "android" ? "android" : "desktop";
  Object.assign(api, mockApi, { picture: async () => null, onEvent: async () => () => {} });
  const checks: Check[] = [];
  const check = (name: string, ok: unknown, detail?: unknown, red = false) => { checks.push({ name, ok: !!ok, ...(red ? { red } : {}), ...(ok ? {} : { detail }) }); };
  const opened: string[] = [];
  const picked: string[] = [];
  const rows = (pick: boolean) => ROWS.map((c) => pick
    ? <ContactRow key={c.address} c={c} hubs={hubs} onOpen={(a) => picked.push(a)} pick={{ on: false }} />
    : <ContactRow key={c.address} c={c} hubs={hubs} onOpen={(a) => opened.push(a)} />);
  const page = platform === "desktop" ? (
    <div style={{ display: "flex", gap: 12, alignItems: "flex-start", padding: 8, background: "var(--bg)", minHeight: "100vh" }}>
      <aside className="info" data-where="info" aria-label="Feed info"><div className="info-sec feed-subs"><h4>Subscribers</h4>{rows(false)}</div></aside>
      <div className="modal dir1" data-where="directory" style={{ width: 380, height: "auto" }}><div className="dir-list">{rows(false)}</div></div>
    </div>
  ) : (
    <div className="scr-body" data-where="phone" style={{ background: "var(--bg)", minHeight: "100vh" }}>{rows(false)}<div data-where="forward">{rows(true)}</div></div>
  );
  createRoot(document.getElementById("root")!).render(<PlatformCtx.Provider value={platform}>{page}</PlatformCtx.Provider>);
  await sleep(400);

  const where = (w: string) => document.querySelector<HTMLElement>(`[data-where="${w}"]`)!;
  const rowOf = (w: string, c: Contact) => where(w).querySelectorAll<HTMLElement>(".dir-row")[ROWS.indexOf(c)];
  const box = (e: Element | null | undefined) => e?.getBoundingClientRect() ?? null;
  const meet = (a: DOMRect | null, b: DOMRect | null) => !!a && !!b && a.left < b.right - 0.5 && b.left < a.right - 0.5 && a.top < b.bottom - 0.5 && b.top < a.bottom - 0.5;
  const nameOf = (r: HTMLElement) => r.querySelector<HTMLElement>(".t1 .nm") ?? r.querySelector<HTMLElement>(".t1");
  const chipsOf = (r: HTMLElement) => [...r.querySelectorAll<HTMLElement>(".via .hubchip:not(.more)")].map((e) => e.textContent);
  const moreOf = (r: HTMLElement) => r.querySelector<HTMLElement>(".via .hubchip.more");
  const listed = () => [...document.querySelectorAll<HTMLElement>(".hubs-all li")].map((e) => ({ name: e.querySelector(".hn")?.textContent, stale: e.classList.contains("stale") }));

  const layout = (w: string) => {
    for (const c of ROWS) {
      const r = rowOf(w, c), nm = nameOf(r)!, via = r.querySelector<HTMLElement>(".via");
      const lh = parseFloat(getComputedStyle(nm).lineHeight) || parseFloat(getComputedStyle(nm).fontSize) * 1.3;
      check(`${w}: ${c.username || c.org_name}: the name and the chips don't meet`, !meet(box(nm), box(via)), { name: box(nm)?.toJSON(), via: box(via)?.toJSON() });
      check(`${w}: ${c.username || c.org_name}: the name stays on one line`, nm.getBoundingClientRect().height <= lh * 1.5, { height: nm.getBoundingClientRect().height, lh }, c === LONG || c === FOUR);
    }
    const four = rowOf(w, FOUR);
    check(`${w}: a contact on 4 hubs shows its first chip and +3`, JSON.stringify(chipsOf(four)) === JSON.stringify(["maurdekye-net"]) && moreOf(four)?.textContent === "+3", { chips: chipsOf(four), more: moreOf(four)?.textContent }, true);
    check(`${w}: up to 2 hubs show every chip, no +N`, JSON.stringify(chipsOf(rowOf(w, TWO))) === JSON.stringify(["maurdekye-net", "primordial-hub"]) && !moreOf(rowOf(w, TWO)) && chipsOf(rowOf(w, ONE)).length === 1, { two: chipsOf(rowOf(w, TWO)), one: chipsOf(rowOf(w, ONE)) });
    const first = four.querySelector<HTMLElement>(".via .hubchip:not(.more)"), plus = moreOf(four);
    // rounds 2 and 3 (the lead 2026-12-19 m74478cccbc6a, m7727edd20a7f): names come first. The name takes the room its
    // text needs, the chips what is left; a short row shrinks the chips first, down to six characters of each hub name
    // and the ellipsis (a shorter name in full, "+N" in full); only then does the name end in an ellipsis.
    if (w !== "phone") {
      const cv = document.createElement("canvas").getContext("2d")!;
      const chipText = (ch: HTMLElement) => { const st = getComputedStyle(ch); cv.font = st.font; return { shown: ch.clientWidth - parseFloat(st.paddingLeft) - parseFloat(st.paddingRight), full: cv.measureText(ch.textContent!).width, min: Math.min(cv.measureText([...ch.textContent!].slice(0, 6).join("") + "…").width, cv.measureText(ch.textContent!).width) }; };
      // in full = every clipping part is as wide as its own text: an off-flow clone gives the natural width to the
      // sub-pixel (scrollWidth and clientWidth round, and a 0.03 px shortfall already draws the ellipsis)
      const natural = (x: HTMLElement) => { const k = x.cloneNode(true) as HTMLElement; k.style.cssText = "position:absolute;visibility:hidden;width:auto;min-width:0;max-width:none;flex:none"; x.parentElement!.appendChild(k); const n = k.getBoundingClientRect().width; k.remove(); return n; };
      const inFull = (e: HTMLElement) => [e, ...e.querySelectorAll<HTMLElement>("*")].every((x) => getComputedStyle(x).overflowX === "visible" || natural(x) <= x.getBoundingClientRect().width + 0.02);
      const chips = (c: Contact) => [...rowOf(w, c).querySelectorAll<HTMLElement>(".via .hubchip:not(.more)")];
      const label = (c: Contact) => `${w}: ${c.username || c.org_name}`;
      const fullRow = (c: Contact) => { const nm = nameOf(rowOf(w, c))!; check(`${label(c)}: the name and its chips in full`, inFull(nm) && chips(c).every(inFull), { name: [nm.scrollWidth, nm.clientWidth], chips: chips(c).map(chipText) }); };
      if (w === "info") {
        fullRow(ONE);
        const pnm = nameOf(rowOf(w, TWO))!;
        check(`${label(TWO)}: the name in full`, inFull(pnm), { sw: pnm.scrollWidth, cw: pnm.clientWidth }, true);
        check(`${label(TWO)}: each chip shows at least six characters`, chips(TWO).length === 2 && chips(TWO).every((ch) => { const t = chipText(ch); return t.shown >= t.min - 0.5; }), chips(TWO).map(chipText));
        for (const c of [FOUR, LONG]) {
          const r = rowOf(w, c), nm = nameOf(r)!, t = chipText(chips(c)[0]), plus = moreOf(r)!;
          const tb = r.querySelector<HTMLElement>(".t")!.getBoundingClientRect(), vb = r.querySelector<HTMLElement>(".via")!.getBoundingClientRect();
          // at its minimum: six characters and the ellipsis as the page draws them (measured on a clone: the canvas
          // takes the ellipsis from another font), within one em, the slack of the rest's track (1ch + 1em, the lead
          // 2026-12-19 m8d1138a55eb5)
          const c0 = chips(c)[0], k = document.createElement("span"); k.textContent = [...c0.textContent!].slice(0, 6).join("") + "…"; k.style.cssText = "position:absolute;visibility:hidden;white-space:nowrap"; c0.appendChild(k); const domMin = k.getBoundingClientRect().width; k.remove();
          const em = parseFloat(getComputedStyle(c0).fontSize);
          check(`${label(c)}: the folded first chip stands at its minimum, "+3" in full`, t.shown >= domMin - 0.5 && t.shown - domMin <= em + 0.5 && inFull(plus), { ...t, domMin, em, plus: [plus.scrollWidth, plus.clientWidth] }, true);
          check(`${label(c)}: the name ends in an ellipsis and takes the rest of the row`, nm.scrollWidth > nm.clientWidth && getComputedStyle(nm).textOverflow === "ellipsis" && vb.left - tb.right <= 13, { name: [nm.scrollWidth, nm.clientWidth], gap: vb.left - tb.right });
        }
      } else {
        fullRow(ONE); fullRow(TWO);
      }
      // the lead 2026-12-19 m8d1138a55eb5: CSS keeps a box's first character and clips the ellipsis instead, so the
      // shrinking rest must hold one character and the whole ellipsis, measured in the chip's font on a clone
      const tailHolds = (ch: HTMLElement) => { const hr = ch.querySelector<HTMLElement>(".hr"); if (!hr) return { ok: [...ch.textContent!].length <= 6 }; const k = hr.cloneNode(false) as HTMLElement; k.textContent = [...hr.textContent!][0] + "…"; k.style.cssText = "position:absolute;visibility:hidden;width:auto;min-width:0;max-width:none;overflow:visible"; hr.parentElement!.appendChild(k); const need = k.getBoundingClientRect().width; k.remove(); const box = hr.getBoundingClientRect().width; return { ok: box >= need - 0.02, box, need }; };
      for (const c of ROWS) check(`${label(c)}: a cut chip's rest holds a character and the whole ellipsis`, chips(c).every((ch) => tailHolds(ch).ok), chips(c).map(tailHolds), w === "info" && (c === FOUR || c === LONG));
      for (const c of ROWS) check(`${label(c)}: every chip shows at least six characters`, chips(c).every((ch) => { const t = chipText(ch); return t.shown >= t.min - 0.5; }), chips(c).map(chipText));
    }
    const lnm = nameOf(rowOf(w, LONG))!;
    check(`${w}: a long name ends in an ellipsis`, lnm.scrollWidth > lnm.clientWidth && getComputedStyle(lnm).textOverflow === "ellipsis", { sw: lnm.scrollWidth, cw: lnm.clientWidth });
    check(`${w}: +3 sits on its first chip's line`, !!first && !!plus && Math.abs(first.getBoundingClientRect().top - plus.getBoundingClientRect().top) < 3, { first: box(first)?.toJSON(), plus: box(plus)?.toJSON() }, true);
    const glyph = four.querySelector<HTMLElement>(".t1 .crow-kind"), t = four.querySelector<HTMLElement>(".t");
    check(`${w}: the kind glyph stays visible beside a cut name`, !!glyph && glyph.getBoundingClientRect().width > 0 && glyph.getBoundingClientRect().right <= t!.getBoundingClientRect().right + 0.5, { glyph: box(glyph)?.toJSON(), t: box(t)?.toJSON() });
    const hOne = rowOf(w, ONE).getBoundingClientRect().height, hFour = four.getBoundingClientRect().height;
    check(`${w}: a 4-hub row is no taller than a 1-hub row`, hFour <= hOne + 0.5, { hOne, hFour }, true);
  };

  const steps: Record<string, () => Promise<unknown>> = {
    layout: async () => { for (const w of platform === "desktop" ? ["info", "directory"] : ["phone"]) layout(w); return null; },
    // desktop: the list while +N is hovered or focused; a click on it opens nothing
    hover: async () => {
      const m = moreOf(rowOf("info", FOUR));
      m?.dispatchEvent(new MouseEvent("mouseover", { bubbles: true, relatedTarget: document.body }));
      await sleep(150);
      const l = listed();
      check("desktop: hovering +3 lists all 4 hubs, in order, the one not connected marked", JSON.stringify(l) === JSON.stringify([{ name: "maurdekye-net", stale: false }, { name: "primordial-hub", stale: false }, { name: "star-hub", stale: true }, { name: "Neoja Public Hub", stale: false }]) && !!document.querySelector(".pop.hubs-pop"), l, true);
      return l;
    },
    unhover: async () => {
      const m = moreOf(rowOf("info", FOUR));
      m?.dispatchEvent(new MouseEvent("mouseout", { bubbles: true, relatedTarget: document.body }));
      await sleep(150);
      check("desktop: leaving +3 closes the list", !document.querySelector(".hubs-pop"));
      // the offscreen proof window never holds the OS focus, and Chromium sends no focus events to a page without it:
      // then the check sends the focusin and focusout that a key-driven focus would (recorded as pageFocus)
      const pageFocus = document.hasFocus();
      m?.focus(); if (!pageFocus) m?.dispatchEvent(new FocusEvent("focusin", { bubbles: true })); await sleep(150);
      check("desktop: keyboard focus on +3 shows the list", listed().length === 4, { listed: listed(), pageFocus }, true);
      m?.blur(); if (!pageFocus) m?.dispatchEvent(new FocusEvent("focusout", { bubbles: true })); await sleep(100);
      const before = opened.length;
      m?.click(); await sleep(100);
      m?.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true }));
      await sleep(100);
      check("desktop: a click or Enter on +3 doesn't open the chat", opened.length === before && !!m, { opened }, true);
      m?.blur(); m?.dispatchEvent(new MouseEvent("mouseout", { bubbles: true, relatedTarget: document.body }));
      await sleep(100);
      return null;
    },
    // desktop: for a row at the window's bottom the list opens upward and stays inside the window
    bottom: async () => {
      const aside = where("info"), four = rowOf("info", FOUR);
      aside.style.marginTop = Math.max(0, innerHeight - four.getBoundingClientRect().bottom - 4) + "px";
      await sleep(150);
      const m = moreOf(four);
      m?.dispatchEvent(new MouseEvent("mouseover", { bubbles: true, relatedTarget: document.body }));
      await sleep(200);
      const pop = document.querySelector<HTMLElement>(".hubs-pop")?.getBoundingClientRect();
      check("desktop: for a row at the window's bottom the list lies inside the window", !!pop && pop.top >= 0 && pop.bottom <= innerHeight + 0.5 && pop.left >= 0 && pop.right <= innerWidth + 0.5, { pop: pop?.toJSON(), innerHeight, row: four.getBoundingClientRect().toJSON() }, true);
      return pop?.toJSON() ?? null;
    },
    unbottom: async () => {
      moreOf(rowOf("info", FOUR))?.dispatchEvent(new MouseEvent("mouseout", { bubbles: true, relatedTarget: document.body }));
      where("info").style.marginTop = "";
      await sleep(100);
      return null;
    },
    // Android: Back closes the sheet and stays on the screen
    back: async () => {
      const m = moreOf(rowOf("phone", FOUR)), href = location.href;
      m?.click(); await sleep(250);
      const was = !!document.querySelector(".hubs-sheet");
      history.back(); await sleep(400);
      check("android: Back closes the sheet and stays on the screen", was && !document.querySelector(".hubs-sheet") && location.href === href && !!document.querySelector('[data-where="phone"]'), { was, open: !!document.querySelector(".hubs-sheet"), href: location.href }, true);
      document.querySelector<HTMLElement>(".sheet-scrim")?.click(); await sleep(200);
      return null;
    },
    // Android: a tap on +N opens the list in a sheet; it opens nothing and toggles no Forward to pick
    tap: async () => {
      const m = moreOf(rowOf("phone", FOUR));
      const before = opened.length;
      m?.click(); await sleep(250);
      const l = listed();
      check("android: a tap on +3 lists all 4 hubs in a sheet, the one not connected marked", l.length === 4 && l[2]?.stale === true && !!document.querySelector(".sheet.hubs-sheet"), l, true);
      check("android: the tap doesn't open the chat", opened.length === before && !!m, { opened }, true);
      return l;
    },
    untap: async () => {
      document.querySelector<HTMLElement>(".sheet-scrim")?.click(); await sleep(250);
      check("android: a tap outside closes the sheet", !document.querySelector(".hubs-sheet"));
      const before = picked.length;
      const fm = moreOf(rowOf("forward", FOUR));
      fm?.click(); await sleep(250);
      check("android: in Forward to a tap on +3 doesn't toggle the pick", picked.length === before && !!fm, { picked }, true);
      document.querySelector<HTMLElement>(".sheet-scrim")?.click(); await sleep(250);
      return null;
    },
  };
  window.hubchipsFixture = { checks, step: async (n) => steps[n]() };
}
run().catch((e) => { window.hubchipsFixtureError = String(e?.stack || e); });
