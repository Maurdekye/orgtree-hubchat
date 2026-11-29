// What Re-fetch says (docket hubchat-reliably-fetch-dm-history-from-every-con): no imports, so a node test reads it.
import type { Refetched } from "../api";

export const REFETCH_LABEL = "Re-fetch older messages";

/** What a finished Re-fetch says: what it found, then which hubs it couldn't ask or didn't finish. */
export function refetchText(r: Refetched, name: (url: string) => string): string {
  const found = r.added === 0 ? "No missing messages found" : r.added === 1 ? "Found 1 older message" : `Found ${r.added} older messages`;
  const parts = [found];
  if (r.unreachable.length) parts.push(`${r.unreachable.map(name).join(", ")} couldn't be reached; try again when ${r.unreachable.length === 1 ? "it's" : "they're"} back`);
  if (r.more.length) parts.push(`${r.more.map(name).join(", ")} ${r.more.length === 1 ? "has" : "have"} more; Re-fetch again for the rest`);
  return parts.join(". ") + ".";
}
