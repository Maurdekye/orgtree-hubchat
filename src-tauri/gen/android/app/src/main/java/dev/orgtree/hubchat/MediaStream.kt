package dev.orgtree.hubchat

import java.io.IOException
import java.io.InputStream
import java.util.concurrent.atomic.AtomicBoolean

/**
 * Pure-JVM stream & HTTP Range logic for Android's in-process hcmedia WebViewClient
 * (MediaWebViewClient.kt). Designed directly against Chromium's AndroidStreamReaderURLLoader
 * contract (chromium/src@479142918b08fa4bf6b7dc65948bc27296d6abd3):
 *
 * 1. `AndroidStreamReaderURLLoader::ParseRange` (android_stream_reader_url_loader.cc:539-560)
 *    parses a single `Range` header; multi-range leaves `byte_range_` empty (full 200 OK).
 * 2. `InputStreamReader::VerifyRequestedRange` (input_stream_reader.cc:48-68) calls
 *    `InputStream.available()` BEFORE `skip()` and runs `HttpByteRange::ComputeBounds(size)`.
 *    Returning `total` from `available()` before seek/read lets Chromium validate all range
 *    forms (open-ended, mid-file bounded, suffix `-N`, no-Range) and compute exact
 *    `expected_content_size_` for `HeadersComplete` (`Content-Length` + `head.content_length`).
 * 3. `InputStreamReader::SkipToRequestedRange` (input_stream_reader.cc:70-90) loops
 *    `InputStream.skip()` whenever `first_byte_position > 0`, and `InputStream::Skip`
 *    (input_stream.cc:95) stores Java's `long` return in an `int` (so we clamp single steps
 *    to `Int.MAX_VALUE`). Our `skip(n)` only advances `pos` — zero JNI/disk/network I/O.
 * 4. `HeadersComplete` (android_stream_reader_url_loader.cc:303-325) sets `Content-Length`
 *    and `Content-Type` via `SetHeader`, then `ResponseDelegateImpl::AppendResponseHeaders`
 *    (response_delegate_impl.cc:48-55) replaces the status line from `WebResourceResponse`
 *    and appends `responseHeaders` via `AddHeader` (`web_resource_response.cc:133`). Thus
 *    GET responses omit duplicate `Content-Length`/`Content-Type` from `responseHeaders`,
 *    while HEAD and error responses return `data = null` (bypassing `Seek` and the `HTTP_OK`
 *    header block) with explicit headers.
 * 5. `AndroidStreamReaderURLLoader` never stops reading at `last_byte_position()`, so
 *    `HcMediaInputStream` enforces `endExclusive` and returns `-1` (EOF) there.
 */
internal const val MEDIA_CHUNK_BYTES: Int = 1024 * 1024

internal fun isHcMediaRequest(scheme: String?, host: String?, method: String?): Boolean {
  val okScheme = scheme.equals("http", ignoreCase = true) || scheme.equals("https", ignoreCase = true)
  return okScheme && host.equals("hcmedia.localhost", ignoreCase = true)
}

internal sealed class RangeParseResult {
  /** No Range header, or multi-range (which AndroidStreamReaderURLLoader serves as full 200). */
  object None : RangeParseResult()
  /** Single satisfiable inclusive byte range `[first, last]` clamped to `[0, total - 1]`. */
  data class Single(val first: Long, val last: Long) : RangeParseResult()
  /** Valid range syntax but empty or starting at/past `total` (416). */
  object Unsatisfiable : RangeParseResult()
  /** Malformed syntax or unsupported range unit (416). */
  object Invalid : RangeParseResult()
}

private sealed class ParsedSpec {
  data class Bounded(val first: Long, val last: Long) : ParsedSpec()
  data class OpenEnded(val first: Long) : ParsedSpec()
  data class Suffix(val count: Long) : ParsedSpec()
}

private fun parseAsciiNonNegativeLong(s: String): Long? {
  if (s.isEmpty() || !s.all { it in '0'..'9' }) return null
  return s.toLongOrNull()
}

/**
 * Matches Chromium `net::HttpUtil::ParseRangeHeader` + `HttpByteRange::ComputeBounds`
 * (`net/http/http_byte_range.cc:83-113`) + `AndroidStreamReaderURLLoader::ParseRange`
 * (`android_stream_reader_url_loader.cc:539-560`).
 */
internal fun parseHttpRange(header: String?, total: Long): RangeParseResult {
  if (header == null) return RangeParseResult.None
  val trimmed = header.trim()
  if (trimmed.length < 6 || !trimmed.regionMatches(0, "bytes=", 0, 6, ignoreCase = true)) {
    return RangeParseResult.Invalid
  }
  val rest = trimmed.substring(6).trim()
  if (rest.isEmpty()) return RangeParseResult.Invalid

  val specs = mutableListOf<ParsedSpec>()
  for (rawPart in rest.split(',')) {
    val part = rawPart.trim()
    val dash = part.indexOf('-')
    if (dash < 0 || part.indexOf('-', dash + 1) >= 0) return RangeParseResult.Invalid
    val left = part.substring(0, dash).trim()
    val right = part.substring(dash + 1).trim()
    val spec = when {
      left.isEmpty() && right.isEmpty() -> return RangeParseResult.Invalid
      left.isEmpty() -> {
        val suffix = parseAsciiNonNegativeLong(right) ?: return RangeParseResult.Invalid
        ParsedSpec.Suffix(suffix)
      }
      right.isEmpty() -> {
        val start = parseAsciiNonNegativeLong(left) ?: return RangeParseResult.Invalid
        ParsedSpec.OpenEnded(start)
      }
      else -> {
        val start = parseAsciiNonNegativeLong(left) ?: return RangeParseResult.Invalid
        val end = parseAsciiNonNegativeLong(right) ?: return RangeParseResult.Invalid
        if (end < start) return RangeParseResult.Invalid
        ParsedSpec.Bounded(start, end)
      }
    }
    specs.add(spec)
  }

  if (specs.isEmpty()) return RangeParseResult.Invalid
  // AndroidStreamReaderURLLoader::ParseRange only applies byte_range_ when ranges.size() == 1.
  if (specs.size > 1) return RangeParseResult.None
  if (total <= 0L) return RangeParseResult.Unsatisfiable

  val lastIndex = total - 1L
  return when (val single = specs[0]) {
    is ParsedSpec.Suffix -> {
      if (single.count <= 0L) RangeParseResult.Unsatisfiable
      else RangeParseResult.Single(maxOf(0L, total - single.count), lastIndex)
    }
    is ParsedSpec.OpenEnded -> {
      if (single.first >= total) RangeParseResult.Unsatisfiable
      else RangeParseResult.Single(single.first, lastIndex)
    }
    is ParsedSpec.Bounded -> {
      if (single.first >= total) RangeParseResult.Unsatisfiable
      else RangeParseResult.Single(single.first, minOf(single.last, lastIndex))
    }
  }
}

internal data class MediaResponsePlan(
  val statusCode: Int,
  val reasonPhrase: String,
  val mimeType: String,
  val headers: Map<String, String>,
  /** Non-null only for GET 200/206 responses backed by HcMediaInputStream. */
  val streamEndExclusive: Long?,
)

internal fun reasonPhraseFor(statusCode: Int): String = when (statusCode) {
  200 -> "OK"
  206 -> "Partial Content"
  400 -> "Bad Request"
  403 -> "Forbidden"
  404 -> "Not Found"
  405 -> "Method Not Allowed"
  410 -> "Gone"
  416 -> "Range Not Satisfiable"
  502 -> "Bad Gateway"
  503 -> "Service Unavailable"
  else -> "Error"
}

internal fun planMediaError(statusCode: Int): MediaResponsePlan = MediaResponsePlan(
  statusCode = statusCode,
  reasonPhrase = reasonPhraseFor(statusCode),
  mimeType = "text/plain",
  headers = mapOf("Cache-Control" to "no-store"),
  streamEndExclusive = null,
)

internal fun planMediaResponse(
  method: String?,
  mimeType: String,
  total: Long,
  rangeHeader: String?,
): MediaResponsePlan {
  val m = method?.uppercase()
  if (m != "GET" && m != "HEAD") {
    return MediaResponsePlan(
      statusCode = 405,
      reasonPhrase = reasonPhraseFor(405),
      mimeType = "text/plain",
      headers = mapOf("Allow" to "GET, HEAD", "Cache-Control" to "no-store"),
      streamEndExclusive = null,
    )
  }
  if (total <= 0L) return planMediaError(404)

  val isHead = m == "HEAD"
  return when (val parsed = parseHttpRange(rangeHeader, total)) {
    is RangeParseResult.Invalid, is RangeParseResult.Unsatisfiable -> MediaResponsePlan(
      statusCode = 416,
      reasonPhrase = reasonPhraseFor(416),
      mimeType = "text/plain",
      headers = mapOf(
        "Content-Range" to "bytes */$total",
        "Accept-Ranges" to "bytes",
        "Cache-Control" to "no-store",
      ),
      streamEndExclusive = null,
    )
    is RangeParseResult.None -> {
      val headers = linkedMapOf<String, String>()
      if (isHead) {
        headers["Content-Type"] = mimeType
        headers["Content-Length"] = total.toString()
      }
      headers["Accept-Ranges"] = "bytes"
      headers["Cache-Control"] = "no-store"
      MediaResponsePlan(
        statusCode = 200,
        reasonPhrase = reasonPhraseFor(200),
        mimeType = mimeType,
        headers = headers,
        streamEndExclusive = if (isHead) null else total,
      )
    }
    is RangeParseResult.Single -> {
      val length = parsed.last - parsed.first + 1L
      val headers = linkedMapOf<String, String>()
      if (isHead) {
        headers["Content-Type"] = mimeType
        headers["Content-Length"] = length.toString()
      }
      headers["Content-Range"] = "bytes ${parsed.first}-${parsed.last}/$total"
      headers["Accept-Ranges"] = "bytes"
      headers["Cache-Control"] = "no-store"
      MediaResponsePlan(
        statusCode = 206,
        reasonPhrase = reasonPhraseFor(206),
        mimeType = mimeType,
        headers = headers,
        streamEndExclusive = if (isHead) null else parsed.last + 1L,
      )
    }
  }
}

/** Backend chunk fetcher (JNI `Engine::media_range_with_cancel` in production, fake in JVM tests). */
internal interface HcMediaSource {
  @Throws(IOException::class)
  fun readChunk(start: Long, endInclusive: Long): ByteArray

  fun cancel()
}

/**
 * Lazy, seekable whole-file `InputStream` for Android WebView `WebResourceResponse`.
 * - `available()` reports `total` before `Seek`/`read` (for `VerifyRequestedRange`), then exact
 *   remaining bytes `(endExclusive - pos)` so Chromium reads in full pipe-sized transfers.
 * - `skip(n)` only adjusts `pos` without calling `source.readChunk`.
 * - `read()` pulls at most `chunkBytes` (default 1 MiB) at a time and stops at `endExclusive`.
 * - `close()` is lock-free and idempotent, immediately invoking `source.cancel()` to abort any
 *   in-flight hub read.
 */
internal class HcMediaInputStream(
  private val total: Long,
  private val endExclusive: Long,
  private val source: HcMediaSource,
  private val chunkBytes: Int = MEDIA_CHUNK_BYTES,
) : InputStream() {
  init {
    require(total > 0L) { "total must be positive" }
    require(endExclusive in 1L..total) { "endExclusive must be within 1..total" }
    require(chunkBytes > 0) { "chunkBytes must be positive" }
  }

  private val closed = AtomicBoolean(false)
  private val readLock = Any()

  @Volatile private var pos: Long = 0L
  @Volatile private var hasRead: Boolean = false

  // Guarded by readLock
  private var buf: ByteArray? = null
  private var bufOffset: Long = 0L
  private var bufLen: Int = 0

  override fun available(): Int {
    if (closed.get()) return 0
    val rem = if (!hasRead && pos == 0L) total else (endExclusive - pos).coerceAtLeast(0L)
    return rem.coerceAtMost(Int.MAX_VALUE.toLong()).toInt()
  }

  override fun skip(n: Long): Long {
    if (closed.get()) throw IOException("Stream closed")
    if (n <= 0L) return 0L
    synchronized(readLock) {
      if (closed.get()) throw IOException("Stream closed")
      val remaining = (endExclusive - pos).coerceAtLeast(0L)
      // Cap single skip to Int.MAX_VALUE: Chromium InputStream::Skip truncates Java long to int.
      val step = minOf(n, remaining, Int.MAX_VALUE.toLong())
      pos += step
      if (buf != null && pos >= bufOffset + bufLen) {
        buf = null
        bufLen = 0
      }
      return step
    }
  }

  override fun read(): Int {
    val one = ByteArray(1)
    val n = read(one, 0, 1)
    return if (n < 0) -1 else (one[0].toInt() and 0xFF)
  }

  override fun read(b: ByteArray, off: Int, len: Int): Int {
    if (off < 0 || len < 0 || len > b.size - off) throw IndexOutOfBoundsException()
    if (closed.get()) throw IOException("Stream closed")
    if (len == 0) return 0

    synchronized(readLock) {
      try {
        if (closed.get()) throw IOException("Stream closed")
        hasRead = true
        if (pos >= endExclusive) {
          buf = null
          bufLen = 0
          return -1
        }

        val current = buf
        if (current != null && pos >= bufOffset && pos < bufOffset + bufLen) {
          val inBufPos = (pos - bufOffset).toInt()
          val inBufAvail = bufLen - inBufPos
          val rangeLeft = (endExclusive - pos).coerceAtMost(len.toLong()).toInt()
          val toCopy = minOf(inBufAvail, rangeLeft)
          System.arraycopy(current, inBufPos, b, off, toCopy)
          pos += toCopy
          if (pos >= bufOffset + bufLen) {
            buf = null
            bufLen = 0
          }
          return toCopy
        }

        // Release old chunk before fetching next so peak heap stays <= chunkBytes.
        buf = null
        bufLen = 0
        val fetchStart = pos
        val fetchEnd = minOf(fetchStart + chunkBytes.toLong() - 1L, endExclusive - 1L)
        val fetched = source.readChunk(fetchStart, fetchEnd)
        if (closed.get()) throw IOException("Stream closed")
        if (fetched.isEmpty()) {
          throw IOException("Unexpected EOF from hcmedia source at $fetchStart of $endExclusive")
        }
        val maxAllowed = (fetchEnd - fetchStart + 1L).toInt()
        if (fetched.size > maxAllowed) {
          throw IOException("hcmedia source returned ${fetched.size} bytes, expected at most $maxAllowed")
        }

        val toCopy = minOf(len, fetched.size)
        System.arraycopy(fetched, 0, b, off, toCopy)
        pos += toCopy
        if (toCopy < fetched.size) {
          buf = fetched
          bufOffset = fetchStart
          bufLen = fetched.size
        }
        return toCopy
      } finally {
        if (closed.get()) {
          buf = null
          bufLen = 0
        }
      }
    }
  }

  override fun close() {
    if (closed.compareAndSet(false, true)) {
      source.cancel()
    }
  }
}
