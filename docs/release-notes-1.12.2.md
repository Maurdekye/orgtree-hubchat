# Hubchat 1.12.2

- **Fixed: on Windows, every message kept the processor busy for about half a second.** After each message, Hubchat drew the pictures of all your chats again for the list you get by right-clicking its taskbar icon. Now it does that only when something in them has changed. In our test with 40 chats and one new message per second, Hubchat needed about 85% less processor time than 1.12.1.
- **Fixed: an unread number could stay although you had read everything.** This happened when a message was still loading while you opened its chat, mostly on a device you had just signed in on, or when you left a feed on a very busy computer.
- **Fixed: the very first voice recording on Android said "Microphone wasn't ready".** This happened after you had allowed access to the microphone. Now the record button is simply ready again.

## Good to know

- **On Windows, the list on the taskbar icon can be up to 5 seconds behind.** Hubchat now updates it at most every 5 seconds.

## Before you update

- **From 1.12.0 or older: the first start can take a little longer,** because Hubchat prepares its message database once. That usually takes about a second. With a very large history on a slow device it can take longer.
- **Going back:** if you're coming from 1.11.1 or older, Hubchat Web can't go back. A browser that has used this version won't open an older one. On Android you'd have to uninstall Hubchat first, which removes its data from the phone; your 24 recovery words bring your account back, and chats load again from your hubs.

## Known limits

- Chats with many large pictures still take a lot of memory.
- The known limits of 1.12.0 still apply.
