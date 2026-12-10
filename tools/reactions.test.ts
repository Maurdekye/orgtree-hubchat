// Reaction UI helper tests (Hubchat 1.7.0, Mail hub 2.9.0 `reactions`).
//   node --test tools/reactions.test.ts
import test from "node:test";
import assert from "node:assert/strict";
import { existsSync, readFileSync } from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import type { Contact, HubStatus, Message } from "../src/api";

const load = () => import("../src/lib/reactions.ts");

test("QUICK_EMOJIS holds the approved 7-emoji quick strip in exact order", async () => {
  const { QUICK_EMOJIS } = await load();
  assert.deepEqual(QUICK_EMOJIS, ["👍", "❤️", "😂", "😮", "😢", "👀", "✅"]);
});

test("aggregateReactions groups by emoji, flags mine, and sorts by earliest timestamp then emoji", async () => {
  const { aggregateReactions } = await load();
  const pills = aggregateReactions(
    [
      { by: "bob.222222", emoji: "🔥", at: "2026-12-06T15:02:00.000Z" },
      { by: "alice.111111", emoji: "👍", at: "2026-12-06T15:01:00.000Z" },
      { by: "bob.222222", emoji: "👍", at: "2026-12-06T15:03:00.000Z" },
      { by: "cara.333333", emoji: "✅", at: "2026-12-06T15:01:00.000Z" },
    ],
    "alice.111111",
  );
  assert.equal(pills.length, 3);
  // Tie at 15:01:00Z breaks by emoji string ("✅" < "👍")
  assert.deepEqual(pills.map((p) => p.emoji), ["✅", "👍", "🔥"]);
  assert.equal(pills[0].count, 1);
  assert.equal(pills[0].mine, false);
  assert.equal(pills[1].count, 2);
  assert.equal(pills[1].mine, true);
  assert.deepEqual(pills[1].actors.map((a) => a.by), ["alice.111111", "bob.222222"]);
  assert.equal(pills[2].count, 1);
  assert.equal(pills[2].mine, false);
});

test("reactionTooltip formats You + contact display names cleanly", async () => {
  const { aggregateReactions, reactionTooltip } = await load();
  const pills = aggregateReactions(
    [
      { by: "alice.111111", emoji: "👍", at: "2026-12-06T15:01:00.000Z" },
      { by: "bob.222222", emoji: "👍", at: "2026-12-06T15:02:00.000Z" },
    ],
    "alice.111111",
  );
  const byAddr = new Map<string, Contact>([
    ["bob.222222", { address: "bob.222222", kind: "person", org_name: "Bob Stone", username: "bob", blurb: "", online: true, last_seen: null, hubs: [] }],
  ]);
  const tip = reactionTooltip(pills[0], byAddr, "alice.111111");
  assert.ok(tip.includes("You"), tip);
  assert.ok(tip.includes("Bob Stone"), tip);
});

test("canReactOn blocks unsent, failed, local, blocked, locked-closed, leftover, and non-reactions hubs", async () => {
  const { canReactOn } = await load();
  const hub29: HubStatus = { url: "http://h:7370", name: "office", state: "connected", error: null, retry_at_ms: null, max_attachment_bytes: 1e6, features: ["v2", "reactions"] };
  const hub28: HubStatus = { ...hub29, features: ["v2", "threads"] };
  const baseMsg = (over: Partial<Message> = {}): Message => ({
    id: "m-1", peer: "bob.222222", outgoing: false, hub: hub29.url, body: "hi", kind: null, reply_to: null,
    sent_at: null, received_at: "2026-12-06T15:00:00.000Z", created_at: "2026-12-06T15:00:00.000Z",
    state: "received", fetched_at: null, delivered_at: null, read_at: null, error: null, seen: true, attachments: [],
    ...over,
  });

  assert.equal(canReactOn(baseMsg(), { hubs: [hub29], local: false, blocked: false, lockedClosed: false, leftover: false, threadGone: false }).ok, true);
  assert.equal(canReactOn(baseMsg({ outgoing: true, state: "sent" }), { hubs: [hub29], local: false, blocked: false, lockedClosed: false, leftover: false, threadGone: false }).ok, true);
  assert.equal(canReactOn(baseMsg({ outgoing: true, state: "queued" }), { hubs: [hub29], local: false, blocked: false, lockedClosed: false, leftover: false, threadGone: false }).ok, false);
  assert.equal(canReactOn(baseMsg({ outgoing: true, state: "failed" }), { hubs: [hub29], local: false, blocked: false, lockedClosed: false, leftover: false, threadGone: false }).ok, false);
  assert.equal(canReactOn(baseMsg(), { hubs: [hub29], local: true, blocked: false, lockedClosed: false, leftover: false, threadGone: false }).ok, false);
  assert.equal(canReactOn(baseMsg(), { hubs: [hub29], local: false, blocked: true, lockedClosed: false, leftover: false, threadGone: false }).ok, false);
  assert.equal(canReactOn(baseMsg(), { hubs: [hub29], local: false, blocked: false, lockedClosed: true, leftover: false, threadGone: false }).ok, false);
  assert.equal(canReactOn(baseMsg(), { hubs: [hub29], local: false, blocked: false, lockedClosed: false, leftover: true, threadGone: false }).ok, false);
  assert.equal(canReactOn(baseMsg(), { hubs: [hub29], local: false, blocked: false, lockedClosed: false, leftover: false, threadGone: true }).ok, false);
  const oldHub = canReactOn(baseMsg(), { hubs: [hub28], local: false, blocked: false, lockedClosed: false, leftover: false, threadGone: false });
  assert.equal(oldHub.ok, false);
  assert.ok(oldHub.reason && /update/i.test(oldHub.reason), String(oldHub.reason));
});

test("reactionAttributionRows sorts earliest first and resolves actor labels", async () => {
  const { reactionAttributionRows } = await load();
  const byAddr = new Map<string, Contact>([
    ["bob.222222", { address: "bob.222222", kind: "person", org_name: "Bob Stone", username: "bob", blurb: "", online: true, last_seen: null, hubs: [] }],
  ]);
  const rows = reactionAttributionRows(
    [
      { by: "bob.222222", emoji: "🔥", at: "2026-12-06T15:02:00.000Z" },
      { by: "alice.111111", emoji: "👍", at: "2026-12-06T15:01:00.000Z" },
    ],
    byAddr,
    "alice.111111",
  );
  assert.deepEqual(rows.map((r) => [r.emoji, r.name, r.isMe]), [
    ["👍", "You", true],
    ["🔥", "Bob Stone", false],
  ]);
});

test("clampPickerRect stays below 32px titlebar and inside viewport edges", async () => {
  const { clampPickerRect, nextReactionOp } = await load();
  // Near top of window (under 32 px titlebar): must flip below anchor and stay >= 40
  const nearTop = clampPickerRect({ left: 100, right: 130, top: 44, bottom: 72 }, { width: 240, height: 40 }, { width: 1000, height: 700 });
  assert.ok(nearTop.y >= 40, `expected y >= 40, got ${nearTop.y}`);
  assert.ok(nearTop.y >= 72, `expected flip below anchor, got ${nearTop.y}`);
  // Near right edge: clamps within viewport
  const nearRight = clampPickerRect({ left: 960, right: 990, top: 300, bottom: 328 }, { width: 240, height: 40 }, { width: 1000, height: 700 });
  assert.ok(nearRight.x + 240 <= 1000 - 8, `overflowed right edge: x=${nearRight.x}`);
  // Near left edge: clamps >= 8
  const nearLeft = clampPickerRect({ left: 4, right: 34, top: 300, bottom: 328 }, { width: 240, height: 40 }, { width: 1000, height: 700 });
  assert.ok(nearLeft.x >= 8, `overflowed left edge: x=${nearLeft.x}`);

  const msg: Message = {
    id: "m-1", peer: "bob.222222", outgoing: false, hub: null, body: "hi", kind: null, reply_to: null,
    sent_at: null, received_at: null, created_at: "2026-12-06T15:00:00.000Z", state: "received",
    fetched_at: null, delivered_at: null, read_at: null, error: null, seen: true, attachments: [],
    reactions: [{ by: "alice.111111", emoji: "👍", at: "2026-12-06T15:00:00.000Z" }],
  };
  assert.equal(nextReactionOp(msg, "👍", "alice.111111"), "remove");
  assert.equal(nextReactionOp(msg, "❤️", "alice.111111"), "add");
  assert.equal(nextReactionOp(msg, "👍", "bob.222222"), "add");
});

test("canReactOn aligns with multi-hub and pinned-hub routing", async () => {
  const { canReactOn } = await load();
  const oldHub: HubStatus = {
    url: "https://old.invalid", name: "legacy-hub", state: "connected", error: null,
    retry_at_ms: null, max_attachment_bytes: 1e6, features: ["sync", "threads"], version: "2.8.0",
  };
  const modernHub: HubStatus = {
    url: "https://star.invalid", name: "star-hub", state: "connected", error: null,
    retry_at_ms: null, max_attachment_bytes: 1e6, features: ["sync", "reactions"], version: "2.9.0",
  };
  const otherHub: HubStatus = {
    url: "https://other.invalid", name: "other-hub", state: "connected", error: null,
    retry_at_ms: null, max_attachment_bytes: 1e6, features: ["sync", "reactions"], version: "2.9.0",
  };
  // Message arrived first on oldHub (m.hub = oldHub.url), also synced on modernHub (m.hubs = [oldHub, modernHub]).
  const msg: Message = {
    id: "m-multi", peer: "bob.222222", outgoing: false, hub: oldHub.url, hubs: [oldHub.url, modernHub.url],
    body: "hi", kind: null, reply_to: null, sent_at: null, received_at: "2026-12-08T12:00:00.000Z",
    created_at: "2026-12-08T12:00:00.000Z", state: "received", fetched_at: null, delivered_at: null,
    read_at: null, error: null, seen: true, attachments: [],
  };
  const baseCtx = {
    hubs: [oldHub, modernHub, otherHub], local: false, blocked: false,
    lockedClosed: false, leftover: false, threadGone: false,
  };

  // Unpinned: modernHub holds the message and supports reactions -> enabled despite m.hub being oldHub.
  assert.equal(canReactOn(msg, { ...baseCtx, pinnedHub: null }).ok, true);

  // Pinned to oldHub: strictly checks oldHub -> disabled naming oldHub.
  const pinOld = canReactOn(msg, { ...baseCtx, pinnedHub: oldHub.url });
  assert.equal(pinOld.ok, false);
  assert.equal(pinOld.needsHubUpdate, true);
  assert.equal(pinOld.reason, "legacy-hub needs an update for reactions.");

  // Pinned to otherHub (does not hold the message): disabled naming otherHub.
  const pinMissing = canReactOn(msg, { ...baseCtx, pinnedHub: otherHub.url });
  assert.equal(pinMissing.ok, false);
  assert.equal(pinMissing.needsHubUpdate, true);
  assert.equal(pinMissing.reason, "This message isn't on other-hub.");

  // Pinned to modernHub: enabled.
  assert.equal(canReactOn(msg, { ...baseCtx, pinnedHub: modernHub.url }).ok, true);
});

test("canReactOn distinguishes connecting, offline, and disabled hubs and honors cached flag", async () => {
  const { canReactOn } = await load();
  const baseMsg = (url: string): Message => ({
    id: "m-state", peer: "bob.222222", outgoing: false, hub: url, hubs: [url], body: "hi", kind: null,
    reply_to: null, sent_at: null, received_at: "2026-12-08T12:00:00.000Z", created_at: "2026-12-08T12:00:00.000Z",
    state: "received", fetched_at: null, delivered_at: null, read_at: null, error: null, seen: true, attachments: [],
  });
  const mkHub = (state: HubStatus["state"], cached: boolean): HubStatus => ({
    url: "https://star.invalid", name: "star-hub", state, error: null, retry_at_ms: null,
    max_attachment_bytes: 1e6, features: [], version: null, supports_reactions_cached: cached,
  });
  const ctx = (h: HubStatus) => ({
    hubs: [h], local: false, blocked: false, lockedClosed: false, leftover: false, threadGone: false,
  });

  // Disabled hub never queues even if cached flag is true.
  const disabled = canReactOn(baseMsg("https://star.invalid"), ctx(mkHub("disabled", true)));
  assert.equal(disabled.ok, false);
  assert.equal(disabled.needsHubUpdate, true);
  assert.equal(disabled.reason, "star-hub is disabled.");

  // Connecting without cached flag -> "Connecting to <hub>…", never "needs an update".
  const connNoCache = canReactOn(baseMsg("https://star.invalid"), ctx(mkHub("connecting", false)));
  assert.equal(connNoCache.ok, false);
  assert.equal(connNoCache.needsHubUpdate, true);
  assert.equal(connNoCache.reason, "Connecting to star-hub…");

  // Connecting WITH cached flag -> offline queueing allowed.
  assert.equal(canReactOn(baseMsg("https://star.invalid"), ctx(mkHub("connecting", true))).ok, true);

  // Disconnected without cached flag -> "<hub> is offline.".
  const offNoCache = canReactOn(baseMsg("https://star.invalid"), ctx(mkHub("disconnected", false)));
  assert.equal(offNoCache.ok, false);
  assert.equal(offNoCache.needsHubUpdate, true);
  assert.equal(offNoCache.reason, "star-hub is offline.");

  // Disconnected WITH cached flag -> offline queueing allowed.
  assert.equal(canReactOn(baseMsg("https://star.invalid"), ctx(mkHub("disconnected", true))).ok, true);
});

test("canReactOn attributes connected missing-feature hubs by version (< 2.9.0 vs >= 2.9.0)", async () => {
  const { canReactOn } = await load();
  const baseMsg = (url: string): Message => ({
    id: "m-ver", peer: "bob.222222", outgoing: false, hub: url, hubs: [url], body: "hi", kind: null,
    reply_to: null, sent_at: null, received_at: "2026-12-08T12:00:00.000Z", created_at: "2026-12-08T12:00:00.000Z",
    state: "received", fetched_at: null, delivered_at: null, read_at: null, error: null, seen: true, attachments: [],
  });
  const ctx = (h: HubStatus) => ({
    hubs: [h], local: false, blocked: false, lockedClosed: false, leftover: false, threadGone: false,
  });

  const h28: HubStatus = {
    url: "https://star.invalid", name: "star-hub", state: "connected", error: null,
    retry_at_ms: null, max_attachment_bytes: 1e6, features: ["sync", "threads"], version: "2.8.0",
  };
  const r28 = canReactOn(baseMsg(h28.url), ctx(h28));
  assert.equal(r28.ok, false);
  assert.equal(r28.needsHubUpdate, true);
  assert.equal(r28.reason, "star-hub needs an update for reactions.");

  // v1 hub with null version -> hub needs update.
  const hV1: HubStatus = { ...h28, name: "legacy", version: null, features: [] };
  assert.equal(canReactOn(baseMsg(hV1.url), ctx(hV1)).reason, "legacy needs an update for reactions.");

  // Unnamed hub falls back to scheme-stripped URL.
  const hUnnamed: HubStatus = { ...h28, url: "https://old.example.com", name: "" };
  assert.equal(canReactOn(baseMsg(hUnnamed.url), ctx(hUnnamed)).reason, "old.example.com needs an update for reactions.");

  // >= 2.9.0 hub omitting "reactions" -> blame Hubchat, not the hub.
  const h29: HubStatus = { ...h28, version: "2.9.0" };
  const r29 = canReactOn(baseMsg(h29.url), ctx(h29));
  assert.equal(r29.ok, false);
  assert.equal(r29.needsHubUpdate, true);
  assert.equal(r29.reason, "Update Hubchat to react on star-hub.");

  const h30: HubStatus = { ...h28, version: "v3.0.0" };
  assert.equal(canReactOn(baseMsg(h30.url), ctx(h30)).reason, "Update Hubchat to react on star-hub.");
});

test("canReactOn distinguishes authoritative empty hubs from legacy fixtures without hubs", async () => {
  const { canReactOn } = await load();
  const readdedHub: HubStatus = {
    url: "https://star.invalid", name: "star-hub", state: "connected", error: null,
    retry_at_ms: null, max_attachment_bytes: 1e6, features: ["sync", "reactions"], version: "2.9.0",
    supports_reactions_cached: true,
  };
  const baseCtx = {
    hubs: [readdedHub], local: false, blocked: false, lockedClosed: false, leftover: false, threadGone: false,
  };

  // Retained message whose sole hub was removed and later re-added: historical m.hub still names
  // star-hub, while authoritative m.hubs is explicitly []. Must stay disabled on Automatic and pinned.
  const retainedEmpty: Message = {
    id: "m-retained-empty", peer: "bob.222222", outgoing: false,
    hub: readdedHub.url, hubs: [],
    body: "kept locally after hub removal", kind: null, reply_to: null, sent_at: null,
    received_at: "2026-12-08T12:00:00.000Z", created_at: "2026-12-08T12:00:00.000Z",
    state: "received", fetched_at: null, delivered_at: null, read_at: null, error: null, seen: true, attachments: [],
  };
  const autoRes = canReactOn(retainedEmpty, { ...baseCtx, pinnedHub: null });
  assert.equal(autoRes.ok, false);
  assert.equal(autoRes.needsHubUpdate, true);
  assert.equal(autoRes.reason, "This message isn't on any hub.");

  const pinRes = canReactOn(retainedEmpty, { ...baseCtx, pinnedHub: readdedHub.url });
  assert.equal(pinRes.ok, false);
  assert.equal(pinRes.needsHubUpdate, true);
  assert.equal(pinRes.reason, "This message isn't on star-hub.");

  // Legacy fixture without the `hubs` field falls back to `m.hub`.
  const legacyMsg: Message = {
    id: "m-legacy", peer: "bob.222222", outgoing: false,
    hub: readdedHub.url,
    body: "legacy fixture", kind: null, reply_to: null, sent_at: null,
    received_at: "2026-12-08T12:00:00.000Z", created_at: "2026-12-08T12:00:00.000Z",
    state: "received", fetched_at: null, delivered_at: null, read_at: null, error: null, seen: true, attachments: [],
  };
  assert.equal(canReactOn(legacyMsg, { ...baseCtx, pinnedHub: null }).ok, true);
  assert.equal(canReactOn(legacyMsg, { ...baseCtx, pinnedHub: readdedHub.url }).ok, true);
});

test("canReactOn + chatwindow: full reload updates older row holders beyond WINDOW while routine Chat stays windowed", async () => {
  const { canReactOn } = await load();
  const { WINDOW, readPlan, mergeWindow } = await import("../src/lib/chatwindow.ts");
  const oldHub: HubStatus = {
    url: "https://old.invalid", name: "legacy-hub", state: "connected", error: null,
    retry_at_ms: null, max_attachment_bytes: 1e6, features: ["sync"], version: "2.8.0",
  };
  const modernHub: HubStatus = {
    url: "https://new.invalid", name: "modern-hub", state: "connected", error: null,
    retry_at_ms: null, max_attachment_bytes: 1e6, features: ["sync", "reactions"], version: "2.9.0",
  };
  const baseCtx = {
    hubs: [oldHub, modernHub], local: false, blocked: false, lockedClosed: false, leftover: false, threadGone: false,
  };
  const rows: Message[] = Array.from({ length: WINDOW + 5 }, (_, i) => ({
    id: `m-${String(i).padStart(4, "0")}`,
    peer: "bob.222222",
    outgoing: false,
    hub: oldHub.url,
    hubs: [oldHub.url],
    body: `msg ${i}`,
    kind: null,
    reply_to: null,
    sent_at: null,
    received_at: new Date(Date.UTC(2026, 11, 8, 12, 0, i)).toISOString(),
    created_at: new Date(Date.UTC(2026, 11, 8, 12, 0, i)).toISOString(),
    state: "received",
    fetched_at: null,
    delivered_at: null,
    read_at: null,
    error: null,
    seen: true,
    attachments: [],
  }));

  assert.equal(canReactOn(rows[0], { ...baseCtx, pinnedHub: null }).ok, false);
  // Routine Event::Chat keeps bounded window refresh.
  assert.equal(readPlan({ windowed: true, forceFull: false }, rows.length), "window");
  const afterWindow = mergeWindow(rows, rows.slice(-WINDOW), WINDOW);
  assert.equal(afterWindow[0], rows[0]);

  // Holder change emits Event::ChatFilled -> forceFull wins over windowed, refreshing m-0000's hubs.
  assert.equal(readPlan({ windowed: true, forceFull: true }, rows.length), "full");
  const reloaded: Message[] = rows.map((m, idx) =>
    idx === 0 ? { ...m, hubs: [oldHub.url, modernHub.url] } : m,
  );
  assert.equal(canReactOn(reloaded[0], { ...baseCtx, pinnedHub: null }).ok, true);
  assert.equal(canReactOn(reloaded[0], { ...baseCtx, pinnedHub: modernHub.url }).ok, true);
});

test("offline emoji catalog exposes all 9 Unicode categories, CLDR search, and skin-tone application", async () => {
  const { EMOJI_CATEGORIES, SKIN_TONES, applySkinTone, getEmojiEntries } = await import("../src/lib/emojiData.ts");
  const { searchEmojis } = await import("../src/lib/emojiPicker.ts");

  const entries = getEmojiEntries();
  assert.equal(EMOJI_CATEGORIES.length, 9);
  assert.equal(SKIN_TONES.length, 6);
  assert.ok(entries.length >= 1800, `expected >= 1800 base emojis, got ${entries.length}`);

  // Exact short name ranks first
  const fire = searchEmojis("fire", entries);
  assert.equal(fire[0]?.emoji, "🔥");

  // Multi-word & shortcode-style search
  const thumbs = searchEmojis(":thumbs_up:", entries);
  assert.equal(thumbs[0]?.emoji, "👍");

  // Keyword match (CLDR keyword)
  const rocket = searchEmojis("space", entries);
  assert.ok(rocket.some((e) => e.emoji === "🚀"), "expected 🚀 in 'space' keyword results");

  // Literal emoji search
  const literal = searchEmojis("🎉", entries);
  assert.equal(literal[0]?.emoji, "🎉");

  // Skin-tone application: single-slot, text-default base (drops FE0F), and 2-slot ZWJ
  const thumbsEntry = entries.find((e) => e.emoji === "👍")!;
  assert.equal(applySkinTone(thumbsEntry, 0), "👍");
  assert.equal(applySkinTone(thumbsEntry, 3), "👍🏽");
  const pointUp = entries.find((e) => e.emoji === "☝️")!;
  assert.equal(applySkinTone(pointUp, 3), "☝🏽");
  const holdHands = entries.find((e) => e.emoji === "🧑‍🤝‍🧑")!;
  assert.equal(applySkinTone(holdHands, 3), "🧑🏽‍🤝‍🧑🏽");
  // Non-tone-capable stays unchanged
  const fireEntry = entries.find((e) => e.emoji === "🔥")!;
  assert.equal(applySkinTone(fireEntry, 3), "🔥");
});

test("recent reactions store most-recent-first up to 24, deduplicate, and skin tone persists locally", async () => {
  const {
    MAX_RECENT_EMOJIS,
    loadRecentEmojis,
    recordRecentEmoji,
    loadSkinTone,
    saveSkinTone,
    clampFullPickerRect,
  } = await import("../src/lib/emojiPicker.ts");

  const mem = new Map<string, string>();
  const storage = {
    getItem: (k: string) => mem.get(k) ?? null,
    setItem: (k: string, v: string) => { mem.set(k, v); },
  };

  assert.equal(MAX_RECENT_EMOJIS, 24);
  assert.deepEqual(loadRecentEmojis(storage), []);

  // Record 26 distinct emojis -> capped at 24, newest first
  const sample = ["👍", "❤️", "😂", "😮", "😢", "👀", "✅", "🔥", "🚀", "🎉", "🙏", "👏", "🤔", "💯", "✨", "😎", "🥳", "🤝", "💡", "⚡", "🧠", "📌", "🛠️", "🧪", "🌈", "🫶"];
  for (const em of sample) recordRecentEmoji(em, storage);
  const recent = loadRecentEmojis(storage);
  assert.equal(recent.length, 24);
  assert.equal(recent[0], "🫶");
  assert.equal(recent[23], "😂"); // 👍 and ❤️ evicted

  // Re-recording an existing emoji moves it to front without duplicates
  recordRecentEmoji("🔥", storage);
  const moved = loadRecentEmojis(storage);
  assert.equal(moved.length, 24);
  assert.equal(moved[0], "🔥");
  assert.equal(moved.filter((x) => x === "🔥").length, 1);

  // Skin tone persistence and bounds validation
  assert.equal(loadSkinTone(storage), 0);
  saveSkinTone(4, storage);
  assert.equal(loadSkinTone(storage), 4);
  saveSkinTone(99, storage);
  assert.equal(loadSkinTone(storage), 0);

  // Full picker clamping stays below 32px titlebar and inside viewport
  const pos = clampFullPickerRect({ left: 950, right: 980, top: 40, bottom: 70 }, { width: 348, height: 408 }, { width: 1000, height: 700 });
  assert.ok(pos.x >= 8 && pos.x + 348 <= 1000 - 8, `x out of bounds: ${pos.x}`);
  assert.ok(pos.y >= 40 && pos.y + 408 <= 700 - 8, `y out of bounds: ${pos.y}`);
});

test("literal emoji search preserves exact canonical value across all saved tones and supports mixed-tone sequences", async () => {
  const { applySkinTone, getEmojiEntries } = await import("../src/lib/emojiData.ts");
  const { searchEmojis } = await import("../src/lib/emojiPicker.ts");
  const entries = getEmojiEntries();

  // Saved-tone mismatch: Medium tone (3) must NOT alter pasted untoned 👍
  const untonedUnderMedium = searchEmojis("👍", entries, 3);
  assert.equal(untonedUnderMedium[0]?.emoji, "👍");
  assert.equal(applySkinTone(untonedUnderMedium[0]!, 3), "👍");

  // Saved-tone mismatch: Default tone (0) and Light tone (1) must find exact pasted 👍🏽
  for (const savedTone of [0, 1, 2, 3, 4, 5]) {
    const tonedHit = searchEmojis("👍🏽", entries, savedTone);
    assert.equal(tonedHit[0]?.emoji, "👍🏽", `expected 👍🏽 under saved tone ${savedTone}`);
    assert.equal(applySkinTone(tonedHit[0]!, savedTone), "👍🏽", `saved tone ${savedTone} must not alter literal 👍🏽`);
  }

  // Non-canonical validator-accepted literals canonicalize identically to hubchat-core::reactions::canonical_emoji
  const canonCases: [string, string][] = [
    ["❤", "❤️"],
    ["❤\uFE0E", "❤️"],
    ["👍\uFE0F", "👍"],
    ["☝\uFE0F🏽", "☝🏽"],
    ["1\u20E3", "1\uFE0F\u20E3"],
    ["#\uFE0E\u20E3", "#\uFE0F\u20E3"],
    ["👩🏻‍❤‍💋‍👨🏿", "👩🏻‍❤️‍💋‍👨🏿"],
  ];
  for (const [raw, expected] of canonCases) {
    const hit = searchEmojis(raw, entries, 3);
    assert.equal(hit[0]?.emoji, expected, `canonical literal mismatch for ${JSON.stringify(raw)}`);
    assert.equal(applySkinTone(hit[0]!, 3), expected);
  }

  // Mixed-tone Unicode 16.0 sequences are reachable under every saved tone setting
  const mixedToneCases = ["🫱🏻‍🫲🏿", "👩🏻‍❤️‍💋‍👨🏿", "🧑🏻‍🤝‍🧑🏿", "👩🏻‍🤝‍👨🏿"];
  for (const seq of mixedToneCases) {
    for (const savedTone of [0, 1, 2, 3, 4, 5]) {
      const hit = searchEmojis(seq, entries, savedTone);
      assert.equal(hit[0]?.emoji, seq, `expected mixed-tone ${seq} under saved tone ${savedTone}`);
      assert.equal(applySkinTone(hit[0]!, savedTone), seq);
    }
  }

  // Invalid inputs rejected by the validator never pass through literal search
  const overlongCanon = "©\u200D".repeat(8) + "©"; // 42 raw bytes -> 69 canonical bytes (> 64)
  for (const bad of ["👍😂", "🏽", "🇮", "🇮🇱🇺🇸", "\u200D👍", "👍\u200D", "\u202E👍", "🏴\u{E007F}", overlongCanon]) {
    const hit = searchEmojis(bad, entries, 0);
    assert.equal(hit.length, 0, `expected invalid sequence ${JSON.stringify(bad)} to return no literal match`);
  }

  // Named text search still respects the saved skin tone
  const named = searchEmojis("thumbs up", entries, 3);
  assert.equal(named[0]?.emoji, "👍");
  assert.equal(applySkinTone(named[0]!, 3), "👍🏽");
});

test("offline Twemoji Country Flags font is bundled, unicode-range scoped, and first in emoji/text font stacks", () => {
  const repoRoot = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
  const woffPath = path.join(repoRoot, "src", "assets", "TwemojiCountryFlags.woff2");
  assert.equal(existsSync(woffPath), true, "bundled offline src/assets/TwemojiCountryFlags.woff2 must exist");
  const raw = readFileSync(woffPath);
  assert.equal(raw.subarray(0, 4).toString("ascii"), "wOF2", "TwemojiCountryFlags.woff2 must be a valid WOFF2 binary");
  assert.ok(raw.length >= 10_000 && raw.length <= 300_000, `unexpected WOFF2 byte size: ${raw.length}`);

  const flagCssPath = path.join(repoRoot, "src", "styles", "flagfont.css");
  assert.equal(existsSync(flagCssPath), true, "src/styles/flagfont.css must declare the local @font-face");
  const flagCss = readFileSync(flagCssPath, "utf8");
  assert.match(flagCss, /@font-face\s*\{/, "flagfont.css must contain @font-face");
  assert.match(flagCss, /font-family\s*:\s*['"]Twemoji Country Flags['"]/, "font-family must be Twemoji Country Flags");
  assert.match(
    flagCss,
    /url\(\s*['"]\.\.\/assets\/TwemojiCountryFlags\.woff2['"]\s*\)\s*format\(\s*['"]woff2['"]\s*\)/,
    "flagfont.css must load local WOFF2 asset",
  );
  assert.doesNotMatch(flagCss, /https?:\/\//i, "flagfont.css must never fetch fonts over the network");
  assert.match(flagCss, /font-display\s*:\s*swap\b/, "flagfont.css must set font-display: swap");
  const rangeMatch = flagCss.match(/unicode-range\s*:\s*([^;]+);/);
  assert.ok(rangeMatch, "flagfont.css must restrict coverage via unicode-range");
  const range = rangeMatch[1]!;
  assert.match(range, /U\+1F1E6-1F1FF/i, "unicode-range must cover regional indicators U+1F1E6-1F1FF");
  assert.match(range, /U\+1F3F4/i, "unicode-range must cover U+1F3F4 for subdivision flags");
  assert.match(range, /U\+E007F/i, "unicode-range must cover cancel tag U+E007F for subdivision flags");
  assert.doesNotMatch(range, /U\+0020\b/i, "unicode-range must never include ASCII space U+0020");

  // Every app & web entry (and EmojiPicker for mounted fixtures) imports flagfont.css
  for (const rel of ["src/boot.tsx", "src/web/start.tsx", "src/traymenu.ts", "src/components/EmojiPicker.tsx"]) {
    const src = readFileSync(path.join(repoRoot, rel), "utf8");
    assert.match(src, /styles\/flagfont\.css/, `${rel} must import flagfont.css`);
  }

  // Tokens + mobile override + traymenu put Twemoji Country Flags first
  const tokensCss = readFileSync(path.join(repoRoot, "src", "styles", "tokens.css"), "utf8");
  const emojiVar = tokensCss.match(/--emoji\s*:\s*([^;]+);/);
  assert.ok(emojiVar, "tokens.css must define --emoji font stack token");
  assert.match(emojiVar[1]!.trim(), /^['"]Twemoji Country Flags['"]\s*,/, "--emoji must place Twemoji Country Flags first");
  assert.match(emojiVar[1]!, /Apple Color Emoji/, "--emoji must keep Apple Color Emoji fallback");
  assert.match(emojiVar[1]!, /Segoe UI Emoji/, "--emoji must keep Segoe UI Emoji fallback");
  assert.match(emojiVar[1]!, /Noto Color Emoji/, "--emoji must keep Noto Color Emoji fallback");

  for (const token of ["--font", "--font-display", "--mono"]) {
    const m = tokensCss.match(new RegExp(`${token}\\s*:\\s*([^;]+);`));
    assert.ok(m, `tokens.css must define ${token}`);
    assert.match(m[1]!.trim(), /^['"]Twemoji Country Flags['"]\s*,/, `tokens.css ${token} must place Twemoji Country Flags first`);
  }

  const mobileCss = readFileSync(path.join(repoRoot, "src", "styles", "mobile.css"), "utf8");
  for (const token of ["--font", "--font-display"]) {
    const m = mobileCss.match(new RegExp(`${token}\\s*:\\s*([^;]+);`));
    assert.ok(m, `mobile.css must keep Twemoji Country Flags first in ${token}`);
    assert.match(m[1]!.trim(), /^['"]Twemoji Country Flags['"]\s*,/, `mobile.css ${token} must place Twemoji Country Flags first`);
  }

  const trayCss = readFileSync(path.join(repoRoot, "src", "styles", "traymenu.css"), "utf8");
  assert.match(trayCss, /html,\s*body\s*\{[^}]*['"]Twemoji Country Flags['"]/, "traymenu.css html, body must include Twemoji Country Flags");
  assert.match(trayCss, /\.recent-pane\s*\{[^}]*['"]Twemoji Country Flags['"]/, "traymenu.css .recent-pane must include Twemoji Country Flags");

  // Every dedicated emoji surface applies var(--emoji)
  const baseCss = readFileSync(path.join(repoRoot, "src", "styles", "base.css"), "utf8");
  const hasEmojiStack = (css: string, selector: string) => {
    const escaped = selector.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
    const re = new RegExp(`${escaped}[^{]*\\{[^}]*font-family\\s*:\\s*var\\(--emoji\\)`, "s");
    return re.test(css);
  };
  for (const sel of [".react-badge .react-em", ".react-pick", ".ep-cell", ".ep-prev-em", ".react-info-em"]) {
    assert.equal(hasEmojiStack(baseCss, sel), true, `base.css must set font-family: var(--emoji) on ${sel}`);
  }
  assert.equal(hasEmojiStack(mobileCss, ".react-strip-btn"), true, "mobile.css must set font-family: var(--emoji) on .react-strip-btn");

  const webStatic = readFileSync(path.join(repoRoot, "tools", "web-static.mjs"), "utf8");
  assert.match(webStatic, /['"]\.woff2['"]\s*:\s*['"]font\/woff2['"]/, "tools/web-static.mjs must serve .woff2 with font/woff2");
});
