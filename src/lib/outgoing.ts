// A message the user just sent shows at once, before the core has stored it (coordinator rulings 2026-11-06 m0b072f823ac6, after
// the user's "Before the bubble appears" m8873192c7b34). Pure state: the store injects the core calls, tests inject fakes.
//
// Life of a local row: `sending` (queued styling) -> the core stores the message and a read returns it, and the row goes
// (`settle`), the stored row replacing it in place, same id. A send that fails leaves the row `failed` with Retry (same id, one
// send) and Discard (removes the bubble; the caller puts the text back into an EMPTY composer).
import type { Message, NewOutgoing } from "../api";

export interface Local {
  msg: NewOutgoing;
  phase: "sending" | "failed";
  error: string | null;
  /** when it was sent from the box (the bubble's time) */
  at: string;
  /** the core has the message (send resolved); the row waits for a read to return it */
  sent: boolean;
}

export interface Deps {
  /** crash recovery: the draft is saved before the send, as before */
  /** (the whole message: a thread's draft save says which thread it was written in, `m.of`) */
  saveDraft(m: NewOutgoing): Promise<void>;
  send(m: NewOutgoing): Promise<void>;
  /** after the core has it: clear the draft, refresh the chat list */
  sentOk(m: NewOutgoing): Promise<void> | void;
  now(): string;
  changed(): void;
}

const NONE: readonly Local[] = Object.freeze([]);

export class Outgoing {
  private byPeer = new Map<string, Local[]>();
  private runs = new Map<string, number>();
  private sending = new Set<string>();
  private active = new Map<string, Promise<void>>();
  private d: Deps;
  constructor(d: Deps) { this.d = d; }

  /** The peer's local rows, oldest first; the SAME array until it changes. */
  rows(peer: string): readonly Local[] {
    return this.byPeer.get(peer) ?? NONE;
  }
  /** Is `body` the text of a message this chat still holds locally? Its saved recovery draft (written before the send) is then not
   *  to be restored into the box on a chat return: the message is already sent or held, and the next send would append to it. */
  holdsBody(peer: string, body: string): boolean {
    return this.rows(peer).some((r) => r.msg.body === body);
  }
  isLocal(id: string): boolean {
    for (const rows of this.byPeer.values()) if (rows.some((r) => r.msg.id === id)) return true;
    return false;
  }
  private set(peer: string, rows: Local[]) {
    if (rows.length) this.byPeer.set(peer, rows); else this.byPeer.delete(peer);
    this.d.changed();
  }
  private patch(id: string, fn: (l: Local) => Local) {
    for (const [peer, rows] of this.byPeer) {
      if (rows.some((r) => r.msg.id === id)) { this.set(peer, rows.map((r) => (r.msg.id === id ? fn(r) : r))); return; }
    }
  }

  /** Enter: the row exists, and the UI has been told, before this returns. The core calls follow without being waited for. */
  submit(m: NewOutgoing): void {
    if (this.isLocal(m.id)) return;
    this.set(m.peer, [...this.rows(m.peer), { msg: m, phase: "sending", error: null, at: this.d.now(), sent: false }]);
    void this.run(m);
  }

  private async run(m: NewOutgoing): Promise<void> {
    const token = (this.runs.get(m.id) ?? 0) + 1;
    this.runs.set(m.id, token);
    const live = () => this.runs.get(m.id) === token && this.isLocal(m.id);
    let work!: Promise<void>;
    work = (async () => {
      try {
        await this.d.saveDraft(m);
        if (!live()) return;
        this.sending.add(m.id);
        await this.d.send(m);
        if (!live()) return;
        this.patch(m.id, (l) => ({ ...l, sent: true }));
        await this.d.sentOk(m);
      } catch (e) {
        if (!live()) return;
        this.patch(m.id, (l) => ({ ...l, phase: "failed", error: e instanceof Error ? e.message : String(e) }));
      } finally {
        this.sending.delete(m.id);
        if (this.active.get(m.id) === work) this.active.delete(m.id);
      }
    })();
    this.active.set(m.id, work);
    await work;
  }

  /** Cancel a just-sent optimistic row: if `api.send` hasn't started yet, drop it locally (`"discarded"`);
   *  if `api.send` is already in flight, await it so the caller can immediately cancel it on the core/hub
   *  (`"handed_to_core"`). With `forceDrop = true`, removes the local mirror after core cancel succeeded. */
  async cancelLocal(id: string, forceDrop = false): Promise<{ outcome: "none" | "discarded" | "handed_to_core"; msg: NewOutgoing | null }> {
    const findRow = () => {
      for (const [peer, rows] of this.byPeer) {
        const row = rows.find((r) => r.msg.id === id);
        if (row) return { peer, row };
      }
      return null;
    };
    const found = findRow();
    if (!found) return { outcome: "none", msg: null };
    if (forceDrop) {
      this.runs.delete(id);
      this.set(found.peer, this.rows(found.peer).filter((r) => r.msg.id !== id));
      return { outcome: "discarded", msg: found.row.msg };
    }
    if (!this.sending.has(id) && !found.row.sent) {
      this.runs.delete(id);
      this.set(found.peer, this.rows(found.peer).filter((r) => r.msg.id !== id));
      return { outcome: "discarded", msg: found.row.msg };
    }
    const inflight = this.active.get(id);
    if (inflight) await inflight;
    const after = findRow();
    if (after && !after.row.sent) {
      // send failed or was aborted before core accepted it: remove locally
      this.runs.delete(id);
      this.set(after.peer, this.rows(after.peer).filter((r) => r.msg.id !== id));
      return { outcome: "discarded", msg: after.row.msg };
    }
    return { outcome: "handed_to_core", msg: after?.row.msg ?? found.row.msg };
  }

  /** Retry: the same message, the same id, one send. */
  retry(id: string): void {
    let found: Local | undefined;
    for (const rows of this.byPeer.values()) found ??= rows.find((r) => r.msg.id === id);
    if (!found || found.phase !== "failed") return;
    this.patch(id, (l) => ({ ...l, phase: "sending", error: null }));
    void this.run(found.msg);
  }

  /** The message of a local row, left where it is. */
  find(id: string): NewOutgoing | null {
    for (const rows of this.byPeer.values()) { const row = rows.find((r) => r.msg.id === id); if (row) return row.msg; }
    return null;
  }

  /** Discard: the bubble goes; the message is returned so the caller can restore it into an empty composer. */
  discard(id: string): NewOutgoing | null {
    for (const [peer, rows] of this.byPeer) {
      const row = rows.find((r) => r.msg.id === id);
      if (!row) continue;
      this.runs.delete(id);
      this.set(peer, rows.filter((r) => r.msg.id !== id));
      return row.msg;
    }
    return null;
  }

  /** A row whose conversation is GONE (`gone`: the thread it was written in was removed; another may have its name
   *  now) leaves this window's rows once THE CORE KEEPS WHAT IT HOLDS (`kept`), because then it is read, copied and
   *  removed where the core keeps it, in what is left of the removed thread, and must not show under the thread
   *  that took the name (known issue 6; review 2026-12-04, @threads-neon HC-A3-1). Two kinds of row are asked about:
   *   - a FAILED one. The core rejected the send, so it never stored the message; but the message was saved as the
   *     thread's draft before the send, and the core parks that draft under what is left of the thread;
   *   - one the core HAS (`sent`) that no read settled before the thread went: the stored message moved, and the
   *     row here would wait for a read of the new thread for good, with no Retry and no Discard.
   *  A send still on its way (not failed, not yet sent) is left alone. A row the core does not keep stays, so its
   *  text is never lost: Discard removes it (store.ts `discardLocal`). Returns the ids that went. */
  async dropMoved(gone: (m: NewOutgoing) => boolean, kept: (m: NewOutgoing) => Promise<boolean>): Promise<string[]> {
    const asked = (r: Local) => (r.phase === "failed" || r.sent) && gone(r.msg);
    const went: string[] = [];
    for (const m of [...this.byPeer.values()].flat().filter(asked).map((r) => r.msg)) {
      let has = false;
      try { has = await kept(m); } catch { continue; }
      if (!has) continue;
      // still held, and still a row that is asked about: a Retry or a Discard in the meantime has the last word
      const rows = this.rows(m.peer);
      if (!rows.some((r) => r.msg.id === m.id && asked(r))) continue;
      this.runs.delete(m.id);
      this.set(m.peer, rows.filter((r) => r.msg.id !== m.id));
      went.push(m.id);
    }
    return went;
  }

  /** A read returned these stored ids: their local rows go (the stored row replaces the local one in place). */
  settle(peer: string, stored: Iterable<string>): void {
    const ids = new Set(stored);
    const rows = this.rows(peer);
    const keep = rows.filter((r) => !(r.sent && ids.has(r.msg.id)));
    if (keep.length !== rows.length) this.set(peer, keep);
  }

  /** The identity changed: nothing local belongs to the new one. */
  clear(): void {
    this.runs.clear();
    if (this.byPeer.size) { this.byPeer.clear(); this.d.changed(); }
  }
}

/** A local row as the Message the bubble draws (state queued, or failed with its error). */
export function toMessage(l: Local): Message {
  const m = l.msg;
  return {
    id: m.id, peer: m.peer, outgoing: true, hub: null, body: m.body, kind: m.kind ?? null,
    ...(m.question ? { question: m.question } : {}),
    reply_to: m.reply_to ?? null, ...(m.replies ? { replies: m.replies } : {}), ...(m.answers ? { answers: m.answers } : {}),
    sent_at: null, received_at: null, created_at: l.at, state: l.phase === "failed" ? "failed" : "queued",
    fetched_at: null, delivered_at: null, read_at: null, error: l.error, seen: true,
    attachments: (m.attachments ?? []).map((a, i) => ({
      local_id: `local:${m.id}:${i}`, hub_id: null, name: a.name, bytes: a.bytes, source: a.source, local_path: null, state: "pending", error: null,
    })),
  };
}

/** The stored messages with the local rows after them; the SAME array when there are none, and a local row whose id is stored is not drawn twice. */
export function withLocal(stored: Message[], locals: readonly Local[]): Message[] {
  if (!locals.length) return stored;
  const have = new Set(stored.map((m) => m.id));
  const extra = locals.filter((l) => !have.has(l.msg.id)).map(toMessage);
  return extra.length ? [...stored, ...extra] : stored;
}
