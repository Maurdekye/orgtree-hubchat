package dev.orgtree.hubchat

import android.graphics.Bitmap
import android.os.Build
import android.webkit.WebResourceError
import android.webkit.WebResourceRequest
import android.webkit.WebResourceResponse
import android.webkit.WebView
import android.webkit.WebViewClient
import androidx.webkit.WebViewCompat
import androidx.webkit.WebViewFeature
import java.io.IOException
import java.io.InputStream

/**
 * In-process Android hcmedia WebViewClient (follows FullscreenChromeClient's delegating wrapper
 * pattern). Intercepts `http://hcmedia.localhost/<msg>%2F<local>` directly and returns a
 * `WebResourceResponse` backed by a lazy seekable `HcMediaInputStream` (MediaStream.kt) that
 * pulls bounded chunks through `Engine::media_range_with_cancel` via JNI, bypassing wry's
 * 1 MiB `ByteArrayInputStream` wrapper. Every other method `RustWebViewClient` overrides is
 * delegated unchanged to `inner` (verified by `tools/check-media-client.mjs`).
 */
class MediaWebViewClient private constructor(
  private val inner: WebViewClient,
) : WebViewClient() {

  companion object {
    init {
      System.loadLibrary("hubchat_lib")
    }

    @JvmStatic external fun mediaOpen(path: String): String
    @JvmStatic external fun mediaRegister(): Long
    @JvmStatic external fun mediaRead(handle: Long, path: String, start: Long, endInclusive: Long): ByteArray?
    @JvmStatic external fun mediaClose(handle: Long)

    /** Wraps wry's RustWebViewClient once it is set right after MainActivity.onWebViewCreate. */
    fun install(webView: WebView) {
      val inner = when {
        Build.VERSION.SDK_INT >= Build.VERSION_CODES.O -> webView.webViewClient
        WebViewFeature.isFeatureSupported(WebViewFeature.GET_WEB_VIEW_CLIENT) ->
          WebViewCompat.getWebViewClient(webView)
        else -> return
      }
      if (inner is MediaWebViewClient) return
      webView.webViewClient = MediaWebViewClient(inner)
    }
  }

  // ---- hcmedia interception: this client's own, everything else delegated to wry

  override fun shouldInterceptRequest(view: WebView, request: WebResourceRequest): WebResourceResponse? {
    val uri = request.url
    if (!isHcMediaRequest(uri.scheme, uri.host, request.method)) {
      return inner.shouldInterceptRequest(view, request)
    }
    return handleHcMedia(request)
  }

  private fun handleHcMedia(request: WebResourceRequest): WebResourceResponse {
    val method = request.method
    if (!method.equals("GET", ignoreCase = true) && !method.equals("HEAD", ignoreCase = true)) {
      return toWebResourceResponse(planMediaResponse(method, "text/plain", 1L, null), null)
    }
    val rawPath = request.url.encodedPath ?: "/"
    val rangeHeader = request.requestHeaders?.entries
      ?.firstOrNull { it.key.equals("Range", ignoreCase = true) }
      ?.value

    val openParts = mediaOpen(rawPath).split('\n')
    val openStatus = openParts.getOrNull(0)?.toIntOrNull() ?: 503
    if (openStatus != 200 || openParts.size < 3) {
      return toWebResourceResponse(planMediaError(openStatus), null)
    }
    val contentType = openParts[1]
    val total = openParts[2].toLongOrNull() ?: return toWebResourceResponse(planMediaError(503), null)

    val plan = planMediaResponse(method, contentType, total, rangeHeader)
    val endExclusive = plan.streamEndExclusive ?: return toWebResourceResponse(plan, null)

    val handle = mediaRegister()
    val source = object : HcMediaSource {
      override fun readChunk(start: Long, endInclusive: Long): ByteArray =
        mediaRead(handle, rawPath, start, endInclusive)
          ?: throw IOException("hcmedia read failed for $rawPath [$start..$endInclusive]")

      override fun cancel() = mediaClose(handle)
    }
    val stream = HcMediaInputStream(total = total, endExclusive = endExclusive, source = source)
    return toWebResourceResponse(plan, stream)
  }

  private fun toWebResourceResponse(plan: MediaResponsePlan, stream: InputStream?): WebResourceResponse =
    WebResourceResponse(
      plan.mimeType,
      null,
      plan.statusCode,
      plan.reasonPhrase,
      LinkedHashMap(plan.headers),
      stream,
    )

  // ---- everything else wry's RustWebViewClient overrides: delegated unchanged

  override fun shouldOverrideUrlLoading(view: WebView, request: WebResourceRequest): Boolean =
    inner.shouldOverrideUrlLoading(view, request)

  override fun onPageStarted(view: WebView, url: String, favicon: Bitmap?) =
    inner.onPageStarted(view, url, favicon)

  override fun onPageFinished(view: WebView, url: String) =
    inner.onPageFinished(view, url)

  override fun onReceivedError(view: WebView, request: WebResourceRequest, error: WebResourceError) =
    inner.onReceivedError(view, request, error)
}
