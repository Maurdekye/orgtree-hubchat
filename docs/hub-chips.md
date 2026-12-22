# A contact's hub chips

User 2026-12-19 14:03Z m093c9b4426d8: "when someone is in many hubs their entry in the subscribed list, directory,
and other places can get muddled and crowded. if in more than a few it should be collapsed and hoverable to see the
full list". The coordinator's rulings and the lead's (feeds team, 2026-12-19) fill in the details below.

## The rule

`src/lib/hubchips.ts` `hubChips(urls, hubs, mode)` and `hubChipsFit(...)`: names win over hub chips (user 2026-12-19
19:06Z). The display name gets its full natural width first, and chips only get the leftover space:

1. **Normal (`"normal"`)**: up to two known hubs show one chip per hub; three or more show the first chip and `"+(N-1)"`,
   in the order of `Contact.hubs`. While space is between full chip width and the six-character + ellipsis floor, chips
   shrink first.
2. **Count only (`"count"`)**: when leftover space is too small for the normal chip set (e.g. first chip + `"+(N-1)"`, or
   a single chip's minimum), show only `"+N"` where `N` is the total number of known hubs (e.g. `"+4"`). Hover/focus on
   desktop or tap on Android still shows the full hub list, as before.
3. **Hidden (`"none"`)**: when even `"+N"` doesn't fit, hide `.via` completely (removed from flex flow so it takes no
   width and no flex gap). Only after chips are gone may the display name shorten with `"…"`; it never gets less space
   than it would have with no chips at all.

A hub the app doesn't know is skipped and not counted. Logic and mounted row tests: `tools/hubchips.test.ts` and
`tools/hubchips-row.test.mjs`.

## Where

One component, `HubChips` (`src/components/HubChips.tsx`), driven by `useHubChipsFit` (`src/lib/useHubChipsFit.ts`)
inside `ContactRow` (`Directory.tsx`), so it is the same in the Directory, New chat, Forward to (pick rows) and Feed
info's subscribers. `ContactRow` is the only place that draws hub chips on a contact row; a new contact row uses
`ContactRow` or `HubChips`, never its own chips.

## The full list

- Desktop: "+N" shows every hub in the hub popover (`pop hubpop`, HubPicker's look) while it is hovered or has
  keyboard focus; Escape closes it. It opens below "+N", or above when below would leave the window.
- Android: a tap on "+N" opens the list in a bottom sheet (HubPicker's sheet look). A tap outside or Back closes it
  (`useBackCloses`, as the app's other sheets).
- Every hub is named; a hub that isn't connected has the chips' `stale` look and the words "not connected".
- A click, tap or key on "+N" never reaches the row: it doesn't open the chat or toggle a Forward to pick.

## Layout

- The name truncates with an ellipsis before the kind glyph only after chips are hidden; it never wraps and never meets
  the chips. The address line under the name truncates on its own (`width: 0; min-width: 100%`), unchanged.
- Desktop: `useHubChipsFit` measures the row's room, fixed siblings (avatar, presence floor, pick mark), full name line,
  and chip minimums without mutating DOM or depending on the current mode (so resizing cannot oscillate). While chips
  are shown, `.t` keeps `flex: 1 0 auto` (never loses subpixels to chips or presence), `.via` shrinks first (`1e6`) down
  to each chip's six-character + ellipsis floor (`HubChips.tsx` `Chip`), and multi-word presence wraps before the name
  gives way. When `mode === "none"`, `.via` is omitted (`.via-off`), giving `.t` the exact no-chips width. A row whose
  name and chips both fit renders identically to before.
- A folded row keeps "+N" on its chip's line through `.via:has(.more)`. `:has()` needs WebKitGTK 2.42 or later on
  Linux; an older one lets "+N" wrap under its chip, nothing worse.
- Android: the chips sit under the name, inside `.t`; `useHubChipsFit` checks `.t`'s available width so narrow rows
  collapse to `"+N"` (or hide) rather than wrapping or overflowing, and `"+N"` keeps the chip's height (its tap area
  reaches past it through `::after`), so a folded row is no taller than a one-hub row.

Mounted check: `tools/proof-hubchips.mjs` (desktop at 760 px with the 352 px Feed info panel, Android at 360 and
320 px).

## Hubs that aren't connected, in the Directory

One line above the list names every such hub (`HubsAway.tsx`, user 2026-12-22: a card per hub was too large): "Not
connected:" with a warning colour, then "Off:" without one. Two lines at most, then an ellipsis.
Pressing it says what that means for the list, with every name in full. Mounted check: `tools/proof-hubsaway.mjs`.
