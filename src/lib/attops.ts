// The file operations of the chat's file components (MessageView's file card, AttImage, AttMedia, ContactFile,
// attachmentMenu, the image preview cache), for a chat's message or a feed's post (Feeds B3): the components stay the
// same, and each call goes to the chat's command or to the feed's by the message's key (`m.peer`, a feed key for a post
// drawn through lib/feedpost.ts). For a chat's key every call is exactly the one these components made before.
import { api, type Attachment, type Message } from "../api";
import { isFeedKey } from "./feedkey";
import { postMessage } from "./feedpost";
import { openAttachment } from "./native";
import { onChatChange, onFeedChange } from "./store";

const inFeed = (m: Message) => isFeedKey(m.peer);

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

/** A picture's bytes for its preview. A feed's has no call yet (asked: ma620b6a521b4); the card shows in its place. */
export const attPreview = (m: Message, a: Attachment): Promise<ArrayBuffer> =>
  inFeed(m) ? Promise.reject(new Error("Feeds: a picture's preview isn't built yet.")) : api.attachmentPreview(m.id, a.local_id);

/** Call `f` when the chat (or feed) the message is in changes. */
export const attOnChange = (m: Message, f: () => void): (() => void) => (inFeed(m) ? onFeedChange(m.peer, f) : onChatChange(m.peer, f));

/** The message (or post) as stored now, for the image viewer's live state. */
export const attMessage = async (m: Message): Promise<Message | null> => {
  if (!inFeed(m)) return api.message(m.id);
  const [tl, feeds] = await Promise.all([api.feedTimeline(m.peer), api.feeds()]);
  const p = tl.posts.find((x) => x.id === m.id), hub = feeds.find((f) => f.key === m.peer)?.hub ?? m.hub ?? "";
  return p ? postMessage(p, hub) : null;
};
