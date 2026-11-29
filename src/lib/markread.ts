// "Mark read" in every chat menu (docket mark-read-context-menu-entry-for-dms-in-hubchat-a):
// marks a chat read through the same core read path as opening it, without opening,
// switching or scrolling the chat, and clears any open unread divider for that peer.
import { api } from "../api";
import type { MenuItem } from "./ctxmenu";
import { errText } from "./native";
import { toast } from "./toast";

export const MARK_READ_LABEL = "Mark read";

const listeners = new Set<(peer: string) => void>();

/** Subscribe to explicit "Mark read" completions for one chat (clears its open `.newmark` divider). */
export function onMarkedRead(peer: string, fn: () => void): () => void {
  const wrap = (p: string) => { if (p === peer) fn(); };
  listeners.add(wrap);
  return () => { listeners.delete(wrap); };
}

/** Mark `peer` read through the normal read path, toasting on failure. */
export async function markChatRead(peer: string): Promise<void> {
  try {
    await api.markRead(peer);
    for (const fn of [...listeners]) fn(peer);
  } catch (e) {
    toast(errText(e));
  }
}

/** The "Mark read" menu item for a chat menu block, using the existing read icon (`done_all`). */
export function markReadEntry(peer: string): MenuItem {
  return { label: MARK_READ_LABEL, icon: "done_all", run: () => void markChatRead(peer) };
}
