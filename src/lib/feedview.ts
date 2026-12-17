// The feed view's rules (Feeds B3; design 5.3, mockup sections 3 and 7). Red-test skeleton: the shapes only.
//
// ⚠ PURE: tools/feed-view.test.ts runs this file in Node, so its imports name their files with the extension.
import type { FeedPost, FeedState } from "../api";

export const NEAR_TOP = 400;
export const SKIPPED_TEXT = "";

export type FeedRow =
  | { k: "divider"; n: number }
  | { k: "day"; t: number }
  | { k: "since"; n: number }
  | { k: "skipped"; above: string }
  | { k: "post"; post: FeedPost; first: boolean };

export function feedRows(_tl: { posts: readonly FeedPost[]; unread_behind: number }): FeedRow[] { return []; }
export type TopAction = "unread" | "older" | null;
export function topAction(_o: { top: number; prevTop: number; following: boolean; unreadBehind: number; older: number; busy: boolean }): TopAction { return null; }
export function fillAction(_o: { fits: boolean; unreadBehind: number; older: number; busy: boolean }): "older" | null { return null; }
export function upJump(_n: number): { show: boolean; count: number; label: string } { return { show: false, count: 0, label: "" }; }
export const feedTitle = (_f: { name: string | null; slug: string }): string => "";
export const feedStatusLine = (_s: FeedState): string => "";
export const feedPlaceholder = (_slug: string, _hub: string): string => "";
export const feedFilesNote = (_hub: string): string => "";
export const dividerText = (_n: number): string => "";
export const sinceText = (_n: number): string => "";
