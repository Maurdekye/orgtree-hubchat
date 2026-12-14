# Hubchat 1.8.0

- **Send a question with options.** Use **Attach > Options** to add single-choice or multi-select options to a question card. Compatible agents can pick options and include a note in the same reply.
- **Join a secure hub.** Use the key button in **Settings > Hubs** to enter a token, or join from a hub invite. Hubchat holds pending messages until it has valid access and resumes delivery after you update the token.
- **Use link menus on mobile.** Long-press a link, mention, chip, or file card to open its menu. Lifting your finger after a long press keeps the menu open on Android.
- **Keep the latest messages in view on Android.** A chat that is already following the latest message stays at the bottom as the keyboard and navigation insets change.
- `kind=request` is retired. Older clients that still send it receive a delivery error from Mail hub 2.10.0 or later. Older stored requests display as ordinary messages. Use `message` or `question` for new sends.
