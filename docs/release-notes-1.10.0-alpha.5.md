# Hubchat 1.10.0-alpha.5

Changes since 1.10.0-alpha.4. Using several hubs needs Mail hub 2.12.0-alpha.1
or later on each of them and an app that supports it on the other side;
2.12.0-alpha.3 is recommended. With other hubs and apps, everything works as before.

- **Files go through several hubs.** When someone's devices are on different hubs, each hub gets the files. Up to 8 MB together go to all of them at once; bigger ones go to one hub first, and the message then counts as sent. An upload that breaks off continues where it stopped.
- **A message no longer waits for a hub that goes silent.** After 10 seconds without an answer, a text also goes through another hub that reaches the person. They see it once and are alerted once.
- **Unsend from your other devices.** A message sent through several hubs can be taken back on any of your devices that has it on all of those hubs.
- **Message info** says when some of the person's devices may not get a message, because no hub they are on accepts it.
- **Fixed:** the size limit shown while you drag files, and the "too large" check, now use the hub your message goes through.

## Known limits

- If the hub in the header is too small for a file, Hubchat says it's too large, even when another hub would take it. Choose the other hub in the header.
- A message with files still waits for its hub if that hub goes silent. So does a text when either side has an older app.
- A hub that runs out of space while you send isn't replaced by another one.
- Text over 16 MB goes through one hub, and so does a forwarded file that is only on a hub.
- Threads you already had stay on the hub they were on.
- If you restart Hubchat while a hub is down, it no longer knows which devices were on that hub until the hub is back.
- A copy for a hub that stays away is given up after 7 days.
- Two of your own devices sync what you read and sent only if they share a hub.
