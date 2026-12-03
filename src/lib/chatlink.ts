// Chat links (user 23:53Z): the profile's QR code is
// hubchat://chat?to=<address>, so a phone's camera opens Hubchat with it and
// Hubchat opens (or starts) the chat with that address. Distinct from the
// link-a-device URLs (hubchat://link?...).
//
// A link may name one of the contact's threads (Hubchat 1.6.0; docs/threads.md): `&thread=<name>`, as chatLink
// writes it, or the chat's key in `to` (`<address>/<thread>`), as a desktop notification and a Jump List entry
// carry the chat they open. A link with neither is the main conversation, as every link was before threads.
//
// ⚠ PURE: tools/chatlink-*.test.ts run this file in Node, so its one import names its file with the extension.
import { chatKey, validThread } from "./chatkey.ts";

export const chatLink = (address: string, thread?: string | null) =>
  "hubchat://chat?to=" + encodeURIComponent(address) + (thread ? "&thread=" + encodeURIComponent(thread) : "");

const CHAT_LINK = /^hubchat:\/\/chat(\/|\?|#|$)/i;

/** What a chat link names, or null when it isn't a chat link at all. `to`: the address, "" for none it can use.
 *  `thread`: null for the main conversation, the thread's name, or "" when it names a thread with what is no
 *  thread name (or two different ones). */
function read(link: string, currentOwner?: string): { to: string; thread: string | null } | null {
  const t = link.trim();
  if (!CHAT_LINK.test(t)) return null;
  let to = "", thread: string | null = null;
  try {
    const url = new URL(t);
    const owner = url.searchParams.get("owner");
    if (owner !== null && currentOwner !== undefined && owner !== currentOwner) return { to: "", thread: null };
    to = url.searchParams.get("to") || "";
    thread = url.searchParams.get("thread");
  } catch { return { to: "", thread: null }; }
  to = to.trim().replace(/^@?(?:net|org):/i, "");
  // a chat key in `to`: the address, then its thread
  const cut = to.indexOf("/");
  if (cut >= 0) {
    const inKey = to.slice(cut + 1);
    thread = thread === null || thread.trim() === inKey ? inKey : "";
    to = to.slice(0, cut);
  }
  const name = thread === null ? null : thread.trim();
  return { to: /^[a-z0-9][a-z0-9._-]{0,127}$/i.test(to) && to.includes(".") ? to : "", thread: name === null ? null : validThread(name) ? name : "" };
}

/** A chat link's address; "" for a chat link without a usable one; null
 *  when it isn't a chat link at all. A link that names a thread gives its contact's address. */
export function chatLinkTarget(link: string, currentOwner?: string): string | null {
  const r = read(link, currentOwner);
  return r ? r.to : null;
}

/** The thread a chat link names: its name; "" when it names one with what is no thread name; null when it names
 *  none (the main conversation) or isn't a chat link. */
export function chatLinkThread(link: string): string | null {
  return read(link)?.thread ?? null;
}

/** The chat a chat link names, as its key: the address, or `<address>/<thread>`. "" when the link has no usable
 *  address or names a thread with what is no thread name (never the main conversation in its place); null when it
 *  isn't a chat link at all. */
export function chatLinkKey(link: string, currentOwner?: string): string | null {
  const r = read(link, currentOwner);
  if (!r) return null;
  return r.to && r.thread !== "" ? chatKey(r.to, r.thread) : "";
}

/** What opening a chat link does (plan, "Notifications": "it never falls back to the main conversation"):
 *  - `chat`: open this chat: the main conversation (a link that names no thread, as every old link), or a thread
 *    this device has (`has`: its key is known here);
 *  - `contact`: the link names a thread that is not here, or none it can read: the contact's entry in the list is
 *    shown and the app says the thread isn't there. Its main conversation is NOT opened in the thread's place;
 *  - `bad`: a chat link without a usable address;
 *  - null: not a chat link. */
export type ChatLinkGo = { go: "chat"; key: string } | { go: "contact"; address: string } | { go: "bad" };
export function chatLinkGo(link: string, currentOwner: string | undefined, has: (key: string) => boolean): ChatLinkGo | null {
  const r = read(link, currentOwner);
  if (!r) return null;
  if (!r.to) return { go: "bad" };
  if (r.thread === null) return { go: "chat", key: r.to };
  const key = r.thread ? chatKey(r.to, r.thread) : "";
  return key && has(key) ? { go: "chat", key } : { go: "contact", address: r.to };
}

/** The chat a notification's `navigate` address names (Hubchat Web, src/web/push.ts): `…#/chat/<address>`, or
 *  `…#/chat/<address>/<thread>` when the hub names the thread (Mail hub 2.7.0, for a browser that said it opens
 *  threads). Its chat key; null when it names no chat, or a thread with what is no thread name (never the main
 *  conversation in its place). */
export function navigateChat(address: string): string | null {
  const m = /#\/chat\/([a-z0-9][a-z0-9._-]{0,80})(?:\/([^/]*))?$/i.exec(address);
  if (!m) return null;
  if (m[2] === undefined) return m[1];
  return validThread(m[2]) ? chatKey(m[1], m[2]) : null;
}

/** Native launcher view activations never enter the device-linking flow. */
export function shortcutView(link: string): "settings" | "directory" | "newchat" | null {
  try {
    const u = new URL(link);
    if (u.protocol !== "hubchat:" || u.hostname !== "view" || (u.pathname !== "" && u.pathname !== "/")) return null;
    const view = u.searchParams.get("name");
    return view === "settings" || view === "directory" || view === "newchat" ? view : null;
  } catch { return null; }
}

/** The question card a chat link points at (`q`), for the taskbar Jump List's "Needs attention" entries; null when
 *  there is none or it is not a plausible message id. */
export function chatLinkQuestion(link: string): string | null {
  const t = link.trim();
  if (!/^hubchat:\/\/chat(\/|\?|#|$)/i.test(t)) return null;
  try {
    const q = new URL(t).searchParams.get("q");
    return q && q.length <= 200 && /^[A-Za-z0-9._:-]+$/.test(q) ? q : null;
  } catch { return null; }
}
