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
  /** Contact's priority hub URL (`route?.pinned`), or null/undefined for Automatic. */
  pinnedHub?: string | null;
  local: boolean;
  blocked: boolean;
  lockedClosed: boolean;
  leftover: boolean;
  threadGone: boolean;
}

export interface ReactGateResult {
  ok: boolean;
  /** True when the chat & message allow reactions in principle, but the target
   *  hub(s) cannot carry them right now (show disabled control with reason tooltip). */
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

const hubLabel = (hub: HubStatus | undefined, url: string) =>
  (hub?.name && hub.name.trim()) || url.replace(/^https?:\/\//, "") || "This hub";

/** True when `version` parses as Mail hub >= 2.9.0 (ignores leading `v` and prerelease suffix). */
export function isHubVersionAtLeast290(version: string | null | undefined): boolean {
  if (!version) return false;
  const m = /^v?(\d+)\.(\d+)(?:\.(\d+))?/.exec(version.trim());
  if (!m) return false;
  const major = Number(m[1]);
  const minor = Number(m[2]);
  return major > 2 || (major === 2 && minor >= 9);
}

interface HubEval {
  ok: boolean;
  /** Priority when all candidate hubs are ineligible: connecting (0) < connected (1) < offline (2) < disabled (3). */
  rank: number;
  reason?: string;
}

function evaluateHubForReactions(hub: HubStatus | undefined, url: string): HubEval {
  const label = hubLabel(hub, url);
  if (!hub) {
    return { ok: false, rank: 2, reason: `${label} is offline.` };
  }
  if (hub.state === "disabled") {
    return { ok: false, rank: 3, reason: `${label} is disabled.` };
  }
  if (hub.state === "connected") {
    if (hub.features.includes("reactions")) {
      return { ok: true, rank: 0 };
    }
    const reason = isHubVersionAtLeast290(hub.version)
      ? `Update Hubchat to react on ${label}.`
      : `${label} needs an update for reactions.`;
    return { ok: false, rank: 1, reason };
  }
  if (hub.state === "connecting") {
    if (hub.features.includes("reactions") || hub.supports_reactions_cached === true) {
      return { ok: true, rank: 0 };
    }
    return { ok: false, rank: 0, reason: `Connecting to ${label}…` };
  }
  if (
    hub.state === "disconnected" &&
    (hub.features.includes("reactions") || hub.supports_reactions_cached === true)
  ) {
    return { ok: true, rank: 0 };
  }
  return { ok: false, rank: 2, reason: `${label} is offline.` };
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

  const hasAuthHubs = Array.isArray(m.hubs);
  const msgHubs = hasAuthHubs ? m.hubs! : m.hub ? [m.hub] : [];
  const byUrl = new Map<string, HubStatus>();
  for (const h of ctx.hubs) byUrl.set(h.url, h);

  if (ctx.pinnedHub) {
    const pin = ctx.pinnedHub;
    if (!msgHubs.includes(pin)) {
      // another hub with multi-hub delivery brought it, and takes the reaction
      const others = msgHubs.map((u) => byUrl.get(u)).filter((h) => h?.features.includes("message_copies_v1"));
      const evs = others.map((h) => evaluateHubForReactions(h, h!.url));
      if (evs.some((e) => e.ok)) return { ok: true };
      if (evs.length) return { ok: false, needsHubUpdate: true, reason: evs[0].reason };
      const label = hubLabel(byUrl.get(pin), pin);
      return { ok: false, needsHubUpdate: true, reason: `This message isn't on ${label}.` };
    }
    const ev = evaluateHubForReactions(byUrl.get(pin), pin);
    return ev.ok ? { ok: true } : { ok: false, needsHubUpdate: true, reason: ev.reason };
  }

  if (hasAuthHubs && msgHubs.length === 0) {
    return { ok: false, needsHubUpdate: true, reason: "This message isn't on any hub." };
  }

  const candidates = msgHubs.length > 0 ? msgHubs : ctx.hubs.map((h) => h.url);
  if (candidates.length === 0) return { ok: true };

  let bestFail: HubEval | null = null;
  for (const url of candidates) {
    const ev = evaluateHubForReactions(byUrl.get(url), url);
    if (ev.ok) return { ok: true };
    if (!bestFail || ev.rank < bestFail.rank) bestFail = ev;
  }
  return { ok: false, needsHubUpdate: true, reason: bestFail?.reason };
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
