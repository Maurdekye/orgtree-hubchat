# Hubchat 1.15.0

- **New to Hubchat with an invite file? Start with it.** The first screen now has **I have an invite file**. Pick the `.mailhub-invite` file someone sent you, and Hubchat shows you the mail hub, creates your identity and joins the hub. You don't type an address or a code. You can also drop the file on the first screen, or open it with Hubchat. This works on computers, on Android and in Hubchat Web.
- **If joining doesn't work, the invite isn't lost.** Your new identity stays, Hubchat tells you the reason, and you can click **Try again**, add another hub or skip it for now.
- **On Linux, Orgtree invite cards find an Orgtree you haven't opened yet.** Until now the card said that Orgtree isn't installed, or after an update that it's too old, until you had opened it once. Now a click on the card starts Orgtree with the invite.

## Good to know

- **Already use Hubchat on another device?** An invite file on the first screen creates a new identity. To keep your existing one, choose **Bring your existing identity instead** on the way. Hubchat keeps the invite until your identity is there.
- **Hubchat Web joins only hubs with an `https://` address.** For a hub with an `http://` address, use the app.
- **On Android 17,** joining a hub in your own network needs the permission for nearby devices. Hubchat asks for it when it's needed.
- **An Orgtree AppImage on Linux has to be opened once** before Hubchat can find it. The card now says so. Orgtree's own invite files still need Orgtree 4.20.0 or newer.

## Before you update

- **From 1.12.0 or older: the first start can take a little longer,** because Hubchat prepares its message database once. That usually takes about a second. With a very large history on a slow device it can take longer.
- **Going back:** if you're coming from 1.11.1 or older, Hubchat Web can't go back. A browser that has used this version won't open an older one. On Android you'd have to uninstall Hubchat first, which removes its data from the phone; your 24 recovery words bring your account back, and chats load again from your hubs.

## Known limits

- On a Mac, notifications still show the Hubchat icon.
- In Firefox and Safari, notifications from Hubchat Web come without the picture.
- The known limits of 1.12.0 still apply.
