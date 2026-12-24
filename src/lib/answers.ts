// A chat's unsent answers: the messages the next message replies to and the
// options picked on question cards. Send sends picks separately from the
// typed text/files draft (user/coordinator 2026-10-14). They survive a restart
// (user 2026-10-11 22:42Z), so the core
// keeps them beside the chat's draft.
import { useSyncExternalStore } from "react";
import { api, type DraftAnswers, type DraftQuestion, type NewOutgoing } from "../api";

const EMPTY: DraftAnswers = { replies: [], picks: {} };
const cache = new Map<string, DraftAnswers>();
// Which identity's answers the cache holds: a read that started under an
// earlier one is dropped when it lands (forgetDraftAnswers moves this on).
let generation = 0;
const subs = new Set<() => void>();
const changed = () => subs.forEach((f) => f());

export function useDraftAnswers(peer: string): DraftAnswers {
  return useSyncExternalStore((f) => { subs.add(f); return () => { subs.delete(f); }; }, () => cache.get(peer) ?? EMPTY);
}

/** Read a chat's saved answers once; anything changed meanwhile wins, and
 *  a read another identity started is dropped. */
export async function loadDraftAnswers(peer: string): Promise<void> {
  if (cache.has(peer)) return;
  const mine = generation;
  // ...and one a thread started is dropped when another thread has the name by the time it lands (review
  // 2026-12-04, second batch: an old thread's reply targets came back into its replacement)
  const of = threadOf.get(peer);
  const d = await api.draftAnswers(peer).catch(() => null);
  if (mine !== generation || of !== threadOf.get(peer) || cache.has(peer) || !d || (!d.replies.length && !Object.keys(d.picks).length && !d.draft_question)) return;
  cache.set(peer, { replies: d.replies, picks: d.picks, ...(d.draft_question ? { draft_question: d.draft_question } : {}) }); changed();
}

// Which thread each thread chat's answers were picked in (`Thread.of`). Another thread under the same name is
// another conversation: what was held for the first is dropped here (the core keeps it with what is left of the
// removed thread), and a save says which thread it is for, so a late one is not kept for the other.
const threadOf = new Map<string, string>();
/** The chat's window says which thread it shows (undefined: not known yet, or a main conversation). */
export function noteThreadOf(peer: string, of: string | undefined) {
  if (!of) return;
  const was = threadOf.get(peer);
  threadOf.set(peer, of);
  if (was && was !== of && cache.delete(peer)) changed();
}

function save(peer: string, d: DraftAnswers) {
  cache.set(peer, d); changed();
  void api.setDraftAnswers(peer, d, threadOf.get(peer)).catch(() => {});
}

/** Replace the held targets (explicit reset/Cancel All). */
export function setReplies(peer: string, ids: string[]) {
  const d = cache.get(peer) ?? EMPTY;
  save(peer, { ...d, replies: ids });
}
/** Replace reply targets, picked question options, and any attached Options draft for `peer`
 *  (Unsend overwrites any existing draft entirely, per user ruling 2026-12-06 m3bfa9e7ca7ad). */
export function replaceDraftAnswers(peer: string, next: DraftAnswers) {
  save(peer, {
    replies: [...next.replies],
    picks: { ...next.picks },
    ...(next.draft_question ? { draft_question: { options: [...next.draft_question.options], multiple: next.draft_question.multiple } } : {}),
  });
}
/** Set or clear the unsent Options attachment for `peer` (persists across restarts). */
export function setDraftQuestion(peer: string, draft_question: DraftQuestion | null) {
  const d = cache.get(peer) ?? EMPTY;
  save(peer, {
    replies: d.replies,
    picks: d.picks,
    ...(draft_question ? { draft_question: { options: [...draft_question.options], multiple: draft_question.multiple } } : {}),
  });
}
/** Split a sent message's reply targets, question answers, and outgoing question options back into the
 *  exact `DraftAnswers` shape the composer held before Send (`Composer.tsx`). */
export function draftAnswersFromMessage(
  m: Pick<NewOutgoing, "reply_to" | "replies" | "answers" | "kind" | "question">,
): DraftAnswers {
  const picks: Record<string, string[]> = {};
  for (const a of m.answers ?? []) {
    if (a.picked.length) picks[a.question] = [...a.picked];
  }
  const all = m.replies && m.replies.length > 1 ? m.replies : m.reply_to ? [m.reply_to] : [];
  const replies = all.filter((id) => !(id in picks));
  const draft_question: DraftQuestion | undefined =
    m.kind === "question"
      ? m.question
        ? { options: [...m.question.options], multiple: m.question.multiple }
        : { options: [], multiple: false }
      : undefined;
  return { replies, picks, ...(draft_question ? { draft_question } : {}) };
}
/** Whether `peer`'s held replies, picks and Options are exactly `d`. */
export function holdsAnswers(peer: string, d: DraftAnswers): boolean {
  const flat = (x: DraftAnswers) => JSON.stringify([
    x.replies,
    Object.entries(x.picks).filter(([, l]) => l.length).sort(([a], [b]) => (a < b ? -1 : 1)),
    x.draft_question ? [x.draft_question.options, x.draft_question.multiple] : null,
  ]);
  return flat(cache.get(peer) ?? EMPTY) === flat(d);
}
/** Reply adds targets to the current draft; replying again never duplicates
 *  one or drops another. The composer orders them by the chat timeline. */
export function addReplies(peer: string, ids: string[]) {
  const d = cache.get(peer) ?? EMPTY;
  const replies = [...new Set([...d.replies, ...ids])];
  const picks = { ...d.picks };
  for (const id of ids) delete picks[id];
  save(peer, { ...d, replies, picks });
}
export function removeReply(peer: string, id: string) {
  const d = cache.get(peer) ?? EMPTY;
  save(peer, { ...d, replies: d.replies.filter((x) => x !== id) });
}

/** Tap an option: single-choice swaps to it (or drops it when tapped again),
 *  multiple-choice adds or removes it. */
export function pick(peer: string, card: string, label: string, multiple: boolean) {
  const d = cache.get(peer) ?? EMPTY;
  const cur = d.picks[card] ?? [];
  const next = cur.includes(label) ? cur.filter((l) => l !== label) : multiple ? [...cur, label] : [label];
  const picks = { ...d.picks };
  if (next.length) picks[card] = next; else delete picks[card];
  save(peer, { ...d, replies: next.length ? d.replies.filter(id => id !== card) : d.replies, picks });
}
export function unpick(peer: string, cards: string[]) {
  const d = cache.get(peer) ?? EMPTY;
  if (!cards.some((c) => c in d.picks)) return;
  const picks = { ...d.picks };
  for (const c of cards) delete picks[c];
  save(peer, { ...d, picks });
}

/** The message went: the messages it replied to, the cards it answered among
 *  them, are done. Everything else stays: a reply or pick chosen while it was
 *  being prepared (review R3), and a pick it couldn't carry yet (its card not
 *  known to be open). */
export function sentDraftAnswers(peer: string, m: Pick<NewOutgoing, "reply_to" | "replies" | "answers" | "kind">) {
  const d = cache.get(peer);
  if (!d) return;
  const went = new Set([...(m.replies ?? []), ...(m.reply_to ? [m.reply_to] : []), ...(m.answers ?? []).map((a) => a.question)]);
  const picks = { ...d.picks };
  for (const c of went) delete picks[c];
  const keepQuestion = m.kind === "question" ? undefined : d.draft_question;
  save(peer, { replies: d.replies.filter((id) => !went.has(id)), picks, ...(keepQuestion ? { draft_question: keepQuestion } : {}) });
}

/** Another identity now holds this device: forget the old one's, including
 *  reads still on their way. */
export function forgetDraftAnswers() {
  generation += 1;
  threadOf.clear();
  cache.clear(); changed();
}
