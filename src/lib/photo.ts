// "Take a photo" entry for the composer's attachments list: shown on the
// Android app and on Hubchat Web when installed on a phone (standalone or
// fullscreen display mode, coarse pointer, mobile user agent). Pure helpers
// here keep Composer.tsx's change small and directly testable in Node.
import type { MenuItem } from "./ctxmenu";

/** Exact inline composer error when Android's CAMERA permission is denied. */
export const CAMERA_DENIED_ERROR =
  "Camera access is off. Allow it in Android settings to take photos.";

export interface PhotoDetectEnv {
  matchMedia?: (query: string) => { matches: boolean };
  navigator?: {
    standalone?: boolean;
    userAgent?: string;
    userAgentData?: { mobile?: boolean };
  };
}

function getMatchMedia(env?: PhotoDetectEnv): ((q: string) => { matches: boolean }) | undefined {
  if (env && "matchMedia" in env) return env.matchMedia;
  if (typeof window !== "undefined" && typeof window.matchMedia === "function") {
    return window.matchMedia.bind(window);
  }
  return undefined;
}

function getNav(env?: PhotoDetectEnv): PhotoDetectEnv["navigator"] | undefined {
  if (env && "navigator" in env) return env.navigator;
  if (typeof navigator !== "undefined") return navigator as PhotoDetectEnv["navigator"];
  return undefined;
}

/** Hubchat Web opened as an installed web app (standalone or fullscreen). */
export function isInstalledWebApp(env?: PhotoDetectEnv): boolean {
  const nav = getNav(env);
  if (nav?.standalone === true) return true;
  const mm = getMatchMedia(env);
  if (!mm) return false;
  return Boolean(mm("(display-mode: standalone)").matches || mm("(display-mode: fullscreen)").matches);
}

/** A phone browser: coarse primary pointer plus a mobile user agent (preferring userAgentData.mobile). */
export function isPhoneBrowser(env?: PhotoDetectEnv): boolean {
  const mm = getMatchMedia(env);
  if (!mm || !mm("(pointer: coarse)").matches) return false;
  const nav = getNav(env);
  if (typeof nav?.userAgentData?.mobile === "boolean") {
    return nav.userAgentData.mobile;
  }
  const ua = nav?.userAgent ?? "";
  if (!ua || /\biPad\b/i.test(ua)) return false;
  return /\bMobile\b/i.test(ua) || /\b(?:iPhone|iPod)\b/i.test(ua);
}

/** Whether the composer's attachments list offers "Take a photo". */
export function canTakePhoto(platform: "desktop" | "android", web: boolean, env?: PhotoDetectEnv): boolean {
  if (!web) return platform === "android";
  return isInstalledWebApp(env) && isPhoneBrowser(env);
}

function ascii4(b: Uint8Array, offset: number): string {
  if (offset < 0 || offset + 4 > b.length) return "";
  return String.fromCharCode(b[offset], b[offset + 1], b[offset + 2], b[offset + 3]);
}

const MIME_TO_EXT: Record<string, string> = {
  "image/jpeg": "jpg",
  "image/jpg": "jpg",
  "image/png": "png",
  "image/webp": "webp",
  "image/gif": "gif",
  "image/heic": "heic",
  "image/heic-sequence": "heic",
  "image/heif": "heif",
  "image/heif-sequence": "heif",
  "image/avif": "avif",
  "image/avif-sequence": "avif",
  "image/bmp": "bmp",
  "image/tiff": "tif",
};

const NAME_TO_EXT: Record<string, string> = {
  jpg: "jpg",
  jpeg: "jpg",
  png: "png",
  webp: "webp",
  gif: "gif",
  heic: "heic",
  heif: "heif",
  avif: "avif",
  bmp: "bmp",
  tif: "tif",
  tiff: "tif",
};

const AVIF_BRANDS = new Set(["avif", "avis"]);
const HEIC_BRANDS = new Set(["heic", "heix", "hevc", "hevx"]);
const HEIF_BRANDS = new Set(["mif1", "msf1", "heif"]);

/**
 * Sniff an image file extension from its leading magic bytes without transcoding.
 * Falls back to `mimeType` and then `fileName` only when magic bytes are unrecognized.
 */
export function sniffImageExtension(bytes: Uint8Array, mimeType?: string, fileName?: string): string {
  // JPEG: FF D8 FF
  if (bytes.length >= 3 && bytes[0] === 0xff && bytes[1] === 0xd8 && bytes[2] === 0xff) return "jpg";
  // PNG: 89 50 4E 47 0D 0A 1A 0A
  if (
    bytes.length >= 8 &&
    bytes[0] === 0x89 && bytes[1] === 0x50 && bytes[2] === 0x4e && bytes[3] === 0x47 &&
    bytes[4] === 0x0d && bytes[5] === 0x0a && bytes[6] === 0x1a && bytes[7] === 0x0a
  ) return "png";
  // WebP: RIFF....WEBP
  if (bytes.length >= 12 && ascii4(bytes, 0) === "RIFF" && ascii4(bytes, 8) === "WEBP") return "webp";
  // GIF: GIF87a / GIF89a
  if (
    bytes.length >= 6 &&
    ascii4(bytes, 0) === "GIF8" &&
    (bytes[4] === 0x37 || bytes[4] === 0x39) &&
    bytes[5] === 0x61
  ) return "gif";
  // ISO-BMFF (HEIC / HEIF / AVIF): ....ftyp<major><minor><compat...>
  if (bytes.length >= 12 && ascii4(bytes, 4) === "ftyp") {
    const major = ascii4(bytes, 8).toLowerCase();
    if (AVIF_BRANDS.has(major)) return "avif";
    if (HEIC_BRANDS.has(major)) return "heic";
    const boxSize = ((bytes[0] << 24) | (bytes[1] << 16) | (bytes[2] << 8) | bytes[3]) >>> 0;
    const end = boxSize >= 16 ? Math.min(bytes.length, boxSize) : bytes.length;
    let foundHeic = false;
    let foundHeif = HEIF_BRANDS.has(major);
    for (let i = 16; i + 4 <= end; i += 4) {
      const brand = ascii4(bytes, i).toLowerCase();
      if (AVIF_BRANDS.has(brand)) return "avif";
      if (HEIC_BRANDS.has(brand)) foundHeic = true;
      else if (HEIF_BRANDS.has(brand)) foundHeif = true;
    }
    if (foundHeic) return "heic";
    if (foundHeif) return "heif";
  }
  // BMP: BM
  if (bytes.length >= 2 && bytes[0] === 0x42 && bytes[1] === 0x4d) return "bmp";
  // TIFF: II*\0 or MM\0*
  if (
    bytes.length >= 4 &&
    ((bytes[0] === 0x49 && bytes[1] === 0x49 && bytes[2] === 0x2a && bytes[3] === 0x00) ||
      (bytes[0] === 0x4d && bytes[1] === 0x4d && bytes[2] === 0x00 && bytes[3] === 0x2a))
  ) return "tif";

  const mime = (mimeType ?? "").split(";")[0].trim().toLowerCase();
  if (mime && mime in MIME_TO_EXT) return MIME_TO_EXT[mime];

  const dot = (fileName ?? "").lastIndexOf(".");
  if (dot >= 0) {
    const rawExt = (fileName ?? "").slice(dot + 1).trim().toLowerCase();
    if (rawExt in NAME_TO_EXT) return NAME_TO_EXT[rawExt];
  }
  return "jpg";
}

const two = (n: number) => String(n).padStart(2, "0");

/** photo-YYYYMMDD-HHMMSS.<ext> in local time (defaulting to .jpg). */
export function photoName(when: Date = new Date(), ext = "jpg"): string {
  const cleanExt = ext.replace(/^\.+/, "").toLowerCase().replace(/[^a-z0-9]/g, "") || "jpg";
  const d =
    when.getFullYear() +
    two(when.getMonth() + 1) +
    two(when.getDate()) +
    "-" +
    two(when.getHours()) +
    two(when.getMinutes()) +
    two(when.getSeconds());
  return "photo-" + d + "." + cleanExt;
}

/** Menu items for the composer's paperclip button. */
export function composerAttachEntries(opts: {
  showTakePhoto: boolean;
  onAttach: () => void;
  onTakePhoto: () => void;
  onSketch: () => void;
  onOptions?: () => void;
  hasOptions?: boolean;
}): MenuItem[] {
  const items: MenuItem[] = [{ label: "Attach files", icon: "upload", run: opts.onAttach }];
  if (opts.showTakePhoto) {
    items.push({ label: "Take a photo", icon: "camera", run: opts.onTakePhoto });
  }
  items.push({ label: "New Sketch", icon: "edit", run: opts.onSketch });
  if (opts.onOptions) {
    items.push({ label: opts.hasOptions ? "Edit options" : "Options", icon: "ballot", run: opts.onOptions });
  }
  return items;
}

// ------------------------------------------------ Android draft capture tracking
// Tracks Android dedicated-camera-provider URIs referenced by unsent composer
// drafts, retained failed sends, and in-flight sends (from send start until
// Engine::admit_for commits staging) so neither stale-cache sweep nor premature
// release deletes an active capture.
const CAMERA_CAPTURE_RE = /^content:\/\/[^/]+\.camera\/camera\/[A-Za-z0-9_-]+\/[^/]+$/;

export function isCameraCaptureUri(source: string): boolean {
  return CAMERA_CAPTURE_RE.test(source);
}

export type DraftCaptureSync = (drafts: string[], sending: string[]) => Promise<void>;

const draftRefs = new Map<string, Set<string>>();
const sendingRefs = new Map<string, string[]>();
let lastSyncedKey = "";
let pendingSync: Promise<void> = Promise.resolve();

export function activeDraftCaptures(): string[] {
  const all = new Set<string>();
  for (const set of draftRefs.values()) {
    for (const uri of set) all.add(uri);
  }
  return [...all].sort();
}

export function activeSendingCaptures(): string[] {
  const all: string[] = [];
  for (const list of sendingRefs.values()) {
    for (const uri of list) all.push(uri);
  }
  return all.sort();
}

export function activeProtectedCaptures(): string[] {
  const all = new Set<string>(activeDraftCaptures());
  for (const uri of activeSendingCaptures()) all.add(uri);
  return [...all].sort();
}

function enqueueSync(sync: DraftCaptureSync | undefined, force = false): Promise<void> {
  const drafts = activeDraftCaptures();
  const sending = activeSendingCaptures();
  const key = drafts.join("\n") + "\0" + sending.join("\n");
  if (!force && key === lastSyncedKey) return pendingSync;
  lastSyncedKey = key;
  if (!sync) return pendingSync;
  pendingSync = pendingSync.then(() => sync(drafts, sending)).catch(() => {});
  return pendingSync;
}

export function setComposerDraftCaptures(
  key: string,
  sources: readonly string[],
  sync?: DraftCaptureSync,
): Promise<void> {
  const filtered = sources.filter(isCameraCaptureUri);
  if (filtered.length) draftRefs.set(key, new Set(filtered));
  else draftRefs.delete(key);
  return enqueueSync(sync, false);
}

/**
 * Atomically transfer a composer draft's camera captures to in-flight send ownership
 * when the user clicks Send, keeping them protected from stale sweeps with zero gap
 * while clearing the composer's own draft entry so post-commit release can delete them.
 */
export function handoffDraftCapturesToSend(
  composerKey: string,
  messageId: string,
  sources: readonly string[],
  sync?: DraftCaptureSync,
): Promise<void> {
  const filtered = sources.filter(isCameraCaptureUri);
  if (filtered.length) sendingRefs.set(messageId, filtered);
  else sendingRefs.delete(messageId);
  draftRefs.delete(composerKey);
  return enqueueSync(sync, false);
}

/**
 * Mark `messageId`'s camera captures as in-flight before calling `api.send`,
 * atomically releasing any retained failed-draft entry on retry with zero gap.
 */
export function beginSendDraftCaptures(
  messageId: string,
  sources: readonly string[],
  sync?: DraftCaptureSync,
): Promise<void> {
  const filtered = sources.filter(isCameraCaptureUri);
  if (filtered.length) sendingRefs.set(messageId, filtered);
  else sendingRefs.delete(messageId);
  draftRefs.delete("failed:" + messageId);
  return enqueueSync(sync, false);
}

/** Relinquish JS-side in-flight send tracking after `api.send` (and `admit_for`) completes. */
export function completeSendDraftCaptures(
  messageId: string,
  sync?: DraftCaptureSync,
): Promise<void> {
  sendingRefs.delete(messageId);
  draftRefs.delete("failed:" + messageId);
  return enqueueSync(sync, false);
}

/** Atomically move an in-flight send's camera captures to failed-draft protection with zero gap. */
export function failSendDraftCaptures(
  messageId: string,
  sources: readonly string[],
  sync?: DraftCaptureSync,
): Promise<void> {
  const filtered = sources.filter(isCameraCaptureUri);
  if (filtered.length) draftRefs.set("failed:" + messageId, new Set(filtered));
  else draftRefs.delete("failed:" + messageId);
  sendingRefs.delete(messageId);
  return enqueueSync(sync, false);
}

/** Atomically restore a failed or locally cancelled message's captures back into a composer draft. */
export function restoreDraftCapturesToComposer(
  composerKey: string,
  messageId: string,
  sources: readonly string[],
  sync?: DraftCaptureSync,
): Promise<void> {
  const filtered = sources.filter(isCameraCaptureUri);
  if (filtered.length) draftRefs.set(composerKey, new Set(filtered));
  else draftRefs.delete(composerKey);
  draftRefs.delete("failed:" + messageId);
  sendingRefs.delete(messageId);
  return enqueueSync(sync, false);
}

export function retainFailedDraftCaptures(
  messageId: string,
  sources: readonly string[],
  sync?: DraftCaptureSync,
): Promise<void> {
  return failSendDraftCaptures(messageId, sources, sync);
}

export function clearFailedDraftCaptures(
  messageId: string,
  sync?: DraftCaptureSync,
): Promise<void> {
  draftRefs.delete("failed:" + messageId);
  sendingRefs.delete(messageId);
  return enqueueSync(sync, false);
}

export function clearAllOutgoingDraftCaptures(sync?: DraftCaptureSync): Promise<void> {
  for (const key of [...draftRefs.keys()]) {
    if (key.startsWith("failed:")) draftRefs.delete(key);
  }
  sendingRefs.clear();
  return enqueueSync(sync, false);
}

export function forceSyncDraftCaptures(sync?: DraftCaptureSync): Promise<void> {
  return enqueueSync(sync, true);
}

export function flushDraftCaptureSync(): Promise<void> {
  return pendingSync;
}

export function resetDraftCaptures(): void {
  draftRefs.clear();
  sendingRefs.clear();
  lastSyncedKey = "";
  pendingSync = Promise.resolve();
}
