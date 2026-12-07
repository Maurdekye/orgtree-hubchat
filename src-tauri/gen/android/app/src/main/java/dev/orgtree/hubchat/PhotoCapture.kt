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
 * writing only into Hubchat's private cache (shared to the camera app via FileProvider, never
 * saved to the user's gallery) and returning the FileProvider content:// URI to Rust.
 */
object PhotoCapture {
  private const val STATE_REQ = "hc_photo_req"
  private const val STATE_FILE = "hc_photo_file"
  private const val STATE_URI = "hc_photo_uri"

  private data class Pending(
    val requestId: String,
    val file: File? = null,
    val uri: String? = null,
  )

  private val lock = Any()
  private var pending: Pending? = null

  /** Called from Rust (JNI background thread): dispatch camera flow on MainActivity's UI thread. */
  fun start(requestId: String): String {
    val activity = MainActivity.currentActivity()
    if (activity == null || activity.isFinishing || activity.isDestroyed) {
      return PhotoCapturePolicy.NOT_READY_ERROR
    }
    activity.runOnUiThread { beginOnMain(activity, requestId) }
    return ""
  }

  private fun beginOnMain(activity: MainActivity, requestId: String) {
    if (activity.isFinishing || activity.isDestroyed) {
      ConnectionService.photoCaptureResult(requestId, "error", PhotoCapturePolicy.NOT_READY_ERROR)
      return
    }
    val superseded: Pending?
    synchronized(lock) {
      superseded = pending
      pending = Pending(requestId)
    }
    if (superseded != null) {
      deleteCaptureDir(activity.applicationContext, superseded.file)
      ConnectionService.photoCaptureResult(superseded.requestId, "cancel", "")
    }

    PhotoCapturePolicy.sweepStale(File(activity.cacheDir, "camera"), System.currentTimeMillis())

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
    val cameraRoot = File(activity.cacheDir, "camera")
    val dir = File(cameraRoot, UUID.randomUUID().toString().replace("-", ""))
    if (!dir.mkdirs() && !dir.isDirectory) {
      failPending(activity.applicationContext, requestId, PhotoCapturePolicy.FAILED_ERROR)
      return
    }
    val file = File(dir, PhotoCapturePolicy.photoFileName())
    val uri: Uri = try {
      FileProvider.getUriForFile(activity, activity.packageName + ".fileprovider", file)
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
    val current = synchronized(lock) {
      val p = pending
      pending = null
      p
    } ?: return
    val file = current.file
    val uri = current.uri
    if (resultCode == Activity.RESULT_OK && file != null && file.isFile && file.length() > 0L && !uri.isNullOrEmpty()) {
      ConnectionService.photoCaptureResult(current.requestId, "ok", uri)
    } else {
      deleteCaptureDir(context.applicationContext, file)
      ConnectionService.photoCaptureResult(current.requestId, "cancel", "")
    }
  }

  fun saveState(outState: Bundle) {
    val current = synchronized(lock) { pending } ?: return
    outState.putString(STATE_REQ, current.requestId)
    current.file?.let { outState.putString(STATE_FILE, it.absolutePath) }
    current.uri?.let { outState.putString(STATE_URI, it) }
  }

  fun restoreState(savedInstanceState: Bundle?) {
    val req = savedInstanceState?.getString(STATE_REQ) ?: return
    val filePath = savedInstanceState.getString(STATE_FILE)
    val uri = savedInstanceState.getString(STATE_URI)
    synchronized(lock) {
      if (pending == null) {
        pending = Pending(req, filePath?.let(::File), uri)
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
    val activeDir = synchronized(lock) { pending?.file?.parentFile?.name }
    Thread({
      try {
        PhotoCapturePolicy.sweepStale(File(appCtx.cacheDir, "camera"), System.currentTimeMillis(), activeDir)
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
      val root = File(context.cacheDir, "camera").canonicalFile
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
