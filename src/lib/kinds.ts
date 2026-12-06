// Pure client-kind classification and metadata (Mail hub 2.8.0, feature
// `client_kinds`; docs/client-kinds.md). No DOM, no store, no runtime imports
// so Node's test runner loads this file directly.
import type { IconName } from "./icons";

export type KindBase = "org" | "agent" | "person" | "system" | "custom";
export type Kind = string;
export type KindCategory = "agents" | "people" | "systems" | "other";
export interface ParsedKind { base: KindBase; subtype: string | null; raw: string }

/** Parse a raw client kind string into its canonical UI bucket (`org`, `agent`, `person`, `system`, `custom`) and
 *  optional subtype suffix (preserving original case). Handles Mail hub 2.8.0+ canonical kinds (`person`, `agent`,
 *  `agent/org`, `system`) as well as legacy 2.x kinds (`chat`, `org`). */
export function parseKind(raw: string | null | undefined): ParsedKind {
  const s = (raw || "").trim();
  if (!s) return { base: "person", subtype: null, raw: "person" };
  const low = s.toLowerCase();
  if (low === "person") return { base: "person", subtype: null, raw: s };
  if (low.startsWith("person/")) return { base: "person", subtype: s.slice(7) || null, raw: s };
  if (low === "agent/org") return { base: "org", subtype: null, raw: s };
  if (low.startsWith("agent/org/")) return { base: "org", subtype: s.slice(10) || null, raw: s };
  if (low === "org") return { base: "org", subtype: null, raw: s };
  if (low.startsWith("org/")) return { base: "org", subtype: s.slice(4) || null, raw: s };
  if (low === "agent") return { base: "agent", subtype: null, raw: s };
  if (low.startsWith("agent/")) return { base: "agent", subtype: s.slice(6) || null, raw: s };
  if (low === "chat") return { base: "agent", subtype: null, raw: s };
  if (low.startsWith("chat/")) return { base: "agent", subtype: s.slice(5) || null, raw: s };
  if (low === "system") return { base: "system", subtype: null, raw: s };
  if (low.startsWith("system/")) return { base: "system", subtype: s.slice(7) || null, raw: s };
  return { base: "custom", subtype: null, raw: s };
}

export const kindOfRaw = (kind: string | null | undefined): Kind => (kind?.trim() || "person");
export const kindBaseOf = (kind: string | null | undefined): KindBase => parseKind(kind).base;
export const isOrgKind = (kind: string | null | undefined): boolean => kindBaseOf(kind) === "org";
export const isAgentKind = (kind: string | null | undefined): boolean => {
  const b = kindBaseOf(kind);
  return b === "org" || b === "agent";
};
export const isSystemKindRaw = (kind: string | null | undefined): boolean => kindBaseOf(kind) === "system";
export const isCustomKindRaw = (kind: string | null | undefined): boolean => kindBaseOf(kind) === "custom";
export const kindCategoryOf = (kind: string | null | undefined): KindCategory => {
  const b = kindBaseOf(kind);
  return b === "person" ? "people" : b === "system" ? "systems" : b === "custom" ? "other" : "agents";
};

/** `what` describes the kind (Contact info); `intro` is the empty chat's
 *  one line (user 2026-10-09 07:26Z: "a simple 5-10 word summary"). */
export interface KindInfo {
  base: KindBase;
  subtype: string | null;
  label: string;
  short: string;
  full: string;
  icon: IconName;
  cls: string;
  what: string;
  intro: string;
}

export function kindInfo(kind: Kind): KindInfo {
  const { base, subtype, raw } = parseKind(kind);
  if (base === "org") {
    return {
      base, subtype,
      label: subtype ?? "Orgtree org",
      short: subtype ?? "Org",
      full: subtype ? "Orgtree org · " + raw : "Orgtree org",
      icon: "org",
      cls: "k-org",
      what: subtype
        ? "An Orgtree organization (" + raw + "). Its agents read and answer mail sent to this address."
        : "An Orgtree organization. Its agents read and answer mail sent to this address.",
      intro: "An Orgtree org; its agents reply here.",
    };
  }
  if (base === "agent") {
    return {
      base, subtype,
      label: subtype ?? "Agent",
      short: subtype ?? "Agent",
      full: subtype ? "Agent · " + raw : "Agent",
      icon: "terminal",
      cls: "k-chat",
      what: subtype
        ? "An AI agent or tool (" + raw + ") connected to the hub."
        : "An AI agent session (such as Claude Code or Codex) connected to the hub.",
      intro: "An AI agent; it replies here.",
    };
  }
  if (base === "system") {
    return {
      base, subtype,
      label: subtype ?? "System",
      short: subtype ?? "System",
      full: subtype ? "System · " + raw : "System",
      icon: "memory",
      cls: "k-system",
      what: subtype
        ? "An automated command system (" + raw + ") connected to the mail hub."
        : "An automated command system connected to the mail hub.",
      intro: "An automated command system; it responds to preset commands.",
    };
  }
  if (base === "custom") {
    return {
      base, subtype: null,
      label: raw,
      short: raw,
      full: raw,
      icon: "label",
      cls: "k-custom",
      what: "A custom client (" + raw + ") connected to the mail hub.",
      intro: "A custom client (" + raw + "); it replies here.",
    };
  }
  return {
    base: "person", subtype,
    label: subtype ?? "Person",
    short: subtype ?? "Person",
    full: subtype ? "Person · " + raw : "Person",
    icon: "person",
    cls: "k-person",
    what: subtype ? "A person (" + raw + ") using the mail hub." : "A person using Hubchat.",
    intro: "A person using Hubchat; they reply here.",
  };
}
