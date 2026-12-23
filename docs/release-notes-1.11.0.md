# Hubchat 1.11.0

- **Unsend now works through several hubs.** One hub's confirmation is enough: the message disappears for you and for the other person, even if another hub is offline. That hub is told when it's back. If the message was already read, it stays, and you see "Already read".
- **Smaller Hubchat Web.** The first visit downloads about 1 MB less.
- **Fixed: in rare cases, a message stayed hidden** until you loaded older ones.

## Before you update

- **Update Hubchat on every device you use.** On an older version, a message that came through several hubs can stay visible after it was unsent, until every one of those hubs has been told.
- **Going back:** on Android you'd have to uninstall Hubchat first, which removes its data from the phone; your 24 recovery words bring your account back, and chats load again from your hubs. Hubchat Web can't go back: a browser that has used 1.11.0 won't open 1.10.2.

## Known limits

- A device that is connected only to the offline hub shows the message until your app has reached that hub.
- If you close Hubchat within seconds of unsending, the message can stay with the other person.
- If someone reads a message on one device and you then unsend it through a hub that hasn't heard of that yet, it can disappear from their other devices. The device that read it keeps it.
- Windows, macOS and Linux: before going back to an older version, open Hubchat 1.11.0 once with all your hubs connected. Otherwise a message you unsent while a hub was off can stay visible to the other person.
- Hubchat Web shows voice notes as files. Save one to listen to it.
