# Mark a chat read

**Mark read** marks a conversation read through the same read path as opening and reading it, without opening, switching or scrolling the chat.

## Where it appears

- **Desktop**: right-click a chat row in the chat list or collapsed sidebar, or right-click the open chat's header (avatar or name).
- **Android**: long-press a chat row in the chat list, or open the chat's More (⋮) menu.
- **Hubchat Web**: the same desktop and phone chat menus.

**Mark read** is the first entry of the chat menu block (immediately above **Re-fetch older messages**), using the existing read double-check icon (`done_all`). It appears only when that chat has at least one unread received message (`unread > 0`) and is hidden otherwise. It is not added to individual message bubbles or to Directory / New chat contact rows.

## Behaviour

- Works for person, org and agent-session chats alike.
- Calls `api.markRead(peer)` (`Engine::mark_read`): marks local unseen incoming messages read, clears unloaded hub `old_unread`, emits `Event::Chat` whenever either local unread or `old_unread` cleared, and sends the same read receipts and multi-device read sync that normal reading sends.
- Clears the unread badge, any open unread divider (`.newmark`), app/tray/taskbar/web unread indicators and OS notifications for that chat without opening or switching the chat or scrolling the timeline.
- If `markRead` fails, an error toast reports why and the unread state and open divider stay intact.

## On your other devices

Reading a chat on one device clears its unread on the others: the read receipts go to the hub, which tells the address's other devices (Mail hub G1). This also holds for a device that started from now on a hub (lazy history), which counts that hub's older unread mail from its chat list without holding the messages (`history_marks.old_unread`):

- Read elsewhere: the hub's sync tells it of a read receipt for such a message. The message is still not stored (it comes with its page), and the chat counts one fewer unread, once per message and hub (`Store::uncount_read_elsewhere`; the ids are kept in `meta` under `read_elsewhere.<hub> <chat>` until the count starts over).
- Read there: the chat clears at once, then the core pages those messages' ids from each hub without storing them and sends their read receipts (`Engine::read_unloaded`, at most 25 pages of 200 per hub).

Main conversations and threads alike. Both need Read receipts on, as the receipts for held messages do: with it off, a read stays on the device it was made on. Before Hubchat 1.6.1 a device that started from now kept such unread in both directions (docket hubchat-dismissing-unread-read-state-no-longer-s).

## Verification

- Mounted UI proof: `tools/proof-mark-read.mjs` (`tools/mark-read-entry.tsx`, checks `M1`–`M9`, controls `CT1`–`CT2`).
- Core unit tests: `cargo test --locked -p hubchat-core --lib mark_read_tests` and `--lib store_read_sync`.
- Two devices of one address on a scratch hub with threads (`HUBCHAT_V2_HUB`): `cargo test -p hubchat-core --test read_sync_v2` (live and started-from-now devices, main conversation and thread, both directions).
