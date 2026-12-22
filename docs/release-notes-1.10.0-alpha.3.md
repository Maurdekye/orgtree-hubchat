# Hubchat 1.10.0-alpha.3

Changes since 1.10.0-alpha.2. Sending and receiving through several hubs needs
Mail hub 2.12.0-alpha.1 or later on each of those hubs (it comes with Orgtree
4.15.0-alpha.1) and an app that supports it on the other side. With other hubs
and apps, everything works as before.

- **One message, several hubs.** When someone's devices are on different hubs, Hubchat sends the message through as few hubs as it takes to reach them all. It shows once and alerts once. If one of the hubs is down, the message still counts as sent, and that hub gets it when it's back.
- **A priority hub instead of a pinned hub.** The hub you choose for a contact goes first, and other hubs help when it can't reach all of the person's devices. If it's down, the message goes through another hub that reaches them. Hubs you pinned before are now priority hubs; there is nothing to set up.
- **No more comparing hub keys.** Hubchat remembers a hub's key the first time it connects.
- **Message info** shows when each hub took a message, and no longer warns about missing routes on ordinary messages.
- **Fixed:** messages already on a new device could stay hidden until the chat was opened again.
- **Notices** with a longer text stay on screen long enough to read.

## Known limits

- Files, long messages and threads still go through one hub. If that hub is down, they wait for it.
- Two of your own devices sync what you read and sent only if they share a hub.
- A device that is only on a hub that's down misses messages sent meanwhile.
- If a hub goes silent just as it is handed a message, that message can wait for that hub.
- Unsending can answer "Still being sent through another hub" while a hub hasn't replied. Try again when it has.
