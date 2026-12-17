// A feed's shape (Hubchat 1.9.0, Mail hub feeds; design revision 14 section 5.4, the user's rulings "we'll go with
// the hexagon" and "tilt the hexagon ... so that the flat faces are on the top and bottom"). ONE geometry for every
// place that draws an avatar's shape: the list's CSS (base.css `.av.k-feed`), the tray (traymenu.css), the shortcut
// rasterizer (avatarFallback.ts), the Jump List images (their alpha comes from that rasterizer) and the Android
// launcher (LauncherAvatarRecipe.kt, generated from this file by tools/generate-launcher-avatar.mjs).
//
// It is the mockup's own drawing (feeds-mockup.html, symbol `s-hex`): a hexagon lying flat in a 100 x 100 box, its
// corners rounded by a stroke of the same colour, 10 units wide with round joins. Drawn that way it spans x 2..98
// and y 7..93 of the box. The badge is NOT part of it: it sits outside the shape, at the lower right.
//
// ⚠ PURE: no imports. Node's own test runner loads this file directly (tools/feed-shape.test.ts).

/** The six corners in the 100 box, left point first, clockwise: points left and right, flat top and bottom. */
export const HEX_POINTS: readonly (readonly [number, number])[] = [[7, 50], [28.5, 12], [71.5, 12], [93, 50], [71.5, 88], [28.5, 88]];

/** The rounding stroke's width in the 100 box (round joins). */
export const HEX_STROKE = 10;

/** The corners as SVG's `points` attribute. */
export const HEX_POINTS_ATTR = HEX_POINTS.map(([x, y]) => x + "," + y).join(" ");

/** The shape as a self-contained SVG, black on transparent: the mask CSS cuts with (as a data URL, percent-encoded
 *  so it needs no quotes inside `url("…")`). base.css and traymenu.css carry this exact URL; the test holds them to it. */
export const HEX_SVG = '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 100"><polygon points="' + HEX_POINTS_ATTR
  + '" fill="#000" stroke="#000" stroke-width="' + HEX_STROKE + '" stroke-linejoin="round"/></svg>';
export const HEX_MASK_URL = "data:image/svg+xml," + encodeURIComponent(HEX_SVG);

/** Trace the shape on a 2D canvas scaled to `size` px, for a fill AND a stroke with the same paint: canvas has no
 *  stroke on a clip, so the rasterizer fills and strokes, as the SVG does. */
export function traceHex(ctx: { beginPath(): void; moveTo(x: number, y: number): void; lineTo(x: number, y: number): void; closePath(): void; lineWidth: number; lineJoin: string }, size: number): void {
  const k = size / 100;
  ctx.beginPath();
  HEX_POINTS.forEach(([x, y], i) => (i ? ctx.lineTo(x * k, y * k) : ctx.moveTo(x * k, y * k)));
  ctx.closePath();
  ctx.lineWidth = HEX_STROKE * k;
  ctx.lineJoin = "round";
}
