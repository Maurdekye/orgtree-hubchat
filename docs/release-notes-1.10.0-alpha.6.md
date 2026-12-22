# Hubchat 1.10.0-alpha.6

Changes since 1.10.0-alpha.5. Using several hubs needs Mail hub 2.12.0-alpha.1
or later on each of them and an app that supports it on the other side;
2.12.0-alpha.4 is recommended. With other hubs and apps, everything works as before.

**Please update Hubchat on every device you use.** Until then, an older one that uses several hubs may show some messages twice.

- **A closed device no longer misses messages.** If your phone was closed and only on a hub that your open devices don't use, it never got what was sent meanwhile. Now it has everything when you open it. The person writing to you needs this version too, or Orgtree 4.15.0-alpha.4, and that hub needs Mail hub 2.12.0-alpha.4.
- **Threads you already had use several hubs too.** The next time someone writes in one, it's added to the other hubs you both use. A closed thread isn't added until it's reopened and written in.
- **A device that is only on a hub that gets the thread late** no longer misses the message. It arrives there once the hub has the thread.
- **Fixed:** a message sent through several hubs stayed on "Sent". It now shows as delivered and read. Messages stuck since alpha.5 catch up after the update.
- **The directory** shows one short line for the hubs that are off or not connected, instead of a large box for each. Click or tap it for details.

## Known limits

- If the hub in the header is too small for a file, Hubchat says it's too large, even when another hub would take it. Choose the other hub in the header.
- A message with files still waits for its hub if that hub goes silent. So does a text when either side has an older app.
- A hub that runs out of space while you send isn't replaced by another one.
- Text over 16 MB goes through one hub, and so does a forwarded file that is only on a hub.
- When a thread you already had is added to another hub, its older messages stay on the first one.
- A hub takes up to 30 new threads a minute. More of them get there a little later, and the messages wait only for that hub.
- If you restart Hubchat while a hub is down, it no longer knows which devices were on that hub until the hub is back.
- A copy for a hub that stays away is given up after 7 days.
- Two of your own devices sync what you read and sent only if they share a hub.
