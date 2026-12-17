// Opening a feed a link or a tapped notification names (Feeds B3; K19, K33). Every such open goes through the core's
// openFeed with the hub's full id (model rev 5): the core picks the saved URL, never connects to a hub and never
// creates a feed. The feed joins the list inspected if it wasn't there (never subscribed); one that can't open says
// why in a toast, opens nothing and leaves the list as it is.
import { api } from "../api";
import { errText } from "./native";
import { toast } from "./toast";
import { FEED_LINK_TEXT, feedOpenFailText } from "./feednotify";

/** Open the feed `target` names: `show` gets its key once the core opened it, while `current()` (the navigation intent
 *  of the open) still holds. */
export function openFeedTarget(target: { hubId: string; slug: string } | "bad", show: (key: string) => void, current: () => boolean = () => true): void {
  if (target === "bad") { toast(FEED_LINK_TEXT.bad); return; }
  api.openFeed(target.hubId, target.slug).then((res) => {
    if (!current()) return;
    if (res.result === "opened") show(res.feed.key);
    else toast(feedOpenFailText(res));
  }, (e) => { if (current()) toast(errText(e)); });
}
