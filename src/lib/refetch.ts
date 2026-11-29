// Re-fetch (docket hubchat-reliably-fetch-dm-history-from-every-con, user 2026-11-29 "add a re-fetch button in the dm
// to check all active hubs for old messages"): every connected hub's whole history of a chat, whatever this device
// had paged. One action for every place that offers it (the chat's header and menus on desktop, Android's chat menu),
// with the result in a toast. New messages slot into the chat by time through the core's chat_filled event.
import { api } from "../api";
import { errText } from "./native";
import { toast } from "./toast";
import { getSnap } from "./store";
import { hubByUrl } from "./peers";

export { REFETCH_LABEL, refetchText } from "./refetchtext";
import { refetchText } from "./refetchtext";

let running = new Set<string>();

/** Run a Re-fetch of the chat with `peer`; a second press while one runs only says so. */
export async function refetchChat(peer: string): Promise<void> {
  if (running.has(peer)) { toast("Already re-fetching this chat's older messages…"); return; }
  running.add(peer);
  toast("Re-fetching older messages from every hub…");
  try {
    const r = await api.refetchChat(peer);
    const hubs = getSnap().state?.hubs || [];
    toast(refetchText(r, (u) => hubByUrl(hubs, u)?.name || u));
  } catch (e) {
    toast(errText(e));
  } finally {
    running.delete(peer);
  }
}

/** Tests only: forget presses still running. */
export function resetRefetch(): void { running = new Set(); }
