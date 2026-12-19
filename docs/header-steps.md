# A conversation header short of room (desktop)

Rules for changing the desktop conversation header (`.conv-head`): the chat/DM and thread header in
`Conversation.tsx` and the feed header in `FeedView.tsx`.

- 2026-12-19: When a header's row is short (the info panel open in a narrow window), it makes room in steps, one
  rule for all: the name and the status line truncate first, down to `NAME_MIN` (40 px); then the avatar hides; then
  the header's one labelled button (`.head-lbl`, its label `.head-lbl-t`) shows only its icon, the label kept in its
  `title` and `aria-label`. Icon buttons never give way. A header without a labelled button (the chat header) stops
  after the avatar. A part that gave way is `.head-off`: out of the row and hidden, still measurable, as the status
  line's `.n2-off` (`useLineParts`), so no width depends on what is shown. Below the last step a header stays as it
  was. The rule is `src/lib/headfit.ts` (pure, tested in node); `src/lib/useHeadFit.ts` measures a header on resize.
  Measured with the info panel open (10 px steps, `feed-view-entry.tsx` sweeps; the first width of each state): the
  feed header hides its avatar at 1120 px (shown at 1130), shows Subscribe as its icon at 1070 px (labelled at 1080)
  and no longer fits at 940 px (fits at 950); the chat header hides its avatar at 990 px and no longer fits at 880 px
  (before this rule it no longer fitted at 930 px). A new header
  button keeps this rule, and its header is checked at 960 px (feed) or 900 px (chat) with the panel open.
  [decided: user 2026-12-19 14:38:07Z m10a85214f92f "Fix both the same way"; lead's option 1; verified:
  headfit.ts, useHeadFit.ts; tests: tools/head-fit.test.ts, feed-view-entry.tsx header-narrow-*, header-default,
  chat-header-*]
- 2026-12-19: In the name row the name comes first. The row (`.n1`) wraps inside one line's height (given below) with
  `overflow: hidden`: a flex line breaks before anything shrinks, so a chip or the feed's slug that doesn't fit drops out
  of sight whole, the last in the row first, and the name ends in an ellipsis only when it stands alone. The status
  line (`.n2`) gives way in whole parts in both headers (`src/lib/useLineParts.ts`, moved out of `Conversation.tsx`):
  a part goes whole with its dot (`.n2-off`): first the chat header's address, once it has shortened to 40 px
  (`ADDR_MIN`), then the hub chip; a dot never ends the line.
  Measured with the panel open: the feed at 1120 px shows "Shop app" whole and drops #shop-app, the Feed chip and the
  hub chip; at 1070 px (step 2) it shows "Shop app" whole beside Subscribed's icon; the chat at 990 px shows
  "Maya Lin" whole and drops the Person chip. In a thread header the thread's name comes before
  the kind: the order is the status, the kind chip, then the thread chip (`.tname`) shortens to its basis (its mark
  and about six characters with the ellipsis) and leaves whole, then the name's ellipsis. The kind chip (and the
  thread's status with it) is off by measure (`useKindPart` in `src/lib/useLineParts.ts`, `.n1-off`, still measured)
  when the name at its full width, the kind chip and the thread chip's floor don't fit the row; the rest gives way
  by the row's wrap. So the thread chip never leaves while the kind chip is in, but it may shorten beside it,
  and it is whole again once the kind chip is off (accepted at the lead's review of round 4). A DM's and a
  feed's rows keep their order. The row is as high as its line while nothing wraps
  (`max-height: 33px`, so the header is pixel for pixel as before) and at most 25 px of line with 4 px around it
  inside the clip, so the chip's hover background and its focus ring (2 px at 2 px) show whole. Measured with
  Contact info open, "auth-fix-review": all whole at 1280 px; the chip shortened from 1270 px; the kind chip off from
  1240 px with the chip whole again; the chip shortened from 1190 px and gone from 1160 px, the name whole. [decided: lead review round 2 m18e4f82edf03; verified: desktop.css, useLineParts.ts; tests:
  feed-view-entry.tsx head-row-feed-1120, head-row-feed-1070, head-row-chat-990]
- 2026-12-19: A part of a header's row that is out of sight can't take the focus and can't scroll its row. The thread
  chip leaves by measure too (`useKindPart`, `.n1-off`) when the name at its full width and the chip's floor don't
  fit, the same width at which the row's wrap took it before: on the hidden line it was still a button, Tab reached
  it and the focus scrolled the row 30 px, so the chip showed in place of the name (measured at 1100 px with
  Contact info open). The measure reads exact widths (box widths, a quarter pixel early), since whole-pixel reads
  said "fits" up to about 1.2 px after the browser had wrapped; a sweep in tenths of a pixel around both
  transitions checks it. The name row clips (`overflow: clip`) rather than hides, so nothing can scroll it. With the
  chip off nothing wraps, so the row is as high as its line, as in a DM's header. The focusable parts of a header's
  rows: the thread chip (a button when the thread is known); the chat header's hub chip when it is a button
  (off by measure, `.n2-off`); nothing in a feed's rows. The header's buttons never give way.
  [decided: lead follow-up to round 4, ticket hubchat-a-thread-chip-that-gave-way-in-a-narrow-h; verified:
  useLineParts.ts, desktop.css; tests: feed-view-entry.tsx head-row-thread-tab, head-row-thread-band, head-row-clip, head-row-thread-gone]
- 2026-12-19: A header's step follows from its width, never from the way there: `useHeadFit` reads the avatar and
  the buttons with `.head-measuring` on the header (nothing but the name's column shrinks while it reads), since a
  row that overflows (the info panel just opened) squeezes them and gave too small a step (opening Feed info at
  1070 px left the label on and the name at 35 px). Checked in every sweep by closing and opening the panel at each
  width. A feed's status text (`.ptext.no-dot`) has no empty presence slot: it starts at the name's left edge.
  [decided: lead review m1bb810df4f22, maef1dae558df; verified: useHeadFit.ts, desktop.css, base.css; tests:
  feed-view-entry.tsx head-row-thread-*, head-row-feed-1070, sweep-reopen-verdict, header-default]
