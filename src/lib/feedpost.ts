// A feed post as the chat's MessageView draws it (Feeds B3). Red-test skeleton: the shapes only.
//
// ⚠ PURE: tools/feed-post.test.ts runs this file in Node.
import type { FeedPost, Message } from "../api";

export function postMessage(_p: FeedPost, _hub: string): Message { return {} as Message; }
export function postsById(_posts: readonly FeedPost[], _hub: string): Map<string, Message> { return new Map(); }
