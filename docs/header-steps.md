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
