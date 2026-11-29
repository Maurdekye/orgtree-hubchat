// What Re-fetch says (docket hubchat-reliably-fetch-dm-history-from-every-con, user 2026-11-29 "add a re-fetch button
// in the dm to check all active hubs for old messages").
import test from "node:test";
import assert from "node:assert/strict";
import { REFETCH_LABEL, refetchText } from "../src/lib/refetchtext.ts";

const name = (u: string) => (u === "https://a.invalid" ? "office" : u === "https://b.invalid" ? "home" : u);

test("the entry's words", () => {
  assert.equal(REFETCH_LABEL, "Re-fetch older messages");
});

test("what it found", () => {
  assert.equal(refetchText({ added: 0, unreachable: [], more: [] }, name), "No missing messages found.");
  assert.equal(refetchText({ added: 1, unreachable: [], more: [] }, name), "Found 1 older message.");
  assert.equal(refetchText({ added: 37, unreachable: [], more: [] }, name), "Found 37 older messages.");
});

test("hubs it couldn't ask, or didn't finish, are named", () => {
  assert.equal(refetchText({ added: 2, unreachable: ["https://b.invalid"], more: [] }, name),
    "Found 2 older messages. home couldn't be reached; try again when it's back.");
  assert.equal(refetchText({ added: 0, unreachable: ["https://a.invalid", "https://b.invalid"], more: [] }, name),
    "No missing messages found. office, home couldn't be reached; try again when they're back.");
  assert.equal(refetchText({ added: 20000, unreachable: [], more: ["https://a.invalid"] }, name),
    "Found 20000 older messages. office has more; Re-fetch again for the rest.");
});
