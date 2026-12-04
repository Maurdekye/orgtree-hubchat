// What a chat is called (threads, Mail hub 2.7.0; docs/threads.md). The same rules as the core's
// crates/hubchat-core/src/chat.rs.
//
// A chat is the main conversation with a contact or one of its threads. Its KEY is the contact's address for the
// main conversation, exactly as before threads, and `<address>/<thread>` for a thread. An address never holds a
// `/`, so a key splits one way. Whatever is per conversation (messages, drafts, unread counts, typing, the send
// queue, the `peer` of an event or a command) goes by the key; whatever is about the CONTACT (name, picture,
// presence, blocks, Close DM) goes by `contactOf(key)`.

/** The longest thread name a hub takes. */
export const THREAD_NAME_MAX = 64;

/** A thread's name as a hub takes it: 1 to 64 characters, lowercase letters and digits in groups joined by single
 *  hyphens. */
export function validThread(name: string): boolean {
  return name.length <= THREAD_NAME_MAX && /^[a-z0-9]+(-[a-z0-9]+)*$/.test(name);
}

/** The key of the main conversation with `contact`, or of its thread `thread`. */
export function chatKey(contact: string, thread?: string | null): string {
  return thread ? contact + "/" + thread : contact;
}

/** The contact a chat is with (a key or a plain address). */
export function contactOf(key: string): string {
  const i = key.indexOf("/");
  return i < 0 ? key : key.slice(0, i);
}

/** The thread a chat is; null for a main conversation. */
export function threadOf(key: string): string | null {
  const i = key.indexOf("/");
  return i < 0 ? null : key.slice(i + 1);
}

/** What is left of a REMOVED thread: the core keeps what was never sent in it (its unsent messages and its draft)
 *  under `<name>~<n>`, which is no thread name, so nothing kept there can be sent and a thread made later under
 *  the same name starts empty (`chat::gone` in the core). */
export const isLeftover = (thread: string): boolean => thread.includes("~");

/** A thread's name as it is shown: what is left of a removed thread says so. */
export const shownThread = (thread: string): string => isLeftover(thread) ? `${thread.slice(0, thread.indexOf("~"))} (removed)` : thread;

/** The name a thread gets from what was typed for it ("Release notes!" is `release-notes`): lowercase, every run
 *  of anything but a letter or digit of the Latin alphabet becomes one hyphen, none at either end, at most 64
 *  characters. "" when nothing of it can be kept (the names take no other script in this release). */
export function slugify(typed: string): string {
  const s = typed.normalize("NFKD").replace(/[̀-ͯ]/g, "").toLowerCase().replace(/[^a-z0-9]+/g, "-").replace(/^-+|-+$/g, "");
  return s.slice(0, THREAD_NAME_MAX).replace(/-+$/, "");
}
