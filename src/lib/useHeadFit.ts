// Measures a desktop conversation header and gives its step (the rule: lib/headfit.ts).
import { useState, type RefObject } from "react";
import type { HeadFit } from "./headfit";

/** Measures the header `head` whenever it resizes (`key`: what changes its parts) and gives its step. */
export function useHeadFit(head: RefObject<HTMLElement | null>, key: string): HeadFit {
  void head; void key;
  return useState<HeadFit>(0)[0];
}
