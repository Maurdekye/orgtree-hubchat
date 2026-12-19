// Which picture the window asks for, for a feed (K68). Pure, so the node tests can read the rule.
import type { PictureMeta } from "../api";

/** What a feed's avatar asks `feedPicture` for, or null for nothing.
 *  - A feed with picture metadata (a feed of the list, K29): by its revision and digest, as before; whether it is on
 *    screen doesn't matter (the row's owed fetch already has it).
 *  - A feed without metadata (not in your list: the Directory, New chat's found feeds, the mention list, a chip) whose `picture_at` is
 *    set: by that time, and only while its row or chip is on screen. `picture_at` null: never asked.
 *  `ask`: whether to ask now (off screen: only a picture already held shows). `cacheKey` is the window's cache key: identity, feed and revision + digest, or identity, feed and `picture_at`. */
export function feedPictureAsk(
  owner: string | null | undefined,
  key: string | null | undefined,
  meta: PictureMeta | null | undefined,
  unlisted?: { at: string | null | undefined; onScreen: boolean },
): { cacheKey: string; at: string | null; revision: string | null; hash: string | null; ask: boolean } | null {
  if (!owner || !key) return null;
  if (meta?.revision && meta.sha256) {
    return { cacheKey: JSON.stringify([owner, key, meta.revision, meta.sha256]), at: null, revision: meta.revision, hash: meta.sha256, ask: true };
  }
  if (meta || !unlisted?.at) return null;
  // off screen it asks nothing, but a picture the window already holds for that picture_at still shows
  return { cacheKey: JSON.stringify([owner, key, "at", unlisted.at]), at: unlisted.at, revision: null, hash: null, ask: unlisted.onScreen };
}
