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

## Verification

- Mounted UI proof: `tools/proof-mark-read.mjs` (`tools/mark-read-entry.tsx`, checks `M1`–`M9`, controls `CT1`–`CT2`).
- Core unit tests: `cargo test --locked -p hubchat-core --lib mark_read_tests`.
