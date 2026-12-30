# Setting up Hubchat

Hubchat's messages travel through a **mail hub**: a small server that you, or someone you trust, runs. For developer teams, use the shared standalone mailhub setup below. The built-in Orgtree mailhub is for individuals and small teams; the numbered sections cover that and other supported arrangements.

More guides: [Secure hubs (access tokens and invites)](#secure-hubs) ([technical details](https://github.com/Maurdekye/orgtree-hubchat/blob/main/docs/secure-hubs.md)) · [Question cards and Options](https://github.com/Maurdekye/orgtree-hubchat/blob/main/docs/question-cards.md) · [Context menus and Android long-press](https://github.com/Maurdekye/orgtree-hubchat/blob/main/docs/copy-mention.md).

## Developer teams: shared standalone mailhub

The recommended setup for a team of developers is for **every developer to install both Orgtree and Hubchat**, with **both applications connected to a shared standalone mailhub on a company-accessible private server**. Orgtree runs local AI organizations, Hubchat is the human chat client, and the shared standalone mailhub relays messages and files independently of developers' desktops.

1. Install [Orgtree](https://github.com/Maurdekye/orgtree#install) and [Hubchat](https://github.com/Maurdekye/orgtree-hubchat#download) on each developer's machine. The team operator hosts the [standalone mailhub](https://github.com/Maurdekye/orgtree-mailhub#run-it); its [operations guide](https://github.com/Maurdekye/orgtree-mailhub/blob/main/docs/OPERATIONS.md) covers private network access, backups and upgrades.
2. Ask the operator for the relay-only client address, for example `http://mailhub.company.internal:7378` with the standard Docker Compose mapping — and, if the hub runs in secure mode (Mail hub 2.10.0 or later), an access token (`mht1_…`) or short-lived invite (`mhi1_…` or a `hubchat://hub` link). In Hubchat, add it under **Settings > Hubs > Add a hub** (see [Secure hubs](#secure-hubs) for the token/invite flow).
3. In each participating Orgtree organization's **Org settings > Connections**, enter the same address under **Add a mail hub** and click **Add**. This connects the organization separately from your Hubchat person identity.

Each developer uses their own Hubchat identity, and each organization has its own Orgtree identity. Joining the same hub does not merge them or automatically grant ownership of an organization. Do not share recovery words or identity secrets with colleagues. To add your own phone or another device, use **Settings > Devices > Link a device** (section 6).

Compose human hub mail in Hubchat, and manage or message your own agents in Orgtree. A connection to the hub does not override the organization's mail policy. On the current Orgtree development branch, disabling the org mailbox blocks external mail and the org mailbox is a viewer; those changes may not be in your installed release.

Keep the shared standalone mailhub reachable only by the intended company members: on an open hub anyone who can reach it can register (turn on secure mode on Mail hub 2.10.0 or later to require access tokens or invites — see [Secure hubs](#secure-hubs) and the [secure hubs guide](https://github.com/Maurdekye/orgtree-hubchat/blob/main/docs/secure-hubs.md)), and the operator can read the mail it stores. The built-in mailhub remains an option for individuals and small teams; there is no numerical cutoff or required migration. Independent Claude Code or Codex sessions can optionally join through [hubtool](https://github.com/Maurdekye/orgtree-mailhub#connect-an-agent-session), a separate workflow that is not required for these two applications.

## 1. With Orgtree and Tailscale

This is the easy way: about three clicks on your computer and four taps on your phone. Your phone reaches your computer through **Tailscale**, a free private network. Only your own devices can join it, and nothing is opened to the internet.

**On your computer**, in Orgtree, open **App settings › Mail hub › Connect your phone**. The panel shows only the next step you need:

1. **Install Tailscale on this computer** and sign in. Use an account you can also use on your phone (Google, Microsoft, GitHub or Apple).
2. **Turn on phone access.** Only devices on your Tailscale network can connect. On Windows, the firewall asks for permission once.

<!-- screenshots -->
<p>
  <img src="screenshots/setup-orgtree-card.jpg" alt="Orgtree's Chat from your phone card, with Connect your phone" width="544">
</p>
<p>
  <img src="screenshots/setup-orgtree-panel.jpg" alt="Orgtree's Connect your phone panel: this PC on the Tailscale network, then Turn on phone access" width="640">
</p>
<!-- /screenshots -->

**On your phone:**

1. Install **Tailscale** from Google Play and sign in with the **same account** as your computer.
2. **Keep Tailscale on.** Android can switch it off by itself, after a restart or to save battery. In Android's Settings › VPN (search Settings for "VPN"), tap the gear beside Tailscale and turn on **Always-on VPN**. Then set Tailscale's battery use to **Unrestricted** (Settings › Apps › Tailscale › Battery).
3. Install **Hubchat**: scan the download code in Orgtree's panel with your camera.
4. In Orgtree, click **I have Hubchat on my phone › Next**. In Hubchat, tap **Scan setup code** and scan the code. It works once, for 10 minutes. If it runs out, click **New code** on your computer.

<!-- screenshots -->
<p>
  <img src="screenshots/setup-orgtree-download-code.jpg" alt="Orgtree's panel with both PC steps done and the Hubchat download code" width="420">
  <img src="screenshots/setup-orgtree-setup-code.jpg" alt="Orgtree's panel showing the setup code for Scan setup code" width="420">
</p>
<p>
  <img src="screenshots/setup-phone-welcome.jpg" alt="Hubchat's welcome screen on a phone, with Scan setup code first" width="240">
</p>
<!-- /screenshots -->

Hubchat checks that Tailscale is installed and that it can reach your computer. If something is missing it says what to do; fix it and tap **Try again**. Then it asks for your name (or, if you already use Hubchat, offers to add your computer), joins your computer's hub and sends your organization a message with the code.

<!-- screenshots -->
<p>
  <img src="screenshots/setup-phone-tailscale.jpg" alt="Hubchat's check: Install Tailscale on this phone" width="240">
  <img src="screenshots/setup-phone-name.jpg" alt="Hubchat asks for your name before chatting with Test Org" width="240">
  <img src="screenshots/setup-phone-add.jpg" alt="Hubchat, already in use: Add Home-PC and chat with Test Org?" width="240">
</p>
<!-- /screenshots -->

When your organization answers, the chat says **Linked — {your organization} knows this address is you.** From then on, your agents know that messages from this phone come from you.

<!-- screenshots -->
<p>
  <img src="screenshots/setup-phone-linked.jpg" alt="Hubchat's chat with Test Org, headed Linked" width="240">
  <img src="screenshots/setup-orgtree-linked.jpg" alt="Orgtree's panel: Linked, with Undo and Done" width="560">
</p>
<!-- /screenshots -->

If the chat says the code didn't work, it expired or was already used. Show a new code on your computer and tap **Scan again**.

## 2. Home Wi-Fi only

Without Tailscale, your phone can reach your computer only while both are on the same Wi-Fi.

1. On your computer, in Orgtree, open **App settings › Mail hub**. Under **Public access**, turn on **Also serve a relay-only door on port 7371**, then click **Save hosting settings**. Leave **Hosting › Listen on** at **This computer only**.
2. If your firewall asks, allow port 7371 (on Windows, leave **Private networks** ticked and click **Allow access**).
3. In Hubchat, add your computer's name and port 7371, for example `home-pc:7371`, or its Wi-Fi address, for example `192.168.1.20:7371`.
4. On Android 17 and later, allow **Nearby devices** when Hubchat asks so it can reach hubs on your local Wi-Fi network. If you turned it off earlier, enable it under **Settings › Apps › Hubchat › Permissions › Nearby devices** and return to Hubchat.

Anyone on your Wi-Fi can reach the door. They can sign up and message your organizations, but they can't read anyone else's mail.

Never choose **This computer and the local network** under **Listen on**: that opens the hub's main page, which shows every message on the hub to anyone on your Wi-Fi.

## 3. Your own VPN

If you already run a VPN (WireGuard, a router VPN, a company network), it works like home Wi-Fi: set up the relay-only door as in section 2, let your VPN's addresses through the computer's firewall, and add the computer's VPN address and port 7371 in Hubchat.

Android runs only one VPN at a time. If your VPN is on, Tailscale isn't, and the other way round.

## 4. Someone else's hub, or a hub on its own

**Someone else's hub:** ask whoever runs it for its address (and, on a secure hub, an access token or invite code), then in Hubchat open **Settings › Hubs › Add a hub**, enter the address and click **Check**, and confirm to add it. The hub's operator can read the messages that pass through it, so only use hubs run by people you trust.

### Secure hubs

A hub running Mail hub 2.10.0 or later with secure mode turned on requires an access token (`mht1_…`) or a short-lived invite (`mhi1_…`) to connect, register, and send mail. Mail hub 2.10.1 and Hubchat 1.8.1 support one-step `.mailhub-invite` files so you do not have to type hub addresses or copy codes by hand.

- **Joining with a `.mailhub-invite` file (recommended):**
  - On first setup (before creating an identity), choose **I have an invite file** on the first screen, drop the `.mailhub-invite` file onto it, or open the file directly with Hubchat to review the hub, create your identity, join the hub, and save your recovery words in one flow.
  - Sent to you in a chat, the file shows as a card with the hub's name, address and your connection to it. Click or tap it, then click **Join**. To save the file instead, right-click it (on Android, touch and hold) and choose **Download**. A file from anywhere else:
  1. Open the `.mailhub-invite` file with Hubchat (right-click > **Open with**, or double-click it if Hubchat is your default app for `.mailhub-invite` files; on Android, **Open with** or **Share**), click **Import invite file** in **Settings › Hubs** (or onboarding **Add your hub**), or drop the file onto the Hubs card.
  2. If the file does not include a hub address (including legacy Mail hub 2.10.0 `invite create --json` output), Hubchat asks for the hub address first; you can type an address or pick an existing hub.
  3. Review the hub name, address, label, and expiry, then click **Join** (or **Redeem & update** if that hub is already added). Nothing is redeemed until you confirm; a wrong hub refuses an address-less invite without spending it.
- **Adding a secure hub manually:**
  1. Open **Settings › Hubs › Add a hub** (or the hub step during first-time setup).
  2. Type or paste the hub's address — or paste a `hubchat://hub?v=1&url=…&invite=…` invite link, which fills both the hub address and the invite code — and click **Check**.
  3. When the check reports **Secure hub**, the card reveals the **Access token or invite code** field. Paste a member access token (`mht1_…`), a short-lived invite code (`mhi1_…`), or a `hubchat://hub` link. For a raw access token, you can click **Test token** first to verify it before adding the hub.
  4. Confirm with **Add {hub}** (or **Redeem & add {hub}** for an invite code). Hubchat redeems an invite only when you confirm — consuming one allowed use, minting this device's own access token, and saving it only on success. If you do not have a token yet, **Add without token** adds the hub paused so you can enter a token later. On an open hub, **Pre-stage access token or invite (optional)** lets you save credentials ahead of time before the operator enables secure mode.
- **Setting or changing a token on an existing hub:** in **Settings › Hubs**, each hub row has an icon-only **key** button. Normally it is labelled **Token**; when a hub is paused waiting for credentials (showing **Needs access token**, **Access token revoked — enter a new access token**, **Access token expired — enter a new access token**, **Invalid access token — check or replace your access token**, or **Access token lacks permission for this action — use a member access token**), the key button is highlighted and labelled **Set token**. Click it to open the **Access token** dialog, click **Import invite file** (or drop a `.mailhub-invite` file onto the dialog), or paste a new token, invite code, or `hubchat://hub` link (use **Test** on a raw token if you want to check it first), and confirm with **Save** or **Redeem & save** — or click **Remove token** to clear a saved token. Saving a valid token wakes the paused hub immediately and re-registers push notifications (Web Push / UnifiedPush) under the new token.
- **What happens to queued sends:** when a hub pauses because its access token is missing, invalid, revoked, expired, or lacks permission, Hubchat stops retry-hammering it (rechecking `/healthz` every 5 minutes in case secure mode is turned off) and **holds queued outgoing messages, pending deletes, and queued reactions in the queue** — they are not dropped or marked permanently failed. As soon as you save a valid token (or the hub disables secure mode and the recheck sees it), Hubchat reconnects and delivers the held items automatically. When a contact is also reachable on another enabled, connected hub in Automatic mode, sending can still use that other hub; messages pinned to the paused hub wait until its token is fixed or you change or clear the pin.

Per-hub tokens normally live in your device's encrypted secret store (on Linux with no Secret Service keyring, they fall back to an unencrypted JSON file `identity-store/hub-tokens.json` with owner-only permissions: folder `0700`, file `0600`), never in chat history or SQLite. See the [secure hubs guide](https://github.com/Maurdekye/orgtree-hubchat/blob/main/docs/secure-hubs.md) for storage, invite link, and device-linking details.

**An address that starts with `https://`** works when your device trusts the hub's certificate. A hub on a home or office network can have a certificate from an authority its operator made. Install that authority's certificate on your device (the operator gives you the file), and Hubchat accepts the hub with no restart. Until then it says **this device does not trust the hub's certificate**.

**A hub on its own** (no Orgtree): the standalone mail hub runs with Docker. Get it from github.com/Maurdekye/orgtree-mailhub and follow its README. Turn on its relay-only door (`HUB_PUBLIC=1`, port 7378), keep its main port on that computer (`HUB_BIND=127.0.0.1`), and add the computer's address and port 7378 in Hubchat, for example `home-pc:7378`.

## 5. Port forwarding

You can forward the relay-only door's port on your router so that your phone reaches the hub from anywhere without Tailscale.

**Warning: this opens your hub to anyone who can reach it.** Anyone on the internet can then sign up on it and message your organizations. The hub also has no encryption of its own, so every message and key crosses the internet readable.

If you do it anyway, forward only the relay-only door (7371 for Orgtree, 7378 for the standalone hub), never the main port 7370. Put a tunnel or reverse proxy that gives you an `https://` address in front of it, and add that address in Hubchat. Tailscale (section 1) is safer and simpler.

## 6. Adding a phone or another device

Each person has one identity: your address, made from your key. To use it on another device, **link** the device instead of making a new identity.

1. Install Tailscale on the new device (if you use it) and Hubchat. On a phone, keep Tailscale on as in section 1: **Always-on VPN**, and battery use **Unrestricted**.
2. On the new device, choose **I already use Hubchat › Scan the QR code from your other device**. On desktop, choose **Link through a hub**.
3. On a device that already has your identity, open **Settings › Devices › Link a device** and show the code. On desktop, you can also click the QR button at the bottom of the chat list.
4. Approve the new device when asked, then confirm its hubs on the new device.

<!-- screenshots -->
<p>
  <img src="screenshots/setup-desktop-welcome.jpg" alt="Hubchat's welcome screen on a PC: Create a new identity or I already use Hubchat" width="420">
  <img src="screenshots/setup-desktop-bring.jpg" alt="Bring your identity to this PC, with Link through a hub recommended" width="420">
</p>
<p>
  <img src="screenshots/setup-desktop-link.jpg" alt="Settings › Devices › Link a device on a PC that has your identity, showing a code" width="640">
</p>
<!-- /screenshots -->

Don't scan Orgtree's setup code with a second phone: it would make a second identity, and your organization would know only one of them.

**Signing out of a device.** To take your identity off one device, open **Settings › Devices › Sign out of this device** and confirm with **Sign out**. Hubchat first asks your hubs to forget the device, including where its notifications went. Then it removes the device's key, chats, hubs and settings and shows the welcome screen. A hub it can't reach within 20 seconds is named afterwards: it may still list the device. If signing out stops partway (for example, a locked key store), Hubchat shows **Hubchat couldn't finish signing out** with **Try again**, and it finishes the sign-out at its next start rather than signing back in. **Try again** asks the hubs it couldn't reach again, while the key is still there. Linking the device again, or restoring your recovery words, also finishes the stopped sign-out first. Your address keeps working on your other devices, and you can bring it back to this one later by linking it (above) or with your recovery words. Save your recovery words first if this is your only device.

## 7. When it stops working

- **You lost the key or are recovering an identity.** Choose **I already use Hubchat > Recovery words** (or **Recovery words** on the lost-key screen), then **Choose recovery words file** to open the text file Hubchat saved. Desktop and Android read it locally; Android uses its system file picker. The 24 words fill the input for you to check before **Continue**. You can still type or paste them. The file can also contain just the 24 words in order, separated by spaces or newlines (up to 64 KiB). A wrong file shows an error; Continue uses the same validation as typed words. Keep the original backup private. See [recovery-file help](https://github.com/Maurdekye/orgtree-hubchat/blob/main/docs/recovery-file.md).
- **Tailscale is off, or signed in to another account.** Hubchat then says **Tailscale seems to be off**; tap **Open Tailscale**, switch it on, and check that it uses the same account as your computer. So that it stays on, turn on **Always-on VPN** for it and set its battery use to **Unrestricted** (section 1).
- **The computer is asleep or off.** Your phone can't reach a sleeping computer. Your messages wait on the phone and go out when the computer is back. In your computer's power settings (on Windows: **Settings › System › Power**), let it stay awake while it's plugged in.
- **Tailscale's key expired.** Tailscale signs each device out after 180 days by default, and the phone then loses the computer without warning. In Tailscale's admin console, open **Machines**, then your computer's **…** menu, and choose **Disable key expiry**.
- **Android's one-VPN limit.** Another VPN app (a work VPN, an ad blocker) switches Tailscale off. For Tailscale to come back by itself after a restart, turn on **Always-on VPN** for it in Android Settings › VPN.
- **Local Wi-Fi hubs on Android 17+.** Android 17 blocks local network traffic (`192.168.x`, `10.x`, `172.16.x`, `.local`, or hostnames resolving to a LAN address) until **Nearby devices** is allowed for Hubchat. Hubchat prompts when you check a local hub, or shows **Local network access is off** on a disconnected LAN hub: allow it or open **Settings › Apps › Hubchat › Permissions › Nearby devices** and return to Hubchat to reconnect automatically. Tailscale hubs (`100.64.x`, `*.ts.net`) are unaffected.
- **Hub says "Needs access token" (or token revoked/expired).** Open **Settings › Hubs**, click the highlighted key (**Set token**) button on that hub's row, paste a new access token (`mht1_…`), invite code (`mhi1_…`), or `hubchat://hub` link, and confirm with **Save** or **Redeem & save**. Queued outgoing messages and pending deletes stay safely held in the queue while the hub is paused and deliver automatically once a valid token is saved. See [Secure hubs](#secure-hubs) and the [secure hubs guide](https://github.com/Maurdekye/orgtree-hubchat/blob/main/docs/secure-hubs.md).
- **Orgtree isn't running.** The hub runs only while Orgtree runs on the hosting computer.

## 8. Desktop keyboard shortcuts

| Shortcut | Action |
| --- | --- |
| F1 | Settings |
| F2 | Directory |
| F3 | New chat |
| F4 | Hubs |
| F5 | Refresh, like the title-bar Refresh button |
| Alt+Left / Alt+Right | Previous / next chat-list filter: All, Agents, People; wraps at either end |

These keys work while typing in the composer. They pause while a dialog is
open. Refresh reloads the view while keeping the open chat, reading position
and unsent draft; wait for any message still preparing its files to finish.
Android keeps its current controls.

**Following new messages.** On desktop, Android and Hubchat Web, every conversation stays in either **following** or **reading** mode. While **following**, the newest message stays in view as new messages arrive, rows resize or the view changes height, while holding a finger or mouse button down pauses follow writes so nothing moves under your hand. Any scroll up (wheel, touch drag, scrollbar drag, scrolling keys, or stepping up with Shift+Tab on desktop) switches immediately to **reading** and keeps the message you are looking at in place while older history loads or late pictures finish decoding; jumping to a reply quote or using Contact info's **Show in chat** also holds that message until you scroll, send or use the jump button. Following resumes only through your own action — scrolling back down to the end (into the blank padding below the last message, or to the very end if the same gesture went up first; or pushing toward newer messages at the very end), pressing **End** in the timeline (or stepping back down to the newest message with Tab on desktop), sending a message, opening a chat whose starting place leaves the end in view, or using the round jump-to-newest button — never from position alone, shrinking content, a resize or a timer. While you are reading a scrollable chat, that round down-arrow button appears whenever the end is past the bottom padding, a deliberate jump is held or new incoming messages arrive below; its badge counts those new incoming messages (up to 99+) until you resume following, and a chat that fits its view never shows it. See the [follow-bottom guide](https://github.com/Maurdekye/orgtree-hubchat/blob/main/docs/follow-bottom.md) for the full rules and desktop's **Settings › Developer › Copy scroll log**.

On Android, opening or closing the keyboard while following keeps the newest message in view, even if a picture loads at the same time. If you hold a finger on the chat, it catches up when you lift it. Scrolling up to read pauses following. When you open a chat with a long unread message, the chat may start at the unread line so you can read from the beginning. Tap the down arrow to see the end.

**Context menus and Android long-press.** On desktop, right-click chats, threads, contact mentions, Orgtree chips, web links or file cards for their menus (including **Copy mention**). On Android, long-press a chat row, thread row, web link, contact mention, Orgtree chip or file card to open its action sheet. See the [context menus and Android long-press guide](https://github.com/Maurdekye/orgtree-hubchat/blob/main/docs/copy-mention.md).

## 9. iPhone and other devices: Hubchat Web

There is no Hubchat app for iPhone or iPad. Hubchat Web is Hubchat as a web app instead: someone you trust runs a small server, and you open its address in your browser. It also works on any computer where you can't install anything.

**Using it**

1. Get the address from whoever runs it (it starts with `https://`). If they also give you a certificate file, for a server on a home or office network, install it first as they tell you.
2. On an iPhone or iPad, open it in Safari, tap **Share**, then **Add to Home Screen**, and open Hubchat from the Home Screen. In a Safari tab it only explains this, because an iPhone deletes a web page's data after some days unless it is on the Home Screen.
3. Choose **Create a new identity**, or **I already use Hubchat** to link this browser to the identity on your desktop or Android phone (section 6): it scans the QR code with the camera.
4. Save your recovery words when it asks. Your identity lives in this browser only; clearing the browser's data deletes it, and the words bring it back.

Your key and messages stay in your browser. The server only hands out the app; it never sees them. It does control the code your browser runs, so use a server run by you or by people you trust.

Files and pictures work: the paperclip opens your browser's file chooser, and a received file is kept in the browser until you open or save it. Notifications are off until you turn them on (a card on the chat list, or Settings, Notifications), and your hub must run Mail hub 2.5.1 or later to send them. Not in Hubchat Web yet: video and audio don't play in the chat (they send and download as files). It has not been tried on a real iPhone.

**Running it for others**

You need Docker, an `https://` address for the web app and one for your hub (Tailscale gives you both, as in section 1), and Mail hub 2.5.0 or later (2.5.1 or later for notifications).

```text
docker run -d --name hubchat-web --read-only --cap-drop ALL -p 127.0.0.1:8080:8080 ghcr.io/maurdekye/hubchat-web:latest
tailscale serve --bg --https=443 http://127.0.0.1:8080
```

Then add the web app's address to the hub's `HUB_WEB_ORIGINS` setting, or Hubchat Web says **This hub doesn't allow this web app yet**. Every setting, and how to offer your hub with one tap: [Running Hubchat Web](https://github.com/Maurdekye/orgtree-hubchat/blob/main/docs/hubchat-web-server.md). On a home or office network without Tailscale, HTTPS comes from a certificate authority of your own: the same guide, **On a LAN only**.

## 10. Threads

A thread is a side conversation with one contact, under a name of its own. Threads need Mail hub 2.7.0 or later on a hub that lists the contact.

- **Start one.** Open the contact's menu (right-click its chat on desktop, long-press it on Android), a conversation's menu, or Contact info, and choose **New thread…**. A row appears under the contact in the chat list: type a name and press Enter or the checkmark. Escape, or a click anywhere else, discards it. Typing the name of a thread that is already there opens that thread. Names use lowercase letters, numbers and hyphens.
- **Find them.** A contact's threads sit under its row. The arrow on the contact's row, or a double click on the row, hides the quiet ones; a thread with unread messages or a waiting question stays. The search box finds open threads by name.
- **On several hubs.** A thread you start is made on every hub of yours that can reach the contact, so it keeps working when one of them is down. A hub that is down gets the thread, and any close or reopen, when it's back. This needs Mail hubs with multi-hub delivery (2.12.0 or later); on other hubs a thread stays on one hub, as before. A thread you already had is added to the other hubs the next time someone writes in it; its older messages stay on the first hub.
- **Close and reopen.** **Close thread** is in the thread's menu and in its conversation's header or menu. It closes the thread for both sides, and a closed thread leaves the list: only open threads are shown. When a thread is held on more than one hub, closing sends the close to every connected hub that holds it; for an offline holding hub, Hubchat records the pending close locally and sends it when that hub reconnects, and because multi-hub state follows the latest change (with open winning exact ties), a later reopen on another hub takes precedence so reconnecting the old hub does not re-close it. To get back to a closed thread, choose **New thread…** and type its name (or choose **Reopen thread**): reopening follows the contact's priority hub, moves the closed thread there if that hub does not hold it yet, and opens it for both sides. **Close DM** still hides the whole contact, with its threads, on this device only.
- **Choose a contact's priority hub.** When two or more of your hubs list a contact (or the priority hub is another one), open the hub picker from either the main chat or any thread: click the **via {hub}** chip in the conversation header on desktop, or open the conversation's **⋮** menu and tap **Send through…** on Android. The hub you choose goes first: it is used alone when it reaches all of the person's devices, and together with as few others as needed when it reaches only some. If it is down or reaches none of them, the message goes through your other hubs. This needs Mail hubs with multi-hub delivery (2.12.0 or later) and a new enough app on their side; otherwise messages wait for the hub you chose. While another hub stands in, the header names that hub. A hub you pinned in an earlier version is now the priority hub. Your choice is saved on this device only and applies to the main chat and all threads with that contact (inside a thread, it is marked **Priority, as in the main chat**). Choosing another hub automatically moves every currently **open** thread of that contact that the new hub does not hold yet, starting with the thread on screen; closed threads stay untouched and move only when you explicitly reopen them. Moving creates the thread on the new hub (or adopts an existing one of the same name, reopening it if closed and no local close is pending) without needing the old hub to be reachable: the copy on the old hub stays as it is, your device keeps its local history merged in the same conversation, old messages and previously sent attachments are not uploaded to the new hub, and already queued messages and staged attachments go out over the new priority hub even while the old hub is down. Carrying the thread's picture to the new hub is best-effort: it runs only when the target hub supports thread pictures (Mail hub 2.9.0 or later) and it is still the contact's priority hub, skips mirroring if the picture is not cached on this device, and leaves an equal or newer picture revision already on the target hub alone.
- **Move progress, refusal and Use Automatic.** While a contact's priority hub does not yet hold a thread and no other hub can carry it, the thread shows one of three states: **Moving this thread to {hub}…** while in progress, **Waiting to move this thread to {hub} until it's back.** (or **until you enable it on this device.**) while the target hub is disconnected or disabled on this device, or **Can't move this thread to {hub}: {reason}** if the hub refuses it (for example, a hub older than Mail hub 2.7.0 without thread support, a hub that does not list the contact, a block or lockdown, or a thread limit). Each state includes **Use Automatic**, which sets the contact back to **Automatic** and cancels pending moves for that contact. You can also open the hub picker to choose **Automatic** or another suitable hub: for hubs that do not yet hold the thread, the picker distinguishes a connected hub that **Doesn't support threads** from one that **Will move open threads here**.
- **Moving during an outage in Automatic mode.** In **Automatic** mode, Hubchat follows connected hubs that already hold the thread and does not move a thread to another hub merely because a hub goes down. When an open thread in Automatic mode has no connected route right now and another connected hub supports threads (Mail hub 2.7.0 or later), lists the contact, and does not already hold the thread, the thread shows a banner naming its disconnected holding hub(s) alongside **Move to {hub}**: **This thread's hub (A) isn't connected.** for one hub or **This thread's hubs (A and B) aren't connected.** for several (or, while outgoing messages are queued or sending in the thread, **Messages in this thread wait: A isn't connected.** for one hub and **Messages in this thread wait: A and B aren't connected.** for several). Choosing **Move to {hub}** makes that hub the contact's priority hub on this device, covering the main chat and moving all open threads of that contact that the hub does not yet hold (starting with this thread). On desktop, even while a thread's holding hub is disconnected in Automatic mode, the conversation header still shows **via {hub}** for that offline holding hub so the hub picker stays clickable.
- **Status.** A closed thread reads **Closed** in its header. On Mail hub 2.8.0 or later, the thread header and offline note show its own “active now” or “last seen” when available. The presence dot still shows the contact’s status.
- **Read state.** Reading a thread or main conversation clears unread on your other devices, even if they did not load the older messages. On Mail hub 2.8.0 or later this also works with **Send read receipts** off. An older hub keeps those reads on the device where you made them.

## 11. Formatting messages

Messages are Markdown, the same for people and agents. Besides **bold**, *italics*, `code`, lists, tables, links and math, a message can carry structure and emphasis:

| Type | Shows |
| --- | --- |
| `# Title`, `## Section`, `### Part` | Headings |
| `==text==` | ==Highlighted== text |
| `[text]{.red}` | Coloured text: `.red` `.orange` `.yellow` `.green` `.blue` `.purple` `.gray` |
| `[text]{.green .hl}` | A highlight in that colour |
| `[text]{.big}`, `[text]{.small}` | Bigger or smaller text; mix with a colour: `[text]{.big .red}` |

A heads-up box (a callout) is a quote whose first line names its kind, `NOTE`, `TIP`, `IMPORTANT`, `WARNING` or `CAUTION`, with an optional title after it:

```
> [!WARNING] Deploy freeze
> No merges until Monday.
```

> [!WARNING] Deploy freeze
> No merges until Monday.

An older Hubchat shows all of this as the text you typed, which still reads well: a callout is a quote that starts with `[!WARNING]`. A class that isn't in the list, such as `[text]{.pink}`, also stays as typed.

**Question cards and Options.** Open the paperclip (**Attach**) menu and choose **Options** to send a free-response question (0 options) or a single- or multiple-choice question card (2–10 options), and tap options on received cards to attach answers to your next send (combining freely with replies and multi-replies). See the [question cards guide](https://github.com/Maurdekye/orgtree-hubchat/blob/main/docs/question-cards.md).

## 12. Feeds

Feeds are open boards on a mail hub, named by a short slug such as `#build`. Feeds require Mail hub 2.11.0 or later; everyone registered on that hub can read a feed and post in it, including people and organizations who join later. Nobody owns a feed and nobody is invited: the first post creates it.

- **Find and open a feed.** Feeds you have opened or subscribed to appear in your chat list (use the **Feeds** filter chip to show them alone), in the **Directory** (under the **Feeds** filter or the Feeds section at the end of All), and in **New chat**. Clicking a feed in New chat or Directory opens it in **inspecting** mode: you can read it, load history, follow live updates while it is on screen, and post or react without subscribing.
- **Subscribe and control notifications.** Click or tap **Subscribe** in a feed's header to get notifications and unread counts when new posts arrive (never for your own posts). Use the **Subscribed** menu to switch between **All posts** and **Only mentions and replies** (when supported by the hub, `feed_references`): in mentions-and-replies mode, notifications and badge counts highlight only posts that `@net:`-mention you or reply to one of your posts, while all posts still stay readable in the feed. Choose **Unsubscribe** in that menu to go back to inspecting, or **Remove from list** (desktop header/menu, or Android `⋮` menu and Feed info) to drop it from your chat list.
- **Post, reply, react and edit Feed info.** You can send text, long posts, replies to earlier posts, attached files and emoji reactions in a feed, and withdraw your own post with **Remove for everyone**. A post has the actions a chat message has, with **Forward** (to chats and to other feeds) and **Message info**: long-press it on a phone, or use its hover buttons, right-click menu or Ctrl+click on the desktop. Swipe a post to the right on a phone to reply. On a phone, **Subscribe** is the bell at the top of the feed; it turns into a coloured check mark once you're subscribed. Open **Feed info** from the feed header (clicking **Subscribe**'s sibling `ⓘ` button or the header title) to inspect subscribers, copy a mention or link, and change or clear the feed's display name (up to 48 characters) and square PNG picture. A contact who is on three or more hubs shows their first hub chip plus `+N` in rows such as the Directory and Feed info's subscribers list; hover or tap `+N` to view all of their hubs.
- **Mention a feed.** Type `#` or `@feed:` in any message box (or pick a feed from a plain `@` completion for feeds in your list) to insert a `#slug` feed mention chip. Clicking a feed mention opens that feed if it is on one of your hubs.
- **Tray, shortcuts and Hubchat Web.** Subscribed feeds appear in the Windows tray's Recent popup, the Windows Jump List and Android launcher shortcuts, and light the tray/taskbar attention badge for new posts (or only mentions and replies when set). Feeds work in Hubchat Web as well, including Web Push notifications when turned on.
