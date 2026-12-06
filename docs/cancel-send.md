# Unsend an unread message (Hubchat 1.7.0, Mail hub 2.9.0)

Docket: `cancel-sending-a-message-until-it-is-read-mail-h`.

## Behaviour

- **Window:** The sender can unsend an outgoing message while it is still unread by the recipient.
  - When the recipient has **Read receipts ON**, the window stays open through `queued`, `sending`, `sent`, `fetched`, and `delivered`, and closes atomically when the hub records `read_at` (`409` `"Already read, so it can't be unsent"`).
  - When the recipient has **Read receipts OFF** (`private_read`), Hubchat attaches `"read_receipts": false` to `POST /api/receipts` `state: "delivered"` (and latches it silently on a second no-read-receipts device). The hub records `messages.delivered_no_read_receipts` and ends the unsend window at delivery (`409` `"Already delivered, so it can't be unsent"`), eliminating any read-state oracle.
  - When an org/legacy `/api/poll` client pulls the message, the hub stamps `messages.polled_at` atomically and closes the window at delivery (`409` `"Already delivered, so it can't be unsent"`).
- **Nothing left behind:** On unsend, the message vanishes completely on both sides with no placeholder, chat previews fall back, unread counts drop (including lazy-history `old_unread`), and notifications are cleared or silently replaced by the remaining newest unread (no `"Message cancelled"` / `"Message unsent"` push text).
- **Composer restoration:** On a successful unsend, the message box in that conversation or thread is restored to the exact state it held before sending — text (including mentions), attachments (from preserved local copies), reply target(s), and question card answers/picks — overwriting any existing draft in the box.
  - SQLite migration 28 keeps outgoing `private-outbox` staged attachment copies until the unsend window closes (`state = 'read'`, deletion, or hub `409` refusal). When unsent, staged copies are moved into a fresh 24-hour grace folder in `staging_dir` so they remain readable for previews and re-sending even if the original file or Android URI is gone. If any attachment's local copy is missing (e.g. sent from another device), the toast names which attachment(s) couldn't be restored.
- **UI & Shortcut:**
  - Menu action: **`Unsend`** (undo icon, danger style, placed after `Message info` in desktop right-click menu, Android single-message selection bar, and Android picture long-press sheet; absent from the hover action bar, hidden on `read`, `failed`, incoming, and sent messages on hubs without feature `cancel_send`). Acts immediately with no confirmation modal.
  - Shortcut: **`Ctrl+Z`** (**`Cmd+Z`** on macOS) in an **empty** message box (no text and no attachments) on desktop or Web unsends your most recent message in that conversation or thread and restores it into the box. With text in the box it keeps normal undo; if an unsend isn't possible (already read, hub refusal, no outgoing message) it silently does nothing. `ArrowUp` is untouched.
