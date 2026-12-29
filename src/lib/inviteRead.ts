// The content of an invite file in a chat, read once for its card as a picture's bytes are: from this device or the hub
// that holds the message, never from a computer the file names. One reader per kind of file (inviteCard.ts for mail hubs,
// orgtreeInviteCard.ts for Orgtree).
import { useEffect, useSyncExternalStore } from "react";
import type { Attachment, HubStatus, Message } from "../api";
import { attDownload, attPreview } from "./attops";
import { MAX_INVITE_FILE_BYTES } from "./inviteFile";
import { saveBytesOnWeb } from "./native";

/** `bad`: not an invite this Hubchat can read, with the reason for its file card. `away`: not fetched, asked again later. */
export type InviteRead<T> = { st: "loading" | "away" } | { st: "ok"; file: T; bytes: ArrayBuffer } | { st: "bad"; why: string };

/** A keyed value the cards follow. */
export function keyed<T>() {
  const all = new Map<string, T>(), subs = new Set<() => void>();
  const subscribe = (f: () => void) => { subs.add(f); return () => { subs.delete(f); }; };
  return {
    get: (key: string) => all.get(key),
    put: (key: string, value: T) => { all.set(key, value); subs.forEach((f) => f()); },
    use: (key: string) => useSyncExternalStore(subscribe, () => all.get(key)),
  };
}
export const inviteKey = (m: Message, a: Attachment) => m.id + "/" + a.local_id;
const LOADING = { st: "loading" } as const;

export interface InviteReader<T> {
  /** Named as such a file, and small enough to be one. */
  is(a: Attachment): boolean;
  read(m: Message, a: Attachment): Promise<InviteRead<T>>;
  /** What is known of it now. */
  got(m: Message, a: Attachment): InviteRead<T> | undefined;
  /** For the card: fetched when it appears, and again when the file changes or a hub comes back. */
  use(m: Message, a: Attachment, hubs: readonly HubStatus[]): InviteRead<T>;
  /** Download in Hubchat Web: saved in this one step, from the bytes the card has. Only if there are none, or fetching them
   *  took longer than the browser lets a click count, it is downloaded as other files are, and the card says "Saved · Open". */
  save(m: Message, a: Attachment): Promise<void>;
}

/** `parse` throws for a file it can't take; `why` words that for the file's card. */
export function inviteReader<T>(named: (name: string) => boolean, parse: (text: string, name: string) => T, why: (e: unknown) => string): InviteReader<T> {
  const reads = keyed<InviteRead<T>>();
  const read = async (m: Message, a: Attachment): Promise<InviteRead<T>> => {
    const key = inviteKey(m, a), had = reads.get(key);
    if (had?.st === "ok" || had?.st === "bad") return had;
    let buf: ArrayBuffer;
    try {
      buf = await attPreview(m, a);
    } catch (e) {
      reads.put(key, { st: "away" });
      throw e;
    }
    let got: InviteRead<T>;
    try {
      got = { st: "ok", file: parse(new TextDecoder("utf-8", { fatal: true }).decode(buf), a.name), bytes: buf };
    } catch (e) {
      got = { st: "bad", why: why(e) };
    }
    reads.put(key, got);
    return got;
  };
  return {
    is: (a) => named(a.name) && a.bytes <= MAX_INVITE_FILE_BYTES && a.state !== "expired",
    read,
    got: (m, a) => reads.get(inviteKey(m, a)),
    use(m, a, hubs) {
      const key = inviteKey(m, a), up = hubs.filter((h) => h.state === "connected").length;
      // eslint-disable-next-line react-hooks/exhaustive-deps
      useEffect(() => { read(m, a).catch(() => {}); }, [key, a.state, a.local_path, up]);
      return reads.use(key) ?? LOADING;
    },
    async save(m, a) {
      const got = reads.get(inviteKey(m, a));
      // nothing is awaited before saving when the card has the file: the browser saves only for a click
      const bytes = got?.st === "ok" ? got.bytes : await attPreview(m, a).catch(() => null);
      if (!bytes || !(await saveBytesOnWeb(bytes, a.name))) await attDownload(m, a);
    },
  };
}
