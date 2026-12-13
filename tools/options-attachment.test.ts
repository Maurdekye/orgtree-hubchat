// Red/green unit & contract tests for Hubchat 1.8.0 "Options" attachment
// (docket hubchat-options-attachment-people-can-ask-questi).
import assert from "node:assert/strict";
import { existsSync, readFileSync } from "node:fs";
import { registerHooks } from "node:module";
import { test } from "node:test";
import { toMessage } from "../src/lib/outgoing.ts";
import { composerAttachEntries } from "../src/lib/photo.ts";
import type { Message, NewOutgoing } from "../src/api";

// Allow Node's native TS loader to resolve extensionless relative imports in src/lib/*.ts (e.g. "./replies")
registerHooks({
  resolve(specifier, context, nextResolve) {
    if (specifier.startsWith(".") && !/\.[a-z]+$/i.test(specifier)) {
      try {
        return nextResolve(specifier + ".ts", context);
      } catch {
        // fall through to default resolution
      }
    }
    return nextResolve(specifier, context);
  },
});

const { answerNotes, cardStates, pickedFor } = await import("../src/lib/questions.ts");

const repoFile = (rel: string) => new URL("../" + rel, import.meta.url);
const readRepo = (rel: string) => readFileSync(repoFile(rel), "utf8");

function msg(over: Partial<Message> = {}): Message {
  return {
    id: "m1",
    peer: "org.111111",
    outgoing: false,
    hub: "http://hub.invalid",
    body: "",
    kind: null,
    reply_to: null,
    sent_at: null,
    received_at: "2026-12-13T10:00:00.000Z",
    created_at: "2026-12-13T10:00:00.000Z",
    state: "received",
    fetched_at: null,
    delivered_at: null,
    read_at: null,
    error: null,
    seen: true,
    attachments: [],
    ...over,
  };
}

test("optionsDraft validates 0-option plain questions, 2-10 preset options, Unicode length, duplicates, and META_MAX", async () => {
  const url = repoFile("src/lib/optionsDraft.ts");
  assert.ok(existsSync(url), "src/lib/optionsDraft.ts must exist");
  const mod = await import(url.href);

  // 0 options (and blank-only rows) -> valid open question
  const openEmpty = mod.validateOptionsDraft({ options: [], multiple: false });
  assert.equal(openEmpty.valid, true);
  assert.equal(openEmpty.question, null);
  const openBlanks = mod.validateOptionsDraft({ options: ["  ", ""], multiple: true });
  assert.equal(openBlanks.valid, true);
  assert.equal(openBlanks.question, null);

  // 1 filled option -> invalid
  const one = mod.validateOptionsDraft({ options: ["Only one", "  "], multiple: false });
  assert.equal(one.valid, false);
  assert.match(one.error ?? "", /2 options/i);

  // 2-10 valid options (trimmed)
  const two = mod.validateOptionsDraft({ options: ["  Ship tonight  ", "Wait until Monday"], multiple: true });
  assert.equal(two.valid, true);
  assert.deepEqual(two.question, { options: ["Ship tonight", "Wait until Monday"], multiple: true });

  // 11 filled options -> invalid
  const eleven = mod.validateOptionsDraft({
    options: Array.from({ length: 11 }, (_, i) => `Opt ${i + 1}`),
    multiple: false,
  });
  assert.equal(eleven.valid, false);

  // 100 Unicode scalar values (emoji surrogate pairs!) must pass; 101 must fail
  const hundredEmoji = "🚀".repeat(100);
  const emojiOk = mod.validateOptionsDraft({ options: [hundredEmoji, "Later"], multiple: false });
  assert.equal(emojiOk.valid, true, "100 emoji codepoints must pass (char count, not UTF-16 code units)");
  const emojiOver = mod.validateOptionsDraft({ options: ["🚀".repeat(101), "Later"], multiple: false });
  assert.equal(emojiOver.valid, false, "101 codepoints must fail");

  // Case-insensitive duplicate detection
  const dup = mod.validateOptionsDraft({ options: ["Beta", "beta"], multiple: false });
  assert.equal(dup.valid, false);
  assert.equal(dup.rowErrors[1], "Options must be different");

  // Control characters rejected
  const ctrl = mod.validateOptionsDraft({ options: ["Good", "Bad\u0007bell"], multiple: false });
  assert.equal(ctrl.valid, false);

  // Paste sanitization collapses newlines/tabs cleanly
  assert.deepEqual(mod.splitPastedOptions("First\r\nSecond\n\nThird"), ["First", "Second", "Third"]);

  // Suffix formatting & byte length match Hubchat core's options_text
  assert.equal(
    mod.optionsSuffix({ options: ["Beta", "Stable"], multiple: false }),
    "\n\nPick one:\n1. Beta\n2. Stable",
  );
  assert.equal(
    mod.optionsSuffix({ options: ["Beta", "Stable"], multiple: true }),
    "\n\nPick one or more:\n1. Beta\n2. Stable",
  );

  // META_MAX check catches extreme 4-byte Unicode overflow (> 4096 bytes)
  const giant = Array.from({ length: 10 }, (_, i) => `${i}` + "🚀".repeat(99));
  const fits = mod.optionsMetaFits({ options: giant, multiple: true });
  assert.equal(fits, false, "10 x 100-codepoint 4-byte options exceed 4096-byte hub meta limit");
});

test("composerAttachEntries includes Options / Edit options with ballot icon after New Sketch", () => {
  const noop = () => {};
  const desktop = composerAttachEntries({
    showTakePhoto: false,
    onAttach: noop,
    onTakePhoto: noop,
    onSketch: noop,
    onOptions: noop,
    hasOptions: false,
  } as Parameters<typeof composerAttachEntries>[0]);
  assert.deepEqual(
    desktop.map((e) => [e.label, e.icon]),
    [
      ["Attach files", "upload"],
      ["New Sketch", "edit"],
      ["Options", "ballot"],
    ],
  );

  const mobileEdit = composerAttachEntries({
    showTakePhoto: true,
    onAttach: noop,
    onTakePhoto: noop,
    onSketch: noop,
    onOptions: noop,
    hasOptions: true,
  } as Parameters<typeof composerAttachEntries>[0]);
  assert.deepEqual(
    mobileEdit.map((e) => [e.label, e.icon]),
    [
      ["Attach files", "upload"],
      ["Take a photo", "camera"],
      ["New Sketch", "edit"],
      ["Edit options", "ballot"],
    ],
  );
});

test("pickedFor highlights exact 'Answer: <opt>' replies from agents without meta.answers (Decision 4b)", () => {
  const singleCard = { options: ["Yes, ship it", "Hold back"], multiple: false };
  const multiCard = { options: ["Windows", "Linux", "Android", "Yes, ship it"], multiple: true };

  // Single choice, including an option with a comma in its label!
  const singleReply = msg({ id: "a1", reply_to: "q1", body: "Answer: Yes, ship it" });
  assert.deepEqual(pickedFor(singleReply, "q1", singleCard), ["Yes, ship it"]);

  // Multiple choice with comma-separated options (including one containing a comma!)
  const multiReply = msg({ id: "a2", reply_to: "q2", body: "Answer: Android, Yes, ship it" });
  assert.deepEqual(pickedFor(multiReply, "q2", multiCard), ["Android", "Yes, ship it"]);

  // Single-choice card must NOT accept multiple picks in plain text
  const multiOnSingle = msg({ id: "a3", reply_to: "q1", body: "Answer: Yes, ship it, Hold back" });
  assert.equal(pickedFor(multiOnSingle, "q1", singleCard), null);

  // Prose / extra line / non-matching label must NOT falsely highlight a button
  const prose = msg({ id: "a4", reply_to: "q1", body: "Answer: Yes, ship it\nActually no, hold back" });
  assert.equal(pickedFor(prose, "q1", singleCard), null);
  const unknown = msg({ id: "a5", reply_to: "q1", body: "Answer: Something else" });
  assert.equal(pickedFor(unknown, "q1", singleCard), null);

  // Multi-reply without meta.answers is ambiguous across targets -> null
  const multiTarget = msg({ id: "a6", reply_to: "q1", replies: ["q1", "q2"], body: "Answer: Hold back" });
  assert.equal(pickedFor(multiTarget, "q1", singleCard), null);

  // End-to-end cardStates settles outgoing user question with agent's plain Answer: reply
  const outgoingCard = msg({
    id: "q-out",
    outgoing: true,
    kind: "question",
    body: "Ship tonight?",
    question: singleCard,
    received_at: "2026-12-13T10:00:00.000Z",
  });
  const agentReply = msg({
    id: "a-agent",
    outgoing: false,
    reply_to: "q-out",
    body: "Answer: Yes, ship it",
    received_at: "2026-12-13T10:01:00.000Z",
  });
  const st = cardStates([outgoingCard, agentReply]).get("q-out");
  assert.equal(st?.st, "answered");
  if (st?.st === "answered") {
    assert.deepEqual(st.picked, ["Yes, ship it"]);
  }

  // Overlapping comma-containing option labels: ["A", "B", "A, B"] with multiple=true.
  // "Answer: A, B, A" has exactly one legal distinct-label decomposition (["A, B", "A"]).
  const overlapCard = { options: ["A", "B", "A, B"], multiple: true };
  const overlapReordered = { options: ["A, B", "A", "B"], multiple: true };
  const overlapReply = msg({ id: "a-ov1", outgoing: false, reply_to: "q-ov", body: "Answer: A, B, A", received_at: "2026-12-13T10:02:00.000Z" });
  assert.deepEqual(pickedFor(overlapReply, "q-ov", overlapCard), ["A", "A, B"]);
  assert.deepEqual(pickedFor(overlapReply, "q-ov", overlapReordered), ["A, B", "A"]);

  const overlapOutgoing = msg({
    id: "q-ov",
    outgoing: true,
    kind: "question",
    body: "Pick overlapping",
    question: overlapCard,
    received_at: "2026-12-13T10:00:00.000Z",
  });
  const ovStates = cardStates([overlapOutgoing, overlapReply]);
  const ovSt = ovStates.get("q-ov");
  assert.equal(ovSt?.st, "answered");
  if (ovSt?.st === "answered") {
    assert.deepEqual(ovSt.picked, ["A", "A, B"]);
  }
  const ovNotes = answerNotes([overlapOutgoing, overlapReply], ovStates).get("a-ov1");
  assert.deepEqual(ovNotes, [{ id: "q-ov", picked: ["A", "A, B"], skipped: false, counted: true }]);

  // Both orderings of all three options yield the same unique option subset -> valid
  const allThree = msg({ id: "a-ov2", reply_to: "q-ov", body: "Answer: A, B, A, B" });
  assert.deepEqual(pickedFor(allThree, "q-ov", overlapCard), ["A", "B", "A, B"]);

  // Reversed non-overlapping pair -> valid
  const revPair = msg({ id: "a-ov3", reply_to: "q-ov", body: "Answer: B, A" });
  assert.deepEqual(pickedFor(revPair, "q-ov", overlapCard), ["A", "B"]);

  // Duplicate option remains invalid
  const dupOpt = msg({ id: "a-ov4", reply_to: "q-ov", body: "Answer: A, A" });
  assert.equal(pickedFor(dupOpt, "q-ov", overlapCard), null);

  // Ambiguous plain reply ("A" + "B" vs "A, B") returns null regardless of option order;
  // structured meta.answers and single-choice cards still resolve unambiguously.
  const ambig = msg({ id: "a-ov5", reply_to: "q-ov", body: "Answer: A, B" });
  assert.equal(pickedFor(ambig, "q-ov", overlapCard), null);
  assert.equal(pickedFor(ambig, "q-ov", overlapReordered), null);
  assert.deepEqual(pickedFor(ambig, "q-ov", { options: ["A", "B", "A, B"], multiple: false }), ["A, B"]);
  const structured = msg({ id: "a-ov6", reply_to: "q-ov", body: "Answer: A, B", answers: [{ question: "q-ov", picked: ["A, B"] }] });
  assert.deepEqual(pickedFor(structured, "q-ov", overlapCard), ["A, B"]);
});

test("toMessage preserves outgoing question metadata and answers.ts/cancelsend.ts wire draft_question", () => {
  const out: NewOutgoing = {
    id: "m-q",
    peer: "pat.111111",
    body: "Which one?",
    kind: "question",
    question: { options: ["Alpha", "Beta"], multiple: true },
  } as NewOutgoing;
  const localMsg = toMessage({ msg: out, phase: "sending", error: null, at: "2026-12-13T10:00:00Z", sent: false });
  assert.equal(localMsg.kind, "question");
  assert.deepEqual(localMsg.question, { options: ["Alpha", "Beta"], multiple: true });

  const answersSrc = readRepo("src/lib/answers.ts");
  assert.match(answersSrc, /draft_question/, "answers.ts must persist and restore draft_question");
  const cancelSrc = readRepo("src/lib/cancelsend.ts");
  assert.match(cancelSrc, /kind:\s*d\.kind/, "cancelsend.ts draftToOutgoing must preserve kind");
  assert.match(cancelSrc, /question:\s*d\.question/, "cancelsend.ts draftToOutgoing must preserve question");
});

test("UI contracts: Attach tooltip, Waiting for answer, outgoing lockdown visibility, grouping, and ChatList preview", () => {
  const composer = readRepo("src/components/Composer.tsx");
  assert.match(composer, /title="Attach"\s+aria-label="Attach"/, "paperclip tooltip and aria-label must be 'Attach'");
  assert.ok(!composer.includes('title="Attach or sketch"'), "old 'Attach or sketch' tooltip must be replaced");

  const mv = readRepo("src/components/MessageView.tsx");
  assert.match(mv, /Waiting for answer/, "open outgoing cards must display 'Waiting for answer'");
  assert.match(mv, /m\.outgoing\s*\|\|\s*answerOptionsShown/, "outgoing card options stay visible during lockdown");

  const conv = readRepo("src/components/Conversation.tsx");
  assert.ok(!conv.includes('(!m.outgoing && m.kind === "question")'), "outgoing questions must also start fresh bubble group");

  const cl = readRepo("src/components/ChatList.tsx");
  assert.match(cl, /className="you">You:<\/span>[\s\S]{0,120}m\.kind === "question"[\s\S]{0,80}Question ·/, "ChatList must show You: Question · for outgoing questions");
});
