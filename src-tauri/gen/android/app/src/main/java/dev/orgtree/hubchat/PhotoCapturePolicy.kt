package dev.orgtree.hubchat

import java.io.File
import java.util.Calendar
import java.util.Locale

/**
 * Pure policy for Android camera photo attachments: local-time naming,
 * dedicated camera FileProvider authority/URI parsing, on-demand CAMERA
 * permission gating, post-staging cleanup, and stale temp-file sweep.
 * Kept free of Android framework types so unit tests run directly on the JVM.
 */
object PhotoCapturePolicy {
  const val CAMERA_AUTHORITY_SUFFIX = ".camera"
  const val CAMERA_DIR_NAME = "camera"

  const val CAMERA_DENIED_ERROR =
    "Camera access is off. Allow it in Android settings to take photos."
  const val NO_CAMERA_ERROR = "No camera app is available on this device."
  const val NOT_READY_ERROR = "Hubchat must be open to take a photo."
  const val FAILED_ERROR = "Could not take a photo. Try again."

  /** Abandoned staged camera captures older than this are swept on startup and new captures. */
  const val STALE_MAX_AGE_MS = 24L * 60L * 60L * 1000L

  private val SAFE_DIR = Regex("^[A-Za-z0-9_-]+$")

  /** Dedicated camera-only FileProvider authority (separate for release and .test builds). */
  fun cameraAuthority(packageName: String): String = packageName + CAMERA_AUTHORITY_SUFFIX

  /**
   * Parse the per-capture `<uuid>` folder name from a URI minted by this package's
   * dedicated camera FileProvider (`content://<pkg>.camera/camera/<dir>/<file>`).
   * Returns null for legacy `.fileprovider`, other packages, non-camera paths, or traversal.
   */
  fun parseCameraCaptureDirName(uri: String, packageName: String): String? {
    val prefix = "content://" + cameraAuthority(packageName) + "/" + CAMERA_DIR_NAME + "/"
    if (!uri.startsWith(prefix)) return null
    val rest = uri.substring(prefix.length)
    val slash = rest.indexOf('/')
    if (slash <= 0 || slash >= rest.length - 1) return null
    val dir = rest.substring(0, slash)
    val file = rest.substring(slash + 1)
    if (!SAFE_DIR.matches(dir)) return null
    if (file.contains('/') || file.contains('\\') || file == "." || file == "..") return null
    return dir
  }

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
   * Delete one capture directory under `cameraRoot` once send staging owns its copy.
   * Never deletes a directory listed in `protectedDirs` (in-flight camera or unsent draft).
   * Returns true if the directory existed and was removed.
   */
  fun releaseCaptureDir(
    cameraRoot: File,
    dirName: String,
    protectedDirs: Set<String> = emptySet(),
  ): Boolean {
    if (!SAFE_DIR.matches(dirName) || dirName in protectedDirs) return false
    val target = File(cameraRoot, dirName)
    if (!target.exists()) return false
    return try {
      val rootCanon = cameraRoot.canonicalFile
      val targetCanon = target.canonicalFile
      if (targetCanon.parentFile != rootCanon) return false
      targetCanon.deleteRecursively()
    } catch (_: Exception) {
      false
    }
  }

  /**
   * Remove abandoned directories under `cameraRoot`: empty/zero-byte crash stubs immediately,
   * and non-empty directories older than `maxAgeMs`. Never touches any dir in `protectedDirs`
   * (in-flight camera capture or captures still referenced by an unsent draft).
   */
  fun sweepStale(
    cameraRoot: File,
    nowMs: Long,
    protectedDirs: Set<String> = emptySet(),
    maxAgeMs: Long = STALE_MAX_AGE_MS,
  ) {
    val children = cameraRoot.listFiles() ?: return
    for (entry in children) {
      if (entry.name in protectedDirs) continue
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
