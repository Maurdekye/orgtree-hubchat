// The size limit a chat shows and checks is the one of the hub its next message takes (lib/sendLimit.ts).
import test from "node:test";
import assert from "node:assert/strict";
import { sendLimit } from "../src/lib/sendLimit.ts";

const hub = (name: string, bytes: number, state = "connected") => ({ url: "http://" + name, name, state, max_attachment_bytes: bytes, features: [] }) as any;
const [alpha, beta] = [hub("alpha", 1000), hub("beta", 50)];
const reach = (hubs: any[]) => hubs.find((h) => h.name === "alpha");
const name = (held: string[] | null, via?: string | null) => sendLimit([alpha, beta], reach, held, via)?.hub.name;

test("a main chat's limit is that of the hub the next message takes", () => {
  assert.equal(name(null, beta.url), "beta");
  assert.equal(sendLimit([alpha, beta], reach, null, beta.url)!.bytes, 50);
  assert.equal(name(null, alpha.url), "alpha");
});

test("no route known, or its hub was removed: the hub that reaches them, then the smallest", () => {
  for (const via of [null, undefined, "http://gone"]) assert.equal(name(null, via), "alpha");
  assert.equal(sendLimit([alpha, beta], () => undefined)!.hub.name, "beta");
  assert.equal(sendLimit([], reach), null);
});

test("a thread's limit comes only from the hubs that hold it", () => {
  assert.equal(name([beta.url], alpha.url), "beta");
  assert.equal(name([]), undefined);
});
