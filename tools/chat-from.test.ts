// Message info's Replies read the whole chat from the message on, page by page (src/lib/replies.ts chatFrom): the
// core's chat page is capped (hc_chat: 50 by default), so a reply further back than one page was missing
// (bounce m3dbb5dd605ed: 1 of 2 stored replies in a 54-message chat).
//   node --test tools/chat-from.test.ts
import test from "node:test";
import assert from "node:assert/strict";
import { chatFrom, repliesTo, type ChatPage } from "../src/lib/replies.ts";

type M = { id: string; created_at: string; reply_to: string | null; replies?: string[] };
const at = (i: number) => new Date(Date.UTC(2026, 11, 1, 0, 0, i)).toISOString();
const lt = (a: M, b: M) => a.created_at < b.created_at || (a.created_at === b.created_at && a.id < b.id);
// Store::chat: filter before/from, ORDER BY created_at DESC, id DESC LIMIT n, then oldest first
const store = (rows: M[], calls: { n: number }): ChatPage<M> => async (o) => {
  calls.n++;
  const v = rows.filter((m) => (!o.before || lt(m, o.before)) && !lt(m, o.from)).sort((a, b) => (lt(a, b) ? 1 : -1));
  return v.slice(0, o.limit).reverse();
};

const chat = (n: number) => {
  const rows: M[] = [{ id: "orig", created_at: at(0), reply_to: null }, { id: "early", created_at: at(1), reply_to: "orig" }];
  for (let i = 2; i < n - 1; i++) rows.push({ id: "f" + String(i).padStart(3, "0"), created_at: at(i), reply_to: null });
  rows.push({ id: "late", created_at: at(n - 1), reply_to: "x", replies: ["x", "orig"] });
  return rows;
};

test("a reply further back than one page is found, in chat order (54 rows, 50 a page)", async () => {
  const rows = chat(54), calls = { n: 0 };
  const all = await chatFrom(rows[0], store(rows, calls), 50);
  assert.deepEqual(all.map((m) => m.id), rows.map((m) => m.id));
  assert.deepEqual(repliesTo("orig", all).map((m) => m.id), ["early", "late"]);
  assert.equal(calls.n, 2);
});

test("ties on the time page by id without skipping or repeating", async () => {
  const rows: M[] = Array.from({ length: 23 }, (_, i) => ({ id: "t" + String(i).padStart(2, "0"), created_at: at(i < 3 ? 0 : 1), reply_to: i ? "t00" : null }));
  const all = await chatFrom(rows[0], store(rows, { n: 0 }), 4);
  assert.deepEqual(all.map((m) => m.id), rows.map((m) => m.id));
});

test("exactly one full page, and a short chat, end without an extra empty walk past the message", async () => {
  const rows = chat(50), calls = { n: 0 };
  assert.equal((await chatFrom(rows[0], store(rows, calls), 50)).length, 50);
  assert.ok(calls.n <= 2);
  const short = chat(5), c2 = { n: 0 };
  assert.equal((await chatFrom(short[0], store(short, c2), 50)).length, 5);
  assert.equal(c2.n, 1);
});
