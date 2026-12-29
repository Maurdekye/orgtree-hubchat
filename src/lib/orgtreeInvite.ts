// Orgtree's invite files, to another computer's Orgtree (docs/orgtree-invites.md): `*.org-invite` lets a computer open the
// organizations it names, `*.orgtree-invite` gives full access. Read only for the card in a chat; the code in it is
// checked for and left where it is. Free of bundler-only imports, so `node --test` runs it directly.
import { MAX_INVITE_FILE_BYTES, NewerInviteError, stripControls } from "./inviteFile.ts";

const FORMAT = "orgtree-invite", VERSION = 1, MAX_ORGS = 32;

export const isOrgtreeInviteName = (name: string): boolean => /\.(org|orgtree)-invite$/i.test(name.trim());
/** Named as a full access invite. A full one named otherwise is refused, here and by Orgtree. */
export const isFullAccessName = (name: string): boolean => /\.orgtree-invite$/i.test(name.trim());

/** What a file says of itself. Every text is a stranger's. */
export interface OrgtreeInvite {
  install: string;
  access: "org" | "full";
  organizations: string[];
  expiresAt: number;
  note: string | null;
}
/** It gives full access and is named as if it gave less. */
export class RenamedInviteError extends Error {}

/** As Orgtree's own reader takes them (its invites/file.rs): what the file gives counts, not its ending. */
export function parseOrgtreeInvite(raw: string, name: string): OrgtreeInvite {
  const bad = () => new Error("Not a valid invite file");
  if (new TextEncoder().encode(raw).length > MAX_INVITE_FILE_BYTES) throw bad();
  const v = JSON.parse(raw.replace(/^\uFEFF/, "")) as Record<string, unknown> | null;
  if (!v || typeof v !== "object" || v.format !== FORMAT || !Number.isInteger(v.version) || (v.version as number) < 1) throw bad();
  if ((v.version as number) > VERSION) throw new NewerInviteError("Made by a newer Orgtree");
  const access = v.access;
  if (access !== "org" && access !== "full") throw bad();
  if (access === "full" && !isFullAccessName(name)) throw new RenamedInviteError("Renamed or changed: it gives full access");
  const word = (x: unknown, max: number) => (typeof x === "string" ? stripControls(x, max) : null);
  const install = word((v.install as { name?: unknown } | undefined)?.name, 60);
  const orgs = Array.isArray(v.organizations) && v.organizations.length <= MAX_ORGS ? v.organizations : null;
  const organizations = (orgs ?? []).flatMap((o) => word((o as { name?: unknown } | null)?.name, 120) ?? []);
  const expiresAt = typeof v.expires_at === "string" ? Date.parse(v.expires_at) : NaN;
  const code = typeof v.code === "string" && v.code.startsWith("oti1_");
  if (!install || !orgs || !code || !Number.isFinite(expiresAt) || (access === "org" && !organizations.length)) throw bad();
  return { install, access, organizations, expiresAt, note: word(v.note, 500) };
}

const NAMED = 5;
/** The card's words. */
export function orgtreeInviteWords(f: OrgtreeInvite, now: number): { access: string; gives: string; until: string; late: boolean } {
  const orgs = f.organizations, when = new Date(f.expiresAt).toLocaleString(undefined, { dateStyle: "medium", timeStyle: "short" });
  const late = f.expiresAt <= now;
  return {
    access: f.access === "full" ? "Full access" : "Org access",
    gives: f.access === "full" ? "All organizations and the app settings" : orgs.slice(0, NAMED).join(", ") + (orgs.length > NAMED ? ` and ${orgs.length - NAMED} more` : ""),
    until: late ? `Run out (${when})` : "Valid until " + when,
    late,
  };
}
