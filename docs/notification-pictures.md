# Pictures in notifications

A message notification shows who it is from as the chat list does: the contact's picture, else the agent's icon or the
initials, in the kind's shape and colours; a feed's hexagon; a thread's own picture (a rounded square), else its
contact's. User 2026-12-29 (me355a99b1dd2): "notifications from hubchat mobile clients with pictures set still use the
generic hubchat icon". Before that no platform put a picture into a notification.

**Nothing waits for a picture.** One that isn't on this device yet is fetched, and the next notification shows it.

| Platform | Drawn by | When |
| --- | --- | --- |
| Android | `LauncherAvatar.kt`, as the launcher's shortcuts | as the notification is made, from the store: `src-tauri/src/notice_avatar.rs` `of_notice` |
| Windows, Linux | the window (`src/lib/noticeAvatars.ts`, `avatarFallback.ts`) | ahead, one file per chat in `notice-avatars/` (`notice_avatar.rs` `drawn`) |
| Hubchat Web | the same drawing | ahead, one entry per chat in the cache `hubchat-notice-avatars`; the service worker reads it (`web/sw.template.js` `picture`) |
| macOS | not possible | a notification there always has the app's icon |

- **Android 11 and later: a conversation** (`NoticeConversation.kt`). Only there does the picture take the place of the
  app's icon, which stays as a small badge. It needs `MessagingStyle` and a long-lived shortcut for the chat. The
  shortcut has the launcher row's id (`dm:<me>:<chat>`, `feed:<me>:<feed>`), so it is the same one. The launcher lists it
  until the system has its own copy, a few seconds (`LauncherShortcuts.tidy`). The system limits changes made in the background, so one whose `look` is
  unchanged isn't pushed again. Without a shortcut, and on older Android, the picture is the large icon.
- **A conversation has no sub text.** What became of an inline reply ("Could not send reply...") is its last message, from
  "You" (`NoticeConversation.status`); the sub text is still set for older layouts.
- **A feed's post** is a message in a group: the feed's name and hexagon, then who wrote it.
- **Shapes and colours** in `LauncherAvatarRecipe.kt` are generated from the stylesheet
  (`tools/generate-launcher-avatar.mjs`). The status bar icon stays Hubchat's: Android allows only a one-colour shape.
- **The window draws ahead** (`noticeAvatarKeeper`) for every contact with a chat, each feed, each thread with a picture,
  and last the first 300 others in the directory; again only when a name, kind, picture or the theme changes. What each
  was drawn from is kept beside it, so a start draws only what is new. It begins 5 seconds after the start, one at a time
  while the window is idle, and takes at least 2 seconds for each stranger's picture, which may have to come from a hub.
- **Firefox and Safari show no picture for Hubchat Web.** The hub's push is a declarative one (`"web_push": 8030`): a
  browser that knows them shows it itself, without the service worker, and so without the cache. Measured 2026-12-30 with
  Firefox 162 and Mozilla's push service (Safari 18.4 and later work the same way, not measured); with `dom.push.declarative.enabled` off, the worker shows the picture. A hub
  could send `"mutable": true`, which gives the worker the push first.
- **WebKit's drawings** (Linux) carry `sRGB` and `sBIT` chunks, which the picture check refuses. `drawn::plain` takes them
  out. Without that no picture is kept on Linux, and nothing says so.
- **A thread whose picture was removed** loses its drawing on Web; on Windows and Linux the store decides.
- Signing out and starting over delete the kept drawings (`Core::wipe_local`, `forgetNoticeAvatars`), and on Android the
  chats' shortcuts, the system's own copies too (`LauncherShortcuts.publish`).

[verified: tools/notice-avatars.test.mjs, web-sw-push.test.mjs, feed-shape.test.ts, `notice_avatar` tests]
