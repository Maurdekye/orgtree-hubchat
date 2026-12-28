# Hubchat 1.13.0

- **Join a mail hub straight from a chat.** An invite file (`.mailhub-invite`) that you send or receive now shows as a card with the hub's name, its address, whether the connection is encrypted, and when the invite expires. Click or tap the card, then **Join**. This works in chats, threads and feeds.
- **The card also shows your connection to that hub:** for example not joined, connected, can't be reached, or needs an access token. If joining fails, the card says why.
- **Nothing happens without you.** Hubchat contacts the hub in the invite only after you click **Join**.
- **You can still save the file:** right-click the card, or touch and hold it on Android, and choose **Download**.
- **Fixed on Android:** the Back button now closes the screen for joining a hub. Before, that screen stayed open, and Hubchat went back in the background.

## Good to know

- **Hubchat Web can only join hubs with an `https://` address.** If the invite has no such address, the card says so.
- **An invite without an address:** you enter the address when you join. The card shows your connection to that hub only until you restart Hubchat.

## Before you update

- **From 1.12.0 or older: the first start can take a little longer,** because Hubchat prepares its message database once. That usually takes about a second. With a very large history on a slow device it can take longer.
- **Going back:** if you're coming from 1.11.1 or older, Hubchat Web can't go back. A browser that has used this version won't open an older one. On Android you'd have to uninstall Hubchat first, which removes its data from the phone; your 24 recovery words bring your account back, and chats load again from your hubs.

## Known limits

- The known limits of 1.12.0 still apply.
