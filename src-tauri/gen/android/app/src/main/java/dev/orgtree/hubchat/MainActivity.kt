package dev.orgtree.hubchat

import android.Manifest
import android.content.Intent
import android.content.pm.PackageManager
import android.os.Build
import android.os.Bundle
import android.view.View
import androidx.activity.OnBackPressedCallback
import androidx.activity.enableEdgeToEdge
import androidx.activity.result.contract.ActivityResultContracts
import androidx.core.app.ActivityCompat
import androidx.core.content.ContextCompat
import androidx.core.graphics.Insets
import androidx.core.view.ViewCompat
import androidx.core.view.WindowInsetsCompat
import java.lang.ref.WeakReference

class MainActivity : TauriActivity() {
  companion object {
    /** Is Hubchat's window in front? Android lets an app open a window only then. */
    @Volatile var inFront = false
    @Volatile private var activeRef: WeakReference<MainActivity>? = null

    fun currentActivity(): MainActivity? = activeRef?.get()
  }

  private val cameraPermissionLauncher =
    registerForActivityResult(ActivityResultContracts.RequestPermission()) { granted ->
      PhotoCapture.onPermissionResult(this, granted)
    }

  private val takePhotoLauncher =
    registerForActivityResult(ActivityResultContracts.StartActivityForResult()) { result ->
      PhotoCapture.onCameraResult(applicationContext, result.resultCode)
    }

  private val localNetworkPermissionLauncher =
    registerForActivityResult(ActivityResultContracts.RequestPermission()) { granted ->
      LocalNetworkPermission.onPermissionResult(this, granted)
    }

  internal fun requestCameraPermission() {
    cameraPermissionLauncher.launch(Manifest.permission.CAMERA)
  }

  internal fun requestLocalNetworkPermission() {
    localNetworkPermissionLauncher.launch(LocalNetworkPermissionPolicy.PERMISSION)
  }

  internal fun launchTakePhotoIntent(intent: Intent) {
    takePhotoLauncher.launch(intent)
  }

  override fun onCreate(savedInstanceState: Bundle?) {
    enableEdgeToEdge()
    // Test builds (package *.test) can be driven over adb + DevTools, even
    // when built in the release configuration. The user's real app cannot.
    if (packageName.endsWith(".test")) android.webkit.WebView.setWebContentsDebuggingEnabled(true)
    super.onCreate(savedInstanceState)
    activeRef = WeakReference(this)
    PhotoCapture.restoreState(savedInstanceState)
    LocalNetworkPermission.restoreState(savedInstanceState)
    PhotoCapture.sweepOnStartup(applicationContext)
    followKeyboard()
    if (Build.VERSION.SDK_INT >= 33 &&
      ContextCompat.checkSelfPermission(this, Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED) {
      ActivityCompat.requestPermissions(this, arrayOf(Manifest.permission.POST_NOTIFICATIONS), 1)
    }
    ConnectionService.start(this)
    PushController.startup(this)
    takePeer(intent)
  }

  // The keyboard (user 23:24Z). Edge to edge, the window doesn't resize for
  // it, so the WebView's frame is padded by the keyboard's height: the page
  // shrinks to the space above it (header kept, composer on the keyboard).
  // While it's up, the page is told there is no navigation bar below it (the
  // keyboard covers that), so it adds no bottom inset of its own.
  // Sync IME visibility to `dataset.hcIme` and clear stale `.composer textarea`
  // focus when Android dismisses the keyboard so tapping inline audio/video
  // controls later does not re-open the soft keyboard on GestureTap.
  private var imeVisible = false

  private fun followKeyboard() {
    val frame = findViewById<View>(android.R.id.content)
    ViewCompat.setOnApplyWindowInsetsListener(frame) { v, insets ->
      val ime = WindowInsetsCompat.Type.ime()
      val kb = if (insets.isVisible(ime)) insets.getInsets(ime).bottom else 0
      val wasImeVisible = imeVisible
      imeVisible = kb > 0
      if (v.paddingBottom != kb) v.setPadding(0, 0, 0, kb)
      if (wasImeVisible != imeVisible) {
        val js = if (imeVisible) {
          "document.documentElement&&(document.documentElement.dataset.hcIme='1');"
        } else {
          "document.documentElement&&delete document.documentElement.dataset.hcIme;" +
            "(function(){var a=document.activeElement;" +
            "if(a&&a.tagName==='TEXTAREA'&&a.closest&&a.closest('.composer'))a.blur();})();"
        }
        findWebView(window.decorView)?.evaluateJavascript(js, null)
      }
      if (kb == 0) insets else {
        val b = WindowInsetsCompat.Builder(insets).setInsets(ime, Insets.NONE)
        for (t in intArrayOf(WindowInsetsCompat.Type.navigationBars(), WindowInsetsCompat.Type.tappableElement(),
            WindowInsetsCompat.Type.systemGestures(), WindowInsetsCompat.Type.mandatorySystemGestures())) {
          val i = insets.getInsets(t)
          b.setInsets(t, Insets.of(i.left, i.top, i.right, 0))
        }
        b.build()
      }
    }
  }

  override fun onResume() {
    super.onResume()
    activeRef = WeakReference(this)
    inFront = true
    TransferService.foreground(this)
    ConnectionService.pushForeground("1")
    // Notify the UI on activity resume as well as visibilitychange, so returning
    // from split-screen or multi-window Android Settings re-checks permissions.
    findWebView(window.decorView)?.evaluateJavascript("window.dispatchEvent(new Event('hc-resume'))", null)
    // an update that finished downloading while Hubchat was in the
    // background: Android's confirmation opens now (InstallReceiver)
    ConnectionService.pendingConfirm?.let {
      ConnectionService.pendingConfirm = null
      startActivity(it)
    }
  }

  override fun onPause() {
    inFront = false
    ConnectionService.pushForeground("0")
    super.onPause()
  }

  override fun onSaveInstanceState(outState: Bundle) {
    super.onSaveInstanceState(outState)
    PhotoCapture.saveState(outState)
    LocalNetworkPermission.saveState(outState)
  }

  override fun onDestroy() {
    if (activeRef?.get() === this) activeRef = null
    if (isFinishing) {
      PhotoCapture.onActivityFinishing(applicationContext)
      LocalNetworkPermission.onActivityFinishing(applicationContext)
    }
    super.onDestroy()
  }

  // Ask the page first: its secondary screen has an explicit parent even if
  // WebView history cannot traverse (or skips pre-interaction entries). The
  // page gives history one frame before using that parent. Root/unhandled:
  // retain WebView history, then Android's default (background the app).
  // Added after Tauri's callback so this handler runs first.
  override fun onWebViewCreate(webView: android.webkit.WebView) {
    super.onWebViewCreate(webView)
    // a video's fullscreen (VideoFullscreen.kt), once wry has set its own chrome client right after this callback
    webView.post { FullscreenChromeClient.install(this, webView) }
    // inline video/audio in-process stream (MediaWebViewClient.kt), once wry has set its own webview client
    webView.post { MediaWebViewClient.install(webView) }
    onBackPressedDispatcher.addCallback(this, object : OnBackPressedCallback(true) {
      override fun handleOnBackPressed() {
        webView.evaluateJavascript("!!(window.__hcBack && window.__hcBack())") { handled ->
          if (handled != "true") {
            if (webView.canGoBack()) webView.goBack()
            else {
              isEnabled = false
              onBackPressedDispatcher.onBackPressed()
              isEnabled = true
            }
          }
        }
      }
    })
  }

  // A tapped message notification names its chat; the UI picks it up.
  override fun onNewIntent(intent: Intent) {
    super.onNewIntent(intent)
    val tookInvite = takePeer(intent)
    // Already in front (singleTask), the page gets no focus or visibility
    // change, so a link, invite file, or tapped chat would wait until Hubchat is hidden
    // and shown again: tell it now (hubchat-opus 18:52Z)
    if (tookInvite || intent.data?.scheme == "hubchat" || intent.hasExtra("peer")) {
      findWebView(window.decorView)?.evaluateJavascript("window.dispatchEvent(new Event('hc-pending'))", null)
    }
  }

  private fun findWebView(v: View): android.webkit.WebView? {
    if (v is android.webkit.WebView) return v
    if (v is android.view.ViewGroup) {
      for (i in 0 until v.childCount) findWebView(v.getChildAt(i))?.let { return it }
    }
    return null
  }

  private fun takePeer(intent: Intent?): Boolean {
    intent?.getStringExtra("peer")?.let { ConnectionService.pendingPeer = it }
    // hubchat://link?... from a camera or QR app (user 19:12Z)
    intent?.data?.takeIf { it.scheme == "hubchat" }?.let { ConnectionService.pendingLink = it.toString() }
    return intent?.let { ConnectionService.captureInviteIntent(this, it) } == true
  }
}
