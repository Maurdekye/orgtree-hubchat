// The browser mock's feeds (Mail hub 2.11.0 feeds; team model feeds-data-model.md rev 2), so the list and the feed
// view run in a plain browser without a hub. A small stand-in for the hub's rules: pages of 32, a jump of at most 256,
// and everything a load returns is read (A8.3). Seeded on the mock's `office` hub:
//   #shop-app "Shop app"       subscribed, 3 unread, a picture, a reply, a removed post, reactions, a file
//   #release-notes             inspecting, read 2 days ago (the row stays as it was left)
//   #build "Build updates"     subscribed, 400 posts; unread blocks of 8, 8 and 260 behind read stretches (the
//                              divider, unread_skips, a jump continuing past 256, "Earlier posts you've read · Show")
//   #design-review             on the hub, not in the list (New chat, `#`), no picture; any other valid slug is missing
//   #ops-handbook "Ops handbook" on the hub, not in the list, with a picture (K68: its hits and chips carry only
//                              `picture_at`; feedPicture(key, picture_at) asks once and keeps it; `pictureRequests`
//                              counts what reached the "hub", per feed and picture_at; window.__hcFeedPictures reads it)
// URL parameters: ?feeds=0 (office has no feeds), ?feedgone=build (the operator removed #build), ?feedlive=1 (a post
// in #shop-app every 40 s), ?feedfailed=1 (an own post of #shop-app that failed: Retry sends it, Delete drops it).
// The write calls answer as the core does (B4b; engine_feeds_write.rs): a post shows at once as queued at the end of
// the window, then sending (its files going up with `transfer` events), then as an own post under the hub's id and the
// next number; the first post to a feed confirmed in New chat puts it on the hub and in the list. Reactions show as
// pending, then as the hub's word. A text over 64 KiB comes back as its first 20,000 characters with `body_bytes`.
import type { Api, DownloadStatus, Feed, FeedFile, FeedLoaded, FeedOpened, FeedPost, FeedRef, FeedTimeline, HcEvent, HubStatus, NewFeedPost, PictureRecord } from "../api";
import { isVoiceNote, VOICE_NOTE } from "./media.ts";
import { feedKey, feedLink, feedMention, feedOf, mentionHubs, validFeedSlug } from "./feedkey.ts";
import { parseFeedToken } from "./feedRefs.ts";

export const MOCK_FEEDS_HUB_ID = "96f6f426-1c2b-4d5e-9f00-7a1b2c3d4e5f";
const PAGE = 32, MAX = 256;

/** A file on a post. The seeded ones are the hub's only (remote); an own post's keeps its source, and a download
 *  gives any of them its own state. */
interface HubFile {
  id: string; name: string; bytes: number; mime: string;
  local_id?: string; source?: string | null; state?: string; local_path?: string | null; error?: string | null; download?: DownloadStatus | null;
}
interface HubPost {
  id: string; seq: number; from: string; author_ref: string; at: number; body: string; reply_to: string | null;
  files: HubFile[];
  reactions: { emoji: string; actors: string[] }[]; removed: boolean;
  /** Our reactions not answered by the hub yet. */
  pending?: { emoji: string; op: "add" | "remove" }[];
}
interface MockFeed {
  slug: string; name: string | null; name_by: string | null; name_at: number | null;
  picture: boolean; subscribed: boolean; listed: boolean; gone: boolean;
  posts: HubPost[]; read: Set<number>; inspectedAt: number | null; lastSeen: number | null;
  /** A picture set here (the seeded one is revision 1, by Maya). */
  pictureRev?: number; pictureBy?: string; pictureAt?: number;
  /** 5b (data model rev 7): only mentions and replies notify (the account's choice), and the posts the hub marked as
   *  a reference for you (by seq). */
  refsOnly?: boolean; refs?: Set<number>;
}
/** An own post not on the hub yet (the core's feed_outbox). */
interface OutFile { local_id: string; id: string | null; name: string; bytes: number; mime: string | null; source: string; state: string; error: string | null }
interface OutPost { id: string; key: string; body: string; reply_to: string | null; at: number; state: "queued" | "sending" | "failed"; error: string | null; files: OutFile[] }
/** One window: the loaded posts (by seq), the posts above which a read stretch was skipped, what was unread when loaded. */
interface Win { loaded: Set<number>; skipped: Set<number>; wasUnread: Set<number> }

export interface MockFeedsContext {
  params: URLSearchParams;
  emit: (e: HcEvent) => void;
  me: () => string | null;
  hubs: () => HubStatus[];
  office: string;
  now: () => number;
  /** The write path's pauses (default: real time); tests pass one that doesn't wait. */
  wait?: (ms: number) => Promise<void>;
  /** feedOpenFile's stand-in for the system opening a file (the chat mock's openAttachment). */
  toast?: (text: string) => void;
}

const iso = (t: number) => new Date(t).toISOString();
/** P1: a text over 64 KiB comes as its first 20,000 characters plus its size in bytes. */
const LONG_BYTES = 64 * 1024, LONG_CUT = 20_000;
const utf8 = (s: string) => new TextEncoder().encode(s).length;
const MIMES: Record<string, string> = { png: "image/png", jpg: "image/jpeg", jpeg: "image/jpeg", gif: "image/gif", webp: "image/webp", txt: "text/plain",
  md: "text/markdown", pdf: "application/pdf", zip: "application/zip", mp4: "video/mp4", webm: "video/webm", mp3: "audio/mpeg", ogg: "audio/ogg" };
const mimeOf = (name: string) => MIMES[name.split(".").pop()?.toLowerCase() ?? ""] ?? "application/octet-stream";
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
  /** 5b: ?feedchoice=1 puts shop-app (one unread reference) and build (none) under "Only mentions and replies". */
  const choice = params.get("feedchoice") === "1";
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
      posts, read: new Set([1, 2, 3, 4, 5, 6, 7, 8]), inspectedAt: t0 - 110 * 60e3, lastSeen: 8,
      // 5b, ?feedchoice=1: under "Only mentions and replies", the hub marked seq 10 as a reference for you (unread)
      ...(choice ? { refsOnly: true, refs: new Set([10]) } : {}) });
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
      gone: params.get("feedgone") === "build", posts, read: new Set(posts.filter((p) => !unread(p.seq)).map((p) => p.seq)), inspectedAt: t0 - 864e5, lastSeen: 400,
      // 5b, ?feedchoice=1: under the choice with no reference at all (a quiet feed)
      ...(choice ? { refsOnly: true, refs: new Set<number>() } : {}) });
  }
  {
    const s = "design-review";
    const posts = [mk(s, 1, MAYA, 3000, "Weekly design review: Thursdays 15:00."), mk(s, 2, ORG, 2000, "Agenda for this week is in the doc.")];
    add({ slug: s, name: "Design review", name_by: MAYA, name_at: t0 - 5 * 864e5, picture: false, subscribed: false, listed: false, gone: false, posts, read: new Set(), inspectedAt: null, lastSeen: null });
  }
  {
    const s = "ops-handbook";
    const posts = [mk(s, 1, ORG, 5000, "How we run the on-call rota."), mk(s, 2, MAYA, 4000, "Runbooks moved to the wiki.")];
    add({ slug: s, name: "Ops handbook", name_by: ORG, name_at: t0 - 6 * 864e5, picture: true, pictureAt: t0 - 4 * 864e5, pictureBy: ORG,
      subscribed: false, listed: false, gone: false, posts, read: new Set(), inspectedAt: null, lastSeen: null });
  }
  const pendingCreate = new Map<string, string>(); // key -> hub
  const pendingName = new Map<string, string>(); // key -> the create step's Name (rev 4), kept like the draft
  const windows = new Map<string, Win>();
  const pictures = new Map<string, PictureRecord | null>();
  /** K68: what feedPicture asked the "hub" for a feed with no row, per `${key} ${picture_at}`, and what it kept. */
  const pictureRequests = new Map<string, number>();
  const unlistedKept = new Map<string, { record: PictureRecord | null; at: string }>();
  const outbox: OutPost[] = [];
  const wait = ctx.wait ?? ((ms: number) => new Promise<void>((r) => setTimeout(r, ms)));
  if (on && params.get("feedfailed") === "1") {
    outbox.push({ id: "mock-failed-post", key: feedKey(MOCK_FEEDS_HUB_ID, "shop-app"), body: "Can someone look at the staging deploy? It has been red since this morning.",
      reply_to: null, at: t0 - 30 * 60e3, state: "failed", error: "The hub didn't answer (connection reset). Try again.", files: [] });
  }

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
  const keyOf = (slug: string) => feedKey(MOCK_FEEDS_HUB_ID, slug);
  const slugOf = (key: string) => { const f = feedOf(key); return f && f.hubId === MOCK_FEEDS_HUB_ID ? f.slug : null; };
  const isMine = (from: string) => from === (me() ?? ME);
  const unreadOf = (f: MockFeed, p: HubPost) => !p.removed && !isMine(p.from) && !f.read.has(p.seq);
  const win = (key: string): Win => { let w = windows.get(key); if (!w) windows.set(key, (w = { loaded: new Set(), skipped: new Set(), wasUnread: new Set() })); return w; };
  /** When the feed's picture last changed, as the hub says it (K68: what a found feed and a chip carry). */
  const pictureAtOf = (f: MockFeed) => f.pictureAt ? iso(f.pictureAt) : f.picture ? iso(t0 - 3 * 864e5) : null;
  const pictureMeta = (f: MockFeed) => !f.picture ? null : f.pictureRev
    ? { revision: f.pictureRev + "-" + f.slug, sha256: "mock-" + f.slug + "-" + f.pictureRev, width: 64, height: 64, bytes: 1024 }
    : { revision: "1-" + f.slug, sha256: "mock-" + f.slug, width: 64, height: 64, bytes: 1024 };
  /** 5b: why the choice can't be made (the core's `references_unavailable`): the row's reason, else a hub without
   *  `feed_references`. */
  const refsWhy = (hub: string, unavailable: string | null): string | null => {
    if (unavailable) return unavailable;
    const h = ctx.hubs().find((x) => x.url === hub);
    return h && !h.features.includes("feed_references") ? `${h.name} can't do this yet (it needs a newer Mail hub).` : null;
  };
  const preview = (p: HubPost) => p.removed ? "" : p.body.replace(/\s+/g, " ").slice(0, 120) || (p.files.length === 1 && isVoiceNote(p.files[0]!.name) ? VOICE_NOTE : "");

  const feedRow = (f: MockFeed): Feed => {
    const visible = f.posts.filter((p) => !p.removed);
    const newest = f.posts[f.posts.length - 1];
    const seen = f.lastSeen != null ? f.posts.find((p) => p.seq === f.lastSeen) : undefined;
    const last = f.subscribed ? newest : seen;
    return {
      key: keyOf(f.slug), hub: office, hub_id: MOCK_FEEDS_HUB_ID, slug: f.slug, name: f.name, name_by: f.name_by, name_at: f.name_at ? iso(f.name_at) : null,
      picture: pictureMeta(f), picture_by: f.pictureBy ?? (f.picture ? MAYA : null), picture_at: pictureAtOf(f),
      state: f.subscribed ? "subscribed" : "inspecting", listed: f.listed,
      unread: f.subscribed ? visible.filter((p) => unreadOf(f, p)).length : 0,
      // the row's post's time (subscribed: the newest; inspecting: the last one shown), else the last visit (as the core)
      sort_at: last ? iso(last.at) : (f.inspectedAt ? iso(f.inspectedAt) : null),
      last: last ? { post_id: last.id, from: last.from, preview: preview(last), files: last.files.length, at: iso(last.at), removed: last.removed, outgoing: isMine(last.from) } : null,
      empty: f.posts.length === 0,
      mention: feedMention(MOCK_FEEDS_HUB_ID, f.slug, ctx.hubs()), link: feedLink(MOCK_FEEDS_HUB_ID, f.slug),
      pending_create: false, gone: f.gone, unavailable: f.gone ? null : usable(office),
      references_only: f.subscribed && !!f.refsOnly,
      unread_references: f.subscribed ? visible.filter((p) => unreadOf(f, p) && !!f.refs?.has(p.seq)).length : 0,
      references_unavailable: refsWhy(office, f.gone ? null : usable(office)),
    };
  };
  /** K60: a feed confirmed in New chat, not on the hub yet: empty, sorted by its newest waiting post (null with none). */
  const pendingRow = (key: string, hub: string): Feed => {
    const slug = feedOf(key)!.slug;
    const waiting = outbox.filter((o) => o.key === key).map((o) => o.at);
    return { key, hub, hub_id: MOCK_FEEDS_HUB_ID, slug, name: pendingName.get(key) ?? null, name_by: null, name_at: null, picture: null, picture_by: null, picture_at: null,
      state: "inspecting", listed: false, unread: 0, sort_at: waiting.length ? iso(Math.max(...waiting)) : null, last: null, empty: true,
      mention: feedMention(MOCK_FEEDS_HUB_ID, slug, ctx.hubs()),
      link: feedLink(MOCK_FEEDS_HUB_ID, slug), pending_create: true, gone: false, unavailable: usable(hub),
      references_only: false, unread_references: 0, references_unavailable: refsWhy(hub, usable(hub)) };
  };
  const quoteOf = (f: MockFeed | undefined, id: string | null) => {
    if (!id) return null;
    const parent = f?.posts.find((x) => x.id === id);
    return { id, seq: parent ? String(parent.seq) : null, from: parent && !parent.removed ? parent.from : null, preview: parent && !parent.removed ? preview(parent) : null };
  };
  const postOf = (f: MockFeed, w: Win, p: HubPost): FeedPost => {
    const long = !p.removed && utf8(p.body) > LONG_BYTES;
    return {
      id: p.id, key: keyOf(f.slug), seq: String(p.seq), from: p.from, author_ref: p.author_ref, outgoing: isMine(p.from), at: iso(p.at),
      body: p.removed ? "" : long ? [...p.body].slice(0, LONG_CUT).join("") : p.body, ...(long ? { body_bytes: utf8(p.body) } : {}), reply_to: p.reply_to,
      quote: quoteOf(f, p.reply_to),
      files: p.removed ? [] : p.files.map((x): FeedFile => ({ id: x.id, local_id: x.local_id ?? p.id + "-" + x.id, name: x.name, bytes: x.bytes, mime: x.mime,
        source: x.source ?? null, local_path: x.local_path ?? null, state: x.state ?? "remote", error: x.error ?? null, ...(x.download ? { download: { ...x.download } } : {}) })),
      reactions: p.removed ? [] : p.reactions.map((r) => ({ emoji: r.emoji, count: r.actors.length, actors: r.actors, mine: r.actors.includes(me() ?? ME) })),
      ...(p.pending?.length && !p.removed ? { pending_reactions: p.pending.map((r) => ({ ...r })) } : {}),
      removed: p.removed, unread: unreadOf(f, p), was_unread: w.wasUnread.has(p.seq), skipped_above: w.skipped.has(p.seq) || undefined,
    };
  };
  /** The window's own posts not on the hub yet, after the hub's (the core's feed_outbox_posts: `seq` empty). */
  const outPosts = (key: string, f: MockFeed | undefined): FeedPost[] => outbox.filter((o) => o.key === key).map((o) => ({
    id: o.id, key, seq: "", from: me() ?? ME, author_ref: "", outgoing: true, at: iso(o.at), body: o.body, reply_to: o.reply_to, quote: quoteOf(f, o.reply_to),
    files: o.files.map((x): FeedFile => ({ id: x.id, local_id: x.local_id, name: x.name, bytes: x.bytes, mime: x.mime, source: x.source, local_path: null, state: x.state, error: x.error })),
    reactions: [], removed: false, unread: false, was_unread: false, state: o.state, error: o.error,
  }));
  const timeline = (key: string): FeedTimeline => {
    const slug = slugOf(key), f = slug ? feeds.get(slug) : undefined;
    if (!f) return { key, posts: outPosts(key, undefined), older: 0, unread_behind: 0, unread_skips: false, loading: false, error: pendingCreate.has(key) ? null : "This feed isn't on any of your hubs." };
    const w = win(key);
    const loaded = f.posts.filter((p) => w.loaded.has(p.seq));
    const oldest = loaded[0]?.seq ?? Infinity;
    const notLoaded = f.posts.filter((p) => !w.loaded.has(p.seq));
    const behind = f.posts.filter((p) => p.seq < oldest && !p.removed);
    const unreadBehind = notLoaded.filter((p) => unreadOf(f, p)).length;
    const next = behind[behind.length - 1];
    return {
      key, posts: [...loaded.map((p) => postOf(f, w, p)), ...outPosts(key, f)], older: f.posts.filter((p) => p.seq < oldest && !p.removed).length,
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

  // ── the write path (as engine_feeds_write.rs; the words are the core's) ──
  const changed = (key: string, list = false) => { emit({ type: "feed", key }); if (list) emit({ type: "feeds" }); };
  const postIn = (key: string, id: string) => {
    const slug = slugOf(key), f = slug ? feeds.get(slug) : undefined;
    return { f, p: f?.posts.find((x) => x.id === id) };
  };
  /** A file of a post on the hub, by this device's id for it. */
  const fileIn = (key: string, id: string, file: string) => {
    const { p } = postIn(key, id);
    return { p, x: p?.files.find((y) => (y.local_id ?? p.id + "-" + y.id) === file) };
  };
  let fileSeq = 0;
  /** queued, then sending with the files going up, then the hub's receipt: an own post under the hub's id. */
  const pipeline = async (o: OutPost) => {
    const live = () => outbox.includes(o);
    o.state = "queued"; o.error = null; changed(o.key);
    await wait(300);
    if (!live()) return;
    o.state = "sending"; changed(o.key);
    for (const x of o.files) {
      if (x.state === "uploaded") continue;
      x.state = "uploading"; changed(o.key);
      const step = Math.max(1, Math.round(x.bytes / 24));
      for (let done = 0; done < x.bytes;) {
        await wait(140);
        if (!live()) return;
        if (x.state === "cancelled") { o.state = "failed"; o.error = "upload cancelled"; changed(o.key); return; }
        done = Math.min(x.bytes, done + step);
        emit({ type: "transfer", local_id: x.local_id, message_id: o.id, upload: true, done, total: x.bytes, feed: o.key });
      }
      x.state = "uploaded"; x.id = "f-own-" + ++fileSeq; changed(o.key);
    }
    await wait(500);
    if (!live()) return;
    const slug = slugOf(o.key)!;
    let f = feeds.get(slug);
    if (!f) {
      // the first post creates the feed (with the create step's name) and lists it as inspected (K28, K52)
      const name = pendingName.get(o.key) ?? null;
      f = { slug, name, name_by: name ? me() ?? ME : null, name_at: name ? now() : null, picture: false, subscribed: false, listed: true, gone: false,
        posts: [], read: new Set(), inspectedAt: now(), lastSeen: null };
      feeds.set(slug, f); pendingCreate.delete(o.key); pendingName.delete(o.key);
    }
    const seq = f.posts.length + 1, from = me() ?? ME;
    f.posts.push({ id: slug.slice(0, 2) + "p" + seq, seq, from, author_ref: ref(from), at: now(), body: o.body, reply_to: o.reply_to,
      files: o.files.map((x) => ({ id: x.id ?? "", local_id: x.local_id, name: x.name, bytes: x.bytes, mime: x.mime ?? mimeOf(x.name), source: x.source, state: "uploaded" })),
      reactions: [], removed: false });
    f.read.add(seq); win(o.key).loaded.add(seq);
    // K63: in a feed you only inspect, your own post counts as seen (as the core: its receipt, then the hub's mark)
    if (!f.subscribed) { f.lastSeen = Math.max(f.lastSeen ?? 0, seq); f.inspectedAt = Math.max(f.inspectedAt ?? 0, now()); }
    outbox.splice(outbox.indexOf(o), 1);
    changed(o.key, true);
  };
  const outOf = (key: string, id: string) => outbox.find((o) => o.key === key && o.id === id);
  /** A download: queued, running with `transfer` events, then saved (the chat mock's download). */
  const download = async (key: string, id: string, x: HubFile, localId: string) => {
    const job: DownloadStatus = { state: "queued", confirmed: 0, retry_at: 0, error: null };
    x.download = job; x.state = "downloading"; x.error = null; changed(key);
    await wait(250);
    if (x.download !== job || job.state === "cancelled") return;
    job.state = "running"; changed(key);
    const step = Math.max(1, Math.round(x.bytes / 16));
    while (job.confirmed < x.bytes) {
      await wait(120);
      if (x.download !== job || job.state === "cancelled") return;
      job.confirmed = Math.min(x.bytes, job.confirmed + step);
      emit({ type: "transfer", local_id: localId, message_id: id, upload: false, done: job.confirmed, total: x.bytes, feed: key });
    }
    job.state = "done"; x.state = "done"; x.local_path = "Downloads/" + x.name; changed(key);
  };

  if (on && params.get("feedlive") === "1") {
    setInterval(() => {
      const f = feeds.get("shop-app")!;
      const p = mk("shop-app", f.posts.length + 1, MAYA, 0, `Live post ${f.posts.length + 1}.`);
      p.at = now(); f.posts.push(p);
      const key = keyOf(f.slug);
      if (windows.get(key)?.loaded.size) win(key).loaded.add(p.seq);
      emit({ type: "feed", key }); emit({ type: "feeds" });
      // 5b: under the choice an unmarked post alerts nothing (as the core)
      if (!f.refsOnly) emit({ type: "feed_incoming", owner: me() ?? ME, key, post_id: p.id, from: p.from, count: 1, preview: preview(p), quiet: false, catch_up: false });
    }, 40_000);
  }

  // K66, ?feedview=1: the core's viewing room. A feed you only inspect that comes on screen gets another sender's post
  // 3 s later, while it is still on screen: unread, only a `feed` event, its row unmoved (no alert, K54). With
  // ?feedstale=1 it gets the room's hole signal instead (`stale`), which a window being read answers with feedOpen.
  let viewing: string | null = null;
  const room = async (key: string) => {
    await wait(3000);
    const slug = slugOf(key), f = slug ? feeds.get(slug) : undefined;
    if (viewing !== key || !f || f.subscribed || f.gone || pendingCreate.has(key)) return;
    if (params.get("feedstale") === "1") { emit({ type: "feed", key, stale: true }); return; }
    const seq = Math.max(0, ...f.posts.map((p) => p.seq)) + 1;
    const p = mk(f.slug, seq, MAYA, 0, `A post that came while you looked (${seq}).`);
    p.at = now(); f.posts.push(p);
    if (windows.get(key)?.loaded.size) win(key).loaded.add(seq);
    emit({ type: "feed", key });
  };

  const api: Pick<Api, "feeds" | "feedRow" | "findFeeds" | "resolveFeed" | "openFeed" | "feedRefs" | "feedTimeline" | "feedOpen" | "feedLoadOlder" |
    "feedLoadUnread" | "feedJump" | "feedShowSkipped" | "feedReveal" | "feedTrim" | "feedShown" | "feedViewing" | "feedSubscribe" | "feedUnsubscribe" | "feedSetReferencesOnly" |
    "feedRemoveFromList" | "feedSubscribers" | "feedFiles" | "feedPicture" | "feedSend" | "feedRetry" | "feedDiscardPost" | "feedRemovePost" | "feedReact" |
    "feedSetName" | "feedSetPicture" | "feedBody" | "feedDownload" | "feedCancelTransfer" | "feedOpenFile" | "feedFilePreview" | "feedMediaUrl"> = {
    // K60: and a feed confirmed in New chat while a post waits in it (as the core's Store::feeds)
    feeds: async () => !on ? [] : [
      ...[...feeds.values()].filter((f) => f.listed).map(feedRow),
      ...[...pendingCreate].filter(([key]) => outbox.some((o) => o.key === key)).map(([key, hub]) => pendingRow(key, hub)),
    ],
    // as the core: a feed this device knows, in the list or not (one confirmed in the create step: its pending row)
    feedRow: async (key) => {
      if (!feedOf(key)) throw `not a feed key: ${key}`;
      if (!on) return null;
      const slug = slugOf(key), f = slug ? feeds.get(slug) : undefined;
      if (f) return feedRow(f);
      const hub = pendingCreate.get(key);
      return hub ? pendingRow(key, hub) : null;
    },
    findFeeds: async (q) => {
      if (!on) return { hits: [], unavailable: [] };
      const why = usable(office);
      if (why) return { hits: [], unavailable: [{ hub: office, reason: why }] };
      const qq = q.trim().replace(/^#/, "").toLowerCase();
      const hits = [...feeds.values()].filter((f) => !f.gone && (f.slug.startsWith(qq) || (f.name ?? "").toLowerCase().startsWith(qq)))
        .sort((a, b) => Number(b.listed) - Number(a.listed) || a.slug.localeCompare(b.slug))
        .map((f) => { const r = feedRow(f); return { key: r.key, hub: r.hub, hub_id: r.hub_id, slug: r.slug, name: r.name, picture: f.listed ? r.picture : null, picture_at: pictureAtOf(f), listed: f.listed, state: r.state, mention: r.mention }; });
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
    // (the mock's people are on every hub: a short name is always proven)
    feedRefs: async (refs) => refs.map(({ mention, via }): FeedRef => {
      const t = parseFeedToken(mention);
      const none = (status: FeedRef["status"], reason: string): FeedRef => ({ mention, status, key: null, hub: null, name: null, picture: null, picture_at: null, reason });
      if (!t) return none("missing", "That isn't a feed mention.");
      const slug = t.slug, hubs = mentionHubs(t.hub, ctx.hubs(), ctx.hubs().find((h) => h.url === via) ?? null, () => true);
      if (hubs === "no_hub" || hubs === "unproven" || hubs === "unsure") return none("unreachable", "That feed's hub isn't one of yours.");
      if (hubs === "ambiguous" || hubs.length > 1) return none("ambiguous", "More than one of your hubs could be meant.");
      const own_mention = feedMention(MOCK_FEEDS_HUB_ID, slug, ctx.hubs());
      const why = usable(hubs[0].url);
      if (why || !on) return none("unreachable", why ?? "This hub has no feeds.");
      const f = feeds.get(slug);
      if (!f) return none("missing", `There is no #${slug} on ${hubs[0].name}.`);
      if (f.gone) return { mention, status: "gone", key: keyOf(slug), hub: office, name: f.name, picture: null, picture_at: null, reason: "This feed was removed by the hub's operator.", own_mention };
      return { mention, status: "found", key: keyOf(slug), hub: office, name: f.name, picture: f.listed ? pictureMeta(f) : null, picture_at: pictureAtOf(f), reason: null, own_mention };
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
      // an inspected feed's visit keeps the newest post it was shown (the hub's last_seen_post), which its row shows
      if (!f.subscribed) {
        const top = Math.max(f.lastSeen ?? 0, ...f.posts.filter((p) => ids.includes(p.id)).map((p) => p.seq));
        if (top !== (f.lastSeen ?? 0)) { f.lastSeen = top; changed = true; }
      }
      f.inspectedAt = now();
      if (changed) { emit({ type: "feed", key }); emit({ type: "feeds" }); }
    },
    // K66 V7: the feed on screen (the live posts of a viewed feed come with step 3)
    feedViewing: async (key) => {
      const joined = key !== null && key !== viewing;
      viewing = key;
      if (joined && on && params.get("feedview") === "1") void room(key);
    },
    feedSubscribe: async (key) => {
      // K61: as the core, at once and without the hub
      if (pendingCreate.has(key)) throw "Send the first post to create this feed, then subscribe.";
      const f = need(key);
      f.subscribed = true; f.listed = true;
      // the newest unread page, quietly
      const unread = f.posts.filter((p) => unreadOf(f, p)).slice(-PAGE);
      const r = load(key, f, unread);
      return r;
    },
    // going off clears the choice (as the hub and the core)
    feedUnsubscribe: async (key) => { const f = need(key); f.subscribed = false; f.refsOnly = false; emit({ type: "feeds" }); },
    feedSetReferencesOnly: async (key, on) => {
      const f = need(key), row = feedRow(f);
      if (row.references_unavailable) throw new Error(row.references_unavailable);
      if (!f.subscribed) throw new Error("Subscribe to this feed first.");
      if (!!f.refsOnly === on) return;
      f.refsOnly = on; changed(key, true);
    },
    feedRemoveFromList: async (key) => {
      // as the core (feed_remove_from_list): a feed that isn't created yet has no list entry to change; it stays as it is
      if (pendingCreate.has(key)) return;
      const slug = slugOf(key), f = slug ? feeds.get(slug) : undefined;
      if (!f) return;
      f.subscribed = false; f.refsOnly = false; f.listed = false; windows.delete(key); emit({ type: "feeds" });
    },
    feedSubscribers: async (key) => {
      // a feed waiting for its first post: the empty page, as the core answers it without asking the hub (K20)
      if (pendingCreate.has(key)) return { rows: [], count: 0, next: null };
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
    feedPicture: async (key, pictureAt) => {
      const slug = slugOf(key), f = slug ? feeds.get(slug) : undefined;
      // K68: a feed with no row here, asked with its picture_at: what is kept serves when it isn't older; else the
      // "hub" is asked once and its answer (a clear too) kept
      if (f && !f.listed && pictureAt != null) {
        const kept = unlistedKept.get(key);
        if (kept && kept.at >= pictureAt) return clone(kept.record);
        const n = key + " " + pictureAt;
        pictureRequests.set(n, (pictureRequests.get(n) ?? 0) + 1);
        await wait(200);
        const meta = pictureMeta(f);
        const record = meta ? { ...meta, data: png("OH") } : null;
        // kept at the later of the hub's time and the one asked with (as the core), so it isn't asked again
        const hubAt = pictureAtOf(f);
        unlistedKept.set(key, { record, at: hubAt && hubAt > pictureAt ? hubAt : pictureAt });
        return clone(record);
      }
      const meta = f && pictureMeta(f);
      if (!meta) return null;
      if (!pictures.has(key)) pictures.set(key, { ...meta, data: png("SA") });
      return clone(pictures.get(key) ?? null);
    },
    feedSend: async (post: NewFeedPost) => {
      if (!slugOf(post.key)) throw "not a feed key";
      if (post.body.includes("\0")) throw "a post's text can't hold a NUL character";
      if (!post.body.trim() && !post.attachments.length) throw "a post needs text or a file";
      if (post.attachments.length > 10) throw "a post carries at most 10 files";
      if (!pendingCreate.has(post.key)) need(post.key);
      if (outbox.some((o) => o.id === post.id)) return; // a second press: the same post
      const o: OutPost = { id: post.id, key: post.key, body: post.body, reply_to: post.reply_to ?? null, at: now(), state: "queued", error: null,
        files: post.attachments.map((a, i) => ({ local_id: post.id + "-" + i, id: null, name: a.name, bytes: a.bytes, mime: mimeOf(a.name), source: a.source, state: "pending", error: null })) };
      outbox.push(o);
      // K60: a post waiting in a feed that isn't created yet puts it in the list (discarding it takes it out)
      if (pendingCreate.has(post.key)) emit({ type: "feeds" });
      void pipeline(o);
    },
    feedRetry: async (key, id) => {
      const o = outOf(key, id);
      if (o?.state !== "failed") throw "only a failed post of yours can be retried";
      for (const x of o.files) if (x.state !== "uploaded") { x.state = "pending"; x.error = null; }
      void pipeline(o);
    },
    feedDiscardPost: async (key, id) => {
      const o = outOf(key, id);
      if (!o) throw "This post isn't waiting to be sent. A post on the hub is removed for everyone.";
      if (o.state === "sending") throw "This post is being sent. Remove it once it's on the hub.";
      outbox.splice(outbox.indexOf(o), 1);
      changed(key, true);
      return null;
    },
    feedRemovePost: async (key, id) => {
      const o = outOf(key, id);
      if (o) {
        if (o.state === "sending") throw "This post is being sent. Remove it once it's on the hub.";
        outbox.splice(outbox.indexOf(o), 1);
        changed(key, true);
        return;
      }
      const { p } = postIn(key, id);
      if (!p) throw "This post isn't here any more.";
      if (!isMine(p.from)) throw "Only your own posts can be removed.";
      await wait(300); // tried at once: the post shows removed when the hub took it
      p.removed = true; p.pending = [];
      changed(key, true);
    },
    feedReact: async (key, id, emoji, op) => {
      if (op !== "add" && op !== "remove") throw "op must be add or remove";
      if (!emoji.trim()) throw "not an emoji";
      need(key);
      const { p } = postIn(key, id);
      if (!p || p.removed) throw "This post isn't here any more.";
      p.pending = [...(p.pending ?? []).filter((r) => r.emoji !== emoji), { emoji, op }];
      changed(key);
      void (async () => {
        await wait(400);
        const mine = me() ?? ME;
        if (!p.pending?.some((r) => r.emoji === emoji && r.op === op)) return; // a later press took its place
        p.pending = p.pending.filter((r) => r.emoji !== emoji);
        const r = p.reactions.find((x) => x.emoji === emoji);
        if (op === "add" && !r) p.reactions.push({ emoji, actors: [mine] });
        else if (op === "add" && r && !r.actors.includes(mine)) r.actors.push(mine);
        else if (op === "remove" && r) {
          r.actors = r.actors.filter((a) => a !== mine);
          if (!r.actors.length) p.reactions.splice(p.reactions.indexOf(r), 1);
        }
        changed(key);
      })();
    },
    feedSetName: async (key, name) => {
      const slug = slugOf(key);
      if (!slug) throw "not a feed key";
      const n = name?.trim() || null, set = n && n !== slug ? n : null;
      if (set && ([...set].length > 48 || /[\u0000-\u001f\u007f]/.test(set))) throw "A feed's name is one line of up to 48 characters.";
      if (pendingCreate.has(key)) {
        if (set) pendingName.set(key, set); else pendingName.delete(key);
        emit({ type: "feeds" });
        return;
      }
      const f = need(key);
      await wait(300);
      f.name = set; f.name_by = me() ?? ME; f.name_at = now();
      changed(key, true);
    },
    feedSetPicture: async (key, data) => {
      if (pendingCreate.has(key)) throw "Send the first post to create this feed, then change it.";
      const f = need(key);
      await wait(300);
      const b64 = data == null ? null : data.replace(/^data:[^,]*,/, "");
      f.pictureRev = (f.pictureRev ?? 1) + 1; f.pictureBy = me() ?? ME; f.pictureAt = now(); f.picture = b64 != null;
      const meta = pictureMeta(f) ?? { revision: f.pictureRev + "-" + f.slug, sha256: null, width: 0, height: 0, bytes: 0 };
      const record: PictureRecord = { ...meta, bytes: b64 ? Math.floor(b64.length * 3 / 4) : 0, data: b64 };
      pictures.set(key, b64 ? record : null);
      changed(key, true);
      return clone(record);
    },
    feedBody: async (key, id) => {
      const { p } = postIn(key, id);
      if (!p || p.removed) throw "This post isn't here any more.";
      return p.body;
    },
    feedDownload: async (key, id, file, freshCopy = false) => {
      const { p, x } = fileIn(key, id, file);
      if (!p || !x || p.removed) throw "This file isn't here any more.";
      const busy = x.download?.state === "queued" || x.download?.state === "running";
      if (freshCopy && busy) throw "This file already has a transfer in progress.";
      if (busy || (!freshCopy && x.download?.state === "done")) return;
      void download(key, id, x, file);
    },
    feedCancelTransfer: async (key, id, file) => {
      const o = outOf(key, id), up = o?.files.find((y) => y.local_id === file);
      if (o && up && (up.state === "pending" || up.state === "uploading")) {
        up.state = "cancelled";
        if (o.state !== "sending") { o.state = "failed"; o.error = "upload cancelled"; }
        changed(key);
        return;
      }
      const { x } = fileIn(key, id, file);
      if (!x?.download || (x.download.state !== "queued" && x.download.state !== "running")) throw "this transfer can no longer be cancelled";
      x.download.state = "cancelled"; x.state = "cancelled";
      changed(key);
    },
    feedOpenFile: async (key, id, file, reveal) => {
      const { x } = fileIn(key, id, file);
      const path = x?.local_path ?? x?.source;
      if (!x || !path) throw "not downloaded yet";
      (ctx.toast ?? (() => {}))((reveal ? "Showing " : "Opening ") + x.name + (reveal ? " in its folder" : ""));
    },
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
  return { api, on, status: officeStatus, pictureRequests };
}
