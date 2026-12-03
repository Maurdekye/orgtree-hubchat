import { useEffect } from "react";
import { invoke } from "@tauri-apps/api/core";
import { isTauri } from "../api";
import { avatarPng } from "./avatarFallback";
import { displayName, kindOf } from "./peers";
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

/** Windows only. Native admission checks the owner and current open-DM name;
 * old renderer completions cannot populate another identity's menu. */
export function useShortcutAvatars() {
  const snap = useSnap();
  useEffect(() => {
    const owner = snap.state?.me?.address;
    if (!isTauri || !navigator.userAgent.includes("Windows") || !owner) return;
    let live = true;
    let running = false, again = false;
    const sent = new Map<string, string>();
    const sync = async () => {
      if (running) { again = true; return; }
      running = true;
      do {
        again = false;
        await document.fonts.ready;
        // one per CONTACT: a thread's summary is its contact's chat too (lib/chatkey.ts, docs/threads.md)
        for (const peer of new Set(snap.chats.map((row) => contactOf(row.peer)))) {
          if (!live) break;
          const contact = snap.byAddr.get(peer);
          if (kindOf(contact) === "chat") continue;
          const name = displayName(contact, peer);
          const background = !!contact?.picture?.sha256;
          const png = avatarPng(kindOf(contact), name, background);
          if (sent.get(peer) === png) continue;
          try {
            await invoke("hc_shortcut_avatar", { owner, peer, name, kind: kindOf(contact), png, background });
            sent.set(peer, png);
          } catch { /* A closed DM or changed identity is no longer eligible. */ }
        }
      } while (live && again);
      running = false;
    };
    void sync();
    // Includes explicit and system theme changes; computed CSS is authoritative.
    const observer = new MutationObserver(() => { void sync(); });
    observer.observe(document.documentElement, { attributes: true, attributeFilter: ["class", "data-theme"] });
    return () => { live = false; observer.disconnect(); };
  }, [snap.state?.me?.address, snap.chats, snap.byAddr]);
}
