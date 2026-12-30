# Hubchat 1.14.0

- **Notifications show the sender's picture** instead of the Hubchat icon: the picture you see in your chat list, or the initials if there is none. Threads with their own picture and feeds show theirs. This works on Android, Windows and Linux, and for Hubchat Web in Chrome and Edge. On Android 11 and newer, a small Hubchat icon stays in the corner of the picture.
- **Feed mentions name the mail hub in words,** for example `@feed:star-hub/shop-app` instead of `@feed:c4d1e2f3/shop-app`. If two of your hubs have the same name, a few characters are added to tell them apart. Older mentions keep working.
- **Orgtree invite files show as cards.** A file that gives access to someone's Orgtree (`.org-invite` or `.orgtree-invite`) shows whose Orgtree it is, what it gives you and until when it's valid. Full access is marked as a warning. Click the card to open the invite in Orgtree on your computer. Orgtree asks before it connects; Hubchat itself never uses the invite.
- **Open in Orgtree** is in the right-click menu of these files, and of mail hub invites (`.mailhub-invite`) too. Clicking a mail hub invite still joins the hub in Hubchat.
- **Forwarding a full access invite asks first,** because whoever has the file can get that access.

## Good to know

- **Orgtree's invite files need Orgtree 4.20.0 or newer** on your computer. If it's missing or older, the card says so and links to the download. On a Mac, Hubchat looks for Orgtree in the Applications folder. On a phone and in Hubchat Web, the card asks you to open the file on a computer. For mail hub invites, **Open in Orgtree** needs Orgtree 4.13.0 or newer.
- **Hub names in mentions need Mail hub 2.14.0.** Until all your hubs have it, new mentions can still use the old form.
- **Hubchat 1.13.0 and older show the new mentions as plain text,** not as links.
- **A feed mention from someone else opens only if they're on that hub too.** Another hub could have the same name, so Hubchat checks this first and tells you if it can't open the mention.
- **If a picture isn't on your device yet,** that notification comes without it, and the next one shows it.

## Before you update

- **From 1.12.0 or older: the first start can take a little longer,** because Hubchat prepares its message database once. That usually takes about a second. With a very large history on a slow device it can take longer.
- **Going back:** if you're coming from 1.11.1 or older, Hubchat Web can't go back. A browser that has used this version won't open an older one. On Android you'd have to uninstall Hubchat first, which removes its data from the phone; your 24 recovery words bring your account back, and chats load again from your hubs.

## Known limits

- On a Mac, notifications still show the Hubchat icon.
- In Firefox and Safari, notifications from Hubchat Web come without the picture.
- The known limits of 1.12.0 still apply.
