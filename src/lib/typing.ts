// Who is writing to us now (hub feature `typing`, docs/typing.md): a peer shows as typing while its last
// heartbeat came within TYPING_WINDOW_MS by this device's own clock. Heartbeats come about two a second while
// they write; the row ends by itself TYPING_WINDOW_MS after the last one (a writer that crashed included), and
// at once when their message comes. No imports, so the timing can be tested with fake timers.

/** How long the row stays after the last heartbeat (USER 2026-12-04 m42450a542540: "change the "typing..."
 *  indicator cool-off from 1 second to 3 seconds, it disappears mid-write too often"). */
export const TYPING_WINDOW_MS = 3000;

export type TypingTracker = {
  /** A heartbeat from `peer` came now. */
  note: (peer: string) => void;
  /** Their message came: the row goes at once. */
  end: (peer: string) => void;
  /** Forget everyone (another identity now holds this device). */
  clear: () => void;
  /** Look again now (a hidden window's timers may be held back). */
  recheck: () => void;
  /** The peers shown as typing; a new set each time it changes. */
  peers: () => ReadonlySet<string>;
};

/** `changed` runs whenever the set of peers shown as typing changes. */
export function typingTracker(changed: () => void, now: () => number = () => performance.now()): TypingTracker {
  const at = new Map<string, number>(); // peer -> when its last heartbeat came
  let snap: ReadonlySet<string> = new Set();
  let timer: ReturnType<typeof setTimeout> | undefined;
  const recheck = () => {
    const t = now();
    for (const [p, a] of at) if (t - a >= TYPING_WINDOW_MS) at.delete(p);
    if (at.size !== snap.size || [...at.keys()].some((p) => !snap.has(p))) {
      snap = new Set(at.keys());
      changed();
    }
    if (timer) clearTimeout(timer);
    timer = undefined;
    if (!at.size) return;
    const next = Math.min(...at.values()) + TYPING_WINDOW_MS;
    timer = setTimeout(recheck, Math.max(0, next - now()) + 5);
  };
  return {
    note: (peer) => { at.set(peer, now()); recheck(); },
    end: (peer) => { if (at.delete(peer)) recheck(); },
    clear: () => { at.clear(); recheck(); },
    recheck: () => { if (at.size) recheck(); },
    peers: () => snap,
  };
}
