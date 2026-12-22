import type { HubStatus } from "../api";
import { heldHubs } from "./threads.ts";

export type SendLimit = { hub: HubStatus; bytes: number };

/** How much one message may hold: what the hub it takes next (`via`) accepts, else a connected hub that reaches the
 *  contact (`reach`), else the smallest limit among connected hubs (else among all hubs).
 *  `held`: for a thread, the hubs that hold it; its message goes only through one of those, so only they count. A
 *  thread no hub of ours holds has no limit to show (nothing can be sent in it). */
export function sendLimit(hubs: HubStatus[], reach: (hubs: HubStatus[]) => HubStatus | undefined, held?: readonly string[] | null, via?: string | null): SendLimit | null {
  const of = (hub: HubStatus): SendLimit => ({ hub, bytes: hub.max_attachment_bytes });
  if (held) {
    const on = heldHubs(hubs, held, via);
    if (on.next) return of(on.next);
    hubs = on.hubs;
  }
  const next = (via && hubs.find((h) => h.url === via)) || reach(hubs);
  if (next) return of(next);
  const up = hubs.filter((h) => h.state === "connected");
  const list = up.length ? up : hubs.filter((h) => h.state !== "disabled");
  return list.length ? of(list.reduce((a, b) => (b.max_attachment_bytes < a.max_attachment_bytes ? b : a))) : null;
}
