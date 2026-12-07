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

  /**
   * Pure ownership tracker for camera cache directories across unsent drafts,
   * in-flight sends (from send start until `Engine::admit_for` commits staging),
   * and an active camera launch. Kept free of Android framework types so JVM
   * unit tests run the exact protection, sweep, and post-commit release state machine.
   */
  class CaptureTracker {
    private val draftDirs = LinkedHashSet<String>()
    private val sendingCounts = LinkedHashMap<String, Int>()
    private val deferredReleaseDirs = LinkedHashSet<String>()
    private var pendingDir: String? = null

    fun setPending(dirName: String?) {
      pendingDir = if (dirName != null && SAFE_DIR.matches(dirName)) dirName else null
    }

    fun addDraft(dirName: String) {
      if (SAFE_DIR.matches(dirName)) {
        draftDirs.add(dirName)
        deferredReleaseDirs.remove(dirName)
      }
    }

    /** Replace unsent-draft and in-flight-send sets atomically. Returns dirs ready for deferred release. */
    fun sync(drafts: Iterable<String>, sending: Iterable<String>): List<String> {
      draftDirs.clear()
      for (d in drafts) {
        if (SAFE_DIR.matches(d)) {
          draftDirs.add(d)
          deferredReleaseDirs.remove(d)
        }
      }
      sendingCounts.clear()
      for (d in sending) {
        if (SAFE_DIR.matches(d)) {
          sendingCounts[d] = (sendingCounts[d] ?: 0) + 1
        }
      }
      val toRelease = ArrayList<String>()
      val it = deferredReleaseDirs.iterator()
      while (it.hasNext()) {
        val d = it.next()
        if (d !in draftDirs && d !in sendingCounts && d != pendingDir) {
          toRelease.add(d)
          it.remove()
        }
      }
      return toRelease
    }

    /** All directories currently protected from stale-cache sweep (drafts + in-flight sends + active capture). */
    fun protectedDirs(): Set<String> {
      val out = HashSet<String>(draftDirs.size + sendingCounts.size + 1)
      out.addAll(draftDirs)
      out.addAll(sendingCounts.keys)
      pendingDir?.let { out.add(it) }
      return out
    }

    /**
     * Consume one in-flight send ownership when `Engine::admit_for` has committed staging,
     * and return the remaining protected directories to pass to `releaseCaptureDir`.
     */
    fun onStagedRelease(dirName: String): Set<String> {
      val count = sendingCounts[dirName] ?: 0
      if (count <= 1) sendingCounts.remove(dirName) else sendingCounts[dirName] = count - 1
      if (dirName !in draftDirs && dirName in sendingCounts) {
        deferredReleaseDirs.add(dirName)
      } else if (dirName !in draftDirs && dirName != pendingDir) {
        deferredReleaseDirs.remove(dirName)
      }
      return protectedDirs()
    }

    fun snapshotDraftDirs(): ArrayList<String> = ArrayList(draftDirs)

    fun snapshotSendingDirs(): ArrayList<String> {
      val out = ArrayList<String>()
      for ((dir, count) in sendingCounts) {
        repeat(count) { out.add(dir) }
      }
      return out
    }

    fun restore(savedDrafts: Collection<String>?, savedSending: Collection<String>?) {
      if (!savedDrafts.isNullOrEmpty()) {
        for (d in savedDrafts) if (SAFE_DIR.matches(d)) draftDirs.add(d)
      }
      if (!savedSending.isNullOrEmpty()) {
        for (d in savedSending) if (SAFE_DIR.matches(d)) sendingCounts[d] = (sendingCounts[d] ?: 0) + 1
      }
    }
  }
}
