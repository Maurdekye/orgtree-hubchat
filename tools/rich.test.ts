// Rich messages (docs/rich-messages.md): the rules for callouts, highlights and spans. Pure rules,
// no DOM; the rendering is proved mounted by tools/proof-rich.mjs.
//   node --test tools/rich.test.ts
import { test } from "node:test";
import assert from "node:assert/strict";
import { calloutAt, calloutStart, highlightAt, highlightStart, spanAt, spanClassName, spanStart } from "../src/lib/rich.ts";

test("a callout: GitHub's five kinds, any case, an optional title, the quoted lines under it", () => {
  assert.deepEqual(calloutAt("> [!WARNING]\n> Deploys are frozen.\n> Until Monday.\nafter"),
    { raw: "> [!WARNING]\n> Deploys are frozen.\n> Until Monday.\n", kind: "warning", title: "", body: "Deploys are frozen.\nUntil Monday." });
  assert.deepEqual(calloutAt("> [!tip] Faster builds\n> Use `--release`."),
    { raw: "> [!tip] Faster builds\n> Use `--release`.", kind: "tip", title: "Faster builds", body: "Use `--release`." });
  for (const k of ["NOTE", "Important", "caution"]) assert.equal(calloutAt(`> [!${k}]`)?.kind, k.toLowerCase());
  // >no space, and a nested quote inside stays a quote
  assert.equal(calloutAt(">[!NOTE]\n>a\n>> b")?.body, "a\n> b");
});

test("not a callout: an unknown kind, a marker not at the quote's start, no quote", () => {
  for (const s of ["> [!TODO] x", "> see [!NOTE]", "[!NOTE] x", "> [NOTE] x", "    > [!NOTE] x", "text\n> [!NOTE]"])
    assert.equal(calloutAt(s), undefined, s);
});

test("a callout ends at the first unquoted line (no lazy continuation)", () => {
  assert.equal(calloutAt("> [!NOTE]\n> one\ntwo")?.body, "one");
});

test("where a callout starts", () => {
  assert.equal(calloutStart("> [!NOTE] x"), 0);
  assert.equal(calloutStart("para\n> [!CAUTION]\n> x"), 5);
  assert.equal(calloutStart("> a quote\n> [!NOTE] mid"), 10);
  assert.equal(calloutStart("a [!NOTE] in text"), undefined);
});

test("==highlight==", () => {
  assert.deepEqual(highlightAt("==ship it== now"), { raw: "==ship it==", text: "ship it" });
  assert.equal(highlightAt("==a==")?.text, "a");
  assert.equal(highlightAt("==**bold** too==")?.text, "**bold** too");
  for (const s of ["== a ==", "==a ==", "== a==", "===a===", "==a==b", "==a===", "==\n==", "====", "==a\nb=="])
    assert.equal(highlightAt(s), undefined, s);
});

test("comparisons and code-like text are never highlights", () => {
  for (const s of ["if a == b and c == d", "x==y==z", "a ===b=== c", "a == b==c", "foo==bar== baz"])
    assert.equal(highlightStart(s), undefined, s);
  assert.equal(highlightStart("see ==this== now"), 4);
  assert.equal(highlightStart("(==this==)"), 1);
});

test("[text]{.class}: only the listed classes", () => {
  assert.deepEqual(spanAt("[done]{.green} ok"), { raw: "[done]{.green}", text: "done", classes: ["green"] });
  assert.deepEqual(spanAt("[Big red]{.red .big}"), { raw: "[Big red]{.red .big}", text: "Big red", classes: ["red", "big"] });
  assert.deepEqual(spanAt("[see [1]]{.gray}")?.text, "see [1]");
  assert.deepEqual(spanAt("[x]{ .hl .hl }")?.classes, ["hl"]);
  for (const s of ["[x]{.pink}", "[x]{.red .onclick}", "[x]{red}", "[x]{#id}", "[x]{.red style=a}", "[x] {.red}", "[]{.red}", "[a\nb]{.red}", "[x](http://a){.red}", "[x]{.Red}"])
    assert.equal(spanAt(s), undefined, s);
});

test("where a span starts, skipping links, escapes and unknown classes", () => {
  assert.equal(spanStart("a [link](https://x) and [x]{.red}"), 24);
  assert.equal(spanStart("\\[x]{.red}"), undefined);
  assert.equal(spanStart("[x]{.nope} [y]{.big}"), 11);
  assert.equal(spanStart("no spans"), undefined);
});

test("a span's CSS classes come in a fixed order from the closed list", () => {
  assert.equal(spanClassName(["big", "red"]), "rx rx-red rx-big");
  assert.equal(spanClassName(["hl", "green"]), "rx rx-green rx-hl");
});
