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

const H = ["wss://riverbend-net.invalid", "wss://meadowlark-hub.invalid", "wss://pine-hub.invalid", "wss://aspen-public.invalid"];
const hub = (url: string, name: string, state = "connected"): HubStatus =>
  ({ url, name, state, error: null, retry_at_ms: null, max_attachment_bytes: 1 << 30, features: ["v2", "last_active"] }) as HubStatus;
const hubs = [hub(H[0], "riverbend-net"), hub(H[1], "meadowlark-hub"), hub(H[2], "pine-hub", "offline"), hub(H[3], "Aspen Public Hub")];
const now = Date.now();
const contact = (address: string, name: string, kind: "person" | "org", on: string[], blurb = "", extra: Partial<Contact> = {}): Contact =>
  ({ address, kind, org_name: kind === "org" ? name : "", username: kind === "org" ? "" : name, blurb, online: true, busy: false,
    active: false, active_at: null, active_hub: H[0], last_seen: null, hubs: on, picture: null, ...extra }) as Contact;
const ONE = contact("maya.111111", "Maya Lin", "person", [H[0]], "Designs things");
const TWO = contact("pat.222222", "Pat Two-Hubs", "person", [H[0], H[1]]);
const FOUR = contact("orgtree.333333", "Orgtree Agents Of Many Hubs", "org", H, "Answers outside mail");
const LONG = contact("riverbend.444444", "Riverbend With A Rather Long Display Name", "person", H);
const SHORT1 = contact("aldervale.555555", "Aldervale", "org", [H[0]], "", { active_at: new Date(now - 5 * 3600_000).toISOString() });
const SHORT4 = contact("northstar.666666", "Northstar", "org", H, "", { active_at: new Date(now - 5 * 60_000).toISOString() });
const FIT4 = contact("sam.777777", "Sam", "person", H);
const ROWS = [ONE, TWO, FOUR, LONG, SHORT1, SHORT4, FIT4];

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
    const fit4 = rowOf(w, FIT4);
    check(`${w}: a 4-hub contact with room shows its first chip and +3`, JSON.stringify(chipsOf(fit4)) === JSON.stringify(["riverbend-net"]) && moreOf(fit4)?.textContent === "+3", { chips: chipsOf(fit4), more: moreOf(fit4)?.textContent }, true);
    check(`${w}: up to 2 hubs show every chip, no +N`, JSON.stringify(chipsOf(rowOf(w, TWO))) === JSON.stringify(["riverbend-net", "meadowlark-hub"]) && !moreOf(rowOf(w, TWO)) && chipsOf(rowOf(w, ONE)).length === 1, { two: chipsOf(rowOf(w, TWO)), one: chipsOf(rowOf(w, ONE)) });
    const first = fit4.querySelector<HTMLElement>(".via .hubchip:not(.more)"), plus = moreOf(fit4);
    // in full = every clipping part is as wide as its own text: an off-flow clone gives the natural width to the
    // sub-pixel (scrollWidth and clientWidth round, and a 0.03 px shortfall already draws the ellipsis)
    const natural = (x: HTMLElement) => { const k = x.cloneNode(true) as HTMLElement; k.style.cssText = "position:absolute;visibility:hidden;width:auto;min-width:0;max-width:none;flex:none;white-space:nowrap"; x.parentElement!.appendChild(k); const n = k.getBoundingClientRect().width; k.remove(); return n; };
    const inFull = (e: HTMLElement) => [e, ...e.querySelectorAll<HTMLElement>("*")].every((x) => getComputedStyle(x).overflowX === "visible" || natural(x) <= x.getBoundingClientRect().width + 0.02);
    const chips = (c: Contact) => [...rowOf(w, c).querySelectorAll<HTMLElement>(".via .hubchip:not(.more)")];
    const label = (c: Contact) => `${w}: ${c.username || c.org_name}`;
    // names win over chips (user 2026-12-19 19:06Z): display names get full natural width first; chips take only
    // leftover space, collapsing to "+N" (N = total hubs) and then hiding completely before the name truncates.
    if (w !== "phone") {
      const cv = document.createElement("canvas").getContext("2d")!;
      const chipText = (ch: HTMLElement) => { const st = getComputedStyle(ch); cv.font = st.font; return { shown: ch.clientWidth - parseFloat(st.paddingLeft) - parseFloat(st.paddingRight), full: cv.measureText(ch.textContent!).width, min: Math.min(cv.measureText([...ch.textContent!].slice(0, 6).join("") + "…").width, cv.measureText(ch.textContent!).width) }; };
      const fullRow = (c: Contact) => { const nm = nameOf(rowOf(w, c))!; check(`${label(c)}: the name and its chips in full`, inFull(nm) && chips(c).every(inFull), { name: [nm.scrollWidth, nm.clientWidth], chips: chips(c).map(chipText) }); };
      if (w === "info") {
        fullRow(ONE);
        const pnm = nameOf(rowOf(w, TWO))!;
        check(`${label(TWO)}: the name in full`, inFull(pnm), { sw: pnm.scrollWidth, cw: pnm.clientWidth }, true);
        check(`${label(TWO)}: each chip shows at least six characters`, chips(TWO).length === 2 && chips(TWO).every((ch) => { const t = chipText(ch); return t.shown >= t.min - 0.5; }), chips(TWO).map(chipText));
      } else {
        fullRow(ONE); fullRow(TWO);
      }
      // 9-char names beside "online · last seen ..." in narrow rows: full name wins, chips collapse to +1 / +4 (or hidden)
      const s1Row = rowOf(w, SHORT1), s1Nm = nameOf(s1Row)!;
      check(`${label(SHORT1)}: 9-char 1-hub name stays in full`, inFull(s1Nm), { sw: s1Nm.scrollWidth, cw: s1Nm.clientWidth }, true);
      const s4Row = rowOf(w, SHORT4), s4Nm = nameOf(s4Row)!, s4More = moreOf(s4Row);
      check(`${label(SHORT4)}: 9-char 4-hub name stays in full with chips collapsed to +4`, inFull(s4Nm) && chips(SHORT4).length === 0 && s4More?.textContent === "+4" && inFull(s4More), { name: [s4Nm.scrollWidth, s4Nm.clientWidth], chips: chipsOf(s4Row), more: s4More?.textContent }, true);
      // Long names with 4 hubs: chips hide completely (.via removed from flow) so the name takes the full no-chips width
      for (const c of [FOUR, LONG]) {
        const r = rowOf(w, c), nm = nameOf(r)!;
        const tb = r.querySelector<HTMLElement>(".t")!.getBoundingClientRect(), rb = r.querySelector<HTMLElement>(".r")!.getBoundingClientRect();
        check(`${label(c)}: chips hide completely before the name shortens`, !r.querySelector(".via") && chips(c).length === 0 && !moreOf(r), { via: !!r.querySelector(".via"), chips: chipsOf(r), more: moreOf(r)?.textContent }, true);
        const fitsOrEllipsis = c === FOUR && w === "directory" ? inFull(nm) : nm.scrollWidth > nm.clientWidth && getComputedStyle(nm).textOverflow === "ellipsis";
        check(`${label(c)}: the name takes the full no-chips row space (whole if it fits, else ending in an ellipsis)`, fitsOrEllipsis && rb.left - tb.right <= 13, { name: [nm.scrollWidth, nm.clientWidth], gap: rb.left - tb.right });
      }
      // Whenever any chip is shown, its name is never cut and every shown chip keeps >= 6 chars + whole ellipsis
      const tailHolds = (ch: HTMLElement) => { const hr = ch.querySelector<HTMLElement>(".hr"); if (!hr) return { ok: [...ch.textContent!].length <= 6 }; const k = hr.cloneNode(false) as HTMLElement; k.textContent = [...hr.textContent!][0] + "…"; k.style.cssText = "position:absolute;visibility:hidden;width:auto;min-width:0;max-width:none;overflow:visible"; hr.parentElement!.appendChild(k); const need = k.getBoundingClientRect().width; k.remove(); const box = hr.getBoundingClientRect().width; return { ok: box >= need - 0.02, box, need }; };
      for (const c of ROWS) check(`${label(c)}: a cut chip's rest holds a character and the whole ellipsis`, chips(c).every((ch) => tailHolds(ch).ok), chips(c).map(tailHolds));
      for (const c of ROWS) check(`${label(c)}: every shown chip shows at least six characters`, chips(c).every((ch) => { const t = chipText(ch); return t.shown >= t.min - 0.5; }), chips(c).map(chipText));
      for (const c of ROWS) {
        const r = rowOf(w, c), nm = nameOf(r)!;
        if (r.querySelector(".via")) check(`${label(c)}: name is never truncated while chips are shown`, inFull(nm), { sw: nm.scrollWidth, cw: nm.clientWidth }, true);
      }
    } else {
      // Android: 9-char names stay full even at 320 px, and narrow 4-hub row collapses cleanly to +4 without wrapping
      const s1Nm = nameOf(rowOf(w, SHORT1))!, s4Row = rowOf(w, SHORT4), s4Nm = nameOf(s4Row)!, s4More = moreOf(s4Row);
      check(`${label(SHORT1)}: 9-char 1-hub name stays in full`, inFull(s1Nm), { sw: s1Nm.scrollWidth, cw: s1Nm.clientWidth }, true);
      check(`${label(SHORT4)}: 9-char 4-hub name stays in full with +4 on one line`, inFull(s4Nm) && chips(SHORT4).length === 0 && s4More?.textContent === "+4", { name: [s4Nm.scrollWidth, s4Nm.clientWidth], chips: chipsOf(s4Row), more: s4More?.textContent }, true);
    }
    const lnm = nameOf(rowOf(w, LONG))!;
    check(`${w}: a long name ends in an ellipsis`, lnm.scrollWidth > lnm.clientWidth && getComputedStyle(lnm).textOverflow === "ellipsis", { sw: lnm.scrollWidth, cw: lnm.clientWidth });
    check(`${w}: +3 sits on its first chip's line`, !!first && !!plus && Math.abs(first.getBoundingClientRect().top - plus.getBoundingClientRect().top) < 3, { first: box(first)?.toJSON(), plus: box(plus)?.toJSON() }, true);
    const four = rowOf(w, FOUR);
    const glyph = four.querySelector<HTMLElement>(".t1 .crow-kind"), t = four.querySelector<HTMLElement>(".t");
    check(`${w}: the kind glyph stays visible beside a cut name`, !!glyph && glyph.getBoundingClientRect().width > 0 && glyph.getBoundingClientRect().right <= t!.getBoundingClientRect().right + 0.5, { glyph: box(glyph)?.toJSON(), t: box(t)?.toJSON() });
    const hOne = rowOf(w, ONE).getBoundingClientRect().height, hFit4 = fit4.getBoundingClientRect().height;
    check(`${w}: a 4-hub row is no taller than a 1-hub row`, hFit4 <= hOne + 0.5, { hOne, hFit4 }, true);
  };

  const steps: Record<string, () => Promise<unknown>> = {
    layout: async () => { for (const w of platform === "desktop" ? ["info", "directory"] : ["phone"]) layout(w); return null; },
    // desktop: the list while +N (+4 on collapsed 9-char 4-hub row) is hovered or focused; a click on it opens nothing
    hover: async () => {
      const m = moreOf(rowOf("info", SHORT4));
      m?.dispatchEvent(new MouseEvent("mouseover", { bubbles: true, relatedTarget: document.body }));
      await sleep(150);
      const l = listed();
      check("desktop: hovering +4 lists all 4 hubs, in order, the one not connected marked", JSON.stringify(l) === JSON.stringify([{ name: "riverbend-net", stale: false }, { name: "meadowlark-hub", stale: false }, { name: "pine-hub", stale: true }, { name: "Aspen Public Hub", stale: false }]) && !!document.querySelector(".pop.hubs-pop"), l, true);
      return l;
    },
    unhover: async () => {
      const m = moreOf(rowOf("info", SHORT4));
      m?.dispatchEvent(new MouseEvent("mouseout", { bubbles: true, relatedTarget: document.body }));
      await sleep(150);
      check("desktop: leaving +4 closes the list", !document.querySelector(".hubs-pop"));
      // the offscreen proof window never holds the OS focus, and Chromium sends no focus events to a page without it:
      // then the check sends the focusin and focusout that a key-driven focus would (recorded as pageFocus)
      const pageFocus = document.hasFocus();
      m?.focus(); if (!pageFocus) m?.dispatchEvent(new FocusEvent("focusin", { bubbles: true })); await sleep(150);
      check("desktop: keyboard focus on +4 shows the list", listed().length === 4, { listed: listed(), pageFocus }, true);
      m?.blur(); if (!pageFocus) m?.dispatchEvent(new FocusEvent("focusout", { bubbles: true })); await sleep(100);
      const before = opened.length;
      m?.click(); await sleep(100);
      m?.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true }));
      await sleep(100);
      check("desktop: a click or Enter on +4 doesn't open the chat", opened.length === before && !!m, { opened }, true);
      m?.blur(); m?.dispatchEvent(new MouseEvent("mouseout", { bubbles: true, relatedTarget: document.body }));
      await sleep(100);
      return null;
    },
    // desktop: for a row at the window's bottom the list opens upward and stays inside the window
    bottom: async () => {
      const aside = where("info"), row = rowOf("info", SHORT4);
      aside.style.marginTop = Math.max(0, innerHeight - row.getBoundingClientRect().bottom - 4) + "px";
      await sleep(150);
      const m = moreOf(row);
      m?.dispatchEvent(new MouseEvent("mouseover", { bubbles: true, relatedTarget: document.body }));
      await sleep(200);
      const pop = document.querySelector<HTMLElement>(".hubs-pop")?.getBoundingClientRect();
      check("desktop: for a row at the window's bottom the list lies inside the window", !!pop && pop.top >= 0 && pop.bottom <= innerHeight + 0.5 && pop.left >= 0 && pop.right <= innerWidth + 0.5, { pop: pop?.toJSON(), innerHeight, row: row.getBoundingClientRect().toJSON() }, true);
      return pop?.toJSON() ?? null;
    },
    unbottom: async () => {
      moreOf(rowOf("info", SHORT4))?.dispatchEvent(new MouseEvent("mouseout", { bubbles: true, relatedTarget: document.body }));
      where("info").style.marginTop = "";
      await sleep(100);
      return null;
    },
    // Android: Back closes the sheet and stays on the screen
    back: async () => {
      const m = moreOf(rowOf("phone", SHORT4)), href = location.href;
      m?.click(); await sleep(250);
      const was = !!document.querySelector(".hubs-sheet");
      history.back(); await sleep(400);
      check("android: Back closes the sheet and stays on the screen", was && !document.querySelector(".hubs-sheet") && location.href === href && !!document.querySelector('[data-where="phone"]'), { was, open: !!document.querySelector(".hubs-sheet"), href: location.href }, true);
      document.querySelector<HTMLElement>(".sheet-scrim")?.click(); await sleep(200);
      return null;
    },
    // Android: a tap on +N opens the list in a sheet; it opens nothing and toggles no Forward to pick
    tap: async () => {
      const m = moreOf(rowOf("phone", SHORT4));
      const before = opened.length;
      m?.click(); await sleep(250);
      const l = listed();
      check("android: a tap on +4 lists all 4 hubs in a sheet, the one not connected marked", l.length === 4 && l[2]?.stale === true && !!document.querySelector(".sheet.hubs-sheet"), l, true);
      check("android: the tap doesn't open the chat", opened.length === before && !!m, { opened }, true);
      return l;
    },
    untap: async () => {
      document.querySelector<HTMLElement>(".sheet-scrim")?.click(); await sleep(250);
      check("android: a tap outside closes the sheet", !document.querySelector(".hubs-sheet"));
      const before = picked.length;
      const fm = moreOf(rowOf("forward", SHORT4));
      fm?.click(); await sleep(250);
      check("android: in Forward to a tap on +4 doesn't toggle the pick", picked.length === before && !!fm, { picked }, true);
      document.querySelector<HTMLElement>(".sheet-scrim")?.click(); await sleep(250);
      return null;
    },
  };
  window.hubchipsFixture = { checks, step: async (n) => steps[n]() };
}
run().catch((e) => { window.hubchipsFixtureError = String(e?.stack || e); });
