# Hubchat 1.11.1

- **Much faster when you sign in on a new device.** Hubchat now saves messages in groups instead of one by one. Hubchat Web gains the most: in our test on a slow drive, loading 1,000 messages took 2.4 seconds instead of 20. Loading older messages is faster too.
- **Fixed: a closed thread could open again by itself** when an older message reached one of your hubs late over a slow connection.
- **Fixed: text left in the message box after an unsend that came too late.** If the other person had already read the message, it comes back into the chat, and its text now leaves the message box, so you don't send it twice by accident. If you've changed or added anything in the box, it stays.

## Known limits

- If Hubchat closes while it's loading messages, you may get no notification for up to 50 of them. The messages themselves are all there.
- If you restart Hubchat before an unsent message comes back, its text stays in the message box.
- A late message can still reopen a thread if the app that sends it doesn't know yet that the thread was closed, or if it comes from Orgtree 4.16.0 or older.
- Hubchat Web shows voice notes as files. Save one to listen to it.
- The limits on unsending listed for 1.11.0 still apply.
