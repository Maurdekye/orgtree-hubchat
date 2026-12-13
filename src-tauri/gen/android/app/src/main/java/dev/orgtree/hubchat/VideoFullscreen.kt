package dev.orgtree.hubchat

import android.graphics.Bitmap
import android.graphics.Color
import android.net.Uri
import android.os.Build
import android.view.View
import android.view.ViewGroup
import android.webkit.ConsoleMessage
import android.webkit.GeolocationPermissions
import android.webkit.JsPromptResult
import android.webkit.JsResult
import android.webkit.PermissionRequest
import android.webkit.ValueCallback
import android.webkit.WebChromeClient
import android.webkit.WebView
import android.widget.FrameLayout
import androidx.activity.ComponentActivity
import androidx.activity.OnBackPressedCallback
import androidx.core.view.ViewCompat
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.WindowInsetsControllerCompat
import androidx.lifecycle.DefaultLifecycleObserver
import androidx.lifecycle.LifecycleOwner
import androidx.webkit.WebViewCompat
import androidx.webkit.WebViewFeature

/**
 * A video's fullscreen (Hubchat 1.2.7, inline video; docs/inline-media.md). wry's chrome client refuses it: its
 * onShowCustomView hides the view at once, so a video's fullscreen button would bounce back. This client hosts
 * Chromium's custom view inside an app-owned black focusable FrameLayout over the activity (never mutating Chromium's
 * FullScreenView background directly), pads for display cutouts under edge-to-edge, hides system bars until the page
 * leaves fullscreen / Back is pressed / the Activity stops, and restores WebView focus on exit. Every other call wry's
 * client overrides goes to that client unchanged, by delegation (tools/check-fullscreen-client.mjs checks none is
 * missed, against the wry that Cargo.lock pins), so the file chooser and permission prompts work exactly as before.
 */
class FullscreenChromeClient private constructor(
  private val inner: WebChromeClient,
  private val activity: ComponentActivity,
  private val webView: WebView,
) : WebChromeClient() {
  private var container: FrameLayout? = null
  private var hidden: CustomViewCallback? = null
  private var insetsObserver: View? = null
  private var lastSafeInsets: IntArray? = null

  /** Back leaves fullscreen first: added after MainActivity's own Back, so it is asked before it. */
  private val back = object : OnBackPressedCallback(false) {
    override fun handleOnBackPressed() = onHideCustomView()
  }

  private val lifecycleObserver = object : DefaultLifecycleObserver {
    override fun onStop(owner: LifecycleOwner) = onHideCustomView()

    override fun onDestroy(owner: LifecycleOwner) {
      onHideCustomView()
      insetsObserver?.let { obs -> (obs.parent as? ViewGroup)?.removeView(obs) }
      insetsObserver = null
      owner.lifecycle.removeObserver(this)
    }
  }

  init {
    activity.onBackPressedDispatcher.addCallback(activity, back)
    activity.lifecycle.addObserver(lifecycleObserver)
  }

  companion object {
    /** Wraps wry's client, once it is set: wry sets it right after onWebViewCreate, in the same main-thread step. */
    fun install(activity: ComponentActivity, webView: WebView) {
      val inner = when {
        Build.VERSION.SDK_INT >= Build.VERSION_CODES.O -> webView.webChromeClient
        WebViewFeature.isFeatureSupported(WebViewFeature.GET_WEB_CHROME_CLIENT) ->
          WebViewCompat.getWebChromeClient(webView)
        else -> null
      } ?: return
      if (inner is FullscreenChromeClient) return
      webView.webChromeClient = FullscreenChromeClient(inner, activity, webView)
    }
  }

  // ---- fullscreen: this client's own

  override fun onShowCustomView(view: View, callback: CustomViewCallback) {
    if (container != null) {
      callback.onCustomViewHidden()
      return
    }
    val decor = activity.window.decorView as ViewGroup
    (view.parent as? ViewGroup)?.removeView(view)
    val host = FrameLayout(activity).apply {
      setBackgroundColor(Color.BLACK)
      isClickable = true
      isFocusable = true
      isFocusableInTouchMode = true
      fitsSystemWindows = false
    }
    ViewCompat.setOnApplyWindowInsetsListener(host) { v, insets ->
      val cut = insets.getInsets(WindowInsetsCompat.Type.displayCutout())
      v.setPadding(cut.left, cut.top, cut.right, cut.bottom)
      WindowInsetsCompat.CONSUMED
    }
    host.addView(view, FrameLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT))
    decor.addView(host, FrameLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT))
    container = host
    hidden = callback
    lastSafeInsets = null
    back.isEnabled = true
    WindowCompat.getInsetsController(activity.window, decor).apply {
      systemBarsBehavior = WindowInsetsControllerCompat.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
      hide(WindowInsetsCompat.Type.systemBars())
    }
    ViewCompat.requestApplyInsets(host)
    host.requestFocus()
  }

  override fun onHideCustomView() {
    val host = container ?: return
    // Clear state before invoking callback so re-entrant calls from Chromium are no-ops.
    container = null
    back.isEnabled = false
    val ended = hidden
    hidden = null
    val decor = activity.window.decorView as ViewGroup
    host.removeAllViews()
    decor.removeView(host)
    // Notify Chromium first so WebView leaves fullscreen before system bars & safe-area insets restore.
    ended?.onCustomViewHidden()
    ensureInsetsObserver()
    WindowCompat.getInsetsController(activity.window, decor).show(WindowInsetsCompat.Type.systemBars())
    ViewCompat.requestApplyInsets(decor)
    webView.post { ViewCompat.requestApplyInsets(decor) }
    webView.requestFocus()
  }

  /**
   * Chromium's `DisplayCutoutHostImpl::DidExitFullscreen()` clears `current_rfh_` and pushes zero
   * safe-area insets without restoring them until the next main-frame navigation
   * (`content/browser/display_cutout/display_cutout_host_impl.cc:39-41,99-110`). Keep `--hc-safe-*`
   * synced with live `systemBars() | displayCutout()` insets via a zero-size non-interactive child
   * of `android.R.id.content` (after `MainActivity.followKeyboard` strips nav-bar bottom for IME).
   */
  private fun ensureInsetsObserver() {
    if (insetsObserver != null) return
    val content = activity.findViewById<ViewGroup>(android.R.id.content) ?: return
    val observer = View(activity).apply {
      isClickable = false
      isFocusable = false
      importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_NO
      visibility = View.INVISIBLE
    }
    ViewCompat.setOnApplyWindowInsetsListener(observer) { _, insets ->
      if (container == null) pushSafeAreaInsets(insets)
      insets
    }
    content.addView(observer, ViewGroup.LayoutParams(0, 0))
    insetsObserver = observer
    ViewCompat.getRootWindowInsets(content)?.let { if (container == null) pushSafeAreaInsets(it) }
  }

  private fun pushSafeAreaInsets(insets: WindowInsetsCompat) {
    val types = WindowInsetsCompat.Type.systemBars() or WindowInsetsCompat.Type.displayCutout()
    val bars = insets.getInsets(types)
    val bottomPx = if (insets.isVisible(WindowInsetsCompat.Type.ime())) 0 else bars.bottom
    val density = activity.resources.displayMetrics.density.coerceAtLeast(1f)
    val next = intArrayOf(
      kotlin.math.ceil(bars.top / density).toInt(),
      kotlin.math.ceil(bars.right / density).toInt(),
      kotlin.math.ceil(bottomPx / density).toInt(),
      kotlin.math.ceil(bars.left / density).toInt(),
    )
    if (lastSafeInsets?.contentEquals(next) == true) return
    lastSafeInsets = next
    val js = "(()=>{const s=document.documentElement.style;" +
      "s.setProperty('--hc-safe-top','${next[0]}px');" +
      "s.setProperty('--hc-safe-right','${next[1]}px');" +
      "s.setProperty('--hc-safe-bottom','${next[2]}px');" +
      "s.setProperty('--hc-safe-left','${next[3]}px');})()"
    webView.evaluateJavascript(js, null)
  }

  // ---- everything else wry's client overrides: that client, unchanged

  override fun onPermissionRequest(request: PermissionRequest) = inner.onPermissionRequest(request)

  override fun getDefaultVideoPoster(): Bitmap? = inner.defaultVideoPoster

  override fun onJsAlert(view: WebView, url: String, message: String, result: JsResult): Boolean =
    inner.onJsAlert(view, url, message, result)

  override fun onJsConfirm(view: WebView, url: String, message: String, result: JsResult): Boolean =
    inner.onJsConfirm(view, url, message, result)

  override fun onJsPrompt(view: WebView, url: String, message: String, defaultValue: String, result: JsPromptResult): Boolean =
    inner.onJsPrompt(view, url, message, defaultValue, result)

  override fun onGeolocationPermissionsShowPrompt(origin: String, callback: GeolocationPermissions.Callback) =
    inner.onGeolocationPermissionsShowPrompt(origin, callback)

  override fun onShowFileChooser(webView: WebView, filePathCallback: ValueCallback<Array<Uri?>?>, fileChooserParams: FileChooserParams): Boolean =
    inner.onShowFileChooser(webView, filePathCallback, fileChooserParams)

  override fun onConsoleMessage(consoleMessage: ConsoleMessage): Boolean = inner.onConsoleMessage(consoleMessage)

  override fun onReceivedTitle(view: WebView, title: String) = inner.onReceivedTitle(view, title)
}
