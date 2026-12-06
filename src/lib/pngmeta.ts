// Fork: a drawing travels as ONE png whose text chunk holds the shapes (so an agent reads exact positions and
// Hubchat can open the sketch again). PNG chunks: length, type, data, CRC-32 of type+data.
const SIG = [137, 80, 78, 71, 13, 10, 26, 10];
let table: Uint32Array | null = null;
function crc32(b: Uint8Array): number {
  if (!table) {
    table = new Uint32Array(256);
    for (let n = 0; n < 256; n++) { let c = n; for (let k = 0; k < 8; k++) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1; table[n] = c >>> 0; }
  }
  let c = 0xffffffff;
  for (const x of b) c = table[(c ^ x) & 0xff]! ^ (c >>> 8);
  return (c ^ 0xffffffff) >>> 0;
}
const u32 = (b: Uint8Array, at: number) => ((b[at]! << 24) | (b[at + 1]! << 16) | (b[at + 2]! << 8) | b[at + 3]!) >>> 0;
const isPng = (b: Uint8Array) => b.length > 33 && SIG.every((x, i) => b[i] === x);

/** Text chunks are Latin-1: anything else is written as a JSON \uXXXX escape by the caller (`JSON.stringify` + `ascii`). */
export const ascii = (s: string) => s.replace(/[\u0080-￿]/g, (c) => "\\u" + c.charCodeAt(0).toString(16).padStart(4, "0"));

/** The png with a `tEXt` chunk `key`=`text` right after its header. */
export function addTextChunk(png: Uint8Array, key: string, text: string): Uint8Array {
  if (!isPng(png)) throw new Error("not a PNG");
  const body = new Uint8Array(key.length + 1 + text.length);
  for (let i = 0; i < key.length; i++) body[i] = key.charCodeAt(i);
  for (let i = 0; i < text.length; i++) body[key.length + 1 + i] = text.charCodeAt(i) & 0xff;
  const chunk = new Uint8Array(12 + body.length), dv = new DataView(chunk.buffer);
  dv.setUint32(0, body.length);
  chunk.set([116, 69, 88, 116], 4); // tEXt
  chunk.set(body, 8);
  dv.setUint32(8 + body.length, crc32(chunk.subarray(4, 8 + body.length)));
  const at = 8 + 12 + u32(png, 8); // signature + IHDR chunk
  const out = new Uint8Array(png.length + chunk.length);
  out.set(png.subarray(0, at)); out.set(chunk, at); out.set(png.subarray(at), at + chunk.length);
  return out;
}

/** The text of the first `tEXt` chunk called `key`, or null. */
export function readTextChunk(png: Uint8Array, key: string): string | null {
  if (!isPng(png)) return null;
  for (let at = 8; at + 12 <= png.length;) {
    const len = u32(png, at), type = String.fromCharCode(png[at + 4]!, png[at + 5]!, png[at + 6]!, png[at + 7]!);
    if (type === "IDAT" || type === "IEND") return null; // text chunks come before the picture's data
    if (type === "tEXt") {
      const d = png.subarray(at + 8, at + 8 + len), z = d.indexOf(0);
      if (z > 0 && String.fromCharCode(...d.subarray(0, z)) === key) { let s = ""; for (const x of d.subarray(z + 1)) s += String.fromCharCode(x); return s; }
    }
    at += 12 + len;
  }
  return null;
}
