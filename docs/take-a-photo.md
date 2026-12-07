# Take a photo (Hubchat Android + installed phone Hubchat Web)

Docket: `hubchat-android-take-a-photo-entry-in-the-attach`.

## Behaviour

- **Where the entry appears (`src/lib/photo.ts` `canTakePhoto`):**
  - Shown in the composer's paperclip attachments menu as **`Take a photo`** (reusing Material `camera` icon from `src/lib/icons.tsx`), placed directly next to `Attach files` (before `New Sketch`).
  - Present in the **Android app** and in **Hubchat Web when installed on a phone** (`display-mode: standalone` or `fullscreen`, or iOS `navigator.standalone === true`, combined with `(pointer: coarse)` and a mobile user agent preferring `navigator.userAgentData.mobile`).
  - Absent on Windows/Linux/macOS desktop apps, desktop browser tabs, installed desktop PWAs (including touchscreens), tablets, and plain phone browser tabs.
- **Android capture (`CameraFileProvider.kt`, `PhotoCapture.kt`, `PhotoCapturePolicy.kt`, `MainActivity.kt`, `photo_capture.rs`, `android.rs`, `commands.rs`):**
  - Opens Android's system camera via `MediaStore.ACTION_IMAGE_CAPTURE` (rear camera by default; Hubchat has no camera UI of its own).
  - Stages the capture inside `cacheDir/camera/<uuid>/photo-YYYYMMDD-HHMMSS.jpg` (local time, ASCII digits) and exposes it only through the dedicated **`${applicationId}.camera`** FileProvider (`CameraFileProvider` + `res/xml/camera_paths.xml`, exposing only `<cache-path name="camera" path="camera/" />`). The legacy `${applicationId}.fileprovider` and `file_paths.xml` stay untouched; `.test` builds keep separate authorities. Never writes to `MediaStore` or the user's gallery.
  - Requests `android.permission.CAMERA` on first use only when the merged manifest declares it (e.g., via `tauri-plugin-barcode-scanner`) and permission is not yet granted. If denied (or `SecurityException`), shows inline composer error `"Camera access is off. Allow it in Android settings to take photos."` without altering existing text, replies, or attachments.
  - **Lifecycle & cleanup:** Cancel (or empty 0-byte capture) deletes the temp directory immediately, attaches nothing, and shows no error. On send, the capture transfers atomically from draft protection to in-flight send ownership (`hc_set_draft_captures(sources, sending)` / `PhotoCapturePolicy.CaptureTracker`), staying protected from stale sweeps across send preparation and retries (and staying protected in drafts on failure) until `Engine::admit_for` commits its own immutable copy in send staging or the send attempt relinquishes it. Right after `prepared.commit()`, `Host::release_staged_source` consumes the send ownership and immediately deletes `cacheDir/camera/<uuid>` unless another unsent draft or concurrent send still references it; outgoing previews read `staged_path` seamlessly.
- **Hubchat Web capture (`src/web/files.ts` `takePhotoFile` / `stageWebPhoto`, `src/web/webApi.ts`):**
  - Triggers a hidden `<input type="file" accept="image/*" capture="environment">` synchronously inside the tap gesture; the browser owns camera permissions.
  - Preserves the captured bytes verbatim with **no transcoding** and picks the filename extension from sniffed magic bytes (`photo-YYYYMMDD-HHMMSS.jpg`, `.png`, `.webp`, `.heic`, `.avif`, `.gif`, etc., falling back to MIME/name only when magic bytes are unrecognized). Stages into private `picked/<uuid>/...` storage (same cleanup as picked files, never saved to gallery). Cancel attaches nothing and shows no error.
- **Composer integration (`src/components/Composer.tsx`, `src/lib/store.ts`):**
  - Attached photos flow through `addFiles([source])` identically to picked pictures: thumbnail preview, hub size limits, `Sketch on it` pencil, and remove, preserving existing composer text, reply targets, question picks, and other attachments.
