// Mounted App, synthetic API only: Feeds B2 (Hubchat 1.9.0, Mail hub feeds; design rev 14 sections 5.1, 5.2, 5.4,
// 5.5). No native calls, files or network; the feed calls are answered here, deterministically.
// ?platform=desktop|android
// ?view= desktop: chip | chip-menu ; android: chip-tap
import { createRoot } from "react-dom/client";
import App from "../src/App";
import { api, type Contact, type FeedRef, type HubStatus, type Message } from "../src/api";
import { mockApi } from "../src/lib/mock";
import { FEED_REASONS } from "../src/lib/feedRefs";

declare global { interface Window { feedsB2Result?: { platform: string; view: string; checks: { name: string; ok: boolean; detail?: unknown }[]; calls: string[] }; feedsB2Error?: string } }
const settle = () => new Promise<void>((r) => setTimeout(r, 70));
const settled = async (n = 4) => { for (let i = 0; i < n; i++) await settle(); };

const A = "wss://studio.invalid", B = "wss://lab.invalid";
const HA = "96f6f426-1c2b-4a5d-9e8f-0123456789ab", HB = "3e7a9b10-55aa-4c1d-8b2e-fedcba987654";
const ME = "scratch.abcdef", PAT = "pat.1a2b3c";
const SHOP = "@feed:96f6f426/shop-app", NOTES = "@feed:96f6f426/release-notes", MISSING = "@feed:96f6f426/no-such-feed", AMBIG = "@feed:96f6f4261/build", BARE = "@feed:design-review";
const INCOMING = `Tracked in ${SHOP}, notes in ${NOTES}. Not here: ${MISSING} and ${AMBIG}. Bare: ${BARE}. Text: #release-notes and issue#12. Code: \`${SHOP}\`.`;

async function run() {
  const params = new URLSearchParams(location.search);
  const platform = params.get("platform") === "android" ? "android" : "desktop";
  const view = params.get("view") || "chip";
  const checks: { name: string; ok: boolean; detail?: unknown }[] = [], calls: string[] = [];
  const check = (name: string, ok: unknown, detail?: unknown) => checks.push({ name, ok: !!ok, ...(ok ? {} : { detail }) });

  const contact = (address: string, name: string): Contact => ({ address, kind: "person", org_name: "", username: name, blurb: "", online: true, last_seen: null, hubs: [A], picture: null });
  const directory: Contact[] = [contact(ME, "Scratch"), contact(PAT, "Pat")];
  const hub = (url: string, name: string, id: string): HubStatus => ({ url, name, state: "connected", error: null, retry_at_ms: null, max_attachment_bytes: 1 << 30, features: ["v2", "feeds"], hub_id: id, max_feed_history: 256 } as HubStatus);
  const hubs: HubStatus[] = [hub(A, "Studio", HA), hub(B, "Lab", HB)];
  const message = (peer: string, i: number, body: string, outgoing: boolean): Message => ({ id: peer + "-" + i, peer, outgoing, hub: A, body, kind: null, reply_to: null,
    created_at: new Date(1700000000000 + i * 60000).toISOString(), sent_at: null, received_at: null, state: outgoing ? "delivered" : "received", fetched_at: null, delivered_at: null, read_at: null, error: null, attachments: [] } as Message);
  const chat = (peer: string): Message[] => peer === PAT ? [message(PAT, 0, INCOMING, false), message(PAT, 1, `See ${SHOP}.`, true)] : [];
  const refAnswer = (mention: string): FeedRef => {
    const found = (slug: string, name: string | null): FeedRef => ({ mention, status: "found", key: "#" + HA + "/" + slug, hub: A, name, picture: null, reason: null });
    if (mention === SHOP) return found("shop-app", "Shop app");
    if (mention === NOTES) return found("release-notes", null);
    if (mention === BARE) return found("design-review", "Design review");
    if (mention === AMBIG) return { mention, status: "ambiguous", key: null, hub: null, name: null, picture: null, reason: null };
    return { mention, status: "missing", key: null, hub: null, name: null, picture: null, reason: null };
  };
  let release: (() => void) | null = null;
  const hold = params.get("hold") === "1";
  Object.assign(api, mockApi, {
    state: async () => ({ ...await mockApi.state(), me: { id: "scratch", address: ME, name: "Scratch", about: "" }, hubs, platform, recovery_saved: true, file_background_hint: null }),
    directory: async () => directory,
    chats: async () => [{ peer: PAT, last: chat(PAT).at(-1), unread: 0, needs_answer: 0 }],
    chat: async (p: string) => chat(p),
    message: async () => null, picture: async () => null,
    transfers: async () => ({ rows: [], next: null }), onEvent: async () => () => {},
    openDm: async (p: string) => { calls.push("open:" + p); }, markRead: async () => {}, draft: async () => "", setDraft: async () => {}, draftAnswers: async () => ({ replies: [], picks: {} }),
    setupStatus: async () => null, sendRoute: async () => ({ pinned: null, automatic: A, next: A, hubs: [] }),
    loadOlder: async () => ({ added: 0, more: [], unreachable: [] }),
    feeds: async () => [], threads: async () => [],
    feedRefs: async (refs: { mention: string; via?: string | null }[]) => {
      calls.push("feedRefs:" + refs.map((r) => r.mention + "@" + (r.via ?? "")).sort().join(","));
      if (hold) await new Promise<void>((r) => { release = r; });
      return refs.map((r) => refAnswer(r.mention));
    },
    openFeed: async (hubUrl: string, slug: string, create = false) => { calls.push("openFeed:" + hubUrl + "/" + slug + (create ? ":create" : "")); return { result: "opened", feed: { key: "#" + HA + "/" + slug } }; },
    feedSubscribe: async () => { calls.push("subscribe"); return { added: 0, were_unread: 0 }; },
    feedPicture: async () => null,
  });
  const root = createRoot(document.getElementById("root")!); root.render(<App />); await settled(2);
  const click = async (e: Element | null | undefined) => { (e as HTMLElement | null | undefined)?.click(); await settled(2); };
  const row = (name: string) => [...document.querySelectorAll(".crow")].find((e) => e.querySelector(".crow-name")?.textContent === name);
  await click(row("Pat")); await settled(4);

  const chip = (token: string, dir = "in") => document.querySelector<HTMLElement>(`.msg.${dir} .mtext a.fref[data-oref="${token}"]`);
  const shown = (a: HTMLElement | null) => { const n = a?.querySelector(".fname"); return n ? getComputedStyle(n, "::before").content : null; };
  const letters = (a: HTMLElement | null) => { const n = a?.querySelector(".fav"); return n ? getComputedStyle(n, "::before").content : null; };
  const hiddenToken = (a: HTMLElement | null, token: string) => { const t = a?.querySelector<HTMLElement>(".otok"); return !!t && t.textContent === token && t.getBoundingClientRect().width <= 1; };
  const toasts = () => [...document.querySelectorAll(".toast, .snack")].map((t) => t.textContent ?? "");
  const menuItems = () => [...document.querySelectorAll(".pop.ctx .mi")].map((b) => ({ text: b.textContent ?? "", off: (b as HTMLButtonElement).disabled || b.getAttribute("aria-disabled") === "true" }));
  const rightClick = async (e: HTMLElement | null) => { if (!e) return; const r = e.getBoundingClientRect(); e.dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, cancelable: true, clientX: r.x + 4, clientY: r.y + 4, button: 2 })); await settled(2); };
  const closeMenu = async () => { window.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true })); await settled(1); };
  const cssVar = (name: string) => { const p = document.createElement("span"); p.style.color = `var(${name})`; document.body.append(p); const c = getComputedStyle(p).color; p.remove(); return c; };

  if (platform === "desktop" && view === "chip") {
    const shop = chip(SHOP), notes = chip(NOTES), missing = chip(MISSING), ambig = chip(AMBIG), bare = chip(BARE);
    check("one feedRefs request for the message's chips, each with the hub that carried it", calls.filter((c) => c.startsWith("feedRefs:")).some((c) => c === "feedRefs:" + [AMBIG, BARE, MISSING, NOTES, SHOP].map((m) => m + "@" + A).sort().join(",")), calls);
    check("a feed that opens shows its display name in a chip with its hexagon's letters", !!shop?.classList.contains("on") && shown(shop) === '"Shop app"' && letters(shop) === '"SA"', shop?.outerHTML);
    check("a feed with no display name shows #slug, letters from the slug", !!notes?.classList.contains("on") && shown(notes) === '"#release-notes"' && letters(notes) === '"RN"', notes?.outerHTML);
    check("a bare @feed:<slug> resolves on the message's hub and shows as a chip", !!bare?.classList.contains("on") && shown(bare) === '"Design review"', bare?.outerHTML);
    check("the token stays the link's text, out of sight", hiddenToken(shop, SHOP) && hiddenToken(notes, NOTES), shop?.outerHTML);
    check("the hover: #slug, via the hub, Open feed", shop?.title === "#shop-app\nvia Studio\nOpen feed", shop?.title);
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
    const code = [...document.querySelectorAll(".msg.in .mtext code")].find((c) => c.textContent === SHOP);
    check("a mention in code stays code", !!code && !code.querySelector("a"), code?.outerHTML);
    const text = [...document.querySelectorAll(".msg.in .mtext")].map((e) => e.innerHTML).join("");
    check("#word and issue#12 stay text", !/fref[^>]*#release/.test(text) && text.includes("#release-notes and issue#12"), text.slice(0, 400));
    const body = document.querySelector(".msg.in .mtext");
    const sel = getSelection()!; const range = document.createRange(); if (body) range.selectNodeContents(body); sel.removeAllRanges(); sel.addRange(range);
    const copied = sel.toString().replace(/\s+/g, " "); sel.removeAllRanges();
    check("a selection copies the mentions as written, never the names or letters", copied.includes(`Tracked in ${SHOP}, notes in ${NOTES}.`) && !copied.includes("Shop app") && !copied.includes("SA"), copied);
    await click(missing);
    check("clicking a chip that can't open opens nothing", !calls.some((c) => c.startsWith("openFeed:")) && !toasts().length, { calls, toasts: toasts() });
    await click(shop);
    check("clicking a chip opens the feed inspected, never subscribed", calls.includes("openFeed:" + A + "/shop-app") && !calls.includes("subscribe"), calls);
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
    check("tapping a chip that can't open says why once", JSON.stringify(toasts()) === JSON.stringify([FEED_REASONS.missing]) && !calls.some((c) => c.startsWith("openFeed:")), { toasts: toasts(), calls });
  } else if (platform === "desktop" && view === "chip-pending") {
    const shop = chip(SHOP);
    check("before the core answers, a mention stays as written", !!shop && !shop.classList.contains("on") && !shop.classList.contains("off") && (shop.textContent ?? "").trim() === SHOP && shop.getBoundingClientRect().width > 60, shop?.outerHTML);
    (release as (() => void) | null)?.(); await settled(4);
    check("then becomes its chip", !!chip(SHOP)?.classList.contains("on"), chip(SHOP)?.outerHTML);
  }
  window.feedsB2Result = { platform, view, checks, calls };
}
run().catch((e) => { window.feedsB2Error = String(e?.stack || e); });
