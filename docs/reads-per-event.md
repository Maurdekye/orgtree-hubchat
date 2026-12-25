# What one hub event reads

A message, a receipt, a contact that comes online: after nearly every hub event the window, and on Windows the tray, the
taskbar and the Jump List, read their lists from the store again. With busy contacts that is several times a second, so
these reads must not grow with the history kept on this device.

Measured on 2026-12-25 with 12,000 messages (52 MB), in 4 KB pages SQLite had to fetch for one read:

| Read | Before | After |
| --- | --- | --- |
| chat list (`Store::chats`) | 12,327 | 165 |
| tray (`tray_overview`) | 12,179 | 51 |
| unread count of one chat (`unread`) | 312 | 5 |
| marking a chat read (`mark_seen`) | 316 | 13 |
| Jump List and Android shortcuts (`shortcut_contacts`) | 144 | 48 |

The first two were the whole file, each time. Two traps made it so:

- **A column after the text costs the text.** SQLite stores a row's columns in order, and a long `body` goes on in pages
  of its own. `seen`, `contact` and everything a migration added come after `body`, so reading one of them follows all of
  the text's pages. A query that asks for `seen` has to find it in an index: `messages_unread` holds the unread messages.
  Name it (`INDEXED BY`), since without statistics SQLite takes whichever index it likes.
- **A GROUP BY over `messages` visits every message.** The chats and their newest times come from `CHATS` (store.rs),
  which steps through the index from chat to chat.

`store_event_cost_tests.rs` counts the pages with a short and a long history, and compares the lists with the counts made
row by row. Add a read there when an event starts to need it. `measure_event_cost` (ignored) prints the table above.

## What the window does with it

Most events change nothing in most lists. `refreshState`, `refreshChats` and `refreshDirectory` (src/lib/store.ts) keep
every row that says what it said before as the same object, and tell the window nothing when all are the same, as the
threads and feeds always did. Otherwise each presence change redraws every component that reads the store.
What the lists don't show may still have changed with such an event: a contact's status on one of our hubs (the hub
picker), our own lockdown. Whatever shows one of those uses `useAsked`, which asks again after every re-read; an effect
on `snap.directory` or `snap.state` would miss it.
Test: `tools/quiet-store.test.mjs`.
