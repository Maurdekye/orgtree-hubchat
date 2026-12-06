// Pure reaction helpers (Hubchat 1.7.0, Mail hub 2.9.0 `reactions`).
import type { Contact, HubStatus, Message, Reaction } from "../api";

/** Matches `displayName` in `src/lib/peers.ts` without runtime ESM imports. */
const actorName = (c: Contact | undefined, address: string) =>
  (c && (c.org_name || c.username)) || address;

/** Curated 7-emoji quick strip (Section 4.1, Q2-A). */
export const QUICK_EMOJIS = ["👍", "❤️", "😂", "😮", "😢", "👀", "✅"] as const;

export interface ReactionPill {
  emoji: string;
  count: number;
  mine: boolean;
  earliest: string;
  actors: Reaction[];
}

export interface ReactionAttributionRow {
  emoji: string;
  by: string;
  name: string;
  at: string;
  isMe: boolean;
}

export interface ReactGateContext {
  hubs: readonly HubStatus[];
  local: boolean;
  blocked: boolean;
  lockedClosed: boolean;
  leftover: boolean;
  threadGone: boolean;
}

export interface ReactGateResult {
  ok: boolean;
  /** True when the chat & message allow reactions in principle, but the hub
   *  holding the message lacks `"reactions"` (show disabled tooltip). */
  needsHubUpdate?: boolean;
  reason?: string;
}

const cmpCode = (a: string, b: string) => (a < b ? -1 : a > b ? 1 : 0);

/** Group a message's active reactions by emoji, sorted deterministically by
 *  earliest timestamp then emoji string so pills never jump horizontally. */
export function aggregateReactions(
  reactions: readonly Reaction[] | undefined,
  me: string | null | undefined,
): ReactionPill[] {
  if (!reactions || reactions.length === 0) return [];
  const groups = new Map<string, ReactionPill>();
  for (const r of reactions) {
    let g = groups.get(r.emoji);
    if (!g) {
      g = { emoji: r.emoji, count: 0, mine: false, earliest: r.at, actors: [] };
      groups.set(r.emoji, g);
    }
    g.actors.push(r);
    g.count += 1;
    if (me && r.by === me) g.mine = true;
    if (r.at < g.earliest) g.earliest = r.at;
  }
  const list = [...groups.values()];
  for (const g of list) {
    g.actors.sort((a, b) => cmpCode(a.at, b.at) || cmpCode(a.by, b.by));
  }
  list.sort((a, b) => cmpCode(a.earliest, b.earliest) || cmpCode(a.emoji, b.emoji));
  return list;
}

/** Flat earliest-first attribution rows for MessageInfo and mobile `.sheet`. */
export function reactionAttributionRows(
  reactions: readonly Reaction[] | undefined,
  byAddr: ReadonlyMap<string, Contact>,
  me: string | null | undefined,
): ReactionAttributionRow[] {
  if (!reactions || reactions.length === 0) return [];
  const sorted = [...reactions].sort(
    (a, b) => cmpCode(a.at, b.at) || cmpCode(a.by, b.by) || cmpCode(a.emoji, b.emoji),
  );
  return sorted.map((r) => {
    const isMe = !!me && r.by === me;
    return {
      emoji: r.emoji,
      by: r.by,
      name: isMe ? "You" : actorName(byAddr.get(r.by), r.by),
      at: r.at,
      isMe,
    };
  });
}

/** Hover tooltip for a reaction pill (`"You and Bob Stone · click to remove"`). */
export function reactionTooltip(
  pill: ReactionPill,
  byAddr: ReadonlyMap<string, Contact>,
  me: string | null | undefined,
  interactive = true,
): string {
  const names: string[] = [];
  if (pill.mine) names.push("You");
  for (const a of pill.actors) {
    if (me && a.by === me) continue;
    names.push(actorName(byAddr.get(a.by), a.by));
  }
  const who =
    names.length === 0
      ? ""
      : names.length === 1
        ? names[0]
        : names.length === 2
          ? names[0] + " and " + names[1]
          : names.slice(0, -1).join(", ") + " and " + names[names.length - 1];
  if (!interactive) return who;
  return who + (pill.mine ? " · click to remove" : " · click to add");
}

/** Whether reaction controls may fire on `m` in the current chat context. */
export function canReactOn(m: Message, ctx: ReactGateContext): ReactGateResult {
  if (ctx.local) return { ok: false, reason: "Message has not been sent yet." };
  if (m.state === "queued" || m.state === "sending" || m.state === "failed") {
    return { ok: false, reason: "Wait for this message to send before reacting." };
  }
  if (ctx.blocked) return { ok: false, reason: "Blocked conversation." };
  if (ctx.lockedClosed) return { ok: false, reason: "Contact is in lockdown." };
  if (ctx.leftover || ctx.threadGone) return { ok: false, reason: "This thread is no longer on any hub." };
  if (m.hub) {
    const hub = ctx.hubs.find((h) => h.url === m.hub);
    if (hub && !hub.features.includes("reactions")) {
      return { ok: false, needsHubUpdate: true, reason: "This hub needs an update for reactions." };
    }
  } else if (ctx.hubs.length > 0 && !ctx.hubs.some((h) => h.features.includes("reactions"))) {
    return { ok: false, needsHubUpdate: true, reason: "This hub needs an update for reactions." };
  }
  return { ok: true };
}

/** Return `"remove"` if `me` already holds `emoji` on `m`, else `"add"`. */
export function nextReactionOp(
  m: Message,
  emoji: string,
  me: string | null | undefined,
): "add" | "remove" {
  if (me && m.reactions?.some((r) => r.by === me && r.emoji === emoji)) return "remove";
  return "add";
}

/** Clamp a floating reaction picker inside the viewport and below the 32 px
 *  desktop title bar (`minTop = 40`), flipping below the anchor when needed. */
export function clampPickerRect(
  anchor: { left: number; right: number; top: number; bottom: number },
  size: { width: number; height: number },
  viewport: { width: number; height: number },
  minTop = 40,
  pad = 8,
): { x: number; y: number } {
  const rawX = anchor.left + (anchor.right - anchor.left) / 2 - size.width / 2;
  const maxX = Math.max(pad, viewport.width - size.width - pad);
  const x = Math.round(Math.min(Math.max(pad, rawX), maxX));

  const above = anchor.top - size.height - 6;
  const below = anchor.bottom + 6;
  let y: number;
  if (above >= minTop) {
    y = above;
  } else if (below + size.height <= viewport.height - pad) {
    y = below;
  } else {
    y = Math.max(minTop, Math.min(below, viewport.height - size.height - pad));
  }
  return { x, y: Math.round(y) };
}
