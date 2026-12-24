# The order of messages in a chat

A chat sorts by `created_at`: when the hub received the message, on this device's clock. Each hub's clock is corrected by
an estimate (`clock_offset` in `engine.rs`).

- **The estimate has bounds.** A hub reads its clock somewhere between our question and its answer. The known estimate
  stays while it is within those bounds, and otherwise moves just inside them. The middle of the request was used until
  1.10.1; a hub that held the request open for up to 2 s made it wrong by up to a second, and messages swapped places
  (2026-12-23: 23 of 1,901 pairs through one hub). An answer that took longer than 2 s isn't used.
- **One hub's messages keep its order** (`in_its_hubs_order` in `store.rs`). A new message, or a new copy that makes one
  earlier, gives way by up to 2 s: 1 ms after the message its hub received before it, or 1 ms before the one after it.
- **A stored message doesn't move for a small change.** The same copy told again (a receipt, a reaction) leaves the time
  alone unless it is 2 s earlier or more: then a clock was really wrong, and it is put right.
- Several hubs: the earliest of a message's times counts, and messages of different hubs mix by time. Close ones can still
  swap by what the two estimates are off, a few milliseconds on a good connection.
- A reply never sorts above the message it answers (`after_its_parent`).
- Messages stored in the wrong order by 1.10.1 or older stay there.

The open chat may see a message's time move while it syncs; `src/lib/chatwindow.ts` keeps it on screen, once.

## Saved many at a time

Sync saves up to 50 messages in one database step (`STORED_AT_ONCE`, `upsert_live_run_tx` in `store.rs`), in the order the
hub sent them. A step of its own for each made Hubchat Web wait for the drive about ten times per message (its database has
no write-ahead log): 1,000 messages took 17 s on a slow drive, 14 of them waiting. Read marks come back through the same
sync, one change per message, so they gain as much.

- History pages are saved the same way (`save_page` in `engine.rs`), with one step for the page's reactions. That is what a
  new browser loads first: it starts from now and pages back.
- A run ends at a deletion, at a message that can't be stored, and where signed copies and ordinary mail meet. What was
  stored before it stays, and is handled (alerts, receipts) as if each had come alone.
- The place in the hub's mail moves only when the whole answer is stored. If the app ends before that, the hub sends the
  answer again, and a message that is already here isn't doubled. Alerts for up to 50 messages can be missed then, and
  also when the read grant ends just after a run of signed copies was saved. A setup's answer isn't missed: it is noted
  when the hub sends it again.
- Tests: `a_sync_that_breaks_off_goes_on_without_losing_or_doubling`, and with a real hub
  `an_app_killed_during_its_sync_loses_and_doubles_nothing`.
