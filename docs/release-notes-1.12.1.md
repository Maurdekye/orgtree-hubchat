# Hubchat 1.12.1

- **Hubchat uses far less of your device.** After almost every message, read receipt or change in someone's status, it read all messages stored on the device again. The longer your history, the slower that got. It now reads only what it needs: in our test with 12,000 messages, less than 1 MB each time instead of 98 MB.
- **Less drawing.** The window draws its lists again only when something in them has changed. The moving dots of "is typing" stand still while you can't see them.

## Before you update

- **The first start can take a little longer,** because Hubchat prepares its message database once. That usually takes about a second. With a very large history on a slow device it can take longer.
- **Going back:** if you're coming from 1.11.1 or older, Hubchat Web can't go back. A browser that has used this version won't open an older one. On Android you'd have to uninstall Hubchat first, which removes its data from the phone; your 24 recovery words bring your account back, and chats load again from your hubs.

## Known limits

- Chats with many large pictures still take a lot of memory. We're working on that next.
- The known limits of 1.12.0 still apply.
