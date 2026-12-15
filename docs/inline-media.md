# Inline video and audio play in the chat

User requests 2026-10-30: "i think an inline video player for hubchat would
be nice as well" (after Orgtree's inline-video fix), then "Yes, add audio".
Hubchat 1.2.7 plays them as Orgtree's media card does after its 4.5.3 fix
(renderer `canvas/media.tsx`): same formats, ceiling, notes and behaviour, by
the symmetry rule. The Orgtree coordinator settled the choices below the same
day.

## What you see

- **Video** (MP4, WebM): its player opens on render, showing its first frame,
  paused, while its card is on screen. Only its own controls play it. Its
  fullscreen button fills the screen; Escape (desktop) or Back (Android)
  leaves, and Escape does nothing else: the chat, a prepared reply or an open
  panel stay.
- **Audio** (MP3, WAV, Ogg, M4A, AAC, FLAC): its player is shown on render, like
  a video's (user 2026-11-10; this replaces the **Play audio** button), with its
  native control row, paused. Only its own controls play it.
- Scrolled away while paused/ended, hidden, switched to another chat, or
  trimmed far away (`TRIM_AT` -> `TRIM_KEEP`), a player lets go of its file and
  comes back paused (never autoplaying). While actively playing, scrolling or
  pushing a player off screen keeps it mounted and playing until paused, ended,
  hidden, or unmounted.
- The file row stays below the player: Download, Open, Show in folder and
  progress, as for any file.
- Past 256 MiB, a format this device can't play, or a file that won't play:
  no player, the file row, and Orgtree's note ("Playback is limited to 256
  MiB. Download this file to open it.", "This format is not supported here.
  Download the file to open it in another app.", "Preview unavailable.
  Download the file to open it in another app.").

## How the bytes get there

A player never waits for a download. Its source is
`http://hcmedia.localhost/<message id>%2F<local id>` (`api.mediaUrl`, Tauri's
`convertFileSrc`), a scheme only the main window's page may use
(`src-tauri/src/media.rs`). Each request is one range, answered a 1 MiB piece
at a time (206), as Tauri's own asset protocol answers video:

- the sources are an image preview's, in its order, without its saved copy:
  the original this device sent, then a finished download, then the hub
  (`Engine::media_range`, `crates/hubchat-core/src/engine_media.rs`);
- from the hub it is a `Range` request on `GET /api/attachments/{id}`, kept in
  memory (`HubClient::get_range`, `crates/hubchat-core/src/media.rs`); the hub
  serves ranges from its file and changes nothing;
- nothing is saved and the attachment's download state is untouched; a hub
  that no longer has the file marks it expired, as for a preview.

`preload="metadata"` reads only the start of the file (and its index at the
end if it isn't faststart) before Play.

### Android in-process `hcmedia` stream (`MediaWebViewClient.kt`, `MediaStream.kt`, `src-tauri/src/android_media.rs`)

Android WebView's `AndroidStreamReaderURLLoader` (`chromium/src@479142918b08fa4bf6b7dc65948bc27296d6abd3`,
`components/embedder_support/android/util/android_stream_reader_url_loader.cc` and `input_stream_reader.cc`)
unconditionally runs `InputStreamReader::Seek(byte_range_)` on any non-null `InputStream` returned from
`shouldInterceptRequest`: it calls `available()` to validate `HttpByteRange::ComputeBounds(size)` and
loops `skip()` to `first_byte_position`. Through wry's `ByteArrayInputStream` wrapper, returning a
pre-sliced 1 MiB `206` body caused every request with `start > 0` (the second chunk and any seek) to fail
`ComputeBounds` or skip past the slice, freezing playback once chunk 0 drained.

Instead of opening a loopback port, Android keeps `hcmedia` in-process:

- `MediaWebViewClient` wraps wry's `RustWebViewClient` (installed from `MainActivity.onWebViewCreate`,
  delegating every other override verbatim; verified by `tools/check-media-client.mjs`).
- For `http(s)://hcmedia.localhost/<msg>%2F<local>`, it resolves metadata locally via `Engine::media_meta`
  (zero hub network I/O on the interceptor thread) and returns a `WebResourceResponse` backed by
  `HcMediaInputStream` (`MediaStream.kt`): `available()` reports full file size before `Seek` (so Chromium
  computes exact `Content-Length` and `head.content_length`), `skip(n)` advances only the offset, `read()`
  lazily pulls bounded 1 MiB chunks via `Engine::media_range_with_cancel` over JNI and stops at the range's
  `endExclusive`, and `close()` cancels any in-flight hub read immediately. Error responses (`403`/`404`/
  `410`/`416`/`503`) and `HEAD` return a `null` stream so Chromium skips `Seek` and delivers the exact HTTP
  status and headers.
- Desktop shells keep the Tauri `hcmedia` asynchronous URI scheme protocol (`src-tauri/src/media.rs`)
  unchanged.

## Linux AppImage: its own GStreamer

WebKitGTK plays video and audio through GStreamer. The AppImage bundles
GStreamer's core libraries from the Ubuntu 22.04 build machine. Up to 1.4.5
it bundled no plugins, so the core searched Debian's plugin folder
(`/usr/lib/x86_64-linux-gnu/gstreamer-1.0`). On Fedora, Arch, openSUSE and
other distros that use `/usr/lib64` it found nothing, and every video showed
"This format is not supported here". The .deb uses the system's GStreamer and
was never affected.

Since 1.5.0 (docket hubchat-linux-appimage-inline-video-audio-doesn-t, user
2026-11-29 "A"):

- `bundle.linux.appimage.bundleMediaFramework` copies every plugin installed
  on the build machine into `usr/lib/gstreamer-1.0`, plus the scanner. The
  build installs base, good, gl and libav (FFmpeg: H.264, AAC).
  linuxdeploy's AppRun hook points GStreamer at them.
- `src-tauri/src/linux_gstreamer.rs` (start of `main`) makes that hold even
  without the hook or after a user's own `GST_PLUGIN_PATH`. When this process
  runs from its own AppImage and the plugins folder is there, it sets
  `GST_PLUGIN_SYSTEM_PATH_1_0`, `GST_PLUGIN_PATH_1_0`, the scanner, and
  `GST_REGISTRY_REUSE_PLUGIN_SCANNER=no`. It also gives the bundled GStreamer
  its own registry,
  `$XDG_CACHE_HOME/dev.orgtree.hubchat/gstreamer-1.0/registry-<arch>.bin`:
  the default one is shared with the system's GStreamer, which may be another
  version. A plugin built for another GStreamer version is never loaded.
- External programs Hubchat opens (Open, browsers) get those variables
  removed again (`strip_external`, called from
  `linux_gamescope::restore_external_env_from`), so a system video player
  uses the system's GStreamer.
- Formats the bundled plugins can't play still get the "not supported here"
  note. The AppImage grows by the plugins and FFmpeg's libraries; each build
  log prints the size. Licences: `docs/linux-appimage-third-party.md`,
  shipped in the AppImage.
- Check: `.github/ci/linux/appimage-media.sh` runs in every Linux build. It
  prepares on the build host and checks there and in a `fedora:latest`
  container that has its own GStreamer installed. The bundled plugins must be
  present, the registry must list only bundled plugins, and silent synthetic
  H.264+AAC (.mp4) and VP9+Opus (.webm) clips must decode, by explicit
  decoders and by `playbin`, into `fakesink`. It fails on the 1.4.5 AppImage.

## Fullscreen

- **Desktop**: WebView2 asks no permission for fullscreen (Orgtree's maximize
  bug was its Electron permission handler), and Tauri turns a fullscreen
  element into a fullscreen window. `src/lib/media.ts` registers, before any
  component, the Escape handler that leaves a fullscreen player and stops the
  key there; a key that follows the WebView's own exit within 300 ms is held
  back too. On Windows, `src-tauri/src/fullscreen_restore.rs` hooks WebView2's
  `ContainsFullScreenElementChanged` (plus `on_window_event` and tray
  `hide`/`show`) to capture the window's exact physical outer rect, properly
  sized `WINDOWPLACEMENT`, maximized state, monitor, and DPI before `tao`
  mutates the window, and restores that exact state on exit (Esc, embed exit,
  or close-to-tray), working around `tao 0.37.1`'s `WINDOWPLACEMENT::default()`
  (`length = 0`) and `SetWindowPlacement` resets on snapped/maximized/multi-DPI
  windows. Hubchat Android (`VideoFullscreen.kt` overlay) and Hubchat Web (no
  inline video player) do not share this path.
- **Android**: wry's chrome client refuses a page's fullscreen (its
  `onShowCustomView` hides the view at once). `FullscreenChromeClient`
  (`src-tauri/gen/android/.../VideoFullscreen.kt`) hosts Chromium's custom view
  inside an app-owned black focusable `FrameLayout` over the activity (never
  mutating Chromium's `FullScreenView` background directly), pads for display
  cutouts under edge-to-edge, hides system bars until the page leaves, Back is
  pressed, or the Activity stops/destroys (`DefaultLifecycleObserver`), restores
  WebView focus on exit, and keeps `--hc-safe-*` CSS fallbacks synced with live
  `systemBars() | displayCutout()` insets (because Chromium's
  `DisplayCutoutHostImpl::DidExitFullscreen()` clears `current_rfh_` and zeroes
  `env(safe-area-inset-*)` until the next main-frame navigation,
  `content/browser/display_cutout/display_cutout_host_impl.cc:39-41,99-110`). It
  forwards every other call wry's client
  overrides to that client by delegation, so the file chooser (the
  recovery-file import uses it) and permission prompts work as before.
  MainActivity installs it once wry has set its client (posted from
  `onWebViewCreate`). `tools/check-fullscreen-client.mjs` checks the forwarding
  against the wry that `Cargo.lock` pins: re-run it when wry changes.
- `AttMedia` (`src/components/AttMedia.tsx`, `src/lib/attMediaLifecycle.ts`)
  checks both `fullscreenElement` and `webkitFullscreenElement` dynamically,
  keeps actively playing embeds alive when scrolled or pushed off screen until
  paused/ended, debounces transient off-screen `!inView` transitions (250 ms)
  so fullscreen viewport/insets shifts never strip `src`, keeps `document.hidden`
  and unmount release immediate, clears stale editable/composer focus on media
  control taps (without mid-press layout shift while a soft keyboard is open),
  and exits fullscreen cleanly before hiding on media error.
- On Android a player's controls and `.att-media` card start no swipe-to-reply,
  selection toggle, or long-press; `MainActivity.followKeyboard` syncs
  `dataset.hcIme` and blurs `.composer textarea` on IME dismissal, and
  `KeyboardImages.wrap` skips `InputType.TYPE_NULL` non-text connections.

## Proof

- `cargo test -p hubchat-core media`: formats, ranges and pieces, the URL,
  refusal statuses, the hub's answers (a range, more than asked, a 200, a 416,
  a refusal), and the engine's sources (the sent original, a finished
  download, the hub without a download or saved file, expiry).
- `tools/proof-inline-media.mjs [repo]` (Electron, Session 0, muted): the
  mounted app on the desktop and Android layouts with silent synthetic media
  made by ffmpeg. A stand-in answers each range as the hub does (a 206 to the
  end, streamed as the player reads it) and counts what was read. Views:
  desktop video (first frame paused, only the start of the file read, a click
  plays, fullscreen, Escape), desktop stop (scroll, hidden, chat change),
  desktop audio, desktop limits, Android video and audio.
  `HUBCHAT_PROOF_PHASE=red` expects exactly the checks the source before the
  players fails. Electron's own custom protocol takes a short 206 for the end
  of the file (a seek there fails to decode), so the stand-in doesn't cut
  pieces: the shell's 1 MiB pieces are proven where they run, by the tests
  above and the e2e below.
- `tools/e2e-media.mjs`: the real desktop test build (WebView2 and hcmedia)
  against a scratch hub: the first frame from the hub in bounded ranges
  without a download, a click plays continuously across the >1 MiB chunk
  boundary without freezing, a fullscreen window, Escape with Contact info as
  the canary, and a seek near the end playing to the end (the last piece
  fetched, nothing failing).
- Android unit & static checks: `MediaStreamTest` (`./gradlew :app:testDebugUnitTest`),
  `tools/check-media-client.mjs`, `tools/check-fullscreen-client.mjs`,
  `tools/att-media-lifecycle.test.ts`, and `cargo test -p hubchat-core media` /
  `cargo test -p hubchat --lib android_media`.
- `tools/proof-att-meta-wrap.mjs` (Electron, Session 0, muted): verifies
  narrow media file cards (e.g. desktop with Contact info open, before and
  after fullscreen Escape) stack the text below the icon/action via
  `@container (max-width: 200px)` on `.att-media` and truncate `.att-s` on one
  line with a full `title` tooltip instead of wrapping character-by-character,
  while wider cards keep their horizontal row and word-boundary wrapping.
