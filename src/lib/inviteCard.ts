// Invite files in a chat (user 2026-12-28; docs/secure-hubs.md "The card in a chat"): their content, read once for the
// card as a picture's bytes are, and how a try to join went. Reading asks only the hub that holds the message, never the
// one the file names. The join itself is the join screen's (InviteFileModal).
import { useEffect, useSyncExternalStore } from "react";
import type { Attachment, HubStatus, Message } from "../api";
import { openInviteFileDialog } from "../components/InviteFileModal";
import { attPreview } from "./attops";
import { formatInviteExpiry, hubOfInvite, isInviteFileName, MAX_INVITE_FILE_BYTES, NewerInviteError, parseInviteFile, type ParsedInviteFile } from "./inviteFile";
import { errText } from "./native";
import { hubCls, hubStatusText } from "./peers";
import { getSnap } from "./store";
import { toast } from "./toast";

/** `bad`: not an invite this Hubchat can read, with the reason for its file card. `away`: not fetched, asked again later. */
export type InviteRead = { st: "loading" | "away" } | { st: "ok"; file: ParsedInviteFile } | { st: "bad"; why: string };
export interface InviteTry { busy: boolean; error: string | null }

const reads = new Map<string, InviteRead>(), tries = new Map<string, InviteTry>();
const subs = new Set<() => void>();
const subscribe = (f: () => void) => { subs.add(f); return () => { subs.delete(f); }; };
const put = <T>(map: Map<string, T>, key: string, value: T) => { map.set(key, value); subs.forEach((f) => f()); };
const keyOf = (m: Message, a: Attachment) => m.id + "/" + a.local_id;
const LOADING: InviteRead = { st: "loading" };

/** Named as an invite file, and small enough to be one. */
export const isInvite = (a: Attachment): boolean => isInviteFileName(a.name) && a.bytes <= MAX_INVITE_FILE_BYTES && a.state !== "expired";

async function read(m: Message, a: Attachment): Promise<InviteRead> {
  const key = keyOf(m, a), had = reads.get(key);
  if (had?.st === "ok" || had?.st === "bad") return had;
  let buf: ArrayBuffer;
  try {
    buf = await attPreview(m, a);
  } catch (e) {
    put(reads, key, { st: "away" });
    throw e;
  }
  let got: InviteRead;
  try {
    got = { st: "ok", file: parseInviteFile(new TextDecoder("utf-8", { fatal: true }).decode(buf)) };
  } catch (e) {
    got = { st: "bad", why: e instanceof NewerInviteError ? "Update Hubchat to join with this invite" : "Not a valid invite file" };
  }
  put(reads, key, got);
  return got;
}

/** What the card shows of the file. Fetched when the card appears, and again when the file changes or a hub comes back. */
export function useInvite(m: Message, a: Attachment, hubs: readonly HubStatus[]): { read: InviteRead; tried: InviteTry | undefined } {
  const key = keyOf(m, a), up = hubs.filter((h) => h.state === "connected").length;
  // eslint-disable-next-line react-hooks/exhaustive-deps
  useEffect(() => { read(m, a).catch(() => {}); }, [key, a.state, a.local_path, up]);
  return {
    read: useSyncExternalStore(subscribe, () => reads.get(key) ?? LOADING),
    tried: useSyncExternalStore(subscribe, () => tries.get(key)),
  };
}

/** Open the join screen for this file. Nothing is joined before Join is pressed there. */
export async function openInvite(m: Message, a: Attachment): Promise<void> {
  try {
    const got = await read(m, a);
    if (got.st === "bad") toast(got.why);
    else if (got.st === "ok") openInviteFileDialog({ raw: got.file.raw, name: a.name, onTry: (t) => put(tries, keyOf(m, a), t) });
  } catch (e) {
    toast("Couldn't load this invite: " + errText(e));
  }
}

/** The menu's entry for it, or null for a file that isn't a readable invite. */
export function inviteAction(m: Message, a: Attachment): string | null {
  if (!isInvite(a)) return null;
  const got = reads.get(keyOf(m, a));
  if (got?.st === "bad") return null;
  return got?.st === "ok" && hubOfInvite(got.file.hubs, getSnap().state?.hubs ?? []) ? "Open invite…" : "Join hub…";
}

export interface InviteView {
  title: string;
  /** The first is the one you use, if you have the hub. */
  addresses: { url: string; encrypted: boolean }[];
  /** How many more the file has. */
  more: number;
  expiry: { text: string; expired: boolean } | null;
  /** `cls`: the state's class under Settings > Hubs (`.hubst`). */
  status: { text: string; cls: string };
  joined: boolean;
}

const SHOWN = 3;
/** Everything the card says, from the file, your hubs and the last try. */
export function inviteView(file: ParsedInviteFile, hubs: readonly HubStatus[], tried: InviteTry | undefined, now: number, web: boolean): InviteView {
  const mine = hubOfInvite(file.hubs, hubs);
  const urls = mine ? [mine.address, ...file.hubs.filter((u) => u !== mine.address)] : file.hubs;
  // a page reaches https and this device only (invite_file.rs page_can_reach_url)
  const unreachable = web && urls.length > 0 && !urls.some((u) => /^https:|^http:\/\/(localhost|127\.0\.0\.1|\[::1\])(:|$)/.test(u));
  return {
    title: mine?.hub.name || file.hubName || (urls[0] ? new URL(urls[0]).host : "Mail hub"),
    addresses: urls.slice(0, SHOWN).map((url) => ({ url, encrypted: url.startsWith("https:") })),
    more: Math.max(0, urls.length - SHOWN),
    expiry: formatInviteExpiry(file.expiresAt),
    status: tried?.busy ? { text: "Joining…", cls: "connecting" }
      : mine ? { text: hubStatusText(mine.hub, now), cls: hubCls(mine.hub) }
      : { text: "Not joined" + (unreachable ? ". Hubchat Web can only join over HTTPS" : ""), cls: "" },
    joined: !!mine,
  };
}
