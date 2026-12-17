// The browser mock's feeds (Mail hub 2.11.0 feeds; team model feeds-data-model.md rev 2), so the list and the feed
// view run in a plain browser without a hub. A small stand-in for the hub's rules: pages of 32, a jump of at most 256,
// and everything a load returns is read (A8.3). Seeded on the mock's `office` hub:
//   #shop-app "Shop app"       subscribed, 3 unread, a picture, a reply, a removed post, reactions, a file
//   #release-notes             inspecting, read 2 days ago (the row stays as it was left)
//   #build "Build updates"     subscribed, 400 posts; unread blocks of 8, 8 and 260 behind read stretches (the
//                              divider, unread_skips, a jump continuing past 256, "Earlier posts you've read · Show")
//   #design-review             on the hub, not in the list (New chat, `#`); any other valid slug is missing
// URL parameters: ?feeds=0 (office has no feeds), ?feedgone=build (the operator removed #build), ?feedlive=1 (a post
// in #shop-app every 40 s).
import type { Api, Feed, FeedFile, FeedLoaded, FeedOpened, FeedPost, FeedRef, FeedTimeline, HcEvent, HubStatus, PictureRecord } from "../api";
import { feedKey, feedLink, feedMention, feedOf, validFeedSlug } from "./feedkey.ts";

export const MOCK_FEEDS_HUB_ID = "96f6f426-1c2b-4d5e-9f00-7a1b2c3d4e5f";
const PAGE = 32, MAX = 256;

interface HubPost {
  id: string; seq: number; from: string; author_ref: string; at: number; body: string; reply_to: string | null;
  files: { id: string; name: string; bytes: number; mime: string }[];
  reactions: { emoji: string; actors: string[] }[]; removed: boolean;
}
interface MockFeed {
  slug: string; name: string | null; name_by: string | null; name_at: number | null;
  picture: boolean; subscribed: boolean; listed: boolean; gone: boolean;
  posts: HubPost[]; read: Set<number>; inspectedAt: number | null; lastSeen: number | null;
}
/** One window: the loaded posts (by seq), the posts above which a read stretch was skipped, what was unread when loaded. */
interface Win { loaded: Set<number>; skipped: Set<number>; wasUnread: Set<number> }

export interface MockFeedsContext {
  params: URLSearchParams;
  emit: (e: HcEvent) => void;
  me: () => string | null;
  hubs: () => HubStatus[];
  office: string;
  now: () => number;
}

const iso = (t: number) => new Date(t).toISOString();
const clone = <T,>(v: T): T => JSON.parse(JSON.stringify(v)) as T;

function png(text: string): string | null {
  try {
    const c = document.createElement("canvas"); c.width = c.height = 64;
    const g = c.getContext("2d"); if (!g) return null;
    g.fillStyle = "#4a2a37"; g.fillRect(0, 0, 64, 64);
    g.fillStyle = "#f28fb1"; g.font = "bold 26px sans-serif"; g.textAlign = "center"; g.textBaseline = "middle";
    g.fillText(text, 32, 34);
    return c.toDataURL("image/png").split(",")[1] ?? null;
  } catch { return null; }
}

export function mockFeeds(ctx: MockFeedsContext) {
  const { params, emit, me, office, now } = ctx;
  const on = params.get("feeds") !== "0";
  const ORG = "orgtree.alex.7c41d2", MAYA = "maya.e71f2b", CI = "nightly-ci.alex.8d21e0", ME = "alex.3be2c9";
  const ref = (a: string) => "r-" + a.slice(-6);
  const t0 = now();
  const mk = (slug: string, seq: number, from: string, minsAgo: number, body: string, extra: Partial<HubPost> = {}): HubPost =>
    ({ id: slug.slice(0, 2) + "p" + seq, seq, from, author_ref: ref(from), at: t0 - minsAgo * 60e3, body, reply_to: null, files: [], reactions: [], removed: false, ...extra });

  const feeds = new Map<string, MockFeed>();
  const add = (f: MockFeed) => feeds.set(f.slug, f);
  {
    const s = "shop-app";
    const posts = [
      mk(s, 1, ORG, 300, "Taking the checkout tests until 14:00. Branch checkout-tests."),
      mk(s, 2, MAYA, 290, "Working on receipts. Not touching checkout."),
      mk(s, 3, ME, 280, "Thanks both."),
      mk(s, 4, MAYA, 270, "Fine. Leave the payment mock as it is, I changed it this morning.", { reply_to: "shp1" }),
      mk(s, 5, ORG, 200, "(removed)", { removed: true }),
      mk(s, 6, CI, 150, "Nightly build green on main.", { reactions: [{ emoji: "👍", actors: [MAYA, ME] }] }),
      mk(s, 7, MAYA, 120, "Mock-ups for the order history page.", { files: [{ id: "f7", name: "order-history.png", bytes: 182_044, mime: "image/png" }] }),
      mk(s, 8, ME, 100, "Looks good. **Ship it**."),
      mk(s, 9, ORG, 60, "Checkout tests are ready at commit 4f2a91c. Releasing the claim."),
      mk(s, 10, MAYA, 52, "Receipts done. Starting on the order history page."),
      mk(s, 11, ORG, 40, "Order history needs the checkout API from 4f2a91c; pulling it now.", { reactions: [{ emoji: "🎉", actors: [MAYA] }] }),
    ];
    add({ slug: s, name: "Shop app", name_by: MAYA, name_at: t0 - 2 * 864e5, picture: true, subscribed: true, listed: true, gone: false,
      posts, read: new Set([1, 2, 3, 4, 5, 6, 7, 8]), inspectedAt: t0 - 110 * 60e3, lastSeen: 8 });
  }
  {
    const s = "release-notes";
    const posts = Array.from({ length: 9 }, (_, i) => mk(s, i + 1, i % 2 ? ORG : CI, 6 * 864e5 / 60e3 - i * 600, `Release notes ${i + 1}: what changed in build ${100 + i}.`));
    add({ slug: s, name: null, name_by: null, name_at: null, picture: false, subscribed: false, listed: true, gone: false,
      posts, read: new Set([1, 2, 3, 4, 5, 6]), inspectedAt: t0 - 2 * 864e5, lastSeen: 6 });
  }
  {
    const s = "build";
    const posts = Array.from({ length: 400 }, (_, i) => mk(s, i + 1, i % 3 ? CI : ORG, (400 - i) * 7, `Build ${1000 + i}: ${i % 5 ? "green" : "red, see the log"}.`));
    // unread: 353-360 (8), 333-340 (8), 41-300 (260); everything else read
    const unread = (n: number) => (n >= 353 && n <= 360) || (n >= 333 && n <= 340) || (n >= 41 && n <= 300);
    add({ slug: s, name: "Build updates", name_by: CI, name_at: t0 - 9 * 864e5, picture: false, subscribed: true, listed: true,
      gone: params.get("feedgone") === "build", posts, read: new Set(posts.filter((p) => !unread(p.seq)).map((p) => p.seq)), inspectedAt: t0 - 864e5, lastSeen: 400 });
  }
  {
    const s = "design-review";
    const posts = [mk(s, 1, MAYA, 3000, "Weekly design review: Thursdays 15:00."), mk(s, 2, ORG, 2000, "Agenda for this week is in the doc.")];
    add({ slug: s, name: "Design review", name_by: MAYA, name_at: t0 - 5 * 864e5, picture: false, subscribed: false, listed: false, gone: false, posts, read: new Set(), inspectedAt: null, lastSeen: null });
  }
  const pendingCreate = new Map<string, string>(); // key -> hub
  const pendingName = new Map<string, string>(); // key -> the create step's Name (rev 4), kept like the draft
  const windows = new Map<string, Win>();
  const pictures = new Map<string, PictureRecord | null>();

  const officeStatus = () => ctx.hubs().find((h) => h.url === office);
  // model rev 5: `hub` is a saved URL or a full hub id; an id goes through the first connected URL reporting it with feeds
  const routeOf = (hub: string): string | null =>
    hub.includes("://") ? hub : ctx.hubs().find((h) => h.hub_id === hub && h.state === "connected" && h.features.includes("feeds"))?.url ?? null;
  const usable = (hub: string): string | null => {
    const h = ctx.hubs().find((x) => x.url === hub);
    if (!h) return "That hub isn't one of yours.";
    if (!h.features.includes("feeds")) return `${h.name} has no feeds (it needs Mail hub 2.11.0 or later).`;
    if (h.state !== "connected") return `${h.name} isn't connected.`;
    return null;
  };
  const myHubIds = () => ctx.hubs().map((h) => h.hub_id).filter((x): x is string => !!x);
  const keyOf = (slug: string) => feedKey(MOCK_FEEDS_HUB_ID, slug);
  const slugOf = (key: string) => { const f = feedOf(key); return f && f.hubId === MOCK_FEEDS_HUB_ID ? f.slug : null; };
  const isMine = (from: string) => from === (me() ?? ME);
  const unreadOf = (f: MockFeed, p: HubPost) => !p.removed && !isMine(p.from) && !f.read.has(p.seq);
  const win = (key: string): Win => { let w = windows.get(key); if (!w) windows.set(key, (w = { loaded: new Set(), skipped: new Set(), wasUnread: new Set() })); return w; };
  const pictureMeta = (f: MockFeed) => f.picture ? { revision: "1-" + f.slug, sha256: "mock-" + f.slug, width: 64, height: 64, bytes: 1024 } : null;
  const preview = (p: HubPost) => p.removed ? "" : p.body.replace(/\s+/g, " ").slice(0, 120);

  const feedRow = (f: MockFeed): Feed => {
    const visible = f.posts.filter((p) => !p.removed);
    const newest = f.posts[f.posts.length - 1];
    const seen = f.lastSeen != null ? f.posts.find((p) => p.seq === f.lastSeen) : undefined;
    const last = f.subscribed ? newest : seen;
    return {
      key: keyOf(f.slug), hub: office, hub_id: MOCK_FEEDS_HUB_ID, slug: f.slug, name: f.name, name_by: f.name_by, name_at: f.name_at ? iso(f.name_at) : null,
      picture: pictureMeta(f), picture_by: f.picture ? MAYA : null, picture_at: f.picture ? iso(t0 - 3 * 864e5) : null,
      state: f.subscribed ? "subscribed" : "inspecting", listed: f.listed,
      unread: f.subscribed ? visible.filter((p) => unreadOf(f, p)).length : 0,
      // subscribed: the newest post, else the last visit (as the core)
      sort_at: f.subscribed && newest ? iso(newest.at) : (f.inspectedAt ? iso(f.inspectedAt) : null),
      last: last ? { post_id: last.id, from: last.from, preview: preview(last), files: last.files.length, at: iso(last.at), removed: last.removed, outgoing: isMine(last.from) } : null,
      empty: f.posts.length === 0,
      mention: feedMention(MOCK_FEEDS_HUB_ID, f.slug, myHubIds()), link: feedLink(MOCK_FEEDS_HUB_ID, f.slug),
      pending_create: false, gone: f.gone, unavailable: f.gone ? null : usable(office),
    };
  };
  const pendingRow = (key: string, hub: string): Feed => {
    const slug = feedOf(key)!.slug;
    return { key, hub, hub_id: MOCK_FEEDS_HUB_ID, slug, name: pendingName.get(key) ?? null, name_by: null, name_at: null, picture: null, picture_by: null, picture_at: null,
      state: "inspecting", listed: false, unread: 0, sort_at: null, last: null, empty: false, mention: feedMention(MOCK_FEEDS_HUB_ID, slug, myHubIds()),
      link: feedLink(MOCK_FEEDS_HUB_ID, slug), pending_create: true, gone: false, unavailable: usable(hub) };
  };
  const postOf = (f: MockFeed, w: Win, p: HubPost): FeedPost => {
    const parent = p.reply_to ? f.posts.find((x) => x.id === p.reply_to) : undefined;
    return {
      id: p.id, key: keyOf(f.slug), seq: String(p.seq), from: p.from, author_ref: p.author_ref, outgoing: isMine(p.from), at: iso(p.at),
      body: p.removed ? "" : p.body, reply_to: p.reply_to,
      quote: p.reply_to ? { id: p.reply_to, seq: parent ? String(parent.seq) : null, from: parent && !parent.removed ? parent.from : null, preview: parent && !parent.removed ? preview(parent) : null } : null,
      files: p.removed ? [] : p.files.map((x): FeedFile => ({ id: x.id, local_id: p.id + "-" + x.id, name: x.name, bytes: x.bytes, mime: x.mime, source: null, local_path: null, state: "remote", error: null })),
      reactions: p.removed ? [] : p.reactions.map((r) => ({ emoji: r.emoji, count: r.actors.length, actors: r.actors, mine: r.actors.includes(me() ?? ME) })),
      removed: p.removed, unread: unreadOf(f, p), was_unread: w.wasUnread.has(p.seq), skipped_above: w.skipped.has(p.seq) || undefined,
    };
  };
  const timeline = (key: string): FeedTimeline => {
    const slug = slugOf(key), f = slug ? feeds.get(slug) : undefined;
    if (!f) return { key, posts: [], older: 0, unread_behind: 0, unread_skips: false, loading: false, error: pendingCreate.has(key) ? null : "This feed isn't on any of your hubs." };
    const w = win(key);
    const loaded = f.posts.filter((p) => w.loaded.has(p.seq));
    const oldest = loaded[0]?.seq ?? Infinity;
    const notLoaded = f.posts.filter((p) => !w.loaded.has(p.seq));
    const behind = f.posts.filter((p) => p.seq < oldest && !p.removed);
    const unreadBehind = notLoaded.filter((p) => unreadOf(f, p)).length;
    const next = behind[behind.length - 1];
    return {
      key, posts: loaded.map((p) => postOf(f, w, p)), older: f.posts.filter((p) => p.seq < oldest && !p.removed).length,
      unread_behind: unreadBehind, unread_skips: unreadBehind > 0 && !!next && !unreadOf(f, next), loading: false,
      error: f.gone ? "This feed was removed by the hub's operator." : usable(office),
    };
  };
  /** Load these posts into the window: what was unread is read now and stays `was_unread` until the next open. */
  const load = (key: string, f: MockFeed, posts: HubPost[]): FeedLoaded => {
    const w = win(key);
    let added = 0, were = 0;
    for (const p of posts) {
      if (!w.loaded.has(p.seq)) { w.loaded.add(p.seq); added++; }
      if (unreadOf(f, p)) { were++; w.wasUnread.add(p.seq); f.read.add(p.seq); }
    }
    emit({ type: "feed", key }); emit({ type: "feeds" });
    return { added, were_unread: were };
  };
  const need = (key: string) => {
    const slug = slugOf(key), f = slug ? feeds.get(slug) : undefined;
    if (!f) throw "This feed isn't on any of your hubs.";
    if (f.gone) throw "This feed was removed by the hub's operator.";
    const why = usable(office); if (why) throw why;
    return f;
  };
  const oldestLoaded = (f: MockFeed, w: Win) => f.posts.find((p) => w.loaded.has(p.seq))?.seq ?? f.posts.length + 1;
  /** The newest unread run behind the window, as [newest, oldest] seqs. */
  const nextRun = (f: MockFeed, w: Win): [number, number] | null => {
    const below = f.posts.filter((p) => p.seq < oldestLoaded(f, w) && !p.removed).reverse();
    const i = below.findIndex((p) => unreadOf(f, p));
    if (i < 0) return null;
    let j = i; while (j + 1 < below.length && unreadOf(f, below[j + 1])) j++;
    return [below[i].seq, below[j].seq];
  };
  const range = (f: MockFeed, hi: number, lo: number) => f.posts.filter((p) => p.seq <= hi && p.seq >= lo);
  const markSkip = (f: MockFeed, w: Win, newest: number) => {
    const o = oldestLoaded(f, w);
    if (f.posts.some((p) => p.seq > newest && p.seq < o && !p.removed)) w.skipped.add(o);
  };

  if (on && params.get("feedlive") === "1") {
    setInterval(() => {
      const f = feeds.get("shop-app")!;
      const p = mk("shop-app", f.posts.length + 1, MAYA, 0, `Live post ${f.posts.length + 1}.`);
      p.at = now(); f.posts.push(p);
      const key = keyOf(f.slug);
      if (windows.get(key)?.loaded.size) win(key).loaded.add(p.seq);
      emit({ type: "feed", key }); emit({ type: "feeds" });
      emit({ type: "feed_incoming", owner: me() ?? ME, key, post_id: p.id, from: p.from, count: 1, preview: preview(p), quiet: false, catch_up: false });
    }, 40_000);
  }

  const api: Pick<Api, "feeds" | "findFeeds" | "resolveFeed" | "openFeed" | "feedRefs" | "feedTimeline" | "feedOpen" | "feedLoadOlder" |
    "feedLoadUnread" | "feedJump" | "feedShowSkipped" | "feedReveal" | "feedTrim" | "feedShown" | "feedSubscribe" | "feedUnsubscribe" |
    "feedRemoveFromList" | "feedSubscribers" | "feedFiles" | "feedPicture" | "feedSend" | "feedRetry" | "feedDiscardPost" | "feedRemovePost" | "feedReact" |
    "feedSetName" | "feedSetPicture" | "feedBody" | "feedDownload" | "feedCancelTransfer" | "feedOpenFile" | "feedFilePreview" | "feedMediaUrl"> = {
    feeds: async () => on ? [...feeds.values()].filter((f) => f.listed).map(feedRow) : [],
    findFeeds: async (q) => {
      if (!on) return { hits: [], unavailable: [] };
      const why = usable(office);
      if (why) return { hits: [], unavailable: [{ hub: office, reason: why }] };
      const qq = q.trim().replace(/^#/, "").toLowerCase();
      const hits = [...feeds.values()].filter((f) => !f.gone && (f.slug.startsWith(qq) || (f.name ?? "").toLowerCase().startsWith(qq)))
        .sort((a, b) => Number(b.listed) - Number(a.listed) || a.slug.localeCompare(b.slug))
        .map((f) => { const r = feedRow(f); return { key: r.key, hub: r.hub, hub_id: r.hub_id, slug: r.slug, name: r.name, picture: r.picture, listed: f.listed, state: r.state, mention: r.mention }; });
      return { hits, unavailable: [] };
    },
    resolveFeed: async (hubOrId, slug): Promise<FeedOpened> => {
      const hub = routeOf(hubOrId);
      if (!hub) return { result: "unavailable", reason: "That feed's hub isn't connected on this device." };
      const why = on ? usable(hub) : "This hub has no feeds (it needs Mail hub 2.11.0 or later).";
      if (why) return { result: "unavailable", reason: why };
      const f = feeds.get(slug);
      if (!f) return { result: "missing" };
      return f.gone ? { result: "gone" } : { result: "opened", feed: feedRow(f) };
    },
    openFeed: async (hubOrId, slug, create = false, name: string | null = null): Promise<FeedOpened> => {
      if (create && !hubOrId.includes("://")) throw "A feed link can't create a feed.";
      const hub = routeOf(hubOrId);
      if (!hub) return { result: "unavailable", reason: "That feed's hub isn't connected on this device." };
      if (!validFeedSlug(slug)) throw "A feed's name is lowercase letters and digits in groups joined by single hyphens, up to 64.";
      const why = on ? usable(hub) : "This hub has no feeds (it needs Mail hub 2.11.0 or later).";
      if (why) return { result: "unavailable", reason: why };
      const f = feeds.get(slug);
      if (f?.gone) return { result: "gone" };
      if (f) {
        if (!f.listed) { f.listed = true; f.inspectedAt = now(); emit({ type: "feeds" }); }
        return { result: "opened", feed: feedRow(f) };
      }
      if (!create) return { result: "missing" };
      const key = keyOf(slug); pendingCreate.set(key, hub);
      const typed = name?.trim() ?? "";
      if (typed && typed !== slug) pendingName.set(key, typed);
      else if (name !== null) pendingName.delete(key);
      return { result: "opened", feed: pendingRow(key, hub) };
    },
    feedRefs: async (refs) => refs.map(({ mention, via }): FeedRef => {
      const m = /^@feed:(?:([0-9a-f]{8,32})\/)?([a-z0-9]+(?:-[a-z0-9]+)*)$/.exec(mention);
      const none = (status: FeedRef["status"], reason: string): FeedRef => ({ mention, status, key: null, hub: null, name: null, picture: null, reason });
      if (!m) return none("missing", "That isn't a feed mention.");
      const [, hubPart, slug] = m;
      const hubs = ctx.hubs().filter((h) => h.hub_id && (hubPart ? h.hub_id.replace(/-/g, "").startsWith(hubPart) : (via ? h.url === via : true)));
      if (hubs.length !== 1 && !(hubs.length > 1 && new Set(hubs.map((h) => h.hub_id)).size === 1)) {
        return hubs.length ? none("ambiguous", "More than one of your hubs could be meant.") : none("unreachable", "That feed's hub isn't one of yours.");
      }
      const why = usable(hubs[0].url);
      if (why || !on) return none("unreachable", why ?? "This hub has no feeds.");
      const f = feeds.get(slug);
      if (!f) return none("missing", `There is no #${slug} on ${hubs[0].name}.`);
      if (f.gone) return { mention, status: "gone", key: keyOf(slug), hub: office, name: f.name, picture: null, reason: "This feed was removed by the hub's operator." };
      return { mention, status: "found", key: keyOf(slug), hub: office, name: f.name, picture: pictureMeta(f), reason: null };
    }),
    feedTimeline: async (key) => timeline(key),
    feedOpen: async (key) => {
      if (pendingCreate.has(key)) return timeline(key);
      const f = need(key), w = win(key);
      w.wasUnread.clear(); w.skipped.clear();
      // the newest page, read through `read` (it marks what it returns)
      const visible = f.posts.filter((p) => !p.removed);
      w.loaded.clear();
      load(key, f, f.posts.filter((p) => p.seq >= (visible[Math.max(0, visible.length - PAGE)]?.seq ?? 1)));
      f.inspectedAt = now(); f.lastSeen = f.posts[f.posts.length - 1]?.seq ?? null;
      return timeline(key);
    },
    feedLoadOlder: async (key) => {
      const f = need(key), w = win(key);
      const o = oldestLoaded(f, w);
      return load(key, f, f.posts.filter((p) => p.seq < o).slice(-PAGE));
    },
    feedLoadUnread: async (key) => {
      const f = need(key), w = win(key);
      const run = nextRun(f, w);
      if (!run) return { added: 0, were_unread: 0 };
      markSkip(f, w, run[0]);
      return load(key, f, f.posts.filter((p) => p.seq <= run[0]).slice(-PAGE));
    },
    feedJump: async (key) => {
      const f = need(key), w = win(key);
      const run = nextRun(f, w);
      if (!run) return { added: 0, were_unread: 0, land: null };
      markSkip(f, w, run[0]);
      const take = range(f, run[0], run[1]).slice(-MAX);
      const r = load(key, f, take);
      return { ...r, land: take[0]?.id ?? null };
    },
    feedShowSkipped: async (key, above) => {
      const f = need(key), w = win(key);
      const top = f.posts.find((p) => p.id === above);
      if (!top || !w.skipped.has(top.seq)) return { added: 0, were_unread: 0 };
      w.skipped.delete(top.seq);
      const below = f.posts.filter((p) => p.seq < top.seq && w.loaded.has(p.seq));
      const floor = below[below.length - 1]?.seq ?? 0;
      return load(key, f, f.posts.filter((p) => p.seq < top.seq && p.seq > floor));
    },
    feedReveal: async (key, id) => {
      const f = need(key), w = win(key);
      const p = f.posts.find((x) => x.id === id);
      if (!p || p.removed) return { added: 0, were_unread: 0, land: null };
      if (w.loaded.has(p.seq)) return { added: 0, were_unread: 0, land: id };
      const above = f.posts.find((x) => x.seq > p.seq && w.loaded.has(x.seq));
      if (above) w.skipped.delete(above.seq);
      const r = load(key, f, f.posts.filter((x) => x.seq >= p.seq && (!above || x.seq < above.seq)));
      return { ...r, land: id };
    },
    feedTrim: async (key, keep) => {
      const w = windows.get(key); if (!w) return;
      const seqs = [...w.loaded].sort((a, b) => a - b);
      for (const s of seqs.slice(0, Math.max(0, seqs.length - keep))) { w.loaded.delete(s); w.skipped.delete(s); }
      emit({ type: "feed", key });
    },
    feedShown: async (key, ids) => {
      const slug = slugOf(key), f = slug ? feeds.get(slug) : undefined;
      if (!f) return;
      const w = win(key);
      let changed = false;
      for (const p of f.posts) if (ids.includes(p.id) && unreadOf(f, p)) { f.read.add(p.seq); w.wasUnread.add(p.seq); changed = true; }
      f.inspectedAt = now();
      if (changed) { emit({ type: "feed", key }); emit({ type: "feeds" }); }
    },
    feedSubscribe: async (key) => {
      const f = need(key);
      f.subscribed = true; f.listed = true;
      // the newest unread page, quietly
      const unread = f.posts.filter((p) => unreadOf(f, p)).slice(-PAGE);
      const r = load(key, f, unread);
      return r;
    },
    feedUnsubscribe: async (key) => { const f = need(key); f.subscribed = false; emit({ type: "feeds" }); },
    feedRemoveFromList: async (key) => {
      if (pendingCreate.delete(key)) return;
      const slug = slugOf(key), f = slug ? feeds.get(slug) : undefined;
      if (!f) return;
      f.subscribed = false; f.listed = false; windows.delete(key); emit({ type: "feeds" });
    },
    feedSubscribers: async (key) => {
      const f = need(key);
      const rows = [ORG, MAYA, CI].map((address) => ({ address, author_ref: ref(address) }));
      if (f.subscribed) rows.push({ address: me() ?? ME, author_ref: ref(me() ?? ME) });
      rows.sort((a, b) => a.address.localeCompare(b.address));
      return { rows, count: rows.length, next: null };
    },
    feedFiles: async (key) => {
      const slug = slugOf(key), f = slug ? feeds.get(slug) : undefined;
      if (!f) return { posts: [], next: null };
      const w = win(key);
      return { posts: f.posts.filter((p) => p.files.length && !p.removed).reverse().map((p) => postOf(f, w, p)), next: null };
    },
    feedPicture: async (key) => {
      const slug = slugOf(key), f = slug ? feeds.get(slug) : undefined;
      const meta = f && pictureMeta(f);
      if (!meta) return null;
      if (!pictures.has(key)) pictures.set(key, { ...meta, data: png("SA") });
      return clone(pictures.get(key) ?? null);
    },
    feedSend: async () => { throw "Feeds: feedSend isn't built yet."; },
    feedRetry: async () => { throw "Feeds: feedRetry isn't built yet."; },
    feedDiscardPost: async () => { throw "Feeds: feedDiscardPost isn't built yet."; },
    feedRemovePost: async () => { throw "Feeds: feedRemovePost isn't built yet."; },
    feedReact: async () => { throw "Feeds: feedReact isn't built yet."; },
    feedSetName: async () => { throw "Feeds: feedSetName isn't built yet."; },
    feedSetPicture: async () => { throw "Feeds: feedSetPicture isn't built yet."; },
    feedBody: async () => { throw "Feeds: feedBody isn't built yet."; },
    feedDownload: async () => { throw "Feeds: feedDownload isn't built yet."; },
    feedCancelTransfer: async () => { throw "Feeds: feedCancelTransfer isn't built yet."; },
    feedOpenFile: async () => { throw "Feeds: feedOpenFile isn't built yet."; },
    // a drawn picture for #shop-app's image file; anything else has no preview
    feedFilePreview: async (key, id, file) => {
      const slug = slugOf(key), f = slug ? feeds.get(slug) : undefined;
      const p = f?.posts.find((x) => x.id === id && !x.removed);
      const x = p?.files.find((y) => p.id + "-" + y.id === file);
      const data = x?.mime?.startsWith("image/") ? png("OH") : null;
      if (!data) throw "no preview";
      return Uint8Array.from(atob(data), (ch) => ch.charCodeAt(0)).buffer as ArrayBuffer;
    },
    feedMediaUrl: () => null,
  };
  return { api, on, status: officeStatus };
}
