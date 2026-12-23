// "Unsend" for unread outgoing messages (Mail hub 2.9.0, Hubchat 1.7.0;
// docket cancel-sending-a-message-until-it-is-read-mail-h).
// Acts immediately (no confirmation modal) so the sender wins races against
// read/delivery, and restores the unsent message back into the composer
// (overwriting any existing draft, per user rulings mc0c5277eda32 & m3bfa9e7ca7ad).
import { api, type CancelAlreadyReadRefusal, type CancelMessageResult, type HubStatus, type Message, type NewOutgoing, type UnsentDraft } from "../api";
import { draftAnswersFromMessage, replaceDraftAnswers } from "./answers";
import { errText } from "./native";
import { cancelLocalOutgoing, dropMessageLocal, isLocalId, refreshChats, restoreUnsent } from "./store";
import { toast } from "./toast";

export const UNSEND_LABEL = "Unsend";
export const CANCEL_SEND_LABEL = UNSEND_LABEL;
export const ALREADY_READ_REFUSAL = "Already read, so it can't be unsent";
/** USER 2026-12-07 19:27:57Z m422e7808991a: suppress refusal notice when already read > 60 s ago. */
export const SILENT_ALREADY_READ_MS = 60_000;
/** Small skew tolerance applied only when comparing a receipt/hub read_at against the local client clock. */
export const CLOCK_SKEW_TOLERANCE_MS = 5_000;

export function parseTimestampMs(value?: string | number | null): number | null {
  if (typeof value === "number") return Number.isFinite(value) ? value : null;
  if (typeof value !== "string") return null;
  const trimmed = value.trim();
  if (!trimmed) return null;
  const ms = Date.parse(trimmed);
  return Number.isFinite(ms) ? ms : null;
}

/** Whether an already-read refusal should stay silent (no toast or notice).
 *  Uses hub `now` when provided; otherwise compares against `clientNowMs` with
 *  a small skew tolerance. Unknown/unparseable `readAt` always shows the notice. */
export function isAlreadyReadSilent(
  readAt?: string | number | null,
  serverNow?: string | number | null,
  clientNowMs: number = Date.now(),
): boolean {
  const readMs = parseTimestampMs(readAt);
  if (readMs === null) return false;
  const serverMs = parseTimestampMs(serverNow);
  if (serverMs !== null) {
    return serverMs - readMs > SILENT_ALREADY_READ_MS;
  }
  return clientNowMs - readMs > SILENT_ALREADY_READ_MS + CLOCK_SKEW_TOLERANCE_MS;
}

export function isCancelAlreadyReadRefusal(res: CancelMessageResult | unknown): res is CancelAlreadyReadRefusal {
  return !!res && typeof res === "object" && (res as { refused?: unknown }).refused === true;
}

function isSilentAlreadyReadError(err: unknown, fallbackReadAt?: string | null, clientNowMs?: number): boolean {
  if (!err || typeof err !== "object") return false;
  const rec = err as { reason?: unknown; read_at?: unknown; now?: unknown; silent?: unknown };
  if (rec.reason !== "already_read") return false;
  if (rec.silent === true) return true;
  const readAt = typeof rec.read_at === "string" || typeof rec.read_at === "number" ? rec.read_at : fallbackReadAt;
  const serverNow = typeof rec.now === "string" || typeof rec.now === "number" ? rec.now : undefined;
  return isAlreadyReadSilent(readAt, serverNow, clientNowMs);
}

/** Whether "Unsend" should appear for message `m`:
 *  - Only the sender's own outgoing messages.
 *  - Hidden once `read`, or on `failed` (which already has Retry / Delete / Discard).
 *  - Always shown for local `queued` / `sending` messages (or `hub == null`).
 *  - For messages already on a hub, shown only when that hub advertises `"cancel_send"`, or when it went
 *    through several and one of them does: one hub's confirmation is enough. */
export function canCancelMessage(m: Message, hubs: readonly HubStatus[]): boolean {
  if (!m.outgoing) return false;
  if (m.state === "read" || m.read_at || m.state === "failed") return false;
  if (m.state === "queued" || m.state === "sending" || !m.hub) return true;
  const several = (m.delivery?.routes.length ?? 0) > 1;
  return hubs.some((h) => (several || h.url === m.hub) && h.features.includes("cancel_send"));
}

const inFlight = new Set<string>();

export interface UnsendOptions {
  /** Suppress refusal toasts when explicitly requested by a caller (default false). */
  silentRefusal?: boolean;
  /** Current thread instance id (`Thread.of`) so a late restore stays scoped to that thread. */
  of?: string;
  /** Invoked right after removal, before restoring composer/question picks. */
  onRemoved?: (id: string) => void;
  /** Optional clock override (ms) for deterministic unit tests. */
  nowMs?: number;
}

function applyRestored(
  id: string,
  restored: NewOutgoing,
  missing: readonly string[] | undefined,
  onRemoved?: (id: string) => void,
) {
  onRemoved?.(id);
  dropMessageLocal(restored.peer, id);
  replaceDraftAnswers(restored.peer, draftAnswersFromMessage(restored));
  restoreUnsent(restored);
  if (missing && missing.length > 0) {
    toast(`Message unsent — couldn't restore ${missing.join(", ")}`);
  } else {
    toast("Message unsent");
  }
  void refreshChats();
}

function draftToOutgoing(id: string, d: UnsentDraft, of?: string): NewOutgoing {
  return {
    id,
    peer: d.peer,
    body: d.body,
    kind: d.kind ?? null,
    question: d.question ?? undefined,
    reply_to: d.reply_to,
    replies: d.replies?.length ? d.replies : undefined,
    answers: d.answers?.length ? d.answers : undefined,
    attachments: d.attachments ?? [],
    of,
  };
}

/** Immediately unsend `m` and restore its composer state on success.
 *  Returns true when unsent, false when refused/skipped. */
export async function cancelSend(m: Message, opts: UnsendOptions = {}): Promise<boolean> {
  if (m.state === "read" || m.read_at) {
    if (!opts.silentRefusal && !isAlreadyReadSilent(m.read_at, undefined, opts.nowMs)) {
      toast(ALREADY_READ_REFUSAL);
    }
    return false;
  }
  if (m.state === "failed") {
    if (!opts.silentRefusal) toast("Message was not sent");
    return false;
  }
  if (inFlight.has(m.id)) return false;
  inFlight.add(m.id);
  try {
    if (isLocalId(m.id)) {
      const local = await cancelLocalOutgoing(m.id);
      if (local.outcome === "discarded" && local.msg) {
        applyRestored(m.id, { ...local.msg, of: local.msg.of ?? opts.of }, undefined, opts.onRemoved);
        return true;
      }
    }
    const res = await api.cancelMessage(m.id);
    if (isCancelAlreadyReadRefusal(res)) {
      const readAt = res.read_at ?? m.read_at;
      const silent = res.silent === true || isAlreadyReadSilent(readAt, res.now, opts.nowMs);
      if (!opts.silentRefusal && !silent) {
        toast(res.detail || ALREADY_READ_REFUSAL);
      }
      return false;
    }
    if (isLocalId(m.id)) await cancelLocalOutgoing(m.id, true);
    applyRestored(m.id, draftToOutgoing(m.id, res, opts.of), res.missing_attachments, opts.onRemoved);
    return true;
  } catch (er) {
    if (!opts.silentRefusal && !isSilentAlreadyReadError(er, m.read_at, opts.nowMs)) {
      toast(errText(er));
    }
    return false;
  } finally {
    inFlight.delete(m.id);
  }
}
