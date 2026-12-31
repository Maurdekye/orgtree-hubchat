# Voice notes

In a main chat, a named thread or a feed, hold the waveform and release to preview.
A tap records until Stop. On desktop use Alt+R, Space on Stop, Tab to move
between controls, the arrow keys to seek and Escape to cancel. Play, discard
or explicitly send the recording. The waveform is a decorative seek bar.
A voice note never uses keyboard dictation or sends text.

- While the message box has text, the button is hidden and Alt+R does nothing
  (user 2026-12-23 m962149d94626). Attached files don't hide it. A recording
  or preview already there stays.
- It carries what the message box answers when Send is pressed: one or several
  replies and the options picked, which are then cleared (user 2026-12-23
  m5616ad18fda5). A failed send keeps them. The text, files and question in
  the box stay.
- A voice note in reply to a question card answers it, as text does. Any other
  file without text still skips it. Both sides tell by the file's name
  (`isVoiceNote`, `is_voice_note`). Hubchat 1.10.0 and older show such a card
  as skipped.

## In a feed

(user 2026-12-25 mc7e6d8474323)

- The same control. The recording is a post with one file and no text, through `api.feedSend`, and answers the post
  being replied to. The core keeps a post under its id once, so Send after a refusal is the same post. Once kept, it
  shows in the feed as waiting or not sent, with Retry, as any post does.
- The size limit is the feed's own hub's, for its other files too (a feed's key holds a `/`, but it is no thread).
- "Everyone on ... can open files you post here" shows from the start of a recording until it is sent or discarded; in a
  hold, from letting go. Shown earlier on Android, it moves under the finger, and the long press that selects it ends the hold.
  The row's own text can't be selected for the same reason (`.voice.active`): the button's left half is over the time.
- The feed's row and a quote of a post that isn't loaded call a voice note without text "Voice note", as a chat
  does (`post_line` in store_feeds.rs). The notification says "New post". No microphone where the feed takes no posts.
- Tests: tools/voice-feed.test.mjs.

## In a message

(user 2026-12-31 mb4a23d9c2440)

- Only the play button, the waveform and the times: no file card. Download, Open and Show in folder are in the menu of
  the whole player: right-click, or a long press on Android, where the sheet also has Reply, Forward and Select, as a
  picture's. A finished download says "Voice note saved".
- `VoiceState.tsx`: a line under the player for a transfer that failed or was stopped (Retry, Remove file) or found the file gone from the hub, and for a
  running one after 0.7 s (progress, Cancel).
- The file card is back when it can't be played: an unknown format, an unreadable or too large file, or one that is no
  longer on the hub. Other sound files always have their card, and so has every voice note in Contact info's file list.
- Where only a line fits, it is "Voice note", never its file name: quotes, the chat list, forwarding and notifications
  (`VOICE_NOTE` in lib/media.ts, `voice_note_alone` in hubchat-core media.rs).
- Hubchat Web has no hcmedia: a voice note up to 20 MB is read whole, as a picture is (`shown_max` in
  crates/hubchat-web/src/files.rs), and played from memory. Download there saves it in one step.
- Tests: tools/voice-only.test.mjs, tools/voice-only-web.test.mjs.

## Lifetime and transport

- One VoiceNote per peer and thread identity. Leaving the conversation ends
  a recording under way; it and an unsent preview wait there (`unsent`, in
  memory only) until sent, discarded, signed out or the app ends. A send
  under way goes on. Hidden documents stop hands-free
  recording and cancel an active press. A delayed microphone grant after
  cancellation immediately releases its tracks. Never send on release,
  interruption, timeout or page hide.
- The stable parent captures the pointer while its children change. A press
  of at least 300 ms stops on release. Released before the microphone is
  open, it records nothing. It says so ("Microphone wasn't ready") unless the
  user was being asked for access, as Android does at the first recording
  (`watchAsked`: the Android app asks the system before it opens the
  microphone, `hc_microphone_allowed`, as its page often has no focus to lose
  to the question). A tap records once it is open; but in the Android app the
  question hides the page, which ends the wait: the button is ready again. A
  press taken away by the question still waits for the answer (`interrupted`):
  refused access says where to allow it.
  Test: tools/voice-first.test.mjs.
- A compatibility click can land on
  Stop or Send after touch release. Consume it until the next pointer down
  and keep keyboard clicks available.
- Prefer MP4 audio, then Opus in WebM or Ogg. Require recording and playback
  support and check the finished container header. Keep the smaller of the
  selected hub's byte limit and the existing 64 MiB pasted-file budget.
  Request chunks every 500 ms, stop near the ceiling and reject excess
  bytes. Check the route limit again at Send.
- Explicit send stages the previewed bytes through savePasted and calls
  hc_send with the original thread identity, one attachment, an empty
  body, and the replies and picks. It bypasses text draft cleanup. A local queue failure keeps the
  preview and reuses the message ID and staged file. Normal outbox retry
  applies after queueing. The ordinary attachment cache policy applies
  once staging starts. In the native app, discarding after a failed send
  removes the preview but can leave a staged copy in the pasted-file cache
  until its sweep after seven days. Discard before Send stages nothing.
  No transcription, extra upload or new wire fields.
- Voice filenames select the compact player. Other WebM attachments
  remain video. Incoming files use the usual hcmedia range and size limits,
  browser decoder and offscreen cleanup. Never autoplay.

## Platform checks

On macOS Tauri merges src-tauri/Info.plist into the app. The release smoke
checks the microphone purpose in the DMG and updater app. Check the actual
permission dialog on a clean macOS profile before release.
Web requires a secure context and microphone permission for the page itself.
Android delegates permission to wry, which requests RECORD_AUDIO and
MODIFY_AUDIO_SETTINGS. Windows uses WebView2 permissions. Linux enables
WebKitGTK media streams in the main view and asks before granting the
packaged page an audio-only request. Missing support or refusal leaves
the composer available. Before release check these prompts on each device,
including backgrounding, denial, retry, device interruption and playback
of each supported container from another device.

## Disposable browser fixture

Bundle tools/voice-entry.tsx and its CSS into an isolated local page with
a root div. Open with the query ?fake-microphone in muted Chromium with
--use-fake-device-for-media-stream and --use-fake-ui-for-media-stream on
an isolated desktop. Deny clipboard permissions, mute media elements and
block network access. Use a 320-pixel viewport. Run verifyVoice from
tools/voice-checks.mjs with the CDP command and page evaluation callbacks,
an assertion callback taking a label and page expression, a screenshot
callback and a local save callback taking the clip name and byte array.
Repeat with MP4 recording support disabled to cover WebM. The mock boundary
is the renderer API. Verify the saved clip separately against disposable
Mail hub and Orgtree fixtures on both routes, including a repeated message
ID, file name and byte equality at the receiving harness.
