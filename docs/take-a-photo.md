# Take a photo (Hubchat Android + installed phone Hubchat Web)

Docket: `hubchat-android-take-a-photo-entry-in-the-attach`.

## Behaviour

- **Where the entry appears (`src/lib/photo.ts` `canTakePhoto`):**
  - Shown in the composer's paperclip attachments menu as **`Take a photo`** (reusing Material `camera` icon from `src/lib/icons.tsx`), placed directly next to `Attach files` (before `Sketch`).
  - Present in the **Android app** and in **Hubchat Web when installed on a phone** (`display-mode: standalone` or `fullscreen`, or iOS `navigator.standalone === true`, combined with `(pointer: coarse)` and a mobile user agent preferring `navigator.userAgentData.mobile`).
  - Absent on Windows/Linux/macOS desktop apps, desktop browser tabs, installed desktop PWAs (including touchscreens), tablets, and plain phone browser tabs.
- **Android capture (`PhotoCapture.kt`, `PhotoCapturePolicy.kt`, `MainActivity.kt`, `photo_capture.rs`, `android.rs`, `commands.rs`):**
  - Opens Android's system camera via `MediaStore.ACTION_IMAGE_CAPTURE` (rear camera by default; Hubchat has no camera UI of its own).
  - Stages the capture inside `cacheDir/camera/<uuid>/photo-YYYYMMDD-HHMMSS.jpg` (local time, ASCII digits) and exposes it to the camera app only through `FileProvider` (`${applicationId}.fileprovider`, `<cache-path name="camera" path="camera/" />`). Never writes to `MediaStore` or the user's gallery.
  - Requests `android.permission.CAMERA` on first use only when the merged manifest declares it (e.g., via `tauri-plugin-barcode-scanner`) and permission is not yet granted. If denied (or `SecurityException`), shows inline composer error `"Camera access is off. Allow it in Android settings to take photos."` without altering existing text, replies, or attachments.
  - Cancel (or empty 0-byte capture) deletes the staged temp directory immediately, attaches nothing, and shows no error. Stale directories older than 24 hours and empty crash stubs are swept on startup and before new captures.
- **Hubchat Web capture (`src/web/files.ts` `takePhotoFile`, `src/web/webApi.ts`):**
  - Triggers a hidden `<input type="file" accept="image/*" capture="environment">` synchronously inside the tap gesture; the browser owns camera permissions.
  - Copies the captured image into the core's private `picked/<uuid>/photo-YYYYMMDD-HHMMSS.jpg` staging folder (same cleanup as picked files, never saved to gallery). Cancel attaches nothing and shows no error.
- **Composer integration (`src/components/Composer.tsx`):**
  - Attached photos flow through `addFiles([source])` identically to picked pictures: thumbnail preview, hub size limits, `Sketch on it` pencil, and remove, preserving existing composer text, reply targets, question picks, and other attachments.
