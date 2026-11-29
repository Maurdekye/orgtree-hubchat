# A hub connected later fills in the chats a device already has (and Re-fetch)

Docket: hubchat-after-connecting-a-second-hub-a-contact-s (user report 2026-11-28; Hubchat 1.4.2).

## The case

A device used hub A only. A contact also wrote through hub B, which the user's other devices use. When the device
then connects hub B, B starts "from now" on it (lazy history: `start: "now"` on its first sync), and B's older
messages came in only once the user scrolled past the oldest message this device already held for that chat
(`useMessages().loadOlder` asks the hubs only when the local page runs short). In a chat that already had rows,
B's messages from the time range on screen never showed.

## What happens now

- Each chat this device has already shown gets a hub's messages from the range it shows on screen (`fill_target`:
  its stored history floor; with floor `all`, its oldest stored message): `fill_in` pages that hub's history back
  to that point, at most `FILL_PAGES` (10) pages of `FILL_PAGE` (200) per chat per pass, and asks nothing when the
  hub's page mark is already there. The rest pages in on scrolling back, as before.
- WHEN (Hubchat 1.4.5, docket hubchat-reliably-fetch-dm-history-from-every-con, user 2026-11-29 "improve the
  robustness of fetching messages from secondary hubs ... make it fetch messages that i did not have before whether
  or not i connect"): 1.4.2 filled in only after a hub's FIRST sync from now, once, so a hub connected before the
  update, or a fill-in that failed, left the gap for good. Now each hub has a fill-in loop (`fill_loop`) that runs a
  pass (`fill_pass`) after the catch-up of EVERY session (connect or reconnect), on a wake (`fill_now` when the app comes
  forward, `retry_now`, which Hubchat Web's visibility change calls) and every `FILL_EVERY` (30 min) while connected. Passes of one
  hub are at least `FILL_SPACING` (20 s) apart; a trigger meanwhile waits for it, it isn't dropped. A pass that
  fails or is cut short keeps its page marks, so the next one goes on from there. Hubs this device syncs from the
  beginning have every message already and are skipped.
- A chat this device has never shown (no stored floor: every chat of a brand-new device, or one only on the chat
  list) is not filled in: it keeps the lazy behaviour (the newest message from the hub's chat list, older on
  scroll). The existing tests `paging_two_hubs_stores_a_shared_message_once` and
  `a_hub_that_is_down_is_named_and_fills_in_when_back` pin this: a first version that also filled such chats
  failed both.
- A chat whose history on this device starts at the hub's start-from-now point fills back to its start
  (coordinator ruling 2026-11-29, the user's own report: "only the newest message appeared" after connecting a hub
  that had carried a chat this device didn't have). It applies when the hub is "connected later": its start-from-now
  happened on a device that had already shown a chat (a stored history floor), recorded per hub at each start as
  `sync.added_later.<url>` = 1/0, so a reset decides again. A hub started before 1.4.5 kept no record; it counts when
  a chat has been shown here and another hub syncs from the beginning or started from now earlier. Then a chat where
  every message this device holds came only through that hub (`Store::chat_only_via`; e.g. only the newest one from
  its chat list) is marked `history.whole.<peer>`, and every connected lazy hub pages it back to its start
  (`fill_target` = the beginning), at most `FILL_PAGES` a pass, going on from the page marks. Once every hub reaches
  the start, the chat's floor becomes `all` and everything shows. A brand-new device (no chat shown when its hubs
  started) keeps start-from-now: `a_new_device_starts_from_now_and_pages_back_to_the_start` and
  `paging_two_hubs_stores_a_shared_message_once` are unchanged. Deleting the chat drops the mark.
- A failure while filling in is logged (`diag::failure`); the sync goes on, and the next pass tries again.
- When rows were added, the engine sends `Event::ChatFilled { peer }` (`type: "chat_filled"`); the open chat
  re-reads its whole loaded range (not only the newest `WINDOW` rows), since rows may join between rows on screen.
- `load_older` and `fill_in` share one page step (`history_page`), one page at a time per hub and chat (the
  `paging` locks; the mark is read again under the lock, so two callers never fetch the same page twice).

## Re-fetch

"Re-fetch older messages" (history icon) in the chat's menus (desktop: chat-list row and header right-click; Android:
the chat's ⋮ sheet and the chat-list long-press; Hubchat Web uses the same layouts) and as a button in the desktop
chat header calls `refetch_chat(peer)`: every connected hub's whole history of that chat, from a day past the hub's
now back to its start, at most `REFETCH_PAGES` (100) pages of 200 per hub per press, stored by id whatever the page
marks say (so it also brings back what a device lost behind a mark that says done). For a hub started from now, the
walk's reach becomes its page mark. A press that stops short of the start keeps where it stopped
(`refetch.resume.<url> <peer>`), and the next press goes on from there, so "Re-fetch again for the rest" reaches the
start; once a walk reaches the start the next press begins anew from the top. A place the hub refuses is dropped
(that press reports the hub as unreachable; the next begins anew). Removing the hub or deleting the chat drops it. The result shows in a toast (`src/lib/refetchtext.ts`): found N / none, hubs that
couldn't be reached, hubs with more left. A second press while one runs only says so. Old messages raise no
notification; an unread one counts as it did when paged (`old_unread`).

## Tests

`crates/hubchat-core/tests/lazy_v2.rs`, two scratch hubs with separate databases (`HUBCHAT_LAZY_HUB`,
`HUBCHAT_LAZY_HUB2`):

- `a_hub_connected_later_fills_in_a_chat_the_device_already_has`: the device on hub A has the chat open (its live
  message from A on screen); the contact wrote 5 messages through B since; after the device connects B they show
  without scrolling, after A's message. Fails before this change (timed out).
- `a_hub_connected_later_shows_its_messages_once_paged_to_the_start`: paging to the start shows every message B
  holds, each once. Passed before this change too: the engine's paging was never the gap.

Hubchat 1.4.5 adds (all fail at 1.4.4 except the Re-fetch one, which needs the new call):

- `a_hub_connected_before_the_update_still_fills_in_after_it`: the 1.4.1 state, then a restart.
- `a_fill_in_that_failed_runs_again_when_the_hub_reconnects`: the fill-in lost, then hub B reconnects.
- `a_gap_in_the_middle_of_a_chat_fills_in_when_the_hub_reconnects`: B's messages between A's paged old ones and its
  live one come back on reconnect, in time order.
- `a_wake_fills_in_what_the_device_lacks_without_a_reconnect`: the fill-in lost, then `retry_now`.
- `refetch_brings_back_what_the_device_lacks_from_every_hub_and_names_a_down_one`.
- `a_chat_only_on_a_hub_connected_later_fills_back_to_its_start` and
  `a_chat_only_on_a_hub_connected_before_the_update_fills_back_after_it`: a chat only hub B carried (15 messages)
  shows in full after connecting B, without scrolling; also with no record of when B was connected.
- `refetch_again_goes_on_from_where_the_last_press_stopped`: the walk cut to 2 pages of 2
  (`Engine::set_refetch_limits`, tests only); 7 messages take two presses, the second reaching the start.
- `tools/refetch-text.test.ts` (the toast's words); the menu lists in `tools/proof-copy-mention.mjs` and
  `tools/proof-dm-long-press.mjs` include the entry.

## Not explained yet

The user reported that scrolling to the top and reopening the chat did not show B's messages either. The core
paging test above passes, so that part is not reproduced; candidates are a hub B that refuses or keeps dropping this
device (the chat then lists it as unreachable), or a device whose identity differs from the other devices'.
