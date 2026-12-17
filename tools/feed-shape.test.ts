// A feed's hexagon and its state badge in every place that draws an avatar's shape (Hubchat 1.9.0, Mail hub feeds;
// design revision 14 sections 5.1 and 5.4, feeds-mockup.html sections 1 and 2). Pure checks, no DOM:
//   node --test tools/feed-shape.test.ts
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { HEX_MASK_URL, HEX_POINTS, HEX_POINTS_ATTR, HEX_STROKE, HEX_SVG, traceHex } from "../src/lib/hexagon.ts";

const read = (p: string) => readFileSync(new URL("../" + p, import.meta.url), "utf8").replace(/\r\n/g, "\n");
/** Every declaration block of `css` whose selector list contains `selector` exactly, joined. */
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

test("the hexagon is the mockup's: its six corners, lying flat, corners rounded by a 10-unit round-joined stroke", () => {
  // feeds-mockup.html, <symbol id="s-hex">: points="7,50 28.5,12 71.5,12 93,50 71.5,88 28.5,88" stroke-width="10"
  assert.equal(HEX_POINTS_ATTR, "7,50 28.5,12 71.5,12 93,50 71.5,88 28.5,88");
  assert.equal(HEX_STROKE, 10);
  // lying flat (the user: "flat faces are on the top and bottom"): two horizontal edges, one point at each side
  const ys = HEX_POINTS.map(([, y]) => y), xs = HEX_POINTS.map(([x]) => x);
  assert.equal(HEX_POINTS.filter(([, y]) => y === Math.min(...ys)).length, 2, "a flat top edge");
  assert.equal(HEX_POINTS.filter(([, y]) => y === Math.max(...ys)).length, 2, "a flat bottom edge");
  assert.equal(HEX_POINTS.filter(([x]) => x === Math.min(...xs)).length, 1, "a point on the left");
  assert.equal(HEX_POINTS.filter(([x]) => x === Math.max(...xs)).length, 1, "a point on the right");
  // symmetric about the box's centre lines
  for (const [x, y] of HEX_POINTS) {
    assert.ok(HEX_POINTS.some(([a, b]) => a === 100 - x && b === y), "mirror left/right of " + x + "," + y);
    assert.ok(HEX_POINTS.some(([a, b]) => a === x && b === 100 - y), "mirror top/bottom of " + x + "," + y);
  }
  assert.match(HEX_SVG, /stroke-linejoin="round"/);
  assert.match(HEX_SVG, /stroke-width="10"/);
  assert.ok(HEX_SVG.includes('points="' + HEX_POINTS_ATTR + '"'));
  assert.equal(decodeURIComponent(HEX_MASK_URL.slice("data:image/svg+xml,".length)), HEX_SVG);
  assert.doesNotMatch(HEX_MASK_URL, /["'()\s]/, "usable unquoted inside url() and inside a double-quoted url(\"…\")");
});

test("the canvas trace is the same polygon, scaled, with the same stroke and round joins", () => {
  const calls: string[] = [];
  const ctx = {
    lineWidth: 0, lineJoin: "miter",
    beginPath: () => calls.push("begin"), closePath: () => calls.push("close"),
    moveTo: (x: number, y: number) => calls.push("M" + x + "," + y), lineTo: (x: number, y: number) => calls.push("L" + x + "," + y),
  };
  traceHex(ctx, 200);
  assert.deepEqual(calls, ["begin", "M14,100", "L57,24", "L143,24", "L186,100", "L143,176", "L57,176", "close"]);
  assert.equal(ctx.lineWidth, 20);
  assert.equal(ctx.lineJoin, "round");
});

test("the feed tint is the mockup's, in dark and light", () => {
  const css = read("src/styles/tokens.css");
  const dark = rules(css, ".theme-dark"), light = rules(css, ".theme-light");
  assert.equal(decl(dark, "--k-feed"), "#f28fb1");
  assert.equal(decl(dark, "--k-feed-bg"), "#4a2a37");
  assert.equal(decl(light, "--k-feed"), "#a8325e");
  assert.equal(decl(light, "--k-feed-bg"), "#f3d3df");
});

test("the list's avatar: a hexagon cut by the shared mask, the picture cropped to it, the badge left outside", () => {
  const css = read("src/styles/base.css");
  const url = 'url("' + HEX_MASK_URL + '")';
  const av = rules(css, ".av.k-feed");
  assert.equal(decl(av, "border-radius"), "0", "no circle or rounded square around the hexagon");
  assert.equal(decl(av, "color"), "var(--k-feed)");
  assert.equal(decl(av, "background"), "none", "the tint is drawn by the masked layer, not the box");
  // the tinted hexagon is its own layer behind the letters, so the mask cuts neither the letters' box nor the badge
  const layer = rules(css, ".av.k-feed::after");
  assert.equal(decl(layer, "background"), "var(--k-feed-bg)");
  assert.equal(decl(layer, "mask-image"), url);
  assert.equal(decl(layer, "-webkit-mask-image"), url, "WebKitGTK and older Android WebViews");
  assert.equal(decl(layer, "inset"), "0");
  assert.equal(decl(layer, "z-index"), "-1");
  assert.equal(decl(av, "isolation"), "isolate", "the layer stays behind the letters but inside the avatar");
  const img = rules(css, ".av.k-feed img");
  assert.equal(decl(img, "mask-image"), url, "a picture is cropped to the hexagon");
  assert.equal(decl(img, "-webkit-mask-image"), url);
  for (const sel of [".av.k-feed::after", ".av.k-feed img"]) {
    const body = rules(css, sel);
    assert.equal(decl(body, "mask-size"), "100% 100%", sel);
    assert.equal(decl(body, "-webkit-mask-size"), "100% 100%", sel);
    assert.equal(decl(body, "mask-repeat"), "no-repeat", sel);
    assert.equal(decl(body, "-webkit-mask-repeat"), "no-repeat", sel);
  }
  // nothing else in the stylesheet masks the avatar box itself (it would cut the badge off)
  assert.equal(decl(av, "mask-image"), null);
  assert.equal(decl(av, "clip-path"), null);
});

test("the tray's recent list draws the same hexagon", () => {
  const css = read("src/styles/traymenu.css");
  const url = 'url("' + HEX_MASK_URL + '")';
  const av = rules(css, ".recent-avatar.k-feed");
  assert.equal(decl(av, "border-radius"), "0");
  assert.equal(decl(av, "background"), "#4a2a37", "the tray list is always dark: the dark feed tint");
  assert.equal(decl(av, "color"), "#f28fb1");
  assert.equal(decl(av, "mask-image"), url);
  assert.equal(decl(av, "-webkit-mask-image"), url);
  assert.equal(decl(av, "mask-size"), "100% 100%");
  const view = read("src/trayrecent-view.ts");
  assert.match(view, /row\.kind === "feed" \? "feed"/, "a feed row gets the k-feed class");
});

test("the shortcut rasterizer traces the hexagon for a feed", () => {
  const src = read("src/lib/avatarFallback.ts");
  assert.match(src, /import \{ traceHex \} from "\.\/hexagon"/);
  assert.match(src, /traceHex\(ctx, 44\)/);
  assert.match(src, /feed \? "k-feed"/, "the feed class comes from the explicit feed flag, never from a client's kind string");
});

test("the Android launcher recipe carries the feed tint and the same hexagon", async () => {
  const { generated } = await import("./generate-launcher-avatar.mjs");
  assert.match(generated, /"feed" -> palette\[5\]/);
  assert.ok(generated.includes("LauncherColors(0xff4a2a37.toInt(), 0xfff28fb1.toInt())"), "dark feed tint");
  assert.ok(generated.includes("LauncherColors(0xfff3d3df.toInt(), 0xffa8325e.toInt())"), "light feed tint");
  const floats = HEX_POINTS.flat().map((n) => n + "f").join(", ");
  assert.ok(generated.includes("val hexPoints = floatArrayOf(" + floats + ")"), "hexagon corners from hexagon.ts");
  assert.ok(generated.includes("const val hexStroke = " + HEX_STROKE + "f"), "rounding stroke from hexagon.ts");
  const committed = read("src-tauri/gen/android/app/src/main/java/dev/orgtree/hubchat/LauncherAvatarRecipe.kt");
  assert.equal(committed, generated, "regenerate with: node tools/generate-launcher-avatar.mjs --write");
  const kt = read("src-tauri/gen/android/app/src/main/java/dev/orgtree/hubchat/LauncherAvatar.kt");
  assert.match(kt, /contact\.kind == "feed"/);
  assert.match(kt, /LauncherAvatarRecipe\.hexPoints/);
  assert.match(kt, /Paint\.Style\.FILL_AND_STROKE/, "corners rounded by the stroke, as in the SVG");
  assert.match(kt, /Paint\.Join\.ROUND/);
});

test("the state badge: crossed bell in a hollow ring, bell on a solid disc, neutral greys from existing tokens", () => {
  const icons = read("src/lib/icons.tsx");
  // feeds-mockup.html <symbol id="i-belloff">, Material "notifications_off"
  const off = "M20 18.69L7.84 6.14 5.27 3.49 4 4.76l2.8 2.8v.01c-.52.99-.8 2.16-.8 3.42v5l-2 2v1h13.73l2 2L21 19.72l-1-1.03zM12 22c1.11 0 2-.89 2-2h-4c0 1.11.89 2 2 2zm6-7.32V11c0-3.08-1.64-5.64-4.5-6.32V4c0-.83-.67-1.5-1.5-1.5s-1.5.67-1.5 1.5v.68c-.15.03-.29.08-.42.12-.1.03-.2.07-.3.11h-.01c-.01 0-.01 0-.02.01-.23.09-.46.2-.68.31 0 0-.01 0-.01.01L18 14.68z";
  assert.ok(icons.includes("bell_off: '" + off + "'"), "the crossed bell is one new glyph");
  assert.match(icons, /\n    bell: 'M12 22c1\.1 0 2-\.9 2-2h-4c0 1\.1\.89 2 2 2zm6-6v-5/, "the bell is the existing one");
  const css = read("src/styles/base.css");
  const fst = rules(css, ".fst");
  assert.equal(decl(fst, "position"), "absolute");
  assert.equal(decl(fst, "right"), "-4px");
  assert.equal(decl(fst, "bottom"), "-4px");
  assert.equal(decl(fst, "width"), "17px");
  assert.equal(decl(fst, "height"), "17px");
  assert.equal(decl(fst, "border-radius"), "50%");
  assert.equal(decl(fst, "box-shadow"), "0 0 0 2.5px var(--ring, var(--side))");
  const inspect = rules(css, ".fst.inspect"), sub = rules(css, ".fst.sub");
  assert.equal(decl(inspect, "background"), "var(--ring, var(--side))", "hollow: the row's own background");
  assert.equal(decl(inspect, "border"), "1.5px solid var(--faint)");
  assert.equal(decl(rules(css, ".fst.inspect .ic"), "fill"), "var(--dim)");
  assert.equal(decl(sub, "background"), "var(--ink)", "solid like the online dot");
  assert.equal(decl(rules(css, ".fst.sub .ic"), "fill"), "var(--ring, var(--side))", "glyph cut out in the row's background");
  // never the accent or the unread colour
  for (const body of [fst, inspect, sub]) assert.doesNotMatch(body, /--accent|--ok|--k-feed/);
  // the sizes the mockup draws: 24 px and 96 px
  const s24 = rules(css, ".av.s24 .fst");
  assert.equal(decl(s24, "width"), "12px");
  assert.equal(decl(s24, "right"), "-3px");
  assert.equal(decl(s24, "box-shadow"), "0 0 0 2px var(--ring, var(--side))");
  const s96 = rules(css, ".av.s96 .fst");
  assert.equal(decl(s96, "width"), "30px");
  assert.equal(decl(s96, "right"), "0");
});
