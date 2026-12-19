// A contact's hub chips (user 2026-12-19 m093c9b4426d8 "if in more than a few it should be collapsed and hoverable to
// see the full list"; names-win-over-chips ruling 2026-12-19 19:06Z): display names get their full natural width first,
// and chips take only the leftover space. In normal mode up to two hubs show as chips and three or more show the first
// chip and "+(N-1)". When leftover space is too small for that, count mode collapses to only "+N" (N = total known
// hubs, hover/tap still shows all hubs). When even "+N" doesn't fit, none mode hides chips completely before the name
// truncates. Hubs the app doesn't know are skipped and not counted, as the rows did before.
import type { HubStatus } from "../api";

export type ChipHub = { url: string; name: string; connected: boolean };

/** At most this many chips stand alone; past it the row shows the first and "+N". */
export const HUB_CHIPS_MAX = 2;

/** How a contact row renders its hub chips for the available space after the display name. */
export type HubChipsMode = "normal" | "count" | "none";

/** Known hubs for a contact, in the contact's order (unknown hubs skipped and uncounted). */
export function knownHubs(urls: readonly string[], hubs: readonly HubStatus[]): ChipHub[] {
  const known: ChipHub[] = [];
  for (const url of urls) {
    const h = hubs.find((x) => x.url === url);
    if (h) known.push({ url, name: h.name, connected: h.state === "connected" });
  }
  return known;
}

/** The chips a contact row shows (`shown`) and the hubs folded behind "+N" (`more`), in the contact's order. */
export function hubChips(
  urls: readonly string[],
  hubs: readonly HubStatus[],
  mode: HubChipsMode = "normal",
): { shown: ChipHub[]; more: ChipHub[] } {
  const known = knownHubs(urls, hubs);
  if (!known.length || mode === "none") return { shown: [], more: [] };
  if (mode === "count") return { shown: [], more: known };
  return known.length <= HUB_CHIPS_MAX ? { shown: known, more: [] } : { shown: known.slice(0, 1), more: known.slice(1) };
}

/** Pick the richest chip mode that fits inside `room` px without stealing space from the display name. */
export function hubChipsFit(o: { room: number; count: number; normalMin: number; countMin: number }): HubChipsMode {
  if (o.count <= 0) return "none";
  if (o.room >= o.normalMin) return "normal";
  if (o.room >= o.countMin) return "count";
  return "none";
}
