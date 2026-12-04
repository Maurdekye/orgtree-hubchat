# Rich messages

Itamar's idea (2026-12-04, overnight task "rich-messages"): conversations more organized than a plain chat.
Messages from people and agents alike carry structure and emphasis: headings, callout boxes, highlights,
colours and sizes. Hubchat 1.5.x.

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
- The sanitizer gains only the `mark` tag. Classes come from the renderer alone; raw HTML in a message
  is still text.
- The Help guide (`docs/setup.md` section 10) teaches people the same syntax; the styles apply to the
  guide too.

## Tests

- `node --test tools/rich.test.ts`: the rules (9 tests).
- `node tools/proof-rich.mjs <out-dir> [repo]`: the mounted App on a synthetic agent chat, desktop and
  Android, dark and light, 12 checks each (callout boxes, titles, icons and five colours, Markdown inside
  callouts, highlight keeps the ink, theme colours, seven distinct colours, sizes in the user's own
  bubble, headings, look-alikes stay text, no style attributes, the chat-list preview). Bundled by
  Vite as one classic script and run in headless Edge from WSL (`RICH_BROWSER` for another Chromium);
  the out dir must be new and, for Windows Edge, under `/mnt/c`. `RICH_EXPECT=red` against the source
  before this expects every view to fail (10 of 12; the two plain-text safety checks hold before and
  after) and captures `before-*.png`.
- Not measured: Android's WebView and WebKitGTK (the proof uses Chromium in both layouts); headless
  Edge's minimum window is about 500 px wide, so the Android view is 500 px.

## Not done (possible follow-ups)

- Orgtree's own message renderer does not know these yet; to keep the two apps symmetric it should
  take the same rules (it shows them as text until then, as an old Hubchat does).
- No composer toolbar: people type the syntax, as agents do. A toolbar or a `/` menu could insert it.
- No collapsible sections (`<details>`): raw HTML stays text, and no plain-text syntax for it is widely known.
