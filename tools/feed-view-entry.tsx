// Mounted App on the browser mock's feeds (src/lib/mockFeeds.ts): the open feed of Feeds B3 (design 5.3, mockup sections
// 3 and 7). The header and its Subscribe button, the posts of many senders, the "since" line, the unread divider loading
// under itself while the reader's place stays, the up jump landing on each unread block's oldest post, and the dashed
// line over skipped read posts. Synthetic data only: no hub, network or real clipboard. ?platform=desktop|android
import { createRoot, type Root } from "react-dom/client";
import App from "../src/App";
import { api } from "../src/api";
import { mockApi } from "../src/lib/mock";
import { feedKey } from "../src/lib/feedkey";
import { MOCK_FEEDS_HUB_ID } from "../src/lib/mockFeeds";

type Check = { name: string; ok: boolean; detail?: unknown };
declare global {
  interface Window {
    feedFixture?: { checks: Check[]; platform: string; step: (name: string) => Promise<unknown> };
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
  Object.assign(api, mockApi, {
    takePendingChat: async () => { const p = pending; pending = null; return p; },
    takePendingLink: async () => { const l = pendingLink; pendingLink = null; return l; },
  });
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

  const steps: Record<string, () => Promise<unknown>> = {
    "subscribed-header": async () => {
      await open("shop-app");
      const n2 = text(".conv-head .n2, .appbar .s") ?? "";
      const btn = view()?.querySelector<HTMLElement>(".feed-sub");
      check("header: the display name with the slug beside it (mockup 3 and 7 D), and the Feed chip on desktop", text(".conv-head .name, .appbar .n .ell") === "Shop app" && text(".slug") === "#shop-app" && (platform === "android" || text(".chip.k-feed") === "Feed"), { name: text(".conv-head .name, .appbar .n .ell"), slug: text(".slug") });
      check("header: 'Subscribed' with the hub", n2.startsWith("Subscribed") && n2.includes("office"), n2);
      check("a subscribed feed's button is the outlined 'Subscribed' with a tick", !!btn && btn.textContent === "Subscribed" && !btn.classList.contains("primary"), btn?.outerHTML);
      return n2;
    },
    "posts": async () => {
      const lines = [...(view()?.querySelectorAll<HTMLElement>(".msg-by") ?? [])];
      const own = view()?.querySelectorAll(".msg.out .msg-by").length ?? -1;
      const removed = [...(view()?.querySelectorAll<HTMLElement>(".msg.removed") ?? [])].map((e) => e.textContent);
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
      const h = info?.querySelector(".feed-subs h4")?.textContent ?? "";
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
    "feed-menu": async () => {
      // Android: the app bar's menu is the feed's (desktop has none: its header carries the buttons)
      if (platform !== "android") return { skipped: "desktop" };
      document.querySelector<HTMLElement>('.appbar [aria-label="More"]')?.click();
      await until(() => !!document.querySelector('.sheet[aria-label="Feed menu"]'), 3000);
      const sheet = document.querySelector<HTMLElement>('.sheet[aria-label="Feed menu"]');
      const items = [...(sheet?.querySelectorAll<HTMLElement>(".mi") ?? [])].map((b) => b.textContent);
      check("Android: the app bar's menu is the feed's: Feed info, Copy mention, Remove from list", JSON.stringify(items) === JSON.stringify(["Feed info", "Copy mention", "Remove from list"]), items);
      document.querySelector<HTMLElement>(".sheet-scrim")?.click();
      await settle();
      return { items };
    },
    "feed-link": async () => {
      // a hubchat://feed link (K19) opens its feed through the core by the hub's id; one naming no feed says so (K19)
      const toasts = () => [...document.querySelectorAll(".toast")].map((t) => t.textContent ?? "");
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
  };
  window.feedFixture = { checks, platform, step: async (name) => { const f = steps[name]; if (!f) throw Error("no step " + name); return f(); } };
}
run().catch((e) => { window.feedFixtureError = String(e?.stack || e); });
