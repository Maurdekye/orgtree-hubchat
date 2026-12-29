// Pure projection and copy helpers for Hubchat's shared Message Info delivery view
// (multi-hub-routing-r4.md §7 & §10). Kept DOM-free so Node tests exercise every rule.
import type { DeliveryOutcome, DeliveryVerification, HubStatus, Message } from "../api.ts";

export const NO_HUB_ACCEPTED = "No hub has accepted this message yet";
export const LEGACY_ROUTES_UNRECORDED = "Delivery hubs were not recorded for this older message";
export const SHORT_NOTE = "Some of their devices may not get this message: no hub they are on accepts it.";
export const OWN_SHORT_NOTE = "Some of your own devices may not show this message: they use a hub it wasn't sent through.";
export const UNREADABLE_NOTE = "Some of their devices may not get this message: a file in it could not be read on this device. Send it again to reach them.";
export const WAITING_FOR_HUB = "Waiting for this hub";
export const ROUTES_INCOMPLETE = "Other routes may still be missing";
export const DELIVERED_PERSON_NOTE = "Acknowledged by their account";
export const DELIVERY_EXPLAIN_NOTE =
  "Each named hub accepted this message. A receipt shows their account acknowledged it on at least one hub, not which device displayed it.";
/** The same while a hub still gets its copy. */
export const DELIVERY_WAITING_NOTE =
  "Hubs with a time have this message. The others get it when they can be reached. A receipt shows their account acknowledged it on at least one hub, not which device displayed it.";

/** True for an outgoing message that has not yet been accepted by any hub. */
export function isUnacceptedOutgoing(m: Pick<Message, "outgoing" | "state">): boolean {
  return m.outgoing && (m.state === "queued" || m.state === "sending" || m.state === "failed");
}

function isAcceptedOutgoingState(m: Pick<Message, "outgoing" | "state">): boolean {
  return (
    m.outgoing &&
    (m.state === "sent" || m.state === "fetched" || m.state === "delivered" || m.state === "read")
  );
}

export interface ResolvedDeliveryRoute {
  key: string;
  hubId: string | null;
  name: string;
  /** The hub's short name, for a hub you're on, unless it only repeats the name. */
  shortName: string | null;
  /** Digits of its id, only when it would look like another hub without them. */
  shortId: string | null;
  /** What tells it apart from another hub with the same name, in one line of text. */
  tag: string | null;
  acceptedAt: string | null;
  verification: DeliveryVerification;
  direct: boolean;
  historical: boolean;
  outcome: DeliveryOutcome | null;
}

export interface ResolvedMessageDelivery {
  routes: ResolvedDeliveryRoute[];
  complete: boolean;
  legacy: boolean;
  partialUnsend: boolean;
  earliestAcceptedAt: string | null;
  fromCore: boolean;
  /** Hubs that still get a copy: down now, or no answer yet. */
  waiting: string[];
  short: boolean;
  unreadable: boolean;
  ownShort: boolean;
}

const UNSAFE_NAME_CHARS = /[\u0000-\u001F\u007F-\u009F\u202A-\u202E\u2066-\u2069\u200E\u200F\u061C]/g;

/** Strip control and bidi-override characters, reject URLs, and bound length. */
export function sanitizeRouteName(raw: string | null | undefined): string {
  if (!raw) return "Unnamed hub";
  const cleaned = raw.replace(UNSAFE_NAME_CHARS, "").trim();
  if (!cleaned || cleaned.includes("://")) return "Unnamed hub";
  const bounded = Array.from(cleaned).slice(0, 128).join("").trim();
  return bounded || "Unnamed hub";
}

function legacyFallbackName(url: string): string {
  return sanitizeRouteName(url.replace(/^(?:https?|wss?):\/\//i, ""));
}

/** Stable opaque non-URL hex identifier for legacy fallback hubs lacking a hub_id. */
function opaqueLocalKey(url: string): string {
  let h1 = 0x811c9dc5;
  let h2 = 0x01000193;
  const s = "hubchat/local-hub/v1\0" + url;
  for (let i = 0; i < s.length; i++) {
    const c = s.charCodeAt(i);
    h1 = Math.imul(h1 ^ c, 0x01000193) >>> 0;
    h2 = Math.imul(h2 ^ (c + i), 0x85ebca6b) >>> 0;
  }
  return "local:" + h1.toString(16).padStart(8, "0") + h2.toString(16).padStart(8, "0");
}

function hexId(key: string): string {
  if (key.startsWith("local:")) return key.slice(6).toLowerCase().replace(/[^0-9a-f]/g, "");
  if (key.startsWith("suspended:") || key.startsWith("observed:")) {
    const parts = key.split(":");
    // Lead with the per-endpoint opaque hash so two unmerged endpoints
    // claiming the same UUID disambiguate in 8 hex chars instead of 36.
    return ((parts[2] ?? "") + (parts[1] ?? "")).toLowerCase().replace(/[^0-9a-f]/g, "");
  }
  return key.toLowerCase().replace(/-/g, "").replace(/[^0-9a-f]/g, "");
}

/** Short stable identifier matching Hubchat's hub-ID prefix rule (8 hex chars, growing by 4 on collision). */
export function shortHubId(key: string, allKeys: readonly string[]): string {
  const own = hexId(key);
  if (!own) return key.slice(0, 8);
  const others = [...new Set(allKeys.map(hexId))].filter((h) => h && h !== own);
  for (let n = 8; n < own.length; n += 4) {
    const p = own.slice(0, n);
    if (!others.some((o) => o.startsWith(p))) return p;
  }
  return own.slice(0, Math.max(8, own.length));
}

export function verificationLabel(
  v: DeliveryVerification,
): { text: string; tone: "ok" | "warn" | "bad" } | null {
  switch (v) {
    case "verified":
      return { text: "Verified", tone: "ok" };
    case "reported":
      return { text: "Reported by sender", tone: "warn" };
    case "suspended":
      return { text: "Verification suspended", tone: "bad" };
    case "observed":
    case "legacy":
      return null;
  }
}

export function outcomeLabel(
  o: DeliveryOutcome,
): { text: string; detail: string | null; tone: "ok" | "warn" | "dim" } {
  switch (o) {
    case "cancelled":
      return { text: "Unsent here", detail: null, tone: "dim" };
    case "present":
      return { text: "Still present", detail: null, tone: "ok" };
    case "pending":
      return { text: "Cancellation pending", detail: null, tone: "warn" };
    case "refused":
      return { text: "Still present", detail: "Unsend refused", tone: "warn" };
  }
}

function normName(name: string): string {
  return name.trim().toLowerCase();
}

function earliestTimestamp(routes: readonly { acceptedAt: string | null }[]): string | null {
  let best: string | null = null;
  for (const r of routes) {
    if (!r.acceptedAt) continue;
    if (best === null || r.acceptedAt < best) best = r.acceptedAt;
  }
  return best;
}

/** Resolve deduplicated accepted hubs, names, disambiguators, verification, and completeness. */
export function resolveMessageDelivery(m: Message, hubs: readonly HubStatus[]): ResolvedMessageDelivery {
  let rawRoutes: (Omit<ResolvedDeliveryRoute, "shortName" | "shortId" | "tag"> & { slug: string | null })[];
  let complete: boolean;
  let legacy: boolean;
  let partialUnsend: boolean;
  let fromCore: boolean;

  if (m.delivery) {
    fromCore = true;
    complete = m.delivery.complete;
    legacy = m.delivery.legacy;
    partialUnsend = m.delivery.partial_unsend;
    // Preserve the core projection's selected alias/name: only core holds
    // verified local endpoint continuity (`route_endpoints`/`route_trust`).
    rawRoutes = m.delivery.routes.map((r) => ({
      key: r.key,
      hubId: r.hub_id,
      name: sanitizeRouteName(r.name),
      acceptedAt: r.accepted_at ?? null,
      verification: r.verification,
      direct: r.direct,
      historical: r.historical,
      outcome: r.outcome ?? null,
      slug: (r.hub_id && (r.direct || r.key === r.hub_id) && hubs.find((h) => h.hub_id === r.hub_id)?.slug) || null,
    }));
  } else {
    fromCore = false;
    complete = false;
    legacy = true;
    partialUnsend = false;
    const unacceptedOutgoing = isUnacceptedOutgoing(m);
    const hasHolders = !!(m.hubs && m.hubs.length > 0);
    const urls = hasHolders
      ? m.hubs!
      : !unacceptedOutgoing && m.hub
        ? [m.hub]
        : [];
    // Without core endpoint-continuity proof, never merge distinct URLs by
    // self-asserted `HubStatus.hub_id`; deduplicate only exact URL strings.
    const seen = new Set<string>();
    const entries: { key: string; url: string; name: string; historical: boolean; slug: string | null }[] = [];
    for (const url of urls) {
      if (!url || seen.has(url)) continue;
      seen.add(url);
      const cfg = hubs.find((h) => h.url === url);
      entries.push({
        key: opaqueLocalKey(url),
        url,
        name: cfg?.name?.trim() ? sanitizeRouteName(cfg.name) : legacyFallbackName(url),
        historical: !cfg && !hasHolders,
        slug: cfg?.slug || null,
      });
    }
    const single = entries.length === 1;
    const fallbackAt =
      m.received_at || (isAcceptedOutgoingState(m) ? m.sent_at : null);
    rawRoutes = entries.map((g) => ({
      key: g.key,
      hubId: null,
      name: g.name,
      acceptedAt: single || m.hub === g.url ? fallbackAt : null,
      verification: "legacy",
      direct: true,
      historical: g.historical,
      outcome: null,
      slug: g.slug,
    }));
  }

  // Disambiguate equal names across this message's routes and configured hubs
  // without spuriously flagging an unmerged per-URL route against its own hub.
  const routeCountByName = new Map<string, number>();
  const allKeys: string[] = [];
  for (const r of rawRoutes) {
    const n = normName(r.name);
    routeCountByName.set(n, (routeCountByName.get(n) ?? 0) + 1);
    allKeys.push(r.key);
  }
  const hubsByName = new Map<string, HubStatus[]>();
  for (const h of hubs) {
    const clean = sanitizeRouteName(h.name);
    if (clean === "Unnamed hub") continue;
    const n = normName(clean);
    let list = hubsByName.get(n);
    if (!list) hubsByName.set(n, (list = []));
    list.push(h);
    if (h.hub_id) allKeys.push(h.hub_id);
    allKeys.push(opaqueLocalKey(h.url));
  }

  const routes: ResolvedDeliveryRoute[] = rawRoutes.map(({ slug, ...r }) => {
    const n = normName(r.name);
    const routeCount = routeCountByName.get(n) ?? 0;
    const matchingHubs = hubsByName.get(n) ?? [];
    const canonicalUuidKey = !!r.hubId && r.key === r.hubId;
    const collide =
      routeCount > 1 ||
      (canonicalUuidKey
        ? matchingHubs.some((h) => h.hub_id !== r.hubId)
        : matchingHubs.length > 1 ||
          (matchingHubs.length === 1 && (!r.direct || r.historical)));
    const shortName = slug && normName(slug) !== n ? slug : null;
    // the short name tells it apart, unless another hub has both names
    const same = collide && !(slug
      && rawRoutes.every((o) => o.key === r.key || normName(o.name) !== n || o.slug !== slug)
      && matchingHubs.every((h) => h.hub_id === r.hubId || h.slug !== slug));
    const shortId = same ? shortHubId(r.key, allKeys) : null;
    return { ...r, shortName, shortId, tag: shortId ?? (collide ? shortName : null) };
  });

  return {
    routes,
    complete,
    legacy,
    partialUnsend,
    earliestAcceptedAt: earliestTimestamp(routes),
    fromCore,
    waiting: (m.delivery?.waiting ?? []).map(sanitizeRouteName),
    short: !!m.delivery?.short,
    unreadable: !!m.delivery?.unreadable,
    ownShort: !!m.delivery?.own_short,
  };
}

export function formatRouteTitle(r: Pick<ResolvedDeliveryRoute, "name" | "tag">): string {
  return r.tag ? `${r.name} (${r.tag})` : r.name;
}

/** Empty-state and incompleteness copy for the shared "Sent through" section.
 *  Keeps never-accepted outgoing messages distinct from historical records whose
 *  hub list is incomplete or unrecorded. */
export function deliverySectionState(
  m: Pick<Message, "outgoing" | "state">,
  delivery: Pick<ResolvedMessageDelivery, "routes" | "complete" | "legacy">,
): { emptyText: string | null; incompleteText: string | null } {
  if (delivery.routes.length === 0) {
    if (isUnacceptedOutgoing(m) || !delivery.legacy) {
      return { emptyText: NO_HUB_ACCEPTED, incompleteText: null };
    }
    return {
      emptyText: LEGACY_ROUTES_UNRECORDED,
      incompleteText: ROUTES_INCOMPLETE + " (older message history)",
    };
  }
  // An ordinary message has no signed hub list to be missing entries from:
  // the hubs that brought it are the whole story, so no warning.
  // Nor for one hub alone: most messages take one, and its sender may just not have closed the list yet.
  if (!delivery.complete && !delivery.legacy && delivery.routes.length > 1) {
    return { emptyText: null, incompleteText: ROUTES_INCOMPLETE };
  }
  return { emptyText: null, incompleteText: null };
}

/** Outgoing ladder step 2 ("Sent: ...") preserving the 4-step ladder contract. */
export function sentStepView(
  m: Message,
  delivery: ResolvedMessageDelivery,
): { label: string; at: string | null; note: string } {
  const { routes } = delivery;
  const unaccepted = isUnacceptedOutgoing(m);
  const acceptedState = isAcceptedOutgoingState(m);
  const legacyAt = acceptedState ? m.received_at || m.sent_at || null : m.received_at || null;
  const at =
    routes.length > 0
      ? delivery.earliestAcceptedAt || legacyAt
      : !unaccepted && delivery.legacy && acceptedState
        ? legacyAt
        : null;
  const label =
    routes.length === 0
      ? unaccepted
        ? m.state === "failed"
          ? "Sent: not accepted by any hub"
          : "Sent: waiting for a hub"
        : delivery.legacy && acceptedState
          ? "Sent: hub has it"
          : "Sent: waiting for a hub"
      : routes.length === 1
        ? "Sent: " + formatRouteTitle(routes[0]) + " accepted it"
        : "Sent: accepted by " + routes.length + " hubs";
  const note =
    routes.length > 1
      ? "Hub clocks: each accepted hub is listed below"
      : "Hub clock: orders the conversation";
  return { label, at, note };
}

/** Account-level delivery note for outgoing ladder step 3 (multi-hub-routing-r4.md §7.5). */
export function deliveredStepNote(org: boolean, agent: boolean): string {
  return org ? "In its org mailbox" : agent ? "Delivered to the agent" : DELIVERED_PERSON_NOTE;
}
