# Hubchat 1.10.0

## Voice notes

- **Record and send voice notes** in chats and threads. Hold the waveform and release to preview, or tap to record until you press Stop. Nothing is sent until you press Send, and you can play or discard it first. An unsent recording stays with its chat. On desktop, Alt+R starts a recording.
- **Play them in the chat.** Voice notes show as a compact player and never start by themselves. Your device asks for microphone permission the first time.

## One message through several hubs

Using several hubs needs Mail hub 2.12.0 on each of them and an app that supports it on the other side (Hubchat 1.10.0 or Orgtree 4.15.0). With other hubs and apps, everything works as before. There is nothing to set up.

- **One message, several hubs.** When someone's devices are on different hubs, Hubchat sends through as few hubs as it takes to reach them all, including a device that is closed. The message shows once and alerts once.
- **A hub that is down or silent doesn't hold you up.** The message goes through the others, and after 10 seconds without an answer a text also goes through another hub that reaches the person. The missing hub gets its copy when it is back, for up to 7 days.
- **Remembered after a restart.** Hubchat keeps track of which hubs a contact's devices use, so a restart doesn't lose sight of them.
- **Files and threads too.** Files go through every hub the message takes, and a received file is fetched from another hub if its own is down. New threads are made on every shared hub, and a thread you already had is added to the others the next time someone writes in it.
- **A priority hub replaces the pinned hub.** The hub you choose for a contact goes first, and other hubs help when it can't reach all of the person's devices. Hubs you pinned before are now priority hubs.
- **No more comparing hub keys.** Hubchat remembers a hub's key the first time it connects.
- **Unsend from your other devices** that have the message on all of its hubs. **Message info** shows when each hub took a message, and says when some devices may not get it.

**Who can see your messages.** If you and a contact share a private hub and a public one, new messages can go through both, and the public hub's operator can see them. The hub's operator can turn this off.

**Update Hubchat on every device you use.** Until then, an older one that uses several hubs may show some messages twice.

## Also

- **The directory** shows one short line for the hubs that are off or not connected. Click or tap it for details.
- **The Hubs screen on phones** gives each hub's details the full width, and feeds that aren't in your list show their picture.
- **Notices** with a longer text stay on screen long enough to read.
- **Fixed:** messages already on a new device could stay hidden until the chat was opened again; the size limit shown for files now follows the hub your message goes through; in a narrow window the keyboard could move to a thread chip that was out of sight.

## Known limits

- If the hub in the header is too small for a file, Hubchat says it's too large, even when another hub would take it. Choose the other hub in the header.
- A message with files that goes through one hub waits for that hub if it goes silent. So does a text when either side has an older app.
- A hub that runs out of space doesn't get the message later, so a device that is only on that hub misses it. A file isn't sent through another hub instead.
- Text over 16 MB goes through one hub, and so does a forwarded file that is only on a hub.
- When a thread you already had is added to another hub, its older messages stay on the first one.
- A hub takes up to 30 new threads a minute. More of them get there a little later.
- Two of your own devices sync what you read and sent only if they share a hub.
- A thread you close while a hub is off can take up to a minute to show as closed on another device after that hub is back.
- An unsent voice note is lost when you close the app.
- Hubchat Web may not start when you come back to it in the same tab from another page. Press Reload; if that doesn't help, wait a moment and press it again.
- Alerts to a closed browser have been tested in Chrome only.
- Going back: the desktop app can return to 1.9.0. On Android you'd have to uninstall Hubchat first, which removes its data from the phone; your 24 recovery words bring your account back, and chats load again from your hubs. Hubchat Web can't go back: a browser that has used 1.10.0 won't open 1.9.0 until it's updated again.
