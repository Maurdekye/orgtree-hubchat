// Pure projection and copy helpers for Hubchat's shared Message Info delivery view
// (multi-hub-routing-r4.md §7 & §10). Kept DOM-free so Node tests exercise every rule.
import type { DeliveryOutcome, DeliveryVerification, HubStatus, Message } from "../api.ts";

export const NO_HUB_ACCEPTED = "No hub has accepted this message yet";
export const ROUTES_INCOMPLETE = "Other routes may still be missing";
export const DELIVERED_PERSON_NOTE = "Acknowledged by their account";
export const DELIVERY_EXPLAIN_NOTE =
  "Each named hub accepted this message. A receipt shows their account acknowledged it on at least one hub, not which device displayed it.";

export interface ResolvedDeliveryRoute {
  key: string;
  hubId: string | null;
  name: string;
  shortId: string | null;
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
  if (key.startsWith("suspended:")) {
    const parts = key.split(":");
    return ((parts[1] ?? "") + (parts[2] ?? "")).toLowerCase().replace(/[^0-9a-f]/g, "");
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

function localConfiguredNames(hubs: readonly HubStatus[]): Map<string, string> {
  // Prefer connected, then enabled, then first listed hub for a given hub_id.
  const ranked = [...hubs].sort((a, b) => {
    const score = (h: HubStatus) => (h.state === "connected" ? 0 : h.state !== "disabled" ? 1 : 2);
    return score(a) - score(b);
  });
  const byId = new Map<string, string>();
  for (const h of ranked) {
    if (!h.hub_id) continue;
    const clean = sanitizeRouteName(h.name);
    if (clean !== "Unnamed hub" && !byId.has(h.hub_id)) byId.set(h.hub_id, clean);
  }
  return byId;
}

/** Resolve deduplicated accepted hubs, names, disambiguators, verification, and completeness. */
export function resolveMessageDelivery(m: Message, hubs: readonly HubStatus[]): ResolvedMessageDelivery {
  const byHubId = localConfiguredNames(hubs);
  let rawRoutes: Omit<ResolvedDeliveryRoute, "shortId">[];
  let complete: boolean;
  let legacy: boolean;
  let partialUnsend: boolean;
  let fromCore: boolean;

  if (m.delivery) {
    fromCore = true;
    complete = m.delivery.complete;
    legacy = m.delivery.legacy;
    partialUnsend = m.delivery.partial_unsend;
    rawRoutes = m.delivery.routes.map((r) => {
      // Never bind an unverified sender-reported or suspended claim to a local hub name.
      const allowLocal =
        !!r.hub_id &&
        (r.direct || r.verification === "verified") &&
        r.verification !== "suspended";
      const liveLocal = allowLocal && r.hub_id ? byHubId.get(r.hub_id) : undefined;
      return {
        key: r.key,
        hubId: r.hub_id,
        name: sanitizeRouteName(liveLocal ?? r.name),
        acceptedAt: r.accepted_at ?? null,
        verification: r.verification,
        direct: r.direct,
        historical: r.historical,
        outcome: r.outcome ?? null,
      };
    });
  } else {
    fromCore = false;
    complete = false;
    legacy = true;
    partialUnsend = false;
    const unacceptedOutgoing =
      m.outgoing && (m.state === "queued" || m.state === "sending" || m.state === "failed");
    const hasHolders = !!(m.hubs && m.hubs.length > 0);
    const urls = hasHolders
      ? m.hubs!
      : !unacceptedOutgoing && m.hub
        ? [m.hub]
        : [];
    const grouped = new Map<
      string,
      { key: string; hubId: string | null; urls: string[]; name: string; historical: boolean }
    >();
    for (const url of urls) {
      const cfg = hubs.find((h) => h.url === url);
      const hubId = cfg?.hub_id ?? null;
      const key = hubId ?? opaqueLocalKey(url);
      const existing = grouped.get(key);
      if (existing) {
        if (!existing.urls.includes(url)) existing.urls.push(url);
        if (cfg) existing.historical = false;
      } else {
        grouped.set(key, {
          key,
          hubId,
          urls: [url],
          name: cfg?.name?.trim() ? sanitizeRouteName(cfg.name) : legacyFallbackName(url),
          historical: !cfg && !hasHolders,
        });
      }
    }
    const single = grouped.size === 1;
    const fallbackAt = m.received_at || (m.outgoing && m.state === "sent" ? m.sent_at : null);
    rawRoutes = [...grouped.values()].map((g) => ({
      key: g.key,
      hubId: g.hubId,
      name: g.name,
      acceptedAt: single || (!!m.hub && g.urls.includes(m.hub)) ? fallbackAt : null,
      verification: "legacy",
      direct: true,
      historical: g.historical,
      outcome: null,
    }));
  }

  // Disambiguate equal names across this message's routes and configured hubs.
  const keysByName = new Map<string, Set<string>>();
  const noteName = (name: string, key: string) => {
    const n = normName(name);
    let set = keysByName.get(n);
    if (!set) keysByName.set(n, (set = new Set()));
    set.add(key);
  };
  const allKeys: string[] = [];
  for (const r of rawRoutes) {
    noteName(r.name, r.key);
    allKeys.push(r.key);
  }
  for (const h of hubs) {
    const clean = sanitizeRouteName(h.name);
    if (clean === "Unnamed hub") continue;
    const k = h.hub_id ?? opaqueLocalKey(h.url);
    noteName(clean, k);
    allKeys.push(k);
  }

  const routes: ResolvedDeliveryRoute[] = rawRoutes.map((r) => {
    const collide = (keysByName.get(normName(r.name))?.size ?? 0) > 1;
    return {
      ...r,
      shortId: collide ? shortHubId(r.key, allKeys) : null,
    };
  });

  return {
    routes,
    complete,
    legacy,
    partialUnsend,
    earliestAcceptedAt: earliestTimestamp(routes),
    fromCore,
  };
}

export function formatRouteTitle(r: Pick<ResolvedDeliveryRoute, "name" | "shortId">): string {
  return r.shortId ? `${r.name} (${r.shortId})` : r.name;
}

/** Outgoing ladder step 2 ("Sent: ...") preserving the 4-step ladder contract. */
export function sentStepView(
  m: Message,
  delivery: ResolvedMessageDelivery,
): { label: string; at: string | null; note: string } {
  const { routes } = delivery;
  const legacyAt = m.received_at || (m.state === "sent" ? m.sent_at : null);
  const at =
    routes.length > 0
      ? delivery.earliestAcceptedAt || legacyAt
      : delivery.fromCore
        ? null
        : legacyAt;
  const label =
    routes.length === 0
      ? at
        ? "Sent: hub has it"
        : m.state === "failed"
          ? "Sent: not accepted by any hub"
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
