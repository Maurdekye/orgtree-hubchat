// Pure helpers for Mail hub 2.10.0 ("secure hubs"): status wording, credential
// classification (raw mht1_ token vs one-time mhi1_ invite), and hubchat://hub
// invite link parsing. Kept free of bundler-only imports so `node --test` runs
// it directly.

export type CredentialKind = "empty" | "invite" | "token";

export interface ParsedHubInvite {
  url: string;
  invite: string;
  name: string | null;
}

/** Human-readable status text when a hub is paused in `token_required`. */
export function tokenRequiredStatusText(code?: string | null, detail?: string | null): string {
  switch (code) {
    case "hub_token_revoked":
      return "Access token revoked — enter a new access token";
    case "hub_token_expired":
      return "Access token expired — enter a new access token";
    case "hub_token_invalid":
      return "Invalid access token — check or replace your access token";
    case "hub_token_scope":
      return "Access token lacks permission for this action — use a member access token";
    case "hub_token_required":
      return "Needs access token";
    default:
      if (detail && /access token/i.test(detail)) return detail;
      return "Needs access token";
  }
}

/** Classify a pasted credential string as an invite (`mhi1_...`) or a raw access token. */
export function classifyCredentialInput(raw: string): CredentialKind {
  const s = raw.trim();
  if (!s) return "empty";
  if (s.startsWith("mhi1_")) return "invite";
  return "token";
}

/** Parse a `hubchat://hub?v=1&url=...&invite=...[&name=...]` link, or null if not one. */
export function parseHubInviteLink(raw: string): ParsedHubInvite | null {
  const trimmed = raw.trim();
  if (!/^hubchat:\/\/hub(\?|$)/i.test(trimmed)) return null;
  let u: URL;
  try {
    u = new URL(trimmed);
  } catch {
    return null;
  }
  if (u.protocol.toLowerCase() !== "hubchat:" || u.hostname.toLowerCase() !== "hub") return null;
  const v = (u.searchParams.get("v") ?? "").trim();
  if (v !== "1") return null;
  const url = (u.searchParams.get("url") ?? "").trim();
  const invite = (u.searchParams.get("invite") ?? "").trim();
  if (!url || !invite || /\s/.test(invite)) return null;
  if (!/^https?:\/\//i.test(url)) return null;
  const nameRaw = (u.searchParams.get("name") ?? "").replace(/[\u0000-\u001f\u007f]/g, " ").trim();
  return {
    url: url.replace(/\/+$/, ""),
    invite,
    name: nameRaw ? nameRaw.slice(0, 64) : null,
  };
}
