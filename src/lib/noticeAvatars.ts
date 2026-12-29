// The pictures of message notifications on Windows, Linux and in Hubchat Web (docs/notification-pictures.md): a
// notification is made while no window may be there to draw, so the window draws each chat's avatar ahead, as the chat
// list shows it, and hands it over. The Android app draws its own (LauncherAvatar.kt); macOS shows none.
import { useEffect } from "react";
import { invoke } from "@tauri-apps/api/core";
import { api, isTauri, isWeb, type PictureRecord } from "../api";
import { avatarPng, pictureAvatarPng } from "./avatarFallback";
import { contactOf } from "./chatkey";
import { keepNoticeAvatar } from "./native";
import { displayName, kindBase, type Kind } from "./peers";
import { avatarSender } from "./shortcutAvatars";
import { useSnap, type Snap } from "./store";
import { pictureHubsKey } from "./threads";

/** What one is drawn from. `picture`: its revision (null: none, so initials). `hubs`: only after its picture couldn't be
 *  loaded, the hubs that were there: tried again when they change. */
export interface NoticeAvatar { peer: string; name: string; kind: string; picture: string | null; hubs?: string }

/** People who may write before there is a chat with them: this many of the directory at most. */
const STRANGERS = 300;

/** The chats that can raise a notification: contacts, feeds, and threads with their own picture (any other thread shows
 *  its contact's). */
export function noticeAvatars(snap: Pick<Snap, "chats" | "byAddr" | "feeds" | "threads">): NoticeAvatar[] {
  const out: NoticeAvatar[] = [];
  const people = [...new Set([...snap.chats.map((c) => contactOf(c.peer)), ...[...snap.byAddr.keys()].slice(0, STRANGERS)])];
  for (const peer of people) {
    const c = snap.byAddr.get(peer);
    out.push({ peer, name: displayName(c, peer), kind: kindBase(c), picture: c?.picture?.sha256 ? c.picture.revision : null });
  }
  for (const f of snap.feeds) out.push({ peer: f.key, name: f.name || "#" + f.slug, kind: "feed", picture: f.picture?.sha256 ? f.picture.revision : null });
  for (const t of snap.threads) if (t.picture?.sha256) out.push({ peer: t.contact + "/" + t.thread, name: t.thread, kind: "thread", picture: t.picture.revision });
  return out;
}

const load = (a: NoticeAvatar): Promise<PictureRecord | null> =>
  a.kind === "feed" ? api.feedPicture(a.peer) : a.kind === "thread" ? api.threadPicture(contactOf(a.peer), a.peer.slice(contactOf(a.peer).length + 1)) : api.picture(a.peer);

/** The pictures that couldn't be loaded, and the hubs that were there then. */
const failed = new Map<string, string>();
const failKey = (a: NoticeAvatar) => a.peer + "\n" + a.picture;
let hubsNow = "";

async function draw(a: NoticeAvatar): Promise<string> {
  if (a.picture) {
    try {
      const p = await load(a);
      if (!p?.data) throw new Error("not here yet");
      const img = new Image();
      img.src = "data:image/png;base64," + p.data;
      await img.decode();
      return pictureAvatarPng(a.kind as Kind | "thread", a.name, img);
    } catch {
      failed.set(failKey(a), hubsNow);
      // a thread without its picture shows its contact's
      if (a.kind === "thread") throw new Error("no picture");
    }
  }
  // drawing hundreds at once would hold the window up
  await new Promise((r) => setTimeout(r, 4));
  return avatarPng(a.kind as Kind, a.name);
}

const send = avatarSender<NoticeAvatar>(draw, (owner, a, png) => (isWeb ? keepNoticeAvatar(a.peer, png) : invoke("hc_notice_avatar", { owner, peer: a.peer, png })));

const wanted = () => isWeb || (isTauri && /Windows|Linux/.test(navigator.userAgent) && !navigator.userAgent.includes("Android"));

/** Keeps the notifications' pictures as the chat list shows them. */
export function useNoticeAvatars(): void {
  const snap = useSnap();
  const owner = snap.state?.me?.address;
  const hubs = pictureHubsKey(snap.state?.hubs, "profile_pictures") + pictureHubsKey(snap.state?.hubs, "feeds");
  useEffect(() => {
    if (!wanted() || !owner) return;
    let live = true;
    hubsNow = hubs;
    const rows = noticeAvatars(snap).flatMap((a) => {
      const at = a.picture ? failed.get(failKey(a)) : undefined;
      return at === undefined ? [a] : at === hubs && a.kind === "thread" ? [] : [{ ...a, hubs: at === hubs ? "" : hubs }];
    });
    const root = document.documentElement;
    const sync = () => { void document.fonts.ready.then(() => { if (live) void send(owner, root.className + " " + root.dataset.theme, rows); }); };
    sync();
    const observer = new MutationObserver(sync);
    observer.observe(root, { attributes: true, attributeFilter: ["class", "data-theme"] });
    return () => { live = false; observer.disconnect(); };
  }, [owner, hubs, snap.chats, snap.byAddr, snap.feeds, snap.threads]);
}
