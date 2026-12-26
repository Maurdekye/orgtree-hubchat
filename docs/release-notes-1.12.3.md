# Hubchat 1.12.3

- **Fixed: the very first voice recording on Android said "Microphone wasn't ready".** This happened when you let go of the record button before or while Android asked for access to the microphone. Now the button is simply ready again after you allow access: press it once more to record. If you refuse access, Hubchat now always says that the microphone is blocked. Until now, nothing happened when you held the button.
- **On Linux and macOS, chats with many large pictures take much less memory.** The chat now shows a smaller version of large pictures. When you open, copy, save or sketch on a picture, you still get the original. In our test on Linux with 30 screenshots in 4K, Hubchat's window needed about 600 to 700 MB instead of 1.6 GB.
- **Fixed: new posts could be missing from a feed you had just opened.** This happened with feeds you haven't subscribed to, right after Hubchat first connected to a hub, or when you blocked or unblocked someone. The posts only came when you opened the feed again.

## Good to know

- **On Linux and macOS, a large picture can appear a moment later when you scroll very fast.**

## Before you update

- **From 1.12.0 or older: the first start can take a little longer,** because Hubchat prepares its message database once. That usually takes about a second. With a very large history on a slow device it can take longer.
- **Going back:** if you're coming from 1.11.1 or older, Hubchat Web can't go back. A browser that has used this version won't open an older one. On Android you'd have to uninstall Hubchat first, which removes its data from the phone; your 24 recovery words bring your account back, and chats load again from your hubs.

## Known limits

- The known limits of 1.12.0 still apply.
