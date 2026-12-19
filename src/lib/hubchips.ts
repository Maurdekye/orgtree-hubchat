// A contact's hub chips (user 2026-12-19 m093c9b4426d8 "if in more than a few it should be collapsed and hoverable to
// see the full list"; coordinator rulings on @ticket:orgtree/hubchat-collapse-a-contact-s-hub-chips-when-it-i): up to
// two hubs show as chips; three or more show the first chip and a "+N" for the rest. Hubs the app doesn't know are
// skipped and not counted, as the rows did before.
import type { HubStatus } from "../api";

export type ChipHub = { url: string; name: string; connected: boolean };

/** At most this many chips stand alone; past it the row shows the first and "+N". */
export const HUB_CHIPS_MAX = 2;

/** The chips a contact row shows (`shown`) and the hubs folded behind "+N" (`more`), in the contact's order. */
export function hubChips(urls: readonly string[], hubs: readonly HubStatus[]): { shown: ChipHub[]; more: ChipHub[] } {
  const known: ChipHub[] = [];
  for (const url of urls) {
    const h = hubs.find((x) => x.url === url);
    if (h) known.push({ url, name: h.name, connected: h.state === "connected" });
  }
  return known.length <= HUB_CHIPS_MAX ? { shown: known, more: [] } : { shown: known.slice(0, 1), more: known.slice(1) };
}
