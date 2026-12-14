# Copy mention and the left-click action in context menus

Every Hubchat menu on an addressable thing leads with what a left-click on it does, and offers **Copy mention**:
the exact text that mentions it (USER 2026-11-10). The old menu entry "Copy address" became "Copy mention"
(it already copied the mention); the icon buttons beside a shown address keep "Copy address".

Proof: `tools/proof-copy-mention.mjs` (jsdom, recording clipboard stub; checks C1-C13, controls CT1-CT4),
`tools/proof-copy-thread-mention.mjs` (Session 0 muted offscreen Electron, desktop + Android thread menus), and
`tools/mobile-link-long-press.test.mjs` (jsdom, mounted `<Android>`, `<Conversation>`, `<MessageView>`, `<CtxMenu>`, and `mobile.css` for web URLs, Orgtree chips, contact mentions, and file cards).

## Surfaces

| Surface | Platform | Left-click / tap | Menu |
| --- | --- | --- | --- |
| Chat list row, collapsed rail row | desktop | opens the chat | Open, Contact info, **Copy mention**, Close DM |
| Thread row in chat list | desktop | opens the thread | Open, Mark read (when unread), **Copy mention** (org-contact, non-leftover threads), Copy link (non-leftover), Re-fetch older messages, thread picture, Close/Reopen thread |
| Directory row, New chat row | desktop | opens the chat | Message, Contact info, **Copy mention** |
| Contact mention in a message | desktop | opens its chat (nothing when no hub lists it) | Open chat, Contact info, **Copy mention**; only **Copy mention** when no hub lists it |
| Orgtree chip in a message | desktop | opens the item in Orgtree when it can | Open <kind> in Orgtree (only when it can open), Open <org> in Orgtree (disabled when it cannot), **Copy mention** |
| Chat header, avatar or name | desktop | Contact info | Main chat: Contact info, **Copy mention**, Close DM. Thread: Contact info, **Copy mention** (org-contact, non-leftover threads), Copy link (non-leftover), New thread…, Re-fetch, thread picture, Close/Reopen thread, Close DM |
| Chat list row | Android | opens the chat | long-press sheet: Open, Contact info, **Copy mention**, Close DM (as the desktop row menu; the press does not also open the chat) |
| Thread row in chat list | Android | opens the thread | long-press sheet: Open, Mark read (when unread), **Copy mention** (org-contact, non-leftover threads), Copy link (non-leftover), Re-fetch older messages, thread picture, Close/Reopen thread |
| Conversation menu (⋮) | Android | | Main chat: Contact info, Send through…, **Copy mention**, Close DM. Thread: Contact info, Send through…, **Copy mention** (org-contact, non-leftover threads), Copy link (non-leftover), New thread…, thread picture, Close/Reopen thread, Mark read, Re-fetch, Close DM |
| Web URL in a message (`a.md-a`, incl. markdown image links) | Android | opens URL externally | long-press sheet: Open link, Copy link (same as desktop; lift click suppressed, no message selection or text selection) |
| File card in a message (`.att-file`, standalone or under `.att-media`) | Android | downloads / opens / retries | long-press sheet: shared attachment menu (Download / Retry / Open / Cancel / Remove file, omitting desktop Show in folder; lift click suppressed; inner buttons excluded; expired files with no actions open no menu) |
| Contact mention in a message (body & ForwardHeader) | Android | opens its chat | long-press sheet: Open chat, Contact info, **Copy mention** (only Copy mention when no hub lists it) |
| Orgtree chip in a message | Android | opens own thread, else a toast with its hint | long-press sheet: Open thread (when own `@thread:`), **Copy mention** |
| Message info preview | both | nothing | web URL: Open link, Copy link; file card: shared attachment menu; mention/chip: only **Copy mention** for the target |

Android Directory and New chat rows have no long-press menu; a phone contact's mention is also copied from the
conversation's ⋮ menu. There is no per-message sender name or avatar (chats are one-to-one).

## What is copied (no trailing space)

| Target | Copied |
| --- | --- |
| A contact of any kind (person, org, chat) | `@net:<full address>` (`mentionWireToken`), also for a mention written as `@maya` |
| An org-contact, non-leftover thread | `@thread:<org>/<own bare address>/<name>` (`threadMention`; on desktop prefers the authoritative slug from `local-orgs.json` — `remote.slug` for a remote org, else `slug` — falling back to `orgOfAddress(contact)` on Android, Web, and non-local desktops; validated by `parseOref`; person-to-person and leftover threads offer no **Copy mention**) |
| An Orgtree token chip | the token as written, e.g. `@ticket:alpha/fix-login` or the older `@item:alpha/fix-login` |
| A bare-name chip whose org is on this PC | `@agent:<org>/<name>` |
| A bare-name chip whose org is not on this PC | `@<name>` as written |

Orgs are mentioned as `@net:` too: Hubchat never sends `@org:`. The toast is "Mention copied".
