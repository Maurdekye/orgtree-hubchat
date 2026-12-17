// GitHub-flavored markdown for message bodies (user 2026-10-09 08:44Z).
// Message text comes from other people and agents, so it is untrusted, and
// it gets two walls before it reaches dangerouslySetInnerHTML:
//   1. marked parses it, and our renderer turns raw HTML into plain escaped
//      text, drops every link that is not http(s), and never loads a remote
//      picture (a link to it instead);
//   2. DOMPurify then keeps only the tags and attributes listed below, so a
//      slip in (1) still cannot ship a script, a style, an iframe or an
//      event handler.
// Links carry their target in data-href, never href: MessageView's click
// handler sends it to the system browser through openLink, which is http(s)
// only, and the WebView itself never navigates.
import { Marked, type MarkedToken, type Token, type Tokens } from "marked";
import DOMPurify from "dompurify";
import katex from "katex";
import "katex/dist/katex.min.css";
// a selection copied across a formula carries its TeX source, not KaTeX's glyphs
import "katex/contrib/copy-tex";
import { mathBlockStart, mathInlineStart, mathToken, type MathToken } from "./math";
import { resolveMentionTarget } from "./mentions";
import { CALLOUT_LABEL, calloutAt, calloutStart, highlightAt, highlightStart, spanAt, spanClassName, spanStart, type Callout } from "./rich";
import { feedChipHtml, parseFeedToken } from "./feedRefs";
import { chipHtml, nextOref, nodeChip, nodeNameAtStart, NO_OREF_CONTEXT, orefAtStart, parseOref, tokenChip, type OrefContext } from "./orgtreeRefs";

// The message being rendered: what its Orgtree mention chips may do (lib/orgtreeRefs.ts).
// Set for one synchronous parse by md(), and back to "nothing opens" after it.
let orefCtx: OrefContext = NO_OREF_CONTEXT;

/** Where the next bare `@name` that could be an Orgtree node starts: only in a message
 *  that has an org, and never a contact's name, which stays the contact's mention. */
const NODE_SCAN_RE = /(?:^|[^0-9A-Za-z._%+@:/-])@[a-z0-9]/g;
function nextNodeName(s: string): number | undefined {
  if (!orefCtx.nodes) return undefined;
  NODE_SCAN_RE.lastIndex = 0;
  let m: RegExpExecArray | null;
  while ((m = NODE_SCAN_RE.exec(s)) !== null) {
    const at = m.index + m[0].length - 2;
    const name = nodeNameAtStart(s.slice(at));
    if (name && !resolveMentionTarget("@" + name)) return at;
    NODE_SCAN_RE.lastIndex = at + 1;
  }
  return undefined;
}

const ESC: Record<string, string> = { "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" };
export const esc = (s: unknown) => String(s == null ? "" : s).replace(/[&<>"']/g, (c) => ESC[c]);

const COPY_SVG =
  '<svg class="ic" viewBox="0 0 24 24" aria-hidden="true"><path d="M16 1H4c-1.1 0-2 .9-2 2v14h2V3h12V1zm3 4H8c-1.1 0-2 .9-2 2v14c0 1.1.9 2 2 2h11c1.1 0 2-.9 2-2V7c0-1.1-.9-2-2-2zm0 16H8V7h11v14z"/></svg>';

/** The one kind of link a message may carry: http(s), checked twice. */
function safeUrl(href: string | null | undefined): string | null {
  const h = String(href || "").trim();
  if (!/^https?:\/\//i.test(h)) return null;
  try { const p = new URL(h).protocol; return p === "http:" || p === "https:" ? h : null; } catch { return null; }
}

function codeBlock(text: string, lang: string): string {
  const lines = text.replace(/\n$/, "").split("\n").map((l) => {
    const e = esc(l);
    if (lang === "diff" && /^\+/.test(l)) return '<span class="d-add">' + e + "</span>";
    if (lang === "diff" && /^-/.test(l)) return '<span class="d-del">' + e + "</span>";
    return e;
  }).join("\n");
  return '<div class="code"><div class="code-h"><span>' + esc(lang || "text") + "</span>" +
    '<button class="code-copy" data-act="copy-code" title="Copy code">' + COPY_SVG + "<span>Copy</span></button></div>" +
    "<pre><code>" + lines + "</code></pre></div>";
}

// Callout icons (rich messages, lib/rich.ts): Material's info, lightbulb, feedback, warning, report.
const CALLOUT_ICON: Record<Callout, string> = {
  note: "M11 7h2v2h-2zm0 4h2v6h-2zm1-9C6.48 2 2 6.48 2 12s4.48 10 10 10 10-4.48 10-10S17.52 2 12 2zm0 18c-4.41 0-8-3.59-8-8s3.59-8 8-8 8 3.59 8 8-3.59 8-8 8z",
  tip: "M9 21c0 .55.45 1 1 1h4c.55 0 1-.45 1-1v-1H9v1zm3-19C8.14 2 5 5.14 5 9c0 2.38 1.19 4.47 3 5.74V17c0 .55.45 1 1 1h6c.55 0 1-.45 1-1v-2.26c1.81-1.27 3-3.36 3-5.74 0-3.86-3.14-7-7-7zm2.85 11.1l-.85.6V16h-4v-2.3l-.85-.6C7.8 12.16 7 10.63 7 9c0-2.76 2.24-5 5-5s5 2.24 5 5c0 1.63-.8 3.16-2.15 4.1z",
  important: "M20 2H4c-1.1 0-1.99.9-1.99 2L2 22l4-4h14c1.1 0 2-.9 2-2V4c0-1.1-.9-2-2-2zm0 14H5.17L4 17.17V4h16v12zM11 5h2v6h-2zm0 8h2v2h-2z",
  warning: "M1 21h22L12 2 1 21zm12-3h-2v-2h2v2zm0-4h-2v-4h2v4z",
  caution: "M15.73 3H8.27L3 8.27v7.46L8.27 21h7.46L21 15.73V8.27L15.73 3zM19 14.9L14.9 19H9.1L5 14.9V9.1L9.1 5h5.8L19 9.1v5.8zM11 7h2v6h-2zm0 8h2v2h-2z",
};

const link = (href: string, inner: string) => {
  const u = safeUrl(href);
  return u ? '<a class="md-a" data-href="' + esc(u) + '" title="' + esc(u) + '" tabindex="0" role="link">' + inner + "</a>" : inner;
};

// LaTeX math (lib/math.ts has the delimiter rules, which are Orgtree's). KaTeX runs with Orgtree's options:
// no \href or \includegraphics (trust off), strict, bounded macro expansion and sizes, and no macros kept from one
// formula to the next. LaTeX it can't read stays the text as typed, never an error box.
function renderMath(t: MathToken): string {
  try {
    return katex.renderToString(t.text, { displayMode: t.display, output: "htmlAndMathml",
      throwOnError: true, trust: false, strict: "error", maxExpand: 1000, maxSize: 20, macros: {} });
  } catch {
    return esc(t.raw);
  }
}

const MENTION_SCAN_RE = /(?:^|[^0-9A-Za-z._%+-])(@(?:(?:net|org):)?[A-Za-z0-9](?:(?:\.|[_-]+)?[A-Za-z0-9])*)/gi;
const MENTION_HEAD_RE = /^@(?:(?:net|org):)?[A-Za-z0-9](?:(?:\.|[_-]+)?[A-Za-z0-9])*/i;

const marked = new Marked({
  gfm: true,
  // a chat line break is a line break, as it always was here
  breaks: true,
  tokenizer: {
    // Plain text must stay plain: a message that merely starts with spaces is
    // not a code block, and a line over "---" is not a heading.
    code: () => undefined,
    lheading: () => undefined,
    // Raw HTML is only ever text here. As a block it would swallow every
    // line up to the next blank one, markdown included; as inline it is
    // escaped where it stands.
    html: () => undefined,
  },
  extensions: [{
    // display math alone on its lines, then inline math: before the mentions, so an @ in a formula stays in it
    name: "mathBlock",
    level: "block",
    start: (s: string) => mathBlockStart(s),
    tokenizer: (src: string) => mathToken(src, true),
    renderer: (t: Tokens.Generic) => renderMath(t as MathToken),
  }, {
    name: "mathInline",
    level: "inline",
    start: (s: string) => mathInlineStart(s),
    tokenizer: (src: string) => mathToken(src, false),
    renderer: (t: Tokens.Generic) => renderMath(t as MathToken),
  }, {
    // A callout (rich messages): `> [!WARNING] title` and the quoted lines under it. Before
    // marked's blockquote, which would read it as a quote whose first words are "[!WARNING]".
    name: "callout",
    level: "block",
    start: (s: string) => calloutStart(s),
    tokenizer(src: string) {
      const c = calloutAt(src);
      if (!c) return undefined;
      return { type: "callout", raw: c.raw, kind: c.kind, title: this.lexer.inlineTokens(c.title), tokens: this.lexer.blockTokens(c.body, []) };
    },
    renderer(t: Tokens.Generic) {
      const kind = t.kind as Callout;
      const title = (t.title as Token[]).length ? this.parser.parseInline(t.title as Token[]) : esc(CALLOUT_LABEL[kind]);
      return '<div class="callout co-' + kind + '"><div class="callout-h"><svg class="ic" viewBox="0 0 24 24" aria-hidden="true"><path d="' +
        CALLOUT_ICON[kind] + '"/></svg><span>' + title + "</span></div>" + this.parser.parse(t.tokens as Token[]) + "</div>";
    },
  }, {
    // ==highlight== (rich messages)
    name: "highlight",
    level: "inline",
    start: (s: string) => highlightStart(s),
    tokenizer(src: string) {
      const h = highlightAt(src);
      return h ? { type: "highlight", raw: h.raw, tokens: this.lexer.inlineTokens(h.text) } : undefined;
    },
    renderer(t: Tokens.Generic) { return '<mark class="rx rx-hl">' + this.parser.parseInline(t.tokens as Token[]) + "</mark>"; },
  }, {
    // [text]{.red .big} (rich messages): only the classes lib/rich.ts lists, else plain text
    name: "rspan",
    level: "inline",
    start: (s: string) => spanStart(s),
    tokenizer(src: string) {
      const m = spanAt(src);
      return m ? { type: "rspan", raw: m.raw, classes: m.classes, tokens: this.lexer.inlineTokens(m.text) } : undefined;
    },
    renderer(t: Tokens.Generic) {
      const classes = t.classes as string[];
      const tag = classes.includes("hl") ? "mark" : "span";
      return "<" + tag + ' class="' + spanClassName(classes) + '">' + this.parser.parseInline(t.tokens as Token[]) + "</" + tag + ">";
    },
  }, {
    // An Orgtree mention token (`@item:org/slug` and its kin): a chip, before the
    // contact mentions so `@app:…` never reads as a contact named "app".
    name: "oref",
    level: "inline",
    start: (s: string) => nextOref(s),
    tokenizer(src: string) {
      const ref = orefAtStart(src);
      // a feed mention (lib/feedRefs.ts): its own chip, which FeedMention.tsx draws once the core has answered
      if (ref?.kind === "feed") { const t = parseFeedToken(ref.token); return t ? { type: "oref", raw: ref.token, html: feedChipHtml(t) } : undefined; }
      return ref ? { type: "oref", raw: ref.token, html: chipHtml(tokenChip(ref, orefCtx)) } : undefined;
    },
    renderer: (t: Tokens.Generic) => String(t.html),
  }, {
    name: "addr",
    level: "inline",
    start: (s: string) => {
      MENTION_SCAN_RE.lastIndex = 0;
      let m: RegExpExecArray | null;
      while ((m = MENTION_SCAN_RE.exec(s)) !== null) {
        const raw = m[1]!;
        const at = m.index + (m[0].length - raw.length);
        const next = s[at + raw.length];
        if (next && /[0-9A-Za-z@]/.test(next)) continue;
        if (resolveMentionTarget(raw)) return at;
      }
      return undefined;
    },
    tokenizer(src: string) {
      const m = MENTION_HEAD_RE.exec(src);
      if (!m) return undefined;
      const raw = m[0];
      const next = src[raw.length];
      if (next && /[0-9A-Za-z@]/.test(next)) return undefined;
      const resolved = resolveMentionTarget(raw);
      if (!resolved) return undefined;
      return { type: "addr", raw, slug: resolved.slug, label: resolved.label, title: resolved.title };
    },
    renderer: (t: Tokens.Generic) =>
      '<a class="addr mention" data-slug="' + esc(t.slug) + '" title="' + esc(t.title || t.label || ("@net:" + t.slug)) + '" tabindex="0" role="link">' + esc(t.label || ("@net:" + t.slug)) + "</a>",
  }, {
    // A bare `@name` that is no contact, in a message with an org: that org's agent or
    // project, as one generic chip (user 2026-11-08 m0dc5cb44bd7f, m7c183781895c Q1/Q3).
    name: "onode",
    level: "inline",
    start: (s: string) => nextNodeName(s),
    tokenizer(src: string) {
      const name = orefCtx.nodes ? nodeNameAtStart(src) : null;
      if (!name || resolveMentionTarget("@" + name)) return undefined;
      const chip = nodeChip(name, orefCtx);
      return chip ? { type: "onode", raw: "@" + name, html: chipHtml(chip) } : undefined;
    },
    renderer: (t: Tokens.Generic) => String(t.html),
  }],
  renderer: {
    html: ({ text, block }) => {
      const e = esc(text).replace(/\n/g, "<br>");
      return block ? "<p>" + e.replace(/(<br>)+$/, "") + "</p>" : e;
    },
    code: ({ text, lang }) => codeBlock(text, (lang || "").trim().split(/\s+/)[0] || ""),
    heading({ tokens, depth }) {
      return "<h" + depth + ' class="md-h md-h' + Math.min(depth, 3) + '">' + this.parser.parseInline(tokens) + "</h" + depth + ">";
    },
    link({ href, tokens }) { return link(href, this.parser.parseInline(tokens)); },
    // never fetch a picture a stranger points at: show its description as a link
    image: ({ href, text }) => link(href, esc(text || href)),
    checkbox: ({ checked }) => '<span class="md-task' + (checked ? " on" : "") + '" aria-hidden="true"></span> ',
    tablecell(t) {
      const tag = t.header ? "th" : "td";
      return "<" + tag + (t.align ? ' class="al-' + t.align + '"' : "") + ">" + this.parser.parseInline(t.tokens) + "</" + tag + ">";
    },
    table(t) {
      const row = (cells: Tokens.TableCell[]) => "<tr>" + cells.map((c) => this.tablecell(c)).join("") + "</tr>";
      return '<div class="md-table"><table><thead>' + row(t.header) + "</thead><tbody>" + t.rows.map(row).join("") + "</tbody></table></div>";
    },
  },
});

// What KaTeX writes (htmlAndMathml): MathML for screen readers and copying, and spans with inline sizes,
// plus SVG for stretchy symbols. A message's own markup can't make any of it: raw HTML is text here.
const MATH_TAGS = ["math", "semantics", "annotation", "mrow", "mi", "mn", "mo", "ms", "mtext", "mspace", "mfrac", "msqrt", "mroot",
  "msub", "msup", "msubsup", "mover", "munder", "munderover", "mtable", "mtr", "mtd", "mstyle", "mpadded", "mphantom", "menclose", "line"];
const MATH_ATTRS = ["style", "xmlns", "encoding", "display", "mathvariant", "mathcolor", "mathbackground", "mathsize", "stretchy", "fence",
  "separator", "lspace", "rspace", "accent", "accentunder", "columnalign", "columnlines", "columnspacing", "rowlines", "rowspacing",
  "displaystyle", "scriptlevel", "width", "height", "depth", "voffset", "minsize", "maxsize", "largeop", "linethickness", "notation",
  "preserveAspectRatio", "x1", "y1", "x2", "y2", "stroke-width"];
const MATH_ATTR_SET = new Set(MATH_ATTRS.map((a) => a.toLowerCase()));
const inMath = (n: Element) => !!n.closest?.(".katex");

const PURIFY = {
  ALLOWED_TAGS: [
    "p", "br", "hr", "strong", "em", "del", "mark", "code", "pre", "a", "span", "div", "button",
    "ul", "ol", "li", "blockquote", "h1", "h2", "h3", "h4", "h5", "h6",
    "table", "thead", "tbody", "tr", "th", "td", "svg", "path",
    // KaTeX's output, kept only inside its .katex root (the hook below)
    ...MATH_TAGS,
  ],
  ALLOWED_ATTR: ["class", "title", "data-href", "data-slug", "data-oref", "data-act", "start", "viewBox", "d", "aria-hidden", "tabindex", "role", "dir", ...MATH_ATTRS],
  ALLOW_DATA_ATTR: false,
  ALLOW_ARIA_ATTR: false,
  ALLOW_UNKNOWN_PROTOCOLS: false,
};
// the only attributes that can lead anywhere: data-href must be http(s)
DOMPurify.addHook("afterSanitizeAttributes", (n) => {
  // KaTeX's attributes live only under its own root; its inline styles are sizes and \color, never a url
  if (!inMath(n)) {
    for (const a of [...n.attributes]) if (MATH_ATTR_SET.has(a.name.toLowerCase())) n.removeAttribute(a.name);
  } else if (/url\s*\(|expression\s*\(|@import|\\/i.test(n.getAttribute("style") || "")) n.removeAttribute("style");
  if (n.hasAttribute("data-href") && !safeUrl(n.getAttribute("data-href"))) n.removeAttribute("data-href");
  if (n.nodeName === "A" && n.classList.contains("md-a") && !n.hasAttribute("data-href")) n.removeAttribute("class");
  if (n.hasAttribute("data-act") && n.getAttribute("data-act") !== "copy-code") n.removeAttribute("data-act");
  // an Orgtree chip's token: only on a chip, and only one the grammar reads
  if (n.hasAttribute("data-oref") && !(n.nodeName === "A" && n.classList.contains("oref") && parseOref(n.getAttribute("data-oref") || "")))
    n.removeAttribute("data-oref");
  // keyboard reach for links and addresses (they carry no href): only tabindex 0 and role link, only on them
  const linky = n.nodeName === "A" && (n.hasAttribute("data-href") || n.hasAttribute("data-slug")
    || (n.classList.contains("oref") && n.classList.contains("on") && n.hasAttribute("data-oref")));
  if (n.hasAttribute("tabindex") && !(linky && n.getAttribute("tabindex") === "0")) n.removeAttribute("tabindex");
  if (n.hasAttribute("role") && !(linky && n.getAttribute("role") === "link")) n.removeAttribute("role");
  // each block takes its own direction (Arabic, Hebrew), without mirroring the layout. A list or
  // blockquote takes ONE direction, the browser's dir="auto" over its text, so every marker and
  // the quote rule sit on the side its indent is on. The blocks inside it carry no dir of their
  // own (dir="auto" would skip them and resolve left-to-right): they follow it, and CSS reads each
  // one's text with unicode-bidi: plaintext. A nested list or quote takes its own.
  if (/^(OL|UL|BLOCKQUOTE)$/.test(n.nodeName)) n.setAttribute("dir", "auto");
  else if (/^(P|H[1-6]|TD|TH)$/.test(n.nodeName) && !n.parentElement?.closest("ol, ul, blockquote")) n.setAttribute("dir", "auto");
  else if (n.hasAttribute("dir")) n.removeAttribute("dir");
});

/** The second wall, on its own: only the allow-listed tags and attributes survive. */
export const clean = (html: string): string => DOMPurify.sanitize(html, PURIFY) as unknown as string;

/** Markdown to HTML that is safe for dangerouslySetInnerHTML. `oref`: what this message's
 *  Orgtree mention chips may do (lib/orgtreeRefs.ts orefContext); without it they only show. */
export function md(src: string, oref: OrefContext = NO_OREF_CONTEXT): string {
  orefCtx = oref;
  try {
    return clean((marked.parse(String(src || "").replace(/\r\n?/g, "\n"), { async: false }) as string).trim());
  } finally {
    orefCtx = NO_OREF_CONTEXT;
  }
}

/** Bundled guide only: preserve local section links without widening the
 * message renderer's http(s)-only policy. The private URL survives the same
 * sanitizer, then becomes a non-navigating data target handled by GuideBody. */
export function guideMd(src: string): string {
  const prefix = "https://hubchat-guide.invalid/";
  const html = marked.parse(src, { async: false, walkTokens(token) {
    if (token.type === "link" && token.href.startsWith("#")) token.href = prefix + token.href;
  } }) as string;
  return clean(html.trim()).split(`data-href="${prefix}#`).join('data-href="#')
    .split(`title="${prefix}#`).join('title="#');
}

// --- plain one-line text, for the chat list and quotes ----------------------

function flat(ts: Token[] | undefined): string {
  let out = "";
  for (const tok of ts || []) {
    // a formula reads as its source, delimiters and all
    if (tok.type === "mathInline") { out += tok.raw; continue; }
    if (tok.type === "mathBlock") { out += " " + tok.raw + " "; continue; }
    // a callout reads as its label (or title), then its words
    if (tok.type === "callout") {
      const g = tok as Tokens.Generic;
      const title = flat(g.title as Token[]).trim();
      out += " " + (title || CALLOUT_LABEL[g.kind as Callout]) + ": " + flat(g.tokens) + " ";
      continue;
    }
    const t = tok as MarkedToken;
    switch (t.type) {
      case "code": out += " [code] "; break;
      case "html": out += t.raw; break;
      case "image": out += t.text; break;
      case "hr": case "br": case "space": out += " "; break;
      case "def": case "checkbox": break;
      case "table": out += " " + [t.header, ...t.rows].map((r) => r.map((c) => flat(c.tokens)).join(" ")).join(" ") + " "; break;
      case "list": out += " " + t.items.map((i) => flat(i.tokens)).join(" ") + " "; break;
      case "paragraph": case "heading": case "blockquote": out += " " + flat(t.tokens) + " "; break;
      default: {
        const g = t as Tokens.Generic;
        out += g.tokens ? flat(g.tokens) : String(g.text ?? g.raw ?? "");
      }
    }
  }
  return out;
}

const plainCache = new Map<string, string>();
/** Plain one-line text for previews: the words, without the markdown. */
export function plain(src: string): string {
  const s = String(src || "");
  const hit = plainCache.get(s);
  if (hit !== undefined) return hit;
  const out = flat(marked.lexer(s.replace(/\r\n?/g, "\n"))).replace(/\s+/g, " ").trim();
  if (plainCache.size > 400) plainCache.clear();
  plainCache.set(s, out);
  return out;
}
