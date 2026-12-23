// Forwarding messages to other chats (docs/question-cards.md, "A forwarded message"): what the bubble's header,
// the chat list and the Forward-to picker say. Pure: the core builds and checks the messages themselves
// (crates/hubchat-core/src/forward.rs), the UI names a message and a chat.
//
// ⚠ PURE: tools/forward.test.ts runs this file in Node, so its one import names its file with the extension.
import type { ForwardCheck, Message, SendRoute } from "../api";
import { contactOf } from "./chatkey.ts";

/** The most messages one forward takes (Orgtree's chats panel has the same). It goes to any number of chats
 *  (USER 2026-11-30 mfad42ee7fd6e): each chat is its own call, one after the other. */
export const FORWARD_MAX_MESSAGES = 20;

/** Forward is offered on a message the hub has: not on one that is still going out or failed. */
export const canForward = (m: Message): boolean => !m.outgoing || ["sent", "fetched", "delivered", "read"].includes(m.state);

/** Who a forwarded bubble's header names. The core tells the original author only when this device's address book
 *  holds them (USER 2026-11-29 m350d24bf7543, point 5: otherwise hidden), and the header then names them, except
 *  for the plain case: the one who forwarded it wrote it themselves. */
export type ForwardHead = null | { who: "nobody" } | { who: "you" } | { who: "contact"; address: string };
export function forwardHead(m: Message, me: string | undefined): ForwardHead {
  const f = m.forward;
  if (!f) return null;
  const from = f.from || "";
  // whoever sent this message: me when it is mine, else the chat's other party: the CONTACT, also in one of its
  // threads, where `peer` is the chat's key (docs/threads.md)
  const forwarder = m.outgoing ? me ?? "" : contactOf(m.peer);
  if (!from || from === forwarder) return { who: "nobody" };
  if (from === me) return { who: "you" };
  return { who: "contact", address: from };
}

/** The header's words; `name` is the contact's display name. */
export function forwardLabel(h: ForwardHead, name: (address: string) => string): string {
  if (!h) return "";
  if (h.who === "you") return "Forwarded from you";
  if (h.who === "contact") return "Forwarded from " + name(h.address);
  return "Forwarded";
}

/** One line for the chat list, a reply's quote and a screen reader: a forward says so first. */
export function forwardPreview(m: Message | null | undefined, text: string): string {
  if (!m?.forward) return text;
  return text ? "Forwarded: " + text : "Forwarded message";
}

export interface ForwardPlan {
  /** the messages that go, in the order given */
  ids: string[];
  /** messages that cannot go at all, with the core's reason */
  refused: { id: string; why: string }[];
  /** files downloaded to this device first */
  download: string[];
  /** files that are nowhere any more: the forward goes without them */
  gone: string[];
  /** the largest message's size on a hub (its text and the files that go) */
  largest: number;
}

/** The hubs whose own copy of a file a forward to this chat can use, as the core decides it (`copies_for`): the hubs
 *  that list the chat, and for a chat pinned to one hub that hub alone. Not known yet: none. */
export function forwardHubs(route: Pick<SendRoute, "pinned" | "hubs"> | undefined): string[] {
  if (!route) return [];
  const urls = route.hubs.map((h) => h.url);
  return route.pinned ? urls.filter((u) => u === route.pinned) : urls;
}

/** What the picker says before Send, from the core's answer about each message. `picked`: `forwardHubs` of each
 *  picked chat. A file its hub copies itself is downloaded only for a picked chat that hub cannot copy it for. */
export function forwardPlan(checks: ForwardCheck[], picked: string[][] = []): ForwardPlan {
  const ok = checks.filter((c) => !c.refused);
  const files = ok.flatMap((c) => c.files);
  return {
    ids: ok.map((c) => c.id),
    refused: checks.filter((c) => c.refused).map((c) => ({ id: c.id, why: c.refused! })),
    download: files.filter((f) => f.state === "hub" && (!f.hub || picked.some((hubs) => !hubs.includes(f.hub!)))).map((f) => f.name),
    gone: files.filter((f) => f.state === "gone").map((f) => f.name),
    largest: ok.reduce((n, c) => Math.max(n, c.bytes), 0),
  };
}

const plural = (n: number, one: string, many = one + "s") => n + " " + (n === 1 ? one : many);

/** Where a forward goes: "2 chats", "1 feed", "1 chat and 2 feeds". */
const places = (chats: number, feeds: number) => [chats ? plural(chats, "chat") : "", feeds ? plural(feeds, "feed") : ""].filter(Boolean).join(" and ");

/** The Send button: how many messages go to how many chats and feeds. */
export function forwardSendLabel(messages: number, chats: number, feeds = 0): string {
  if (!chats && !feeds) return "Forward";
  return (messages > 1 ? "Forward " + messages + " messages to " : "Forward to ") + places(chats, feeds);
}

/** The lines under the list about files, as Orgtree's picker words them. */
export function forwardFileNotes(p: ForwardPlan): { download: string | null; gone: string | null } {
  const list = (names: string[]) => names.slice(0, 3).join(", ") + (names.length > 3 ? " and " + (names.length - 3) + " more" : "");
  return {
    download: p.download.length ? (p.download.length === 1 ? "1 file is not on this device yet and is downloaded first: " : p.download.length + " files are not on this device yet and are downloaded first: ") + list(p.download) : null,
    gone: p.gone.length ? (p.gone.length === 1 ? "1 file is no longer available and will not be forwarded: " : p.gone.length + " files are no longer available and will not be forwarded: ") + list(p.gone) : null,
  };
}

/** What the toast says when it is done: how much went where, or the first thing that did not go. */
export function forwardDoneText(messages: number, chats: number, failed: string[], feeds = 0): string {
  if (!failed.length) return (messages > 1 ? messages + " messages forwarded to " : "Forwarded to ") + places(chats, feeds);
  return "Not forwarded: " + failed[0] + (failed.length > 1 ? " (and " + (failed.length - 1) + " more)" : "");
}
