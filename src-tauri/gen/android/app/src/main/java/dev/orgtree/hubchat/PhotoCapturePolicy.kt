package dev.orgtree.hubchat

import java.io.File
import java.util.Calendar
import java.util.Locale

/**
 * Pure policy for Android camera photo attachments: local-time naming,
 * on-demand CAMERA permission gating, exact error copy, and stale temp-file sweep.
 * Kept free of Android framework types so unit tests run directly on the JVM.
 */
object PhotoCapturePolicy {
  const val CAMERA_DENIED_ERROR =
    "Camera access is off. Allow it in Android settings to take photos."
  const val NO_CAMERA_ERROR = "No camera app is available on this device."
  const val NOT_READY_ERROR = "Hubchat must be open to take a photo."
  const val FAILED_ERROR = "Could not take a photo. Try again."

  /** Abandoned staged camera captures older than this are swept on startup and new captures. */
  const val STALE_MAX_AGE_MS = 24L * 60L * 60L * 1000L

  /** photo-YYYYMMDD-HHMMSS.jpg in local time, always ASCII digits. */
  fun photoFileName(cal: Calendar = Calendar.getInstance()): String = String.format(
    Locale.US,
    "photo-%04d%02d%02d-%02d%02d%02d.jpg",
    cal.get(Calendar.YEAR),
    cal.get(Calendar.MONTH) + 1,
    cal.get(Calendar.DAY_OF_MONTH),
    cal.get(Calendar.HOUR_OF_DAY),
    cal.get(Calendar.MINUTE),
    cal.get(Calendar.SECOND),
  )

  /**
   * On Android M+, MediaStore.ACTION_IMAGE_CAPTURE throws SecurityException if the app's
   * merged manifest declares android.permission.CAMERA (from barcode-scanner) and the user
   * has not granted it. Request on first use only when the platform needs it.
   */
  fun needsCameraPermission(manifestDeclaresCamera: Boolean, alreadyGranted: Boolean): Boolean =
    manifestDeclaresCamera && !alreadyGranted

  /**
   * Remove abandoned directories under `cameraRoot`: empty/zero-byte crash stubs immediately,
   * and non-empty directories older than `maxAgeMs`. Never touches `activeDirName`.
   */
  fun sweepStale(
    cameraRoot: File,
    nowMs: Long,
    activeDirName: String? = null,
    maxAgeMs: Long = STALE_MAX_AGE_MS,
  ) {
    val children = cameraRoot.listFiles() ?: return
    for (entry in children) {
      if (activeDirName != null && entry.name == activeDirName) continue
      if (!entry.isDirectory) {
        val age = nowMs - entry.lastModified()
        if (entry.length() <= 0L || age >= maxAgeMs) entry.delete()
        continue
      }
      val files = entry.listFiles().orEmpty()
      val nonEmpty = files.filter { it.isFile && it.length() > 0L }
      if (nonEmpty.isEmpty()) {
        entry.deleteRecursively()
        continue
      }
      val newest = nonEmpty.maxOf { it.lastModified() }
      if (nowMs - newest >= maxAgeMs) {
        entry.deleteRecursively()
      }
    }
  }
}
