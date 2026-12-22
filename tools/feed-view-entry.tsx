// Mounted App on the browser mock's feeds (src/lib/mockFeeds.ts): the open feed of Feeds B3 (design 5.3, mockup sections
// 3 and 7). The header and its Subscribe button, the posts of many senders, the "since" line, the unread divider loading
// under itself while the reader's place stays, the up jump landing on each unread block's oldest post, and the dashed
// line over skipped read posts. Synthetic data only: no hub, network or real clipboard. ?platform=desktop|android
import { createRoot, type Root } from "react-dom/client";
import { flushSync } from "react-dom";
import { Icon } from "../src/lib/icons";
import { useToasts } from "../src/lib/toast";
import { useEffect } from "react";
import App from "../src/App";
import { api } from "../src/api";
import { mockApi } from "../src/lib/mock";
import { feedKey } from "../src/lib/feedkey";
import { MOCK_FEEDS_HUB_ID } from "../src/lib/mockFeeds";

type Check = { name: string; ok: boolean; detail?: unknown };
declare global {
  interface Window {
    feedFixture?: { checks: Check[]; platform: string; head: () => unknown; step: (name: string) => Promise<unknown> };
    feedFixtureError?: string;
  }
}
const sleep = (ms: number) => new Promise<void>((r) => setTimeout(r, ms));
const frame = () => new Promise<void>((r) => requestAnimationFrame(() => r()));
const until = async (f: () => boolean, ms: number) => { const t = performance.now(); while (performance.now() - t < ms) { if (f()) return true; await sleep(25); } return f(); };
const settle = async () => { for (let i = 0; i < 4; i++) await frame(); await sleep(400); };

async function run() {
  const platform = new URLSearchParams(location.search).get("platform") === "android" ? "android" : "desktop";
  const checks: Check[] = [];
  const check = (name: string, ok: unknown, detail?: unknown) => { checks.push({ name, ok: !!ok, ...(ok ? {} : { detail }) }); };
  let pending: string | null = null, pendingLink: string | null = null;
  // every listener of the core's events (the store's, and B2's FeedMention since 48b8d31), so a step can deliver a
  // core event (a post, a reaction) as the core would: to each of them
  type Ev = Parameters<Parameters<typeof api.onEvent>[0]>[0];
  const listeners: ((e: Ev) => void)[] = [];
  let deliver: ((e: Ev) => void) | null = null;
  Object.assign(api, mockApi, {
    takePendingChat: async () => { const p = pending; pending = null; return p; },
    takePendingLink: async () => { const l = pendingLink; pendingLink = null; return l; },
    onEvent: async (f: Parameters<typeof api.onEvent>[0]) => { listeners.push(f); deliver = (e) => listeners.forEach((l) => l(e)); return mockApi.onEvent(f); },
  });
  // an offscreen window never takes focus: the page reads as a window in front, being read (as long-chat-entry does);
  // feed-open-reading takes it away and gives it back
  if (platform === "desktop") document.hasFocus = () => true;
  localStorage.clear(); sessionStorage.clear();
  const me = (await api.state()).me?.address ?? "";
  let root: Root = createRoot(document.getElementById("root")!);
  root.render(<App />);
  await sleep(400);

  const key = (slug: string) => feedKey(MOCK_FEEDS_HUB_ID, slug);
  const view = () => document.querySelector<HTMLElement>(".feed-view");
  const tl = () => view()?.querySelector<HTMLElement>(".timeline") ?? null;
  const text = (sel: string) => view()?.querySelector<HTMLElement>(sel)?.textContent?.trim() ?? null;
  // a feed opens the way a tapped notification's chat does: Android through takePendingChat, desktop through the view
  // a refresh restores (the list's rows are B2's and not on this branch)
  const open = async (slug: string) => {
    const k = key(slug);
    if (platform === "android") { pending = k; window.dispatchEvent(new Event("hc-pending")); }
    else {
      sessionStorage.setItem("hubchat.refresh-state", JSON.stringify({ [JSON.stringify(["desktop", me, undefined])]: { chat: k, filter: "all", q: "" } }));
      root.unmount(); root = createRoot(document.getElementById("root")!); root.render(<App />);
    }
    await until(() => view()?.dataset.feed === k && !!view()?.querySelector(".msg"), 4000);
    await settle();
  };
  const place = (id: string) => {
    const el = document.getElementById("m-" + id), t = tl();
    if (!el || !t) return { missing: true, top: NaN, shown: false };
    const r = el.getBoundingClientRect(), v = t.getBoundingClientRect();
    return { missing: false, top: Math.round(r.top - v.top), shown: r.bottom > v.top && r.top < v.bottom };
  };
  const divider = () => { const d = view()?.querySelector<HTMLElement>(".feed-divider"); return d ? Number(d.dataset.unreadBehind) : 0; };
  const upJump = () => view()?.querySelector<HTMLElement>(".jump.up") ?? null;
  // the feed's info: the header's info button on desktop, the header itself on Android; closed again as it opened
  const openInfo = async () => {
    if (!document.querySelector(".feed-info")) (platform === "android" ? view()?.querySelector<HTMLElement>(".appbar .who") : view()?.querySelector<HTMLElement>('.conv-head [aria-label="Feed info"]'))?.click();
    await until(() => !!document.querySelector(".feed-info"), 3000);
  };
  // the chat list: always beside the chat on desktop; Android goes back to it
  const toList = async () => {
    if (platform !== "android") return;
    for (let i = 0; i < 4 && !document.querySelector(".fab"); i++) { document.querySelector<HTMLElement>('.appbar [aria-label="Back"]')?.click(); await settle(); }
  };
  const badColour = () => {
    const t = document.createElement("span"); t.style.color = "var(--bad)"; document.body.appendChild(t);
    const c = getComputedStyle(t).color; t.remove(); return c;
  };
  const lookInfo = async (listed: boolean) => {
    await openInfo();
    if (listed) await until(() => !!document.querySelector(".feed-info .feed-subs .nc-row"), 3000);
    await settle();
    const tag = listed ? "info look" : "info look, a feed not created yet";
    const btns = [...document.querySelectorAll<HTMLElement>(".feed-info .feed-acts button")];
    const rects = btns.map((b) => { const r = b.getBoundingClientRect(); return { t: b.textContent, l: Math.round(r.left), r: Math.round(r.right), top: Math.round(r.top), b: Math.round(r.bottom) }; });
    const remove = btns.find((b) => b.textContent === "Remove from list");
    const bad = badColour(), removeColour = remove ? getComputedStyle(remove).color : null;
    const width = window.innerWidth;
    const out = { width, rects, bad, removeColour, labels: rects.map((r) => r.t) };
    const wanted = listed ? ["Copy link", "Copy mention", "Remove from list"] : ["Copy link", "Copy mention"];
    if (platform === "android") {
      const quick = btns.length > 0 && btns.every((b) => !!b.parentElement?.classList.contains("quick"));
      const apart = rects.every((x, i) => i === 0 || x.l >= rects[i - 1].r + 1) && rects.every((x) => x.l >= 0 && x.r <= width) && rects.every((x) => x.top === rects[0].top);
      check(tag + ": Android: the actions are the contact info screen's quick buttons, in one row, apart and inside the screen", quick && apart && JSON.stringify(out.labels) === JSON.stringify(wanted), out);
      if (listed) {
        const parts = { hero: !!document.querySelector(".feed-info .hero"), secH: document.querySelectorAll(".feed-info .sec-h").length, li: document.querySelectorAll(".feed-info .li").length, desktopParts: document.querySelectorAll(".feed-info .info-sec, .feed-info .info-hero, .feed-info .addrbox").length };
        check(tag + ": Android: the screen is built from the contact info screen's parts (hero, section headers, list rows), none of the desktop panel's", parts.hero && parts.secH >= 4 && parts.li >= 2 && parts.desktopParts === 0, parts);
        check(tag + ": Android: Remove from list is marked as the destructive one (the --bad colour)", !!remove && removeColour === bad, out);
      }
    } else {
      const rows = rects.every((x, i) => i === 0 || x.top >= rects[i - 1].b + 1) && rects.every((x) => x.l === rects[0].l);
      check(tag + ": desktop: one action per row, left edges equal, no two touching", rects.length === wanted.length && rows && JSON.stringify(out.labels) === JSON.stringify(wanted), out);
      if (listed) {
        const sec = remove?.closest(".info-sec");
        const alone = !!sec && sec.querySelectorAll("button").length === 1 && !sec.nextElementSibling;
        check(tag + ": desktop: Remove from list sits alone in the last section in the danger colour, as Block does", alone && removeColour === bad && !!remove?.classList.contains("danger"), { ...out, alone });
      }
    }
    return out;
  };
  // the open conversation's header beside its info panel: whether its parts show, and whether it fits
  const MAYA_DM = "maya.e71f2b";
  // the thread header's widths with Contact info open (measured by the runner's sweep-thread)
  const W_THREAD_FITS = 1300, W_THREAD_SHORT = 1260, W_THREAD_KINDOFF = 1200, W_THREAD_GONE = 1100;
  const openChat = async (peer: string) => {
    sessionStorage.setItem("hubchat.refresh-state", JSON.stringify({ [JSON.stringify(["desktop", me, undefined])]: { chat: peer, filter: "all", q: "" } }));
    root.unmount(); root = createRoot(document.getElementById("root")!); root.render(<App />);
    await until(() => !!document.querySelector("section.conv:not(.feed-view) .conv-head"), 4000);
    await settle();
    if (!document.querySelector('aside.info[aria-label="Contact info"]')) document.querySelector<HTMLElement>('.conv-head [aria-label="Contact info"]')?.click();
    await until(() => !!document.querySelector('aside.info[aria-label="Contact info"]'), 3000);
  };
  // nothing of the name's row runs over the buttons (its chips, say): the right edge every part of `.who` shows, clipped
  // by any box that clips it, stays left of the header's first button
  const hitsOwn = (h: HTMLElement | null | undefined) => {
    const who = h?.querySelector<HTMLElement>(":scope > .who"), first = h?.querySelector<HTMLElement>(":scope > button");
    if (!who || !first) return false;
    const edge = first.getBoundingClientRect().left;
    return [...who.querySelectorAll<HTMLElement>("*")].every((el) => {
      if (getComputedStyle(el).visibility === "hidden") return true;
      let right = el.getBoundingClientRect().right;
      for (let a: HTMLElement | null = el.parentElement; a && a !== h; a = a.parentElement) if (getComputedStyle(a).overflowX !== "visible") right = Math.min(right, a.getBoundingClientRect().right);
      return right <= edge + 0.5;
    });
  };
  const headNow = () => {
    const h = document.querySelector<HTMLElement>("section.conv .conv-head"), panel = document.querySelector<HTMLElement>("aside.info");
    const hb = h?.getBoundingClientRect(), pb = panel?.getBoundingClientRect();
    const btns = [...(h?.querySelectorAll<HTMLElement>(":scope > button") ?? [])].map((b) => b.getBoundingClientRect());
    const shown = (el: Element | null | undefined) => !!el && getComputedStyle(el).visibility !== "hidden" && getComputedStyle(el).position !== "absolute" && (el as HTMLElement).offsetWidth > 0;
    return {
      width: window.innerWidth, buttons: btns.length,
      avatar: shown(h?.querySelector(":scope > .conv-av")), label: shown(h?.querySelector(":scope > .head-lbl .head-lbl-t")),
      inside: !!hb && btns.length > 0 && btns.every((b) => b.left >= hb.left - 0.5 && b.right <= hb.right + 0.5),
      apart: !!hb && !!pb && hb.right <= pb.left + 0.5, hits: hitsOwn(h), row: rowNow().row,
    };
  };
  // a header's name row and status line (the lead's round 2): the name keeps its room, the chips and the slug give way
  // whole, the last in the row first, and the name ends in an ellipsis only when it stands alone; the status line drops
  // whole parts, a dot never ends it. A part is "in" its row's box, "out" of it, or "partly" in it (cut)
  const rowNow = () => {
    const h = document.querySelector<HTMLElement>("section.conv .conv-head");
    const parts = (row: HTMLElement | null | undefined) => {
      if (!row) return [];
      const rb = row.getBoundingClientRect();
      return [...row.children].filter((el) => getComputedStyle(el).visibility !== "hidden").map((el) => {
        const b = el.getBoundingClientRect();
        const inside = b.width > 0 && b.left >= rb.left - 0.5 && b.right <= rb.right + 0.5 && b.top >= rb.top - 0.5 && b.bottom <= rb.bottom + 0.5;
        const out = b.width === 0 || b.right <= rb.left + 0.5 || b.left >= rb.right - 0.5 || b.bottom <= rb.top + 0.5 || b.top >= rb.bottom - 0.5;
        return { cls: el.getAttribute("class") ?? "", text: (el.textContent ?? "").slice(0, 30), w: Math.round(b.width), state: inside ? "in" : out ? "out" : "partly" };
      });
    };
    const n1 = h?.querySelector<HTMLElement>(".who .n1"), n2 = h?.querySelector<HTMLElement>(".who .n2");
    const name = n1?.querySelector<HTMLElement>(":scope > .name");
    const a = parts(n1), b = parts(n2);
    const nameFull = !!name && name.scrollWidth <= name.clientWidth + 0.5;
    const alone = a.filter((p) => p.state === "in").length === 1;
    const lastIn = b.filter((p) => p.state === "in").at(-1);
    // a thread header's chip (`.tname`) and its status (`.crow-tstat`)
    const tc = n1?.querySelector<HTMLElement>(":scope > .tname"), tEll = tc?.querySelector<HTMLElement>(".ell");
    const tPart = tc ? a[[...n1!.children].filter((el) => getComputedStyle(el).visibility !== "hidden").indexOf(tc)] : undefined;
    const tchip = tc ? { state: tPart?.state ?? "hidden", w: Math.round(tc.getBoundingClientRect().width), h: +tc.getBoundingClientRect().height.toFixed(1), full: !!tEll && tEll.scrollWidth <= tEll.clientWidth + 0.5, text: tEll?.textContent ?? "" } : null;
    const tstat = a.find((p) => p.cls.split(" ").includes("crow-tstat"))?.state ?? null;
    // the kind chip (in a thread header it gives way before the thread chip; the lead's round 4)
    const kindEl = n1?.querySelector<HTMLElement>(":scope > .chip"), kind = kindEl ? (getComputedStyle(kindEl).visibility === "hidden" ? "off" : a.find((p) => p.cls === kindEl.getAttribute("class"))?.state ?? "off") : null;
    // where nothing has wrapped, the row is as high as its line plus its padding (so the header is as before)
    const box = n1 ? (() => { const cs = getComputedStyle(n1), hs = [...n1.children].filter((el) => getComputedStyle(el).visibility !== "hidden" && getComputedStyle(el).position !== "absolute").map((el) => el.getBoundingClientRect());
      const top = Math.min(...hs.map((r) => r.top)), wrapped = hs.some((r) => r.top > top + 12);
      const line = Math.max(0, ...hs.filter((r) => r.top <= top + 12).map((r) => r.height));
      return { h: +n1.getBoundingClientRect().height.toFixed(2), line: +line.toFixed(2), pad: (parseFloat(cs.paddingTop) || 0) + (parseFloat(cs.paddingBottom) || 0), wrapped }; })() : null;
    return {
      tchip, tstat, kind, box, row: tchip ? tchip.state + (tchip.full ? "-full" : "-short") + "/" + (tstat ?? "-") + "/kind-" + kind : "",
      width: window.innerWidth, name: name?.textContent ?? null, nameW: name?.clientWidth ?? 0, nameFull, n1: a, n2: b,
      nameFirst: !!name && a[0]?.cls.split(" ").includes("name") && a[0].state === "in" && (nameFull || alone),
      whole: [...a, ...b].every((p) => p.state !== "partly") && !(lastIn && lastIn.cls.split(" ").includes("sep")),
    };
  };
  let sweepNow = "";
  const reopened: Record<string, { width: number; before: unknown[]; after: unknown[]; panel: boolean; kind: string | null; chip: string | null }[]> = {};
  const headRow = async (what: "feed" | "chat" | "thread", w: number, want?: "fits" | "short" | "kindoff" | "gone") => {
    if (platform === "android") return { skipped: "android" };
    if (what === "feed") { await open("shop-app"); await openInfo(); } else if (what === "thread") await openThread(); else await openChat(MAYA_DM);
    await settle();
    const out = rowNow();
    const t = out.tchip;
    if (want === "fits") check("thread header at " + w + " px: the whole row fits, the thread chip whole and inside its row (its hover background too)", out.width === w && !!t && t.state === "in" && t.full && out.tstat !== "out" && out.tstat !== "partly", out);
    if (want === "short") check("thread header at " + w + " px: the thread chip has shortened (its own ellipsis) before it goes, no narrower than its mark and about six characters; the status has gone first", out.width === w && !!t && t.state === "in" && !t.full && t.w >= THREAD_CHIP_MIN - 0.5 && out.tstat !== "in", out);
    if (want === "fits") {
      check("thread header at " + w + " px: the kind chip shows, and the row is as high as its line plus its padding (nothing wrapped)", out.kind === "in" && !!out.box && !out.box.wrapped && Math.abs(out.box.h - out.box.line - out.box.pad) <= 0.5, out);
    }
    if (want === "kindoff") check("thread header at " + w + " px: the kind chip has given way and the thread chip shows (the thread's name before the kind)", out.width === w && !!t && t.state === "in" && out.kind === "off" && out.tstat !== "in", out);
    if (want === "gone") check("thread header at " + w + " px: the name and the thread chip's floor don't fit: the thread chip has left whole after the kind chip, the name whole or alone with its ellipsis", out.width === w && !!t && (t.state === "out" || t.state === "hidden") && out.kind === "off" && out.nameFirst, out);
    check(what + " header at " + w + " px with the info panel open: the name comes first (whole, or alone in its row and ending in an ellipsis)", out.width === w && out.nameFirst, out);
    check(what + " header at " + w + " px: no chip, slug or dot is partly inside its row, and no dot ends the status line", out.width === w && out.whole, out);
    return out;
  };
  // a thread of Maya's (the mock makes it on the office hub), with a name long enough to shorten
  const THREAD = "auth-fix-review";
  // the thread chip's floor: its mark (20 px), the gap, about six characters and the ellipsis, its padding
  const THREAD_CHIP_MIN = 80;
  const openThread = async () => {
    try { await api.createThread(MAYA_DM, THREAD); } catch { /* made by an earlier step */ }
    await openChat(MAYA_DM + "/" + THREAD);
  };
  // the thread chip focused by the keyboard: its focus ring shows whole (no box that clips it cuts it)
  const threadFocus = async (w: number) => {
    if (platform === "android") return { skipped: "android" };
    await openThread(); await settle();
    document.querySelector<HTMLElement>("section.conv .conv-head .n1 > .tname-btn")?.focus();
    await settle();
    return { width: window.innerWidth };
  };
  // after the runner forced :focus-visible on the chip over CDP (an offscreen window's keys don't count as the keyboard)
  const threadFocusCheck = async (w: number) => {
    if (platform === "android") return { skipped: "android" };
    await settle();
    const chip = document.querySelector<HTMLElement>("section.conv .conv-head .n1 > .tname-btn");
    const cs = chip ? getComputedStyle(chip) : null;
    const ring = cs && cs.outlineStyle !== "none" ? (parseFloat(cs.outlineWidth) || 0) + (parseFloat(cs.outlineOffset) || 0) : 0;
    const b = chip?.getBoundingClientRect();
    const box = b ? { l: b.left - Math.max(ring, 0), r: b.right + Math.max(ring, 0), t: b.top - Math.max(ring, 0), bt: b.bottom + Math.max(ring, 0) } : null;
    const cuts: string[] = [];
    if (chip && box) for (let a: HTMLElement | null = chip.parentElement; a && !a.classList.contains("conv-head"); a = a.parentElement) {
      const st = getComputedStyle(a);
      if (st.overflowX === "visible" && st.overflowY === "visible") continue;
      const r = a.getBoundingClientRect();
      if (box.l < r.left - 0.5 || box.r > r.right + 0.5 || box.t < r.top - 0.5 || box.bt > r.bottom + 0.5) cuts.push(a.className);
    }
    const out = { width: window.innerWidth, focused: !!chip && document.activeElement === chip, focusVisible: !!chip?.matches(":focus-visible"), ring, cuts };
    check("thread header at " + w + " px: the thread chip with keyboard focus (:focus-visible, forced over CDP) shows its focus ring whole", out.width === w && out.focused && ring > 0 && cuts.length === 0, out);
    return out;
  };
  // every focusable element of a header, focused in turn as Tab would (focus() scrolls it into view as Tab does): none
  // may be out of sight, and no row may scroll for it (a part that gave way can't take focus; the lead's follow-up to
  // round 4, 2026-12-19)
  const headTab = async (what: "thread", w: number) => {
    if (platform === "android") return { skipped: "android" };
    await openThread(); await settle();
    const h = document.querySelector<HTMLElement>("section.conv .conv-head");
    const n1 = h?.querySelector<HTMLElement>(".who .n1"), name = n1?.querySelector<HTMLElement>(":scope > .name");
    const at = (el: Element | null | undefined) => { const b = el?.getBoundingClientRect(); return b ? { l: +b.left.toFixed(1), t: +b.top.toFixed(1), w: +b.width.toFixed(1) } : null; };
    const before = at(name);
    const sight = (el: HTMLElement) => {
      if (getComputedStyle(el).visibility === "hidden") return false;
      const b = el.getBoundingClientRect();
      if (b.width === 0 || b.height === 0) return false;
      for (let a = el.parentElement; a && a.tagName !== "SECTION"; a = a.parentElement) {
        const st = getComputedStyle(a);
        if (st.overflowX === "visible" && st.overflowY === "visible") continue;
        const r = a.getBoundingClientRect();
        if (b.left < r.left - 0.5 || b.right > r.right + 0.5 || b.top < r.top - 0.5 || b.bottom > r.bottom + 0.5) return false;
      }
      return true;
    };
    const all = [...(h?.querySelectorAll<HTMLElement>("button, a[href], input, select, textarea, [tabindex]") ?? [])].filter((el) => el.tabIndex >= 0 && !(el as HTMLButtonElement).disabled);
    // in sight where it is before the focus moves there, and where it is once the focus is on it
    const walk = all.map((el) => {
      const was = sight(el);
      el.focus();
      const took = document.activeElement === el;
      return { el: (el.getAttribute("class") ?? el.tagName) + " " + (el.getAttribute("aria-label") ?? ""), took, was, sight: took ? sight(el) : null };
    });
    await settle();
    (document.activeElement as HTMLElement | null)?.blur?.();
    const out = { width: window.innerWidth, walk, scroll: n1 ? { top: n1.scrollTop, left: n1.scrollLeft } : null, before, after: at(name), row: rowNow().row };
    check(what + " header at " + w + " px: moving the focus through the header never lands on an element out of sight", out.width === w && walk.length > 0 && walk.every((x) => !x.took || (x.was && x.sight)), out);
    const same = !!before && !!out.after && Math.abs(before.l - out.after.l) <= 0.5 && Math.abs(before.t - out.after.t) <= 0.5;
    check(what + " header at " + w + " px: after the focus went through the header its name row hasn't scrolled and the name is where it was", out.width === w && !!out.scroll && out.scroll.top === 0 && out.scroll.left === 0 && same, out);
    return out;
  };
  // The thread chip's and the kind chip's measure against the browser's own wrap, in tenths of a pixel (the lead's
  // round 2 of the focus follow-up, 2026-12-19): the hook reads widths, the browser wraps on exact ones, so at no row
  // width may the thread chip sit on the hidden line without being off (it would take the focus out of sight), and
  // the kind chip may never show while the thread chip is out of sight. Proof only: an injected style fixes the name
  // column's width (`.who`) around each transition and moves the name's width by 0.1 to 0.9 px (every rounding phase)
  const headBand = async () => {
    if (platform === "android") return { skipped: "android" };
    await openThread(); await settle();
    const st = document.createElement("style"); document.head.appendChild(st);
    const n1 = document.querySelector<HTMLElement>("section.conv .conv-head .who .n1")!;
    const q = (sel: string) => n1.querySelector<HTMLElement>(sel);
    const vis = (el: HTMLElement | null) => !!el && getComputedStyle(el).visibility !== "hidden";
    const two = async () => { await frame(); await frame(); await sleep(25); };
    const set = async (pad: number, w: number | null) => {
      st.textContent = `.conv-head .n1 > .name { padding-right: ${pad}px !important; }` + (w === null ? "" : ` .conv-head .who { flex: none !important; width: ${w}px !important; }`);
      await two();
    };
    const bad: unknown[] = []; const phases: unknown[] = []; let samples = 0, kindBad = 0, focusBad = 0;
    try {
      for (let ph = 0; ph < 10; ph++) {
        const pad = ph / 10;
        await set(pad, 900);
        const gap = parseFloat(getComputedStyle(n1).columnGap) || 0;
        const name = q(":scope > .name")!.getBoundingClientRect().width, kind = q(":scope > .chip")!.getBoundingClientRect().width;
        const t = q(":scope > .tname")!, basis = getComputedStyle(t).flexBasis;
        const floor = Math.min(parseFloat(basis) || 90, t.getBoundingClientRect().width);
        const t1 = name + gap + floor, t2 = t1 + gap + kind;
        phases.push({ pad, name: +name.toFixed(3), kind: +kind.toFixed(3), basis, floor: +floor.toFixed(3), t1: +t1.toFixed(3), t2: +t2.toFixed(3) });
        for (const at of [t1, t2]) for (let d = -2; d <= 2.001; d += 0.2) {
          const w = +(at + d).toFixed(2);
          await set(pad, w); samples++;
          const nm = q(":scope > .name")!.getBoundingClientRect(), rb = n1.getBoundingClientRect();
          const tc = q(":scope > .tname"), kc = q(":scope > .chip");
          const line1 = (el: HTMLElement) => { const b = el.getBoundingClientRect(); return b.top < nm.top + 10 && b.bottom <= rb.bottom + 0.5; };
          const tIn = vis(tc) && line1(tc!), kIn = vis(kc) && line1(kc!);
          // every focusable part of the row: shown (not off) means in sight
          const hidden = [...n1.querySelectorAll<HTMLElement>("button, a[href], [tabindex]")].filter((el) => el.tabIndex >= 0 && vis(el) && !line1(el));
          const kindWrong = vis(kc) && !tIn;
          if (hidden.length) focusBad++;
          if (kindWrong) kindBad++;
          if ((hidden.length || kindWrong) && bad.length < 24) bad.push({ pad, w, d: +d.toFixed(1), tIn, kIn, tOff: !vis(tc), kOff: !vis(kc), hidden: hidden.map((e) => e.className) });
        }
      }
    } finally { st.remove(); await two(); }
    const out = { samples, focusBad, kindBad, bad, phases };
    check("thread header, every name width phase (0.1 px) and row width (0.2 px) around both transitions: no part of the name row that can take the focus is out of sight", samples >= 400 && focusBad === 0, out);
    check("thread header, the same sweep: the kind chip never shows while the thread chip is out of sight", samples >= 400 && kindBad === 0, out);
    return out;
  };
  // the name row clips: a row with a hidden line (the chat header at 990 px, its kind chip wrapped) can't be scrolled
  const headClip = async (w: number) => {
    if (platform === "android") return { skipped: "android" };
    await openChat(MAYA_DM); await settle();
    const n1 = document.querySelector<HTMLElement>("section.conv .conv-head .who .n1")!, name = n1.querySelector<HTMLElement>(":scope > .name")!;
    const wrapped = !!rowNow().box?.wrapped, before = name.getBoundingClientRect().top;
    n1.scrollTop = 30; n1.scrollLeft = 30; await frame();
    const out = { width: window.innerWidth, wrapped, top: n1.scrollTop, left: n1.scrollLeft, before, after: name.getBoundingClientRect().top, overflow: getComputedStyle(n1).overflowY };
    n1.scrollTop = 0; n1.scrollLeft = 0;
    check("chat header at " + w + " px, its name row with a hidden line: setting its scroll has no effect and the name stays where it was", out.width === w && wrapped && out.top === 0 && out.left === 0 && Math.abs(out.after - out.before) <= 0.5, out);
    return out;
  };
  const headerFits = async (slug: string, what: string) => {
    if (platform === "android") return { skipped: "android" };
    await open(slug); await openInfo(); await settle();
    const r = (el: Element | null | undefined) => { const b = el?.getBoundingClientRect(); return b ? { l: Math.round(b.left), r: Math.round(b.right), t: Math.round(b.top), b: Math.round(b.bottom) } : null; };
    const h = view()?.querySelector<HTMLElement>(".conv-head");
    const head = r(h), panel = r(document.querySelector(".feed-info"));
    const btns = [...(h?.querySelectorAll<HTMLElement>(":scope > button") ?? [])].map((b) => ({ name: b.getAttribute("aria-label") ?? b.textContent, ...r(b)! }));
    const sub = h?.querySelector<HTMLElement>(".feed-sub");
    const out = { width: window.innerWidth, head, panel, btns, subLabel: sub?.getAttribute("aria-label") ?? null, subTitle: sub?.title ?? null };
    const inside = !!head && btns.length >= 5 && btns.every((b) => b.l >= head.l && b.r <= head.r);
    const apart = !!head && !!panel && head.r <= panel.l;
    check("header at 960 px with the info panel open, " + what + ": every button lies inside the header and the header doesn't meet the panel", out.width === 960 && inside && apart, out);
    const hits = hitsOwn(h);
    check("header at 960 px, " + what + ": nothing of the name's row runs over the buttons", hits, out);
    const label = what === "subscribed" ? "Subscribed" : "Subscribe";
    check("header at 960 px, " + what + ": a Subscribe button that shows only its icon keeps its label in its title and aria-label", out.subLabel === label && out.subTitle === label, out);
    return out;
  };
  const closeInfo = async () => {
    const info = document.querySelector<HTMLElement>(".feed-info");
    if (info) (platform === "android" ? document.querySelector<HTMLElement>('.appbar [aria-label="Back"]') : info.querySelector<HTMLElement>('[aria-label="Close"]'))?.click();
    await settle();
  };

  // the create step as the user takes it: New chat, the name typed, "Create #<slug>…", the step's Create; the window
  // the step opens is waited for (the feed's key in .feed-view), whatever it then shows
  const setValue = (el: HTMLInputElement | HTMLTextAreaElement, v: string) => {
    Object.getOwnPropertyDescriptor(Object.getPrototypeOf(el), "value")!.set!.call(el, v); el.dispatchEvent(new Event("input", { bubbles: true }));
  };
  const createFeed = async (name: string) => {
    const k = key(name.trim().toLowerCase().replace(/\s+/g, "-"));
    // Android: back to the list however deep the earlier steps left the stack (toList stops after 4)
    if (platform === "android") { for (let i = 0; i < 30 && !document.querySelector(".fab"); i++) { document.querySelector<HTMLElement>('.appbar [aria-label="Back"]')?.click(); await settle(); } document.querySelector<HTMLElement>(".fab")?.click(); }
    else window.dispatchEvent(new KeyboardEvent("keydown", { key: "n", ctrlKey: true, bubbles: true }));
    await until(() => !!document.getElementById("nc-q"), 3000);
    const q = document.getElementById("nc-q") as HTMLInputElement | null;
    if (q) setValue(q, name);
    await until(() => !!document.querySelector(".nc-feed-create:not([disabled])"), 3000);
    document.querySelector<HTMLElement>(".nc-feed-create")?.click();
    await until(() => !!document.getElementById("fc-name"), 3000);
    const fc = document.getElementById("fc-name") as HTMLInputElement | null;
    if (fc && fc.value !== name) setValue(fc, name);
    await settle();
    const go = [...document.querySelectorAll<HTMLButtonElement>("button.btn.primary")].find((b) => b.textContent?.trim() === "Create" && b.closest(".modal, .sheet, .dialog, [role=dialog]")) ??
      [...document.querySelectorAll<HTMLButtonElement>("button.btn.primary")].find((b) => b.textContent?.trim() === "Create");
    go?.click();
    await until(() => view()?.dataset.feed === k && !document.getElementById("fc-name"), 4000);
    await settle();
    return k;
  };

  const steps: Record<string, () => Promise<unknown>> = {
    "subscribed-header": async () => {
      await open("shop-app");
      const n2 = text(".conv-head .n2, .appbar .s") ?? "";
      const btn = view()?.querySelector<HTMLElement>(".feed-sub");
      check("header: the display name with the slug beside it (mockup 3 and 7 D), and the Feed chip on desktop", text(".conv-head .name, .appbar .n .ell") === "Shop app" && text(".slug") === "#shop-app" && (platform === "android" || text(".chip.k-feed") === "Feed"), { name: text(".conv-head .name, .appbar .n .ell"), slug: text(".slug") });
      check("header: 'Subscribed' with the hub", n2.startsWith("Subscribed") && n2.includes("office"), n2);
      check("a subscribed feed's button is the outlined 'Subscribed' with a tick", !!btn && btn.textContent === "Subscribed" && !btn.classList.contains("primary"), btn?.outerHTML);
      if (platform === "desktop") {
        // where nothing has given way the header looks as before: the name row is as high as its line plus its padding
        const bx = rowNow().box;
        check("header where nothing gave way: the name row is as high as its line plus its padding (no fixed height)", !!bx && !bx.wrapped && Math.abs(bx.h - bx.line - bx.pad) <= 0.5, bx);
      }
      return n2;
    },
    "posts": async () => {
      const lines = [...(view()?.querySelectorAll<HTMLElement>(".msg-by") ?? [])];
      const own = view()?.querySelectorAll(".msg.out .msg-by").length ?? -1;
      const removed = [...(view()?.querySelectorAll<HTMLElement>(".msg.removed .bubble") ?? [])].map((e) => e.textContent);
      const since = view()?.querySelector<HTMLElement>(".feed-since");
      const ta = view()?.querySelector<HTMLTextAreaElement>("textarea");
      check("each run of another sender's posts starts with the sender's line; your own posts have none", lines.length >= 3 && own === 0, { lines: lines.length, own });
      check("a removed post reads 'Post removed' (K24)", removed.length === 1 && removed[0] === "Post removed", removed);
      check("'3 unread since you last looked' stands over the unread posts", since?.textContent === "3 unread since you last looked", since?.textContent);
      check("the box says 'Message #shop-app. Everyone on office can read it.'", ta?.placeholder === "Message #shop-app. Everyone on office can read it.", ta?.placeholder);
      check("no divider and no up jump with nothing unread behind", divider() === 0 && !!upJump()?.classList.contains("hide"), { divider: divider(), up: upJump()?.className });
      return { lines: lines.length };
    },
    "info-panel": async () => {
      // the feed's info: the header's info button on desktop, the header itself on Android
      (platform === "android" ? view()?.querySelector<HTMLElement>(".appbar .who") : view()?.querySelector<HTMLElement>('.conv-head [aria-label="Feed info"]'))?.click();
      await until(() => !!document.querySelector(".feed-info .feed-subs .nc-row"), 3000);
      const info = document.querySelector<HTMLElement>(".feed-info");
      const h = info?.querySelector(".feed-subs h4, .feed-subs .sec-h")?.textContent ?? "";
      const rows = info?.querySelectorAll(".feed-subs .nc-row").length ?? 0;
      const acts = [...(info?.querySelectorAll<HTMLElement>(".feed-acts button") ?? [])].map((b) => b.textContent);
      check("the info panel lists the subscribers as contact rows under 'Subscribers (N)'", rows > 0 && h === "Subscribers (" + rows + ")", { h, rows });
      check("it says who last changed the name, the hub, and that everyone on the hub can read it", !!info?.querySelector(".feed-name .help")?.textContent?.startsWith("Changed by ") && !!info?.textContent?.includes("Everyone on office can read it and post in it."), info?.textContent?.slice(0, 400));
      check("it offers Copy link, Copy mention and Remove from list", JSON.stringify(acts) === JSON.stringify(["Copy link", "Copy mention", "Remove from list"]), acts);
      // leave it as it was: desktop closes the panel, Android goes back to the feed
      (platform === "android" ? document.querySelector<HTMLElement>('.appbar [aria-label="Back"]') : info?.querySelector<HTMLElement>('[aria-label="Close"]'))?.click();
      await settle();
      return { h, rows };
    },
    // the info's actions laid out as the contact info's (the user 2026-12-19 "these buttons are styled poorly"; ruling of
    // the coordinator: the contact info panel's style). Desktop: one per row, left edges equal, none touching, Remove from
    // list alone in the danger colour. Android: the contact info screen's parts, the quick row for the actions. The
    // runner sizes the window (the 352 px panel; Android 360 px wide), captures the whole info, then closes it
    "info-look": async () => lookInfo(true),
    "info-look-pending": async () => { await createFeed("look pending"); return lookInfo(false); },
    "close-info": async () => {
      if (document.querySelector(".feed-info")) await closeInfo();
      else { document.querySelector<HTMLElement>('aside.info [aria-label="Close"]')?.click(); await settle(); }
      return { info: !!document.querySelector("aside.info, .feed-info") };
    },
    // the width sweep (the runner's sweep-feed / sweep-chat): a subscribed feed with Feed info, a DM with Contact info
    "prep-feed": async () => { sweepNow = "feed"; await open("shop-app"); await openInfo(); await settle(); return headNow(); },
    "prep-chat": async () => { sweepNow = "chat"; await openChat(MAYA_DM); await settle(); return headNow(); },
    "prep-thread": async () => { sweepNow = "thread"; await openThread(); await settle(); return headNow(); },
    // at each width of a sweep: close the info panel and open it again; the step must be the one the narrowing gave
    "reopen-info": async () => {
      const before = headNow();
      const btn = () => document.querySelector<HTMLElement>("section.conv .conv-head > button[aria-pressed]");
      const frames = async () => { for (let i = 0; i < 4; i++) await frame(); };
      btn()?.click(); await frames(); btn()?.click(); await frames();
      const after = headNow();
      const rb = rowNow();
      (reopened[sweepNow] ??= []).push({ width: before.width, before: [before.avatar, before.label, before.row], after: [after.avatar, after.label, after.row], panel: after.apart, kind: rb.kind, chip: rb.tchip?.state ?? null });
      return after;
    },
    "sweep-reopen-verdict": async () => {
      if (platform === "android") return { skipped: "android" };
      for (const k of ["feed", "chat", "thread"]) {
        const log = reopened[k] ?? [], off = log.filter((x) => x.before.join() !== x.after.join() || !x.panel);
        check(k + " header sweep: at every width, closing and opening the info panel again gives the step the narrowing gave", log.length >= 60 && off.length === 0, { widths: log.length, off });
      }
      const th = reopened.thread ?? [], bad = th.filter((x) => x.kind === "in" && x.chip !== "in");
      check("thread header sweep: the kind chip is never in while the thread chip is out", th.length >= 60 && bad.length === 0, { widths: th.length, bad: bad.map((x) => x.width) });
      return reopened;
    },
    "info-subscribers": async () => {
      // the contract: the subscribers are read when the panel opens and when your own state on the feed changes, not on
      // every post, reaction or removal while it is open (one hub call each)
      const calls: string[] = [];
      const real = api.feedSubscribers;
      api.feedSubscribers = (k: string, c?: string | null) => { calls.push(k); return real(k, c); };
      const k = key("shop-app");
      try {
        await openInfo();
        await until(() => !!document.querySelector(".feed-info .feed-subs .nc-row"), 3000);
        const opened = calls.length;
        for (let i = 0; i < 3; i++) { deliver?.({ type: "feed", key: k }); await sleep(150); }
        await settle();
        check("posts, reactions and removals while the panel is open read no subscribers (one read at the panel's open)", opened === 1 && calls.length === 1, { opened, after: calls.length });
        await api.feedUnsubscribe(k);
        await until(() => calls.length > 1, 3000); await settle();
        const afterUnsub = calls.length;
        const rows = document.querySelectorAll(".feed-info .feed-subs .nc-row").length;
        await api.feedSubscribe(k);
        await until(() => calls.length > afterUnsub, 3000); await settle();
        const rows2 = document.querySelectorAll(".feed-info .feed-subs .nc-row").length;
        check("unsubscribing and subscribing again read them once each, and the list follows (you leave it, then come back)", afterUnsub === 2 && calls.length === 3 && rows2 === rows + 1, { afterUnsub, calls: calls.length, rows, rows2 });
        return { calls: calls.length };
      } finally { api.feedSubscribers = real; await closeInfo(); }
    },
    "info-picture": async () => {
      // the user 2026-12-19 "pic and name change should work the same way as pic and name change ui for your own
      // profile": the profile's picture button (the picture with its pencil, a corner Remove) in the hero, and the
      // profile's picture field (PictureEditor) under it; through feedSetPicture. No separate Picture section
      const k = key("shop-app");
      const sets: { key: string; data: string | null; crop: unknown }[] = [];
      const realSet = api.feedSetPicture, realPrev = api.picturePreview, realClick = HTMLInputElement.prototype.click;
      let asked = 0;
      // the file chooser is never opened: a file input's click is counted instead
      HTMLInputElement.prototype.click = function (this: HTMLInputElement) { if (this.type === "file") { asked++; return; } realClick.call(this); };
      const cv = document.createElement("canvas"); cv.width = 80; cv.height = 60;
      const g = cv.getContext("2d")!; g.fillStyle = "#3a7"; g.fillRect(0, 0, 80, 60); g.fillStyle = "#fff"; g.fillRect(20, 10, 30, 30);
      const b64 = cv.toDataURL("image/png").split(",")[1];
      api.picturePreview = async () => ({ data: b64, width: 80, height: 60 }) as Awaited<ReturnType<typeof api.picturePreview>>;
      api.feedSetPicture = async (kk: string, data: string | null, crop?: unknown) => {
        sets.push({ key: kk, data: data ? "png" : null, crop: crop ?? null });
        return { revision: "2-shop-app", sha256: data ? "new" : null, width: 64, height: 64, bytes: data ? 900 : 0, data: data ? b64 : null } as Awaited<ReturnType<typeof api.feedSetPicture>>;
      };
      const field = () => document.querySelector<HTMLElement>(".feed-info .feed-pic-edit .field");
      const btn = (label: string) => [...(field()?.querySelectorAll<HTMLButtonElement>("button") ?? [])].find((b) => b.textContent?.trim() === label) ?? null;
      try {
        await openInfo();
        const info = () => document.querySelector<HTMLElement>(".feed-info");
        const picBtn = () => info()?.querySelector<HTMLElement>('.profile-picture-button[aria-label="Change feed picture"]') ?? null;
        await until(() => !!picBtn()?.querySelector("img"), 3000);
        const look = { img: picBtn()?.querySelector("img")?.getAttribute("src")?.slice(0, 22) ?? null, pencil: !!picBtn()?.querySelector(".profile-picture-pencil"),
          remove: !!info()?.querySelector('.profile-picture-remove[aria-label="Remove feed picture"]'), section: !!info()?.querySelector(".feed-picture") };
        check("the feed's picture is the profile's picture button in the hero (the picture, its pencil, a corner Remove), with no separate Picture section",
          look.img === "data:image/png;base64," && look.pencil && look.remove && !look.section, look);
        picBtn()?.click();
        await until(() => !!field(), 2000);
        check("pressing the picture asks for a file and opens the profile's picture field under the hero (its help, Cancel)",
          asked === 1 && !!field()?.querySelector(".help")?.textContent?.startsWith("Static PNG, JPEG or WebP") && !!btn("Cancel"), { asked, field: field()?.textContent ?? null });
        const input = info()?.querySelector<HTMLInputElement>('input[type="file"][aria-label="Choose feed picture"]');
        const blob = await new Promise<Blob>((r) => cv.toBlob((x) => r(x!), "image/png"));
        if (input) { const dt = new DataTransfer(); dt.items.add(new File([blob], "pic.png", { type: "image/png" })); input.files = dt.files; input.dispatchEvent(new Event("change", { bubbles: true })); }
        await until(() => !!btn("Save picture") && !!field()?.querySelector('[aria-label="Square crop preview"] img'), 3000);
        btn("Save picture")?.click();
        await until(() => sets.length > 0 && !field(), 3000);
        check("a chosen file shows its crop, and Save picture sets it through feedSetPicture with the crop; the field closes", sets.length === 1 && sets[0].key === k && sets[0].data === "png" && !!sets[0].crop && !field(), { sets, open: !!field() });
        info()?.querySelector<HTMLElement>('.profile-picture-remove[aria-label="Remove feed picture"]')?.click();
        await until(() => sets.length > 1, 3000);
        await settle();
        check("the corner Remove clears it: feedSetPicture with null", sets.length === 2 && sets[1].key === k && sets[1].data === null && !field(), { sets, open: !!field() });
        return { sets, asked };
      } finally {
        api.feedSetPicture = realSet; api.picturePreview = realPrev; HTMLInputElement.prototype.click = realClick;
        if (field()) btn("Cancel")?.click();
        await closeInfo();
      }
    },
    "info-picture-states": async () => {
      // a cleared picture is the clear's record, a meta with sha256 null (K29): the initials, and no Remove; a feed not
      // created yet (pending_create) can't take a picture, and pressing the picture says so and asks for no file
      const k = key("shop-app");
      const realFeeds = api.feeds, realClick = HTMLInputElement.prototype.click;
      let asked = 0;
      HTMLInputElement.prototype.click = function (this: HTMLInputElement) { if (this.type === "file") { asked++; return; } realClick.call(this); };
      let shape: (r: Awaited<ReturnType<typeof api.feeds>>[number]) => Awaited<ReturnType<typeof api.feeds>>[number] = (r) => r;
      api.feeds = async () => (await realFeeds()).map((r) => (r.key === k ? shape(r) : r));
      const refeed = async () => { deliver?.({ type: "feeds" }); await settle(); };
      const picBtn = () => document.querySelector<HTMLElement>('.feed-info .profile-picture-button[aria-label="Change feed picture"]');
      const field = () => document.querySelector<HTMLElement>(".feed-info .feed-pic-edit .field");
      try {
        await openInfo();
        shape = (r) => ({ ...r, picture: { revision: "3-shop-app", sha256: null, width: 0, height: 0, bytes: 0 } });
        await refeed();
        await until(() => !picBtn()?.querySelector("img"), 2000);
        const cleared = { img: !!picBtn()?.querySelector("img"), button: !!picBtn(), remove: !!document.querySelector(".feed-info .profile-picture-remove") };
        check("a cleared picture (its record, sha256 null) shows the initials on the picture button, with no Remove", cleared.button && !cleared.img && !cleared.remove, cleared);
        shape = (r) => ({ ...r, pending_create: true });
        await refeed();
        picBtn()?.click();
        await until(() => !!field()?.querySelector('[role="alert"]'), 2000);
        const alert = field()?.querySelector<HTMLElement>('[role="alert"]')?.textContent ?? null;
        check("a feed not created yet: pressing the picture says 'Send the first post to create this feed, then change it.' and asks for no file", alert === "Send the first post to create this feed, then change it." && asked === 0, { alert, asked });
        return { alert };
      } finally {
        if (field()) [...(field()?.querySelectorAll<HTMLButtonElement>("button") ?? [])].find((b) => b.textContent?.trim() === "Cancel")?.click();
        HTMLInputElement.prototype.click = realClick;
        api.feeds = realFeeds; await refeed();
        await closeInfo();
      }
    },
    "info-name": async () => {
      // the name as the profile's: the Display name field (up to 48 characters) and a Save that is on once it changed;
      // through feedSetName, an empty name clears it (null). The "Changed by" line stays under it
      const k = key("shop-app");
      const calls: [string, string | null][] = [];
      const realName = api.feedSetName;
      api.feedSetName = (async (kk: string, v: string | null) => { calls.push([kk, v]); }) as typeof api.feedSetName;
      const input = () => document.querySelector<HTMLInputElement>('.feed-info .feed-name .field input[aria-label="Display name"]');
      const save = () => [...(document.querySelectorAll<HTMLButtonElement>(".feed-info .feed-name button"))].find((b) => b.textContent?.trim() === "Save") ?? null;
      try {
        await openInfo();
        await until(() => !!input(), 2000);
        const rest = { label: document.querySelector(".feed-info .feed-name .field > label")?.textContent ?? null, value: input()?.value ?? null, max: input()?.maxLength ?? null,
          saveOff: save()?.disabled ?? null, primary: !!save()?.classList.contains("primary"), changed: !!document.querySelector(".feed-info .feed-name .help")?.textContent?.startsWith("Changed by ") };
        check("the name is the profile's Display name field (48 characters), its Save off until it changes, and the 'Changed by' line stays",
          rest.label === "Display name" && rest.value === "Shop app" && rest.max === 48 && rest.saveOff === true && rest.primary && rest.changed, rest);
        const el = input();
        if (el) setValue(el, "Shop app two");
        await settle();
        const on = save()?.disabled === false;
        save()?.click(); await settle();
        const el2 = input();
        if (el2) setValue(el2, "  ");
        await settle();
        save()?.click(); await settle();
        check("Save sets the name through feedSetName, and an empty name clears it (null)", on && JSON.stringify(calls) === JSON.stringify([[k, "Shop app two"], [k, null]]), { on, calls });
        return { calls };
      } finally {
        api.feedSetName = realName;
        await closeInfo();
      }
    },
    "feed-menu": async () => {
      // Android: the app bar's menu is the feed's (desktop has none: its header carries the buttons)
      if (platform !== "android") return { skipped: "desktop" };
      document.querySelector<HTMLElement>('.appbar [aria-label="More"]')?.click();
      await until(() => !!document.querySelector('.sheet[aria-label="Feed menu"]'), 3000);
      const sheet = document.querySelector<HTMLElement>('.sheet[aria-label="Feed menu"]');
      const items = [...(sheet?.querySelectorAll<HTMLElement>(".mi") ?? [])].map((b) => b.textContent);
      check("Android: the app bar's menu is the feed's: Feed info, Copy mention, Re-fetch posts (K65, the chat menu's order), Remove from list", JSON.stringify(items) === JSON.stringify(["Feed info", "Copy mention", "Re-fetch posts", "Remove from list"]), items);
      document.querySelector<HTMLElement>(".sheet-scrim")?.click();
      await settle();
      return { items };
    },
    "feed-link": async () => {
      // a hubchat://feed link (K19) opens its feed through the core by the hub's id; one naming no feed says so (K19)
      const toasts = () => [...document.querySelectorAll(".toast, .snack")].map((t) => t.textContent ?? "");
      pendingLink = "hubchat://feed?hub=" + encodeURIComponent(MOCK_FEEDS_HUB_ID) + "&feed=build";
      window.dispatchEvent(new Event("hc-pending"));
      await until(() => view()?.dataset.feed === key("build"), 3000);
      check("a feed link opens its feed", view()?.dataset.feed === key("build"), view()?.dataset.feed);
      pendingLink = "hubchat://feed?hub=" + encodeURIComponent(MOCK_FEEDS_HUB_ID) + "&feed=no-such-feed";
      window.dispatchEvent(new Event("hc-pending"));
      await until(() => toasts().includes("That feed link names a feed that doesn't exist."), 3000);
      check("a link to a feed that doesn't exist says so and opens nothing", toasts().includes("That feed link names a feed that doesn't exist.") && view()?.dataset.feed === key("build"), { toasts: toasts(), feed: view()?.dataset.feed });
      await settle();
      return { toasts: toasts() };
    },
    // B2's list, New chat and chips hand the layout a feed to show (onOpenFeed); the layout shows it
    "open-from-list": async () => {
      await toList();
      const row = () => document.querySelector<HTMLElement>(`.crow.feed[data-chat="${key("release-notes")}"]`);
      await until(() => !!row(), 3000);
      row()?.click();
      await until(() => view()?.dataset.feed === key("release-notes"), 3000);
      check("a feed's row in the chat list opens the feed", view()?.dataset.feed === key("release-notes"), { row: !!row(), feed: view()?.dataset.feed });
      await settle();
      return { feed: view()?.dataset.feed };
    },
    "open-from-newchat": async () => {
      if (platform === "android") { await toList(); document.querySelector<HTMLElement>(".fab")?.click(); }
      else window.dispatchEvent(new KeyboardEvent("keydown", { key: "n", ctrlKey: true, bubbles: true }));
      await until(() => !!document.getElementById("nc-q"), 3000);
      const input = document.getElementById("nc-q") as HTMLInputElement | null;
      if (input) { Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(input, "design"); input.dispatchEvent(new Event("input", { bubbles: true })); }
      const hit = () => [...document.querySelectorAll<HTMLElement>(".nc-row.nc-feed")].find((h) => h.textContent?.includes("Design review")) ?? null;
      await until(() => !!hit(), 3000);
      hit()?.click();
      await until(() => view()?.dataset.feed === key("design-review"), 3000);
      check("a feed found in New chat opens the feed, and New chat closes", view()?.dataset.feed === key("design-review") && !document.getElementById("nc-q"), { hit: !!hit(), feed: view()?.dataset.feed, open: !!document.getElementById("nc-q") });
      await settle();
      return { feed: view()?.dataset.feed };
    },
    "open-from-chip": async () => {
      // a chat whose newest message mentions #build: its chip opens the feed
      const mention = (await api.feeds()).find((f) => f.key === key("build"))?.mention ?? "";
      const peer = (await api.chats()).find((c) => !c.peer.startsWith("#"))?.peer ?? "";
      const realChat = api.chat;
      api.chat = async (p: string, o?: Parameters<typeof api.chat>[1]) => {
        const r = await realChat(p, o);
        const last = r[r.length - 1];
        if (p !== peer || !last || o?.before) return r;
        return [...r, { ...last, id: "fv-chip", body: "Tracked in " + mention + ".", outgoing: false, reply_to: null, attachments: [], created_at: new Date().toISOString() }];
      };
      try {
        await toList();
        const row = () => document.querySelector<HTMLElement>(`.crow[data-chat="${peer}"]`);
        await until(() => !!row(), 3000);
        row()?.click();
        const chip = () => document.querySelector<HTMLElement>(".msg .mtext a.fref.on");
        await until(() => !!chip(), 4000);
        chip()?.click();
        await until(() => view()?.dataset.feed === key("build"), 3000);
        check("a feed chip in a chat opens the feed", view()?.dataset.feed === key("build"), { peer, mention, chip: chip()?.outerHTML?.slice(0, 200), feed: view()?.dataset.feed });
        return { feed: view()?.dataset.feed };
      } finally { api.chat = realChat; await settle(); }
    },
    "feed-open-reading": async () => {
      // K35: feedOpen means "the reader is looking at this feed now": only while the window is read, once per return
      const calls: string[] = [];
      const real = api.feedOpen;
      api.feedOpen = (k: string) => { calls.push(k); return real(k); };
      const hasFocus = document.hasFocus.bind(document);
      const away = () => {
        if (platform === "android") Object.defineProperty(document, "visibilityState", { configurable: true, get: () => "hidden" });
        else document.hasFocus = () => false;
        window.dispatchEvent(new Event("blur")); document.dispatchEvent(new Event("visibilitychange"));
      };
      const back = () => {
        if (platform === "android") delete (document as unknown as { visibilityState?: string }).visibilityState;
        else document.hasFocus = hasFocus;
        window.dispatchEvent(new Event("focus")); document.dispatchEvent(new Event("visibilitychange"));
      };
      try {
        if (platform === "desktop") {
          // the desktop restores the last open feed at start, in a window that may be behind others
          away();
          await open("shop-app");
          await sleep(600);
          check("a feed restored in a window nobody reads asks the core nothing (no feedOpen)", calls.length === 0, calls);
          back();
          await sleep(400);
          check("the window read: exactly one feedOpen", calls.length === 1 && calls[0] === key("shop-app"), calls);
        } else {
          await open("shop-app");
          await sleep(400);
        }
        const before = calls.length;
        away(); await sleep(200); back(); await sleep(400);
        const once = calls.length - before;
        window.dispatchEvent(new Event("focus")); await sleep(400);
        check("back after leaving: exactly one more feedOpen; a focus while already read adds none", once === 1 && calls.length - before === 1, { once, after: calls.length - before, calls });
        return { calls };
      } finally { api.feedOpen = real; back(); await settle(); }
    },
    "inspecting-header": async () => {
      await open("release-notes");
      const n2 = text(".conv-head .n2, .appbar .s") ?? "";
      const btn = view()?.querySelector<HTMLElement>(".feed-sub");
      check("an inspected feed reads 'Inspecting · no notifications' with the hub, named #slug", n2.startsWith("Inspecting · no notifications") && n2.includes("office") && text(".conv-head .name, .appbar .n") === "#release-notes", { n2, name: text(".conv-head .name, .appbar .n") });
      check("its button is the filled 'Subscribe' with a bell", !!btn && btn.textContent === "Subscribe" && btn.classList.contains("primary") && !!btn.querySelector("svg"), btn?.outerHTML);
      return n2;
    },
    "divider": async () => {
      await open("build");
      const n = divider(), up = upJump();
      check("the divider stands at the top of what is loaded with every unread post not loaded", n > 0 && view()?.querySelector(".tl-inner")?.querySelector(".feed-divider, .msg") === view()?.querySelector(".feed-divider") && text(".feed-divider") === n + " unread", { n, text: text(".feed-divider") });
      check("the up jump shows the same count under its 99+ cap", !!up && !up.classList.contains("hide") && up.querySelector(".badge")?.textContent === (n > 99 ? "99+" : String(n)), up?.outerHTML);
      return n;
    },
    "scroll-to-divider": async () => {
      const before = divider(), t = tl();
      // the reader scrolls up to the divider: the row they are on stays where it is while a page loads under it
      const anchor = [...(view()?.querySelectorAll<HTMLElement>(".msg") ?? [])][0];
      const id = anchor?.dataset.id ?? "";
      if (t) { t.dispatchEvent(new WheelEvent("wheel", { deltaY: -400, bubbles: true })); t.scrollTop = Math.max(0, t.scrollTop - 400); }
      await frame();
      const at = place(id).top;
      if (t) { t.dispatchEvent(new WheelEvent("wheel", { deltaY: -400, bubbles: true })); t.scrollTop = 0; }
      const top0 = place(id).top;
      await until(() => divider() !== before, 3000);
      await settle();
      const after = divider(), now = place(id).top;
      check("scrolling up to the divider loads the next unread page under it and the divider moves up with what is left", after < before, { before, after });
      check("the reader's place on the screen stays while that page loads", Math.abs(now - top0) <= 2, { id, at, top0, now });
      return { before, after };
    },
    "jump": async () => {
      const before = divider();
      upJump()?.click();
      await until(() => divider() !== before, 3000);
      await settle();
      const landed = view()?.querySelector<HTMLElement>(".msg.flash");
      const p = landed ? place(landed.dataset.id ?? "") : null;
      check("the up jump loads the next unread block and puts the reader on its oldest unread post, near the top", !!landed && !!p && p.shown && p.top >= 0 && p.top < 140, { landed: landed?.dataset.id, p });
      check("read posts between the blocks stay behind the dashed line", !!view()?.querySelector(".feed-gap") && text(".feed-gap")?.startsWith("Earlier posts you've read · Show"), text(".feed-gap"));
      return { before, after: divider(), landed: landed?.dataset.id };
    },
    "jump-to-the-end": async () => {
      for (let i = 0; i < 6 && divider() > 0; i++) { const b = divider(); upJump()?.click(); await until(() => divider() !== b, 3000); await settle(); }
      check("after the topmost block the divider and the up jump are gone", divider() === 0 && !view()?.querySelector(".feed-divider") && !!upJump()?.classList.contains("hide"), { divider: divider(), up: upJump()?.className });
      return divider();
    },
    "show-skipped": async () => {
      const gaps = view()?.querySelectorAll(".feed-gap").length ?? 0;
      view()?.querySelector<HTMLElement>(".feed-gap button")?.click();
      await until(() => (view()?.querySelectorAll(".feed-gap").length ?? 0) < gaps, 3000);
      check("'Show' fills the posts behind the dashed line in", gaps > 0 && (view()?.querySelectorAll(".feed-gap").length ?? 0) < gaps, { gaps, now: view()?.querySelectorAll(".feed-gap").length });
      return gaps;
    },
    "left-the-list": async () => {
      // the open feed leaves your list (Remove from list on another device): the view leaves it, as closing a chat
      // does, and no box stays behind for its key (a chat's box would send to the feed's key as a peer)
      const k = key("release-notes");
      await open("release-notes");
      if (platform !== "android") await openInfo();
      const realFeeds = api.feeds;
      api.feeds = async () => (await realFeeds()).filter((r) => r.key !== k);
      try {
        deliver?.({ type: "feeds" });
        await until(() => view()?.dataset.feed !== k, 3000); await settle();
        const boxes = [...document.querySelectorAll<HTMLTextAreaElement>("textarea")].map((t) => t.getAttribute("aria-label") ?? "");
        // Android goes back to the screen before (here the feed the previous step opened), as a chat that closes does;
        // a chat's box for the feed's key would read "Message #<hub id>…"
        const state = { feed: view()?.dataset.feed ?? null, info: !!document.querySelector(".feed-info"), boxes };
        check("a feed that leaves the list while open is left (its info panel too), and no box stays for its key",
          state.feed !== k && !state.info && !boxes.some((b) => b.includes(MOCK_FEEDS_HUB_ID) || b.includes("release-notes")), state);
        return state;
      } finally { api.feeds = realFeeds; deliver?.({ type: "feeds" }); await settle(); }
    },
    "taken-post-reads": async () => {
      // K52: an own post the hub took (queued or sending in the last timeline, in the outbox no more) while the window
      // is read asks feedOpen once more, for a feed you aren't subscribed to; unread, or subscribed, nothing is asked;
      // a failed post that goes (deleted) is no take
      const realTl = api.feedTimeline, realOpen = api.feedOpen;
      const calls: string[] = [];
      api.feedOpen = (k: string) => { calls.push(k); return realOpen(k); };
      let own: { id: string; state?: "queued" | "sending" | "failed" } | null = null;
      api.feedTimeline = async (kk: string) => {
        const tl = await realTl(kk);
        if (!own || !tl.posts.length) return tl;
        const last = tl.posts[tl.posts.length - 1];
        return own.state === undefined && own.id === "gone" ? tl
          : { ...tl, posts: [...tl.posts, { ...last, id: own.id, seq: own.state ? "" : String(Number(last.seq) + 1), outgoing: true, state: own.state, error: own.state === "failed" ? "No hub took it" : null }] };
      };
      const hasFocus = document.hasFocus.bind(document);
      const away = () => {
        if (platform === "android") Object.defineProperty(document, "visibilityState", { configurable: true, get: () => "hidden" });
        else document.hasFocus = () => false;
        window.dispatchEvent(new Event("blur")); document.dispatchEvent(new Event("visibilitychange"));
      };
      const back = () => {
        if (platform === "android") delete (document as unknown as { visibilityState?: string }).visibilityState;
        else document.hasFocus = hasFocus;
        window.dispatchEvent(new Event("focus")); document.dispatchEvent(new Event("visibilitychange"));
      };
      const step = async (k: string, next: typeof own) => { own = next; deliver?.({ type: "feed", key: k }); await sleep(500); };
      const out: Record<string, unknown> = {};
      try {
        const ins = key("release-notes"), sub = key("shop-app");
        await open("release-notes");
        await step(ins, { id: "own-1", state: "sending" });
        calls.length = 0;
        await step(ins, { id: "own-1" });
        out.read = [...calls];
        check("an own post the hub takes while the window is read asks feedOpen once more (a feed you inspect)", calls.length === 1 && calls[0] === ins, out.read);
        await step(ins, { id: "own-2", state: "failed" });
        calls.length = 0;
        await step(ins, { id: "gone" });
        out.failed = [...calls];
        check("a failed own post that goes (deleted) asks nothing", calls.length === 0, out.failed);
        away(); await sleep(200);
        await step(ins, { id: "own-3", state: "queued" });
        calls.length = 0;
        await step(ins, { id: "own-3" });
        out.unread = [...calls];
        back(); await sleep(400);
        check("an own post the hub takes while nobody reads the window asks nothing", (out.unread as string[]).length === 0, out.unread);
        await open("shop-app");
        await step(sub, { id: "own-4", state: "sending" });
        calls.length = 0;
        await step(sub, { id: "own-4" });
        out.subscribed = [...calls];
        check("an own post the hub takes in a subscribed feed asks nothing (delivery brings it)", calls.length === 0, out.subscribed);
        return out;
      } finally {
        own = null; api.feedTimeline = realTl; api.feedOpen = realOpen; back();
        deliver?.({ type: "feed", key: key("shop-app") }); await settle();
      }
    },
    "typing-renders": async () => {
      // typing in a feed's box renders no post row and no sender line again (as a chat's since the user's ruling of
      // 2026-11-23); a contact's new name still reaches the sender line. Counted by the build's hook (proof-feed-view.mjs)
      type W = { __renders?: { row: number; sender: number }; __memoMiss?: Record<string, number> };
      const w = window as unknown as W;
      const take = () => { const r = { ...(w.__renders ?? { row: 0, sender: 0 }) }, miss = { ...(w.__memoMiss ?? {}) }; w.__renders = { row: 0, sender: 0 }; w.__memoMiss = {}; return { ...r, miss }; };
      await open("shop-app");
      const ta = view()?.querySelector<HTMLTextAreaElement>("textarea");
      const setter = Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, "value")!.set!;
      const shown = { rows: view()?.querySelectorAll(".msg").length ?? 0, senders: view()?.querySelectorAll(".msg-by").length ?? 0 };
      take();
      ta?.focus();
      for (let i = 0; i < 6; i++) {
        ta?.dispatchEvent(new KeyboardEvent("keydown", { key: "a", bubbles: true }));
        if (ta) setter.call(ta, ta.value + "a");
        ta?.dispatchEvent(new Event("input", { bubbles: true }));
        ta?.dispatchEvent(new KeyboardEvent("keyup", { key: "a", bubbles: true }));
        await frame(); await sleep(30);
      }
      await settle();
      const typed = take();
      check("typing in a feed's box changes its draft", ta?.value === "aaaaaa", ta?.value);
      check("typing in a feed renders no post row again", shown.rows > 0 && typed.row === 0, { shown, typed });
      check("typing in a feed renders no sender line again", shown.senders > 0 && typed.sender === 0, { shown, typed });
      // a contact's new name still shows on its sender line
      const realDir = api.directory, MAYA = "maya.e71f2b";
      api.directory = async () => (await realDir()).map((c) => (c.address === MAYA ? { ...c, username: "Maya Renamed", org_name: "" } : c));
      const names = () => [...(view()?.querySelectorAll<HTMLElement>(".msg-by b") ?? [])].map((b) => b.textContent ?? "");
      try {
        deliver?.({ type: "directory" });
        await until(() => names().includes("Maya Renamed"), 3000);
        check("a contact's new name still shows on its sender line", names().includes("Maya Renamed") && !names().includes("Maya Lin"), names());
      } finally {
        api.directory = realDir; deliver?.({ type: "directory" });
        if (ta) { setter.call(ta, ""); ta.dispatchEvent(new Event("input", { bubbles: true })); }
        await settle();
      }
      return { shown, typed };
    },
    "discard-failed-post": async () => {
      // a failed own post's Delete drops it through the core (feedDiscardPost); a sentence the core answers (a try went
      // out unanswered) is shown as a toast
      const k = key("shop-app");
      await open("shop-app");
      const realTl = api.feedTimeline, realDiscard = api.feedDiscardPost;
      const calls: string[] = [];
      let answer: string | null = "It may already be on the hub; if it shows up, remove it for everyone.";
      api.feedTimeline = async (kk: string) => {
        const tl = await realTl(kk);
        if (kk !== k || !tl.posts.length) return tl;
        const last = tl.posts[tl.posts.length - 1];
        return { ...tl, posts: [...tl.posts.slice(0, -1), { ...last, id: "failed-own", outgoing: true, state: "failed", error: "No hub took it" }] };
      };
      api.feedDiscardPost = async (kk: string, id: string) => { calls.push(kk + " " + id); return answer; };
      const toasts = () => [...document.querySelectorAll(".toast, .snack")].map((t) => t.textContent ?? "");
      const del = () => [...(document.getElementById("m-failed-own")?.querySelectorAll<HTMLButtonElement>("button.link") ?? [])].find((b) => b.textContent === "Delete") ?? null;
      try {
        deliver?.({ type: "feed", key: k });
        await until(() => !!del(), 3000);
        del()?.click();
        await until(() => toasts().includes(answer!), 3000);
        check("a failed own post's Delete drops it through feedDiscardPost, once, by the feed's key and the post's id", JSON.stringify(calls) === JSON.stringify([k + " failed-own"]), { calls, del: !!del() });
        check("a sentence feedDiscardPost answers is shown as a toast", toasts().includes(answer!), { toasts: toasts() });
        return { calls };
      } finally {
        answer = null; api.feedTimeline = realTl; api.feedDiscardPost = realDiscard;
        deliver?.({ type: "feed", key: k }); await settle();
      }
    },
    "create-pending": async () => {
      // the whole path the user took (Hubchat 1.9.0-alpha.3): New chat, "Create #feed-test…", the create step, Create.
      // The feed is pending_create and not in your list until its first post (K20); its window shows it all the same:
      // the name, #slug, the status line, the box, and the info panel's reason. The first post from that box creates
      // it: it is listed, not pending, and the window stays on it with the post. Name and slug are the user's (feed test).
      const k = await createFeed("feed test");
      const n2 = text(".conv-head .n2, .appbar .s") ?? "";
      const ta = view()?.querySelector<HTMLTextAreaElement>("textarea");
      const head = { feed: view()?.dataset.feed ?? null, name: text(".conv-head .name, .appbar .n .ell"), slug: text(".slug"), n2, box: ta?.placeholder ?? null };
      check("create: after Create the window is on the new feed, with its name and #slug in the header", head.feed === k && head.name === "feed test" && head.slug === "#feed-test", head);
      check("create: the pending feed has its status line and the box to send the first post", head.feed === k && !!n2 && !!ta, head);
      // K61: Subscribe is off until the first post, with the reason as its title (the tooltip and its accessible
      // description); pressing it calls nothing
      const sub = () => view()?.querySelector<HTMLButtonElement>(".feed-sub") ?? null;
      const subOff = { text: sub()?.textContent?.trim() ?? null, disabled: sub()?.disabled ?? null, title: sub()?.title ?? null };
      check("create: K61: the pending feed's Subscribe is disabled, titled 'Send the first post to create this feed, then subscribe.'",
        subOff.text === "Subscribe" && subOff.disabled === true && subOff.title === "Send the first post to create this feed, then subscribe.", subOff);
      const realSub = api.feedSubscribe, subCalls: string[] = [];
      api.feedSubscribe = (kk: string) => { subCalls.push(kk); return realSub(kk); };
      try { sub()?.click(); await settle(); } finally { api.feedSubscribe = realSub; }
      check("create: K61: pressing the disabled Subscribe calls nothing", subCalls.length === 0, subCalls);
      if (platform === "android") {
        // its app bar menu: Feed info and Copy mention; no Remove from list (the core does nothing for it: K20)
        if (view()?.dataset.feed === k) document.querySelector<HTMLElement>('.appbar [aria-label="More"]')?.click();
        await until(() => !!document.querySelector('.sheet[aria-label="Feed menu"]'), 3000);
        const items = [...(document.querySelector('.sheet[aria-label="Feed menu"]')?.querySelectorAll<HTMLElement>(".mi") ?? [])].map((b) => b.textContent);
        check("create: Android: the new feed's menu has Feed info and Copy mention, and no Remove from list", JSON.stringify(items) === JSON.stringify(["Feed info", "Copy mention"]), items);
        document.querySelector<HTMLElement>(".sheet-scrim")?.click();
        await settle();
      }
      // the info panel: the feed's name, and the picture's Change says why it can't be changed yet (the core refuses
      // feedSetPicture on a pending feed with the same sentence; info-picture-states checks it on a listed row)
      if (view()?.dataset.feed === k) await openInfo();
      // its subscribers: the core answers the empty page for a pending feed and asks the hub nothing (engine_feeds.rs
      // feed_subscribers), so the section reads "Subscribers (0)" and "Nobody is subscribed", with no Retry
      await until(() => !!document.querySelector(".feed-info .feed-subs [role=status]"), 3000);
      const subsSec = document.querySelector<HTMLElement>(".feed-info .feed-subs");
      const subs = { h: subsSec?.querySelector("h4, .sec-h")?.textContent ?? null, note: subsSec?.querySelector("[role=status]")?.textContent ?? null,
        retry: [...(subsSec?.querySelectorAll("button") ?? [])].some((x) => x.textContent === "Retry") };
      check("create: its info panel reads 'Subscribers (0)' and 'Nobody is subscribed', with no Retry", subs.h === "Subscribers (0)" && subs.note === "Nobody is subscribed" && !subs.retry, subs);
      // its actions (K60 "Its menu"): Copy link and Copy mention; no Remove from list (the core does nothing for it)
      const acts = [...(document.querySelectorAll<HTMLElement>(".feed-info .feed-acts button"))].map((b) => b.textContent);
      check("create: its info panel offers Copy link and Copy mention, and no Remove from list", JSON.stringify(acts) === JSON.stringify(["Copy link", "Copy mention"]), acts);
      const info = document.querySelector<HTMLElement>(".feed-info")?.textContent ?? null;
      document.querySelector<HTMLElement>('.feed-info .profile-picture-button[aria-label="Change feed picture"]')?.click();
      await until(() => !!document.querySelector('.feed-info .feed-pic-edit [role="alert"]'), 2000);
      const alert = document.querySelector<HTMLElement>('.feed-info .feed-pic-edit [role="alert"]')?.textContent ?? null;
      [...(document.querySelectorAll<HTMLButtonElement>(".feed-info .feed-pic-edit button"))].find((x) => x.textContent?.trim() === "Cancel")?.click();
      await settle();
      check("create: its info panel opens with the name, and the picture's Change says 'Send the first post to create this feed, then change it.'", !!info?.includes("feed test") && alert === "Send the first post to create this feed, then change it.", { alert, info: info?.slice(0, 200) });
      await closeInfo();
      const back = { feed: view()?.dataset.feed ?? null, info: !!document.querySelector(".feed-info") };
      check("create: after its info panel closes the window is still on the new feed", back.feed === k && !back.info, back);
      const box = view()?.dataset.feed === k ? view()?.querySelector<HTMLTextAreaElement>("textarea") : null;
      if (box) { Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, "value")!.set!.call(box, "The first post of feed test"); box.dispatchEvent(new Event("input", { bubbles: true })); await settle(); }
      view()?.querySelector<HTMLButtonElement>(".sendbtn")?.click();
      const row = async () => (await api.feeds()).find((r) => r.key === k) ?? null;
      const posted = () => [...(view()?.querySelectorAll<HTMLElement>(".msg") ?? [])].some((m) => m.textContent?.includes("The first post of feed test"));
      const t = performance.now();
      while (performance.now() - t < 5000 && !((await row())?.pending_create === false && posted())) await sleep(100);
      await settle();
      const r = await row();
      const after = { listed: !!r, pending: r?.pending_create ?? null, feed: view()?.dataset.feed ?? null, posted: posted(), box: !!box };
      check("create: the first post from that box creates the feed: listed, not pending, and the window stays on it with the post", after.listed && after.pending === false && after.feed === k && after.posted, after);
      // K61: the feed exists now; the creator stays inspecting (the user 07:49:56Z), and Subscribe is on
      const subOn = { text: sub()?.textContent?.trim() ?? null, disabled: sub()?.disabled ?? null, title: sub()?.title ?? null };
      check("create: K61: after the first post Subscribe is on, with no reason", subOn.text === "Subscribe" && subOn.disabled === false && !subOn.title, subOn);
      return { head, after };
    },
    "create-info-stays": async () => {
      // desktop: the info panel stays open across feeds; open on a listed feed while you create another, it shows the
      // new one (its close rule compares within one feed: the new key has no row until the core answers)
      if (platform === "android") return { skipped: "android" };
      await open("shop-app");
      await openInfo();
      const k = await createFeed("info kept");
      await sleep(300);
      const info = document.querySelector<HTMLElement>(".feed-info")?.textContent ?? null;
      document.querySelector<HTMLElement>('.feed-info .profile-picture-button[aria-label="Change feed picture"]')?.click();
      await until(() => !!document.querySelector('.feed-info .feed-pic-edit [role="alert"]'), 2000);
      const alert = document.querySelector<HTMLElement>('.feed-info .feed-pic-edit [role="alert"]')?.textContent ?? null;
      [...(document.querySelectorAll<HTMLButtonElement>(".feed-info .feed-pic-edit button"))].find((x) => x.textContent?.trim() === "Cancel")?.click();
      await settle();
      const state = { feed: view()?.dataset.feed ?? null, info: info?.slice(0, 120) ?? null, alert };
      check("create: desktop: the info panel open on a listed feed stays open on the feed you create, with its name and the pending sentence",
        state.feed === k && !!info?.includes("info kept") && alert === "Send the first post to create this feed, then change it.", state);
      await closeInfo();
      return state;
    },
    "pending-discard": async () => {
      // K20: the core lists a pending feed while its first post is queued (store_feeds.rs `feeds`); discarding that post
      // takes it out of the list again, and the window stays open on its pending row (the mock sends at once, so the
      // list's side is shaped here: the core's own row as its list gives it while the post would be queued, still
      // `listed: false` (store_feeds.rs `feeds`: a pending feed's list row isn't on the hub's list yet)
      const k = await createFeed("held back");
      const realFeeds = api.feeds;
      const head = () => ({ feed: view()?.dataset.feed ?? null, name: text(".conv-head .name, .appbar .n .ell"), slug: text(".slug"), box: !!view()?.querySelector("textarea") });
      try {
        const row = await api.feedRow(k);
        api.feeds = async () => [...(await realFeeds()), ...(row ? [{ ...row }] : [])];
        deliver?.({ type: "feeds" }); await settle();
        const queued = head();
        api.feeds = realFeeds;
        deliver?.({ type: "feeds" }); await settle(); await sleep(300);
        const discarded = head();
        check("pending: while its queued first post lists it, the window shows the feed", queued.feed === k && queued.name === "held back" && queued.box, queued);
        check("pending: the first post discarded (the list holds it no more), the window stays open on its pending row, with the box", discarded.feed === k && discarded.name === "held back" && discarded.slug === "#held-back" && discarded.box, discarded);
        return { queued, discarded };
      } finally { api.feeds = realFeeds; }
    },
    "header-buttons": async () => {
      // K65 (the user 2026-12-19 08:38:13Z): after Subscribe the desktop header has the chat header's row, `history`
      // "Re-fetch posts", `copy` "Copy mention", `info`, `close` "Remove from list", with its class and icons; Android's
      // ⋮ menu of the open feed has Re-fetch posts. Copy mention and Remove from list are the list menu's entries. The
      // clipboard is a stand-in here (never the real one); loads, failures and removals are shaped on the mock's answers.
      const k = key("shop-app"), k2 = key("release-notes");
      await open("shop-app");
      const desktop = platform !== "android";
      // every toast by its id, from the toast store itself (a toast stays 2.6 s and Android's one .snack changes its
      // text): `hear()` starts a new action, and `said` holds only the toasts shown since
      const toastsById = new Map<number, string>();
      const Tap = () => { const l = useToasts(); useEffect(() => { for (const t of l) toastsById.set(t.id, t.text); }, [l]); return null; };
      const tapEl = document.createElement("div"); document.body.append(tapEl);
      const tapRoot = createRoot(tapEl); flushSync(() => tapRoot.render(<Tap />));
      let from = 0;
      const hear = () => { from = Math.max(0, ...toastsById.keys()) + 1; };
      const saidNow = () => [...toastsById].filter(([id]) => id >= from).map(([, t]) => t);
      const heard = (s: string) => until(() => saidNow().some((t) => t.includes(s)), 3000);
      const wrote: string[] = [];
      const clip = Object.getOwnPropertyDescriptor(navigator, "clipboard");
      Object.defineProperty(navigator, "clipboard", { configurable: true, value: { writeText: async (t: string) => { wrote.push(t); } } });
      const realExec = document.execCommand;
      document.execCommand = () => false;
      const realTl = api.feedTimeline, realOpen = api.feedOpen, realRemove = api.feedRemoveFromList, realFeeds = api.feeds;
      const sheet = () => document.querySelector<HTMLElement>('.sheet[aria-label="Feed menu"]');
      const btn = (title: string) => view()?.querySelector<HTMLButtonElement>(`.conv-head .icon-btn[title="${title}"]`) ?? null;
      // one action, wherever it is: the header's button on desktop, the ⋮ menu's entry on Android
      const press = async (desk: string, menu: string) => {
        if (desktop) { btn(desk)?.click(); await sleep(50); return; }
        document.querySelector<HTMLElement>('.appbar [aria-label="More"]')?.click();
        await until(() => !!sheet(), 3000);
        [...(sheet()?.querySelectorAll<HTMLElement>(".mi") ?? [])].find((b) => b.textContent === menu)?.click();
        await sleep(50);
        if (sheet()) { document.querySelector<HTMLElement>(".sheet-scrim")?.click(); }
      };
      const iconD = (n: "history" | "copy" | "info" | "close") => {
        const d = document.createElement("div"); document.body.append(d);
        const r = createRoot(d); flushSync(() => r.render(<Icon name={n} />));
        const v = d.querySelector("path")?.getAttribute("d") ?? null; r.unmount(); d.remove(); return v;
      };
      const out: Record<string, unknown> = {};
      try {
        if (desktop) {
          const sub = view()?.querySelector<HTMLElement>(".feed-sub");
          const row = [...(view()?.querySelectorAll<HTMLButtonElement>(".conv-head .icon-btn") ?? [])];
          const icons: Record<string, "history" | "copy" | "info" | "close"> = { "Re-fetch posts": "history", "Copy mention": "copy", "Feed info (Ctrl+I)": "info", "Remove from list": "close" };
          out.row = row.map((b) => ({ title: b.title, cls: b.className, after: !!sub && !!(sub.compareDocumentPosition(b) & Node.DOCUMENT_POSITION_FOLLOWING),
            d: !!icons[b.title] && b.querySelector("path")?.getAttribute("d") === iconD(icons[b.title]) }));
          const rows = out.row as { title: string; cls: string; after: boolean; d: boolean }[];
          check("K65: desktop: after Subscribe the header has Re-fetch posts, Copy mention, Feed info, Remove from list, in that order, with the chat header's class and icons",
            JSON.stringify(rows.map((r) => r.title)) === JSON.stringify(["Re-fetch posts", "Copy mention", "Feed info (Ctrl+I)", "Remove from list"]) && rows.every((r) => r.after && r.d && /^icon-btn( on)?$/.test(r.cls)), out.row);
        } else {
          const bar = [...(view()?.querySelectorAll<HTMLElement>(".appbar .icon-btn") ?? [])].map((b) => b.getAttribute("aria-label"));
          out.bar = bar;
          check("K65: Android: the app bar stays Back, Subscribe and ⋮ (the row's buttons are the desktop header's)", JSON.stringify(bar) === JSON.stringify(["Back", "More"]), bar);
        }

        // Re-fetch: it waits for the load to end and counts the posts the window holds that it didn't hold before; a
        // second press while it runs only says so. The newest post is held back until feedOpen; the load runs until told
        const newest = (await realTl(k)).posts.slice(-1)[0]?.id ?? "";
        let hide = true, running = false, fail: string | null = null;
        const opens: string[] = [];
        api.feedTimeline = async (kk: string) => {
          const t = await realTl(kk);
          if (kk !== k) return t;
          return { ...t, posts: hide ? t.posts.filter((p) => p.id !== newest) : t.posts, loading: running || t.loading, error: running ? null : fail ?? t.error };
        };
        api.feedOpen = async (kk: string) => { opens.push(kk); hide = false; await realOpen(kk); return api.feedTimeline(kk); };
        hear(); running = true;
        await press("Re-fetch posts", "Re-fetch posts");
        const began = await heard("Re-fetching posts from office");
        await press("Re-fetch posts", "Re-fetch posts");
        const again = await heard("Already re-fetching this feed's posts…");
        await sleep(200);
        const early = saidNow().some((t) => t.startsWith("Found") || t.startsWith("No missing"));
        running = false; deliver?.({ type: "feed", key: k });
        const found = await heard("Found 1 new post.");
        out.found = { began, again, early, found, opens: [...opens], said: saidNow() };
        check("K65: Re-fetch posts: 'Re-fetching posts from <hub>…', a second press says it runs, one load, and after it ends 'Found 1 new post.'",
          began && again && !early && found && opens.length === 1 && opens[0] === k, out.found);

        hear(); opens.length = 0; running = true; fail = "Couldn't reach office.";
        await press("Re-fetch posts", "Re-fetch posts");
        await heard("Re-fetching posts from office");
        running = false; deliver?.({ type: "feed", key: k });
        const failed = await heard("Couldn't reach office.");
        out.failed = { failed, said: saidNow() };
        check("K65: a Re-fetch whose load failed says the failure's own words", failed && !saidNow().some((t) => t.startsWith("Found") || t.startsWith("No missing")), out.failed);

        fail = null; hear(); opens.length = 0;
        await press("Re-fetch posts", "Re-fetch posts");
        const none = await heard("No missing posts found.");
        out.none = { none, opens: [...opens], said: saidNow() };
        check("K65: a Re-fetch that finds nothing new says 'No missing posts found.'", none && opens.length === 1, out.none);

        // a feed whose controls are off (`Feed.unavailable`): the press says that reason and asks nothing (K65, 09:21Z)
        const OFF = "office doesn't have feeds turned on.";
        api.feeds = async () => (await realFeeds()).map((r) => (r.key === k ? { ...r, unavailable: OFF } : r));
        deliver?.({ type: "feeds" }); await settle();
        hear(); opens.length = 0;
        await press("Re-fetch posts", "Re-fetch posts");
        const offSaid = await heard(OFF);
        await sleep(200);
        out.off = { offSaid, opens: [...opens], said: saidNow() };
        check("K65: on a feed whose controls are off, Re-fetch says that reason and asks nothing",
          offSaid && opens.length === 0 && !saidNow().some((t) => t.startsWith("Re-fetching") || t.startsWith("No missing") || t.startsWith("Found")), out.off);
        api.feeds = realFeeds; deliver?.({ type: "feeds" }); await settle();
        api.feedTimeline = realTl; api.feedOpen = realOpen;

        // Copy mention: the feed's @feed:<hub>/<slug> with "Mention copied"
        const mention = (await realFeeds()).find((r) => r.key === k)?.mention ?? "";
        hear();
        await press("Copy mention", "Copy mention");
        const copied = await heard("Mention copied");
        out.copy = { mention, wrote: [...wrote], copied };
        check("K65: Copy mention copies the feed's mention with 'Mention copied'", copied && !!mention.startsWith("@feed:") && JSON.stringify(wrote) === JSON.stringify([mention]), out.copy);

        if (desktop) {
          btn("Feed info (Ctrl+I)")?.click();
          const info = await until(() => !!document.querySelector(".feed-info"), 3000);
          check("K65: desktop: the info button opens the feed's info as before", info, { info });
          await closeInfo();
        }

        // Remove from list: a subscribed feed asks first (Cancel keeps it); an inspected one leaves the list and its window closes
        const removes: string[] = [];
        api.feedRemoveFromList = async (kk: string) => {
          removes.push(kk);
          api.feeds = async () => (await realFeeds()).filter((r) => r.key !== kk);
          deliver?.({ type: "feeds" });
        };
        await press("Remove from list", "Remove from list");
        const asked = await until(() => !!document.querySelector(".modal, [role=dialog]") && (document.querySelector(".modal, [role=dialog]")?.textContent ?? "").includes("Remove Shop app from your list?"), 3000);
        [...document.querySelectorAll<HTMLButtonElement>(".modal button, [role=dialog] button")].find((b) => b.textContent?.trim() === "Cancel")?.click();
        await settle();
        out.asked = { asked, removes: [...removes], feed: view()?.dataset.feed ?? null };
        check("K65: Remove from list on a subscribed feed asks first; Cancel keeps it and its window", asked && removes.length === 0 && view()?.dataset.feed === k, out.asked);
        await open("release-notes");
        await press("Remove from list", "Remove from list");
        const left = await until(() => view()?.dataset.feed !== k2, 3000);
        await settle();
        const gone = { left, removes: [...removes], dialog: !!document.querySelector(".modal, [role=dialog]"), feed: view()?.dataset.feed ?? null };
        out.left = gone;
        check("K65: Remove from list on an inspected feed removes it at once (no question) and its window closes", left && JSON.stringify(removes) === JSON.stringify([k2]) && !gone.dialog, gone);
        return out;
      } finally {
        tapRoot.unmount(); tapEl.remove();
        api.feedTimeline = realTl; api.feedOpen = realOpen; api.feedRemoveFromList = realRemove; api.feeds = realFeeds;
        if (clip) Object.defineProperty(navigator, "clipboard", clip); else delete (navigator as unknown as { clipboard?: unknown }).clipboard;
        document.execCommand = realExec;
        deliver?.({ type: "feeds" }); await settle();
      }
    },
    // the feed header fits its column with the info panel open, at 960 px: the name and status line truncate, then the
    // avatar hides, then Subscribe / Subscribed shows only its icon (label in its title and aria-label); the four icon
    // buttons never give way (ruling of the lead, option 1). The runner sizes the window, captures it and closes the info
    "header-narrow-sub": async () => headerFits("shop-app", "subscribed"),
    "header-narrow-inspect": async () => headerFits("release-notes", "inspecting"),
    "header-default": async () => {
      if (platform === "android") return { skipped: "android" };
      await open("shop-app"); await openInfo(); await settle();
      const h = view()?.querySelector<HTMLElement>(".conv-head");
      const sub = h?.querySelector<HTMLElement>(".feed-sub");
      const label = sub?.querySelector<HTMLElement>(".feed-sub-label");
      const shown = (el: Element | null | undefined) => !!el && getComputedStyle(el).visibility !== "hidden" && getComputedStyle(el).position !== "absolute" && (el as HTMLElement).offsetWidth > 0;
      const out = { width: window.innerWidth, label: label?.textContent ?? null, labelShown: shown(label), avatar: shown(h?.querySelector(".conv-av")) };
      check("header at the default 1180 px with the info panel open: nothing gives way (the avatar and Subscribed's label show)", out.width === 1180 && out.label === "Subscribed" && out.labelShown && out.avatar, out);
      // a feed has no presence: its status text starts at the name's left edge, with no empty dot slot (round 2, B)
      const nl = h?.querySelector(".n1 > .name")?.getBoundingClientRect().left ?? NaN, pt = h?.querySelector(".n2 > .ptext");
      const tl = pt ? (() => { const rg = document.createRange(); rg.selectNodeContents(pt); return rg.getBoundingClientRect().left; })() : NaN;
      const slot = pt ? getComputedStyle(pt, "::before").content : null;
      check("feed header: the status text starts at the name's left edge (no empty presence slot)", Math.abs(tl - nl) <= 0.5 && (slot === "none" || slot === "normal"), { nameLeft: nl, textLeft: tl, slot });
      return out;
    },
    // the chat/DM header takes the same steps (the user 2026-12-19 "Fix both the same way"); it has no labelled button,
    // so it stops after the avatar. 900 px with Contact info open overflows without them (measured: today it stops
    // fitting below 940 px)
    "chat-header-narrow": async () => {
      if (platform === "android") return { skipped: "android" };
      await openChat(MAYA_DM); await settle();
      const out = headNow();
      check("chat header at 900 px with Contact info open: every button lies inside the header and the header doesn't meet the panel", out.width === 900 && out.inside && out.apart && out.buttons >= 3, out);
      check("chat header at 900 px: nothing of the name's row runs over the buttons", out.hits, out);
      return out;
    },
    "chat-header-default": async () => {
      if (platform === "android") return { skipped: "android" };
      await openChat(MAYA_DM); await settle();
      const out = headNow();
      check("chat header at the default 1180 px with Contact info open: nothing gives way (the avatar shows)", out.width === 1180 && out.avatar && out.inside && out.apart, out);
      return out;
    },
    // the name row and the status line where they gave way wrongly (the lead's round 2): the feed at 1120 px read
    // "#shop-app" without its name and "Subscribed •"; at 1070 its Feed chip was cut to "Fe" and the hub chip to "v";
    // the chat at 990 px showed one letter of the name beside a whole Person chip
    "head-row-feed-1120": async () => headRow("feed", 1120),
    "head-row-feed-1070": async () => {
      const out = await headRow("feed", 1070);
      if (platform === "android") return out;
      // opened fresh (the feed, then its panel) the header takes the step the width gives, as when the window narrows
      // to it: 1070 px is step 2 (the avatar hidden, Subscribed its icon alone) with the name whole
      const h = headNow(), r = rowNow();
      check("feed header at 1070 px, the panel opened fresh: the step the width gives (avatar hidden, Subscribed only its icon) and the name whole", h.width === 1070 && !h.avatar && !h.label && r.nameFull, { ...h, nameW: r.nameW, nameFull: r.nameFull });
      return out;
    },
    "head-row-chat-990": async () => headRow("chat", 990),
    // a thread header (the lead's round 2, points 1 and 2): the chip shortens before it goes, the status first; the chip
    // (24.3 px: 14 px at 1.45 and its padding) and its focus ring are not cut by the row
    "head-row-thread-fits": async () => headRow("thread", W_THREAD_FITS, "fits"),
    "head-row-thread-short": async () => headRow("thread", W_THREAD_SHORT, "short"),
    "head-row-thread-kindoff": async () => headRow("thread", W_THREAD_KINDOFF, "kindoff"),
    "head-row-thread-gone": async () => headRow("thread", W_THREAD_GONE, "gone"),
    "head-row-thread-focus": async () => threadFocus(W_THREAD_FITS),
    "head-row-thread-focus-check": async () => threadFocusCheck(W_THREAD_FITS),
    "head-row-thread-tab": async () => headTab("thread", W_THREAD_GONE),
    "head-row-thread-band": async () => headBand(),
    "head-row-clip": async () => headClip(990),
    "header-pending": async () => {
      // K65: a feed that isn't created yet has Copy mention and info only (nothing to fetch or to remove); on Android its
      // ⋮ menu has Feed info and Copy mention
      const k = await createFeed("header probe");
      let got: unknown;
      if (platform !== "android") {
        got = [...(view()?.querySelectorAll<HTMLButtonElement>(".conv-head .icon-btn") ?? [])].map((b) => b.title);
        check("K65: desktop: a feed that isn't created yet has Copy mention and Feed info only", view()?.dataset.feed === k && JSON.stringify(got) === JSON.stringify(["Copy mention", "Feed info (Ctrl+I)"]), got);
      } else {
        document.querySelector<HTMLElement>('.appbar [aria-label="More"]')?.click();
        await until(() => !!document.querySelector('.sheet[aria-label="Feed menu"]'), 3000);
        got = [...(document.querySelector('.sheet[aria-label="Feed menu"]')?.querySelectorAll<HTMLElement>(".mi") ?? [])].map((b) => b.textContent);
        document.querySelector<HTMLElement>(".sheet-scrim")?.click(); await settle();
        check("K65: Android: the ⋮ menu of a feed that isn't created yet has Feed info and Copy mention only", view()?.dataset.feed === k && JSON.stringify(got) === JSON.stringify(["Feed info", "Copy mention"]), got);
      }
      return got;
    },
    "since-in-front": async () => {
      // K64: a post that arrives in front of the reader (the window read, following its end) isn't counted by "N unread
      // since you last looked", nor is a removed post. The mock has no unread left by now, so the timeline is shaped:
      // its newest post was unread when the reader came; then another sender's post arrives at the end, is withdrawn,
      // and the first is removed. The arrival itself goes through the view's own path (a `feed` event, a re-read).
      const k = key("shop-app");
      await open("shop-app");
      const realTl = api.feedTimeline;
      let front: "none" | "in" | "withdrawn" = "none", firstRemoved = false, firstId = "";
      api.feedTimeline = async (kk: string) => {
        const tl = await realTl(kk);
        if (kk !== k || !tl.posts.length) return tl;
        const last = tl.posts[tl.posts.length - 1];
        firstId = last.id;
        const posts = [...tl.posts.slice(0, -1), { ...last, was_unread: true, removed: firstRemoved || last.removed }];
        if (front !== "none") posts.push({ ...last, id: "front-1", seq: String(Number(last.seq) + 1), from: "maya.2b4d6f", author_ref: "front-ref",
          at: new Date().toISOString(), body: "A post that arrives while you read", unread: true, was_unread: true, removed: front === "withdrawn" });
        return { ...tl, posts };
      };
      const since = () => view()?.querySelector<HTMLElement>(".feed-since")?.textContent ?? null;
      const out: Record<string, unknown> = {};
      try {
        deliver?.({ type: "feed", key: k }); await settle();
        const t = tl(); if (t) { t.scrollTop = t.scrollHeight; t.dispatchEvent(new Event("scroll")); }
        await settle();
        out.before = since();
        front = "in"; deliver?.({ type: "feed", key: k }); await settle();
        out.arrived = { since: since(), shown: !!document.getElementById("m-front-1") };
        front = "withdrawn"; deliver?.({ type: "feed", key: k }); await settle();
        out.withdrawn = since();
        check("K64: a post that arrives in front of the reader isn't counted: the line keeps '1 unread since you last looked', also after it is withdrawn",
          out.before === "1 unread since you last looked" && (out.arrived as { since: string | null; shown: boolean }).since === "1 unread since you last looked"
          && (out.arrived as { shown: boolean }).shown && out.withdrawn === "1 unread since you last looked", out);
        firstRemoved = true; deliver?.({ type: "feed", key: k }); await settle();
        out.removed = { since: since(), first: firstId };
        check("K64: a removed post isn't counted: with none left there is no line", (out.removed as { since: string | null }).since === null, out);
      } finally { api.feedTimeline = realTl; deliver?.({ type: "feed", key: k }); await settle(); }
      return out;
    },
    "reopen-on-hub": async () => {
      // K62 (added 08:13Z): a read window whose last load failed asks feedOpen again on any hub's event. The
      // mock's loads never fail, so the failure is shaped here: the timeline answers the core's reason while `failing`
      const k = key("release-notes");
      await open("release-notes");
      const hub = (await api.feeds()).find((r) => r.key === k)?.hub ?? "";
      const realTl = api.feedTimeline, realOpen = api.feedOpen;
      const calls: string[] = [];
      let failing = true;
      api.feedTimeline = async (kk: string) => {
        const tl = await realTl(kk);
        return kk === k && failing ? { ...tl, error: "That feed's hub isn't connected on this device." } : tl;
      };
      api.feedOpen = (kk: string) => { calls.push(kk); return realOpen(kk); };
      const hasFocus = document.hasFocus.bind(document);
      const away = () => {
        if (platform === "android") Object.defineProperty(document, "visibilityState", { configurable: true, get: () => "hidden" });
        else document.hasFocus = () => false;
        window.dispatchEvent(new Event("blur")); document.dispatchEvent(new Event("visibilitychange"));
      };
      const back = () => {
        if (platform === "android") delete (document as unknown as { visibilityState?: string }).visibilityState;
        else document.hasFocus = hasFocus;
        window.dispatchEvent(new Event("focus")); document.dispatchEvent(new Event("visibilitychange"));
      };
      // the calls the delivered event itself makes: K62's retry runs inside the store's listener, so they are made
      // before deliver returns. A window of time would also catch the mock's own `hub` events (its lab hub retries
      // about every 17 s, mock.ts reconnect), which ask too, rightly
      const ev = async (e: Parameters<NonNullable<typeof deliver>>[0]) => { calls.length = 0; deliver?.(e); const made = [...calls]; await sleep(300); return made; };
      const out: Record<string, unknown> = { hub };
      try {
        deliver?.({ type: "feed", key: k }); await settle();
        out.own = await ev({ type: "hub", url: hub });
        out.other = await ev({ type: "hub", url: "https://elsewhere.example" });
        out.attached = await ev({ type: "attached" });
        check("K62: a read window whose load failed asks feedOpen again, once per event: its hub's, another hub's (a second address of it may be the one that connects) and attached",
          JSON.stringify(out.own) === JSON.stringify([k]) && JSON.stringify(out.other) === JSON.stringify([k]) && JSON.stringify(out.attached) === JSON.stringify([k]), out);
        away(); await settle();
        out.away = await ev({ type: "hub", url: hub });
        back(); await settle();
        failing = false; deliver?.({ type: "feed", key: k }); await settle();
        out.ok = await ev({ type: "hub", url: hub });
        check("K62: not read, or no error: the hub's event asks nothing", (out.away as string[]).length === 0 && (out.ok as string[]).length === 0, out);
      } finally { api.feedTimeline = realTl; api.feedOpen = realOpen; back(); failing = false; deliver?.({ type: "feed", key: k }); await settle(); }
      return out;
    },
    "stale": async () => {
      // K66 V5.3: the core's hole signal, `stale` on the feed's own event, asks feedOpen once at once in a window that is
      // being read; in one nobody reads it asks nothing, and the return to reading asks (K35). The event is delivered
      // here as the core sends it; the calls counted are the ones it makes before deliver returns (as reopen-on-hub)
      const k = key("release-notes");
      await open("release-notes");
      const realOpen = api.feedOpen;
      const calls: string[] = [];
      api.feedOpen = (kk: string) => { calls.push(kk); return realOpen(kk); };
      const hasFocus = document.hasFocus.bind(document);
      const away = () => {
        if (platform === "android") Object.defineProperty(document, "visibilityState", { configurable: true, get: () => "hidden" });
        else document.hasFocus = () => false;
        window.dispatchEvent(new Event("blur")); document.dispatchEvent(new Event("visibilitychange"));
      };
      const back = () => {
        if (platform === "android") delete (document as unknown as { visibilityState?: string }).visibilityState;
        else document.hasFocus = hasFocus;
        window.dispatchEvent(new Event("focus")); document.dispatchEvent(new Event("visibilitychange"));
      };
      const ev = async (e: Parameters<NonNullable<typeof deliver>>[0]) => { calls.length = 0; deliver?.(e); const made = [...calls]; await settle(); return made; };
      const out: Record<string, unknown> = {};
      try {
        out.read = await ev({ type: "feed", key: k, stale: true });
        out.plain = await ev({ type: "feed", key: k });
        check("K66: a stale feed event asks feedOpen once in a window being read; an ordinary one asks nothing",
          JSON.stringify(out.read) === JSON.stringify([k]) && (out.plain as string[]).length === 0, out);
        away(); await settle();
        out.away = await ev({ type: "feed", key: k, stale: true });
        calls.length = 0; back(); await settle();
        out.back = [...calls];
        check("K66: in a window nobody reads a stale event asks nothing, and the return to reading asks once",
          (out.away as string[]).length === 0 && JSON.stringify(out.back) === JSON.stringify([k]), out);
        return out;
      } finally { api.feedOpen = realOpen; back(); await settle(); }
    },
    "viewing": async () => {
      // K66 V7: the view tells the core which feed's window is on screen (open, and the document visible, focused or
      // not), or null: when the window opens, another feed takes its place, the window closes, and the document
      // becomes hidden or visible; also when the page goes (the app closes)
      const k = key("release-notes"), k2 = key("shop-app");
      const realViewing = api.feedViewing, realFeeds = api.feeds;
      const calls: (string | null)[] = [];
      api.feedViewing = async (kk: string | null) => { calls.push(kk); };
      const hasFocus = document.hasFocus.bind(document);
      const hide = () => { Object.defineProperty(document, "visibilityState", { configurable: true, get: () => "hidden" }); document.dispatchEvent(new Event("visibilitychange")); };
      const show = () => { delete (document as unknown as { visibilityState?: string }).visibilityState; document.dispatchEvent(new Event("visibilitychange")); };
      const last = () => calls[calls.length - 1];
      const out: Record<string, unknown> = {};
      try {
        // from another feed's window, so that this one really opens (the step before may have left it open)
        await open("shop-app"); calls.length = 0;
        await open("release-notes");
        out.open = [...calls];
        check("K66: an open feed's window on screen tells the core its key", last() === k, out.open);
        if (platform !== "android") {
          calls.length = 0; document.hasFocus = () => false; window.dispatchEvent(new Event("blur")); await settle();
          out.blur = [...calls];
          document.hasFocus = hasFocus; window.dispatchEvent(new Event("focus")); await settle();
        }
        calls.length = 0; hide(); await settle();
        out.hidden = [...calls];
        show(); await settle();
        out.shown = [...calls];
        check("K66: the document hidden tells the core null, visible again the key; on desktop focus alone changes nothing",
          JSON.stringify(out.hidden) === JSON.stringify([null]) && JSON.stringify(out.shown) === JSON.stringify([null, k]) && (platform === "android" || (out.blur as unknown[]).length === 0), out);
        calls.length = 0;
        await open("shop-app");
        out.replaced = [...calls];
        check("K66: another feed taking the window's place tells the core the new key last", last() === k2 && calls.lastIndexOf(k) === -1, out.replaced);
        calls.length = 0; window.dispatchEvent(new Event("pagehide")); await settle();
        out.pagehide = [...calls];
        check("K66: the page going (the app closing) tells the core null", JSON.stringify(out.pagehide) === JSON.stringify([null]), out.pagehide);
        // the calls reach the core in the order the view made them, one at a time (lead 09:44Z): the first answer is
        // held back while another feed takes the window's place; the second call waits for it
        let release: () => void = () => {};
        calls.length = 0;
        api.feedViewing = async (kk: string | null) => { calls.push(kk); if (calls.length === 1) await new Promise<void>((r) => { release = r; }); };
        await open("release-notes");
        const held = [...calls];
        release(); await settle();
        out.ordered = { held, after: [...calls] };
        check("K66: feedViewing calls go one at a time: the next is sent only when the one before has answered, and the core gets the view's last value last",
          held.length === 1 && calls.length >= 2 && last() === k && calls.indexOf(k) === calls.length - 1, out.ordered);
        api.feedViewing = async (kk: string | null) => { calls.push(kk); };
        await open("shop-app");
        // the window closes: the feed leaves the list (as Remove from list does), and its window is left
        calls.length = 0;
        api.feeds = async () => (await realFeeds()).filter((r) => r.key !== k2);
        deliver?.({ type: "feeds" });
        await until(() => view()?.dataset.feed !== k2, 3000); await settle();
        out.closed = [...calls];
        // null first; Android then goes back to the window before (release-notes), which is on screen again
        check("K66: the feed's window closing tells the core null", calls[0] === null && !calls.includes(k2) && (platform === "android" ? last() === k : last() === null), out.closed);
        return out;
      } finally {
        api.feedViewing = realViewing; api.feeds = realFeeds; document.hasFocus = hasFocus; show();
        deliver?.({ type: "feeds" }); await settle();
      }
    },
    "restart-restore": async () => {
      // K62: Hubchat starts again (the App mounted anew with no refresh state; the mock keeps its data as the core
      // does): the feed that was open comes back while the list holds it; a feed not created yet, with no post, doesn't.
      // The store stays loaded here, so the wait for the feeds to load is the Node test's (tools/last-chat.test.ts).
      const lastKey = "hubchat.lastchat." + me;
      const restart = async () => {
        root.unmount(); sessionStorage.clear();
        root = createRoot(document.getElementById("root")!); root.render(<App />);
        await sleep(400);
      };
      const k = key("shop-app");
      await open("shop-app");
      const kept = localStorage.getItem(lastKey);
      await restart();
      await until(() => view()?.dataset.feed === k && !!view()?.querySelector(".msg"), 4000);
      await settle();
      const back = { kept, feed: view()?.dataset.feed ?? null, name: text(".conv-head .name, .appbar .n .ell") };
      check("restart: K62: the feed that was open comes back, with its name", back.kept === k && back.feed === k && back.name === "Shop app", back);
      const p = await createFeed("not posted");
      const keptP = localStorage.getItem(lastKey);
      await restart(); await sleep(800); await settle();
      const none = { kept: keptP, feed: view()?.dataset.feed ?? null };
      check("restart: K62: a feed not created yet, with no post, doesn't come back", none.kept === p && none.feed === null, none);
      return { back, none };
    },
  };
  window.feedFixture = { checks, platform, head: () => headNow(), step: async (name) => { const f = steps[name]; if (!f) throw Error("no step " + name); return f(); } };
}
run().catch((e) => { window.feedFixtureError = String(e?.stack || e); });
