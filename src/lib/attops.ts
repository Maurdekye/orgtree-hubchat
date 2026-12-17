// The file operations of the chat's file components (MessageView's file card, AttImage, AttMedia, ContactFile,
// attachmentMenu, the image preview cache), for a chat's message or a feed's post (Feeds B3): the components stay the
// same, and each call goes to the chat's command or to the feed's by the message's key (`m.peer`, a feed key for a post
// drawn through lib/feedpost.ts). For a chat's key every call is exactly the one these components made before.
import { api, type Attachment, type Message } from "../api";
import { isFeedKey } from "./feedkey";
import { postMessage } from "./feedpost";
import { openAttachment } from "./native";
import { onChatChange, onFeedChange } from "./store";

// a message without a string key (data from the bridge or an older row isn't checked against the type) is a chat's:
// its calls are exactly the chat's calls from before this dispatcher (proof-download-open-renderer mounts one)
const inFeed = (m: Message) => typeof m.peer === "string" && isFeedKey(m.peer);

/** Download (or download again) a file. */
export const attDownload = (m: Message, a: Attachment): Promise<void> =>
  inFeed(m) ? api.feedDownload(m.peer, m.id, a.local_id) : api.download(m.id, a.local_id);

/** Send a failed message (or post) again, its files with it. */
export const attRetrySend = (m: Message): Promise<void> => (inFeed(m) ? api.feedRetry(m.peer, m.id) : api.retry(m.id));

/** Stop a running upload or download. */
export const attCancel = (m: Message, a: Attachment): Promise<void> =>
  inFeed(m) ? api.feedCancelTransfer(m.peer, m.id, a.local_id) : api.cancelTransfer(a.local_id);

/** "Remove file" from a failed message before it is sent again. A feed post has no such call: not offered there. */
export const attCanRemove = (m: Message): boolean => !inFeed(m);
export const attRemove = (m: Message, a: Attachment): Promise<void> => api.removeAttachment(m.id, a.local_id);

/** Open a saved file (`reveal`: show it in its folder). */
export const attOpen = (m: Message, a: Attachment, reveal: boolean): Promise<void> =>
  inFeed(m) ? api.feedOpenFile(m.peer, m.id, a.local_id, reveal) : openAttachment(m.id, a.local_id, reveal);

/** Where an inline player reads the file (the hcmedia scheme); null where there is none. */
export const attMediaUrl = (m: Message, a: Attachment): string | null =>
  inFeed(m) ? api.feedMediaUrl(m.peer, m.id, a.local_id) : api.mediaUrl(m.id, a.local_id);

// A feed's files are fetched only when their post is on screen or when they are opened, never in the background
// (design 5.3; lead m05ec4e560acb): a feed picture's preview waits until FeedView has seen its post on screen.
const seen = new Set<string>();
const waiting = new Map<string, Array<() => void>>();
/** FeedView: these posts of feed `key` are on screen now. */
export function postsOnScreen(key: string, ids: readonly string[]): void {
  for (const id of ids) {
    const k = key + "\n" + id;
    seen.add(k);
    const w = waiting.get(k);
    if (w) { waiting.delete(k); w.forEach((go) => go()); }
  }
}
const onScreen = (m: Message): Promise<void> => new Promise((go) => {
  const k = m.peer + "\n" + m.id;
  if (seen.has(k)) { go(); return; }
  let w = waiting.get(k); if (!w) waiting.set(k, (w = []));
  w.push(go);
});

/** A picture's bytes for its preview. A feed's waits for its post to be on screen, then comes through
 *  `feedFilePreview`, the chat call's twin (K24). */
export const attPreview = (m: Message, a: Attachment): Promise<ArrayBuffer> =>
  inFeed(m) ? onScreen(m).then(() => api.feedFilePreview(m.peer, m.id, a.local_id)) : api.attachmentPreview(m.id, a.local_id);

/** Call `f` when the chat (or feed) the message is in changes. */
export const attOnChange = (m: Message, f: () => void): (() => void) => (inFeed(m) ? onFeedChange(m.peer, f) : onChatChange(m.peer, f));

/** The message (or post) as stored now, for the image viewer's live state. */
export const attMessage = async (m: Message): Promise<Message | null> => {
  if (!inFeed(m)) return api.message(m.id);
  const [tl, feeds] = await Promise.all([api.feedTimeline(m.peer), api.feeds()]);
  const p = tl.posts.find((x) => x.id === m.id), hub = feeds.find((f) => f.key === m.peer)?.hub ?? m.hub ?? "";
  return p ? postMessage(p, hub) : null;
};
