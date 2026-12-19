// Re-fetch (docket hubchat-reliably-fetch-dm-history-from-every-con, user 2026-11-29 "add a re-fetch button in the dm
// to check all active hubs for old messages"): every connected hub's whole history of a chat, whatever this device
// had paged. One action for every place that offers it (the chat's header and menus on desktop, Android's chat menu),
// with the result in a toast. New messages slot into the chat by time through the core's chat_filled event.
import { api } from "../api";
import { errText } from "./native";
import { toast } from "./toast";
import { getSnap, onFeedChange } from "./store";
import type { FeedTimeline } from "../api";
import { feedRefetchOff, feedRefetchText } from "./feedview";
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

let feedsRunning = new Set<string>();

/** K65: "Re-fetch posts" on an open feed: reads it again from its hub now, as a return to its window does (`feedOpen`,
 *  whose load answers at once and runs on; only that load sets the timeline's `loading` and `error`, and its end sends
 *  a `feed` event). Waits for the load to end, then says how many posts the window holds that it didn't hold before,
 *  or the failure's own words. Not the whole history, as a chat's Re-fetch: reading a feed marks what it reads (K35).
 *  Offered only where the feed's window is open, so only while it is read. A second press while one runs says so.
 *  A feed whose controls are off (`unavailable`, 09:21Z) says that reason and asks nothing. */
export async function refetchFeed(key: string, hubName: string, f: { unavailable?: string | null } = {}): Promise<void> {
  const off = feedRefetchOff(f);
  if (off) { toast(off); return; }
  if (feedsRunning.has(key)) { toast("Already re-fetching this feed's posts…"); return; }
  feedsRunning.add(key);
  toast("Re-fetching posts from " + hubName + "…");
  let stop = () => {};
  try {
    const before = new Set((await api.feedTimeline(key)).posts.map((p) => p.id));
    const end = await new Promise<FeedTimeline>((resolve, reject) => {
      let started = false, done = false;
      const check = (t: FeedTimeline) => { if (!done && !t.loading) { done = true; resolve(t); } };
      // only re-reads asked after feedOpen answered count (an earlier one can show the state before this load began)
      const reread = () => { if (started && !done) api.feedTimeline(key).then(check, reject); };
      stop = onFeedChange(key, reread);
      api.feedOpen(key).then((t) => { started = true; check(t); reread(); }, reject);
    });
    toast(end.error ? end.error : feedRefetchText(end.posts.filter((p) => !before.has(p.id)).length));
  } catch (e) {
    toast(errText(e));
  } finally {
    stop();
    feedsRunning.delete(key);
  }
}

/** Tests only: forget presses still running. */
export function resetRefetch(): void { running = new Set(); feedsRunning = new Set(); }
