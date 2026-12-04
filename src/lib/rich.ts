// Rich messages (Itamar's idea, 2026-12-04, docs/rich-messages.md): structure and emphasis in a
// message, the same for people and agents, written as plain markdown text so a Hubchat without
// this (or any plain-text reader) still shows something readable. No new message format: it is
// all in the body.
//   > [!WARNING] Optional title      a callout (GitHub's alert syntax): NOTE TIP IMPORTANT WARNING CAUTION
//   ==text==                          a highlight
//   [text]{.red .big}                 a span from a closed list of classes (pandoc's bracketed span)
// Pure rules, no DOM: md.ts renders what this finds (tools/rich.test.ts).

export const CALLOUTS = ["note", "tip", "important", "warning", "caution"] as const;
export type Callout = (typeof CALLOUTS)[number];
export const CALLOUT_LABEL: Record<Callout, string> = { note: "Note", tip: "Tip", important: "Important", warning: "Warning", caution: "Caution" };

/** The only classes a span may name: theme colours, a highlight and two sizes. Anything else
 *  leaves the whole span as typed, so a typo shows rather than vanishing. */
export const SPAN_COLORS = ["red", "orange", "yellow", "green", "blue", "purple", "gray"] as const;
export const SPAN_CLASSES: ReadonlySet<string> = new Set([...SPAN_COLORS, "hl", "big", "small"]);

// ---- callouts -------------------------------------------------------------

export interface CalloutMatch { raw: string; kind: Callout; title: string; body: string }

// the marker line, then every following line that is still quoted (no lazy continuation)
const CALLOUT_RE = /^ {0,3}> ?\[!(note|tip|important|warning|caution)\][^\S\n]*([^\n]*)(?:\n|$)((?: {0,3}>[^\n]*(?:\n|$))*)/i;

/** A callout at the very start of `src`, or undefined. */
export function calloutAt(src: string): CalloutMatch | undefined {
  const m = CALLOUT_RE.exec(src);
  if (!m) return undefined;
  const body = m[3]!.split("\n").map((l) => l.replace(/^ {0,3}> ?/, "")).join("\n").replace(/\n+$/, "");
  return { raw: m[0], kind: m[1]!.toLowerCase() as Callout, title: m[2]!.trim(), body };
}

/** Where the next callout starts (at a line start), or undefined. */
export function calloutStart(src: string): number | undefined {
  const m = /(?:^|\n) {0,3}> ?\[!(?:note|tip|important|warning|caution)\]/i.exec(src);
  if (!m) return undefined;
  return m.index + (m[0].startsWith("\n") ? 1 : 0);
}

// ---- highlight: ==text== --------------------------------------------------

// not `a == b`, not `===`: text right inside both marks, and the closing mark is not followed by
// a word character or another `=`
const HL_RE = /^==(?![\s=])([^\n]*?[^\s=\\])==(?![=\w])/;

export interface HighlightMatch { raw: string; text: string }
export function highlightAt(src: string): HighlightMatch | undefined {
  const m = HL_RE.exec(src);
  return m ? { raw: m[0], text: m[1]! } : undefined;
}

const HL_SCAN = /(?:^|[^=\w])==(?![\s=])/g;
/** Where the next highlight starts: a `==` not glued to a word or another `=` before it. */
export function highlightStart(src: string): number | undefined {
  HL_SCAN.lastIndex = 0;
  let m: RegExpExecArray | null;
  while ((m = HL_SCAN.exec(src)) !== null) {
    const at = m.index + m[0].length - 2;
    if (highlightAt(src.slice(at))) return at;
    HL_SCAN.lastIndex = at + 1;
  }
  return undefined;
}

// ---- span: [text]{.class ...} --------------------------------------------

export interface SpanMatch { raw: string; text: string; classes: string[] }

// one level of brackets inside, so `[see [1]]{.gray}` works; no line breaks
const SPAN_RE = /^\[((?:[^[\]\n\\]|\\.|\[[^[\]\n]*\])+)\]\{((?:[^\S\n]*\.[a-z]+)+)[^\S\n]*\}/;

export function spanAt(src: string): SpanMatch | undefined {
  const m = SPAN_RE.exec(src);
  if (!m) return undefined;
  const classes = m[2]!.trim().split(/\s+/).map((c) => c.slice(1));
  if (!classes.every((c) => SPAN_CLASSES.has(c))) return undefined;
  return { raw: m[0], text: m[1]!, classes: [...new Set(classes)] };
}

const SPAN_SCAN = /\[/g;
export function spanStart(src: string): number | undefined {
  SPAN_SCAN.lastIndex = 0;
  let m: RegExpExecArray | null;
  while ((m = SPAN_SCAN.exec(src)) !== null) {
    if (m.index > 0 && src[m.index - 1] === "\\") continue;
    if (spanAt(src.slice(m.index))) return m.index;
  }
  return undefined;
}

/** The CSS classes a span renders with: `rx` plus `rx-<class>`, in a fixed order. */
export function spanClassName(classes: string[]): string {
  return ["rx", ...[...SPAN_CLASSES].filter((c) => classes.includes(c)).map((c) => "rx-" + c)].join(" ");
}
