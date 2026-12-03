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
  `peer` of a command or an event, what `api.uiState` reports as on screen, Mark read, Re-fetch, the hub picker.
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

- Every open thread shows. A closed thread, or one no hub holds any more, shows only while it has unread mail or a
  waiting question, or is the chat on screen; it is marked **Closed**.
- Threads are ordered by newest activity (a thread without a message here: when it was made). Contacts are ordered by
  the newest activity in any of their chats.
- A contact with a thread row always has its own row, with "No messages yet" when its main conversation is empty.
- A thread the hubs list for a contact that is not in the chat list (never written to, or its DM was closed on this
  device) is not shown until that contact is opened or a search finds the thread. See "Limits".

### Folding

A contact with thread rows has a fold arrow on its row. Folding hides only the quiet threads: one with unread mail or
a waiting question, and the one on screen, stay. The folded arrow says how many it hides. The state is kept per
contact on this device (`localStorage`, key `hubchat.threads.folded`, a JSON list of addresses); a contact not in it
shows its threads. "New thread…" unfolds its contact.

### Search and filters

The search box matches a contact's name and address as before, and thread **names**: of every thread this device
knows, open and closed, with or without messages here, whatever its contact. Typed words match as the name they
would become ("Release notes" finds `release-notes`). A thread found shows under its contact though folded or closed.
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
- **Escape**, the row's **x**, or leaving the field while it is **empty** discards the draft. Leaving a field with
  text keeps it.
- The line under the field says the name the thread will get when that differs from what was typed, or that nothing
  of it can be kept. Names are lowercase letters and digits in groups joined by single hyphens, up to 64 characters.
- A name already taken with this contact makes nothing: the row offers **Open**, or **Reopen** for a closed thread.
  That is checked against the threads this device knows and again by the hub's own answer.
- A hub's refusal is shown under the field and the draft stays.
- The entry is off, with the reason, when the contact is on none of our hubs or none of the hubs that list it has
  threads.

### Close and reopen

"Close thread" and "Reopen thread" are in the thread row's menu, in the conversation header (desktop: a button and
the header's menu; Android: the menu sheet). Both act for both sides. A closed thread leaves the list once nothing in
it waits and it is not on screen. Its message box stays, under one line: "This thread is closed. Sending a message
reopens it." "Close DM" keeps its meaning: it hides the contact with its threads on this device.

### Inside a thread

The header shows the contact, then the thread's name with the thread mark, and the thread's status. Sending, replying,
Mark read, Re-fetch and the hub picker act on the thread. The thread row's menu has Open, Mark read (when unread),
Copy link, Re-fetch older messages and Close thread or Reopen thread.

Contact info is the contact's, from any of its chats. Its Files list holds the files of the main conversation and of
every thread, oldest first, a thread's file with the thread's name; "Show in chat" opens the message in its own chat.

### Status

| The other side reports | Label |
| --- | --- |
| it takes a new message in the thread | **Active** |
| it does not | **Inactive** |
| nothing (a person, an older Orgtree) | no label |
| it takes one and its agent is in a turn | **Active now** |
| it does not, and a turn still runs | **Inactive · active now** |
| the thread is closed, or no hub holds it | **Closed**, and no status |

The presence dot stays on the contact.

### Links and notifications

- `hubchat://chat?to=<address>&thread=<name>` names a thread (`chatLink(address, thread)`). The chat's key in `to` is
  read too, as a desktop notification's link carries it. A link without a thread is the main conversation.
- A link that names a thread this device does not have, or a name that is no thread name, never opens the main
  conversation in its place: the app says "That thread isn't on this device." and, on desktop, searches the list for
  the contact.
- Hubchat Web: a notification's address is `…#/chat/<address>/<thread>` for a thread (`navigateChat`).

### Thread references

`@thread:<org>/<contact address>/<name>` in a message is a chip (`src/lib/orgtreeRefs.ts`). When the message's
contact is an org whose address starts with `<org>.` and `<contact address>` is the reader's own address, the
reference is the reader's own thread with that org: Hubchat opens it, on every platform. If this device does not have
that thread the chip is muted and says so; nothing opens in its place. Any other `@thread:` reference is Orgtree's
chip, like the other kinds. The grammar's cases are in `tools/orgtree-thread-tokens.json`, written here by hand; they
are to be mirrored in Orgtree's own fixture, and that file then goes.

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

- `tools/threads-list.test.ts`: the list, folding, search (closed and message-less threads included), filters, counts.
- `tools/threads-draft.test.ts`: the draft row: Enter, the checkmark, Escape, the x, blur, duplicates, refusals.
- `tools/threads-status.test.ts`: the status wording.
- `tools/chatlink-threads.test.ts`: links and the Hubchat Web address.
- `tools/orgtree-thread-tokens.test.ts`: the `@thread:` grammar and the own-thread decision.
- `tools/forward.test.ts`: a forwarded message's header in a thread.

There is no mounted proof of the components yet.

## Limits

- The core lists no chat of a contact whose DM was closed on this device, but still lists its threads, and nothing
  says which contacts those are. So a thread known only from the hubs' list shows only under a contact that is in
  the chat list, on screen, or found by a search.
- Forward to does not offer threads as destinations.
- The browser mock (`src/lib/mock.ts`) seeds no threads: one made in it lasts for that run.
- Thread names take lowercase Latin letters and digits only.
