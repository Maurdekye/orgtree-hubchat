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
