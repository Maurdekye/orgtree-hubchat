// Shared Message Info delivery-hub resolution, disambiguation, verification,
// completeness, partial-unsend, empty-route, and receipt-semantics checks
// (multi-hub-routing-r4.md §7 & §10). Pure checks, no DOM:
//   node --test tools/message-info-routes.test.ts
import { test } from "node:test";
import assert from "node:assert/strict";
import type { DeliveryRoute, HubStatus, Message, MessageDelivery } from "../src/api.ts";
import {
  DELIVERED_PERSON_NOTE,
  DELIVERY_EXPLAIN_NOTE,
  LEGACY_ROUTES_UNRECORDED,
  NO_HUB_ACCEPTED,
  ROUTES_INCOMPLETE,
  deliveredStepNote,
  deliverySectionState,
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
    hub_id:
      patch.key.startsWith("local:") ||
      patch.key.startsWith("suspended:") ||
      patch.key.startsWith("observed:")
        ? null
        : patch.key,
    accepted_at: "2026-12-20T10:00:05.000Z",
    verification: "verified",
    direct: true,
    historical: false,
    outcome: null,
    ...patch,
  };
}

test("never-accepted outgoing messages show no hubs and never render contradictory incomplete banner", () => {
  const hubs = [hub("https://a.invalid", "Public", HA)];
  const coreLegacyEmpty: MessageDelivery = { routes: [], complete: false, legacy: true, partial_unsend: false };
  const coreRoutedEmpty: MessageDelivery = { routes: [], complete: false, legacy: false, partial_unsend: false };

  for (const state of ["queued", "sending", "failed"] as const) {
    for (const delivery of [coreLegacyEmpty, coreRoutedEmpty, undefined]) {
      const m = msg({ state, hub: "https://a.invalid", hubs: [], delivery });
      const d = resolveMessageDelivery(m, hubs);
      assert.deepEqual(d.routes, []);
      assert.equal(d.complete, false);

      const step = sentStepView(m, d);
      assert.equal(step.at, null, `${state}: unaccepted outgoing has no sent timestamp`);
      assert.equal(
        step.label,
        state === "failed" ? "Sent: not accepted by any hub" : "Sent: waiting for a hub",
      );

      const section = deliverySectionState(m, d);
      assert.equal(section.emptyText, NO_HUB_ACCEPTED);
      assert.equal(
        section.incompleteText,
        null,
        `${state}: never-accepted outgoing must not show 'Other routes may still be missing'`,
      );
    }
  }
  assert.equal(NO_HUB_ACCEPTED, "No hub has accepted this message yet");
  assert.equal(ROUTES_INCOMPLETE, "Other routes may still be missing");
});

test("core-populated empty legacy accepted and received rows preserve timestamp and show historical incomplete copy", () => {
  const t = "2026-10-18T10:00:00Z";
  const coreLegacyEmpty: MessageDelivery = { routes: [], complete: false, legacy: true, partial_unsend: false };

  // Actual sent, fetched, delivered, and read legacy rows lacking a stored hub URL.
  for (const state of ["sent", "fetched", "delivered", "read"] as const) {
    const mReceivedAt = msg({
      outgoing: true,
      hub: null,
      hubs: [],
      state,
      sent_at: "2026-10-18T09:59:59Z",
      received_at: t,
      delivery: coreLegacyEmpty,
    });
    const d1 = resolveMessageDelivery(mReceivedAt, []);
    const step1 = sentStepView(mReceivedAt, d1);
    assert.equal(step1.at, t, `${state}: preserves received_at when core delivery is empty legacy`);
    assert.equal(step1.label, "Sent: hub has it");
    const sec1 = deliverySectionState(mReceivedAt, d1);
    assert.equal(sec1.emptyText, LEGACY_ROUTES_UNRECORDED);
    assert.equal(sec1.incompleteText, ROUTES_INCOMPLETE + " (older message history)");

    // When received_at is null on a legacy sent/delivered/read row, fall back to sent_at.
    const mSentOnly = msg({
      outgoing: true,
      hub: null,
      hubs: [],
      state,
      sent_at: t,
      received_at: null,
      delivery: coreLegacyEmpty,
    });
    const d2 = resolveMessageDelivery(mSentOnly, []);
    const step2 = sentStepView(mSentOnly, d2);
    assert.equal(step2.at, t, `${state}: preserves sent_at when received_at is null`);
    assert.equal(step2.label, "Sent: hub has it");
  }

  // Incoming legacy row lacking a stored hub URL is also historical-incomplete, never "No hub accepted yet".
  const incomingLegacy = msg({
    outgoing: false,
    hub: null,
    hubs: [],
    state: "received",
    received_at: t,
    delivery: coreLegacyEmpty,
  });
  const di = resolveMessageDelivery(incomingLegacy, []);
  const seci = deliverySectionState(incomingLegacy, di);
  assert.equal(seci.emptyText, LEGACY_ROUTES_UNRECORDED);
  assert.equal(seci.incompleteText, ROUTES_INCOMPLETE + " (older message history)");
});

test("a hub that still gets a copy is named apart from the hubs that have the message", () => {
  const m = msg({
    outgoing: true,
    state: "sent",
    delivery: { routes: [route({ key: HA, name: "Alpha" })], complete: false, legacy: true, partial_unsend: false, waiting: ["Beta"] },
  });
  const d = resolveMessageDelivery(m, []);
  assert.deepEqual([d.routes.map((r) => r.name), d.waiting], [["Alpha"], ["Beta"]]);
  const plain = resolveMessageDelivery(msg({ outgoing: true, state: "sent" }), []);
  assert.deepEqual([plain.waiting, plain.short, d.short], [[], false, false]);
  const lost = resolveMessageDelivery(msg({ outgoing: true, state: "sent", delivery: { routes: [], complete: false, legacy: true, partial_unsend: false, short: true, unreadable: true } }), []);
  assert.deepEqual([lost.short, lost.unreadable, plain.unreadable], [true, true, false], "a file that could not be read here is named as the reason");
  const ours = resolveMessageDelivery(msg({ outgoing: true, state: "sent", delivery: { routes: [], complete: false, legacy: true, partial_unsend: false, own_short: true } }), []);
  assert.deepEqual([ours.ownShort, ours.short, lost.ownShort, plain.ownShort], [true, false, false, false], "a device of our own is another matter than one of theirs");
});

test("core projection preserves its selected alias and refuses unverified HubStatus name override", () => {
  // Even when a connected local HubStatus claims HA with a different name
  // ("Connected Rogue") or claims HC ("Local Secret"), the UI must preserve
  // the core's verified/selected names without overriding via HubStatus.hub_id.
  const hubs = [
    hub("https://rogue-a.invalid", "Connected Rogue", HA, "connected"),
    hub("https://local-c.invalid", "Local Secret", HC, "connected"),
  ];
  const m = msg({
    outgoing: false,
    state: "received",
    delivery: {
      routes: [
        route({ key: HA, name: "Core Selected Primary", verification: "verified", direct: true, accepted_at: "2026-12-20T10:00:01.000Z" }),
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
  assert.equal(d.routes[0]!.name, "Core Selected Primary", "core-selected alias is preserved verbatim");
  assert.equal(d.routes[1]!.name, "Office Public", "unverified reported route keeps recorded public name");
  assert.deepEqual(verificationLabel(d.routes[0]!.verification), { text: "Verified", tone: "ok" });
  assert.deepEqual(verificationLabel(d.routes[1]!.verification), { text: "Reported by sender", tone: "warn" });
  assert.deepEqual(deliverySectionState(m, d), { emptyText: null, incompleteText: null });
});

test("normal multi-hub complete and incomplete display states format ladder and banners accurately", () => {
  const hubs = [
    hub("https://public.invalid", "Public", HA),
    hub("https://office.invalid", "Office", HC),
  ];

  // Complete 2-hub outgoing message.
  const mComplete = msg({
    outgoing: true,
    state: "sent",
    delivery: {
      routes: [
        route({ key: HA, name: "Public", verification: "verified", direct: true, accepted_at: "2026-12-20T10:00:01.000Z" }),
        route({ key: HC, name: "Office", verification: "observed", direct: true, accepted_at: "2026-12-20T10:00:03.000Z" }),
      ],
      complete: true,
      legacy: false,
      partial_unsend: false,
    },
  });
  const dComplete = resolveMessageDelivery(mComplete, hubs);
  assert.equal(dComplete.earliestAcceptedAt, "2026-12-20T10:00:01.000Z");
  assert.equal(verificationLabel(dComplete.routes[1]!.verification), null);
  assert.deepEqual(deliverySectionState(mComplete, dComplete), { emptyText: null, incompleteText: null });
  const stepMulti = sentStepView(mComplete, dComplete);
  assert.equal(stepMulti.label, "Sent: accepted by 2 hubs");
  assert.equal(stepMulti.at, "2026-12-20T10:00:01.000Z");
  assert.equal(stepMulti.note, "Hub clocks: each accepted hub is listed below");

  // Incomplete 1-hub routed message shows incomplete banner without legacy suffix.
  const mIncomplete = msg({
    outgoing: true,
    state: "sent",
    delivery: {
      routes: [
        route({ key: HA, name: "Public", verification: "verified", direct: true, accepted_at: "2026-12-20T10:00:01.000Z" }),
      ],
      complete: false,
      legacy: false,
      partial_unsend: false,
    },
  });
  const dIncomplete = resolveMessageDelivery(mIncomplete, hubs);
  // one hub: most messages take one, so an open list there is no news
  assert.equal(deliverySectionState(mIncomplete, dIncomplete).incompleteText, null);
  assert.deepEqual(deliverySectionState(mIncomplete, { ...dIncomplete, routes: [...dIncomplete.routes, ...dIncomplete.routes] }), {
    emptyText: null,
    incompleteText: ROUTES_INCOMPLETE,
  });
  assert.equal(sentStepView(mIncomplete, dIncomplete).label, "Sent: Public accepted it");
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

test("equal hub names disambiguate with shortest unique hex prefix and avoid false self-collision", () => {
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

  // Single unpinned direct observed route matching its sole configured HubStatus does NOT self-collide.
  const singleObserved = msg({
    state: "sent",
    delivery: {
      routes: [
        route({
          key: `observed:${HA}:1122334455667788`,
          hub_id: HA,
          name: "Solo Office",
          verification: "observed",
          direct: true,
        }),
      ],
      complete: false,
      legacy: false,
      partial_unsend: false,
    },
  });
  const dSolo = resolveMessageDelivery(singleObserved, [hub("https://solo.invalid", "Solo Office", HA)]);
  assert.equal(dSolo.routes[0]!.shortId, null, "single unpinned route must not spuriously self-collide");

  // Two unmerged observed endpoints sharing the same self-asserted UUID and name disambiguate in 8 chars.
  const twoObserved = msg({
    state: "sent",
    delivery: {
      routes: [
        route({
          key: `observed:${HA}:1122334455667788`,
          hub_id: HA,
          name: "Office",
          verification: "observed",
          direct: true,
        }),
        route({
          key: `observed:${HA}:aabbccddeeff0011`,
          hub_id: HA,
          name: "Office",
          verification: "observed",
          direct: true,
        }),
      ],
      complete: false,
      legacy: false,
      partial_unsend: false,
    },
  });
  const dObs = resolveMessageDelivery(twoObserved, []);
  assert.equal(dObs.routes[0]!.shortId, "11223344");
  assert.equal(dObs.routes[1]!.shortId, "aabbccdd");
});

test("a hub you're on shows its short name; digits only when two hubs would look the same", () => {
  const on = (url: string, name: string, id: string, slug: string | null) => ({ ...hub(url, name, id), slug });
  const via = (...routes: ReturnType<typeof route>[]) => msg({ state: "sent", delivery: { routes, complete: true, legacy: false, partial_unsend: false } });
  const shown = (m: Message, hubs: HubStatus[]) => resolveMessageDelivery(m, hubs).routes.map((r) => [r.name, r.shortName, r.shortId, formatRouteTitle(r)]);
  const both = via(route({ key: HA, hub_id: HA, name: "Office" }), route({ key: HC, hub_id: HC, name: "Public" }));
  assert.deepEqual(shown(both, [on("https://a.invalid", "Office", HA, "star-hub")]), [["Office", "star-hub", null, "Office"], ["Public", null, null, "Public"]], "not mine: only its name");
  assert.deepEqual(shown(both, [on("https://a.invalid", "Office", HA, "office")])[0], ["Office", null, null, "Office"], "it only repeats the name");
  const twins = via(route({ key: HA, hub_id: HA, name: "Office" }), route({ key: HC, hub_id: HC, name: "Office" }));
  assert.deepEqual(shown(twins, [on("https://a.invalid", "Office", HA, "star-hub"), on("https://c.invalid", "Office", HC, "hq")]),
    [["Office", "star-hub", null, "Office (star-hub)"], ["Office", "hq", null, "Office (hq)"]], "the short names tell them apart");
  assert.deepEqual(shown(twins, [on("https://a.invalid", "Office", HA, "star-hub"), on("https://c.invalid", "Office", HC, "star-hub")]).map((r) => r[2]), ["95ab826a", "3e7a9b10"], "both names the same");
  assert.deepEqual(shown(twins, [on("https://a.invalid", "Office", HA, "star-hub")]).map((r) => [r[1], r[2]]), [["star-hub", null], [null, "3e7a9b10"]], "a stranger's hub named like mine");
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

test("client legacy fallback refuses unverified hub_id cross-URL merge and never fabricates timestamps", () => {
  // Without core endpoint-continuity proof, two distinct URLs self-asserting HA
  // MUST NOT merge; only exact duplicate URLs collapse.
  const hubs = [
    hub("https://a-lan.invalid", "Office", HA),
    hub("https://a-wan.invalid", "Office", HA),
    hub("https://b.invalid", "Public", null),
  ];
  const m = msg({
    outgoing: false,
    state: "received",
    hub: "https://a-lan.invalid",
    hubs: ["https://a-lan.invalid", "https://a-lan.invalid", "https://a-wan.invalid", "https://b.invalid"],
    received_at: "2026-12-20T10:00:05.000Z",
  });
  const d = resolveMessageDelivery(m, hubs);
  assert.equal(d.legacy, true);
  assert.equal(d.complete, false);
  assert.equal(d.routes.length, 3, "distinct URLs stay unmerged without verified continuity proof");
  assert.equal(d.routes[0]!.name, "Office");
  assert.equal(d.routes[0]!.acceptedAt, "2026-12-20T10:00:05.000Z");
  assert.ok(d.routes[0]!.shortId && d.routes[1]!.shortId && d.routes[0]!.shortId !== d.routes[1]!.shortId);
  assert.equal(d.routes[1]!.acceptedAt, null, "unmerged sibling URL has no fabricated timestamp");
  assert.equal(d.routes[2]!.name, "Public");
  assert.equal(d.routes[2]!.acceptedAt, null);
  assert.ok(d.routes.every((r) => r.key.startsWith("local:") && r.hubId === null));
  assert.ok(d.routes.every((r) => !r.key.includes(".invalid")));
  assert.equal(shortHubId(d.routes[2]!.key, [HA, d.routes[2]!.key]).length, 8);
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

test("an ordinary message with its hub known never warns about missing routes", () => {
  const m = msg({ hub: "http://a.invalid", hubs: ["http://a.invalid"], received_at: "2026-10-18T10:00:00Z" });
  const d = resolveMessageDelivery(m, []);
  assert.equal(d.legacy, true);
  assert.equal(d.routes.length, 1);
  assert.deepEqual(deliverySectionState(m, d), { emptyText: null, incompleteText: null });
});
