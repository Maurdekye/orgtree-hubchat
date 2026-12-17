import { useEffect, useState } from "react";
import { api, type PictureMeta, type PictureRecord } from "../api";
import { getSnap, useSnap } from "./store";
import { pictureHubsKey } from "./threads";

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

/** A feed picture's src (Mail hub 2.11.0 feeds; feeds-data-model.md), like useThreadPicture: `api.feedPicture(key)`
 *  underneath, for any feed on a connected hub with feeds (listed or not), cached per identity, feed key, revision and
 *  hash, and asked again when the picture's revision changes or a hub with feeds comes or goes. */
export function useFeedPicture(key: string | null | undefined, meta: PictureMeta | null | undefined): string | null {
  const snap = useSnap();
  const owner = snap.state?.me?.address ?? null;
  const revision = meta?.revision;
  const hash = meta?.sha256;
  const hubs = pictureHubsKey(snap.state?.hubs, "feeds");
  const ck = owner && key && revision && hash ? JSON.stringify([owner, key, revision, hash]) : null;
  const [shown, setShown] = useState<{ key: string; src: string } | null>(null);
  scope(owner);
  const cached = ck ? feedCache.get(ck) ?? null : null;
  useEffect(() => {
    let live = true;
    if (!ck || !key) return;
    if (feedCache.has(ck)) { setShown({ key: ck, src: feedCache.get(ck)! }); return; }
    let promise = feedPending.get(ck);
    if (!promise) {
      promise = api.feedPicture(key).then(p => {
        if (!p?.data || p.revision !== revision || p.sha256 !== hash || getSnap().state?.me?.address !== owner) return null;
        const src = "data:image/png;base64," + p.data;
        scope(owner);
        feedCache.set(ck, src);
        while (feedCache.size > 80) feedCache.delete(feedCache.keys().next().value!);
        return src;
      }, () => null).finally(() => { if (feedPending.get(ck) === promise) feedPending.delete(ck); });
      feedPending.set(ck, promise);
    }
    promise.then(src => { if (live && src && getSnap().state?.me?.address === owner) setShown({ key: ck, src }); });
    return () => { live = false; };
  }, [ck, key, revision, hash, owner, hubs]);
  return cached ?? (ck && shown?.key === ck ? shown.src : null);
}
