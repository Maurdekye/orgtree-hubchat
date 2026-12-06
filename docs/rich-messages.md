# Rich messages

Itamar's idea (2026-12-04, overnight task "rich-messages"): conversations more organized than a plain chat.
Messages from people and agents alike carry structure and emphasis: headings, callout boxes, highlights,
colours and sizes. Hubchat 1.6.1 (Itamar's patch, taken in with the review changes below).

## What you write

All of it is text in the message body, read by the Markdown renderer Hubchat already has (`src/lib/md.ts`).
There is no new message format, no `meta`, no hub feature: an agent writes the same characters a person types.

| Syntax | Result |
| --- | --- |
| `#`, `##`, `###` | headings (already there before this) |
| `> [!NOTE]` / `[!TIP]` / `[!IMPORTANT]` / `[!WARNING]` / `[!CAUTION]`, optional title after it, the box's lines quoted under it | a callout: tinted box, accent bar, icon, the title or the kind's name |
| `==text==` | a highlight (yellow) |
| `[text]{.red}` | a span; classes `.red .orange .yellow .green .blue .purple .gray`, `.hl` (a highlight in that colour), `.big`, `.small`, combinable |

The syntaxes are borrowed, so agents already know them and other renderers degrade gracefully:
callouts are GitHub's alerts (GitHub and Obsidian render them), `==` is the common highlight extension,
and `[text]{.class}` is pandoc's bracketed span.

## Plain-text fallback

A stock Hubchat (or any plain reader) shows exactly what was typed. A callout is a quote whose first
words are `[!WARNING] Deploy freeze`; a span reads `[3 passed]{.green}`. Both stay legible, which is why
these syntaxes were chosen over HTML or invisible markers. The chat list and reply quotes (`plain()`)
read a callout as `Title: words` (the kind's name when it has no title), and spans and highlights as
their words.

## Rules

- Pure rules in `src/lib/rich.ts`, no DOM; `md.ts` renders them as marked extensions.
- A callout starts at a quote line whose first thing is the marker and runs over the following quoted
  lines only (no lazy continuation). Its body is ordinary Markdown, nested quotes and all. An unknown
  kind (`[!TODO]`) is an ordinary quote.
- `==text==` needs text right inside both marks and no word character or `=` glued to either side, so
  `a == b`, `x==y==z` and `===` stay text.
- A span names only classes from the closed list (`SPAN_CLASSES`); one unknown class leaves the whole
  span as typed. No free colours, no style attribute: colours are theme tokens (`--rx-*` in
  `tokens.css`, on every theme scope; `--orange` and `--purple` are new, the rest reuse `--bad`,
  `--warn`, `--ok`, `--sky`, `--dim`), so a sender can't make text invisible on someone else's theme.
- Code spans and fences keep their precedence: nothing inside them is rich.
  A highlight or span never ends inside a code span: code spans pair backtick runs of equal length
  (CommonMark, so a double-backtick span may hold `==` or `]{`); the next closing mark after the span
  wins, or it stays as typed. Orgtree renders the same rules from its copy, `apps/desktop/renderer/src/canvas/rich.ts`.
- A highlight is at most 1000 characters, on one line; a longer one stays as typed.
- Cost (review 2026-12-06): marked calls each extension's `start` once per text token on the rest of the
  message, so a `start` is only a cheap hint (the first plausible `==`, unescaped `[`, or `[!KIND]` at a quote
  line's start) and never validates later candidates; the tokenizers decide. Validating there made one 32 KB
  message take 26 s to render. Keep every rule linear: `tools/rich.test.ts` bounds the rules on 64 KB of
  adversarial text, and the mounted proof bounds the whole renderer.
- The sanitizer gains only the `mark` tag. Classes come from the renderer alone; raw HTML in a message
  is still text.
- The Help guide (`docs/setup.md` section 11) teaches people the same syntax; the styles apply to the
  guide too.

## Tests

- `node --test tools/rich.test.ts`: the rules (13 tests, including the cost bound).
- `node tools/proof-rich.mjs [repo]`: the mounted App on a synthetic agent chat in offscreen Electron
  (`tools/rich-electron.cjs`, Session 0, muted, every permission denied, no network), desktop (1100 px) and
  Android (390 px), dark and light, 13 checks each (callout boxes, titles, icons and five colours, Markdown
  inside callouts, highlight keeps the ink, theme colours, seven distinct colours, sizes in the user's own
  bubble, headings, look-alikes stay text, no style attributes, the chat-list preview, and each adversarial
  64 KB message rendering in under 2 s). Same contract as the other mounted proofs: a kernel Job,
  `HUBCHAT_JOB_CONTAINED=1`, a new `HUBCHAT_RENDERER_OUT` under `C:/orgtree-build`, `HUBCHAT_DEPENDENCY_ROOT`
  (and `HUBCHAT_DOM_DEPENDENCY_ROOT`). `HUBCHAT_PROOF_PHASE=red` on the source before this (6492578, with the
  three tools files checked out on it) expects 10 failures per view: the plain-text safety checks and the cost
  check hold before and after. Captures `before-*.png` / `after-*.png`.
- Not measured: Android's WebView and WebKitGTK themselves (the proof uses Chromium in both layouts).
  `color-mix()` (callout and highlight tints) has a plain fallback for engines without it.

## Not done (possible follow-ups)

- Orgtree's own message renderer does not know these yet; to keep the two apps symmetric it should
  take the same rules (it shows them as text until then, as an old Hubchat does).
- No composer toolbar: people type the syntax, as agents do. A toolbar or a `/` menu could insert it.
- No collapsible sections (`<details>`): raw HTML stays text, and no plain-text syntax for it is widely known.
