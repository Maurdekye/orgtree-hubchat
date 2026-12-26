// The small version of a picture for its bubble. A bubble is at most 360 x 320 px, but the web view keeps every picture
// it draws decoded in full: a 4K screenshot is 32 MB, and a chat with 30 of them took 1.2 GB more than one with small
// pictures (Linux, 2026-12-26). The viewer, copying and sketching keep using the original (lib/images.ts).

/** The bubble's largest picture (styles/images.css). */
export const BOX = { w: 360, h: 320 };
const SHORT = 64; // a very wide or tall picture keeps at least this much of its short side, and so its shape

/** The size to draw a `w` x `h` picture at, for a screen of `dpr`; null when the original does as well. */
export function smallSize(w: number, h: number, dpr: number): { w: number; h: number } | null {
  const px = Math.min(4, Math.max(2, Math.ceil(dpr || 1)));
  const by = Math.max(Math.min(BOX.w * px / w, BOX.h * px / h), SHORT / Math.min(w, h));
  // not worth it for less than half the memory; a picture that is small already stays as it is
  if (!(by * by <= 0.5) || w * h < 1_000_000) return null;
  return { w: Math.round(w * by), h: Math.round(h * by) };
}

/** Whether these bytes may be an animation, which a drawn copy would stop: GIF, animated WebP, animated PNG. */
export function mayMove(b: Uint8Array): boolean {
  const at = (i: number, s: string) => [...s].every((c, k) => b[i + k] === c.charCodeAt(0));
  if (at(0, "GIF8")) return true;
  if (at(0, "RIFF") && at(8, "WEBP")) return at(12, "VP8X") && (b[20]! & 2) !== 0;
  if (!at(1, "PNG")) return false;
  // acTL comes before the first IDAT
  const v = new DataView(b.buffer, b.byteOffset, b.byteLength);
  for (let i = 8; i + 8 <= b.length && !at(i + 4, "IDAT"); i += 12 + v.getUint32(i)) if (at(i + 4, "acTL")) return true;
  return false;
}

const waiting: (() => Promise<void>)[] = [];
let busy = false;
/** One at a time: two pictures decoded in full at once are twice the memory. The latest asked for goes first: a chat
 *  opens at its newest messages, and those are drawn last. */
function inTurn<T>(f: () => Promise<T>): Promise<T> {
  return new Promise((ok, no) => {
    waiting.push(() => f().then(ok, no));
    if (busy) return;
    busy = true;
    void (async () => { for (let next; (next = waiting.pop());) await next(); busy = false; })();
  });
}

/** The picture drawn small, or null when the original is to be shown (small already, moving, or it can't be drawn). */
export function smallPicture(blob: Blob, bytes: Uint8Array, dpr: number): Promise<Blob | null> {
  if (mayMove(bytes)) return Promise.resolve(null);
  return inTurn(async () => {
    const bmp = await createImageBitmap(blob);
    try {
      const to = smallSize(bmp.width, bmp.height, dpr);
      if (!to) return null;
      const c = document.createElement("canvas");
      c.width = to.w; c.height = to.h;
      const g = c.getContext("2d");
      if (!g) return null;
      g.imageSmoothingQuality = "high";
      g.drawImage(bmp, 0, 0, to.w, to.h);
      // a photo stays a photo; anything else may have see-through parts
      return await new Promise<Blob | null>((ok) => c.toBlob(ok, blob.type === "image/jpeg" ? "image/jpeg" : "image/png", 0.92));
    } finally { bmp.close(); }
  }).catch(() => null);
}
