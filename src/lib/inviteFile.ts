// Pure helpers for Mail hub `.mailhub-invite` v1 shareable invite files.
// Kept free of bundler-only imports so `node --test` runs it directly.

export const INVITE_FILE_FORMAT = "orgtree-mailhub-invite";
export const INVITE_FILE_VERSION = 1;
export const MAX_INVITE_FILE_BYTES = 16 * 1024;
export const MAX_INVITE_HUBS = 8;
export const INVITE_FILE_EXT = ".mailhub-invite";

export interface ParsedInviteFile {
  raw: string;
  version: number;
  invite: string;
  hubs: string[];
  hubName: string | null;
  hubId: string | null;
  label: string | null;
  expiresAt: string | null;
  legacyAdminJson: boolean;
}

export function isInviteFileName(name: string): boolean {
  return name.trim().toLowerCase().endsWith(INVITE_FILE_EXT);
}

/** Text from an invite file or its hub, for display: no control characters, and none that turn the text direction around. */
export function stripControls(raw: string, maxChars: number): string | null {
  const cleaned = raw.replace(/[\u0000-\u001f\u007f-\u009f]/g, " ").replace(/[\u061c\u200e\u200f\u202a-\u202e\u2066-\u2069]/g, "").trim();
  return cleaned ? cleaned.slice(0, maxChars) : null;
}

/** Remove any raw invite codes (`mhi1_...`) or hub access tokens (`mht1_...`) before display. */
export function scrubInviteSecrets(raw: string): string {
  return raw.replace(/(?:mhi1|mht1)_[A-Za-z0-9._~+/=-]+/g, "[redacted]");
}

/** Safe, single-line error text for invite parsing, reading or joining (never leaks secrets or bidi tricks). */
export function safeInviteError(raw: string, fallback = "Couldn't open invite file."): string {
  return stripControls(scrubInviteSecrets(raw.replace(/^invalid input:\s*/i, "")), 500) ?? fallback;
}

/** True when Hubchat Web can reach `url` (`https://` or local loopback `http://`). */
export function isWebReachableHubUrl(url: string): boolean {
  const trimmed = url.trim();
  return /^https:\/\//i.test(trimmed) || /^http:\/\/(localhost|127\.0\.0\.1|\[::1\])(?::|\/|$)/i.test(trimmed);
}

/** True when an HTML5 drag/drop event carries files (or has no type list, as in synthetic tests), false for plain text drags. */
export function isFileDragEvent(dt: { types?: ArrayLike<string>; files?: ArrayLike<unknown> } | null | undefined): boolean {
  if (!dt) return true;
  if (dt.files && dt.files.length > 0) return true;
  if (!dt.types || dt.types.length === 0) return true;
  for (let i = 0; i < dt.types.length; i++) {
    if (dt.types[i] === "Files") return true;
  }
  return false;
}

/** Read a dropped browser File as an invite file, enforcing the 16 KiB limit before reading text. */
export async function readDroppedInviteFile(
  file: { name: string; size: number; text(): Promise<string> },
): Promise<{ raw: string; name: string }> {
  if (file.size > MAX_INVITE_FILE_BYTES) {
    throw new Error(`Invite file is too large (maximum ${MAX_INVITE_FILE_BYTES / 1024} KiB).`);
  }
  return { raw: await file.text(), name: file.name };
}

function validateHubUrl(raw: string): string {
  const trimmed = raw.trim();
  if (!trimmed) throw new Error("Invite file contains an empty hub address.");
  if (trimmed.length > 255) throw new Error("Invite file hub address is too long.");
  if (/[\u0000-\u001f\u007f\s]/.test(trimmed)) {
    throw new Error("Invite file hub address contains invalid whitespace or control characters.");
  }
  if (!/^https?:\/\//i.test(trimmed)) {
    throw new Error("Invite file hub address must start with http:// or https://.");
  }
  if (trimmed.includes("?") || trimmed.includes("#")) {
    throw new Error("Invite file hub address cannot include a query or fragment.");
  }
  let u: URL;
  try {
    u = new URL(trimmed);
  } catch {
    throw new Error("Invite file contains an invalid hub address.");
  }
  if (u.username || u.password) {
    throw new Error("Invite file hub address cannot include credentials.");
  }
  if (u.pathname && u.pathname !== "/") {
    throw new Error("Invite file hub address cannot include a path.");
  }
  // as the core writes it (hub.rs HubAddress::parse): an http address without a port means the hub's usual one
  return u.origin + (u.protocol === "http:" && !u.port && !/:\d+\/?$/.test(trimmed) ? ":7370" : "");
}

const originOf = (u: string): string => { try { return new URL(u).origin; } catch { return u.trim().replace(/\/+$/, "").toLowerCase(); } };
/** Which of your hubs an invite is for, by its addresses only: the hub id in a file is whatever its writer put there. */
export function hubOfInvite<H extends { url: string; state?: string }>(addresses: readonly string[], hubs: readonly H[]): { hub: H; address: string } | null {
  const mine = addresses.flatMap((address) => { const hub = hubs.find((h) => originOf(h.url) === originOf(address)); return hub ? [{ hub, address }] : []; });
  return mine.find((x) => x.hub.state === "connected") ?? mine[0] ?? null;
}

/** The file is of a later version than this Hubchat reads. */
export class NewerInviteError extends Error {}

function validateInviteCode(raw: string): string {
  const trimmed = raw.trim();
  if (trimmed.length < 6 || trimmed.length > 256 || !trimmed.startsWith("mhi1_")) {
    throw new Error("Invite file does not contain a valid mhi1_ invite code.");
  }
  for (let i = 0; i < trimmed.length; i++) {
    const c = trimmed.charCodeAt(i);
    if (c < 0x21 || c > 0x7e) {
      throw new Error("Invite file invite code contains invalid characters.");
    }
  }
  return trimmed;
}

/**
 * Parse a `.mailhub-invite` v1 JSON document or legacy Mail hub 2.10.0
 * `orgtree-mailhub invite create --json` output.
 */
export function parseInviteFile(raw: string): ParsedInviteFile {
  const byteLen = new TextEncoder().encode(raw).length;
  if (byteLen > MAX_INVITE_FILE_BYTES) {
    throw new Error(`Invite file is too large (maximum ${MAX_INVITE_FILE_BYTES / 1024} KiB).`);
  }
  const text = raw.replace(/^\uFEFF/, "").trim();
  if (!text) throw new Error("Invite file is empty.");
  let parsed: unknown;
  try {
    parsed = JSON.parse(text);
  } catch {
    throw new Error("Not a valid .mailhub-invite file (expected JSON).");
  }
  if (!parsed || typeof parsed !== "object" || Array.isArray(parsed)) {
    throw new Error("Not a valid .mailhub-invite file (expected a JSON object).");
  }
  const obj = parsed as Record<string, unknown>;
  const fmt = obj.format;
  let legacyAdminJson = false;
  if (fmt === undefined || fmt === null) {
    legacyAdminJson = true;
  } else if (fmt !== INVITE_FILE_FORMAT) {
    throw new Error("Not a recognized mail hub invite file (unexpected format field).");
  }

  let version = INVITE_FILE_VERSION;
  if (!legacyAdminJson) {
    const v = obj.version;
    if (typeof v !== "number" || !Number.isInteger(v) || v < 1) {
      throw new Error("Invite file is missing a valid version number.");
    }
    if (v > INVITE_FILE_VERSION) {
      throw new NewerInviteError(`This invite file uses a newer format (version ${v}). Update Hubchat to open it.`);
    }
    version = v;
  }

  if (typeof obj.invite !== "string") {
    throw new Error("Invite file is missing its invite code.");
  }
  const invite = validateInviteCode(obj.invite);

  const hubs: string[] = [];
  if (!legacyAdminJson) {
    if (obj.hubs !== undefined && obj.hubs !== null) {
      if (!Array.isArray(obj.hubs)) {
        throw new Error("Invite file `hubs` field must be an array.");
      }
      if (obj.hubs.length > MAX_INVITE_HUBS) {
        throw new Error(`Invite file lists too many hub addresses (maximum ${MAX_INVITE_HUBS}).`);
      }
      for (const item of obj.hubs) {
        if (typeof item !== "string") {
          throw new Error("Invite file `hubs` entries must be strings.");
        }
        const norm = validateHubUrl(item);
        if (!hubs.includes(norm)) hubs.push(norm);
      }
    } else if (typeof obj.hub === "string") {
      hubs.push(validateHubUrl(obj.hub));
    }
  }

  const hubName = !legacyAdminJson && typeof obj.hub_name === "string"
    ? stripControls(obj.hub_name, 64)
    : null;
  const hubIdRaw = !legacyAdminJson && typeof obj.hub_id === "string" ? obj.hub_id.trim() : "";
  const hubId = hubIdRaw && hubIdRaw.length <= 128 && /^[\x21-\x7e]+$/.test(hubIdRaw)
    ? hubIdRaw
    : null;
  const label = typeof obj.label === "string" ? stripControls(obj.label, 128) : null;
  let expiresAt: string | null = null;
  if (typeof obj.expires_at === "string") {
    const t = obj.expires_at.trim();
    if (t && t.length <= 64 && /^[\x20-\x7e]+$/.test(t)) expiresAt = t;
  } else if (typeof obj.expires_at === "number" && Number.isFinite(obj.expires_at)) {
    expiresAt = String(Math.trunc(obj.expires_at));
  }

  return {
    raw: text,
    version,
    invite,
    hubs,
    hubName,
    hubId,
    label,
    expiresAt,
    legacyAdminJson,
  };
}

/** Format an invite file's optional `expires_at` timestamp for display. */
export function formatInviteExpiry(expiresAt: string | null): { text: string; expired: boolean } | null {
  if (!expiresAt) return null;
  const ms = /^\d+$/.test(expiresAt) ? Number(expiresAt) * 1000 : Date.parse(expiresAt);
  if (!Number.isFinite(ms)) return { text: expiresAt, expired: false };
  const expired = ms <= Date.now();
  try {
    const formatted = new Date(ms).toLocaleString(undefined, { dateStyle: "medium", timeStyle: "short" });
    return { text: expired ? `Expired (${formatted})` : formatted, expired };
  } catch {
    return { text: expiresAt, expired };
  }
}

export type SetupInviteCheck =
  | { ok: true; parsed: ParsedInviteFile; expiry: { text: string; expired: boolean } | null }
  | { ok: false; error: string };

/** Local-only validation of an invite file for first-time setup (no network calls). */
export function validateInviteForSetup(raw: string, web: boolean): SetupInviteCheck {
  let parsed: ParsedInviteFile;
  try {
    parsed = parseInviteFile(raw);
  } catch (e) {
    const msg = typeof e === "string" ? e : e instanceof Error ? e.message : String(e);
    return { ok: false, error: safeInviteError(msg, "Not a valid .mailhub-invite file.") };
  }
  const expiry = formatInviteExpiry(parsed.expiresAt);
  if (expiry?.expired) {
    const when = expiry.text.replace(/^Expired \((.*)\)$/, "$1");
    return {
      ok: false,
      error: `This invite file expired (${when}). Ask whoever runs the hub for a new one.`,
    };
  }
  if (web && parsed.hubs.length > 0 && !parsed.hubs.some(isWebReachableHubUrl)) {
    return {
      ok: false,
      error: "Hubchat Web can only reach a hub over HTTPS (https://…). Open this invite file in the Hubchat app, or ask the hub's owner for an HTTPS invite.",
    };
  }
  return { ok: true, parsed, expiry };
}
