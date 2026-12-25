# Hubchat 1.12.0

- **New: mention a thread with `@thread:`.** Type `@thread:` in the message box and pick a thread. Threads with the contact of the open chat come first, and the list finds them by name or by contact.
- **New: `#` lists threads and feeds together.** `@feed:` still lists only feeds, and a plain `@` now shows threads after the contacts.
- **New: voice notes in feeds.** Hold or tap the record button in a feed's message box, as in a chat. You can listen to the recording before you post it, and it can answer a post.
- **Changed: a file that is too big for a feed's hub is refused before you send it.** Until now this check was missing in feeds.
- **Fixed: on Android, holding the record button could cancel the recording.** This happened when your finger was on the left half of the button.
- **Fixed: a message in a thread could miss a device.** This could happen when you wrote in a thread at the very moment it was being added to your contact's second hub. A device that uses only that hub then never got the message.
- **Fixed: a reply from a notification could miss a device.** Replying in an older thread now adds the thread to the other hubs you both use, as writing in the chat does.
- **Fixed: a closed thread could stay open for the other person.** This happened when you closed it right after a message had reopened it. Closing or reopening twice in a row also no longer gets lost when the connection breaks off.

## Before you update

- **Messages that were already missed don't arrive later.** The sender can forward them.
- **Going back:** if you're coming from 1.11.1 or older, Hubchat Web can't go back. A browser that has used this version won't open an older one. On Android you'd have to uninstall Hubchat first, which removes its data from the phone; your 24 recovery words bring your account back, and chats load again from your hubs.

## Known limits

- Only threads with an organization can be mentioned, not threads with a person.
- If one of your hubs runs a Mail hub older than 2.12, a thread you close right after a message in it can stay open there. Hubchat then shows it as open and tells you.
- For about five minutes after you open Hubchat, a message can also go through more hubs than usual, including a public one. With Mail hub 2.13 on your hubs this is usually much shorter. Nothing goes missing, and nobody sees it twice in an up-to-date app.
- When one of your devices connects to a hub for the first time, it can take up to five minutes until your other devices take it into account.
- Right after you sign in, the unread number of a chat can still be too high until you open the chat.
- Hubchat Web shows voice notes as files. Save one to listen to it.
