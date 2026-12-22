# Hubchat 1.10.0-alpha.4

Changes since 1.10.0-alpha.3. Using several hubs needs Mail hub 2.12.0-alpha.2
on each of them (it comes with Orgtree 4.15.0-alpha.2) and an app that supports
it on the other side. With other hubs and apps, everything works as before.

- **Fixed: a device could miss messages when its only hub was down, or had just come back.** The sender saw "Sent". Now that hub gets its copy when it's back, and Message info shows it as "Waiting for this hub" until then.
- **Threads on several hubs.** A new thread is made on every hub that can reach the contact, so it keeps working when one of them is down. A hub that was down gets the thread, and any close or reopen, when it's back.
- **A late message no longer reopens a closed thread.**
- **Received files come from another hub** when their own hub is down or no longer has them.
- **The Hubs screen on phones** gives each hub's details the full width.
- **Feeds that aren't in your list** show their picture.
- **Fixed:** in a narrow window, the keyboard could move to a thread chip in the header that was out of sight.

## Known limits

- Files you send still go through one hub. A device that is only on another hub doesn't get them.
- Threads you already had stay on the hub they were on.
- If you restart Hubchat while a hub is down, it no longer knows which devices were on that hub until the hub is back.
- A copy for a hub that stays away is given up after 7 days.
- Two of your own devices sync what you read and sent only if they share a hub.
- If a hub goes silent just as it is handed a message, that message can wait for that hub.
