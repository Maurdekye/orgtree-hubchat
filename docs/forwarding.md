# Forwarding a message to another chat

Hubchat 1.5.0 (user 2026-11-29; Orgtree 4.8.0 has the same feature in its chats panel). A forwarded message is an
ordinary message from whoever forwards it. It says that it was forwarded and, to a recipient who already knows the
original author, who wrote it. The mail hub is unchanged.

## What the user sees

- **Forward** is where Reply is: in a message's right-click menu and beside the bubble on desktop, on the selection
  bar (desktop: Ctrl+click or Select; Android: long-press), and on Android's picture sheet. Several selected messages
  are forwarded in the order they were written. A message that was not sent has no Forward.
- **Forward to** lists the open chats first, then everyone else on your hubs; the search box also takes an id or an
  address, as New chat does. Any number of chats can be picked, and up to 20 messages forwarded at once. Ctrl+Enter
  (Command+Enter) sends, from the note or the list, whatever the Enter key setting; plain Enter does not. After a
  forward, the first chosen chat that accepted it opens at the forwarded message. On Android, Back returns to
  the original chat. If none of the chosen chats accepts the forward, Forward to stays open with the note. A row that cannot
  be picked says why, in the words its chat shows in place of the message box: the chat the messages are in, a
  contact you blocked or who blocked you, a contact in lockdown, a contact no hub of yours lists.
- A file that is not on this device is never downloaded for you by a forward, and nothing is put in Downloads. When
  the chat you forward to is on the hub that has the file, and that hub can copy (Mail hub 2.6.1), the hub makes the
  forward's file itself and none of it comes to this device. Otherwise (a chat on another hub, an older hub) the file
  passes through a hidden folder of the app's and is removed from it again.
- Before Send it says what the forward takes: a file that has to pass through this device **is downloaded first**; a
  file that is neither on the device nor on a hub any more **is left out**; a message that
  cannot go is named; a message too large for a picked chat's hub blocks Send, as in the composer.
- A note is optional. It is sent after the forwarded messages, as an ordinary message of its own.
- A forwarded bubble starts with a line: **Forwarded from Lee** when this device knows the original author, else
  **Forwarded**. The name is the usual address link. A forward of the sender's own message reads Forwarded.
- The chat list, a reply's quote and a notification say **Forwarded: …** first.
- Message info has a Forwarded section: who wrote the original, when, and on a received one "Checked: No: as stated by
  the sender".
- A question card is forwarded as text with its options as lines; the recipient cannot answer someone else's card.
  A reply is forwarded without its quote. The original text is forwarded, never its translation.
- The copies are independent: deleting the original recalls no forward.

## Who is told the author (user ruling 2026-11-29)

The original author shows **only to a recipient who already has that sender in their address book**. So the author's
address never travels. A forward carries a salted hash of it, and a device reads the hash against the addresses it
already holds: its own, the chat's other party and its roster (what its hubs list). Anyone else sees "Forwarded" and
nothing more. The author is found on every read and never stored, so a contact who joins or leaves the roster shows
or hides from then on.

What this does and does not protect: nobody can read the author from the message. Someone who can list other
addresses can still test each of them against the hash; the salt (new for every forward) only stops one table from
serving every message.

The mark is **a claim by the forwarder**. The hub stores `meta` and never reads it, so a modified client can name any
author. Nothing gains authority from it: Orgtree tells its agents so in the line it writes for a forwarded message, and
Message info says "as stated by the sender".

## On the hub

```json
{ "to": "carol.7c1d2e", "id": "<a new id>", "attachments": ["<new upload ids>"],
  "body": "Forwarded message:\n<the original text>",
  "meta": { "forward": { "v": 1, "salt": "pJ1x…22 characters", "who": "…43 characters", "at": "2026-11-29T14:02:11Z", "head": 19 } } }
```

| Key | Rules |
|---|---|
| `v` | 1. A mark with another `v` is not a forward. |
| `salt` | 16 random bytes in URL-safe base64 without padding; accepted: 16-64 characters of `A-Z a-z 0-9 - _`. |
| `who` | URL-safe base64 without padding (43 characters) of SHA-256 over `hubchat-forward-v1\n`, the salt, `\n` and the author's address in lower case without `@net:`. Counts only together with `salt`. |
| `at` | When the original was written: RFC 3339, at most 40 characters. |
| `head` | Bytes of the body's plain first line, 1-200. A client that reads the mark shows the body without that line; it goes only when the body really starts with one whole line of that length (also from a long body fetched later, and from the first line of the hub's translation). |

- The first line (`Forwarded message:`) is for hubs without `meta` and clients without the mark (Hubchat 1.4.5 and
  earlier, Orgtree before 4.8.0). It never names the author.
- No `reply_to`, no `kind`.
- A file this device holds is uploaded again from its copy. One that is only on a hub (USER 2026-11-29 17:44Z: "it
  should not have to download the file to your own pc"):
  - the hub copies it when it lists `attachment-copy` (`POST /api/attachments/copy`, Mail hub 2.6.1), lists the chat,
    and the chat is not pinned to another hub. The forward is queued with the new id as a file already uploaded
    (`ReadyFile`: no `source`, no `staged_path`). Such a message goes through that hub only and waits while it is
    away (`Engine::route_of`): the copy exists nowhere else. A copy never sent is swept by the hub after a week.
  - otherwise it passes through this device: `Engine::pass_through` downloads it into a folder of the forward's own
    under the core's private storage (`Host::staging_dir`), the queue takes its usual private copy, and the folder is
    removed. The original message still says the file is on the hub; nothing is written to the download folder.
  - a hub that should copy and fails (the file expired there, the hub answers an error) fails the forward, which
    says so; the file does not pass through this device instead.
  So a forward works on every hub and across hubs.
- A forward of a forward passes the first `salt`, `who` and `at` on unchanged: the first author stays, and whoever
  forwarded it in between is not named.
- Every part is checked on receipt, each on its own; a part that fails is dropped and the rest stands. A mark with
  nothing valid in it is still a forward, shown as "Forwarded" with its whole body.
- Orgtree's engine computes the same hash for mail that arrives in an org mailbox. Both sides pin one vector:
  salt `c2FsdA`, address `alice.1a2b3c` gives `Nhyt3b6Gt6aZ2VzpMM5gOO6GXiM-zB-0J9XgxHggw7w`.

## In the code

- `crates/hubchat-core/src/forward.rs`: the mark, its checks, the hash, the wire form. `questions.rs` keeps it in a
  message's `meta` column (`Meta.forward`); `Store::messages_where` finds the author on every read.
- `engine_forward.rs`: `Engine::forward(id, peer, source)` builds the new message from the stored row (the UI passes
  no text and no path) and `Engine::forward_check(ids)` tells the picker what it takes: a file's `hub` names the hub
  that would copy it, and the picker says "downloaded first" only for a picked chat that hub cannot copy it for
  (`forwardHubs`, from the chat's send route: its hubs, or its pinned hub alone). Commands
  `hc_forward` and `hc_forward_check`.
- `Engine::stamp` gives messages queued in one burst strictly increasing times, so several forwards and their note
  keep their order (the queue and the chat sort by that time, to the millisecond).
- UI: `src/lib/forward.ts` (the words), `src/components/ForwardTo.tsx` (the picker), `ContactRow`'s pick mode,
  `MessageView`'s `ForwardHeader`.

## Tests

- `cargo test -p hubchat-core --lib forward` (21 tests: the mark's checks, the first line, the hash vector, the store's
  author lookup, the engine's admission, files, order).
- `HUBCHAT_V2_HUB=<host:port> cargo test -p hubchat-core --test forward_v2` against a scratch hub with `meta`: a file
  that never comes to the forwarder's device (the hub's copy with `attachment-copy`, a hidden folder on an older hub),
  the author named to someone who knows him, no address on the hub, the second device, a forward of a forward. With
  `HUBCHAT_V2_HUB2` (a second hub) its other test forwards from one hub to the other.
- `node --test tools/forward.test.ts` (the words) and `node tools/proof-forward.mjs` (the mounted App on both layouts;
  `HUBCHAT_PROOF_PHASE=red` matches the source before the feature).

## Limits

- The author of a forward is unverified (above). A hub that checks it would need a hub release.
- A forward whose file download fails is not queued; it says which file. Nothing is remembered across a restart
  while a file is still downloading for a forward.
- A local copy of a file counts only while it has the size that was sent: an edited download is not forwarded as the
  original.
- A long message whose text is not all on the device cannot be forwarded until it is.
- Forwarding to an address no hub of yours lists is not offered from the picker.
