// Shared Message Info delivery-hub resolution, disambiguation, verification,
// completeness, partial-unsend, and receipt-semantics checks
// (multi-hub-routing-r4.md §7 & §10). Pure checks, no DOM:
//   node --test tools/message-info-routes.test.ts
import { test } from "node:test";
import assert from "node:assert/strict";
import type { DeliveryRoute, HubStatus, Message, MessageDelivery } from "../src/api.ts";
import {
  DELIVERED_PERSON_NOTE,
  DELIVERY_EXPLAIN_NOTE,
  NO_HUB_ACCEPTED,
  ROUTES_INCOMPLETE,
  deliveredStepNote,
  formatRouteTitle,
  outcomeLabel,
  resolveMessageDelivery,
  sanitizeRouteName,
  sentStepView,
  shortHubId,
  verificationLabel,
} from "../src/lib/messageInfo.ts";

const HA = "95ab826a-1406-46a2-b5be-dfb138ae3d98";
const HB = "95ab826a-9999-46a2-b5be-dfb138ae3d99";
const HC = "3e7a9b10-55aa-4c1d-8b2e-fedcba987654";

function hub(url: string, name: string, hub_id: string | null = null, state: HubStatus["state"] = "connected"): HubStatus {
  return {
    url,
    name,
    state,
    error: null,
    retry_at_ms: null,
    max_attachment_bytes: 10_000_000,
    features: ["v2"],
    hub_id,
  };
}

function msg(patch: Partial<Message> = {}): Message {
  return {
    id: "m1",
    peer: "maya.111111",
    outgoing: true,
    hub: null,
    hubs: [],
    body: "hello",
    kind: null,
    reply_to: null,
    sent_at: "2026-12-20T10:00:00.000Z",
    received_at: null,
    created_at: "2026-12-20T10:00:00.000Z",
    state: "queued",
    fetched_at: null,
    delivered_at: null,
    read_at: null,
    error: null,
    seen: false,
    attachments: [],
    ...patch,
  };
}

function route(patch: Partial<DeliveryRoute> & Pick<DeliveryRoute, "key" | "name">): DeliveryRoute {
  return {
    hub_id: patch.key.startsWith("local:") || patch.key.startsWith("suspended:") ? null : patch.key,
    accepted_at: "2026-12-20T10:00:05.000Z",
    verification: "verified",
    direct: true,
    historical: false,
    outcome: null,
    ...patch,
  };
}

test("pending and failed outgoing messages never list proposed or failed hubs", () => {
  const hubs = [hub("https://a.invalid", "Public", HA)];
  const emptyDelivery: MessageDelivery = { routes: [], complete: false, legacy: false, partial_unsend: false };
  for (const state of ["queued", "sending", "failed"] as const) {
    const mCore = msg({ state, hub: "https://a.invalid", delivery: emptyDelivery });
    const dCore = resolveMessageDelivery(mCore, hubs);
    assert.deepEqual(dCore.routes, []);
    assert.equal(dCore.complete, false);
    const step = sentStepView(mCore, dCore);
    assert.equal(step.at, null, `${state}: core empty delivery has no sent timestamp`);
    assert.equal(step.label.split(":")[0], "Sent");

    const mLegacy = msg({ state, hub: "https://a.invalid", hubs: [] });
    const dLegacy = resolveMessageDelivery(mLegacy, hubs);
    assert.deepEqual(dLegacy.routes, [], `${state}: legacy fallback omits unaccepted outgoing hub`);
    assert.equal(dLegacy.legacy, true);
    assert.equal(dLegacy.complete, false);
  }
  assert.equal(NO_HUB_ACCEPTED, "No hub has accepted this message yet");
  assert.equal(ROUTES_INCOMPLETE, "Other routes may still be missing");
});

test("subset-connected device keeps reported label and never binds unverified claim to local hub name", () => {
  // This device has a local hub claiming HC named "Local Secret", while an unverified
  // carried fact claims HC with public name "Office Public". Unverified claims MUST NOT
  // borrow the local configured name until locally verified or directly observed.
  const hubs = [
    hub("https://public.invalid", "My Public", HA),
    hub("https://local.invalid", "Local Secret", HC),
  ];
  const m = msg({
    outgoing: false,
    state: "received",
    delivery: {
      routes: [
        route({ key: HA, name: "Public Default", verification: "verified", direct: true, accepted_at: "2026-12-20T10:00:01.000Z" }),
        route({ key: HC, name: "Office Public", verification: "reported", direct: false, accepted_at: "2026-12-20T10:00:02.000Z" }),
      ],
      complete: true,
      legacy: false,
      partial_unsend: false,
    },
  });
  const d = resolveMessageDelivery(m, hubs);
  assert.equal(d.complete, true);
  assert.equal(d.routes.length, 2);
  assert.equal(d.routes[0]!.name, "My Public", "direct verified route uses live local configured name");
  assert.equal(d.routes[1]!.name, "Office Public", "unverified reported route keeps recorded public name");
  assert.deepEqual(verificationLabel(d.routes[0]!.verification), { text: "Verified", tone: "ok" });
  assert.deepEqual(verificationLabel(d.routes[1]!.verification), { text: "Reported by sender", tone: "warn" });
});

test("suspended hub keeps retained historical label and refuses local alias name takeover", () => {
  const hubs = [hub("https://a.invalid", "Renamed Local", HA)];
  const m = msg({
    delivery: {
      routes: [
        route({
          key: `suspended:${HA}:0123456789abcdef`,
          hub_id: HA,
          name: "Recorded Public",
          verification: "suspended",
          direct: true,
          historical: false,
        }),
      ],
      complete: false,
      legacy: false,
      partial_unsend: false,
    },
  });
  const d = resolveMessageDelivery(m, hubs);
  assert.equal(d.complete, false);
  assert.equal(d.routes[0]!.name, "Recorded Public");
  assert.deepEqual(verificationLabel(d.routes[0]!.verification), {
    text: "Verification suspended",
    tone: "bad",
  });
});

test("equal hub names disambiguate with shortest unique hex prefix (8 -> 12 on collision)", () => {
  // HA and HB deliberately share the first 8 hex digits ("95ab826a"), forcing 12-char disambiguation.
  const hubs = [
    hub("https://a.invalid", "Office", HA),
    hub("https://b.invalid", "Office", HB),
    hub("https://c.invalid", "Public", HC),
  ];
  const m = msg({
    state: "sent",
    delivery: {
      routes: [
        route({ key: HA, name: "Office", accepted_at: "2026-12-20T10:00:01.000Z" }),
        route({ key: HB, name: "Office", accepted_at: "2026-12-20T10:00:02.000Z" }),
        route({ key: HC, name: "Public", accepted_at: "2026-12-20T10:00:03.000Z" }),
      ],
      complete: true,
      legacy: false,
      partial_unsend: false,
    },
  });
  const d = resolveMessageDelivery(m, hubs);
  assert.equal(d.routes[0]!.shortId, "95ab826a1406", "prefix grows to 12 hex digits on 8-char collision");
  assert.equal(d.routes[1]!.shortId, "95ab826a9999");
  assert.equal(d.routes[2]!.shortId, null, "unique hub name needs no disambiguator");
  assert.equal(formatRouteTitle(d.routes[0]!), "Office (95ab826a1406)");
  assert.equal(formatRouteTitle(d.routes[2]!), "Public");

  // Single route on one of two locally configured same-named hubs is still disambiguated.
  const singleSameName = msg({
    state: "sent",
    delivery: {
      routes: [route({ key: HA, name: "Office", accepted_at: "2026-12-20T10:00:01.000Z" })],
      complete: true,
      legacy: false,
      partial_unsend: false,
    },
  });
  const ds = resolveMessageDelivery(singleSameName, hubs);
  assert.equal(ds.routes[0]!.shortId, "95ab826a1406");
  assert.equal(sentStepView(singleSameName, ds).label, "Sent: Office (95ab826a1406) accepted it");
});

test("partial unsend labels match approved §7.4 copy", () => {
  assert.deepEqual(outcomeLabel("cancelled"), { text: "Unsent here", detail: null, tone: "dim" });
  assert.deepEqual(outcomeLabel("present"), { text: "Still present", detail: null, tone: "ok" });
  assert.deepEqual(outcomeLabel("pending"), { text: "Cancellation pending", detail: null, tone: "warn" });
  assert.deepEqual(outcomeLabel("refused"), { text: "Still present", detail: "Unsend refused", tone: "warn" });
});

test("approved account-level receipt copy replaces 'On their device'", () => {
  assert.equal(deliveredStepNote(false, false), "Acknowledged by their account");
  assert.equal(deliveredStepNote(false, false), DELIVERED_PERSON_NOTE);
  assert.equal(deliveredStepNote(true, false), "In its org mailbox");
  assert.equal(deliveredStepNote(false, true), "Delivered to the agent");
  assert.match(DELIVERY_EXPLAIN_NOTE, /Each named hub accepted/);
  assert.match(DELIVERY_EXPLAIN_NOTE, /not which device/);
});

test("name sanitization strips control/bidi chars, rejects URLs, and bounds length", () => {
  assert.equal(sanitizeRouteName("  Office\u202E\n\tHub "), "OfficeHub");
  assert.equal(sanitizeRouteName("https://evil.invalid/hub"), "Unnamed hub");
  assert.equal(sanitizeRouteName("   "), "Unnamed hub");
  assert.equal(sanitizeRouteName("a".repeat(200)).length, 128);
});

test("legacy fallback deduplicates hub_id aliases and never fabricates second-hub timestamps", () => {
  const hubs = [
    hub("https://a-lan.invalid", "Office", HA),
    hub("https://a-wan.invalid", "Office", HA),
    hub("https://b.invalid", "Public", null),
  ];
  const m = msg({
    outgoing: false,
    state: "received",
    hub: "https://a-lan.invalid",
    hubs: ["https://a-lan.invalid", "https://a-wan.invalid", "https://b.invalid"],
    received_at: "2026-12-20T10:00:05.000Z",
  });
  const d = resolveMessageDelivery(m, hubs);
  assert.equal(d.legacy, true);
  assert.equal(d.complete, false);
  assert.equal(d.routes.length, 2, "two aliases sharing HA collapse into one route");
  assert.equal(d.routes[0]!.name, "Office");
  assert.equal(d.routes[0]!.acceptedAt, "2026-12-20T10:00:05.000Z");
  assert.equal(d.routes[1]!.name, "Public");
  assert.equal(d.routes[1]!.acceptedAt, null, "sibling legacy hub has no fabricated timestamp");
  assert.ok(d.routes[1]!.key.startsWith("local:"), "pre-UUID hub uses opaque local key, never raw URL");
  assert.ok(!d.routes[1]!.key.includes("b.invalid"));
  assert.equal(shortHubId(d.routes[1]!.key, [HA, d.routes[1]!.key]).length, 8);
});

test("legacy outgoing fixture without delivery preserves 4-step Sent label and timestamp contract", () => {
  const t = "2026-10-18T10:00:00Z";
  const m = msg({
    outgoing: true,
    hub: null,
    hubs: undefined,
    state: "sent",
    sent_at: t,
    received_at: t,
    created_at: t,
  });
  const d = resolveMessageDelivery(m, []);
  const step = sentStepView(m, d);
  assert.equal(step.label.split(":")[0], "Sent");
  assert.equal(step.at, t, "preserves tools/message-info-entry.tsx legacy fixture contract");
});
