# Hubchat 1.12.1

- **Hubchat reads far less from your device.** After almost every message, read receipt or change in someone's status, it read all messages stored on the device again. The longer your history, the slower that got. Now it reads only what it needs. In our test with 12,000 stored messages and one new message per second, it read about 99% less. The processor had only a little less to do.
- **The moving dots of "is typing" stand still while you can't see them.**

## Before you update

- **The first start can take a little longer,** because Hubchat prepares its message database once. That usually takes about a second. With a very large history on a slow device it can take longer.
- **Going back:** if you're coming from 1.11.1 or older, Hubchat Web can't go back. A browser that has used this version won't open an older one. On Android you'd have to uninstall Hubchat first, which removes its data from the phone; your 24 recovery words bring your account back, and chats load again from your hubs.

## Known limits

- On Windows, new messages still keep the processor busier than they should. We're working on that next.
- Chats with many large pictures still take a lot of memory.
- The known limits of 1.12.0 still apply.
