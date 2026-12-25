// Tell the core what is on screen: it decides notifications and read
// receipts from this. A chat counts as read only while it is visible and the
// window is focused (desktop) or the app is in the foreground (Android); on
// desktop also only while the window is in use (IDLE_STOPS_READING).
import { useEffect, useRef, useState } from "react";
import { api, type Message, type PendingInviteFile } from "../api";
import { getSnap, onChatChange, onHubChange, useSnap } from "./store";
import { isFeedKey } from "./feedkey";
import { lastChatVerdict } from "./lastchat";

export function useForeground(platform: "desktop" | "android"): boolean {
  const calc = () => document.visibilityState === "visible" && (platform === "android" || document.hasFocus());
  const [fg, setFg] = useState(calc);
  useEffect(() => {
    const f = () => setFg(calc());
    window.addEventListener("focus", f); window.addEventListener("blur", f);
    document.addEventListener("visibilitychange", f);
    f();
    return () => { window.removeEventListener("focus", f); window.removeEventListener("blur", f); document.removeEventListener("visibilitychange", f); };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [platform]);
  return fg;
}

/** K66 V7: the document is visible (`document.visibilityState`), focused or not. Weaker than reading (useForeground,
 *  useActive), which stays the rule for marks and feedOpen: it is what "a feed's window on screen" (feedViewing) needs. */
export function useDocumentVisible(): boolean {
  const [v, setV] = useState(() => document.visibilityState === "visible");
  useEffect(() => {
    const f = () => setV(document.visibilityState === "visible");
    document.addEventListener("visibilitychange", f);
    f();
    return () => document.removeEventListener("visibilitychange", f);
  }, []);
  return v;
}

/** K66 V7: tell the core which feed's window is on screen (`api.feedViewing`), one call at a time, in the order the
 *  view made them: each is sent when the one before has answered. One chain for the whole app, since the old window's
 *  null and the new window's key come from two FeedViews; a shell may run two async commands side by side, and a null
 *  that landed last would leave the open feed unfollowed. A refused key would be the view's bug: nothing is shown. */
let viewingChain: Promise<void> = Promise.resolve();
export function tellFeedViewing(key: string | null): void {
  viewingChain = viewingChain.then(() => api.feedViewing(key)).catch(() => {});
}

/** How long without a touch, a key or the mouse before a device on screen
 *  stops counting as in use. */
const IDLE_MS = 150_000;

/** Desktop: a window on screen that nobody has touched for IDLE_MS stops
 *  marking new messages read until it is touched again, so a PC left open in
 *  front doesn't take the phone's notifications away (coordinator 2026-10-14,
 *  pending the user's answer; false: read whenever on screen and focused). */
export const IDLE_STOPS_READING = true;

/** In use (user 23:50Z): on screen (focused, on desktop) and touched in the
 *  last few minutes. While it is, our other devices don't notify; the core
 *  tells the hubs that can carry it. Returns whether it is. */
export function useActive(foreground: boolean): boolean {
  const last = useRef(Date.now());
  const fg = useRef(foreground);
  fg.current = foreground;
  const [active, setActive] = useState(false);
  useEffect(() => {
    const touch = () => { last.current = Date.now(); setActive((a) => a || fg.current); };
    const evs = ["pointerdown", "keydown", "wheel", "touchstart", "mousemove"] as const;
    evs.forEach((e) => window.addEventListener(e, touch, { passive: true, capture: true }));
    const t = setInterval(() => setActive(fg.current && Date.now() - last.current < IDLE_MS), 15000);
    return () => { evs.forEach((e) => window.removeEventListener(e, touch, { capture: true })); clearInterval(t); };
  }, []);
  // coming to the front counts as use; leaving it ends it at once
  useEffect(() => { if (foreground) last.current = Date.now(); setActive(foreground); }, [foreground]);
  useEffect(() => { void api.setActive(active).catch(() => {}); }, [active]);
  return active;
}

/** Report foreground + visible chat; mark it read on open and as messages
 *  arrive, while `reading` (the foreground; on desktop, in use). */
export function useReadTracking(peer: string | null, foreground: boolean, reading = foreground): void {
  const snap = useSnap();
  const unread = peer ? snap.chats.find((c) => c.peer === peer)?.unread ?? 0 : 0;
  // the chats being marked read now; true: more came meanwhile, so once again after it
  const marking = useRef(new Map<string, boolean>());
  const visible = foreground && !!peer && !!snap.state?.me;
  const read = visible && reading;
  const open = useRef<string | null>(null);
  open.current = read ? peer : null;

  useEffect(() => { void api.uiState(foreground, visible ? peer : null).catch(() => {}); }, [foreground, visible, peer]);

  const mark = (p: string) => {
    // a feed's posts are marked as they come on screen (FeedView, api.feedShown), never all at once (Feeds B3)
    if (isFeedKey(p)) return;
    if (marking.current.has(p)) { marking.current.set(p, true); return; }
    marking.current.set(p, false);
    api.markRead(p).catch(() => {}).finally(() => {
      const again = marking.current.get(p);
      marking.current.delete(p);
      if (again && open.current === p) mark(p);
    });
  };
  // on open (and when coming back to the window, or to the keyboard)
  useEffect(() => { if (read && peer) mark(peer); }, [read, peer]); // eslint-disable-line react-hooks/exhaustive-deps
  // when new messages arrive while it is on screen
  useEffect(() => { if (read && peer && unread > 0) mark(peer); }, [read, peer, unread]); // eslint-disable-line react-hooks/exhaustive-deps
}

/** One message, kept current (Message info: refreshes on chat, route, and hub changes). */
export function useMessage(id: string | null, peer: string | null): Message | null {
  const [m, setM] = useState<Message | null>(null);
  const [tick, setTick] = useState(0);
  useEffect(() => {
    if (!id) { setM(null); return; }
    let live = true;
    api.message(id).then((r) => { if (live) setM(r); }, () => {});
    return () => { live = false; };
  }, [id, tick]);
  useEffect(() => {
    const bump = () => setTick((t) => t + 1);
    const offChat = peer ? onChatChange(peer, bump) : undefined;
    const offHub = onHubChange(bump);
    return () => { offChat?.(); offHub(); };
  }, [peer]);
  return m && m.id === id ? m : null;
}

export const myAddress = () => getSnap().state?.me?.address || "";

// What the app was opened with (a link, a tapped notification) is taken at
// start; the last open chat waits for those takes, and a take that found
// something (it resolves true) wins over it.
const startTakes: Promise<boolean>[] = [];
export function startTake(p: Promise<boolean> | undefined): void { if (p) startTakes.push(p); }

const lastKey = (me: string) => "hubchat.lastchat." + me;

/** Reopening Hubchat brings back the chat that was open (user 2026-10-09
 *  19:00Z), a feed too (K62). `current` is the open chat (null on the list);
 *  it is kept per identity. Once the chat list has loaded, and after the
 *  start's link and notification takes, the kept chat is opened again, unless
 *  something else was opened first (`busy`, or a chat already open) or the
 *  chat is no longer in the list (deleted, or its contact gone). A feed key
 *  is decided once the feeds have loaded (`lastChatVerdict`, ./lastchat.ts);
 *  the restore reads nothing itself (K35). */
export function useLastChat(current: string | null, busy: boolean, open: (peer: string) => void): void {
  const snap = useSnap();
  const me = snap.state?.me?.address || "";
  // until the restore has had its turn, the open chat isn't written down
  const [done, setDone] = useState(false);
  // the start's takes have answered: whether one found something (null: not yet)
  const [took, setTook] = useState<boolean | null>(null);
  const live = useRef({ current, busy, open });
  live.current = { current, busy, open };
  useEffect(() => {
    if (done || took !== null || !snap.chatsReady || !me) return;
    let alive = true;
    // a tick first, so the start's takes have been made
    void new Promise((r) => setTimeout(r, 0)).then(() => Promise.all(startTakes)).then((t) => { if (alive) setTook(t.includes(true)); });
    return () => { alive = false; };
  }, [done, took, snap.chatsReady, me]);
  // decided after the takes, and again while a feed key waits for the feeds: then until something else is opened
  // (current, busy), which ends the wait
  useEffect(() => {
    if (done || took === null || !me) return;
    const l = live.current;
    // the state a take just set may not have rendered yet: `took` says so
    const s = getSnap();
    const kept = localStorage.getItem(lastKey(me));
    const v = lastChatVerdict({ kept, took, current: l.current, busy: l.busy }, s);
    if (v === "wait") return;
    if (v === "open" && kept) l.open(kept);
    setDone(true);
  }, [done, took, me, snap.feedsReady, current, busy]);
  useEffect(() => {
    if (!done || !me) return;
    if (current) localStorage.setItem(lastKey(me), current); else localStorage.removeItem(lastKey(me));
  }, [done, current, me]);
}

/** Android: a hubchat:// link the system opened the app with (a phone camera
 *  scanning another device's link QR). Taken at start and whenever the app
 *  comes back to the foreground; `f` gets each link once. */
export function usePendingLink(f: (link: string) => void): void {
  const ref = useRef(f);
  ref.current = f;
  useEffect(() => {
    const take = () => {
      if (document.visibilityState !== "visible") return;
      return api.takePendingLink().then((l) => { if (l) ref.current(l); return !!l; }, () => false);
    };
    startTake(take());
    window.addEventListener("focus", take);
    document.addEventListener("visibilitychange", take);
    // Android, with Hubchat already in front: MainActivity says so
    window.addEventListener("hc-pending", take);
    const un = api.onPendingLink(take);
    return () => {
      window.removeEventListener("focus", take);
      document.removeEventListener("visibilitychange", take);
      window.removeEventListener("hc-pending", take);
      void un.then((u) => u());
    };
  }, []);
}

/** Desktop & Android: a `.mailhub-invite` file opened through the OS (double-click,
 *  Open With, or Android Share). Taken at start and whenever the app comes forward. */
export function usePendingInviteFile(f: (file: PendingInviteFile) => void): void {
  const ref = useRef(f);
  ref.current = f;
  useEffect(() => {
    const take = () => {
      if (document.visibilityState !== "visible") return;
      return api.takePendingInviteFile().then((file) => {
        if (file) ref.current(file);
        return !!file;
      }, () => false);
    };
    startTake(take());
    window.addEventListener("focus", take);
    document.addEventListener("visibilitychange", take);
    window.addEventListener("hc-pending", take);
    const un = api.onPendingInviteFile(take);
    return () => {
      window.removeEventListener("focus", take);
      document.removeEventListener("visibilitychange", take);
      window.removeEventListener("hc-pending", take);
      void un.then((u) => u());
    };
  }, []);
}
