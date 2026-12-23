// Short confirmations ("Address copied"). Desktop shows .toast, Android .snack.
import { useSyncExternalStore } from "react";

export interface Toast { id: number; text: string }
let list: Toast[] = [];
let seq = 0;
const subs = new Set<() => void>();
const emit = () => subs.forEach((f) => f());

/** `stay`: how long it is shown (ms), instead of a time by its length. */
export function toast(text: string, stay?: number): void {
  const t = { id: ++seq, text };
  list = [...list.slice(-2), t];
  emit();
  // a sentence stays long enough to be read
  const ms = stay ?? Math.min(8000, Math.max(2600, 1200 + 60 * text.length));
  setTimeout(() => { list = list.filter((x) => x !== t); emit(); }, ms);
}

export function useToasts(): Toast[] {
  return useSyncExternalStore((f) => { subs.add(f); return () => { subs.delete(f); }; }, () => list);
}
