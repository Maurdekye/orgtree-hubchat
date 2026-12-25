import { useEffect } from "react";
import { invoke } from "@tauri-apps/api/core";
import { isTauri } from "../api";
import { avatarPng } from "./avatarFallback";
import { displayName, kindBase } from "./peers";
import { useSnap } from "./store";
import { contactOf } from "./chatkey";

/** Persist the app's effective palette for Android's headless launcher renderer. */
export function useLauncherTheme() {
  useEffect(() => {
    if (!isTauri || !navigator.userAgent.includes("Android")) return;
    const sync = () => { void invoke("hc_shortcut_theme", { dark: document.documentElement.dataset.theme !== "light" }).catch(() => {}); };
    sync();
    const observer = new MutationObserver(sync);
    observer.observe(document.documentElement, { attributes: true, attributeFilter: ["data-theme"] });
    return () => observer.disconnect();
  }, []);
}

/** One row of the taskbar list that shows an avatar drawn here. */
export type ShortcutAvatar = { peer: string; name: string; kind: string; background: boolean };

/** Draws and hands over the avatars the taskbar list doesn't have yet. The rows are read again at nearly every message
 *  while their avatars hardly ever change, and drawing one, sending it and storing it costs far more than comparing what
 *  it is drawn from (docs/desktop-shortcuts.md, "The taskbar list"). */
export function avatarSender(draw: (a: ShortcutAvatar) => string, send: (owner: string, a: ShortcutAvatar, png: string) => Promise<unknown>) {
  let has = new Map<string, string>(), of = "";
  let want: { owner: string; look: string; rows: ShortcutAvatar[] } | null = null, running = false;
  /** `look`: what else the drawing depends on, the theme. A newer call takes over from one still running. */
  return async (owner: string, look: string, rows: ShortcutAvatar[]): Promise<void> => {
    want = { owner, look, rows };
    if (running) return;
    running = true;
    while (want) {
      const now: { owner: string; look: string; rows: ShortcutAvatar[] } = want;
      want = null;
      if (of !== now.owner) { of = now.owner; has = new Map(); }
      // the native side drops a closed chat's avatar: it gets one again when it is back
      const listed = new Set(now.rows.map((a) => a.peer));
      for (const peer of has.keys()) if (!listed.has(peer)) has.delete(peer);
      for (const a of now.rows) {
        if (want) break;
        const from = JSON.stringify([a.name, a.kind, a.background, now.look]);
        if (has.get(a.peer) === from) continue;
        try {
          await send(now.owner, a, draw(a));
          has.set(a.peer, from);
        } catch { /* A closed DM or changed identity is no longer eligible: tried again with the next change. */ }
      }
    }
    running = false;
  };
}

const sendAvatars = avatarSender((a) => avatarPng(a.kind, a.name, a.background),
  (owner, a, png) => invoke("hc_shortcut_avatar", { owner, peer: a.peer, name: a.name, kind: a.kind, png, background: a.background }));

/** Windows only. Native admission checks the owner and current open-DM name;
 * old renderer completions cannot populate another identity's menu. */
export function useShortcutAvatars() {
  const snap = useSnap();
  useEffect(() => {
    const owner = snap.state?.me?.address;
    if (!isTauri || !navigator.userAgent.includes("Windows") || !owner) return;
    let live = true;
    // one per CONTACT: a thread's summary is its contact's chat too (lib/chatkey.ts, docs/threads.md)
    const rows: ShortcutAvatar[] = [...new Set(snap.chats.map((row) => contactOf(row.peer)))].map((peer) => {
      const contact = snap.byAddr.get(peer);
      return { peer, name: displayName(contact, peer), kind: kindBase(contact), background: !!contact?.picture?.sha256 };
    });
    // the list's feeds are Jump List rows too (K20): the hexagon, named as the list names them (the core's
    // recent_feeds); with a picture the native side lays the feedPicture bytes on this background
    for (const f of snap.feeds) rows.push({ peer: f.key, name: f.name || "#" + f.slug, kind: "feed", background: !!f.picture?.sha256 });
    const root = document.documentElement;
    const sync = () => { void document.fonts.ready.then(() => { if (live) void sendAvatars(owner, root.className + " " + root.dataset.theme, rows); }); };
    sync();
    // Includes explicit and system theme changes; computed CSS is authoritative.
    const observer = new MutationObserver(sync);
    observer.observe(root, { attributes: true, attributeFilter: ["class", "data-theme"] });
    return () => { live = false; observer.disconnect(); };
  }, [snap.state?.me?.address, snap.chats, snap.byAddr, snap.feeds]);
}
