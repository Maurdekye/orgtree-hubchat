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
- Read there: the chat clears at once, then the core pages those messages' ids from each hub without storing them and sends their read receipts (`Engine::read_unloaded`, at most 25 pages of 200 per hub). One of them that the opened chat loads and stores meanwhile is read here and told too.
- The window asks again when unread messages come while a chat is being marked read (`useReadTracking`), and marks a feed's posts that were on screen for 250 ms also when a busy window hadn't got to it before the feed was left (`FeedView`; a shorter look isn't reading). Test: `tools/read-tracking.test.mjs`.

Main conversations and threads alike. With Read receipts on, these are ordinary `read` receipts and the sender sees them as before.

With **Read receipts off** your own devices still agree, and the sender is told nothing (USER 2026-12-05): each read goes as the private mark `seen` to a hub that lists `private_read` (Mail hub 2.8.0), which tells only the address's own devices (`seen_at`, never to the sender). Incoming mail with `seen_at` counts as read here, as `read_at` does (`SyncedMessage::read_by_reader`). An older hub gets nothing, as before 1.6.1: there a read with Read receipts off stays on the device it was made on. The choice is `Engine::read_state_for`.

Before Hubchat 1.6.1 a device that started from now kept such unread in both directions, and a read with Read receipts off reached no other device (docket hubchat-dismissing-unread-read-state-no-longer-s).

## Verification

- Mounted UI proof: `tools/proof-mark-read.mjs` (`tools/mark-read-entry.tsx`, checks `M1`–`M9`, controls `CT1`–`CT2`).
- Core unit tests: `cargo test --locked -p hubchat-core --lib mark_read_tests` and `--lib store_read_sync`.
- Two devices of one address on a scratch hub with threads (`HUBCHAT_V2_HUB`): `cargo test -p hubchat-core --test read_sync_v2` (live and started-from-now devices, main conversation and thread, both directions; with Read receipts off on a hub with `private_read`, the sender's history shows nothing).
