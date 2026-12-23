# Hubchat 1.11.0

- **Unsend now works through several hubs.** A message that went through more than one hub can be unsent as soon as one of them confirms it. It disappears on every hub, and hubs that are offline are told when they're back. If any hub says it was already read, it stays.
- **Smaller Hubchat Web.** A first visit downloads less.
- **Fixed: a message could drop out of view** while Hubchat was putting messages in order. It came back when you loaded older messages.

## Before you update

- You can't go back to an older Hubchat after this update, because it changes the local database.
- Unsend works like this between devices on 1.11.0. An older version may still show a message that was unsent through one of its other hubs.

## Known limits

- A device connected only to a hub that was offline shows the message until your app has reached that hub.
- If you close Hubchat within seconds of unsending, the message can stay with the other person.
- If someone reads a message on one device and you then unsend it through a hub that hasn't heard of that yet, it can disappear from their other devices. The device that read it keeps it.
- Hubchat Web shows voice notes as files. Save one to listen to it.
