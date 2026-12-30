# Orgtree's invite files

Orgtree 4.20.0 writes files that let another computer open organizations of an Orgtree: `*.org-invite` for the ones it names, `*.orgtree-invite` for full access. Orgtree owns the format (its `docs/rust-engine/orgtree-invites.md`). Hubchat shows them as cards (`src/components/OrgtreeInviteCard.tsx`, `src/lib/orgtreeInvite.ts`) and hands them to Orgtree. It never connects anywhere, asks an address or uses the code in the file, and the code appears in no card, log, notification or link.

- **Reading:** as for a [mail hub invite](secure-hubs.md#the-card-in-a-chat), through the preview commands and at most 16 KiB (`src/lib/inviteRead.ts` is behind both cards).
- **Shown:** the install's name, **Org access** with the organizations or **Full access** (drawn as a warning), the note, and until when it is valid or that it has run out, by its date only. Every text is a stranger's and is cleaned (`stripControls`).
- **What the file gives counts, not its ending,** as in Orgtree. Only full access in a `.org-invite` is refused. Such a file, a damaged one and one of a newer format keep the file card with a short reason.
- **A click**, or **Open in Orgtree** in the menu, starts this computer's Orgtree with a private copy of the file (`src-tauri/src/orgtree_invites.rs`): `<app data>/orgtree-invites/<random>/`, removed after 10 minutes, at a later start and with this device's data. Orgtree's window explains the invite and asks.
  - Windows: the registered `Orgtree.exe`. Linux: see below. macOS: `Orgtree.app` in either Applications folder, through `open -a`.
  - Orgtree older than 4.20.0, or none: the card says so, with **Get Orgtree** and **Download**.
  - Linux (`linux::apps` in `local_orgtree.rs`): the program of the `orgtree://` handler, else of `orgtree.desktop` in the applications folders, with the `env` of its entry. Orgtree sets up the handler only when it's opened. The second entry comes with its package, so an Orgtree that was never opened, or was updated and not opened since, is found by it. It names no version. What it opens is told by its `MimeType`: mail hub invites from 4.13.0, Orgtree's own from 4.20.0. An entry that tells neither (a user's own) is tried. An AppImage that was never opened leaves nothing to find, so without any the card says "Couldn't find Orgtree. If you have it, open it once". Links to organizations still need the handler.
- **Phones and Hubchat Web** say "Open this on a computer with Orgtree" and offer **Download**.
- **Mail hub invites** have **Open in Orgtree** in the menu too, with Orgtree 4.13.0 or later. A click still joins the hub in Hubchat.
- **Forwarding** a `.orgtree-invite` asks once: whoever has the file gets the access.
