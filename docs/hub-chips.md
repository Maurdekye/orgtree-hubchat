# A contact's hub chips

User 2026-12-19 14:03Z m093c9b4426d8: "when someone is in many hubs their entry in the subscribed list, directory,
and other places can get muddled and crowded. if in more than a few it should be collapsed and hoverable to see the
full list". The coordinator's rulings and the lead's (feeds team, 2026-12-19) fill in the details below.

## The rule

`src/lib/hubchips.ts` `hubChips(urls, hubs)`: a contact on up to two known hubs shows one chip per hub, as before.
On three or more it shows the first chip and a "+N" chip (N = the rest), in the order of `Contact.hubs`. A hub the app
doesn't know is skipped and not counted. Logic test: `tools/hubchips.test.ts`.

## Where

One component, `HubChips` (`src/components/HubChips.tsx`), used by `ContactRow` (`Directory.tsx`), so it is the same
in the Directory, New chat, Forward to (pick rows) and Feed info's subscribers. `ContactRow` is the only place that
draws hub chips on a contact row; a new contact row uses `ContactRow` or `HubChips`, never its own chips.

## The full list

- Desktop: "+N" shows every hub in the hub popover (`pop hubpop`, HubPicker's look) while it is hovered or has
  keyboard focus; Escape closes it. It opens below "+N", or above when below would leave the window.
- Android: a tap on "+N" opens the list in a bottom sheet (HubPicker's sheet look). A tap outside or Back closes it
  (`useBackCloses`, as the app's other sheets).
- Every hub is named; a hub that isn't connected has the chips' `stale` look and the words "not connected".
- A click, tap or key on "+N" never reaches the row: it doesn't open the chat or toggle a Forward to pick.

## Layout

- The name truncates with an ellipsis before the kind glyph and the chips; it never wraps and never meets them.
- Desktop, names first (the lead 2026-12-19 m7727edd20a7f): the name takes the room its text needs (only the name
  line asks; the address and the about line don't), the chips take what is left. A short row shrinks the chips first,
  down to their minimum: six characters of each hub name and the ellipsis (a shorter name in full, "+N" in full).
  Only then does the name end in an ellipsis. Built with flexbox alone: the name's column has a content basis, the
  chips a shrink factor of 1e6 (at 1000 the name still lost 0.03 px, enough to draw its ellipsis), and each chip's
  text is two parts: the first five characters, and the rest in a track of at least `1ch + 1em` that shrinks to its
  first character and the whole ellipsis, "maurde…" (`HubChips.tsx` `Chip`). CSS keeps a box's first character and
  clips the ellipsis instead, and the ellipsis comes from a fallback font wider than the mono cell: a 1.5ch rest drew
  "maurdek." (the lead, m8d1138a55eb5). A name of six characters or fewer is one part, in full.
- A folded row keeps "+N" on its chip's line through `.via:has(.more)`. `:has()` needs WebKitGTK 2.42 or later on
  Linux; an older one lets "+N" wrap under its chip, nothing worse.
- Android: the chips sit under the name, as before; "+N" keeps the chip's height (its tap area reaches past it through
  `::after`), so a folded row is no taller than a one-hub row.

Mounted check: `tools/proof-hubchips.mjs` (desktop at 760 px with the 352 px Feed info panel, Android at 360 and
320 px).
