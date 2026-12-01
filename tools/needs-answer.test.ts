import test from "node:test";
import assert from "node:assert/strict";
import { needsAnswerLabel, rowClick } from "../src/lib/asks.ts";

test("the label counts the questions awaiting an answer", () => {
  assert.equal(needsAnswerLabel(1), "1 question needs your answer");
  assert.equal(needsAnswerLabel(2), "2 questions need your answer");
});

test("a click on a chat with a pending question shows its oldest card", () => {
  assert.deepEqual(rowClick({ needs_answer: 2, first_question: "q1" }, true), { to: "question", id: "q1" });
});

test("a click opens the chat plainly when nothing is pending, no card is known or the screen cannot show it", () => {
  assert.deepEqual(rowClick({ needs_answer: 0, first_question: null }, true), { to: "open" });
  assert.deepEqual(rowClick({ needs_answer: 1, first_question: null }, true), { to: "open" });
  assert.deepEqual(rowClick({ needs_answer: 1 }, true), { to: "open" });
  assert.deepEqual(rowClick({ needs_answer: 1, first_question: "q1" }, false), { to: "open" });
});

// USER 2026-12-01 21:36Z mcd6d38223584 "if a new message arrives in a chat i dont have focused and i click on it, it
// should show the message": new unread messages win over the oldest pending card, which may be far above them.
test("a click on a chat with unread messages opens it at them, even with a question pending", () => {
  assert.deepEqual(rowClick({ needs_answer: 1, first_question: "q1", unread: 1 }, true), { to: "open" });
  assert.deepEqual(rowClick({ needs_answer: 2, first_question: "q1", unread: 3 }, true), { to: "open" });
  assert.deepEqual(rowClick({ needs_answer: 1, first_question: "q1", unread: 0 }, true), { to: "question", id: "q1" });
});
