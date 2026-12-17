// A feed's notifications in Hubchat Web (Feeds B3; clarifications P3, K26, K33). Not built yet.
export interface FeedUnread { key: string; slug: string; unread: number; state: "subscribed" | "inspecting" }
export function navigateFeed(_address: string): string | null { return null; }
export function feedTagsToClose(prev: ReadonlyMap<string, number>, _feeds: readonly FeedUnread[], _chatUnread: number): { tags: string[]; next: Map<string, number> } {
  return { tags: [], next: new Map(prev) };
}
