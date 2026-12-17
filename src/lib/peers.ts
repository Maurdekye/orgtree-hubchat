// Who someone is, how to reach them and what state they are in, computed from
// the directory and the hub statuses the core reports.
import { heldHubs } from "./threads";
import { lockedPresence } from "./lockdown";
import type { Attachment, Contact, HubStatus, Message, MyStatus, Thread } from "../api";
import { ago, bytes, ms } from "./format";
import { isImage } from "./images";
import { plain } from "./md";
import { feedsAsText } from "./feedRefs";
import type { IconName } from "./icons";
import { translatedText } from "./translation";
import { lastSeenWords, withSeen } from "./lastseen";
import { forwardPreview } from "./forward";
import { tokenRequiredStatusText } from "./secureHubs";
import {
  isAgentKind, isCustomKindRaw, isOrgKind, isSystemKindRaw, kindBaseOf, kindCategoryOf, kindInfo, kindOfRaw, parseKind,
  type Kind, type KindBase, type KindCategory, type KindInfo, type ParsedKind,
} from "./kinds";

export { kindInfo, parseKind, type Kind, type KindBase, type KindCategory, type KindInfo, type ParsedKind };
export const kindOf = (c: Contact | undefined): Kind => kindOfRaw(c?.kind);
export const kindBase = (c: Contact | string | undefined): KindBase => kindBaseOf(typeof c === "string" ? c : c?.kind);
export const isOrg = (c: Contact | string | undefined): boolean => isOrgKind(typeof c === "string" ? c : c?.kind);
export const isAgent = (c: Contact | string | undefined): boolean => isAgentKind(typeof c === "string" ? c : c?.kind);
export const isSystem = (c: Contact | string | undefined): boolean => isSystemKindRaw(typeof c === "string" ? c : c?.kind);
export const isCustomKind = (c: Contact | string | undefined): boolean => isCustomKindRaw(typeof c === "string" ? c : c?.kind);
export const kindCategory = (c: Contact | undefined): KindCategory => kindCategoryOf(c?.kind);

/** contact.org_name || contact.username || the address. */
export const displayName = (c: Contact | undefined, address: string) => (c && (c.org_name || c.username)) || address;

/** Why nothing reaches an address: the composer says it in place of the box,
 *  and an inline mention's tooltip says it (user 2026-10-29). */
export const notOnYourHubs = (name: string) => name + " isn't on any of the mail hubs you're connected to.";

/** Address with its tag dimmed: maya.<tag>e71f2b</tag>. */
export function splitAddr(a: string): [string, string] {
  const i = a.lastIndexOf(".");
  return i > 0 ? [a.slice(0, i + 1), a.slice(i + 1)] : [a, ""];
}

export const hubByUrl = (hubs: HubStatus[], url: string | null | undefined) => hubs.find((h) => h.url === url);
export const hubName = (hubs: HubStatus[], url: string | null | undefined) => hubByUrl(hubs, url)?.name || (url ? url.replace(/^https?:\/\//, "") : "");

/** The hubs of mine that list this contact. */
export const peerHubs = (c: Contact | undefined, hubs: HubStatus[]) => (c ? hubs.filter((h) => c.hubs.includes(h.url)) : []);
/** A connected hub that reaches them (the core sends through one of these). */
export const viaHub = (c: Contact | undefined, hubs: HubStatus[]) => peerHubs(c, hubs).find((h) => h.state === "connected");

export type PresState = "online" | "busy" | "dnd" | "offline" | "disconnected";
/** What a DM and Contact info show: presence, or a block (Mail hub 2.6.0). */
export type ShownState = PresState | "blocked" | "locked";
/** `ticks`: the words hold a relative time ("5 min ago") that must be drawn
 *  again as it moves on (useSeenTick). */
export interface Presence { state: PresState; text: string; short: string; ticks: boolean }

/** "Last seen" per kind (Mail hub 2.6.0, feature `last_active`): the words
 *  and the user's two choices live in ./lastseen. */
export { ACTIVE_NOW, OLD_HUBS_SHOW_LAST_CALL, offlineNote } from "./lastseen";

/** The clock offset of the hub that said their time (0 when unknown). */
const saidOffset = (c: Contact, hubs: HubStatus[]) => (c.active_hub ? hubs.find((h) => h.url === c.active_hub)?.clock_offset_ms ?? 0 : 0);

/** A connected hub that lists them knows `last_active`. */
export const knowsLastActive = (c: Contact | undefined, hubs: HubStatus[]) =>
  peerHubs(c, hubs).some((h) => h.state === "connected" && h.features.includes("last_active"));

/** "active now", "last seen 5 min ago", or null (no time to show). */
export function lastSeen(c: Contact | undefined, hubs: HubStatus[]): { words: string; ticks: boolean } | null {
  if (!c) return null;
  return lastSeenWords({ known: knowsLastActive(c, hubs), online: c.online, active: !!c.active, activeAt: ms(c.active_at), hubOffset: saidOffset(c, hubs), lastCall: ms(c.last_seen) }, ago);
}

/** Per-thread "active now" / "last seen <ago>" (Mail hub 2.8.0, `client_kinds`): uses the thread's own peer activity
 *  when reported, falling back to the contact's overall last seen when the thread has no per-thread data yet. */
export function threadLastSeen(c: Contact | undefined, t: Thread | undefined, hubs: HubStatus[]): { words: string; ticks: boolean } | null {
  if (!c) return null;
  if (t && (t.active || t.active_at)) {
    const hubOffset = t.active_hub ? hubs.find((h) => h.url === t.active_hub)?.clock_offset_ms ?? 0 : 0;
    return lastSeenWords({ known: true, online: c.online, active: !!t.active, activeAt: ms(t.active_at), hubOffset, lastCall: 0 }, ago);
  }
  return lastSeen(c, hubs);
}

/** For ordering by how recently someone was around: their last active time
 *  where a hub says it, else their last call. */
export const lastAround = (c: Contact) => (c.active ? Date.now() : ms(c.active_at) || ms(c.last_seen));

/** The definitions, per hub: online = I'm connected to a hub that holds
 *  them and they are connected; busy = online, but no one can answer now
 *  (Mail hub 2.3.0: an org none of whose org-inbox holders can start a turn,
 *  a person away from Hubchat on all their devices for an hour; user
 *  2026-10-30); dnd = online, but on Do not disturb (Mail hub 2.3.0: an org
 *  whose outside mail is set to it; user 2026-10-31), which outranks busy;
 *  offline = I'm connected, they are not, which outranks DND ("Offline for
 *  both", user 2026-10-31); disconnected = none
 *  of their hubs is connected, so status is unknown. */
/** Your status's words (Mail hub 2.3.0 feature `status`). */
export const STATUS_WORD: Record<MyStatus, string> = { auto: "Automatic", online: "Online", busy: "Busy", dnd: "Do not disturb", invisible: "Invisible" };

/** How others see you now, for your own avatar: your status (Automatic: online, as you're here), or offline while none
 *  of your hubs is connected (offline wins, user 2026-10-31 09:03Z). */
export function myPresence(status: MyStatus, hubs: HubStatus[]): { state: PresState; title: string } {
  const on = hubs.some((h) => h.state === "connected");
  // Invisible: offline, as everyone else sees you
  const state: PresState = !on || status === "invisible" ? "offline" : status === "busy" ? "busy" : status === "dnd" ? "dnd" : "online";
  const why = !on ? " · offline: none of your hubs is connected" : status === "invisible" ? " · shown offline to everyone" : "";
  return { state, title: "Your status: " + STATUS_WORD[status] + why };
}

export function presence(c: Contact | undefined, hubs: HubStatus[], t?: Thread): Omit<Presence, "state"> & { state: ShownState } {
  // lockdown (Mail hub 2.6.0): closed, the lock replaces their whole status, everywhere (user 2026-11-25 13:26Z)
  const locked = lockedPresence(c);
  if (locked) return locked;
  if (!c) return { state: "disconnected", text: "Status unknown — not in your hubs' directories", short: "status unknown", ticks: false };
  if (!viaHub(c, hubs)) {
    const names = peerHubs(c, hubs).map((h) => h.name);
    return { state: "disconnected", text: "Status unknown — no connection to " + (names.join(" or ") || "their hub"), short: "status unknown", ticks: false };
  }
  const seen = t ? threadLastSeen(c, t, hubs) : lastSeen(c, hubs);
  const word = (state: PresState, text: string): Presence => ({ state, ...withSeen(text, state === "offline", seen), ticks: !!seen?.ticks });
  if (c.online && c.dnd) return word("dnd", "Do not disturb");
  if (c.online && c.busy) return word("busy", "Busy");
  if (c.online) return word("online", "Online");
  return word("offline", "Offline");
}

/** In their DM and Contact info a block wins over presence (Mail hub 2.6.0; user 2026-11-24 18:56Z "their status
 *  appears as a red cancel sign in their dm", 19:06Z the blocked side is shown it too). Lists elsewhere show presence. */
export function dmPresence(c: Contact | undefined, hubs: HubStatus[], t?: Thread): Omit<Presence, "state"> & { state: ShownState } {
  if (c?.blocked) return { state: "blocked", text: "Blocked", short: "blocked", ticks: false };
  if (c?.blocked_by) return { state: "blocked", text: "Has blocked you", short: "has blocked you", ticks: false };
  return presence(c, hubs, t);
}

/** The per-message limit for a chat: the connected hub that reaches them,
 *  else the smallest limit among connected hubs (else among all hubs).
 *  `held`: for a thread, the hubs that hold it (`Thread.hubs`); a thread's message goes only through one of those,
 *  so only they count, and `via` (the hub the core says the next message takes, `SendRoute.next`) first. A thread
 *  no hub of ours holds has no limit to show (nothing can be sent in it). */
export function limitFor(c: Contact | undefined, hubs: HubStatus[], held?: readonly string[] | null, via?: string | null): { hub: HubStatus; bytes: number } | null {
  if (held) {
    const of = heldHubs(hubs, held, via);
    if (of.next) return { hub: of.next, bytes: of.next.max_attachment_bytes };
    hubs = of.hubs;
  }
  const v = viaHub(c, hubs);
  if (v) return { hub: v, bytes: v.max_attachment_bytes };
  const pool = hubs.filter((h) => h.state === "connected");
  const list = pool.length ? pool : hubs.filter((h) => h.state !== "disabled");
  if (!list.length) return null;
  const h = list.reduce((a, b) => (b.max_attachment_bytes < a.max_attachment_bytes ? b : a));
  return { hub: h, bytes: h.max_attachment_bytes };
}

/** When a message happened, for ordering by day and the bubble's time. */
export const msgTime = (m: Message) => (m.outgoing ? ms(m.created_at) : ms(m.received_at) || ms(m.sent_at) || ms(m.created_at));

/** Text as one plain line, wherever a message shows as plain text: Markdown flattened, and a feed mention as the
 *  feed's name, else #slug (feeds design 5.5; `feeds`: the device's feeds, the store's `feeds`). */
export function plainText(text: string, feeds: Parameters<typeof feedsAsText>[1]): string {
  return feedsAsText(plain(text), feeds);
}

/** One-line preview, attachment names included; `feeds` as for `plainText`. */
export function preview(m: Message | undefined | null, feeds: Parameters<typeof feedsAsText>[1]): string {
  if (!m) return "";
  // the reader's own translation when there is one (design: reply quotes show it)
  const t = plainText(translatedText(m) ?? m.body, feeds);
  // an image goes by "Photo" (design)
  const names = m.attachments.map((a) => (isImage(a.name) ? "Photo" : a.name)).join(", ");
  // a forward says so first (docs/question-cards.md): the chat list, a reply's quote and the spoken line read the same
  return forwardPreview(m, !t ? names : names ? names + " · " + t : t);
}

export type TickCls = "t-queued" | "t-sent" | "t-delivered" | "t-read" | "t-failed" | "";
export function tickInfo(m: Message): { ic: IconName; cls: TickCls; label: string } {
  switch (m.state) {
    case "queued":
    case "sending": return { ic: "schedule", cls: "t-queued", label: "Waiting" };
    case "sent": return { ic: "check", cls: "t-sent", label: "Sent — the hub has it" };
    case "fetched":
    case "delivered": return { ic: "done_all", cls: "t-delivered", label: "Delivered" };
    case "read": return { ic: "done_all", cls: "t-read", label: "Read" };
    case "failed": return { ic: "error", cls: "t-failed", label: "Not sent" + (m.error ? " — " + m.error : "") };
    default: return { ic: "check", cls: "", label: "" };
  }
}

export interface HubSummary { state: "ok" | "partial" | "busy" | "down" | "none"; text: string }
export function hubSummary(hubs: HubStatus[]): HubSummary {
  const disabled = hubs.filter((h) => h.state === "disabled").length;
  hubs = hubs.filter((h) => h.state !== "disabled");
  if (!hubs.length && disabled) return { state: "none", text: "All hubs disabled" };
  const n = hubs.length; const c = hubs.filter((h) => h.state === "connected").length;
  if (!n) return { state: "none", text: "No hubs" };
  if (c === n) return { state: "ok", text: n === 1 ? "Connected to " + hubs[0].name : n + " hubs connected" };
  if (c === 0 && hubs.every((h) => h.state === "connecting")) return { state: "busy", text: "Connecting…" };
  if (c === 0 && hubs.every((h) => h.state === "token_required")) return { state: "down", text: "Access token needed" };
  if (c === 0) return { state: "down", text: "No hub reachable" };
  return { state: "partial", text: c + " of " + n + " hubs connected" };
}

/** "Connected", "Connecting…", "Can't reach this hub · retrying in 8 s", the refusal. */
export function hubStatusText(h: HubStatus, now: number): string {
  if (h.state === "disabled") return "Disabled on this device";
  if (h.state === "connected") return "Connected";
  if (h.state === "connecting") return "Connecting…";
  if (h.state === "token_required") return tokenRequiredStatusText(h.token_error, h.error);
  if (h.state === "refused") return "Refused" + (h.error ? ": " + h.error : "");
  const s = h.retry_at_ms ? Math.max(0, Math.ceil((h.retry_at_ms - now) / 1000)) : 0;
  return "Can't reach this hub" + (h.retry_at_ms ? " · retrying in " + s + " s" : "");
}
/** CSS class for .hubst (the prototype's names). */
/** A hub's reported version, or "unknown". */
export const hubVersion = (h: { version?: string | null }): string => (h.version && h.version.trim() ? h.version.trim() : "unknown");

export const hubCls = (h: HubStatus) => (h.state === "disconnected" ? "unreachable" : h.state === "token_required" ? "refused" : h.state);

/** Attachment card state, following the prototype's attState. */
export interface AttView { st: "busy" | "bad" | "got" | "remote" | "local" | "expired"; ic: IconName; sub: string; bar?: number; cancel?: boolean; retry?: "send" | "download"; download?: boolean; open?: boolean }
export function attView(a: Attachment, m: Message, prog?: { done: number; total: number }): AttView {
  const size = bytes(a.bytes);
  const d = a.download;
  if (d) {
    const confirmed = d.state === "running" && prog ? prog.done : d.confirmed;
    const bar = a.bytes ? Math.min(100, Math.floor(100 * confirmed / a.bytes)) : 0;
    const restart = d.restarted && confirmed === 0 ? "Starting over: the earlier progress was more than a day old." : "";
    const count = bytes(confirmed) + " of " + size + (restart ? " · " + restart : "");
    const error = d.error === restart ? null : d.error;
    if (d.state === "done") return { st: "got", ic: "file", open: true, sub: size + " · Saved · Open" };
    if (d.state === "expired") return { st: "expired", ic: "cloud_off", sub: "No longer on the hub · " + size };
    if (d.state === "cancelled") return { st: "bad", ic: "close", retry: "download", sub: "Download cancelled · " + count };
    if (d.state === "failed" || (d.error && ["publishing", "exporting"].includes(d.state)))
      return { st: "bad", ic: "error", retry: "download", sub: "Download failed" + (error ? " (" + error + ")" : "") + " · " + count };
    if (["publishing", "exporting"].includes(d.state) || (d.state === "running" && confirmed === a.bytes))
      return { st: "busy", ic: "download", bar: 100, sub: "Finishing… · " + size };
    const phase = d.state === "queued" ? "Waiting to download" : d.state === "paused" ? "Paused · waiting to resume" : "Downloading";
    return { st: "busy", ic: "download", bar, cancel: true, sub: phase + " · " + count + (error ? " · " + error : "") };
  }
  const pct = prog && prog.total ? Math.floor((100 * prog.done) / prog.total) : 0;
  if (a.state === "expired") return { st: "expired", ic: "cloud_off", sub: "No longer on the hub · " + size };
  // sent from this device (its file is here); a message we sent from another
  // device of this identity has none, and downloads like a received one
  if (m.outgoing && a.source) {
    const uploaded = a.state === "uploading" && prog ? prog.done : a.upload_confirmed ?? 0;
    const uploadPct = a.bytes ? Math.min(100, Math.floor(100 * uploaded / a.bytes)) : 0;
    if (m.state === "failed" && ["pending", "uploading"].includes(a.state))
      return { st: "bad", ic: "error", retry: "send", sub: "Message held" + (m.error ? " (" + m.error + ")" : "") + " · " + size };
    switch (a.state) {
      case "uploading": return { st: "busy", ic: "upload", bar: uploadPct, cancel: true, sub: prog ? "Uploading · " + bytes(prog.done) + " of " + bytes(prog.total || a.bytes) : "Uploading · " + bytes(uploaded) + " of " + size };
      case "pending": return { st: "busy", ic: "upload", bar: uploadPct, cancel: true, sub: "Waiting to upload · " + bytes(a.upload_confirmed ?? 0) + " of " + size };
      case "failed": return { st: "bad", ic: "error", retry: "send", sub: "Upload failed" + (a.error ? " (" + a.error + ")" : "") + " · " + size };
      case "cancelled": return { st: "bad", ic: "close", retry: "send", sub: "Upload cancelled · " + size };
      default: return { st: "local", ic: "file", sub: size };
    }
  }
  switch (a.state) {
    case "downloading": return { st: "busy", ic: "download", bar: pct, cancel: true, sub: prog ? "Downloading · " + bytes(prog.done) + " of " + bytes(prog.total || a.bytes) : "Downloading · " + size };
    case "failed": return { st: "bad", ic: "error", retry: "download", sub: "Download failed" + (a.error ? " (" + a.error + ")" : "") + " · " + size };
    case "cancelled": return { st: "bad", ic: "close", retry: "download", sub: "Download cancelled · " + size };
    case "done": return { st: "got", ic: "file", open: true, sub: size + " · Saved · Open" };
    default: return { st: "remote", ic: "file", download: true, sub: size + " · Download" };
  }
}
