# Voice notes

In a main chat or named thread, hold the waveform and release to preview.
A tap records until Stop. On desktop use Alt+R, Space on Stop, Tab to move
between controls, the arrow keys to seek and Escape to cancel. Play, discard
or explicitly send the recording. The waveform is a decorative seek bar.
A voice note never uses keyboard dictation, sends text or answers a question.

## Lifetime and transport

- One VoiceNote per peer and thread identity. Leaving the conversation ends
  a recording under way; it and an unsent preview wait there (`unsent`, in
  memory only) until sent, discarded, signed out or the app ends. A send
  under way goes on. Hidden documents stop hands-free
  recording and cancel an active press. A delayed microphone grant after
  cancellation immediately releases its tracks. Never send on release,
  interruption, timeout or page hide.
- The stable parent captures the pointer while its children change. A press
  of at least 300 ms stops on release. A compatibility click can land on
  Stop or Send after touch release. Consume it until the next pointer down
  and keep keyboard clicks available.
- Prefer MP4 audio, then Opus in WebM or Ogg. Require recording and playback
  support and check the finished container header. Keep the smaller of the
  selected hub's byte limit and the existing 64 MiB pasted-file budget.
  Request chunks every 500 ms, stop near the ceiling and reject excess
  bytes. Check the route limit again at Send.
- Explicit send stages the previewed bytes through savePasted and calls
  hc_send with the original thread identity, one attachment and an empty
  body. It bypasses text draft cleanup. A local queue failure keeps the
  preview and reuses the message ID and staged file. Normal outbox retry
  applies after queueing. The ordinary attachment cache policy applies
  once staging starts. In the native app, discarding after a failed send
  removes the preview but can leave a staged copy in the pasted-file cache
  until its sweep after seven days. Discard before Send stages nothing.
  No transcription, extra upload or new wire fields.
- Voice filenames select the compact player. Other WebM attachments
  remain video. Incoming files use the usual hcmedia range and size limits,
  browser decoder, offscreen cleanup and Download row. Never autoplay.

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
