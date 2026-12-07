// "Unsend" for unread outgoing messages (Mail hub 2.9.0, Hubchat 1.7.0;
// docket cancel-sending-a-message-until-it-is-read-mail-h).
// Acts immediately (no confirmation modal) so the sender wins races against
// read/delivery, and restores the unsent message back into the composer
// (overwriting any existing draft, per user rulings mc0c5277eda32 & m3bfa9e7ca7ad).
import { api, type HubStatus, type Message, type NewOutgoing, type UnsentDraft } from "../api";
import { draftAnswersFromMessage, replaceDraftAnswers } from "./answers";
import { errText } from "./native";
import { cancelLocalOutgoing, dropMessageLocal, isLocalId, refreshChats, restoreUnsent } from "./store";
import { toast } from "./toast";

export const UNSEND_LABEL = "Unsend";
export const CANCEL_SEND_LABEL = UNSEND_LABEL;

/** Whether "Unsend" should appear for message `m`:
 *  - Only the sender's own outgoing messages.
 *  - Hidden once `read`, or on `failed` (which already has Retry / Delete / Discard).
 *  - Always shown for local `queued` / `sending` messages (or `hub == null`).
 *  - For messages already on a hub, shown only when that hub advertises `"cancel_send"`. */
export function canCancelMessage(m: Message, hubs: readonly HubStatus[]): boolean {
  if (!m.outgoing) return false;
  if (m.state === "read" || m.read_at || m.state === "failed") return false;
  if (m.state === "queued" || m.state === "sending" || !m.hub) return true;
  const h = hubs.find((x) => x.url === m.hub);
  return !!h && h.features.includes("cancel_send");
}

const inFlight = new Set<string>();

export interface UnsendOptions {
  /** Suppress refusal toasts when explicitly requested by a caller (default false). */
  silentRefusal?: boolean;
  /** Current thread instance id (`Thread.of`) so a late restore stays scoped to that thread. */
  of?: string;
  /** Invoked right after removal, before restoring composer/question picks. */
  onRemoved?: (id: string) => void;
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
    if (!opts.silentRefusal) toast("Already read, so it can't be unsent");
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
    const draft = await api.cancelMessage(m.id);
    if (isLocalId(m.id)) await cancelLocalOutgoing(m.id, true);
    applyRestored(m.id, draftToOutgoing(m.id, draft, opts.of), draft.missing_attachments, opts.onRemoved);
    return true;
  } catch (er) {
    if (!opts.silentRefusal) toast(errText(er));
    return false;
  } finally {
    inFlight.delete(m.id);
  }
}
