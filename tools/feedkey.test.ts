// What a feed is called (Hubchat 1.9.0, Mail hub 2.11.0 feeds; team model feeds-data-model.md rev 2): its key
// `#<hub_id>/<slug>` (never a chat key: `#` is in no client address), its mention `@feed:<h>/<slug>` with the hub
// part by clarification K18, and its link `hubchat://feed?hub=<hub_id>&feed=<slug>` (lead, question 2 = A).
import test from "node:test";
import assert from "node:assert/strict";
import { feedKey, feedLink, feedMention, feedOf, isFeedKey } from "../src/lib/feedkey.ts";
import { contactOf, threadOf } from "../src/lib/chatkey.ts";

const A = "96f6f426-1c2b-4d5e-9f00-7a1b2c3d4e5f";
const B = "0b7e11aa-0000-4000-8000-000000000001";
const hubs = (...ids: string[]) => ids.map((hub_id) => ({ hub_id }));

test("a feed's key is # with the hub's id and the slug, and splits back", () => {
  assert.equal(feedKey(A, "shop-app"), "#96f6f426-1c2b-4d5e-9f00-7a1b2c3d4e5f/shop-app");
  assert.deepEqual(feedOf(feedKey(A, "shop-app")), { hubId: A, slug: "shop-app" });
  assert.equal(isFeedKey(feedKey(A, "shop-app")), true);
});

test("a chat key is never a feed key, and a feed key is never read as a chat", () => {
  for (const k of ["alex.3f9c2a", "alex.3f9c2a/release-notes", "", "#", "#x", "#/a", "#" + A + "/", "#" + A + "/Bad", "#" + A + "/a--b"]) {
    assert.equal(isFeedKey(k), false, k);
    assert.equal(feedOf(k), null, k);
  }
  // the chat helpers keep their meaning; a feed key holds a `/`, so the UI must ask isFeedKey first
  assert.equal(threadOf("alex.3f9c2a"), null);
  assert.equal(contactOf("alex.3f9c2a/release-notes"), "alex.3f9c2a");
});

test("K18: for a hub without a short name the mention's hub part is the first 8 lowercase hex digits of the hub id without hyphens", () => {
  assert.equal(feedMention(A, "shop-app", hubs(A, B)), "@feed:96f6f426/shop-app");
  assert.equal(feedMention(A.toUpperCase(), "shop-app", hubs(A, B)), "@feed:96f6f426/shop-app");
  // the writer's own hub missing from the list, or the list empty: still 8
  assert.equal(feedMention(A, "build", hubs()), "@feed:96f6f426/build");
});

test("K18: two of the writer's hubs sharing those 8: both written longer, 4 digits at a time, up to 32", () => {
  const A2 = "96f6f426-1c2b-ffff-0000-000000000000"; // shares 12 hex digits with A
  assert.equal(feedMention(A, "build", hubs(A, A2, B)), "@feed:96f6f4261c2b4d5e/build");
  assert.equal(feedMention(A2, "build", hubs(A, A2, B)), "@feed:96f6f4261c2bffff/build");
  const A3 = "96f6f426-1c2b-4d5e-9f00-7a1b2c3d4e50"; // shares 31 hex digits with A
  assert.equal(feedMention(A, "build", hubs(A, A3)), "@feed:96f6f4261c2b4d5e9f007a1b2c3d4e5f/build");
  // the same id twice (one hub saved under two URLs) is one hub, not a clash
  assert.equal(feedMention(A, "build", hubs(A, A, B)), "@feed:96f6f426/build");
});

test("the link names the hub by its full id", () => {
  assert.equal(feedLink(A, "shop-app"), "hubchat://feed?hub=96f6f426-1c2b-4d5e-9f00-7a1b2c3d4e5f&feed=shop-app");
});

test("K18: every write row of the team's shared mention fixture (tools/feed-mention-fixture.json)", async () => {
  const { readFileSync } = await import("node:fs");
  const fx = JSON.parse(readFileSync(new URL("./feed-mention-fixture.json", import.meta.url), "utf8")) as {
    _hubs: Record<string, string>; _names: Record<string, { slug: string; former: string[] }>; write: { hubs: string[]; hub: string; slug: string; mention: string; unknown?: string[] }[];
  };
  const id = (h: string) => fx._hubs[h] ?? h;
  assert.ok(fx.write.length >= 27);
  const hub = (row: { unknown?: string[] }) => (h: string) => (row.unknown?.includes(h) ? { hub_id: id(h), unknown: true } : { hub_id: id(h), slug: fx._names[h]?.slug, former_slugs: fx._names[h]?.former });
  for (const row of fx.write) assert.equal(feedMention(id(row.hub), row.slug, row.hubs.map(hub(row))), row.mention, JSON.stringify(row));
});
