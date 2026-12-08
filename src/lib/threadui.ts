// Threads in the window, the parts that hold state or ask the core (Hubchat 1.6.0; docs/threads.md): which contacts'
// threads are folded (kept on this device), the one draft row "New thread…" opens in the chat list, and the menu
// entries every place offers. What they decide is in lib/threads.ts, which has no DOM and no store and is tested in
// Node (tools/threads-*.test.ts); this file keeps the state and makes the calls.
import { useEffect, useRef, useSyncExternalStore } from "react";
import { api, type Contact, type HubStatus, type LocalOrgtreeOrg, type Thread } from "../api";
import { contactOf, isLeftover, threadOf } from "./chatkey";
import { chatLink, chatLinkGo, type ChatLinkGo } from "./chatlink";
import { openMenu, type MenuEntry, type MenuItem } from "./ctxmenu";
import { markReadEntry } from "./markread";
import { copyText, errText } from "./native";
import { threadMention } from "./orgtreeRefs";
import { displayName, kindOf, notOnYourHubs, peerHubs } from "./peers";
import { REFETCH_LABEL, refetchChat } from "./refetch";
import { getSnap, refreshThreads, subscribeSnap } from "./store";
import { draftReduce, FOLD_KEY, newThreadOff, readFolded, setFolded, submitDraft, threadPictureWhyNot, writeFolded, type DraftEvent, type DraftResult, type ThreadDraft } from "./threads";
import { seedThreadPicture } from "./pictures";
import { toast } from "./toast";

const subscriber = (subs: Set<() => void>) => (f: () => void) => { subs.add(f); return () => { subs.delete(f); }; };

// ------------------------------------------------------------------ folding
// Per contact, per device (localStorage `hubchat.threads.folded`); a contact not in it shows its threads.

function savedFolds(): string | null {
  try { return typeof localStorage === "undefined" ? null : localStorage.getItem(FOLD_KEY); } catch { return null; }
}
let folded: ReadonlySet<string> = readFolded(savedFolds());
const foldSubs = new Set<() => void>();
const subscribeFold = subscriber(foldSubs);
/** The contacts whose quiet threads are folded away: the SAME set until one changes. */
export function useFolded(): ReadonlySet<string> { return useSyncExternalStore(subscribeFold, () => folded); }
export function foldThreads(contact: string, on: boolean): void {
  const next = setFolded(folded, contact, on);
  if (next === folded) return;
  folded = next;
  try { localStorage.setItem(FOLD_KEY, writeFolded(folded)); } catch { /* kept for this run only */ }
  foldSubs.forEach((f) => f());
}

// ------------------------------------------------------------ the draft row
// One at a time, for the whole window (user 2026-12-03 19:59Z): "New thread…" puts it under its contact in the chat
// list; nothing goes to a hub before Enter or the checkmark.

let draft: ThreadDraft | null = null;
let starts = 0;
const draftSubs = new Set<() => void>();
const startSubs = new Set<(contact: string) => void>();
const subscribeDraft = subscriber(draftSubs);
const me = () => getSnap().state?.me?.address ?? "";

export function useThreadDraft(): ThreadDraft | null { return useSyncExternalStore(subscribeDraft, () => draft); }
/** Counts "New thread…": the draft row puts the cursor in its field each time it moves on. */
export function useDraftStarts(): number { return useSyncExternalStore(subscribeDraft, () => starts); }
export function draftTell(e: DraftEvent): void {
  const next = draftReduce(draft, e);
  if (next === draft) return;
  draft = next;
  draftSubs.forEach((f) => f());
}
/** "New thread…" on a contact, from any of its places: its threads unfold and the draft row shows under its entry.
 *  The layouts hear of it (`useDraftStart`) and bring the chat list forward. */
export function startThreadDraft(contact: string): void {
  foldThreads(contact, false);
  draft = draftReduce(draft, { type: "start", contact });
  starts++;
  draftSubs.forEach((f) => f());
  startSubs.forEach((f) => f(contact));
}
/** A layout brings the chat list forward when a draft row starts (a collapsed list, an overlay or another screen
 *  would hide it). */
export function useDraftStart(f: (contact: string) => void): void {
  const ref = useRef(f);
  ref.current = f;
  useEffect(() => {
    const g = (contact: string) => ref.current(contact);
    startSubs.add(g);
    return () => { startSubs.delete(g); };
  }, []);
}
// another identity on this device: its draft and picture modal are not this one's
let owner = "";
let picTarget: { contact: string; thread: string } | null = null;
const picSubs = new Set<() => void>();
const subscribePic = subscriber(picSubs);
export function useThreadPictureModal(): { contact: string; thread: string } | null {
  return useSyncExternalStore(subscribePic, () => picTarget);
}
export function openThreadPictureModal(contact: string, thread: string): void {
  picTarget = { contact, thread };
  picSubs.forEach((f) => f());
}
export function closeThreadPictureModal(): boolean {
  if (!picTarget) return false;
  picTarget = null;
  picSubs.forEach((f) => f());
  return true;
}
subscribeSnap(() => {
  const now = me();
  if (now === owner) return;
  owner = now;
  if (draft) { draft = null; draftSubs.forEach((f) => f()); }
  if (picTarget) { picTarget = null; picSubs.forEach((f) => f()); }
});

/** Enter or the checkmark on the draft row. The thread it made is in the catalog before the row goes, so the chat
 *  that opens knows its thread. Nothing opens for an identity that left meanwhile. */
export async function submitThreadDraft(): Promise<DraftResult> {
  const d = draft, mine = me();
  if (!d) return { did: "nothing" };
  const r = await submitDraft(d, getSnap().threads, async (contact, thread) => {
    const made = await api.createThread(contact, thread);
    await refreshThreads();
    return made;
  }, draftTell, async (contact, thread, of) => {
    // a name that is taken by a closed thread: reopened for both sides, then it opens
    await api.setThreadOpen(contact, thread, true, of);
    await refreshThreads();
  });
  return me() === mine ? r : { did: "nothing" };
}
// --------------------------------------------------------------- chat links

/** A thread is here when a hub of ours holds it, or this device has messages of it. */
export const hasChat = (key: string): boolean => { const s = getSnap(); return s.threads.some((t) => t.key === key) || s.chats.some((c) => c.peer === key); };
/** What opening a chat link does on this device (lib/chatlink.ts `chatLinkGo`), for a link that names a thread this
 *  window does not know: the catalog is read once more first, since a notification's link can arrive before the
 *  catalog's own event. Still not here: `contact`, and never its main conversation. */
export async function chatLinkHere(link: string, owner: string | undefined): Promise<ChatLinkGo | null> {
  const go = chatLinkGo(link, owner, hasChat);
  if (go?.go !== "contact") return go;
  await refreshThreads();
  return chatLinkGo(link, owner, hasChat);
}

// ------------------------------------------------------------- menu entries

export const NEW_THREAD_LABEL = "New thread…";

/** Why a thread cannot be made with a contact, or null: one of our hubs that list the contact must have threads
 *  (Mail hub 2.7.0). No hub lists it: the composer's own sentence. */
export function newThreadWhyNot(contact: string, c: Contact | undefined, hubs: HubStatus[]): string | null {
  const listed = peerHubs(c, hubs);
  if (!listed.length) return notOnYourHubs(displayName(c, contact));
  return newThreadOff(listed);
}
/** "New thread…", as the contact's menu, a conversation's header and Contact info offer it: off, with the reason
 *  as its tooltip, when no thread can be made. */
export function newThreadEntry(contact: string, c: Contact | undefined, hubs: HubStatus[]): MenuItem {
  const off = newThreadWhyNot(contact, c, hubs);
  return { label: NEW_THREAD_LABEL, icon: "thread", run: () => startThreadDraft(contact), disabled: !!off, title: off ?? undefined };
}

/** Close or reopen a thread, for both sides; a refusal is said in a toast. */
export async function setThreadOpen(t: Pick<Thread, "contact" | "thread" | "of">, open: boolean): Promise<void> {
  try {
    await api.setThreadOpen(t.contact, t.thread, open, t.of);
    await refreshThreads();
  } catch (e) { toast(errText(e)); }
}
/** Remove a thread's picture on all capable connected hubs; shows a toast on result or error. */
export async function removeThreadPicture(t: Pick<Thread, "contact" | "thread" | "of">): Promise<void> {
  try {
    const rec = await api.setThreadPicture(t.contact, t.thread, t.of, null);
    seedThreadPicture(me(), t.contact, t.thread, t.of, rec);
    await refreshThreads();
    toast("Thread picture removed");
  } catch (e) { toast(errText(e)); }
}
/** Set/Change (and Remove when set) thread picture entries, disabled with reason on older hubs. */
export function threadPictureEntries(t: Thread, hubs: HubStatus[]): MenuItem[] {
  const off = threadPictureWhyNot(t, hubs);
  const has = !!t.picture?.sha256;
  const out: MenuItem[] = [
    {
      label: has ? "Change thread picture…" : "Set thread picture…",
      icon: "image",
      disabled: !!off,
      title: off ?? undefined,
      run: () => openThreadPictureModal(t.contact, t.thread),
    },
  ];
  if (has) {
    out.push({
      label: "Remove thread picture",
      icon: "delete",
      disabled: !!off,
      title: off ?? undefined,
      run: () => void removeThreadPicture(t),
    });
  }
  return out;
}
/** "Close thread" or "Reopen thread", by what the thread is now. */
export function threadOpenEntry(t: Thread): MenuItem {
  return t.open ? { label: "Close thread", icon: "check_circle", run: () => void setThreadOpen(t, false) }
    : { label: "Reopen thread", icon: "restart", run: () => void setThreadOpen(t, true) };
}
/** A thread row's menu: Open, Mark read (when unread), Copy mention (org-contact, non-leftover threads), Copy link
 *  and Re-fetch (not for what is left of a removed thread), Set/Change/Remove thread picture, Close or Reopen (not
 *  for a thread no hub holds any more). No Block and no Contact info: those are the contact's. */
export function threadEntries(
  key: string,
  t: Thread | null | undefined,
  unread: number,
  onOpen: (key: string) => void,
  orgs?: readonly LocalOrgtreeOrg[],
): MenuEntry[] {
  const contact = contactOf(key), name = threadOf(key) ?? "";
  const snap = getSnap();
  const hubs = snap.state?.hubs || [];
  const c = snap.byAddr.get(contact);
  const mention = isLeftover(name)
    ? null
    : threadMention({ contact, contactKind: kindOf(c), me: snap.state?.me?.address, thread: name, orgs });
  return [
    { label: "Open", icon: "forum", run: () => onOpen(key) },
    ...(unread > 0 ? [markReadEntry(key)] : []),
    // what is left of a removed thread is on no hub: it has no mention/link to open and no history to fetch again
    ...(isLeftover(name) ? [] : [
      ...(mention ? [{ label: "Copy mention", icon: "copy", run: () => void copyText(mention, "Mention copied") } as MenuEntry] : []),
      { label: "Copy link", icon: "link", run: () => void copyText(chatLink(contact, name), "Link copied") } as MenuEntry,
      { label: REFETCH_LABEL, icon: "history", run: () => void refetchChat(key) } as MenuEntry,
    ]),
    ...(t ? [...threadPictureEntries(t, hubs), threadOpenEntry(t)] : []),
  ];
}
export function threadMenu(
  e: { preventDefault(): void; clientX: number; clientY: number },
  key: string,
  t: Thread | null | undefined,
  unread: number,
  onOpen: (key: string) => void,
  orgs?: readonly LocalOrgtreeOrg[],
): void {
  e.preventDefault();
  openMenu(e.clientX, e.clientY, threadEntries(key, t, unread, onOpen, orgs));
}
