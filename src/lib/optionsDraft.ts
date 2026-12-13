// Validation and formatting helpers for Hubchat's "Options" attachment
// (Hubchat 1.8.0, docket hubchat-options-attachment-people-can-ask-questi).
// Mirrors crates/hubchat-core/src/questions.rs and Orgtree's net_cards.rs:
// 0 filled options -> plain free-response question (kind="question", no buttons);
// 1 filled option -> invalid;
// 2-10 filled options -> single- or multiple-choice question card.
import type { Answer, DraftQuestion, QuestionMeta } from "../api";

export const MAX_OPTIONS = 10;
export const MAX_OPTION_CHARS = 100;
export const META_MAX = 4096;

const CONTROL_RE = /[\u0000-\u001f\u007f-\u009f]/;
const CONTROL_GLOBAL_RE = /[\u0000-\u001f\u007f-\u009f]/g;

/** Count Unicode scalar values (matching Rust's `str::chars().count()`). */
export function optionCharCount(s: string): number {
  return Array.from(s).length;
}

/** Collapse line breaks / tabs to single spaces and strip other control chars for a single option input. */
export function sanitizeOptionInput(s: string): string {
  return s.replace(/[\r\n\t]+/g, " ").replace(CONTROL_GLOBAL_RE, "");
}

/** Split multi-line pasted text into non-empty sanitized option labels. */
export function splitPastedOptions(raw: string): string[] {
  return raw
    .split(/\r?\n/)
    .map((line) => sanitizeOptionInput(line).trim())
    .filter((line) => line.length > 0);
}

/** Exact plain-text suffix matching `hubchat-core/src/questions.rs::options_text`. */
export function optionsSuffix(q: QuestionMeta): string {
  const head = q.multiple ? "\n\nPick one or more:" : "\n\nPick one:";
  return head + q.options.map((o, i) => `\n${i + 1}. ${o}`).join("");
}

/** Worst-case `meta` size check against Mail hub's 4096-byte cap (`META_MAX`). */
export function optionsMetaFits(
  q: QuestionMeta,
  replies: readonly string[] = [],
  answers: readonly Answer[] = [],
): boolean {
  const qObj: { options: string[]; multiple?: true } = q.multiple
    ? { options: q.options, multiple: true }
    : { options: q.options };
  const payload: Record<string, unknown> = {
    ...(replies.length > 1 ? { replies } : {}),
    ...(answers.length ? { answers } : {}),
    question: qObj,
    fallback: [4294967295, 4294967295],
    fallbacks: [
      [0, 4294967295],
      [4294967295, 4294967295],
    ],
  };
  return new TextEncoder().encode(JSON.stringify(payload)).length <= META_MAX;
}

export interface OptionsValidation {
  valid: boolean;
  /** Non-null when 2-10 valid options are present; null for a valid 0-option plain question or invalid draft. */
  question: QuestionMeta | null;
  error: string | null;
  rowErrors: Record<number, string>;
  filledCount: number;
}

export function validateOptionsDraft(
  draft: DraftQuestion,
  replies: readonly string[] = [],
  answers: readonly Answer[] = [],
): OptionsValidation {
  const rowErrors: Record<number, string> = {};
  const filled: { idx: number; label: string }[] = [];
  const seen = new Set<string>();

  for (let i = 0; i < draft.options.length; i++) {
    const trimmed = draft.options[i].trim();
    if (!trimmed) continue;
    filled.push({ idx: i, label: trimmed });
    if (CONTROL_RE.test(trimmed)) {
      rowErrors[i] = "Options must be single-line text without control characters";
    } else if (optionCharCount(trimmed) > MAX_OPTION_CHARS) {
      rowErrors[i] = `At most ${MAX_OPTION_CHARS} characters`;
    } else {
      const key = trimmed.toLowerCase();
      if (seen.has(key)) {
        rowErrors[i] = "Options must be different";
      } else {
        seen.add(key);
      }
    }
  }

  const filledCount = filled.length;
  if (filledCount === 0) {
    return { valid: true, question: null, error: null, rowErrors: {}, filledCount: 0 };
  }
  const firstRowErr = Object.values(rowErrors)[0] ?? null;
  if (filledCount === 1) {
    return {
      valid: false,
      question: null,
      error: firstRowErr ?? "Add at least 2 options, or clear this option to send an open question.",
      rowErrors,
      filledCount,
    };
  }
  if (filledCount > MAX_OPTIONS) {
    return {
      valid: false,
      question: null,
      error: `A question can have at most ${MAX_OPTIONS} options.`,
      rowErrors,
      filledCount,
    };
  }
  if (firstRowErr) {
    return {
      valid: false,
      question: null,
      error: firstRowErr,
      rowErrors,
      filledCount,
    };
  }
  const question: QuestionMeta = {
    options: filled.map((f) => f.label),
    multiple: draft.multiple === true,
  };
  if (!optionsMetaFits(question, replies, answers)) {
    return {
      valid: false,
      question: null,
      error: "These options are too large to send together. Shorten them or send in two messages.",
      rowErrors,
      filledCount,
    };
  }
  return { valid: true, question, error: null, rowErrors: {}, filledCount };
}
