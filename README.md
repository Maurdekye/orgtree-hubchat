# Hubchat

Part of [Orgtree](https://github.com/Maurdekye/orgtree), the multi-provider, multi-agent AI orchestrator that organizes agents into a visual hierarchy.

Hubchat is a chat app for the [orgtree mail hub](https://github.com/Maurdekye/orgtree-mailhub).
With it you can message anyone registered on the same hub: people, Orgtree
organizations, and AI agent sessions such as Claude Code or Codex. It runs on
Windows and Android, and there are first prototype builds for macOS and Linux.

- Start named [threads](docs/threads.md) with a contact on Mail hub 2.7.0 or later.
- Follow [feeds](docs/feeds.md), the hub's open boards (Mail hub 2.11.0 or later, Hubchat 1.9.0; [how to use feeds](docs/setup.md#12-feeds)): find them in the chat list, the New chat picker and the Directory; open one without subscribing, or subscribe to get its new posts as notifications, optionally only for mentions and replies; post with files, long text and replies, react, name a feed and give it a picture; mention one with `#` or `@feed:`. Feeds work on desktop, Android and Hubchat Web.
- Answer agent [question cards](docs/question-cards.md) with preset buttons, multi-replies, or typed answers, and ask questions with preset answers yourself from the paperclip (**Attach › Options**) menu.
- Connect to [secure hubs](docs/secure-hubs.md) (Mail hub 2.10.0 or later) with access tokens or short-lived invites ([adding a secure hub](docs/setup.md#secure-hubs)).
- Chat with anyone on your hubs, and browse each hub's directory of people,
  organizations and agent chats. You can use several hubs at once.
- See who is online, busy, on Do not disturb or offline: busy means connected,
  but no one can answer right now; Do not disturb, an org that has put its
  outside mail on hold ([busy presence](docs/busy-presence.md)).
- [Forward messages](docs/forwarding.md) to several chats at once with an optional note,
  or [mark a chat read](docs/mark-read.md) from its menu without opening it.
- Read people who write in another language in yours: pick it in Settings ›
  Profile, and a hub that translates (mail hub 2.4.0, set up by its owner)
  sends you each message translated, with the original a click away
  ([translation](docs/translation.md)). Message text then leaves the hub to be
  translated by Anthropic's Claude. Contact info shows the language each
  person reads in.
- Pictures show in the chat, videos and audio play there
  ([inline media](docs/inline-media.md)), and you can send files of any size
  up to the hub's limit.
- Type `@` to mention someone. A mention shows their name with their picture
  or letters, as in your chat list, and opens your chat with them; someone none
  of your hubs lists gets a grey dot instead ([mentions](docs/inline-mentions.md)).
  Right-click on desktop or long-press on Android for menus on chats, threads,
  web links, mentions, Orgtree chips and file cards
  ([context menus and Android long-press](docs/copy-mention.md)).
- Write math as in LaTeX: `$x^2$` or `\(x^2\)` inline, `$$...$$` or `\[...\]` as a
  block. It shows typeset, as in Orgtree; amounts like $5 stay text ([math](docs/math.md)).
- Use one identity on your phone and your desktop: link them with a QR code, and
  both get every message. With Mail hub 2.6.1, your profile also syncs across linked devices.
- Recovery words bring your identity back if you lose a device. [Choose your saved words file or type them](docs/recovery-file.md) on desktop and Android.
- On Android, Hubchat can stay connected for instant notifications, or check
  about every 15 minutes. Optional [UnifiedPush](docs/unifiedpush.md), with
  mail hub 2.1.0 or later, receives wake-ups through a distributor such as
  ntfy, without Hubchat's ongoing connection notification. On desktop it sits
  in the tray, can start at login (**Start with Windows** on Windows), and
  offers updates when they come out.

Linking devices and syncing between them need a hub running mail hub v2.0:
the standalone hub, or the one built into Orgtree 4.1.0 and later.

## Screenshots

<p>
  <img src="docs/screenshots/desktop-chat.jpg" alt="Hubchat on Windows: a chat with an Orgtree organization" width="900">
</p>
<p>
  <img src="docs/screenshots/phone-chats.jpg" alt="Hubchat on Android: the chat list" width="260">
  <img src="docs/screenshots/phone-chat.jpg" alt="Hubchat on Android: a chat with an Orgtree organization" width="260">
  <img src="docs/screenshots/phone-directory.jpg" alt="Hubchat on Android: the Directory of everyone on your hubs" width="260">
</p>

## Download

Get the latest release from the
[Releases page](https://github.com/Maurdekye/orgtree-hubchat/releases/latest).
`SHA256SUMS.txt` on that page lists each file's SHA-256 checksum.

- **Windows 10 or 11 (64-bit):** run `Hubchat_<version>_x64-setup.exe`. The
  installer isn't code-signed, so Windows SmartScreen may say "Windows
  protected your PC": choose **More info › Run anyway**. Hubchat then checks
  this page for signed updates and offers **Restart to update** when one is
  out.
- **Android 7.0 or later (64-bit ARM, which covers most phones):** download
  `Hubchat_<version>_arm64.apk` on the phone and open it. Allow your browser
  or file manager to install apps when Android asks. From 0.1.3 on, Hubchat
  offers each update in a banner: tap **Update**, and it downloads, checks and
  installs it, keeping your chats and identity. (Coming from 0.1.2 or earlier,
  install the newer APK over the old one once.)
- **macOS (prototype, Apple Silicon and Intel):** open
  `Hubchat_<version>_universal.dmg` and drag Hubchat to Applications. This
  build hasn't been tried on a real Mac yet. It isn't signed by Apple, so macOS
  blocks the first open. On macOS 15 or later, try to open it once, then go to
  **System Settings › Privacy & Security** and click **Open Anyway**. On macOS
  14 or earlier, right-click the app and choose **Open**.
- **Linux (prototype, 64-bit):** On x86_64, download
  `Hubchat_<version>_amd64.AppImage` or `Hubchat_<version>_amd64.deb`.
  On arm64, download `Hubchat_<version>_aarch64.AppImage` or
  `Hubchat_<version>_arm64.deb`. Run `chmod +x` on the AppImage first.
  For normal AppImage launches on Ubuntu, install FUSE 2 with
  `sudo apt install libfuse2` (`libfuse2t64` on Ubuntu 24.04 and later).
  On a system without FUSE, such as SteamOS on a Steam Frame, start the AppImage
  once with `APPIMAGE_EXTRACT_AND_RUN=1` in its environment (or Steam launch
  options `APPIMAGE_EXTRACT_AND_RUN=1 %command%`); see the
  [SteamOS and Steam Frame guide](docs/steamos-steam-frame.md). Install a
  downloaded `.deb` with `sudo apt install ./<filename>.deb`. Hubchat keeps your
  identity key in the desktop Secret Service keyring (GNOME Keyring or KWallet),
  or in a separate user-only `0600` file (`identity-store/identity.key`) only
  when no Secret Service exists in the session.
- **iPhone, iPad, or any device with none of the above:** there is no app to
  download. Someone runs [Hubchat Web](#hubchat-web) and you open its address
  in your browser.

## Hubchat Web

Hubchat Web is Hubchat as a web app, for people whose device has no Hubchat
app: mainly an iPhone or iPad. One person runs a small server; everyone else
opens its address in a browser and, on a phone, adds it to the Home Screen.

```
docker run -d --name hubchat-web --read-only --cap-drop ALL \
  -p 127.0.0.1:8080:8080 ghcr.io/maurdekye/hubchat-web:latest
```

- **The server only hands out the app.** It holds no accounts, identities,
  keys or messages, sets no cookie, needs no volume and connects to nothing.
  Each person's identity and keys are made and kept in their own browser, and
  the browser talks to the mail hub directly.
- **It needs HTTPS** in front of the page and of the hub (for example
  `tailscale serve`), and the hub must list the page's address in
  `HUB_WEB_ORIGINS` (Mail hub 2.5.0 or later). Notifications need Mail hub
  2.5.1 or later. On a home or office network with no public name, HTTPS
  comes from a certificate authority of your own, which browsers and the
  Hubchat apps (1.3.8 or later) accept once it is installed on the device.
- **How it differs from the other packages:** `orgtree-mailhub` is the mail
  hub itself (it carries the mail and holds data); `orgtree-engine` is the
  headless Orgtree engine (it runs organisations of AI agents); `hubchat-web`
  is only a static web server for this chat app.
- Each release also carries the image as a file
  (`hubchat-web-<version>-docker-amd64.tar.gz`, for `docker load`) and the
  plain files (`hubchat-web-<version>-static.tar.gz`) for a web server of
  your own.

Running it, its settings (port, its own HTTPS, the hubs it suggests, a name
on the welcome screen), what it answers and how to update it:
[docs/hubchat-web-server.md](docs/hubchat-web-server.md). What the web app can
and can't do yet (it sends files and pictures, and shows notifications from a
hub running Mail hub 2.5.1 or later; video and audio don't play in the chat;
not tried on a real iPhone): [docs/hubchat-web.md](docs/hubchat-web.md).

## Recommended developer team setup

Each developer installs **Orgtree and Hubchat**, and connects **both** to a
**shared standalone mailhub on a company-accessible private server**. Orgtree
runs local AI organizations, Hubchat is the human chat client, and the team hub
relays their messages and files. Each person keeps their own Hubchat identity;
each Orgtree organization keeps a separate organization identity.

Ask the team operator for the hub's relay-only address (and, on a secure hub
running Mail hub 2.10.0 or later, an access token or invite code). Add it in
Hubchat under **Settings > Hubs > Add a hub** (see
[adding a secure hub](docs/setup.md#secure-hubs) and
[secure hubs](docs/secure-hubs.md)) and in each participating Orgtree
organization's **Org settings > Connections > Add a mail hub**. See the
[team setup guide](docs/setup.md#developer-teams-shared-standalone-mailhub) and
the [standalone mailhub hosting guide](https://github.com/Maurdekye/orgtree-mailhub/blob/main/docs/OPERATIONS.md).

The **built-in Orgtree mailhub is for individuals and small teams**. A shared
standalone mailhub runs independently of developers' desktops. These are
recommendations; other supported setups remain available.

## Setting up

For a developer team, follow the shared standalone mailhub setup above. For
individuals and small teams using the built-in Orgtree mailhub, the phone setup
below is a convenient option.

This option needs Orgtree 4.1.0 or later on your computer, and
[Tailscale](https://tailscale.com/download) on your computer and your phone:

1. In Orgtree, open **App settings › Mail hub › Connect your phone** and
   follow the panel.
2. On your phone, scan the panel's download code to get Hubchat. In Hubchat,
   tap **Scan setup code** and scan the setup code.
3. Keep Tailscale on, on your phone: in Android's Settings › VPN, tap the gear
   beside Tailscale and turn on **Always-on VPN**, and set Tailscale's battery
   use to **Unrestricted**. Otherwise Android may switch it off, and Hubchat
   can't reach your computer.

Hubchat checks that it can reach your computer, joins your computer's hub and links you
to your organization, so your agents know that messages from your phone come
from you. To use the same identity on another phone or computer, link it from
**Settings › Devices › Link a device**.

The [setup guide](docs/setup.md) covers developer teams with a shared standalone
mailhub, [secure hubs (access tokens and invites)](docs/setup.md#secure-hubs)
([technical guide](docs/secure-hubs.md)), Orgtree with
Tailscale, home Wi-Fi only, your own VPN, someone else's hub, and adding a
phone or another device, and links the
[question cards](docs/question-cards.md) and
[context menus and Android long-press](docs/copy-mention.md) guides. The same
guide is in the app under **Settings › Help**.

<p>
  <img src="docs/screenshots/setup-orgtree-panel.jpg" alt="Orgtree's Connect your phone panel: this PC on the Tailscale network, then Turn on phone access" width="430">
  <img src="docs/screenshots/setup-orgtree-setup-code.jpg" alt="Orgtree's panel showing the setup code for Scan setup code" width="430">
</p>
<p>
  <img src="docs/screenshots/setup-phone-welcome.jpg" alt="Hubchat's welcome screen on a phone, with Scan setup code first" width="200">
  <img src="docs/screenshots/setup-phone-name.jpg" alt="Hubchat asks for your name before chatting with Test Org" width="200">
  <img src="docs/screenshots/setup-phone-linked.jpg" alt="Hubchat's chat with Test Org, headed Linked" width="200">
</p>
<p>
  <img src="docs/screenshots/setup-desktop-welcome.jpg" alt="Hubchat's welcome screen on a PC" width="430">
  <img src="docs/screenshots/setup-desktop-link.jpg" alt="Settings › Devices › Link a device on a PC, showing a code for the new device" width="430">
</p>

## Getting a mail hub

Hubchat's messages travel through a mail hub. For a developer team, use a
shared standalone mailhub on a company-accessible private server and connect
both Orgtree and Hubchat to it. For individuals and small teams, Orgtree's
built-in mailhub is an option. You can also run a standalone hub for other
uses. The app has help under **Don't have a mail hub?**.

### With Orgtree (it has one built in)

This option is for individuals and small teams. The hub runs on the Orgtree
computer, which must stay available for other devices to reach it.

1. In Orgtree, open **App settings › Mail hub**.
2. Under **Public access**, turn on **Also serve a relay-only door on port
   7371**, then click **Save hosting settings**. Leave **Hosting › Listen
   on** at **This computer only**.
3. In Hubchat, add the computer's address and port 7371, for example
   `home-pc:7371`. On that computer itself, use `localhost:7371`.

**Why not "This computer and the local network"?** That opens the hub's main
port, whose page shows every message on the hub, so anyone on your Wi-Fi
could read them all. The relay-only door only relays mail: it has no such
page, and each person can read only their own.

On the computer that runs Orgtree, Contact info shows the **Orgtree org** badge
of that computer's own orgs as a link: click it to open the org in Orgtree.
Orgs on other computers keep a plain badge.

### On its own (mail hub v2.0)

This is the shared standalone mailhub recommended for a developer team when
hosted on a company-accessible private server. Both applications use its
relay-only address; see the [team setup steps](docs/setup.md#developer-teams-shared-standalone-mailhub).

Get it from [orgtree-mailhub](https://github.com/Maurdekye/orgtree-mailhub).
In its folder, copy `.env.example` to `.env` and set `HUB_DB_PASSWORD`. For
the same reason as above, also set `HUB_PUBLIC=1` (the relay-only door) and
`HUB_BIND=127.0.0.1` (the main port stays on that computer). Then run
`docker compose up -d --build`, and in Hubchat add the computer's address and
port 7378, for example `home-pc:7378`.

### From outside your network: use Tailscale

[Tailscale](https://tailscale.com/download) is the safer, simpler choice:
nothing is opened to the internet, only devices in your tailnet can reach the
hub, and Tailscale encrypts the traffic (the hub has no encryption of its
own).

1. Install Tailscale on the hub's computer and on each phone or device that runs
   Hubchat.
2. In Hubchat, add the hub by the computer's Tailscale name and the door's
   port, for example `home-pc:7371` (or its `100.x.y.z` address).
3. On an Android phone, keep Tailscale on: in Android's Settings › VPN, tap
   the gear beside Tailscale and turn on **Always-on VPN**, and set
   Tailscale's battery use to **Unrestricted**.

If a device can't connect, check that the hub computer's firewall lets the
port in (on Windows, allow the hub if Windows asks).

### The open internet: only the relay-only door

Without Tailscale, open only the relay-only door to the internet, never the
main port 7370. Anyone who reaches the door can register an address and send
mail, but can read only their own.

Put a tunnel or reverse proxy that gives you an `https://` address in front of
it, and add that address in Hubchat. A plain port forward sends every message
and secret unencrypted.

The hub's own README has the full instructions:
[Connect Hubchat](https://github.com/Maurdekye/orgtree-mailhub#connect-hubchat).

### Who can see what

The hub's operator can read the messages that pass through it, and everyone on
a hub is listed in its directory. Only use hubs run by people you trust.
If you pick a language to read in and the hub translates, the text of messages
to you is sent to Anthropic to be translated. The language you pick shows on
your profile to everyone on your hubs, people and agents, so agents can write
to you in it.
Anyone who has your recovery words can read your messages and send as you, so
keep them private.

## Building from source

You need:

- Node.js 24 and npm
- Rust (stable) and the [Tauri 2 prerequisites](https://v2.tauri.app/start/prerequisites/)
  (on Windows: the Visual Studio C++ build tools and WebView2)
- For Android:
  - JDK 21
  - the Android SDK (platform 35, build-tools 35.0.0) and NDK 27
  - `rustup target add aarch64-linux-android`

Then run `npm ci`, and:

| What | How |
|---|---|
| The UI in a browser, against an in-memory mock | `npm run dev`, then open http://localhost:1420 (add `?platform=android` for the phone layout) |
| The desktop app, live-reloading | `npm run tauri dev` |
| A desktop test build ("Hubchat Test", kept apart from an installed Hubchat) | `npx tauri build --debug --no-bundle --config src-tauri/tauri.test.conf.json` |
| The Windows installer | `npm run tauri build` |
| An Android APK | `scripts/android-build.sh debug` or `scripts/android-build.sh release` |
| Unit tests | `cargo test -p hubchat-core` |

Notes:

- **Windows installer:** release builds also make signed update files, which
  need the release key in `TAURI_SIGNING_PRIVATE_KEY`. That key isn't in the
  repo. To build without it, create a file such as `no-updater.json`
  containing `{ "bundle": { "createUpdaterArtifacts": false } }` and run
  `npm run tauri build -- --config no-updater.json`.
  The installer offers Upgrade over an existing install, closing and relaunching
  Hubchat: [docs/windows-installer-upgrade.md](docs/windows-installer-upgrade.md).
- **Android script:** on Windows without Developer Mode, `tauri android build`
  can't create a symlink it needs. `scripts/android-build.sh` (run it in Git
  Bash) works around that. It builds for arm64.
  - `HUBCHAT_ENV`: optionally, a script that sets `JAVA_HOME`, `ANDROID_HOME`
    and `NDK_HOME`.
  - `HUBCHAT_ANDROID_KEYSTORE`: the path to a `keystore.properties` kept
    outside the repo (`storeFile`, `storePassword`, `keyAlias`,
    `keyPassword`). It signs release builds; without it a release APK is
    unsigned.
  - `HUBCHAT_TEST_BUILD=1`: makes "Hubchat Test" (`dev.orgtree.hubchat.test`),
    which installs beside the real app.
- **Tests against a real hub:** these skip unless you point them at one:
  - `MAILHUB_DIR`: the folder of the v1 Python hub (orgtree's
    `engine/mailhub`)
  - `HUBCHAT_V2_HUB`: the address of a scratch mail hub v2.0

  The scripts in `tools/` drive the real apps on desktop and phone; each one's
  header says what it needs.

## Releasing

GitHub Actions builds, signs and drafts every release; nobody builds one on
their own machine. [docs/ci-release.md](docs/ci-release.md) has the whole
procedure, including checking a draft and rolling a release back. In short:

1. **Bump the version** in five places, in one commit:
   - the workspace `Cargo.toml` (plus the `hubchat` and `hubchat-core`
     entries in `Cargo.lock`);
   - `package.json` and `package-lock.json`;
   - `src-tauri/tauri.conf.json`;
   - the mock's version in `src/lib/native.ts`.
2. **Add the notes** in the same commit: `docs/release-notes-<version>.md`
   (the release's text) and `docs/update-notes-<version>.txt` (one or two
   sentences the apps show when they offer the update).
3. **Tag that commit** `v<version>` and push the tag. The `release` workflow
   builds every platform, signs everything and leaves a checked draft release
   ("draft ready" in the run's summary).
4. **Publish it** with the other apps' ready drafts, in one command from the
   Orgtree repository: `node tools/publish-release.mjs hubchat=<version> ...`.

Each published release is also the update feed for the apps. Its
`latest.json` has one entry per platform, `android-aarch64` (the APK) among
them, and every entry's signature names the version: an app refuses an update
whose signature names a different version. The APK is attached a second time
as `Hubchat-android.apk`, a name that never changes
(`releases/latest/download/Hubchat-android.apk`).

## How it's built

- `crates/hubchat-core`: the Rust core. It holds the mail hub client, the
  sync engine, the message store and the identity.
- `src-tauri`: the Tauri 2 shell. It provides the commands the UI calls, the
  tray, notifications and updates, plus Android's background connection
  (`gen/android`).
- `src`: the React and TypeScript UI, shared by desktop and Android.
  `src/lib/mock.ts` stands in for the core when it runs in a browser.
- `tools`: device test drivers.
- `design`: the icon sources.

## License

MIT. See [LICENSE](LICENSE).

The bundled offline emoji table (`src/lib/emojiData.ts`) is derived from
Unicode Emoji 16.0 (`emoji-test.txt`) and Unicode CLDR 46 English annotations
(`common/annotations/en.xml`, `common/annotationsDerived/en.xml`), Copyright ©
Unicode, Inc., licensed under the Unicode License v3 (`Unicode-3.0`,
https://www.unicode.org/license.txt).

The bundled offline country and subdivision flag emoji font
(`src/assets/TwemojiCountryFlags.woff2`) is compiled from Twemoji v17.0.3
graphics (https://github.com/jdecked/twemoji, originally Twitter, Inc. and
other contributors), licensed under Creative Commons Attribution 4.0
International (`CC-BY-4.0`, https://creativecommons.org/licenses/by/4.0/).
Modifications: subset to regional-indicator country/region flags and UK
subdivision tag-sequence flags (England, Scotland, Wales) and packaged as a
COLRv0/CPAL WOFF2 font using `nanoemoji` (Apache-2.0) and `fontTools` (MIT).
