package dev.orgtree.hubchat

import android.Manifest
import android.app.Activity
import android.content.ActivityNotFoundException
import android.content.ClipData
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.provider.MediaStore
import androidx.core.content.ContextCompat
import androidx.core.content.FileProvider
import java.io.File
import java.util.UUID

/**
 * Launches Android's system camera (rear camera by default) via MediaStore.ACTION_IMAGE_CAPTURE,
 * writing only into Hubchat's private cache (shared to the camera app via the dedicated
 * ${applicationId}.camera FileProvider, never saved to the user's gallery) and returning the
 * content:// URI to Rust. Cleans up immediately once send staging owns its copy, while preserving
 * any capture still referenced by an unsent draft.
 */
object PhotoCapture {
  private const val STATE_REQ = "hc_photo_req"
  private const val STATE_FILE = "hc_photo_file"
  private const val STATE_URI = "hc_photo_uri"
  private const val STATE_DRAFT_DIRS = "hc_photo_draft_dirs"

  private data class Pending(
    val requestId: String,
    val file: File? = null,
    val uri: String? = null,
  )

  private val lock = Any()
  private var pending: Pending? = null
  private val draftDirs = LinkedHashSet<String>()

  private fun protectedDirsLocked(): Set<String> {
    val out = HashSet<String>(draftDirs.size + 1)
    out.addAll(draftDirs)
    pending?.file?.parentFile?.name?.let { out.add(it) }
    return out
  }

  /** Called from Rust (JNI background thread): dispatch camera flow on MainActivity's UI thread. */
  fun start(requestId: String): String {
    val activity = MainActivity.currentActivity()
    if (activity == null || activity.isFinishing || activity.isDestroyed) {
      return PhotoCapturePolicy.NOT_READY_ERROR
    }
    activity.runOnUiThread { beginOnMain(activity, requestId) }
    return ""
  }

  /** Update the set of camera captures currently referenced by any unsent composer draft. */
  fun setDraftCaptures(context: Context, urisJoined: String) {
    val pkg = context.packageName
    val next = LinkedHashSet<String>()
    if (urisJoined.isNotEmpty()) {
      for (line in urisJoined.split('\n')) {
        val dir = PhotoCapturePolicy.parseCameraCaptureDirName(line.trim(), pkg)
        if (dir != null) next.add(dir)
      }
    }
    synchronized(lock) {
      draftDirs.clear()
      draftDirs.addAll(next)
    }
  }

  /**
   * Called from Rust immediately after `Engine::admit_for` commits its own staged copy.
   * Deletes `cacheDir/camera/<uuid>` right away unless an unsent draft or active capture
   * still references it.
   */
  fun releaseCapture(context: Context, uri: String) {
    val dirName = PhotoCapturePolicy.parseCameraCaptureDirName(uri, context.packageName) ?: return
    val protectedDirs = synchronized(lock) { protectedDirsLocked() }
    PhotoCapturePolicy.releaseCaptureDir(
      File(context.applicationContext.cacheDir, PhotoCapturePolicy.CAMERA_DIR_NAME),
      dirName,
      protectedDirs,
    )
  }

  private fun beginOnMain(activity: MainActivity, requestId: String) {
    if (activity.isFinishing || activity.isDestroyed) {
      ConnectionService.photoCaptureResult(requestId, "error", PhotoCapturePolicy.NOT_READY_ERROR)
      return
    }
    val superseded: Pending?
    val protectedDirs: Set<String>
    synchronized(lock) {
      superseded = pending
      pending = Pending(requestId)
      protectedDirs = protectedDirsLocked()
    }
    if (superseded != null) {
      deleteCaptureDir(activity.applicationContext, superseded.file)
      ConnectionService.photoCaptureResult(superseded.requestId, "cancel", "")
    }

    PhotoCapturePolicy.sweepStale(
      File(activity.cacheDir, PhotoCapturePolicy.CAMERA_DIR_NAME),
      System.currentTimeMillis(),
      protectedDirs,
    )

    val declares = declaresCameraPermission(activity)
    val granted = ContextCompat.checkSelfPermission(activity, Manifest.permission.CAMERA) ==
      PackageManager.PERMISSION_GRANTED
    if (PhotoCapturePolicy.needsCameraPermission(declares, granted)) {
      try {
        activity.requestCameraPermission()
      } catch (_: Exception) {
        failPending(activity.applicationContext, requestId, PhotoCapturePolicy.FAILED_ERROR)
      }
      return
    }
    launchCameraOnMain(activity, requestId)
  }

  fun onPermissionResult(activity: MainActivity, granted: Boolean) {
    val current = synchronized(lock) { pending } ?: return
    if (!granted) {
      failPending(activity.applicationContext, current.requestId, PhotoCapturePolicy.CAMERA_DENIED_ERROR)
      return
    }
    launchCameraOnMain(activity, current.requestId)
  }

  private fun launchCameraOnMain(activity: MainActivity, requestId: String) {
    val cameraRoot = File(activity.cacheDir, PhotoCapturePolicy.CAMERA_DIR_NAME)
    val dir = File(cameraRoot, UUID.randomUUID().toString().replace("-", ""))
    if (!dir.mkdirs() && !dir.isDirectory) {
      failPending(activity.applicationContext, requestId, PhotoCapturePolicy.FAILED_ERROR)
      return
    }
    val file = File(dir, PhotoCapturePolicy.photoFileName())
    val uri: Uri = try {
      FileProvider.getUriForFile(activity, PhotoCapturePolicy.cameraAuthority(activity.packageName), file)
    } catch (_: Exception) {
      deleteCaptureDir(activity.applicationContext, file)
      failPending(activity.applicationContext, requestId, PhotoCapturePolicy.FAILED_ERROR)
      return
    }
    synchronized(lock) {
      if (pending?.requestId != requestId) {
        deleteCaptureDir(activity.applicationContext, file)
        return
      }
      pending = Pending(requestId, file, uri.toString())
    }
    try {
      activity.launchTakePhotoIntent(captureIntent(uri))
    } catch (_: ActivityNotFoundException) {
      failPending(activity.applicationContext, requestId, PhotoCapturePolicy.NO_CAMERA_ERROR)
    } catch (_: SecurityException) {
      failPending(activity.applicationContext, requestId, PhotoCapturePolicy.CAMERA_DENIED_ERROR)
    } catch (_: Exception) {
      failPending(activity.applicationContext, requestId, PhotoCapturePolicy.FAILED_ERROR)
    }
  }

  fun onCameraResult(context: Context, resultCode: Int) {
    var okPayload: Pair<String, String>? = null
    val cancelled: Pair<String, File?>? = synchronized(lock) {
      val current = pending ?: return
      pending = null
      val file = current.file
      val uri = current.uri
      if (resultCode == Activity.RESULT_OK && file != null && file.isFile && file.length() > 0L && !uri.isNullOrEmpty()) {
        // Protect immediately until the composer confirms attachment or clears it.
        file.parentFile?.name?.let { draftDirs.add(it) }
        okPayload = current.requestId to uri
        null
      } else {
        current.requestId to file
      }
    }
    okPayload?.let { (reqId, uri) ->
      ConnectionService.photoCaptureResult(reqId, "ok", uri)
      return
    }
    cancelled?.let { (reqId, file) ->
      deleteCaptureDir(context.applicationContext, file)
      ConnectionService.photoCaptureResult(reqId, "cancel", "")
    }
  }

  fun saveState(outState: Bundle) {
    synchronized(lock) {
      pending?.let { current ->
        outState.putString(STATE_REQ, current.requestId)
        current.file?.let { outState.putString(STATE_FILE, it.absolutePath) }
        current.uri?.let { outState.putString(STATE_URI, it) }
      }
      if (draftDirs.isNotEmpty()) {
        outState.putStringArrayList(STATE_DRAFT_DIRS, ArrayList(draftDirs))
      }
    }
  }

  fun restoreState(savedInstanceState: Bundle?) {
    if (savedInstanceState == null) return
    val req = savedInstanceState.getString(STATE_REQ)
    val filePath = savedInstanceState.getString(STATE_FILE)
    val uri = savedInstanceState.getString(STATE_URI)
    val savedDrafts = savedInstanceState.getStringArrayList(STATE_DRAFT_DIRS)
    synchronized(lock) {
      if (req != null && pending == null) {
        pending = Pending(req, filePath?.let(::File), uri)
      }
      if (!savedDrafts.isNullOrEmpty()) {
        draftDirs.addAll(savedDrafts)
      }
    }
  }

  fun onActivityFinishing(context: Context) {
    val current = synchronized(lock) {
      val p = pending
      pending = null
      p
    } ?: return
    deleteCaptureDir(context.applicationContext, current.file)
    ConnectionService.photoCaptureResult(current.requestId, "cancel", "")
  }

  fun sweepOnStartup(context: Context) {
    val appCtx = context.applicationContext
    val protectedDirs = synchronized(lock) { protectedDirsLocked() }
    Thread({
      try {
        PhotoCapturePolicy.sweepStale(
          File(appCtx.cacheDir, PhotoCapturePolicy.CAMERA_DIR_NAME),
          System.currentTimeMillis(),
          protectedDirs,
        )
      } catch (_: Exception) {
      }
    }, "hubchat-photo-sweep").apply { isDaemon = true }.start()
  }

  internal fun captureIntent(uri: Uri): Intent = Intent(MediaStore.ACTION_IMAGE_CAPTURE).apply {
    putExtra(MediaStore.EXTRA_OUTPUT, uri)
    clipData = ClipData.newRawUri("Photo", uri)
    addFlags(Intent.FLAG_GRANT_WRITE_URI_PERMISSION or Intent.FLAG_GRANT_READ_URI_PERMISSION)
  }

  private fun failPending(context: Context, requestId: String, message: String) {
    val file: File?
    synchronized(lock) {
      if (pending?.requestId != requestId) return
      file = pending?.file
      pending = null
    }
    deleteCaptureDir(context, file)
    ConnectionService.photoCaptureResult(requestId, "error", message)
  }

  private fun deleteCaptureDir(context: Context, file: File?) {
    if (file == null) return
    try {
      val root = File(context.cacheDir, PhotoCapturePolicy.CAMERA_DIR_NAME).canonicalFile
      val parent = file.parentFile?.canonicalFile
      if (parent != null && parent.parentFile == root) {
        parent.deleteRecursively()
      } else {
        file.delete()
      }
    } catch (_: Exception) {
      try { file.delete() } catch (_: Exception) {}
    }
  }

  private fun declaresCameraPermission(context: Context): Boolean = try {
    val info = if (Build.VERSION.SDK_INT >= 33) {
      context.packageManager.getPackageInfo(
        context.packageName,
        PackageManager.PackageInfoFlags.of(PackageManager.GET_PERMISSIONS.toLong()),
      )
    } else {
      @Suppress("DEPRECATION")
      context.packageManager.getPackageInfo(context.packageName, PackageManager.GET_PERMISSIONS)
    }
    info.requestedPermissions?.contains(Manifest.permission.CAMERA) == true
  } catch (_: Exception) {
    true
  }
}
