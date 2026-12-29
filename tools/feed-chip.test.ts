// A feed mention's chip (Hubchat 1.9.0, Mail hub feeds; design rev 14 section 5.5, feeds-mockup.html section 5): what
// it says, its hover, when it opens, and its outline with pointed ends. Pure checks, no DOM:
//   node --test tools/feed-chip.test.ts
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { FEED_REASONS, feedChipHtml, feedChipView, parseFeedToken } from "../src/lib/feedRefs.ts";
import * as feedRefs from "../src/lib/feedRefs.ts";
import { HEX_MASK_URL } from "../src/lib/hexagon.ts";

const read = (p: string) => readFileSync(new URL("../" + p, import.meta.url), "utf8").replace(/\r\n/g, "\n");
function rules(css: string, selector: string): string {
  const out: string[] = [];
  for (const m of css.replace(/\/\*[\s\S]*?\*\//g, "").matchAll(/([^{}]+)\{([^{}]*)\}/g)) {
    if (m[1]!.split(",").map((s) => s.trim()).includes(selector)) out.push(m[2]!);
  }
  return out.join(";");
}
const decl = (body: string, prop: string): string | null => {
  const all = [...body.matchAll(new RegExp("(?:^|[;\\s])" + prop.replace(/[-]/g, "\\-") + "\\s*:\\s*([^;]+)", "g"))];
  return all.length ? all[all.length - 1]![1]!.trim() : null;
};
const fixture = JSON.parse(readFileSync(new URL("./feed-mention-fixture.json", import.meta.url), "utf8"));

const tok = parseFeedToken("@feed:96f6f426/shop-app")!;
const hubName = (url: string | null) => (url === "https://studio.example" ? "Studio" : url ?? "");
const ref = (over: Record<string, unknown>) => ({ mention: tok.token, status: "found", key: "#96f6f426-1c2b-4a5d-9e8f-0123456789ab/shop-app", hub: "https://studio.example", name: null, picture: null, reason: null, ...over }) as Parameters<typeof feedChipView>[1];

test("md's markup for a feed token: an Orgtree-chip link that carries the token and shows it as written", () => {
  assert.equal(feedChipHtml(tok), '<a class="oref fref" data-oref="@feed:96f6f426/shop-app">@feed:96f6f426/shop-app</a>');
  const bare = parseFeedToken("@feed:build")!;
  assert.equal(feedChipHtml(bare), '<a class="oref fref" data-oref="@feed:build">@feed:build</a>');
});

test("before the core answered there is no chip: the mention stays as written", () => {
  assert.equal(feedChipView(tok, undefined, hubName), null);
});

test("a feed that opens: its display name, else #slug; hover on one line, as every chip's: #slug · via the hub · Open feed", () => {
  const named = feedChipView(tok, ref({ name: "Shop app" }), hubName)!;
  assert.deepEqual(named, { open: true, text: "Shop app", initialsOf: "Shop app", title: "#shop-app · via Studio · Open feed", key: ref({}).key, hub: "https://studio.example", slug: "shop-app" });
  const plain = feedChipView(tok, ref({}), hubName)!;
  assert.equal(plain.text, "#shop-app");
  assert.equal(plain.initialsOf, "shop-app", "initials come from the slug when there is no name");
  assert.equal(plain.title, "#shop-app · via Studio · Open feed");
});

test("a feed that can't open: muted, the reason on hover, opens nothing", () => {
  for (const [status, reason] of [["missing", FEED_REASONS.missing], ["unreachable", FEED_REASONS.no_hub], ["ambiguous", FEED_REASONS.ambiguous]] as const) {
    const v = feedChipView(tok, ref({ status, key: null, hub: null }), hubName)!;
    assert.equal(v.open, false, status);
    assert.equal(v.text, "#shop-app", status);
    assert.equal(v.title, reason, status + ": the fixture's words when the core gives none");
  }
  // the core's own reason wins
  assert.equal(feedChipView(tok, ref({ status: "missing", key: null, reason: "The hub says no." }), hubName)!.title, "The hub says no.");
  // a gone feed keeps the last name this device knew
  const gone = feedChipView(tok, ref({ status: "gone", name: "Shop app", reason: "This feed was removed by the hub's operator." }), hubName)!;
  assert.equal(gone.open, false);
  assert.equal(gone.text, "Shop app");
  assert.equal(gone.title, "This feed was removed by the hub's operator.");
  assert.equal(FEED_REASONS.no_hub, fixture._reasons.no_hub);
  assert.equal(FEED_REASONS.ambiguous, fixture._reasons.ambiguous);
  assert.equal(FEED_REASONS.missing, fixture._reasons.missing);
});

test("the chip's outline: a stretched hexagon whose points have the hexagon's own 120-degree corner", () => {
  const css = read("src/styles/base.css");
  const on = rules(css, ".bubble a.oref.fref.on"), off = rules(css, ".bubble a.oref.fref.off");
  const onIn = rules(css, ".bubble a.oref.fref.on::before"), offIn = rules(css, ".bubble a.oref.fref.off::before");
  const OUTER = ".46em 0, calc(100% - .46em) 0, 100% 50%, calc(100% - .46em) 100%, .46em 100%, 0 50%";
  assert.equal(decl(on, "clip-path"), "polygon(" + OUTER + ")");
  for (const [name, body] of [["on", on], ["off", off]] as const) {
    assert.equal(decl(body, "height"), "1.6em", name);
    assert.equal(decl(body, "padding"), "0 .8em 0 .65em", name);
    assert.equal(decl(body, "font-size"), ".92em", name);
    assert.equal(decl(body, "display"), "inline-flex", name);
    assert.equal(decl(body, "vertical-align"), "middle", name);
    assert.equal(decl(body, "text-decoration"), "none", name + ": no link underline on a chip");
  }
  // the point: .46em in, half of 1.6em up and down: each edge 60 degrees off the horizontal, 120 at the point
  const angle = 2 * Math.atan2(0.8, 0.46) * 180 / Math.PI;
  assert.ok(Math.abs(angle - 120) < 0.5, "corner " + angle.toFixed(2));
  // open: the mockup's two stacked cuts, the outer showing 1px around the inner
  assert.equal(decl(onIn, "inset"), "1px", "a 1 px outline");
  assert.equal(decl(onIn, "clip-path"), "polygon(.45em 0, calc(100% - .45em) 0, 100% 50%, calc(100% - .45em) 100%, .45em 100%, 0 50%)");
  assert.equal(decl(on, "background"), "var(--k-feed)");
  assert.equal(decl(on, "color"), "var(--k-feed)");
  assert.equal(decl(onIn, "background"), "var(--k-feed-bg)");
  // can't open (K23): the same outline with NO fill, so whatever it sits on shows through: one ring, the outer cut
  // minus the same inner cut (even-odd), in the line colour; --dim text; in an outgoing bubble both --out-dim
  const INNER = "calc(1px + .45em) 1px, calc(100% - 1px - .45em) 1px, calc(100% - 1px) 50%, calc(100% - 1px - .45em) calc(100% - 1px), calc(1px + .45em) calc(100% - 1px), 1px 50%";
  assert.equal(decl(off, "background"), "none");
  assert.equal(decl(off, "clip-path"), "none");
  assert.equal(decl(off, "color"), "var(--dim)");
  assert.equal(decl(offIn, "inset"), "0");
  assert.equal(decl(offIn, "background"), "var(--line)");
  assert.equal(decl(offIn, "clip-path"), "polygon(evenodd, " + OUTER + ", .46em 0, calc(1px + .45em) 1px, " + INNER + ", calc(1px + .45em) 1px, .46em 0)");
  const outOff = rules(css, ".msg.out .bubble a.oref.fref.off"), outOffIn = rules(css, ".msg.out .bubble a.oref.fref.off::before");
  assert.equal(decl(outOff, "color"), "var(--out-dim)");
  assert.equal(decl(outOffIn, "background"), "var(--out-dim)");
  assert.equal(decl(on, "cursor"), "pointer");
  assert.equal(decl(off, "cursor"), "default");
  // in an outgoing bubble an open chip keeps the feed tint: the contact chip's `.msg.out .bubble a.oref.on` (color:
  // inherit) is more specific than `.bubble a.oref.fref.on`, so the outgoing chip has its own rule (the mounted proof,
  // tools/feeds-b2-entry.tsx, reads the computed colour)
  assert.equal(decl(rules(css, ".msg.out .bubble a.oref.fref.on"), "color"), "var(--k-feed)");
});

test("inside the chip: the small hexagon avatar at text size, the name drawn by CSS, the token kept for copying", () => {
  const css = read("src/styles/base.css");
  const url = 'url("' + HEX_MASK_URL + '")';
  const fav = rules(css, ".fref .fav");
  assert.equal(decl(fav, "width"), "1.25em");
  assert.equal(decl(fav, "height"), "1.25em");
  assert.equal(decl(fav, "background"), "var(--k-feed)");
  assert.equal(decl(fav, "mask-image"), url, "the list's hexagon");
  assert.equal(decl(fav, "-webkit-mask-image"), url);
  const letters = rules(css, ".fref .fav::before");
  assert.equal(decl(letters, "content"), "attr(data-initials)", "letters from CSS: a copied selection picks none up");
  assert.equal(decl(letters, "font-size"), ".5em");
  assert.equal(decl(letters, "color"), "var(--k-feed-bg)");
  assert.equal(decl(rules(css, ".fref .fname::before"), "content"), "attr(data-name)");
  const tokRule = rules(css, ".bubble a.oref .otok");
  assert.equal(decl(tokRule, "position"), "absolute", "the token as written stays in the DOM, out of sight");
  assert.equal(decl(rules(css, ".fref .fmark.mdot"), "background"), "var(--faint)", "the grey dot of a mention that can't open");
});

// ---------------------------------------------------------------- the plain-text fallback (design 5.5)
import { feedsAsText } from "../src/lib/feedRefs.ts";

test("where no chip can be shown (a list preview), a mention reads as the feed's display name, else #slug", () => {
  const feeds = [
    { hub_id: "96f6f426-1c2b-4a5d-9e8f-0123456789ab", slug: "shop-app", name: "Shop app" },
    { hub_id: "96f6f426-1c2b-4a5d-9e8f-0123456789ab", slug: "release-notes", name: null },
  ];
  assert.equal(feedsAsText("See @feed:96f6f426/shop-app and @feed:96f6f426/release-notes.", feeds), "See Shop app and #release-notes.");
  assert.equal(feedsAsText("Also @feed:3e7a9b10/build and @feed:design", feeds), "Also #build and #design", "a feed this device doesn't have: #slug");
  assert.equal(feedsAsText("a 12-digit @feed:96f6f4261c2b/shop-app", feeds), "a 12-digit Shop app");
  const own = [{ ...feeds[0]!, mention: "@feed:star-hub/shop-app" }];
  assert.equal(feedsAsText("@feed:star-hub/shop-app, @feed:any_96f6f4/shop-app, @feed:96f6f426/shop-app", own), "Shop app, Shop app, Shop app");
  assert.equal(feedsAsText("@feed:other-hub/shop-app", own), "#shop-app", "another hub's name");
  assert.equal(feedsAsText("x@feed:96f6f426/shop-app stays", feeds), "x@feed:96f6f426/shop-app stays", "not a token: as written");
  assert.equal(feedsAsText("no mentions here", feeds), "no mentions here");
});

// ---------------------------------------------------------------- a chip whose feed is gone by the time it is clicked

test("a click on a chip whose feed was removed meanwhile says so, in the core's words", async () => {
  // a gone ref the core gave no reason for: the same words on hover
  assert.equal(feedChipView(tok, ref({ status: "gone", reason: null }), hubName)!.title, "This feed was removed by the hub's operator.");
  const { feedOpenFailText } = await import("../src/lib/feedRefs.ts") as unknown as { feedOpenFailText: (r: { result: string; reason?: string }) => string };
  assert.equal((FEED_REASONS as Record<string, string>).gone, "This feed was removed by the hub's operator.");
  assert.equal(feedOpenFailText({ result: "gone" }), "This feed was removed by the hub's operator.", "not the missing words");
  assert.equal(feedOpenFailText({ result: "missing" }), "No feed with that name on your hubs.", "a toast's sentence");
  assert.equal(feedOpenFailText({ result: "unavailable", reason: "The hub is offline." }), "The hub is offline.");
});

test("a reason shown as a toast is a sentence, as for contacts; the hover keeps the fixture's words", () => {
  const toastText = (feedRefs as Record<string, unknown>).feedToastText as ((s: string) => string) | undefined;
  assert.equal(typeof toastText, "function", "feedRefs.ts exports feedToastText");
  assert.equal(toastText!(FEED_REASONS.missing), "No feed with that name on your hubs.");
  assert.equal(toastText!(FEED_REASONS.no_hub), "Not on a hub you're connected to.");
  assert.equal(toastText!(FEED_REASONS.ambiguous), "Matches more than one of your hubs.");
  assert.equal(toastText!(FEED_REASONS.gone), FEED_REASONS.gone, "already a sentence");
  assert.equal(toastText!("That feed's hub isn't connected on this device."), "That feed's hub isn't connected on this device.");
  assert.equal(FEED_REASONS.missing, fixture._reasons.missing, "the fixture's words stay");
});

test("a found chip shows the feed as the list holds it; anything else keeps the core's answer (alpha.5 report)", () => {
  const PIC = { revision: "r2", sha256: "abc" };
  const key = "#96f6f426-1c2b-4a5d-9e8f-0123456789ab/shop-app";
  const core = ref({ name: "Old name", picture: null }) as Parameters<typeof feedRefs.heldFeedRef>[0] & { picture: unknown };
  assert.deepEqual(feedRefs.heldFeedRef(core, { key, name: "Shop lab", picture: PIC }), { ...core, name: "Shop lab", picture: PIC });
  // the list's name is the truth, also when it has none (then #slug shows)
  assert.equal(feedRefs.heldFeedRef(core, { key, name: null, picture: null })!.name, null);
  assert.equal(feedChipView(tok, feedRefs.heldFeedRef(core, { key, name: null, picture: null }), hubName)!.text, "#shop-app");
  // another feed, no row, or an answer that isn't found: unchanged
  assert.equal(feedRefs.heldFeedRef(core, { key: key + "x", name: "Other", picture: PIC }), core);
  assert.equal(feedRefs.heldFeedRef(core, undefined), core);
  const gone = ref({ status: "gone", name: "Was" }) as typeof core;
  assert.equal(feedRefs.heldFeedRef(gone, { key, name: "Shop lab", picture: PIC }), gone);
  assert.equal(feedRefs.heldFeedRef(undefined, { key, name: "Shop lab", picture: PIC }), undefined);
});
