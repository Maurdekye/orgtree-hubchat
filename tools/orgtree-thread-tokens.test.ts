// `@thread:<org>/<contact address>/<name>` references as chips (Hubchat 1.6.0; plan Amendment 2; docs/threads.md):
// the grammar, pinned to tools/orgtree-thread-tokens.json (this repository's fixture until Orgtree's own holds the
// cases), and when one is the READER'S OWN thread, which Hubchat opens itself on every platform.
//   node --test tools/orgtree-thread-tokens.test.ts
import { test } from "node:test";
import assert from "node:assert/strict";
import fs from "node:fs";
import {
  chipHtml, chipMention, chipOpen, chipOpenLabel, chipThread, NO_OREF_CONTEXT, orefAtStart, orefContext, orgMenuEntry, ownThread,
  parseOref, scanOrefs, THREAD_NOT_HERE, tokenChip,
} from "../src/lib/orgtreeRefs.ts";
import { validThread } from "../src/lib/chatkey.ts";
import { THREAD_NOT_HERE as LINK_NOT_HERE } from "../src/lib/threads.ts";

const fixture = JSON.parse(fs.readFileSync(new URL("./orgtree-thread-tokens.json", import.meta.url), "utf8"));
const older = JSON.parse(fs.readFileSync(new URL("./orgtree-ref-tokens.json", import.meta.url), "utf8"));

const ME = "pat.3f9c2a";
// an org's hub address is <org>.<username>.<fingerprint> (the mail hub's docs/mailserver-spec.md)
const ALPHA = "alpha.someone.1a2b3c";
const orgs = [{ slug: "alpha", name: "Alpha Works", address: ALPHA }];
const ctx = (over: Partial<Parameters<typeof orefContext>[0]> = {}) => orefContext({
  peer: ALPHA, peerKind: "org", peerName: "Alpha Works", outgoing: false, desktop: true, links: true, orgs,
  me: ME, threads: (name) => name === "release-notes" || name === "closed-one", ...over,
});
const OWN = "@thread:alpha/pat.3f9c2a/release-notes";

test("the grammar: the fixture, token by token and in prose", () => {
  let n = 0;
  for (const [token, want] of Object.entries(fixture.parse) as [string, null | Record<string, string>][]) {
    const got = parseOref(token);
    if (want === null) assert.equal(got, null, token);
    else {
      assert.ok(got, token);
      assert.deepEqual([got.kind, got.org, got.id, got.rest, got.token], [want.kind, want.org, want.id, want.contact + "/" + want.id, token], token);
    }
    n++;
  }
  for (const [text, want] of Object.entries(fixture.prose) as [string, [string, string][]][]) {
    assert.deepEqual(scanOrefs(text).map(({ ref }) => [ref.kind, `${ref.org}/${ref.rest}`]), want, text);
    n++;
  }
  assert.ok(n >= 40, `fixture rows: ${n}`);
  // the cases at the limits are the lengths they are meant to be
  const lengths = Object.keys(fixture.parse).map((t) => t.split("/")).filter((p) => p.length === 3);
  assert.ok(lengths.some((p) => p[2].length === 64 && fixture.parse[p.join("/")]), "a name of 64 is one");
  assert.ok(lengths.some((p) => p[2].length === 65 && fixture.parse[p.join("/")] === null), "a name of 65 is none");
  assert.ok(lengths.some((p) => p[1].length === 128 && fixture.parse[p.join("/")]), "an address of 128 is one");
  assert.ok(lengths.some((p) => p[1].length === 129 && fixture.parse[p.join("/")] === null), "an address of 129 is none");
});

test("Orgtree's own fixture reads as before: the thread form changes no other token", () => {
  for (const [token, want] of Object.entries(older.parse) as [string, null | Record<string, string>][]) {
    const got = parseOref(token);
    if (want === null) assert.equal(got, null, token);
    else assert.deepEqual([got?.kind, got?.org, got?.id], [want.kind, want.org, want.id], token);
  }
  for (const [text, want] of Object.entries(older.prose) as [string, [string, string][]][])
    assert.deepEqual(scanOrefs(text).map(({ ref }) => [ref.kind, `${ref.org}/${ref.rest}`]), want, text);
});

test("a reference's name is a thread's name, by the app's own rule", () => {
  const names = ["a", "0", "release-notes", "q4-2026-plan", "a".repeat(64), "a".repeat(63) + "-b", "", "-a", "a-", "a--b", "Release", "release notes",
    "a_b", "a/b", "é", "a".repeat(65), "a".repeat(64) + "-b", "a-".repeat(32) + "a", "a-".repeat(32) + "ab"];
  for (const name of names) assert.equal(parseOref("@thread:alpha/pat.3f9c2a/" + name) !== null, validThread(name), JSON.stringify(name));
  assert.equal(orefAtStart("@thread:alpha/pat.3f9c2a/notes, then more")?.token, "@thread:alpha/pat.3f9c2a/notes");
  assert.equal(orefAtStart("@thread:alpha/pat.3f9c2a/notes/extra"), null);
  assert.equal(orefAtStart("x @thread:alpha/pat.3f9c2a/notes"), null);
});

test("the reader's own thread with the message's org opens in Hubchat, on every platform", () => {
  const ref = parseOref(OWN)!;
  assert.deepEqual(ownThread(ref, ctx()), { contact: ALPHA, thread: "release-notes", known: true });
  assert.deepEqual(chipThread(OWN, ctx()), { contact: ALPHA, thread: "release-notes", known: true });
  const chip = tokenChip(ref, ctx());
  assert.deepEqual(chip, { mark: "thread", token: OWN, org: "alpha", hidden: "@thread:alpha/pat.3f9c2a/", id: "release-notes", open: true,
    title: "Thread release-notes · Open in Hubchat" });
  assert.match(chipHtml(chip), /^<a class="oref k-thread on" data-oref="@thread:alpha\/pat\.3f9c2a\/release-notes" title="Thread release-notes · Open in Hubchat" tabindex="0" role="link"><svg class="omark"[^>]*><path d="M20 10V8[^"]*"\/><\/svg><span class="otok">@thread:alpha\/pat\.3f9c2a\/<\/span>release-notes<\/a>$/);
  // it is Hubchat's to open: never an orgtree:// link, also on the PC that runs the org
  assert.equal(chipOpen(OWN, ctx()), null);
  // a phone, a PC without Orgtree, a message I sent to the org, a closed thread: the same
  for (const over of [{ desktop: false }, { links: false, orgs: [] }, { outgoing: true }]) {
    assert.deepEqual(chipThread(OWN, ctx(over)), { contact: ALPHA, thread: "release-notes", known: true }, JSON.stringify(over));
    assert.equal(tokenChip(ref, ctx(over)).open, true, JSON.stringify(over));
    assert.equal(chipOpen(OWN, ctx(over)), null);
  }
  assert.equal(chipThread("@thread:alpha/pat.3f9c2a/closed-one", ctx())?.known, true, "open or closed: it is there");
  // a copy is the token as written
  assert.equal(chipMention(OWN, "release-notes"), OWN);
});

test("an own thread this device does not have is a muted chip that says so: nothing opens in its place", () => {
  const token = "@thread:alpha/pat.3f9c2a/not-here";
  const ref = parseOref(token)!;
  assert.deepEqual(chipThread(token, ctx()), { contact: ALPHA, thread: "not-here", known: false });
  const chip = tokenChip(ref, ctx());
  assert.deepEqual([chip.open, chip.title, chip.mark], [false, THREAD_NOT_HERE, "thread"]);
  assert.equal(chipHtml(chip), '<a class="oref k-thread" data-oref="@thread:alpha/pat.3f9c2a/not-here" title="That thread isn&#39;t on this device.">'
    + '<svg class="omark" viewBox="0 0 24 24" aria-hidden="true"><path d="M20 10V8h-4V4h-2v4h-4V4H8v4H4v2h4v4H4v2h4v4h2v-4h4v4h2v-4h4v-2h-4v-4h4zm-6 4h-4v-4h4v4z"/></svg>'
    + '<span class="otok">@thread:alpha/pat.3f9c2a/</span>not-here</a>');
  assert.equal(chipOpen(token, ctx()), null, "not Orgtree's either: no fallback");
  assert.equal(THREAD_NOT_HERE, LINK_NOT_HERE, "a chip and a link say the same of a thread that is not here");
  // the catalog not read yet (nothing known): the same muted chip
  assert.equal(chipThread(OWN, ctx({ threads: () => false }))?.known, false);
});

test("the org is the message's org by its hub address: <org>.<username>.<fingerprint>, or <org>.<tag>", () => {
  const own = (peer: string, token = OWN) => !!chipThread(token, ctx({ peer }));
  assert.equal(own("alpha.someone.1a2b3c"), true);
  assert.equal(own("alpha.1a2b3c"), true, "two parts");
  assert.equal(own("alpha.some.one.1a2b3c"), true, "a username with a dot of its own");
  assert.equal(own("alpha-two.someone.1a2b3c"), false, "another org");
  assert.equal(own("beta.someone.1a2b3c"), false);
  assert.equal(own("alpha"), false, "an address without a dot names no org");
  assert.equal(own("someone.alpha.1a2b3c"), false, "the org is the first part, not any part");
  assert.equal(own("alpha.someone.1a2b3c", "@thread:alpha-two/pat.3f9c2a/release-notes"), false);
});

test("any other thread reference is Orgtree's chip, as the other kinds are", () => {
  // another contact's thread with this org (an agent tells me about it): opens in Orgtree on the PC that runs the org
  const theirs = "@thread:alpha/kim.19ac02/release-notes";
  assert.equal(chipThread(theirs, ctx()), null);
  assert.deepEqual(tokenChip(parseOref(theirs)!, ctx()), { mark: "thread", token: theirs, org: "alpha", hidden: "@thread:alpha/kim.19ac02/", id: "release-notes", open: true,
    title: "Thread alpha/kim.19ac02/release-notes · Open in Orgtree" });
  assert.deepEqual(chipOpen(theirs, ctx()), { org: "alpha", token: theirs });
  assert.equal(chipOpenLabel(theirs), "thread");
  assert.deepEqual(orgMenuEntry(theirs, ctx()), { label: "Open Alpha Works in Orgtree", org: "alpha", title: "" });
  // elsewhere it is muted, with the usual hint
  const phone = tokenChip(parseOref(theirs)!, ctx({ desktop: false }));
  assert.deepEqual([phone.open, phone.title], [false, "Opens in Orgtree on the PC that runs Alpha Works"]);
  assert.equal(chipOpen(theirs, ctx({ desktop: false })), null);
  // my own address, but another org's thread than the message's org: not mine to open here
  const other = "@thread:beta/pat.3f9c2a/release-notes";
  assert.equal(chipThread(other, ctx()), null);
  assert.equal(tokenChip(parseOref(other)!, ctx()).title, "Opens in Orgtree on the PC that runs beta");
  // between people there is no org: nothing is anyone's own
  const people = ctx({ peer: "kim.19ac02", peerKind: "person", peerName: "Kim" });
  assert.equal(people.mine, null);
  assert.equal(chipThread(OWN, people), null);
  assert.equal(chipThread(OWN, NO_OREF_CONTEXT), null);
  // without my address or the catalog (a preview): no reference is the reader's own
  assert.equal(chipThread(OWN, ctx({ me: undefined })), null);
  assert.equal(chipThread(OWN, ctx({ threads: undefined })), null);
  // other kinds are untouched by any of it
  assert.equal(chipThread("@item:alpha/fix-login", ctx()), null);
  assert.deepEqual(chipOpen("@item:alpha/fix-login", ctx()), { org: "alpha", token: "@item:alpha/fix-login" });
});
