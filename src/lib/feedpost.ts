// A feed post as the chat's MessageView draws it (Feeds B3): the feed view reuses the chat's bubbles, files and
// reactions (the user's UX symmetry rule) instead of copying them. Only what a post has is filled; what only a chat
// message has (receipts, question cards, translations, forwards) stays empty.
//
// ⚠ PURE: tools/feed-post.test.ts runs this file in Node.
import type { Attachment, FeedFile, FeedPost, Message, Reaction } from "../api";

const file = (f: FeedFile): Attachment => ({
  local_id: f.local_id, hub_id: f.id, name: f.name, bytes: f.bytes, source: f.source, local_path: f.local_path,
  state: f.state, error: f.error, download: f.download ?? null,
});

/** One entry per visible actor (P4, P5). The hub sends no reaction times; each entry gets an ordinal in the hub's order
 *  instead, so the chat's earliest-first order is the hub's. */
function reactions(p: FeedPost): Reaction[] {
  const out: Reaction[] = [];
  p.reactions.forEach((r, i) => r.actors.forEach((by, j) => out.push({ by, emoji: r.emoji, at: String(i).padStart(4, "0") + "." + String(j).padStart(4, "0") })));
  return out;
}

/** `hub`: the URL the feed goes through (Feed.hub). A post on the hub is on that hub; one of ours not there yet on none. */
export function postMessage(p: FeedPost, hub: string): Message {
  const gone = p.removed;
  return {
    id: p.id, peer: p.key, from: p.from, outgoing: p.outgoing, hub, hubs: p.state ? undefined : [hub],
    body: gone ? "" : p.body, kind: null, reply_to: p.reply_to,
    sent_at: p.at, received_at: p.outgoing ? null : p.at, created_at: p.at,
    state: p.state ?? (p.outgoing ? "sent" : "received"),
    fetched_at: null, delivered_at: null, read_at: null, error: p.error ?? null, seen: !p.unread,
    attachments: gone ? [] : p.files.map(file),
    reactions: gone ? [] : reactions(p),
    pending_reactions: gone ? [] : p.pending_reactions ?? [],
  };
}

const made = new WeakMap<Message, { hub: string; json: string }>();
/** The loaded posts' messages by id. A post that is the same as in `prev` (the last answer's messages; a re-read of the
 *  window hands out new objects) keeps its message, so memoized rows don't re-render. */
export function postsById(posts: readonly FeedPost[], hub: string, prev?: ReadonlyMap<string, Message>): Map<string, Message> {
  const out = new Map<string, Message>();
  for (const p of posts) {
    const json = JSON.stringify(p), old = prev?.get(p.id), had = old && made.get(old);
    const m = old && had && had.hub === hub && had.json === json ? old : postMessage(p, hub);
    if (m !== old) made.set(m, { hub, json });
    out.set(p.id, m);
  }
  return out;
}
