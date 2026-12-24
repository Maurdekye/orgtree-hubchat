// Mounted App, synthetic API only: Feeds B2 (Hubchat 1.9.0, Mail hub feeds; design rev 14 sections 5.1, 5.2, 5.4,
// 5.5). No native calls, files or network; the feed calls are answered here, deterministically.
// ?platform=desktop|android
// ?view= desktop: dir-pic | dir-pic-long | dir-pic-fail | newchat-pic | chip-unlisted | composer-pic | dir-feeds | dir-nofeeds | dir-twin | dir-unanswered | dir-all | chip | chip-picture | chip-menu | chip-pending | chip-focus | previews | list | list-remove | rows | rail | newchat | newchat-taken | newchat-one | newchat-step | newchat-step-one | newchat-found | composer | pending ;
//   android: dir-pic | newchat-pic | chip-unlisted | dir-feeds | chip-tap | chip-picture | list | newchat | newchat-step | newchat-found | composer | pending
import { createRoot } from "react-dom/client";
import { ChatRows } from "../src/components/ChatList";
import { CtxMenu } from "../src/components/CtxMenu";
import { NewChatResults } from "../src/components/NewChat";
import { Directory } from "../src/components/Directory";
import { PlatformCtx, Toasts } from "../src/components/ui";
import * as feedMention from "../src/components/FeedMention";
import { chatList } from "../src/lib/threads";
import App from "../src/App";
import { api, type Contact, type Feed, type FeedRef, type HubStatus, type Message } from "../src/api";
import { mockApi } from "../src/lib/mock";
import { FEED_REASONS } from "../src/lib/feedRefs";
import { feedKey } from "../src/lib/feedkey";
import { MOCK_FEEDS_HUB_ID } from "../src/lib/mockFeeds";

declare global { interface Window { feedsB2Zoom?: string; feedsB2Result?: { platform: string; view: string; checks: { name: string; ok: boolean; detail?: unknown }[]; calls: string[] }; feedsB2Error?: string; feedsB2WantForce?: boolean } }
const settle = () => new Promise<void>((r) => setTimeout(r, 70));
const settled = async (n = 4) => { for (let i = 0; i < n; i++) await settle(); };

const A = "wss://studio.invalid", B = "wss://lab.invalid";
const HA = "96f6f426-1c2b-4a5d-9e8f-0123456789ab", HB = "3e7a9b10-55aa-4c1d-8b2e-fedcba987654";
const ME = "scratch.abcdef", PAT = "pat.1a2b3c", BOB = "bob.222222";
const LATE = "@feed:96f6f426/late-feed", DESIGN = "@feed:96f6f426/design", SHOP = "@feed:96f6f426/shop-app", NOTES = "@feed:96f6f426/release-notes", MISSING = "@feed:96f6f426/no-such-feed", AMBIG = "@feed:96f6f4261/build", BARE = "@feed:design-review";
const UNAVAILABLE = "That feed's hub isn't connected on this device.";
const INCOMING = `Tracked in ${SHOP}, notes in ${NOTES}. Not here: ${MISSING} and ${AMBIG}. Bare: ${BARE}. Text: #release-notes and issue#12. Code: \`${SHOP}\`.`;

async function run() {
  // each view starts fresh: the views share one browser profile, and Hubchat reopens the chat that was open last
  // (lib/visibility.ts useLastChat), so a chip view's open chat would cover the next view's list
  localStorage.clear();
  const params = new URLSearchParams(location.search);
  const platform = params.get("platform") === "android" ? "android" : "desktop";
  const view = params.get("view") || "chip";
  const checks: { name: string; ok: boolean; detail?: unknown }[] = [], calls: string[] = [];
  const check = (name: string, ok: unknown, detail?: unknown) => checks.push({ name, ok: !!ok, ...(ok ? {} : { detail }) });
  if (view === "pending") { await pendingRow(platform, check); window.feedsB2Result = { platform, view, checks, calls }; return; }

  const contact = (address: string, name: string): Contact => ({ address, kind: "person", org_name: "", username: name, blurb: "", online: true, last_seen: null, hubs: [A], picture: null });
  const directory: Contact[] = [contact(ME, "Scratch"), contact(PAT, "Pat"), contact(BOB, "Bob")];
  const hub = (url: string, name: string, id: string): HubStatus => ({ url, name, state: "connected", error: null, retry_at_ms: null, max_attachment_bytes: 1 << 30, features: ["v2", "feeds"], hub_id: id, max_feed_history: 256 } as HubStatus);
  const hubs: HubStatus[] = [hub(A, "Studio", HA), params.get("onehub") === "1" ? { ...hub(B, "Lab", HB), features: ["v2"] } : hub(B, "Lab", HB),
    // twin=1: a second saved address of Studio (the same hub id)
    ...(params.get("twin") === "1" ? [hub("wss://studio-lan.invalid", "Studio LAN", HA)] : [])];
  const message = (peer: string, i: number, body: string, outgoing: boolean): Message => ({ id: peer + "-" + i, peer, outgoing, hub: A, body, kind: null, reply_to: null,
    created_at: new Date(1700000000000 + i * 60000).toISOString(), sent_at: null, received_at: null, state: outgoing ? "delivered" : "received", fetched_at: null, delivered_at: null, read_at: null, error: null, attachments: [] } as Message);
  const chat = (peer: string): Message[] => peer === PAT ? [message(PAT, 0, INCOMING, false), message(PAT, 1, "Lunch at noon?", false),
    { ...message(PAT, 2, `Agreed, ${NOTES} first.`, true), reply_to: PAT + "-0" }, message(PAT, 3, `See ${SHOP}.`, true),
    ...(view === "chip-picture" ? [message(PAT, 4, `Pictures: ${DESIGN}, ${SHOP} and ${BARE}.`, false)] : []),
    // all seen: the chat opens at its newest message, not at a first unread one far up
    ...(view === "chip-unlisted" ? [...Array.from({ length: 30 }, (_, i) => message(PAT, 10 + i, "Filler line " + i + ".\nA second line.", i % 2 === 0)), message(PAT, 40, `Have a look at ${LATE}.`, false)] : [])]
    .map((m) => (view === "chip-unlisted" ? { ...m, seen: true } as Message : m)) : [];
  const T = (min: number) => new Date(1700000000000 + min * 60000).toISOString();
  const refAnswer = (mention: string): FeedRef => {
    // K68: the hub's picture_at of a feed that isn't in the list (FeedRef.picture_at)
    const found = (slug: string, name: string | null, at: string | null = null): FeedRef => ({ mention, status: "found", key: "#" + HA + "/" + slug, hub: A, name, picture: null, picture_at: at, reason: null } as FeedRef);
    if (mention === SHOP) return found("shop-app", "Shop app");
    if (mention === DESIGN) return found("design", "Old design");
    if (mention === NOTES) return found("release-notes", null);
    if (mention === BARE) return found("design-review", "Design review", view === "chip-unlisted" ? T(5) : null);
    if (mention === LATE) return found("late-feed", "Late feed", T(7));
    if (mention === AMBIG) return { mention, status: "ambiguous", key: null, hub: null, name: null, picture: null, reason: null };
    return { mention, status: "missing", key: null, hub: null, name: null, picture: null, reason: null };
  };
  const feed = (slug: string, o: Partial<Feed>): Feed => ({ key: "#" + HA + "/" + slug, hub: A, hub_id: HA, slug, name: null, name_by: null, name_at: null, picture: null, picture_by: null, picture_at: null,
    state: "inspecting", listed: true, unread: 0, sort_at: null, last: null, mention: "@feed:96f6f426/" + slug, link: "hubchat://feed?hub=" + HA + "&feed=" + slug, pending_create: false, gone: false, unavailable: null, ...o } as Feed);
  const PIC = { picture_owner: null, revision: "r1", sha256: "feed-pic", width: 64, height: 64, bytes: 100 };
  const SHOP_FEED = feed("shop-app", { name: "Shop app", state: "subscribed", unread: 3, sort_at: T(30), last: { post_id: "p3", from: BOB, preview: "Receipts **done**", files: 0, at: T(30), removed: false, outgoing: false } });
  const DESIGN_FEED = feed("design", { name: "Design", state: "subscribed", unread: 0, sort_at: T(20), picture: PIC as Feed["picture"], last: { post_id: "p2", from: ME, preview: "", files: 2, at: T(20), removed: false, outgoing: true } });
  const NOTES_FEED = feed("release-notes", { state: "inspecting", unread: 0, sort_at: T(-30), last: { post_id: "p1", from: "docs.x.123456", preview: "4.13.0 notes are up", files: 0, at: T(-31), removed: false, outgoing: false } });
  let FEEDS = params.get("nofeeds") === "1" ? [] : [SHOP_FEED, DESIGN_FEED, NOTES_FEED];
  const picPng = (() => { const c = document.createElement("canvas"); c.width = c.height = 64; const g = c.getContext("2d")!; g.fillStyle = "#3a7bd5"; g.fillRect(0, 0, 64, 64); g.fillStyle = "#f6d365"; g.fillRect(0, 32, 64, 32); return c.toDataURL("image/png").slice(22); })();
  // K68: a feed that isn't in your list: its picture by picture_at; every picture request is counted (pics)
  const unlistedPng = (() => { const c = document.createElement("canvas"); c.width = c.height = 64; const g = c.getContext("2d")!; g.fillStyle = "#2e9e5b"; g.fillRect(0, 0, 64, 64); g.fillStyle = "#ffffff"; g.fillRect(16, 16, 32, 32); return c.toDataURL("image/png").slice(22); })();
  const pics: string[] = [];
  const held: (() => void)[] = [];
  const release = () => { for (const f of held.splice(0)) f(); };
  const hold = params.get("hold") === "1";
  Object.assign(api, mockApi, {
    state: async () => ({ ...await mockApi.state(), me: { id: "scratch", address: ME, name: "Scratch", about: "" }, hubs, platform, recovery_saved: true, file_background_hint: null }),
    directory: async () => directory,
    chats: async () => [{ peer: PAT, last: chat(PAT).at(-1), unread: 0, needs_answer: 0 }, { peer: BOB, last: { ...message(BOB, -10, "Older", false) }, unread: 0, needs_answer: 0 }],
    chat: async (p: string) => chat(p),
    message: async (id: string) => chat(PAT).find((m) => m.id === id) ?? null, picture: async () => null,
    replies: async (peer: string, id: string) => chat(peer).filter((m) => m.reply_to === id),
    transfers: async () => ({ rows: [], next: null }), onEvent: async () => () => {},
    openDm: async (p: string) => { calls.push("open:" + p); }, markRead: async () => {}, draft: async () => "", setDraft: async () => {}, draftAnswers: async () => ({ replies: [], picks: {} }),
    setupStatus: async () => null, sendRoute: async () => ({ pinned: null, automatic: A, next: A, hubs: [] }),
    loadOlder: async () => ({ added: 0, more: [], unreachable: [] }),
    feeds: async () => FEEDS, threads: async () => [],
    feedRemoveFromList: async (key: string) => { calls.push("remove:" + key); },
    feedRefs: async (refs: { mention: string; via?: string | null }[]) => {
      calls.push("feedRefs:" + refs.map((r) => r.mention + "@" + (r.via ?? "")).sort().join(","));
      if (hold) await new Promise<void>((r) => { held.push(r); });
      return refs.map((r) => refAnswer(r.mention));
    },
    openFeed: async (hubUrl: string, slug: string, create = false, name: string | null = null) => { calls.push("openFeed:" + hubUrl + "/" + slug + (create ? ":create:" + name : ""));
      if (slug === "taken-name" && !create) return { result: "unavailable", reason: UNAVAILABLE }; return { result: "opened", feed: { key: "#" + (hubUrl === B ? HB : HA) + "/" + slug } }; },
    feedSubscribe: async () => { calls.push("subscribe"); return { added: 0, were_unread: 0 }; },
    findFeeds: async (q: string) => {
      calls.push("find:" + q);
      if (view.startsWith("dir")) {
        // the Directory (the user's 14:15:55Z request): Studio has four feeds, Lab one; with onehub=1 Lab has no feeds
        const AT: Record<string, string | null> = { "design-review": T(5), "lab-notes": T(6), zines: null, "archive-2019": T(8) };
        const hit = (hubUrl: string, hubId: string, slug: string, name: string | null, listed: boolean, state = "inspecting") =>
          ({ key: "#" + hubId + "/" + slug, hub: hubUrl, hub_id: hubId, slug, name, picture: slug === "design" ? PIC : null, picture_at: listed ? null : slug in AT ? AT[slug] : T(100 + Number(slug.slice(5))), listed, state, mention: "@feed:" + hubId.slice(0, 8) + "/" + slug });
        // unanswered=1: Lab has feeds but its answer failed
        const one = params.get("onehub") === "1", down = params.get("unanswered") === "1";
        const qq = q.trim().replace(/^#/, "").toLowerCase();
        const all = [hit(A, HA, "design", "Design", true, "subscribed"), hit(A, HA, "shop-app", "Shop app", true, "subscribed"), hit(A, HA, "design-review", "Design review", false), hit(A, HA, "zines", null, false),
          ...(one || down ? [] : [hit(B, HB, "lab-notes", "Lab notes", false)]),
          // long=1: forty more feeds on Studio that aren't in your list, each with a picture
          ...(params.get("long") === "1" ? Array.from({ length: 40 }, (_, i) => hit(A, HA, "feed-" + String(i + 1).padStart(2, "0"), "Feed " + String(i + 1).padStart(2, "0"), false)) : []),
          // past Studio's first page: only a search reaches it
          ...(qq ? [hit(A, HA, "archive-2019", "Archive 2019", false)] : [])];
        return { hits: all.filter((h) => h.slug.startsWith(qq) || (h.name ?? "").toLowerCase().startsWith(qq)),
          unavailable: one ? [{ hub: B, reason: "Lab has no feeds (it needs Mail hub 2.11.0 or later)." }] : down ? [{ hub: B, reason: "Lab didn't answer." }] : [] };
      }
      const all = [
        { key: DESIGN_FEED.key, hub: A, hub_id: HA, slug: "design", name: "Design", picture: null, listed: true, state: "subscribed", mention: DESIGN_FEED.mention },
        { key: "#" + HA + "/design-review", hub: A, hub_id: HA, slug: "design-review", name: "Design review", picture: null, picture_at: view === "newchat-pic" || view === "composer-pic" ? T(5) : null, listed: false, state: "inspecting", mention: "@feed:96f6f426/design-review" },
        // composer-pic: a found feed without a picture (picture_at null)
        ...(view === "composer-pic" ? [{ key: "#" + HA + "/design-zines", hub: A, hub_id: HA, slug: "design-zines", name: "Design zines", picture: null, picture_at: null, listed: false, state: "inspecting", mention: "@feed:96f6f426/design-zines" }] : []),
      ];
      const qq = q.toLowerCase();
      return { hits: all.filter((h) => h.slug.startsWith(qq) || (h.name ?? "").toLowerCase().startsWith(qq)), unavailable: [] };
    },
    resolveFeed: async (hubUrl: string, slug: string) => { calls.push("resolve:" + hubUrl + "/" + slug); return slug === "taken-name" ? { result: "opened", feed: { ...feed("taken-name", { hub: hubUrl, listed: false }) } } : { result: "missing" }; },
    feedPicture: async (key: string, at?: string | null) => {
      pics.push("pic:" + key.split("/").pop() + (at === undefined || at === null ? "" : "@" + at));
      if (key === DESIGN_FEED.key) return { ...PIC, data: picPng };
      if (!at) return null;
      if (params.get("fail") === "1" && key.endsWith("/design-review")) throw "the hub didn't answer";
      return { picture_owner: null, revision: "r-" + at, sha256: "u-" + key, width: 64, height: 64, bytes: 100, data: unlistedPng };
    },
  });
  const root = createRoot(document.getElementById("root")!);
  if (view === "rows") {
    const { rows } = chatList({ chats: [], threads: [], feeds: FEEDS, open: null, folded: new Set(), draft: null, filter: "all", q: "", name: (a) => a, agent: () => false });
    root.render(<PlatformCtx.Provider value="desktop"><div className="side"><div className="clist"><ChatRows rows={rows} selected={null} onOpen={(k) => calls.push("onOpen:" + k)} onOpenFeed={(k) => calls.push("onOpenFeed:" + k)} /></div></div><CtxMenu /></PlatformCtx.Provider>);
  } else if (view.startsWith("dir")) {
    root.render(<PlatformCtx.Provider value={platform}><Directory onOpen={(a) => calls.push("onOpen:" + a)} onOpenFeed={(k: string) => calls.push("onOpenFeed:" + k)} onClose={() => {}} onBack={() => {}} /><Toasts /></PlatformCtx.Provider>);
    const { refreshAll } = await import("../src/lib/store");
    await refreshAll();
  } else if (view.startsWith("newchat")) {
    const q = params.get("q") ?? "Shop app";
    root.render(<PlatformCtx.Provider value={platform}><div className="modal"><div className="modal-b"><div className="nc-res"><NewChatResults q={q} r={null} onOpen={(a) => calls.push("onOpen:" + a)} onDirectory={() => {}} onOpenFeed={(k) => calls.push("onOpenFeed:" + k)} /></div></div></div><Toasts /></PlatformCtx.Provider>);
    // the store's hubs (the results read them from the snapshot)
    const { refreshAll } = await import("../src/lib/store");
    await refreshAll();
  } else root.render(<App />);
  await settled(2);
  const click = async (e: Element | null | undefined) => { (e as HTMLElement | null | undefined)?.click(); await settled(2); };
  const row = (name: string) => [...document.querySelectorAll(".crow")].find((e) => e.querySelector(".crow-name")?.textContent === name);
  if (view.startsWith("chip") || view.startsWith("composer") || view === "previews") { await click(row("Pat")); await settled(4); } else await settled(4);

  const chip = (token: string, dir = "in") => document.querySelector<HTMLElement>(`.msg.${dir} .mtext a.fref[data-oref="${token}"]`);
  const shown = (a: HTMLElement | null) => { const n = a?.querySelector(".fname"); return n ? getComputedStyle(n, "::before").content : null; };
  const letters = (a: HTMLElement | null) => { const n = a?.querySelector(".fav"); return n ? getComputedStyle(n, "::before").content : null; };
  const hiddenToken = (a: HTMLElement | null, token: string) => { const t = a?.querySelector<HTMLElement>(".otok"); return !!t && t.textContent === token && t.getBoundingClientRect().width <= 1; };
  const toasts = () => [...document.querySelectorAll(".toast, .snack")].map((t) => t.textContent ?? "");
  const menuItems = () => [...document.querySelectorAll(".pop.ctx .mi")].map((b) => ({ text: b.textContent ?? "", off: (b as HTMLButtonElement).disabled || b.getAttribute("aria-disabled") === "true" }));
  const rightClick = async (e: HTMLElement | null) => { if (!e) return; const r = e.getBoundingClientRect(); e.dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, cancelable: true, clientX: r.x + 4, clientY: r.y + 4, button: 2 })); await settled(2); };
  const closeMenu = async () => { window.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true })); await settled(1); };
  const cssVar = (name: string) => { const p = document.createElement("span"); p.style.color = `var(${name})`; document.body.append(p); const c = getComputedStyle(p).color; p.remove(); return c; };

  // ---- the Directory's Feeds filter (the user's request 2026-12-19 14:15:55Z, the coordinator's rulings)
  const kindChips = () => [...document.querySelectorAll<HTMLElement>(".fchip:not(.hubf)")];
  const hubChip = (name: string) => [...document.querySelectorAll<HTMLElement>(".fchip.hubf")].find((b) => b.textContent === name);
  const feedRows = () => [...document.querySelectorAll<HTMLElement>(".nc-row.nc-feed")];
  const feedNames = () => feedRows().map((r) => r.querySelector(".t1")?.textContent ?? "");
  const contactRows = () => document.querySelectorAll(".nc-row.dir-row").length;
  const finds = () => calls.filter((c) => c.startsWith("find:"));
  const typeSearch = async (text: string) => {
    const box = document.querySelector<HTMLInputElement>(".dir-tools input, .to-field input");
    if (!box) return;
    Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(box, text);
    box.dispatchEvent(new Event("input", { bubbles: true }));
    await settled(6);
  };
  const subLine = () => (document.querySelector(".modal-h .dim, .appbar .sub")?.textContent ?? "");
  // ---- K68: a feed that isn't in your list shows its picture (the coordinator's ruling 14:50:57Z; clarification K68)
  const picRow = (name: string) => feedRows().find((r) => r.querySelector(".t1")?.textContent === name);
  const imgOf = (r: Element | null | undefined) => r?.querySelector<HTMLImageElement>(".av.k-feed img") ?? null;
  const asked = (slug: string) => pics.filter((p) => p.startsWith("pic:" + slug + "@")).length;
  const askedSlugs = () => pics.filter((p) => p.includes("@")).map((p) => p.slice(4, p.indexOf("@")));
  const feedsChip = () => kindChips().find((b) => b.textContent === "Feeds");
  // a row or chip on screen asks after a short while (useOnScreen); wait for it, up to 3 s
  const until = async (ok: () => unknown) => { for (let i = 0; i < 40 && !ok(); i++) await settle(); await settled(2); };
  if (view === "dir-pic") {
    await click(feedsChip()); await until(() => imgOf(picRow("Lab notes")));
    check("the Directory: a feed that isn't in your list shows its picture", imgOf(picRow("Design review"))?.src.endsWith(unlistedPng) && imgOf(picRow("Lab notes"))?.src.endsWith(unlistedPng), { pics, html: picRow("Design review")?.outerHTML });
    check("asked once each, by the hub's picture_at", JSON.stringify(pics.filter((p) => p.includes("@")).sort()) === JSON.stringify(["pic:design-review@" + T(5), "pic:lab-notes@" + T(6)]), pics);
    check("a feed whose picture_at is null asks nothing and shows its initials", !pics.some((p) => p.startsWith("pic:zines")) && !imgOf(picRow("#zines")) && (picRow("#zines")?.querySelector(".av")?.textContent ?? "") !== "", { pics, html: picRow("#zines")?.outerHTML });
    check("a feed of the list is drawn as before (its picture by its metadata, no time)", imgOf(picRow("Design"))?.src.endsWith(picPng) && !pics.some((p) => p.startsWith("pic:design@")), pics);
    const n = pics.length;
    await click(kindChips().find((b) => b.textContent === "All")); await click(feedsChip()); await settled(4);
    check("rows mounted again ask nothing more for pictures already shown", pics.length === n && imgOf(picRow("Design review"))?.src.endsWith(unlistedPng), pics);
    window.feedsB2Zoom = ".nc-row.nc-feed";
  } else if (view === "dir-pic-long") {
    await click(feedsChip()); await settled(8);
    const rows = feedRows();
    const slugOf = (r: Element) => /#([\w-]+)/.exec(r.querySelector(".t2")?.textContent ?? "")?.[1] ?? "";
    let scroller: HTMLElement | null = rows[0]?.parentElement ?? null;
    while (scroller && !(scroller.scrollHeight > scroller.clientHeight + 4 && /auto|scroll/.test(getComputedStyle(scroller).overflowY))) scroller = scroller.parentElement;
    const visible = () => { const s = scroller!.getBoundingClientRect(); return feedRows().filter((r) => { const b = r.getBoundingClientRect(); return b.bottom > Math.max(s.top, 0) && b.top < Math.min(s.bottom, innerHeight); }).map(slugOf); };
    const first = askedSlugs(), seen = visible();
    check("a long list asks only for the rows on screen", !!scroller && first.length > 0 && first.every((s) => seen.includes(s)) && !first.includes("feed-40"), { first, seen, rows: rows.length, scroller: !!scroller });
    // the dwell (ON_SCREEN_MS): stop with feed-20 on screen for two animation frames, then go on to the bottom
    const frame = () => new Promise<void>((r) => requestAnimationFrame(() => r()));
    feedRows().find((r) => slugOf(r) === "feed-20")?.scrollIntoView({ block: "center" });
    await frame(); const middle = visible(); await frame();
    scroller!.scrollTop = scroller!.scrollHeight; await settled(6);
    const later = askedSlugs(), bottom = visible();
    check("a row on screen for a moment (two frames) asks nothing", middle.includes("feed-20") && !bottom.includes("feed-20") && !later.includes("feed-20"), { middle, bottom, later });
    check("more as the list scrolls, only for the rows on screen", later.length > first.length && later.includes("feed-40") && later.slice(first.length).every((s) => bottom.includes(s)), { later, bottom });
    scroller!.scrollTop = 0; await settled(4);
    check("never twice for the same picture_at", askedSlugs().length === new Set(askedSlugs()).size && askedSlugs().length === later.length, pics);
  } else if (view === "dir-pic-fail") {
    await click(feedsChip()); await until(() => asked("design-review"));
    check("a request that fails leaves the initials", asked("design-review") === 1 && !imgOf(picRow("Design review")) && (picRow("Design review")?.querySelector(".av")?.textContent ?? "") !== "", { pics, html: picRow("Design review")?.outerHTML });
    // a hub with feeds comes: every picture of the window is looked at again
    hubs.push({ ...hubs[0], url: "wss://third.invalid", name: "Third", hub_id: "0d0d0d0d-1111-4222-8333-444455556666" } as HubStatus);
    const { refreshAll } = await import("../src/lib/store");
    await refreshAll(); await settled(6);
    check("it isn't repeated while the row stays mounted", asked("design-review") === 1, pics);
    // the row goes (a search that matches nothing) and comes back
    await typeSearch("zzz"); await typeSearch(""); await until(() => asked("design-review") > 1);
    check("it is tried again when the row is mounted anew", asked("design-review") === 2 && !!picRow("Design review"), pics);
  } else if (view === "newchat-pic") {
    await until(() => document.querySelector(".nc-row.nc-feed .av.k-feed img[src$='" + unlistedPng.slice(-12) + "']"));
    const r = [...document.querySelectorAll<HTMLElement>(".nc-row.nc-feed")].find((e) => e.querySelector(".t1")?.textContent === "Design review");
    check("New chat: a found feed that isn't in your list shows its picture", imgOf(r)?.src.endsWith(unlistedPng), { pics, html: r?.outerHTML });
    check("asked once, by its picture_at", JSON.stringify(pics.filter((p) => p.includes("@"))) === JSON.stringify(["pic:design-review@" + T(5)]), pics);
    window.feedsB2Zoom = ".nc-row.nc-feed";
  } else if (view === "chip-unlisted") {
    // the chat settles at its newest message; then its chip's picture (up to 3 s)
    for (let i = 0; i < 40 && !chip(LATE)?.querySelector(".fav img"); i++) await settle();
    const late = chip(LATE);
    const lateImg = late?.querySelector<HTMLImageElement>(".fav img");
    check("a chip of a feed that isn't in your list shows its picture", !!lateImg && lateImg.src.endsWith(unlistedPng) && !late?.querySelector(".fav")?.hasAttribute("data-initials"), { pics, html: late?.outerHTML });
    const tl = document.querySelector<HTMLElement>(".timeline");
    check("a chip far up the timeline asks nothing", asked("late-feed") === 1 && asked("design-review") === 0, { pics, timeline: tl && [tl.scrollTop, tl.scrollHeight, tl.clientHeight] });
    chip(BARE)?.scrollIntoView({ block: "center" }); await until(() => chip(BARE)?.querySelector(".fav img"));
    check("scrolled to, it asks once and shows its picture", asked("design-review") === 1 && !!chip(BARE)?.querySelector<HTMLImageElement>(".fav img")?.src.endsWith(unlistedPng), { pics, html: chip(BARE)?.outerHTML });
    late?.scrollIntoView({ block: "center" }); await settled(2);
    window.feedsB2Zoom = 'a.fref[data-oref="' + LATE + '"]';
  } else if (view === "dir-feeds") {
    const labels = kindChips().map((b) => b.textContent);
    check("a Feeds chip follows the kinds, after Systems", labels.at(-1) === "Feeds" && labels.indexOf("Feeds") === labels.indexOf(labels.includes("Systems") ? "Systems" : "Agents") + 1, labels);
    // All shows feeds too, so the visit's one search starts with the Directory
    const before = 0;
    await click(kindChips().find((b) => b.textContent === "Feeds"));
    await settled(6);
    check("Feeds lists the feeds on your hubs and no contacts", contactRows() === 0 && JSON.stringify(feedNames()) === JSON.stringify(["Design", "Shop app", "Design review", "#zines", "Lab notes"]), { names: feedNames(), contacts: contactRows() });
    check("one feed search for the visit, with nothing typed (each hub's list once)", JSON.stringify(finds().slice(before)) === JSON.stringify(["find:"]), finds());
    check("the header counts feeds", /5 feeds on your hubs/.test(subLine()), subLine());
    const design = feedRows()[0];
    check("a feed's row: its hexagon with its picture, its state badge when in your list, #slug and the hub", !!design?.querySelector(".av.k-feed img") && !!design?.querySelector(".fst.sub") && /#design/.test(design?.querySelector(".t2")?.textContent ?? "") && !!design?.querySelector(".t2 .hubchip"), design?.outerHTML);
    await click(hubChip("Lab"));
    check("the hub filter narrows the feeds, asking nothing more", JSON.stringify(feedNames()) === JSON.stringify(["Lab notes"]) && finds().length === before + 1, { names: feedNames(), finds: finds() });
    await click(hubChip(platform === "android" ? "All hubs" : "All"));
    await typeSearch("des");
    check("the search matches a feed's name or slug, one search per typed pause", JSON.stringify(feedNames()) === JSON.stringify(["Design", "Design review"]) && JSON.stringify(finds().slice(before)) === JSON.stringify(["find:", "find:des"]), { names: feedNames(), finds: finds() });
    check("the header keeps the visit's total while typing", /5 feeds on your hubs/.test(subLine()), subLine());
    await click(feedRows()[1]);
    await settled(3);
    check("a click opens the feed, inspected, as elsewhere", calls.includes("openFeed:" + A + "/design-review") && calls.includes("onOpenFeed:#" + HA + "/design-review") && !calls.includes("subscribe"), calls);
    // the hub matches a prefix only and answers after the pause: the rows narrow before it, by any part of a name
    const box = document.querySelector<HTMLInputElement>(".dir-tools input, .to-field input")!;
    Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(box, "notes");
    box.dispatchEvent(new Event("input", { bubbles: true }));
    await settle();
    check("typing narrows at once, by any part of a name", JSON.stringify(feedNames()) === JSON.stringify(["Lab notes"]), feedNames());
    await typeSearch("arch");
    check("the hub's search adds feeds past each hub's first page, once", JSON.stringify(feedNames()) === JSON.stringify(["Archive 2019"]), feedNames());
  } else if (view === "dir-nofeeds") {
    await click(kindChips().find((b) => b.textContent === "Feeds"));
    await settled(6);
    const text = document.querySelector(".dir-list, .scr-body")?.textContent ?? "";
    check("a hub without feeds adds nothing and says nothing", JSON.stringify(feedNames()) === JSON.stringify(["Design", "Shop app", "Design review", "#zines"]) && !text.includes("Mail hub 2.11.0"), { names: feedNames(), text });
  } else if (view === "dir-twin") {
    await click(kindChips().find((b) => b.textContent === "Feeds"));
    await settled(6);
    await click(hubChip("Studio LAN"));
    check("a hub chip filters by the hub, whichever of its addresses", JSON.stringify(feedNames()) === JSON.stringify(["Design", "Shop app", "Design review", "#zines"]), feedNames());
  } else if (view === "dir-unanswered") {
    await click(kindChips().find((b) => b.textContent === "Feeds"));
    await settled(6);
    const text = document.querySelector(".dir-list")?.textContent ?? "";
    check("a hub that didn't answer says so in the Feeds list, as New chat does", text.includes("Lab: Lab didn't answer.") && !text.includes("No feeds on your hubs yet"), text);
  } else if (view === "dir-all") {
    const secs = () => [...document.querySelectorAll(".nc-sec")].map((e) => e.textContent ?? "");
    check("All has a Feeds section after the people", secs().at(-1) === "Feeds · 5" && secs().length > 1 && contactRows() > 0, secs());
    await typeSearch("shop");
    check("a search under All finds feeds too", JSON.stringify(feedNames()) === JSON.stringify(["Shop app"]) && secs().at(-1) === "Feeds · 1", { names: feedNames(), secs: secs() });
    check("the header still counts contacts", /on your 2 hubs/.test(subLine()), subLine());
  } else if (platform === "desktop" && view === "chip") {
    const shop = chip(SHOP), notes = chip(NOTES), missing = chip(MISSING), ambig = chip(AMBIG), bare = chip(BARE);
    check("one feedRefs request for the message's chips, each with the hub that carried it", calls.filter((c) => c.startsWith("feedRefs:")).some((c) => c === "feedRefs:" + [AMBIG, BARE, MISSING, NOTES, SHOP].map((m) => m + "@" + A).sort().join(",")), calls);
    check("a feed that opens shows its display name in a chip with its hexagon's letters", !!shop?.classList.contains("on") && shown(shop) === '"Shop app"' && letters(shop) === '"SA"', shop?.outerHTML);
    check("a feed with no display name shows #slug, letters from the slug", !!notes?.classList.contains("on") && shown(notes) === '"#release-notes"' && letters(notes) === '"RN"', notes?.outerHTML);
    check("a bare @feed:<slug> resolves on the message's hub and shows as a chip", !!bare?.classList.contains("on") && shown(bare) === '"Design review"', bare?.outerHTML);
    check("the token stays the link's text, out of sight", hiddenToken(shop, SHOP) && hiddenToken(notes, NOTES), shop?.outerHTML);
    check("the hover: #slug, via the hub, Open feed", shop?.title === "#shop-app · via Studio · Open feed", shop?.title);
    const s = shop && getComputedStyle(shop);
    check("the chip has pointed ends (a hexagonal clip) and the feed tint", !!s && /polygon\(/.test(s.clipPath) && s.backgroundColor === cssVar("--k-feed") && s.color === cssVar("--k-feed"), s && { clip: s.clipPath, bg: s.backgroundColor });
    const fav = shop?.querySelector<HTMLElement>(".fav"), f = fav && getComputedStyle(fav);
    check("the small avatar is the list's hexagon", !!f && /data:image\/svg\+xml/.test(f.maskImage || f.webkitMaskImage || (f as unknown as Record<string, string>)["-webkit-mask-image"] || ""), f && (f.maskImage || f.webkitMaskImage));
    const size = parseFloat(getComputedStyle(shop!.closest(".mtext")!).fontSize);
    check("the chip scales with the text: 1.6 times its font size high", !!shop && Math.abs(shop.getBoundingClientRect().height - 1.6 * 0.92 * size) < 1.5, { h: shop?.getBoundingClientRect().height, size });
    check("a feed that doesn't exist: muted, the grey dot, the reason on hover", !!missing?.classList.contains("off") && !!missing.querySelector(".fmark.mdot") && !missing.querySelector(".fav")
      && missing.title === FEED_REASONS.missing && shown(missing) === '"#no-such-feed"' && getComputedStyle(missing).cursor !== "pointer", missing?.outerHTML);
    check("an ambiguous hub part says so on hover", !!ambig?.classList.contains("off") && ambig.title === FEED_REASONS.ambiguous, ambig?.outerHTML);
    check("a sent message's mention is a chip too", !!chip(SHOP, "out")?.classList.contains("on"), chip(SHOP, "out")?.outerHTML);
    const outChip = chip(SHOP, "out");
    check("a sent message's open chip shows its name in the feed tint, as a received one's", !!outChip && getComputedStyle(outChip).color === cssVar("--k-feed") && getComputedStyle(outChip).color === getComputedStyle(shop!).color, outChip && [getComputedStyle(outChip).color, cssVar("--k-feed")]);
    const msgs = [...document.querySelectorAll(".msg")], withTokens = msgs.filter((m) => m.querySelector("a.fref")).length;
    const listeners = (feedMention as Record<string, unknown>).feedMentionListeners as (() => number) | undefined;
    check("only the messages with feed mentions listen for the core's answers", withTokens > 0 && withTokens < msgs.length && listeners?.() === withTokens, { listeners: listeners?.(), withTokens, messages: msgs.length });
    const code = [...document.querySelectorAll(".msg.in .mtext code")].find((c) => c.textContent === SHOP);
    check("a mention in code stays code", !!code && !code.querySelector("a"), code?.outerHTML);
    const text = [...document.querySelectorAll(".msg.in .mtext")].map((e) => e.innerHTML).join("");
    const tokens = [...document.querySelectorAll<HTMLElement>(".msg.in .mtext a.fref")].map((a) => a.dataset.oref ?? "");
    const plain = [...document.querySelectorAll(".msg.in .mtext")].map((e) => e.textContent ?? "").join(" ");
    check("#word and issue#12 stay text", tokens.every((t) => t.startsWith("@feed:")) && plain.includes("#release-notes and issue#12"), { tokens, text: text.slice(0, 200) });
    const body = document.querySelector(".msg.in .mtext");
    const sel = getSelection()!; const range = document.createRange(); if (body) range.selectNodeContents(body); sel.removeAllRanges(); sel.addRange(range);
    const copied = sel.toString().replace(/\s+/g, " "); sel.removeAllRanges();
    check("a selection copies the mentions as written, never the names or letters", copied.includes(`Tracked in ${SHOP}, notes in ${NOTES}.`) && !copied.includes("Shop app") && !copied.includes("SA"), copied);
    await click(missing);
    check("clicking a chip that can't open opens nothing", !calls.some((c) => c.startsWith("openFeed:")) && !toasts().length, { calls, toasts: toasts() });
    await click(shop);
    check("clicking a chip opens the feed inspected, never subscribed", calls.includes("openFeed:" + A + "/shop-app") && !calls.includes("subscribe"), calls);
  } else if (view === "chip-picture") {
    // the user's alpha.5 report (2026-12-19): a feed's chip showed its initials and its old name, though the feed had a
    // picture. The core kept its first answer for the chip ("Old design", no picture); the list holds the feed as it is.
    const pic = chip(DESIGN);
    pic?.scrollIntoView({ block: "center" });
    await settled(3);
    const img = pic?.querySelector<HTMLImageElement>(".fav img");
    check("a mention of a feed with a picture draws the picture in its hexagon", !!img && img.src.endsWith(picPng) && !pic?.querySelector(".fav")?.hasAttribute("data-initials"), pic?.outerHTML);
    check("the chip shows the name the list holds, not an earlier answer", shown(pic) === '"Design"', shown(pic));
    const asked = calls.filter((c) => c.startsWith("feedRefs:")).length;
    FEEDS = FEEDS.map((f) => (f.key === DESIGN_FEED.key ? { ...f, name: "Design lab" } : f));
    const { refreshFeeds } = await import("../src/lib/store");
    await refreshFeeds();
    await settled(3);
    check("after the feed is renamed, the chip already on screen shows the new name", shown(chip(DESIGN)) === '"Design lab"' && letters(chip(DESIGN)) !== '"DL"' && !!chip(DESIGN)?.querySelector(".fav img"), { shown: shown(chip(DESIGN)), html: chip(DESIGN)?.outerHTML });
    check("the rename asks the core and the hub nothing more", calls.filter((c) => c.startsWith("feedRefs:")).length === asked, calls);
    const shop = chip(SHOP);
    check("a feed without a picture shows its initials", !!shop && !shop.querySelector(".fav img") && letters(shop) === '"SA"', shop?.outerHTML);
    const bare = chip(BARE);
    check("a feed the app doesn't hold keeps the core's answer", shown(bare) === '"Design review"' && !bare?.querySelector(".fav img"), bare?.outerHTML);
    (pic ?? chip(DESIGN))?.closest(".msg")?.scrollIntoView({ block: "center" });
  } else if (platform === "desktop" && view === "chip-menu") {
    await rightClick(chip(SHOP));
    const on = menuItems(); await closeMenu();
    check("right-click on a chip offers Open feed and Copy mention", on.some((m) => m.text === "Open feed" && !m.off) && on.some((m) => m.text === "Copy mention"), on);
    // left open for the capture
    await rightClick(chip(MISSING));
    const off = menuItems();
    check("on a chip that can't open, Open feed is off and Copy mention stays", off.some((m) => m.text === "Open feed" && m.off) && off.some((m) => m.text === "Copy mention"), off);
  } else if (platform === "android" && view === "chip-tap") {
    check("a feed chip shows on the phone", !!chip(SHOP)?.classList.contains("on") && shown(chip(SHOP)) === '"Shop app"', chip(SHOP)?.outerHTML);
    await click(chip(MISSING));
    // left showing for the capture
    check("tapping a chip that can't open says why once, as a sentence", JSON.stringify(toasts()) === JSON.stringify(["No feed with that name on your hubs."]) && !calls.some((c) => c.startsWith("openFeed:")), { toasts: toasts(), calls });
  } else if (platform === "desktop" && view === "chip-focus") {
    const shop = chip(SHOP);
    // as a keyboard focuses it. An offscreen window in Session 0 never holds the OS focus, so neither a script's
    // focus() nor a real Tab makes the chip :focus-visible there: the chip takes focus by script, and the runner forces
    // its :focus and :focus-visible states through DevTools (CSS.forcePseudoState; feeds-b2-electron.cjs), in this window
    // only. The check reads what the browser computes under that state.
    shop?.focus();
    shop?.setAttribute("data-b2-force", "");
    window.feedsB2WantForce = true;
    for (let i = 0; i < 100 && !(shop && getComputedStyle(shop).outlineStyle === "none" && getComputedStyle(shop).backgroundColor === cssVar("--accent")); i++) await settle();
    window.feedsB2WantForce = false;
    await settled(2);
    const s = shop && getComputedStyle(shop), inner = shop && getComputedStyle(shop, "::before");
    check("a focused chip: the focus ring follows its pointed outline, in the accent (an outline would be cut by the clip)", !!shop && document.activeElement === shop && s!.outlineStyle === "none" && s!.backgroundColor === cssVar("--accent") && inner!.top === "2px",
      s && { active: document.activeElement === shop, visible: shop!.matches(":focus-visible"), outline: s.outlineStyle, bg: s.backgroundColor, inset: inner!.top });
    // left focused for the capture
  } else if (platform === "desktop" && view === "previews") {
    // design 5.5: wherever a message shows as plain text, a feed mention is its name (else #slug)
    const LEAD = "Tracked in Shop app, notes in #release-notes.";
    const quote = document.querySelector<HTMLElement>(".msg.out .quote .q-txt");
    check("a reply's quote shows a feed mention as its name", !!quote && (quote.textContent ?? "").startsWith(LEAD) && !(quote.textContent ?? "").includes("@feed:"), quote?.textContent);
    const first = document.querySelector<HTMLElement>(".msg.in .bubble");
    const pick = async (label: string) => { await rightClick(first); const b = [...document.querySelectorAll<HTMLElement>(".pop.ctx .mi")].find((e) => (e.textContent ?? "").startsWith(label)); if (b) b.click(); else await closeMenu(); await settled(4); return !!b; };
    const info = await pick("Message info");
    const rep = document.querySelector<HTMLElement>("[data-replies-info] .q-txt");
    check("message info lists a reply with its feed mention as a name", info && !!rep && rep.textContent === "Agreed, #release-notes first.", { info, text: rep?.textContent });
    await closeMenu();
    const reply = await pick("Reply");
    const banner = document.querySelector<HTMLElement>(".rb-txt");
    check("the reply banner shows a feed mention as its name", reply && !!banner && (banner.textContent ?? "").startsWith(LEAD) && !(banner.textContent ?? "").includes("@feed:"), { reply, text: banner?.textContent });
    const fwd = await pick("Forward");
    const what = document.querySelector<HTMLElement>(".fwd-what");
    check("the forward summary shows a feed mention as its name", fwd && !!what && (what.textContent ?? "").includes("Pat: " + LEAD.slice(0, 30)) && !(what.textContent ?? "").includes("@feed:"), { fwd, text: what?.textContent });
  } else if (platform === "desktop" && view === "chip-pending") {
    const shop = chip(SHOP);
    check("before the core answers, a mention stays as written", !!shop && !shop.classList.contains("on") && !shop.classList.contains("off") && (shop.textContent ?? "").trim() === SHOP && shop.getBoundingClientRect().width > 60, shop?.outerHTML);
    release(); await settled(4);
    check("then becomes its chip", !!chip(SHOP)?.classList.contains("on"), chip(SHOP)?.outerHTML);
  }
  const frow = (key: string) => document.querySelector<HTMLElement>(`.crow.feed[data-chat="${key}"]`);
  const order = () => [...document.querySelectorAll<HTMLElement>(".crow")].map((e) => e.dataset.chat ?? "");
  const glyph = (e: Element | null | undefined) => e?.querySelector("svg path")?.getAttribute("d") ?? "";
  const BELL = "M12 22c1.1 0 2-.9 2-2h-4c0 1.1.89 2 2 2zm6-6v-5";
  const outsideLowerRight = (av: HTMLElement | null) => { const b = av?.querySelector<HTMLElement>(".fst"); if (!av || !b) return false; const a = av.getBoundingClientRect(), r = b.getBoundingClientRect(); return r.right > a.right && r.bottom > a.bottom && r.left > a.left + a.width / 2 && r.top > a.top + a.height / 2; };
  const hexLayer = (av: HTMLElement | null) => { if (!av) return ""; const st = getComputedStyle(av, "::after"); return (st.maskImage || st.webkitMaskImage || "") + "|" + st.backgroundColor; };
  if (view === "list" || (platform === "android" && view === "list")) {
    const size = platform === "android" ? 52 : 44;
    check("feeds are rows among the contacts, by their sort time: the subscribed feed's newest post on top, the inspected feed where you left it",
      JSON.stringify(order()) === JSON.stringify([SHOP_FEED.key, DESIGN_FEED.key, PAT, BOB, NOTES_FEED.key]), order());
    const shop = frow(SHOP_FEED.key), notes = frow(NOTES_FEED.key), design = frow(DESIGN_FEED.key);
    const sav = shop?.querySelector<HTMLElement>(".av") ?? null, nav = notes?.querySelector<HTMLElement>(".av") ?? null;
    check("a feed's avatar is the hexagon at the list's size, with its initials", !!sav?.classList.contains("k-feed") && sav.getBoundingClientRect().width === size && sav.textContent?.startsWith("SA") && /svg/.test(hexLayer(sav)), sav?.outerHTML);
    check("initials from the slug when there is no display name", !!nav?.textContent?.startsWith("RN"), nav?.outerHTML);
    check("a subscribed feed: the bell on a solid disc", !!sav?.querySelector(".fst.sub") && glyph(sav.querySelector(".fst")).startsWith(BELL) && sav.querySelector(".fst")?.getAttribute("title") === "Subscribed", sav?.innerHTML);
    check("an inspected feed: the crossed bell in a hollow ring", !!nav?.querySelector(".fst.inspect") && glyph(nav.querySelector(".fst")).startsWith("M20 18.69") && nav.querySelector(".fst")?.getAttribute("title") === "Inspecting · no notifications", nav?.innerHTML);
    check("the badge sits outside the hexagon, at the lower right", outsideLowerRight(sav) && outsideLowerRight(nav), sav?.innerHTML);
    check("no presence dot on a feed", !shop?.querySelector(".pres") && !notes?.querySelector(".pres"));
    const inkDisc = sav?.querySelector<HTMLElement>(".fst"), ring = nav?.querySelector<HTMLElement>(".fst");
    const accent = cssVar("--accent");
    check("both badges are neutral greys, never the accent", !!inkDisc && !!ring && getComputedStyle(inkDisc).backgroundColor === cssVar("--ink") && getComputedStyle(inkDisc).backgroundColor !== accent && getComputedStyle(ring).borderTopColor === cssVar("--faint"), inkDisc && [getComputedStyle(inkDisc).backgroundColor, getComputedStyle(ring!).borderTopColor]);
    check("the subscribed feed's unread count", shop?.querySelector(".badge")?.textContent === "3" && shop.classList.contains("unread"), shop?.outerHTML.slice(0, 300));
    check("no count and no dot of any kind on an inspected feed", !notes?.querySelector(".badge") && !notes?.classList.contains("unread"), notes?.outerHTML.slice(0, 300));
    check("the name, else #slug", shop?.querySelector(".crow-name")?.textContent === "Shop app" && notes?.querySelector(".crow-name")?.textContent === "#release-notes");
    const prev = (row: HTMLElement | null) => [row?.querySelector(".crow-prev .you")?.textContent ?? null, row?.querySelector(".crow-prev .t")?.textContent ?? null];
    check("the last post as sender: text", JSON.stringify([prev(shop), prev(notes)]) === JSON.stringify([["Bob:", "Receipts done"], ["docs.x.123456:", "4.13.0 notes are up"]]), [prev(shop), prev(notes)]);
    check("a feed row's preview is flat text, as a chat row's: no Markdown source", prev(shop)[1] === "Receipts done" && !(shop?.querySelector(".crow-prev")?.textContent ?? "").includes("*"), prev(shop));
    check("your own post of files: You: 2 files", JSON.stringify(prev(design)) === JSON.stringify(["You:", "2 files"]), prev(design));
    const img = design?.querySelector<HTMLImageElement>(".av.k-feed img");
    check("a picture is cropped to the hexagon", !!img && /svg/.test(getComputedStyle(img).maskImage || getComputedStyle(img).webkitMaskImage || ""), design?.querySelector(".av")?.outerHTML.slice(0, 300));
    const chips = [...document.querySelectorAll<HTMLElement>(platform === "android" ? ".fchips .fchip" : ".filters .fchip")];
    const fchipFeeds = chips.find((c) => c.textContent?.startsWith("Feeds"));
    check("a Feeds filter chip beside the kind filters", !!fchipFeeds && chips.indexOf(fchipFeeds) === chips.length - 1 && (platform === "android" || fchipFeeds.querySelector(".n")?.textContent === "3"), chips.map((c) => c.textContent));
    await click(fchipFeeds);
    check("the Feeds filter shows only feeds", JSON.stringify(order()) === JSON.stringify([SHOP_FEED.key, DESIGN_FEED.key, NOTES_FEED.key]), order());
    await click(chips.find((c) => c.textContent?.startsWith("People")));
    check("the People filter leaves feeds out", !order().some((k) => k.startsWith("#")), order());
    await click(chips[0]);
    await click(frow(NOTES_FEED.key));
    check("a click on a feed row never opens a chat", !calls.some((c) => c.startsWith("open:")), calls);
    if (platform === "desktop") {
      await rightClick(frow(SHOP_FEED.key));
      const items = menuItems().map((m) => m.text); await closeMenu();
      // Open comes with the layout's onOpenFeed (B3); the rows view, which passes one, checks it
      check("a feed row's menu: Copy mention, Remove from list, nothing of a chat's", JSON.stringify(items.filter((t) => ["Copy mention", "Remove from list"].includes(t))) === JSON.stringify(["Copy mention", "Remove from list"]) && !items.includes("Close DM") && !items.includes("Block"), items);
    }
  } else if (platform === "desktop" && view === "list-remove") {
    await rightClick(frow(NOTES_FEED.key));
    [...document.querySelectorAll<HTMLElement>(".pop.ctx .mi")].find((b) => b.textContent === "Remove from list")?.click(); await settled(3);
    check("removing an inspected feed asks nothing", calls.includes("remove:" + NOTES_FEED.key) && !document.querySelector(".modal.confirm"), calls);
    await rightClick(frow(SHOP_FEED.key));
    [...document.querySelectorAll<HTMLElement>(".pop.ctx .mi")].find((b) => b.textContent === "Remove from list")?.click(); await settled(3);
    const dlg = document.querySelector<HTMLElement>(".modal.confirm");
    check("removing a subscribed feed asks first, because it also unsubscribes", !!dlg && !calls.includes("remove:" + SHOP_FEED.key) && /unsubscribe/i.test(dlg.textContent ?? ""), dlg?.textContent);
    const ok = [...(dlg?.querySelectorAll<HTMLButtonElement>("button") ?? [])].find((b) => b.textContent === "Remove");
    check("its Remove is the danger button, as Remove hub's", !!ok?.classList.contains("danger"), ok?.outerHTML);
    // left open for the capture
  } else if (platform === "desktop" && view === "rows") {
    await click(frow(SHOP_FEED.key));
    frow(NOTES_FEED.key)?.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true })); await settled(2);
    check("a click or Enter on a feed row opens the feed through onOpenFeed, never onOpen", calls.includes("onOpenFeed:" + SHOP_FEED.key) && calls.includes("onOpenFeed:" + NOTES_FEED.key) && !calls.some((c) => c.startsWith("onOpen:")), calls);
    await rightClick(frow(SHOP_FEED.key));
    const items = menuItems().map((m) => m.text);
    check("a feed row's menu: Open, Copy mention, Remove from list", JSON.stringify(items.filter((t) => ["Open", "Copy mention", "Remove from list"].includes(t))) === JSON.stringify(["Open", "Copy mention", "Remove from list"]), items);
    const n = calls.filter((c) => c === "onOpenFeed:" + SHOP_FEED.key).length;
    [...document.querySelectorAll<HTMLElement>(".pop.ctx .mi")].find((b) => b.textContent === "Open")?.click(); await settled(2);
    check("its Open opens the feed", calls.filter((c) => c === "onOpenFeed:" + SHOP_FEED.key).length === n + 1, calls);
  } else if (platform === "desktop" && view === "rail") {
    await click(document.querySelector('[aria-label="Shrink the chat list"]'));
    const rr = [...document.querySelectorAll<HTMLElement>(".rrow")];
    const shopR = rr.find((b) => b.getAttribute("title") === "Shop app");
    check("the collapsed list shows a feed as its hexagon with its badge and unread count", !!shopR?.querySelector(".av.k-feed .fst.sub") && shopR.querySelector(".badge")?.textContent === "3", rr.map((b) => b.outerHTML.slice(0, 160)));
    check("an inspected feed in the collapsed list: the crossed bell, no count", !!rr.find((b) => b.getAttribute("title") === "#release-notes")?.querySelector(".fst.inspect") && !rr.find((b) => b.getAttribute("title") === "#release-notes")?.querySelector(".badge"));
  }
  if (view.startsWith("newchat")) await settled(6);
  const secs = () => [...document.querySelectorAll(".nc-sec")].map((e) => e.textContent);
  const hits = () => [...document.querySelectorAll<HTMLElement>(".nc-feed")];
  const createRow = () => document.querySelector<HTMLElement>(".nc-feed-create");
  const step = () => document.querySelector<HTMLElement>(".feed-create");
  if (view === "newchat" || view === "newchat-step" || view === "newchat-step-one") {
    check("New chat lists the feeds found under their own heading", secs().includes("Feeds") && calls.includes("find:Shop app"), { secs: secs(), calls });
    check("a slug no feed has gives one Create #slug… entry", createRow()?.textContent?.includes("Create #shop-app\u2026") && !(createRow() as HTMLButtonElement | null)?.disabled, createRow()?.outerHTML);
    await click(createRow());
    const st = step();
    check("Create opens the create step", !!st && /Create a feed/.test(st.textContent ?? ""), st?.outerHTML.slice(0, 200));
    if (view === "newchat-step-one") {
      check("one hub with feeds: the step names it as a label", !!st && !st.querySelector("select") && (st.textContent ?? "").includes("Studio") && (st.textContent ?? "").includes("Everyone on Studio can read and post, including future members."), st?.textContent);
    }
  }
  if (view === "newchat-step") {
    const sel = step()?.querySelector<HTMLSelectElement>("select");
    check("several hubs with feeds: the step's Hub dropdown", !!sel && [...sel.options].map((o) => o.textContent).join(",") === "Studio,Lab", sel && [...sel.options].map((o) => o.textContent));
    // left open for the capture
  } else if (view === "newchat-found") {
    check("the feeds found, under their heading", secs().includes("Feeds") && hits().some((h) => (h.textContent ?? "").includes("Design review")) && hits().some((h) => (h.textContent ?? "").includes("#design")), { secs: secs(), hits: hits().map((h) => h.textContent) });
    // left showing for the capture
  }
  if (view === "newchat") {
    const st = step();
    const nameIn = st?.querySelector<HTMLInputElement>("input");
    check("the name field holds what was typed, with the slug under it", nameIn?.value === "Shop app" && (st?.textContent ?? "").includes("Its id will be #shop-app. The id never changes; the name can."), st?.textContent);
    const sel = st?.querySelector<HTMLSelectElement>("select");
    check("several hubs with feeds: a Hub dropdown of exactly those, set to the first", !!sel && [...sel.options].map((o) => o.textContent).join(",") === "Studio,Lab" && sel.value === A, sel && [...sel.options].map((o) => o.textContent));
    check("the warning line names the chosen hub", (st?.textContent ?? "").includes("Everyone on Studio can read and post, including future members."), st?.textContent);
    if (sel) { sel.value = B; sel.dispatchEvent(new Event("change", { bubbles: true })); await settled(2); }
    check("choosing another hub changes the warning line", (step()?.textContent ?? "").includes("Everyone on Lab can read and post, including future members."), step()?.textContent);
    await click([...(step()?.querySelectorAll<HTMLButtonElement>("button") ?? [])].find((b) => b.textContent === "Create"));
    await settled(3);
    check("Create looks the slug up on the chosen hub, then opens the empty feed there, with the typed name, and nothing is posted",
      calls.includes("resolve:" + B + "/shop-app") && calls.includes("openFeed:" + B + "/shop-app:create:Shop app") && calls.includes("onOpenFeed:#" + HB + "/shop-app") && !step(), calls);
  } else if (view === "newchat-taken") {
    check("K34: a slug found on one hub only: the feed is listed and Create #design… stays, for the other hub", !!createRow() && (createRow()?.textContent ?? "").includes("Create #design…") && hits().some((h) => h.textContent?.includes("#design")), { create: createRow()?.textContent, hits: hits().map((h) => h.textContent) });
    await click(createRow());
    const kst = step(), ksel = kst?.querySelector<HTMLSelectElement>("select");
    check("K34: the create step's Hub starts on the first hub without it; the one that has it stays in the list", !!ksel && ksel.value === B && [...ksel.options].map((o) => o.textContent).join(",") === "Studio,Lab", ksel && { value: ksel.value, options: [...ksel.options].map((o) => o.textContent) });
    [...(step()?.querySelectorAll<HTMLButtonElement>("button") ?? [])].find((b) => b.textContent === "Cancel")?.click(); await settled(2);
    const d = hits().find((h) => (h.textContent ?? "").includes("#design-review"));
    check("each feed found shows its #slug and its hub", !!d && (d.textContent ?? "").includes("Design review") && (d.textContent ?? "").includes("Studio") && !!d.querySelector(".av.k-feed"), d?.outerHTML.slice(0, 300));
    await click(d);
    check("opening a found feed inspects it, never subscribes, never creates", calls.includes("openFeed:" + A + "/design-review") && calls.includes("onOpenFeed:#" + HA + "/design-review") && !calls.includes("subscribe"), calls);
  } else if (view === "newchat-one") {
    await click(createRow());
    const st = step();
    check("one hub with feeds: a plain label, no dropdown", !!st && !st.querySelector("select") && (st.textContent ?? "").includes("Studio") && !(st.textContent ?? "").includes("Lab"), st?.outerHTML.slice(0, 400));
    const nameIn = st?.querySelector<HTMLInputElement>("input");
    if (nameIn) { const set = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!; set.call(nameIn, "Taken name"); nameIn.dispatchEvent(new Event("input", { bubbles: true })); await settled(2); }
    await click([...(step()?.querySelectorAll<HTMLButtonElement>("button") ?? [])].find((b) => b.textContent === "Create"));
    await settled(3);
    const offer = step();
    check("a slug that exists on the chosen hub: the step offers to open that feed instead", !!offer && (offer.textContent ?? "").includes("#taken-name") && !calls.some((c) => c.includes(":create")) && [...offer.querySelectorAll("button")].some((b) => b.textContent === "Open it"), { calls, text: offer?.textContent });
    await click([...(offer?.querySelectorAll<HTMLButtonElement>("button") ?? [])].find((b) => b.textContent === "Open it"));
    await settled(3);
    check("Open it, when the feed doesn't open after all, says why", calls.includes("openFeed:" + A + "/taken-name") && !calls.some((c) => c.startsWith("onOpenFeed:")) && JSON.stringify(toasts()) === JSON.stringify([UNAVAILABLE]), { calls, toasts: toasts() });
    // left open for the capture
  }
  if (view === "composer-pic") {
    // K68, the fourth surface: the composer's mention list (the lead's round 2, 18:17Z)
    const box = document.querySelector<HTMLTextAreaElement>(".composer textarea");
    const type = async (text: string) => {
      if (!box) return;
      box.focus();
      Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, "value")!.set!.call(box, text);
      box.setSelectionRange(text.length, text.length);
      box.dispatchEvent(new Event("input", { bubbles: true }));
      box.dispatchEvent(new Event("select", { bubbles: true }));
      box.dispatchEvent(new KeyboardEvent("keyup", { key: "End", bubbles: true }));
      await settled(5);
    };
    const item = (k: string) => document.querySelector<HTMLElement>(`.mention-list .mention-item[data-mention-feed="${k}"]`);
    const REVIEW = "#" + HA + "/design-review", ZINES = "#" + HA + "/design-zines";
    await type("@feed:des"); await until(() => imgOf(item(REVIEW)));
    check("the mention list: a found feed that isn't in your list shows its picture", imgOf(item(REVIEW))?.src.endsWith(unlistedPng), { pics, html: item(REVIEW)?.outerHTML });
    check("the mention list: asked once, by its picture_at", JSON.stringify(pics.filter((p) => p.includes("@"))) === JSON.stringify(["pic:design-review@" + T(5)]), pics);
    check("the mention list: a found feed whose picture_at is null asks nothing and shows its initials", !!item(ZINES) && !pics.some((p) => p.startsWith("pic:design-zines")) && !imgOf(item(ZINES)) && (item(ZINES)?.querySelector(".av")?.textContent ?? "") !== "", { pics, html: item(ZINES)?.outerHTML });
    check("the mention list: a feed of your own is drawn as before (by its metadata, no time)", imgOf(item(DESIGN_FEED.key))?.src.endsWith(picPng) && !pics.some((p) => p.startsWith("pic:design@")), { pics, html: item(DESIGN_FEED.key)?.outerHTML });
    const n = pics.length;
    await type("@feed:desi"); await settled(6);
    check("the mention list: typing on asks nothing more", pics.length === n && imgOf(item(REVIEW))?.src.endsWith(unlistedPng), pics);
    window.feedsB2Zoom = ".mention-list .mention-item.feed";
  }
  if (view === "composer") {
    const box = document.querySelector<HTMLTextAreaElement>(".composer textarea");
    const type = async (text: string) => {
      if (!box) return;
      box.focus();
      Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, "value")!.set!.call(box, text);
      box.setSelectionRange(text.length, text.length);
      box.dispatchEvent(new Event("input", { bubbles: true }));
      box.dispatchEvent(new Event("select", { bubbles: true }));
      box.dispatchEvent(new KeyboardEvent("keyup", { key: "End", bubbles: true }));
      await settled(5);
    };
    const items = () => [...document.querySelectorAll<HTMLElement>(".mention-list .mention-item")];
    const list = () => document.querySelector<HTMLElement>(".mention-list");
    const key = async (k: string) => { box?.dispatchEvent(new KeyboardEvent("keydown", { key: k, bubbles: true, cancelable: true })); await settled(3); };
    await type("Look at #sho");
    check("# at a word's start opens the list of threads and feeds, here with the one feed that fits", list()?.getAttribute("aria-label") === "Mention a thread or a feed" && items().length === 1 && items()[0]!.dataset.mentionFeed === SHOP_FEED.key, items().map((i) => i.textContent));
    check("a feed in the list: its hexagon, its name, its mention", !!items()[0]?.querySelector(".av.k-feed") && (items()[0]?.textContent ?? "").includes("Shop app") && (items()[0]?.textContent ?? "").includes(SHOP_FEED.mention), items()[0]?.outerHTML.slice(0, 300));
    await key("Enter");
    check("picking it inserts the full @feed: mention", box?.value === "Look at " + SHOP_FEED.mention + " " && !list(), box?.value);
    await type("@feed:des");
    const ds = items().map((i) => i.dataset.mentionFeed);
    check("@feed: narrows the list to feeds: your own first (next to the box), then the others on your hubs", list()?.getAttribute("aria-label") === "Mention a feed" && JSON.stringify(ds) === JSON.stringify(["#" + HA + "/design-review", DESIGN_FEED.key]) && calls.includes("find:des"), { ds, calls });
    await type("@d");
    const mixed = items();
    check("a plain @ lists feeds among everything else", mixed.some((i) => i.dataset.mentionFeed === DESIGN_FEED.key) && list()?.getAttribute("aria-label") === "Mention a contact", mixed.map((i) => i.textContent));
    check("K36: a plain @ lists the feeds of your list and asks no hub", !calls.includes("find:d") && !mixed.some((i) => i.dataset.mentionFeed === "#" + HA + "/design-review"), { calls, items: mixed.map((i) => i.dataset.mentionFeed) });
    await type("@net:d");
    check("@net: stays addresses only", !items().some((i) => i.dataset.mentionFeed), items().map((i) => i.textContent));
    for (const t of ["# ", "## Title", "issue#12", "example.org/page#top", "\\#sho", "`#sho"]) {
      await type(t);
      check("no feed list for " + JSON.stringify(t), !list(), items().map((i) => i.textContent));
    }
    await type("#zzz");
    check("typing past the last match closes the list and leaves the text", !list() && box?.value === "#zzz", box?.value);
    await type("#sh");
    await key("Escape");
    check("Escape closes the list and leaves the text", !list() && box?.value === "#sh", box?.value);
    await type("#sho");
    // left open for the capture
  }
  window.feedsB2Result = { platform, view, checks, calls };
}
// K60, the user's path on the real browser mock (its feeds and outbox, as lib/mockFeeds.ts answers like the core): New
// chat, "feed test", "Create #feed-test…", Create. The feed is pending_create until its first post is on the hub.
async function pendingRow(platform: string, check: (name: string, ok: unknown, detail?: unknown) => void) {
  const sleep = (ms: number) => new Promise<void>((r) => setTimeout(r, ms));
  const until = async (f: () => boolean, ms: number) => { const t = performance.now(); while (performance.now() - t < ms) { if (f()) return true; await sleep(25); } return f(); };
  const settle = async () => { for (let i = 0; i < 3; i++) await new Promise<void>((r) => requestAnimationFrame(() => r())); await sleep(150); };
  Object.assign(api, mockApi);
  if (platform === "desktop") document.hasFocus = () => true;
  sessionStorage.clear();
  createRoot(document.getElementById("root")!).render(<App />);
  await until(() => !!document.querySelector(".crow"), 4000);
  const k = feedKey(MOCK_FEEDS_HUB_ID, "feed-test");
  const view = () => document.querySelector<HTMLElement>(".feed-view");
  const rows = () => [...document.querySelectorAll<HTMLElement>(".clist .crow, .rail .crow")];
  const rowOf = () => document.querySelector<HTMLElement>(`.crow[data-chat="${CSS.escape(k)}"]`);
  const setValue = (el: HTMLInputElement | HTMLTextAreaElement, v: string) => { Object.getOwnPropertyDescriptor(Object.getPrototypeOf(el), "value")!.set!.call(el, v); el.dispatchEvent(new Event("input", { bubbles: true })); };
  const create = async () => {
    if (platform === "android") document.querySelector<HTMLElement>(".fab")?.click();
    else window.dispatchEvent(new KeyboardEvent("keydown", { key: "n", ctrlKey: true, bubbles: true }));
    await until(() => !!document.getElementById("nc-q"), 3000);
    const q = document.getElementById("nc-q") as HTMLInputElement | null;
    if (q) setValue(q, "feed test");
    await until(() => !!document.querySelector(".nc-feed-create:not([disabled])"), 3000);
    const offer = document.querySelector<HTMLElement>(".nc-feed-create")?.textContent ?? "";
    document.querySelector<HTMLElement>(".nc-feed-create")?.click();
    await until(() => !!document.getElementById("fc-name"), 3000);
    [...document.querySelectorAll<HTMLButtonElement>("button.btn.primary")].find((b) => b.textContent?.trim() === "Create")?.click();
    await until(() => view()?.dataset.feed === k && !document.getElementById("fc-name"), 4000);
    await settle();
    return offer;
  };
  const offer = await create();
  check("the user's path: New chat offers Create #feed-test… and Create opens the new feed", offer.includes("Create #feed-test") && view()?.dataset.feed === k, { offer, feed: view()?.dataset.feed });
  if (platform === "android") {
    for (let i = 0; i < 4 && !document.querySelector(".fab"); i++) { document.querySelector<HTMLElement>('.appbar [aria-label="Back"]')?.click(); await settle(); }
    check("K60: Android: after Create and Back the list has no row for the feed (the window is closed, as a new chat's)", !!document.querySelector(".fab") && !rowOf(), { list: !!document.querySelector(".fab"), keys: rows().map((r) => r.dataset.chat) });
    return;
  }
  const first = rows()[0];
  const seen = { first: first?.dataset.chat ?? null, sel: !!first?.classList.contains("sel"), name: first?.querySelector(".crow-name")?.textContent ?? null,
    hex: !!first?.querySelector(".av.k-feed"), prev: first?.querySelector(".crow-prev")?.textContent ?? null };
  check("K60: the list's first row is the new feed, selected, with its name, the hexagon and No posts yet",
    seen.first === k && seen.sel && seen.name === "feed test" && seen.hex && seen.prev === "No posts yet", seen);
  const right = async (e: HTMLElement | null) => { if (!e) return; const r = e.getBoundingClientRect(); e.dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, cancelable: true, clientX: r.x + 4, clientY: r.y + 4, button: 2 })); await settle(); };
  const menu = () => [...document.querySelectorAll<HTMLElement>(".pop.ctx .mi")].map((b) => b.textContent);
  const seps = () => document.querySelectorAll(".pop.ctx .sep, .pop.ctx hr, .pop.ctx [role=separator]").length;
  const closeMenu = async () => { window.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true })); await settle(); };
  await right(rowOf());
  const m = { items: menu(), seps: seps() };
  check("K60: its right-click menu has Open and Copy mention only, no separator", JSON.stringify(m.items) === JSON.stringify(["Open", "Copy mention"]) && m.seps === 0, m);
  await closeMenu();
  // another chat: the first contact's row
  const other = () => rows().find((r) => !r.classList.contains("feed")) ?? null;
  const otherKey = other()?.dataset.chat ?? null;
  other()?.click(); await settle();
  check("K60: open another chat and the row is gone", !!otherKey && !rowOf() && !view(), { otherKey, keys: rows().map((r) => r.dataset.chat) });
  await create();
  check("K60: open the feed again through New chat and its row is back, first and selected", rows()[0]?.dataset.chat === k && !!rowOf()?.classList.contains("sel"), rows().map((r) => r.dataset.chat).slice(0, 3));
  // the first post: the mock takes it after 300 ms queued and 500 ms sending; its 500 ms step is held here until the
  // waiting row has been looked at, so nothing depends on the machine's speed
  const real = window.setTimeout, held: (() => void)[] = [];
  (window as { setTimeout: unknown }).setTimeout = ((f: () => void, ms?: number, ...a: unknown[]) => ms === 500 ? (held.push(() => f()), 0) : real(f, ms, ...(a as []))) as typeof setTimeout;
  try {
    const box = view()?.querySelector<HTMLTextAreaElement>("textarea");
    if (box) { setValue(box, "The first post of feed test"); await settle(); }
    view()?.querySelector<HTMLButtonElement>(".sendbtn")?.click();
    await until(() => held.length > 0, 3000);
    await settle();
    const listed = (await api.feeds()).find((f) => f.key === k);
    other()?.click(); await settle();
    const w = { held: held.length, listed: !!listed, pending: listed?.pending_create ?? null, row: !!rowOf(), prev: rowOf()?.querySelector(".crow-prev")?.textContent ?? null, view: view()?.dataset.feed ?? null };
    check("K60: while the first post waits the row stays, also with another chat open, still No posts yet", w.held > 0 && w.listed && w.pending === true && w.row && w.prev === "No posts yet" && w.view !== k, w);
  } finally {
    (window as { setTimeout: unknown }).setTimeout = real;
    for (const f of held.splice(0)) f();
  }
  // the hub takes it: the feed is created, listed (inspected, K28) and no longer pending
  const t0 = performance.now();
  while (performance.now() - t0 < 4000 && (await api.feeds()).find((f) => f.key === k)?.pending_create !== false) await sleep(50);
  await settle();
  await right(rowOf());
  const row = (await api.feeds()).find((f) => f.key === k);
  const after = { listed: !!row, pending: row?.pending_create ?? null, row: !!rowOf(), prev: rowOf()?.querySelector(".crow-prev")?.textContent ?? null, items: menu() };
  check("K60: once the hub has the post it is an ordinary row, and Remove from list is back",
    after.listed && after.pending === false && after.row && JSON.stringify(after.items) === JSON.stringify(["Open", "Copy mention", "Remove from list"]), after);
  await closeMenu();
}
run().catch((e) => { window.feedsB2Error = String(e?.stack || e); });
