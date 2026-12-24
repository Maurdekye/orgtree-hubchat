# Threads (Hubchat 1.6.0)

A thread is a named side conversation with one contact (Mail hub 2.7.0, hub feature `threads`). This guide says what
the window shows of threads, how that is built, how it is tested and what is not there yet. The core's side (the
catalog, sending, sync, several hubs) is in `crates/hubchat-core/src/engine_threads.rs`, `store_threads.rs` and
`chat.rs`.

## A chat and its key

A chat is the main conversation with a contact or one of its threads. Its **key** is the contact's address for the
main conversation, exactly as before threads, and `<address>/<thread>` for a thread (`src/lib/chatkey.ts`: `chatKey`,
`contactOf`, `threadOf`, `validThread`, `slugify`). An address never holds a `/`, so a key splits one way.

- Whatever is per conversation goes by the **key**: messages, drafts, unread counts, typing, the send queue, the
  `peer` of a command or an event, what `api.uiState` reports as on screen, Mark read, Re-fetch.
- **Hub pinning is per contact** (user 2026-12-07) and **moves open threads automatically** (user 2026-12-08): pinning or unpinning a hub from the main chat or any thread (desktop header `via <hub>` chip; Android `⋮` menu **Send through…**) sets the contact's one pin (`chat_hub` keyed by contact address, per-device; store migration 31 drops legacy per-thread pins, promoting a thread pin when the main chat had none only if every pinned thread of that contact agrees on the same hub, otherwise leaving the contact unpinned). Switching the pin to Hub B durably queues moves (`pending_thread_moves`, migration 32) for every currently **open** thread of that contact that Hub B does not yet hold (active thread first, then threads with queued messages; closed threads stay untouched until explicitly reopened). For each move Hubchat creates (or `409`-adopts, reopening if closed and no local close is pending) the thread on Hub B with a persistent `op` token, preserves `Thread.of`, atomically extends `messages.thread_ids` on unsent outgoing rows (`queued`/`sending`/`failed`) so queued messages and staged attachments drain over Hub B even while the old hub is down, best-effort mirrors the locally cached thread picture (or a newer removal) with its exact revision only when Hub B advertises `thread_pictures` and remains the current pin (skipping uncached pictures and leaving an equal or newer target revision alone), and leaves the old hub untouched without uploading old messages or previously sent attachments to Hub B (client-merged local history, zero Mail hub protocol change). Outbound thread traffic (creates, sends, attachments, typing, read receipts, reactions, thread reopen, active-thread reporting, thread pictures) routes strictly over the pinned hub with no silent fallback, and queued/retried paths re-check the current pin at drain time (queued reactions whose message is not on the pinned hub stay queued in a visible waiting state). While a pinned target hub does not yet hold a thread, the conversation shows moving, waiting (target disconnected or disabled), or refused with the reason, alongside **Use Automatic** to clear the contact pin and cancel pending moves. Explicit Close converges across all connected holding hubs (Hubchat records pending closes locally for offline holding hubs and sends them on reconnect), and multi-hub `open` state merges by latest clock-offset-normalized `state_at` (open wins exact ties, clearing stale sibling close debt when a newer reopen arrives) so closing a moved thread converges even while the old hub is offline; Reopen routes strictly via the current pin. Unsend (`cancel_send`) is not pin traffic and stays unchanged: it withdraws an already-sent message from the hub(s) it went over and refills the message box, independent of the current pin. In Automatic mode, clients follow the hub of the newest message in either direction, never auto-creating threads on blips; when an open thread's holding hub(s) are disconnected while another connected thread-capable hub lists the contact and does not hold the thread yet, the conversation shows a one-click `"Move to <hub>"` banner whose action pins the whole contact to that hub on this device (and on desktop the header chip still names the offline holding hub so the picker stays clickable). Inside a thread, `HubPicker` shows the inherited pin labelled `"Following main chat's pin"`, notes `"Will move open threads here"` (or `"Doesn't support threads"` on connected <2.7.0 hubs), and explains that it applies to the main chat and all threads.
- Whatever is about the **contact** goes by `contactOf(key)`: name, picture, kind, presence, blocks, lockdown, the
  mention token, Contact info, Block, Close DM.

`api.threads()` lists every thread this device knows, open and closed, merged over the hubs that hold it
(`Snap.threads`, re-read on the events `threads`, `hub` and `attached`). A chat key whose thread is not in that list
is a thread none of our hubs holds any more: its messages stay, and nothing can be sent in it.

## What the user sees

### The list

Under a contact's row come its threads, indented, each with the thread mark, its name, its last message and time, and
its own unread count and "question waiting" mark. A click on the contact opens its main conversation; a click on a
thread opens the thread.

- Every open thread shows, and ONLY open threads do (user 2026-12-04: "closed threads should just disappear"; "a
  thread should only be visible in hubchat if its open"). A closed thread, or one no hub holds any more, has no
  row: not with unread mail, not while it is the chat on screen, not in a search; and what is in it is not
  counted on its contact's row. "New thread…" with that name reopens it and opens it. A thread that is closed
  while its chat is on screen gives way to its contact's main conversation.
- Threads are ordered by newest activity (a thread without a message here: when it was made). Contacts are ordered by
  the newest activity in any of their chats.
- A contact with a thread row always has its own row, with "No messages yet" when its main conversation is empty.
- An open thread shows with its contact even when no message was ever exchanged with them: a thread someone just
  made is there at once on both sides, on a new device too. Only a contact whose DM was closed on this device stays
  out with its threads until mail comes, it is opened or a search finds the thread (the core says which contacts
  those are: `Thread.closed_dm`). A contact whose only chat is a closed thread's is not brought into the list by it.
- What is left of a removed thread, **<name> (removed)**, always shows. See "A removed thread".

### Folding

A contact with thread rows has a fold arrow on its row. Folding hides only the quiet threads: one with unread mail or
a waiting question, and the one on screen, stay. A double click on the contact's row does what the arrow does. The
folded arrow says how many it hides. The state is kept per
contact on this device (`localStorage`, key `hubchat.threads.folded`, a JSON list of addresses); a contact not in it
shows its threads. "New thread…" unfolds its contact.

### Search and filters

The search box matches a contact's name and address as before, and the **names** of open threads, with or without
messages here, whatever their contact. Typed words match as the name they would become ("Release notes" finds
`release-notes`). A thread found shows under its contact though folded. A closed thread is not found.
All / Agents / People go by the contact, and the chips count contacts.

### Counts

A contact's row counts its main conversation, a thread's row the thread. The collapsed list shows one avatar per
contact, selected while any of its chats is open, with the total of its main conversation and all its threads, every
message once.

### New thread…

"New thread…" is in every contact menu (a chat row, the collapsed list, the Directory, New chat), in a conversation
header's menu (desktop: right-click on the avatar or name; Android: the menu sheet) and in Contact info. It puts a
**draft row** under the contact in the chat list, with the cursor in a name field. Nothing goes to a hub yet.

- **Enter** or the **checkmark** makes the thread, and its chat opens.
- **Escape**, or a click or tap anywhere else in the window, discards the draft, with or without text. When the
  whole window goes to the background, an empty draft goes and one with text stays. The row has no x (user
  2026-12-04).
- The field has no standing hint. A note appears only when there is something to say, drawn over what lies below
  the row so the list does not move: the rule of a name with the name the thread will get, while what was typed
  holds something a name cannot have; or that nothing of it can be kept. It goes again once the name is valid.
  Names are lowercase letters and digits in groups joined by single hyphens, up to 64 characters.
- A name already taken with this contact makes nothing and says nothing: the row's button shows an **arrow** in
  place of the checkmark, and Enter or the arrow opens that thread (user 2026-12-04). A CLOSED thread is reopened
  first, for both sides, and then opens: what the window shows is open ("if its visible on hubchat, its open, if
  its not open, it isnt visible"). A name this device had not heard of but a hub has is opened the same way, on
  the hub's own answer. A refused reopen keeps the draft with the reason.
- A hub's refusal is shown in the same note and the draft stays.
- The entry is off, with the reason, when the contact is on none of our hubs or none of the hubs that list it has
  threads.

### Close and reopen

"Close thread" and "Reopen thread" are in the thread row's menu, in the conversation header (desktop: a button and
the header's menu; Android: the menu sheet). Both act for both sides. A closed thread leaves the list at once, and
its chat leaves the screen for the contact's main conversation. (The closed-thread line over the message box is
still there for a chat that shows a closed thread for a moment: "This thread is closed. Sending a message
reopens it.") "Close DM" keeps its meaning: it hides the contact with its threads on this device.

When a thread is held on more than one hub:

- **Close** is sent to every connected hub that holds the thread, not only the pinned hub. For any offline holding hub,
  Hubchat records the pending close locally (`owed`) and sends it when that hub reconnects.
- **Convergence** merges `open` across hubs by the latest clock-offset-normalized `state_at` (open wins exact ties).
  If a newer reopen arrives on another hub while Hubchat still holds an older unconfirmed close (`owed`) for an offline
  hub, `put` clears that stale close debt so reconnecting the offline hub does not re-close the thread.
- **Reopen** goes to the contact's priority hub, and to every other hub with multi-hub delivery that has the thread
  (`docs/multi-hub.md`, "Threads"); an older hub that isn't the priority hub is never asked. If the contact is
  pinned to a hub that does not yet hold the closed thread, explicitly reopening lazily queues a move onto the pinned
  hub (creating it there, or adopting an existing copy and reopening it if closed and no local close is pending).

A close or reopen is sent with the revision the thread had when it was picked. If the other side changed the thread
in the meantime the hub refuses it, the thread keeps the state it has, and the app says so once ("The thread … was
reopened on the other side in the meantime, so it stays open.").

### Priority hub and moving threads

The contact's pin is its **priority hub** since 1.10.0 (docs/multi-hub.md, "Priority hub"); below, "pin" means that setting.

When two or more hubs list a contact (or a pin points to a hub outside the contact's current hubs), open the hub picker
from the main chat or any thread: click the `via <hub>` chip in the desktop conversation header, or open the `⋮` menu
and tap **Send through…** on Android (`src/components/HubPicker.tsx`).

- **Contact-wide, per-device pin:** choosing a hub (or **Automatic**) changes routing for the main chat and every
  thread with that contact on this device only. Inside a thread, the chosen hub is labelled `"Priority, as in the main chat"`.
  Switching the pin queues moves for every currently **open** thread of that contact not yet held on the target hub
  (active thread first, then threads with queued messages); closed threads stay untouched until explicitly reopened.
- **Old hub untouched, queued sends drain:** moving creates or adopts the thread on the target hub (reopening an
  existing closed copy only if no local close is pending) without needing the old hub to be reachable. The copy on the
  old hub stays intact, local history stays merged in the same conversation,
  old messages and previously sent attachments are **not** uploaded to the new hub, and unsent outgoing messages
  (`queued`, `sending`, or `failed`) plus staged attachments gain the new hub's thread id so queued sends go out on the
  new pin even while the old hub is down.
- **Three move states and Use Automatic:** another hub stands in only when it holds the thread and is known to reach the person. Otherwise, while a pinned hub does not
  yet hold an open thread (`src/components/Conversation.tsx`), the thread shows one of three banners — **moving**
  (`"Moving this thread to <hub>…"`), **waiting** (target hub disconnected or disabled on this device), or **refused**
  (`"Can't move this thread to <hub>: <reason>"`, e.g. hub older than 2.7.0 without thread support, contact not listed,
  block/lockdown, or thread limit) — each with a **Use Automatic** button that clears the contact pin and cancels
  pending moves (`set_send_hub`). In the hub picker, hubs that do not yet hold the thread explicitly distinguish a
  connected hub without thread support (`"Doesn't support threads"`) from a candidate move target
  (`"Will move open threads here"`).
- **Automatic mode outage banner (`Move to <hub>`):** Automatic mode never creates a copy on another hub just because a
  hub goes down. Only when an open thread is in Automatic mode, has no connected route right now, and at least one
  connected hub supports `threads`, lists the contact, and does not already hold the thread does the conversation show
  the move-offer banner (`pickMoveTarget`, `threadMoveOfferText` in `src/lib/threads.ts`) alongside a **Move to `<hub>`**
  action. The banner lists the disconnected holding hub(s) with matching singular/plural wording:
  `"This thread's hub (A) isn't connected."` for one hub and `"This thread's hubs (A and B) aren't connected."` for
  several (joining three or more as `"A, B and C"`, or `"This thread's hub isn't connected."` if no hub name is
  available); while outgoing messages are queued or sending in the thread, it instead reads
  `"Messages in this thread wait: A isn't connected."` for one hub and
  `"Messages in this thread wait: A and B aren't connected."` for several (or
  `"Messages in this thread wait: its hub isn't connected."` if unnamed). Clicking or tapping **Move to `<hub>`** pins
  the **entire contact** to that hub on this device (main chat plus moving all open threads of that contact not yet on
  that hub). On desktop, `routeVia` still names an offline holding hub (`via <hub>`) in Automatic mode so the header
  chip stays clickable and the picker stays accessible.

### A removed thread

When no hub has a thread any more (its contact's address went to another owner, or left), its messages join the
contact's main conversation as history. What was NEVER SENT in it does not: a queued or failed message and the draft
stay the thread's own, under **<name> (removed)** in the list (key `<address>/<name>~<n>`; `~` is in no thread name).
A queued message there is marked failed with "This thread was removed before the message was sent. It was not sent
anywhere else: copy what you still need into another conversation." and cannot be retried; nothing in
it is ever sent to the main conversation or to a thread made later under the same name. The draft is kept there as
an unsent message too, so it is found and can be copied after a restart, and a late save of the box that was open on
the thread keeps nothing (a thread this device does not have keeps no draft). In place of the message box the
conversation says that nothing can be sent from here. A message in a thread is sent with the thread's own id
(`thread_ref`), so a hub never files it in another thread of the same name.

### Inside a thread

The header shows the contact, then the thread's name with the thread mark, and the thread's status. Sending, replying,
Mark read and Re-fetch act on the thread; the hub picker changes the contact's one pin (covering the main chat and all its threads). The thread row's menu (desktop right-click and Android long-press sheet) has Open, Mark read (when unread),
**Copy mention** (for org-contact, non-leftover threads; copies `@thread:<org>/<own address>/<name>` with toast "Mention copied"), Copy link (non-leftover), Re-fetch older messages and Close thread or Reopen thread. The thread header menu (desktop right-click and Android ⋮ sheet) likewise offers **Copy mention** (org-contact, non-leftover threads only) next to Copy link (non-leftover); person-to-person threads keep Copy link and omit Copy mention.

Contact info is the contact's, from any of its chats. Its Files list holds the files of the main conversation and of
every thread, oldest first, a thread's file with the thread's name; "Show in chat" opens the message in its own chat.

### Status

A thread reads **Closed** beside its name in its header when it is closed or no hub holds it any more (a closed
thread has no row in the chat list; what is left of a removed thread has one, and reads Closed there). An open thread reads nothing: there is no Active, Inactive or Active now badge (user 2026-12-04 and 2026-12-05). Legacy `thread_status` (`listening`) is retired.

On Mail hub 2.8.0+ (`client_kinds`), each thread carries per-thread peer `"active now"` / `"last seen <ago>"` (`thread_active` + `active_at`; `src/lib/peers.ts` `threadLastSeen`), shown on the thread header's presence line and offline note (falling back to the contact's last seen when a thread has no per-thread activity yet). While Hubchat is active in the foreground on a thread, `/api/devices/active` reports `{ with, thread }` to `client_kinds` hubs.

### Thread pictures

A thread may carry an optional picture (Mail hub 2.9.0+, hub feature `thread_pictures`), shared with both sides and editable by either participant. It reuses the profile-picture limits and crop pipeline (static PNG/JPEG/WebP up to 5 MiB and 16 MP, normalized to a static 8-bit square PNG up to 512×512 and 256 KiB). When unset, every surface keeps today's thread icon.

- Shown as a rounded square in thread rows (`.crow-tmark`), Forward-to rows, the conversation header's `.tname` chip (beside the contact's `PeerAvatar` + presence dot on the left), and own `@thread:` chips in messages (`MentionMark.tsx::useThreadRefMarks`).
- Edited from the thread row menu, conversation header `.tname` click / header menu, or Android's `⋮` sheet (`ThreadPictureModal.tsx`). Hubs lacking `thread_pictures` disable the edit action with an explanation.
- Cached bytes are verified on receipt, bounded to 80 entries, and scoped to `(owner, contact, thread, hub, id, peer_owner)` so identity switches, thread replacement, and peer address turnover never inherit stale images.
- When a hub is first seen advertising `thread_pictures` (`hub.thread_pictures.<url>`), `Store::set_hub_thread_pictures` atomically clears `threads.cursor.<url>` once so devices upgraded past an earlier picture assignment (and live 2.8.0 -> 2.9.0 hub upgrades) replay thread news to backfill `picture_meta` and `peer_owner`. `useThreadPicture` includes `thread_pictures` capability in its hub effect key so live reprobes retry immediately.
- After a thread move finishes, mirroring the thread picture (or a newer removal tombstone) to the target hub is best-effort (`mirror_thread_picture_to_hub`): it runs only when the target hub advertises `thread_pictures` and remains the contact's current pin, skips mirroring when the picture bytes are not cached on this device, preserves the exact revision so an equal or newer revision already on the target hub is left alone, and never fails the move on upload error.

### Links and notifications

- `hubchat://chat?to=<address>&thread=<name>` names a thread (`chatLink(address, thread)`). The chat's key in `to` is
  read too, as a desktop notification's link carries it. A link without a thread is the main conversation.
- A link that names a thread this device does not have, or a name that is no thread name, never opens the main
  conversation in its place: the app says "That thread isn't on this device." and, on desktop, searches the list for
  the contact.
- Hubchat Web: a notification's address is `…#/chat/<address>/<thread>` for a thread (`navigateChat`).

### Thread references

`@thread:<org>/<contact address>/<name>` in a message is a chip (`src/lib/orgtreeRefs.ts`). When the message's
contact is an org whose authoritative local/remote slug (from desktop `local-orgs.json`, using `remote.slug` for a
remote org else `slug`) or hub-address prefix (`<org>.`) matches `<org>`, and `<contact address>` is the reader's own
address, the reference is the reader's own thread with that org: Hubchat opens it, on every platform (`ownThread`).
**Copy mention** on an org-contact, non-leftover thread copies this same token (`threadMention`, validated by
`parseOref`), so renamed and remote local orgs round-trip cleanly on desktop and fall back to `orgOfAddress(contact)`
on Android, Web, and non-local desktops. If this device does not have that thread the chip is muted and says so;
nothing opens in its place. Any other `@thread:` reference is Orgtree's chip, like the other kinds. The grammar's cases
are in `tools/orgtree-thread-tokens.json`, written here by hand; they are to be mirrored in Orgtree's own fixture, and
that file then goes.

### Mentioning a thread from the message box

`@thread:` in the message box opens a list of threads to mention (`src/lib/threadMentions.ts`, drawn by
`Composer.tsx`; desktop, Android and Web share it). The threads with the open chat's contact come first, then all
others; in each group the open ones before the closed ones, and the newest message first. Text after the colon narrows
by the thread's name, a word of the contact's name, or the contact's address. `#` lists threads and feeds together:
the open chat's threads, then the other open threads and your own feeds by their newest message or post, then the other
closed threads, then the feeds found on the hubs. `@feed:` still lists only feeds, and a plain `@` lists the threads
after the contacts, as it lists the feeds. Picking a thread writes the token **Copy mention** copies. Enter or Tab picks the
marked row and a click the row clicked; Escape leaves the text as typed.

Some text must stay text. A `#` followed only by digits (`See #1`, `#12`) offers no thread, so Enter sends it as
written; `@thread:1` still finds a thread with a number in its name. Separators alone (`#-`, `#/`, `@thread:-`) name
nothing: no thread and no feed. `C#`, a heading, a link with `#` and code never open the list at all (`hashTrigger`).

The list is worked out in two steps (`threadMentionCatalog`, then `filterThreadMentions`): which threads can be named
and their order are kept while the threads, the chats and the open chat stay the same, and a keystroke only narrows
that. Opening `@thread:`, `@feed:` or `#` never reads the account's chats for who was mentioned; only the contact list
does.

Only a thread that token can name is offered: one with an org contact, not a leftover. A thread between two people
has no `@thread:` form, so it is never in the list, and no other form is written for it. A mention only names a
thread. Whether the reader's app opens it is `ownThread`'s rule above, which this list does not change.

## How it is built

| File | What |
| --- | --- |
| `src/lib/chatkey.ts` | keys and names |
| `src/lib/threads.ts` | everything that is decided, with no DOM and no store: `chatList` (rows, order, folding, search, counts), `threadStatus`, the draft row's reducer, `draftView`, `submitDraft`, `openExisting`, the texts |
| `src/lib/threadui.ts` | the state and the calls: fold store, the one draft row, `submitThreadDraft`, the menu entries (`newThreadEntry`, `threadEntries`, `threadOpenEntry`) |
| `src/components/ChatList.tsx` | `useFilteredChats`, `ChatRows` (contact rows, thread rows, the draft row), `RailRows` |
| `src/components/Conversation.tsx` | the header, the status label, the closed and history-only notes |
| `src/lib/chatlink.ts` | links and notification addresses that name a thread |
| `src/lib/orgtreeRefs.ts` | the `@thread:` reference |
| `src/lib/store.ts` | `Snap.threads`, `refreshThreads` |

## Tests

Pure logic, run with Node (`node --test <file>`):

- `tools/threads-list.test.ts`: the list (open threads only), folding, search (message-less threads included), filters, counts,
  a new thread of a contact with no messages, what is left of a removed thread, Forward to's thread rows.
- `tools/threads-draft.test.ts`: the draft row: Enter, the checkmark, Escape, a click elsewhere, the window in the
  background, a name that is taken, refusals, and when the rule of a name shows.
- `tools/threads-status.test.ts`: the status wording, in the header and in the list, and the disconnected-hub
  move-offer banner wording (`threadMoveOfferText`).
- `tools/chatlink-threads.test.ts`: links and the Hubchat Web address.
- `tools/orgtree-thread-tokens.test.ts`: the `@thread:` grammar and the own-thread decision.
- `tools/thread-mentions.test.ts`: the message box's thread list (`@thread:`, `#`): which threads, in which order, and what picking writes.
- `tools/forward.test.ts`: a forwarded message's header in a thread.

Synthetic mounted checks cover selected desktop and Android renderer interactions. Those checks exercise the browser layouts and component behavior.

## Limits

- Forward to offers a contact's open threads under the contact; a closed thread is not offered (sending would reopen
  it for both sides).
- The browser mock (`src/lib/mock.ts`) seeds no threads: one made in it lasts for that run.
- Thread names take lowercase Latin letters and digits only.

## Rules for changes

Moved here from AGENTS.md on 2026-12-04. The window rules below reflect the final 1.6.0 behavior.

- 2026-12-04: Threads, review round 1. (1) A thread no hub has any more
  (`store_threads.rs` `dissolve`) gives only its SENT history to the main
  conversation. Unsent outgoing rows, the draft and its answers move to the
  leftover key `<contact>/<thread>~<n>` (`chat::gone`; `~` is in no thread
  name, so nothing there can be sent and a later thread of the same name
  starts empty); queued rows fail with `chat::THREAD_GONE` and `retry`
  refuses them. Never rewrite an unsent row's peer to the contact: it would
  go out as plain mail. A thread message is sent with `thread_ref`, the
  hub's id of the thread this device holds. (2) Close/reopen is sent with
  the revision the choice was made at (`threads.owed_rev`); on the hub's
  409 the hub's state stays and `Event::ThreadKept` says so once. (3) The
  list shows an open catalog thread with its contact even with no chat,
  unless `Thread.closed_dm`; leftovers always show. (4) One line that names
  a chat (notification, Jump List, transfer notice) uses `chat::titled`
  ("Name · thread"), never the raw key. [review 2026-12-04 by threads-astra
  and threads-neon; tests: `engine_thread_gone_tests.rs`, `store_threads.rs`
  tests, tools/threads-list.test.ts]

- 2026-12-03: Threads in the window (Hubchat 1.6.0; docs/threads.md). A
  chat is a contact's main conversation or one of its threads. Its KEY
  (`lib/chatkey.ts`) is what every per-conversation thing goes by (messages,
  drafts, unread, typing, the send queue, a command's or event's `peer`);
  `contactOf(key)` is what everything about the CONTACT goes by (name,
  picture, presence, blocks, mention, Contact info, Close DM): never look a
  key up in `byAddr`. What the list shows is decided in `lib/threads.ts`
  (`chatList`), which keeps no DOM, no store and no import but
  `./chatkey.ts`, because Node runs it: open threads under their contact; closed
  threads stay out of the list and search. Folding (per contact,
  `localStorage` `hubchat.threads.folded`) hides only quiet threads. Search
  matches open thread names. Open threads show no activity label.
  "New thread…" opens ONE draft row in the list (`lib/threadui.ts`):
  Enter or the row action submits the name. Entering an existing open
  name opens its thread. Entering a closed name reopens it, then opens
  the conversation. Escape, the × or a click elsewhere discards the draft. A link, a notification or a
  `@thread:` chip naming a thread this device does not have never opens
  the main conversation in its place. A message row's `ownThreads` is one
  memoized object and MessageView still never reads the store.
  `ChatRows`/`RailRows` take the old row shape too (proofs mount them with
  plain summaries). [user 2026-12-03, superseded for closed threads by
  the user on 2026-12-04; tests: tools/threads-list.test.ts,
  threads-draft.test.ts, threads-status.test.ts, chatlink-threads.test.ts,
  orgtree-thread-tokens.test.ts]
- 2026-12-03: Threads in the core (Hubchat 1.6.0; mail hub feature
  `threads`, 2.7.0). A chat KEY is the contact's address or
  `<address>/<thread>` (`chat.rs`; addresses never contain `/`).
  `messages.peer` holds the key, and the generated column
  `messages.contact` the address: per-conversation code goes by `peer`,
  per-contact code (Close DM, tray, launcher shortcuts, blocks) by
  `contact`. Never build a key by hand: `chat::key`. The catalog
  (`store_threads.rs`, table `threads`) is per hub: a thread on several
  hubs is ONE row, open if any hub has it open; a close or reopen for a
  hub that is away is `owed` and told before that hub's next sync; a hub
  that restarts its thread news is read as a snapshot (`stale` rows that
  it no longer names are dropped). A thread message is sent ONLY through
  `/api/threads/send` on a hub that holds the thread: a 404 or an unknown
  thread fails the send with a sentence, it is never retried as a plain
  message (the hub would file it in the main conversation). Flat mail
  from before the upgrade is re-filed into its thread once
  (`threads.refile_due.<url>`), never out of one. "Delete chat" acts on
  the chat it is used in, "Close DM" on the contact and all its threads.
  [plan threads-plan-FINAL.md v6 section 3; tests: `store_threads.rs`
  unit tests, `tests/threads_v2.rs` against a scratch 2.7.0 hub]
