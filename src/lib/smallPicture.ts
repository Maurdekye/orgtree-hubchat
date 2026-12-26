// The small version of a picture for its bubble. A bubble is at most 360 x 320 px, but WebKit (the web view on Linux)
// keeps every picture it has drawn decoded in full: a 4K screenshot is 32 MB, and a chat with 30 of them took 1.2 GB more
// than one with small pictures (2026-12-26). The viewer, copying and sketching keep using the original (lib/images.ts).

/** Chromium (Windows, Android) lets go of what is off the screen by itself: small versions saved it nothing, and
 *  pictures came later while scrolling. */
export const keepsDecoded = (agent: string): boolean => /AppleWebKit\//.test(agent) && !/Chrome\//.test(agent);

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

/** Whether a drawn picture can be read back. Browsers that guard against fingerprinting (Firefox with that setting, Tor)
 *  answer white or noise, and every small picture would be that. A shade off is fine: some only change the last bits. */
export function readsBack(): boolean {
  try {
    const c = document.createElement("canvas");
    c.width = c.height = 16;
    const g = c.getContext("2d")!;
    const colour = (i: number) => [i * 16, 255 - i * 16, (i * 80) % 256];
    for (let i = 0; i < 16; i++) { g.fillStyle = `rgb(${colour(i).join()})`; g.fillRect(i, 0, 1, 16); }
    const d = g.getImageData(0, 0, 16, 16).data;
    for (let i = 0; i < 256; i++) if (colour(i % 16).some((v, k) => Math.abs(d[i * 4 + k]! - v) > 4)) return false;
    return true;
  } catch { return false; }
}
let reads: boolean | undefined;
export const canRead = (): boolean => (reads ??= readsBack());

/** The picture's own size, turned as it is shown. Reading it decodes nothing. */
export async function pictureSize(blob: Blob): Promise<{ w: number; h: number } | null> {
  const url = URL.createObjectURL(blob);
  try {
    return await new Promise((ok) => {
      const i = new Image();
      i.onload = () => ok(i.naturalWidth && i.naturalHeight ? { w: i.naturalWidth, h: i.naturalHeight } : null);
      i.onerror = () => ok(null);
      i.src = url;
    });
  } finally { URL.revokeObjectURL(url); }
}

/** The picture drawn at size `to`, or null when it can't be: then the original is shown. */
export function smallPicture(blob: Blob, to: { w: number; h: number }): Promise<Blob | null> {
  return inTurn(async () => {
    const bmp = await createImageBitmap(blob);
    try {
      const c = document.createElement("canvas");
      c.width = to.w; c.height = to.h;
      const g = c.getContext("2d");
      if (!g) return null;
      g.imageSmoothingQuality = "high";
      g.drawImage(bmp, 0, 0, to.w, to.h);
      // a photo stays a photo; anything else may have see-through parts. By its bytes: names can be wrong
      const b = new Uint8Array(await blob.slice(0, 2).arrayBuffer()), photo = b[0] === 0xff && b[1] === 0xd8;
      return await new Promise<Blob | null>((ok) => c.toBlob(ok, photo ? "image/jpeg" : "image/png", 0.92));
    } finally { bmp.close(); }
  }).catch(() => null);
}
