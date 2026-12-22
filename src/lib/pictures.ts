import { useEffect, useRef, useState } from "react";
import { api, type PictureMeta, type PictureRecord } from "../api";
import { getSnap, useSnap } from "./store";
import { pictureHubsKey } from "./threads";
import { feedPictureAsk } from "./feedPictureAsk";

// Only native-verified PNG data enters these caches. Scope every entry and late
// completion to its identity; never retain bytes after an identity switch.
const cache = new Map<string, string>();
const pending = new Map<string, Promise<string | null>>();
const threadCache = new Map<string, string>();
const threadPending = new Map<string, Promise<string | null>>();
const feedCache = new Map<string, string>();
const feedPending = new Map<string, Promise<string | null>>();
let cacheOwner: string | null = null;
function scope(owner: string | null) {
  if (cacheOwner !== owner) {
    cacheOwner = owner;
    cache.clear();
    pending.clear();
    threadCache.clear();
    threadPending.clear();
    feedCache.clear();
    feedPending.clear();
  }
}
export function usePicture(peer: string | undefined, meta: PictureMeta | null | undefined): string | null {
  const snap = useSnap();
  const owner = snap.state?.me?.address ?? null;
  const revision = meta?.revision;
  const hash = meta?.sha256;
  const identity = meta?.picture_owner ?? null;
  const hubs = pictureHubsKey(snap.state?.hubs, "profile_pictures");
  const key = owner && peer && revision && hash ? JSON.stringify([owner, peer, identity, revision, hash]) : null;
  const [shown, setShown] = useState<{ key: string; src: string } | null>(null);
  scope(owner);
  useEffect(() => {
    let live = true;
    if (!key || !peer) return;
    if (cache.has(key)) { setShown({ key, src: cache.get(key)! }); return; }
    let promise = pending.get(key);
    if (!promise) {
      promise = api.picture(peer).then(p => {
        if (!p?.data || (p.picture_owner ?? null) !== identity || p.revision !== revision || p.sha256 !== hash || getSnap().state?.me?.address !== owner) return null;
        const src = "data:image/png;base64," + p.data;
        scope(owner);
        cache.set(key, src);
        while (cache.size > 80) cache.delete(cache.keys().next().value!);
        return src;
      }, () => null).finally(() => { if (pending.get(key) === promise) pending.delete(key); });
      pending.set(key, promise);
    }
    promise.then(src => { if (live && src && getSnap().state?.me?.address === owner) setShown({ key, src }); });
    return () => { live = false; };
  }, [key, peer, identity, revision, hash, owner, hubs]);
  return key && shown?.key === key ? shown.src : null;
}

export function seedThreadPicture(
  owner: string | null | undefined,
  contact: string,
  thread: string,
  of: string,
  record: PictureRecord | null | undefined,
): void {
  if (!owner || !record?.data || !record.sha256 || !record.revision) return;
  if (getSnap().state?.me?.address !== owner) return;
  scope(owner);
  const key = JSON.stringify([owner, contact, thread, of, record.revision, record.sha256]);
  threadCache.set(key, "data:image/png;base64," + record.data);
  while (threadCache.size > 80) threadCache.delete(threadCache.keys().next().value!);
}

export function useThreadPicture(
  contact: string | undefined,
  thread: string | undefined,
  of: string | undefined,
  meta: PictureMeta | null | undefined,
): string | null {
  const snap = useSnap();
  const owner = snap.state?.me?.address ?? null;
  const revision = meta?.revision;
  const hash = meta?.sha256;
  const hubs = pictureHubsKey(snap.state?.hubs, "thread_pictures");
  const key = owner && contact && thread && of !== undefined && revision && hash
    ? JSON.stringify([owner, contact, thread, of, revision, hash])
    : null;
  const [shown, setShown] = useState<{ key: string; src: string } | null>(null);
  scope(owner);
  const cached = key ? threadCache.get(key) ?? null : null;
  useEffect(() => {
    let live = true;
    if (!key || !contact || !thread) return;
    if (threadCache.has(key)) { setShown({ key, src: threadCache.get(key)! }); return; }
    let promise = threadPending.get(key);
    if (!promise) {
      promise = api.threadPicture(contact, thread).then(p => {
        if (!p?.data || p.revision !== revision || p.sha256 !== hash || getSnap().state?.me?.address !== owner) return null;
        const src = "data:image/png;base64," + p.data;
        scope(owner);
        threadCache.set(key, src);
        while (threadCache.size > 80) threadCache.delete(threadCache.keys().next().value!);
        return src;
      }, () => null).finally(() => { if (threadPending.get(key) === promise) threadPending.delete(key); });
      threadPending.set(key, promise);
    }
    promise.then(src => { if (live && src && getSnap().state?.me?.address === owner) setShown({ key, src }); });
    return () => { live = false; };
  }, [key, contact, thread, revision, hash, owner, hubs]);
  return cached ?? (key && shown?.key === key ? shown.src : null);
}

/** Seed the feed picture cache from a write's answer (`api.feedSetPicture`), as seedThreadPicture does: the new
 *  picture shows at once, before the feed's change comes back. A clear seeds nothing. */
export function seedFeedPicture(owner: string | null | undefined, key: string, record: PictureRecord | null | undefined): void {
  if (!owner || !record?.data || !record.sha256 || !record.revision) return;
  if (getSnap().state?.me?.address !== owner) return;
  scope(owner);
  feedCache.set(JSON.stringify([owner, key, record.revision, record.sha256]), "data:image/png;base64," + record.data);
  while (feedCache.size > 80) feedCache.delete(feedCache.keys().next().value!);
}

/** A feed picture's src (Mail hub 2.11.0 feeds; feeds-data-model.md), like useThreadPicture: `api.feedPicture`
 *  underneath, cached per identity and feed, and asked again when a hub with feeds comes or goes.
 *  - A feed of the list (its picture metadata): cached by revision and digest, asked again when they change.
 *  - A feed that isn't in your list (K68: the Directory's Feeds rows, New chat's found feeds, the composer's mention list, a chip): pass `unlisted`
 *    with the hub's `picture_at` and whether its row or chip is on screen (`useOnScreen`). It is asked for only while
 *    on screen, by `feedPicture(key, picture_at)`, cached by `picture_at` (the same one is never asked twice, a later
 *    one once); `picture_at` null asks nothing. A request that failed isn't repeated while this avatar stays mounted. */
export function useFeedPicture(
  key: string | null | undefined,
  meta: PictureMeta | null | undefined,
  unlisted?: { at: string | null | undefined; onScreen: boolean },
): string | null {
  const snap = useSnap();
  const owner = snap.state?.me?.address ?? null;
  const hubs = pictureHubsKey(snap.state?.hubs, "feeds");
  const ask = feedPictureAsk(owner, key, meta, unlisted);
  const ck = ask?.cacheKey ?? null;
  const [shown, setShown] = useState<{ key: string; src: string } | null>(null);
  // the unlisted asks that failed in this mount: tried again only when the row or chip is mounted anew
  const failed = useRef(new Set<string>());
  scope(owner);
  const cached = ck ? feedCache.get(ck) ?? null : null;
  useEffect(() => {
    let live = true;
    if (!ck || !key || !ask) return;
    if (feedCache.has(ck)) { setShown({ key: ck, src: feedCache.get(ck)! }); return; }
    if (!ask.ask) return;
    const byTime = ask.at !== null;
    if (byTime && failed.current.has(ck)) return;
    let promise = feedPending.get(ck);
    if (!promise) {
      promise = (byTime ? api.feedPicture(key, ask.at) : api.feedPicture(key)).then(p => {
        if (!p?.data || getSnap().state?.me?.address !== owner) return null;
        if (!byTime && (p.revision !== ask.revision || p.sha256 !== ask.hash)) return null;
        const src = "data:image/png;base64," + p.data;
        scope(owner);
        feedCache.set(ck, src);
        while (feedCache.size > 80) feedCache.delete(feedCache.keys().next().value!);
        return src;
      }, () => null).finally(() => { if (feedPending.get(ck) === promise) feedPending.delete(ck); });
      feedPending.set(ck, promise);
    }
    promise.then(src => {
      if (!live) return;
      if (!src) { if (byTime) failed.current.add(ck); return; }
      if (getSnap().state?.me?.address === owner) setShown({ key: ck, src });
    });
    return () => { live = false; };
  }, [ck, key, owner, hubs, ask?.ask]);
  return cached ?? (ck && shown?.key === ck ? shown.src : null);
}

/** How long a row or chip stays on screen before it counts as seen (`useOnScreen`). */
export const ON_SCREEN_MS = 250;

/** Whether an element is on screen (K68: a feed's row or chip that isn't in your list asks for its picture only then):
 *  any pixel of it inside the window, after every scrolling container above it has clipped it, with no margin, for
 *  `ON_SCREEN_MS` without a break, so a list flung past or a chat passing over its older messages while it settles at
 *  the newest asks nothing. It latches: once seen, a mount stays seen (a row scrolled away keeps the picture it asked
 *  for). Without IntersectionObserver (none here but old test DOMs) everything counts as on screen. */
export function useOnScreen(el: Element | null | undefined): boolean {
  const none = typeof IntersectionObserver === "undefined";
  const [seen, setSeen] = useState(none);
  useEffect(() => {
    if (seen || none || !el) return;
    let timer: ReturnType<typeof setTimeout> | undefined;
    const io = new IntersectionObserver((entries) => {
      const latest = entries[entries.length - 1];
      clearTimeout(timer);
      if (latest?.isIntersecting) timer = setTimeout(() => { setSeen(true); io.disconnect(); }, ON_SCREEN_MS);
    });
    io.observe(el);
    return () => { clearTimeout(timer); io.disconnect(); };
  }, [el, seen, none]);
  return seen;
}
