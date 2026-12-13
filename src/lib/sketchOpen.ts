// Opening the sketch sheet from a picture: "Sketch on it" or "Edit sketch" (never both, user 2026-12-06
// m1911c31de362), from the viewer's caption and from the attachment menu (bubble right-click / Android long-press,
// the zoomed viewer, Contact info). Both read the preview's own bytes (lib/images.ts): no second fetch. docs/sketches.md
import { type Attachment, type Message } from "../api";
import { closeImage, previewBlob } from "./images";
import { readTextChunk } from "./pngmeta";
import { carriedPicture, hasBox, parseDoc, reopenable, requestSketch, scanSketch, SCAN_MAX, sketchOf, SKETCH_KEY, usablePicture, type SketchDoc } from "./sketch";
import { toast } from "./toast";
import { errText } from "./native";

const key = (m: Message, a: Attachment) => m.id + "/" + a.local_id;

/** What a picture offers: "edit" when it carries a sketch Hubchat can open again, else "on"; null when its chat's
 *  message box is not there to take the result. Decided from the scan of the loaded preview. */
export function sketchAction(m: Message, a: Attachment): "edit" | "on" | null {
  if (!hasBox(m.peer)) return null;
  return sketchOf(key(m, a)) ? "edit" : "on";
}

/** The sketch a picture carries, ready to open again: its shapes and, for one drawn over a picture, that picture (from
 *  its own chunk, user 2026-12-07 m36513e69b6cd); or null (the picture opens as Sketch on it). */
async function docOf(m: Message, a: Attachment): Promise<{ doc: SketchDoc; picture: Uint8Array | null } | null> {
  if (sketchOf(key(m, a)) === null || !/\.png$/i.test(a.name) || a.bytes > SCAN_MAX) return null;
  const bytes = new Uint8Array(await (await previewBlob(m, a)).arrayBuffer());
  scanSketch(key(m, a), a.name, bytes);
  const d = parseDoc(readTextChunk(bytes, SKETCH_KEY));
  if (!reopenable(d, bytes)) return null;
  const picture = carriedPicture(d, bytes)?.slice() ?? null;
  // a carried picture that doesn't decode (or is too large) opens flat: Sketch on it over the png itself (B1)
  if (picture && !(await usablePicture(picture, async (b) => { const i = await createImageBitmap(b); const s = { width: i.width, height: i.height }; i.close(); return s; }))) return null;
  return { doc: d, picture };
}

let opening = false;
/** Opens the sheet on what the picture offers: its sketch to edit, or the picture to sketch on. `leave` closes what it
 *  was opened from first (the viewer: on Android its history entry comes off before the sheet pushes its own). */
export async function openSketch(m: Message, a: Attachment, leave?: { close: () => void; android: boolean }): Promise<void> {
  // one press, one sheet (a double tap on Android would otherwise go back twice)
  if (opening || !hasBox(m.peer)) return;
  opening = true;
  let handoffPending = false;
  try {
    const got = await docOf(m, a);
    let open: () => void;
    if (got?.picture && got.doc.bg) {
      // over a picture: the picture it carries goes back under the page, where it was
      const url = URL.createObjectURL(new Blob([got.picture as BlobPart], { type: got.picture[0] === 0xff && got.picture[1] === 0xd8 ? "image/jpeg" : "image/png" }));
      const bg = got.doc.bg;
      open = () => requestSketch({ peer: m.peer, mode: "edit", doc: got.doc, reply: m.id, picture: { url, name: a.name, bg } });
    } else if (got) open = () => requestSketch({ peer: m.peer, mode: "edit", doc: got.doc, reply: m.id });
    else {
      const url = URL.createObjectURL(await previewBlob(m, a));
      open = () => requestSketch({ peer: m.peer, mode: "over", url, name: a.name, reply: m.id });
    }
    if (leave?.android) {
      // Keep `opening` latched across the async history.back() -> popstate handoff so a double-tap cannot
      // traverse back twice; fall back cleanly if WebView skips popstate so the listener never leaks.
      handoffPending = true;
      let done = false;
      const finish = (fromFallback: boolean) => {
        if (done) return;
        done = true;
        window.removeEventListener("popstate", onPop);
        clearTimeout(fallback);
        opening = false;
        if (fromFallback) closeImage();
        setTimeout(open, 0);
      };
      const onPop = () => finish(false);
      const fallback = setTimeout(() => finish(true), 250);
      window.addEventListener("popstate", onPop, { once: true });
      try {
        leave.close();
      } catch (e) {
        done = true;
        clearTimeout(fallback);
        window.removeEventListener("popstate", onPop);
        handoffPending = false;
        throw e;
      }
      return;
    }
    leave?.close();
    open();
  } catch (e) {
    toast("Can't open the picture: " + errText(e));
  } finally {
    if (!handoffPending) opening = false;
  }
}
