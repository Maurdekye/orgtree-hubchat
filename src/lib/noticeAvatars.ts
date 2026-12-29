// The pictures of message notifications on Windows, Linux and in Hubchat Web (docs/notification-pictures.md): a
// notification is made while no window may be there to draw, so the window draws each chat's avatar ahead, as the chat
// list shows it, and hands it over. The Android app draws its own (LauncherAvatar.kt); macOS shows none.
import { useEffect } from "react";
import { invoke } from "@tauri-apps/api/core";
import { api, isTauri, isWeb, type PictureRecord } from "../api";
import { avatarPng, pictureAvatarPng } from "./avatarFallback";
import { contactOf } from "./chatkey";
import { noticeAvatarsOnWeb } from "./native";
import { displayName, kindBase, type Kind } from "./peers";
import { useSnap, type Snap } from "./store";
import { pictureHubsKey } from "./threads";

/** What one is drawn from. `picture`: its revision (null: none, so initials). `later`: nobody you have a chat with. */
export interface NoticeAvatar { peer: string; name: string; kind: string; picture: string | null; later?: boolean }

/** People who may write before there is a chat with them: this many of the directory at most. */
const STRANGERS = 300;

/** The chats that can raise a notification: contacts, feeds, and threads with their own picture (any other thread shows
 *  its contact's); last, people you have no chat with. */
export function noticeAvatars(snap: Pick<Snap, "chats" | "byAddr" | "feeds" | "threads">): NoticeAvatar[] {
  const out: NoticeAvatar[] = [];
  const person = (peer: string): NoticeAvatar => {
    const c = snap.byAddr.get(peer);
    return { peer, name: displayName(c, peer), kind: kindBase(c), picture: c?.picture?.sha256 ? c.picture.revision : null };
  };
  const mine = new Set(snap.chats.map((c) => contactOf(c.peer)));
  for (const peer of mine) out.push(person(peer));
  for (const f of snap.feeds) out.push({ peer: f.key, name: f.name || "#" + f.slug, kind: "feed", picture: f.picture?.sha256 ? f.picture.revision : null });
  for (const t of snap.threads) if (t.picture?.sha256) out.push({ peer: t.contact + "/" + t.thread, name: t.thread, kind: "thread", picture: t.picture.revision });
  for (const peer of [...snap.byAddr.keys()].slice(0, STRANGERS)) if (!mine.has(peer)) out.push({ ...person(peer), later: true });
  return out;
}

/** The threads without a picture of their own: one drawn before must go. */
export const plainThreads = (snap: Pick<Snap, "threads">): string[] => snap.threads.filter((t) => !t.picture?.sha256).map((t) => t.contact + "/" + t.thread);

const load = (a: NoticeAvatar): Promise<PictureRecord | null> =>
  a.kind === "feed" ? api.feedPicture(a.peer) : a.kind === "thread" ? api.threadPicture(contactOf(a.peer), a.peer.slice(contactOf(a.peer).length + 1)) : api.picture(a.peer);

/** `whole`: with its picture, or it has none. Otherwise its initials, and nothing for a thread, which then shows its
 *  contact's. */
async function draw(a: NoticeAvatar): Promise<{ png: string | null; whole: boolean }> {
  if (!a.picture) return { png: avatarPng(a.kind as Kind, a.name), whole: true };
  try {
    const p = await load(a);
    if (!p?.data) throw new Error("not here yet");
    const img = new Image();
    img.src = "data:image/png;base64," + p.data;
    await img.decode();
    return { png: pictureAvatarPng(a.kind as Kind | "thread", a.name, img), whole: true };
  } catch {
    return { png: a.kind === "thread" ? null : avatarPng(a.kind as Kind, a.name), whole: false };
  }
}

export interface NoticeAvatarStore {
  /** What each kept one was drawn from. */
  kept(owner: string): Promise<Record<string, string>>;
  /** `from` empty: drawn without its picture, to be tried again after a start. */
  keep(owner: string, peer: string, png: string, from: string): Promise<unknown>;
  drop(owner: string, peer: string): Promise<unknown>;
}
export interface NoticeAvatarWant { owner: string; /** what else a drawing depends on, the theme */ look: string; /** the hubs that are there */ hubs: string; rows: NoticeAvatar[]; plain: string[] }

/** Draws what isn't kept yet, one after the other with a `pause` before each: this is never urgent, and a start with
 *  hundreds of contacts must not feel it (user 2026-12-29: a slow Hubchat on a Steam Frame). What is kept is known across
 *  starts. A newer call takes over from one still running. */
export function noticeAvatarKeeper(store: NoticeAvatarStore, pause: (a: NoticeAvatar) => Promise<unknown>, drawing = draw) {
  let has = new Map<string, string>(), of = "";
  let want: NoticeAvatarWant | null = null, running = false;
  const run = async () => {
    while (want) {
      const now: NoticeAvatarWant = want;
      want = null;
      if (of !== now.owner) {
        has = new Map(Object.entries(await store.kept(now.owner).catch(() => ({}))));
        of = now.owner;
      }
      for (const peer of now.plain) if (has.has(peer)) await store.drop(now.owner, peer).then(() => has.delete(peer), () => {});
      for (const a of now.rows) {
        if (want || of !== now.owner) break;
        const from = JSON.stringify([a.name, a.kind, a.picture, now.look]), without = from + "\n" + now.hubs;
        const had = has.get(a.peer);
        // one whose picture couldn't be loaded is tried again when other hubs are there
        if (had === from || had === without) continue;
        await pause(a);
        try {
          const { png, whole } = await drawing(a);
          if (of !== now.owner) break; // signed out meanwhile
          if (png) await store.keep(now.owner, a.peer, png, whole ? from : "");
          has.set(a.peer, whole ? from : without);
        } catch { /* another identity by now, or no room: tried again with the next change */ }
      }
    }
  };
  return {
    want(w: NoticeAvatarWant): void {
      want = w;
      if (!running) { running = true; void run().finally(() => { running = false; }); }
    },
    /** Signed out: what was kept is gone, and nothing more is drawn. */
    forget(): void { want = null; of = ""; },
  };
}

const wait = (ms: number) => new Promise<void>((r) => { setTimeout(r, ms); });
const idle = () => new Promise<void>((r) => { if (window.requestIdleCallback) window.requestIdleCallback(() => r(), { timeout: 10_000 }); else setTimeout(r, 60); });
const START = Date.now() + 5000;
const pause = async (a: NoticeAvatar) => {
  await wait(Math.max(START - Date.now(), a.later && a.picture ? 2000 : 20)); // a stranger's picture may have to come from a hub
  await idle();
};
const keeper = noticeAvatarKeeper({
  kept: (owner) => (isWeb ? noticeAvatarsOnWeb().kept() : invoke("hc_notice_avatars", { owner })),
  keep: (owner, peer, png, from) => (isWeb ? noticeAvatarsOnWeb().keep(peer, png, from) : invoke("hc_notice_avatar", { owner, peer, png, from })),
  // the shell asks the store whether a thread has a picture
  drop: async (_owner, peer) => { if (isWeb) await noticeAvatarsOnWeb().drop(peer); },
}, pause);

const wanted = () => isWeb || (isTauri && /Windows|Linux/.test(navigator.userAgent) && !navigator.userAgent.includes("Android"));

/** Keeps the notifications' pictures as the chat list shows them. */
export function useNoticeAvatars(): void {
  const snap = useSnap();
  const owner = snap.state?.me?.address;
  const hubs = pictureHubsKey(snap.state?.hubs, "profile_pictures") + pictureHubsKey(snap.state?.hubs, "feeds");
  useEffect(() => {
    if (!wanted()) return;
    if (!owner) { keeper.forget(); return; }
    let live = true;
    const root = document.documentElement;
    const sync = () => { void document.fonts.ready.then(() => { if (live) keeper.want({ owner, look: root.className + " " + root.dataset.theme, hubs, rows: noticeAvatars(snap), plain: plainThreads(snap) }); }); };
    sync();
    const observer = new MutationObserver(sync);
    observer.observe(root, { attributes: true, attributeFilter: ["class", "data-theme"] });
    return () => { live = false; observer.disconnect(); };
  }, [owner, hubs, snap.chats, snap.byAddr, snap.feeds, snap.threads]);
}
