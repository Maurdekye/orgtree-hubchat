package dev.orgtree.hubchat

import org.junit.Assert.*
import org.junit.Test
import java.io.ByteArrayOutputStream
import java.io.IOException
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicInteger
import java.util.concurrent.atomic.AtomicReference

/**
 * Unit tests for Android's in-process hcmedia stream and response planner (MediaStream.kt),
 * designed against Chromium's AndroidStreamReaderURLLoader / InputStreamReader / InputStream
 * contract (chromium/src@479142918b08fa4bf6b7dc65948bc27296d6abd3):
 *   - components/embedder_support/android/util/android_stream_reader_url_loader.cc
 *   - components/embedder_support/android/util/input_stream_reader.cc
 *   - components/embedder_support/android/util/input_stream.cc
 *   - components/embedder_support/android/util/response_delegate_impl.cc
 *   - third_party/blink/renderer/platform/media/resource_multi_buffer_data_provider.cc
 */
class MediaStreamTest {

  private class FakeSource(
    private val data: ByteArray,
    private val maxReturnBytes: Int = Int.MAX_VALUE,
    private val onRead: ((Long, Long) -> Unit)? = null,
    private val failAt: ((Long, Long) -> IOException?)? = null,
  ) : HcMediaSource {
    val reads = mutableListOf<LongRange>()
    val cancels = AtomicInteger(0)

    override fun readChunk(start: Long, endInclusive: Long): ByteArray {
      reads.add(start..endInclusive)
      onRead?.invoke(start, endInclusive)
      failAt?.invoke(start, endInclusive)?.let { throw it }
      if (start < 0 || start >= data.size.toLong() || endInclusive < start) {
        return ByteArray(0)
      }
      val end = minOf(endInclusive, data.size.toLong() - 1)
      val count = minOf((end - start + 1).toInt(), maxReturnBytes)
      return data.copyOfRange(start.toInt(), start.toInt() + count)
    }

    override fun cancel() {
      cancels.incrementAndGet()
    }
  }

  private fun patternedBytes(size: Int): ByteArray = ByteArray(size) { i -> ((i * 31 + 7) and 0xFF).toByte() }

  private fun readAll(stream: HcMediaInputStream, step: Int = 4096): ByteArray {
    val out = ByteArrayOutputStream()
    val buf = ByteArray(step)
    while (true) {
      val n = stream.read(buf, 0, buf.size)
      if (n < 0) break
      out.write(buf, 0, n)
    }
    return out.toByteArray()
  }

  /**
   * Simulates Chromium's AndroidStreamReaderURLLoader + InputStreamReader + InputStream:
   *  1. ParseRange (single range only; multi-range leaves byteRange unset)
   *  2. VerifyRequestedRange: calls available() -> ComputeBounds(size) -> expectedContentSize
   *  3. SkipToRequestedRange: if first > 0, loops skip() until remaining == 0 (fails on <= 0)
   *  4. HeadersComplete: sets Content-Length = expectedContentSize, Content-Type = mimeType,
   *     replaces status line from response, appends responseHeaders
   *  5. ReadRawData loop: reads using 4096-byte JNI chunks until EOF, then closes stream
   */
  private data class SimulatedResult(
    val statusCode: Int,
    val contentLength: Long?,
    val headers: Map<String, List<String>>,
    val body: ByteArray,
  )

  private fun simulateChromiumLoader(
    plan: MediaResponsePlan,
    stream: HcMediaInputStream?,
    rangeHeader: String?,
  ): SimulatedResult {
    // 1. ParseRange (android_stream_reader_url_loader.cc:539-560)
    val parsed = parseHttpRange(rangeHeader, Long.MAX_VALUE) // syntax check only
    if (parsed is RangeParseResult.Invalid) {
      throw IllegalStateException("ERR_REQUEST_RANGE_NOT_SATISFIABLE")
    }

    val headers = linkedMapOf<String, MutableList<String>>()
    fun setHeader(k: String, v: String) { headers[k.lowercase()] = mutableListOf(v) }
    fun addHeader(k: String, v: String) { headers.computeIfAbsent(k.lowercase()) { mutableListOf() }.add(v) }

    if (stream == null) {
      // OnInputStreamOpened -> !input_stream -> HeadersComplete(404) -> AppendResponseHeaders
      for ((k, v) in plan.headers) addHeader(k, v)
      val cl = headers["content-length"]?.firstOrNull()?.toLongOrNull()
      return SimulatedResult(plan.statusCode, cl, headers, ByteArray(0))
    }

    try {
      // 2. VerifyRequestedRange (input_stream_reader.cc:48-68)
      val avail = stream.available()
      assertTrue("available() must report positive file size before Seek", avail > 0)
      val bounds = when (val r = parseHttpRange(rangeHeader, avail.toLong())) {
        is RangeParseResult.None -> 0L..(avail.toLong() - 1)
        is RangeParseResult.Single -> r.first..r.last
        is RangeParseResult.Invalid -> throw IllegalStateException("ERR_REQUEST_RANGE_NOT_SATISFIABLE")
        is RangeParseResult.Unsatisfiable -> throw IllegalStateException("ERR_REQUEST_RANGE_NOT_SATISFIABLE")
      }
      val expectedContentSize = bounds.last - bounds.first + 1

      // 3. SkipToRequestedRange (input_stream_reader.cc:70-90)
      if (bounds.first > 0) {
        var remaining = bounds.first
        while (remaining > 0) {
          val skipped = stream.skip(remaining)
          if (skipped <= 0) throw IllegalStateException("ERR_REQUEST_RANGE_NOT_SATISFIABLE on skip")
          assertTrue("skip() must never return > requested", skipped <= remaining)
          assertTrue("skip() must fit in signed int32 (input_stream.cc:95)", skipped <= Int.MAX_VALUE.toLong())
          remaining -= skipped
        }
      }

      // 4. HeadersComplete (android_stream_reader_url_loader.cc:303-325)
      setHeader("Content-Length", expectedContentSize.toString())
      setHeader("Content-Type", plan.mimeType)
      for ((k, v) in plan.headers) addHeader(k, v)

      // 5. ReadRawData loop (input_stream.cc:121-168)
      val out = ByteArrayOutputStream()
      val buf = ByteArray(4096)
      while (true) {
        val nextAvail = stream.available()
        val reqLen = if (nextAvail > 1) minOf(nextAvail, buf.size) else minOf(2048, buf.size)
        val n = stream.read(buf, 0, reqLen)
        if (n < 0) break
        if (n == 0) continue
        out.write(buf, 0, n)
      }
      return SimulatedResult(plan.statusCode, expectedContentSize, headers, out.toByteArray())
    } finally {
      stream.close()
    }
  }

  @Test fun interceptsOnlyHcMediaHostWithGetOrHead() {
    assertTrue(isHcMediaRequest("http", "hcmedia.localhost", "GET"))
    assertTrue(isHcMediaRequest("https", "HCMEDIA.LOCALHOST", "HEAD"))
    assertTrue(isHcMediaRequest("http", "hcmedia.localhost", "POST")) // handled as 405, not passed to wry
    assertFalse(isHcMediaRequest("http", "tauri.localhost", "GET"))
    assertFalse(isHcMediaRequest("https", "example.com", "GET"))
    assertFalse(isHcMediaRequest("file", "hcmedia.localhost", "GET"))
    assertFalse(isHcMediaRequest(null, "hcmedia.localhost", "GET"))
    assertFalse(isHcMediaRequest("http", null, "GET"))
  }

  @Test fun skipMovesOffsetLazilyWithoutReadingBytesAndClampsProperly() {
    val data = patternedBytes(100)
    val source = FakeSource(data)
    val stream = HcMediaInputStream(total = 100L, endExclusive = 100L, source = source, chunkBytes = 16)

    // No reads before or during skip
    assertEquals(100, stream.available())
    assertEquals(0L, stream.skip(0))
    assertEquals(0L, stream.skip(-10))
    assertEquals(40L, stream.skip(40))
    assertEquals(20L, stream.skip(20))
    assertTrue("skip() must not trigger any chunk reads", source.reads.isEmpty())
    assertEquals(40, stream.available())

    // Now read starts at offset 60 in bounded 16-byte chunks
    val tail = readAll(stream, step = 10)
    assertArrayEquals(data.copyOfRange(60, 100), tail)
    assertEquals(listOf(60L..75L, 76L..91L, 92L..99L), source.reads)
    assertEquals(0L, stream.skip(50))
    stream.close()
  }

  @Test fun skipInsideBufferedChunkReusesBufferAndPastChunkDropsIt() {
    val data = patternedBytes(64)
    val source = FakeSource(data)
    val stream = HcMediaInputStream(total = 64L, endExclusive = 64L, source = source, chunkBytes = 16)

    // Read 4 bytes -> pulls chunk [0..15]
    val first = ByteArray(4)
    assertEquals(4, stream.read(first, 0, 4))
    assertArrayEquals(data.copyOfRange(0, 4), first)
    assertEquals(listOf(0L..15L), source.reads)

    // Skip 4 bytes within [0..15] -> pos becomes 8, reuses existing buffer
    assertEquals(4L, stream.skip(4))
    val mid = ByteArray(4)
    assertEquals(4, stream.read(mid, 0, 4))
    assertArrayEquals(data.copyOfRange(8, 12), mid)
    assertEquals("in-buffer skip must not re-fetch", 1, source.reads.size)

    // Skip 20 bytes past [0..15] -> pos becomes 32, drops old buffer, next read fetches [32..47]
    assertEquals(20L, stream.skip(20))
    val after = ByteArray(4)
    assertEquals(4, stream.read(after, 0, 4))
    assertArrayEquals(data.copyOfRange(32, 36), after)
    assertEquals(listOf(0L..15L, 32L..47L), source.reads)
    stream.close()
  }

  @Test fun openEndedRangeCrossesMultipleChunksThroughChromiumLoader() {
    val total = 3 * 1024 * 1024 + 1234 // > 3 MiB
    val data = patternedBytes(total)
    val source = FakeSource(data)

    // Request 1: bytes=0-
    val plan0 = planMediaResponse("GET", "video/mp4", total.toLong(), "bytes=0-")
    assertEquals(206, plan0.statusCode)
    assertEquals("Partial Content", plan0.reasonPhrase)
    assertEquals("bytes 0-${total - 1}/$total", plan0.headers["Content-Range"])
    assertEquals("bytes", plan0.headers["Accept-Ranges"])
    assertEquals("no-store", plan0.headers["Cache-Control"])
    assertFalse("GET must not duplicate Content-Length (Chromium sets it from Seek)", plan0.headers.containsKey("Content-Length"))
    assertFalse("GET must not duplicate Content-Type (Chromium sets it from mimeType)", plan0.headers.containsKey("Content-Type"))

    val s0 = HcMediaInputStream(total.toLong(), plan0.streamEndExclusive!!, source, chunkBytes = 1024 * 1024)
    val res0 = simulateChromiumLoader(plan0, s0, "bytes=0-")
    assertEquals(206, res0.statusCode)
    assertEquals(total.toLong(), res0.contentLength)
    assertEquals(listOf(total.toString()), res0.headers["content-length"])
    assertEquals(listOf("video/mp4"), res0.headers["content-type"])
    assertArrayEquals(data, res0.body)
    assertEquals(4, source.reads.size)
    assertEquals(0L..1048575L, source.reads[0])
    assertEquals(1048576L..2097151L, source.reads[1])
    assertEquals(2097152L..3145727L, source.reads[2])
    assertEquals(3145728L..(total - 1).toLong(), source.reads[3])

    // Request 2: bytes=1048576- (exact scenario that froze in v1.7.5!)
    val source2 = FakeSource(data)
    val plan1 = planMediaResponse("GET", "video/mp4", total.toLong(), "bytes=1048576-")
    assertEquals(206, plan1.statusCode)
    assertEquals("bytes 1048576-${total - 1}/$total", plan1.headers["Content-Range"])
    val s1 = HcMediaInputStream(total.toLong(), plan1.streamEndExclusive!!, source2, chunkBytes = 1024 * 1024)
    val res1 = simulateChromiumLoader(plan1, s1, "bytes=1048576-")
    assertEquals(206, res1.statusCode)
    assertEquals((total - 1048576).toLong(), res1.contentLength)
    assertArrayEquals(data.copyOfRange(1048576, total), res1.body)
    assertEquals(3, source2.reads.size)
    assertEquals(1048576L..2097151L, source2.reads[0])
    assertEquals(1, source2.cancels.get())
  }

  @Test fun midFileBoundedAndSuffixRangesStopExactlyAtEnd() {
    val data = patternedBytes(200)

    // Mid-file bounded crossing 16-byte chunks: bytes=10-45 (36 bytes)
    val srcMid = FakeSource(data)
    val planMid = planMediaResponse("GET", "video/mp4", 200L, "bytes=10-45")
    assertEquals(206, planMid.statusCode)
    assertEquals("bytes 10-45/200", planMid.headers["Content-Range"])
    val resMid = simulateChromiumLoader(
      planMid,
      HcMediaInputStream(200L, planMid.streamEndExclusive!!, srcMid, chunkBytes = 16),
      "bytes=10-45",
    )
    assertEquals(36L, resMid.contentLength)
    assertArrayEquals(data.copyOfRange(10, 46), resMid.body)
    assertEquals(listOf(10L..25L, 26L..41L, 42L..45L), srcMid.reads)

    // Bounded range starting at 0 (Chromium skips skip()): bytes=0-0 (1 byte)
    val srcOne = FakeSource(data)
    val planOne = planMediaResponse("GET", "video/mp4", 200L, "bytes=0-0")
    val resOne = simulateChromiumLoader(
      planOne,
      HcMediaInputStream(200L, planOne.streamEndExclusive!!, srcOne, chunkBytes = 16),
      "bytes=0-0",
    )
    assertEquals(1L, resOne.contentLength)
    assertArrayEquals(data.copyOfRange(0, 1), resOne.body)
    assertEquals(listOf(0L..0L), srcOne.reads)

    // Bounded range with end past EOF: bytes=190-99999 -> clamped to 190-199
    val srcClamp = FakeSource(data)
    val planClamp = planMediaResponse("GET", "video/mp4", 200L, "bytes=190-99999")
    assertEquals("bytes 190-199/200", planClamp.headers["Content-Range"])
    val resClamp = simulateChromiumLoader(
      planClamp,
      HcMediaInputStream(200L, planClamp.streamEndExclusive!!, srcClamp, chunkBytes = 16),
      "bytes=190-99999",
    )
    assertArrayEquals(data.copyOfRange(190, 200), resClamp.body)

    // Suffix range (non-faststart MP4 moov tail probe): bytes=-25
    val srcSuffix = FakeSource(data)
    val planSuffix = planMediaResponse("GET", "video/mp4", 200L, "bytes=-25")
    assertEquals(206, planSuffix.statusCode)
    assertEquals("bytes 175-199/200", planSuffix.headers["Content-Range"])
    val resSuffix = simulateChromiumLoader(
      planSuffix,
      HcMediaInputStream(200L, planSuffix.streamEndExclusive!!, srcSuffix, chunkBytes = 16),
      "bytes=-25",
    )
    assertEquals(25L, resSuffix.contentLength)
    assertArrayEquals(data.copyOfRange(175, 200), resSuffix.body)
    assertEquals(listOf(175L..190L, 191L..199L), srcSuffix.reads)
  }

  @Test fun noRangeAndMultiRangeReturn200FullStream() {
    val data = patternedBytes(50)

    for (hdr in listOf(null, "bytes=0-4, 10-14")) {
      val src = FakeSource(data)
      val plan = planMediaResponse("GET", "video/webm", 50L, hdr)
      assertEquals("header=$hdr", 200, plan.statusCode)
      assertEquals("OK", plan.reasonPhrase)
      assertFalse(plan.headers.containsKey("Content-Range"))
      assertEquals("bytes", plan.headers["Accept-Ranges"])
      val res = simulateChromiumLoader(
        plan,
        HcMediaInputStream(50L, plan.streamEndExclusive!!, src, chunkBytes = 16),
        hdr,
      )
      assertEquals(200, res.statusCode)
      assertEquals(50L, res.contentLength)
      assertArrayEquals(data, res.body)
    }
  }

  @Test fun headRequestsReturnNullBodyWithExplicitContentHeadersAndZeroReads() {
    val planFull = planMediaResponse("HEAD", "video/mp4", 5000L, null)
    assertEquals(200, planFull.statusCode)
    assertNull(planFull.streamEndExclusive)
    assertEquals("video/mp4", planFull.headers["Content-Type"])
    assertEquals("5000", planFull.headers["Content-Length"])
    assertEquals("bytes", planFull.headers["Accept-Ranges"])

    val planPart = planMediaResponse("HEAD", "video/mp4", 5000L, "bytes=100-199")
    assertEquals(206, planPart.statusCode)
    assertNull(planPart.streamEndExclusive)
    assertEquals("video/mp4", planPart.headers["Content-Type"])
    assertEquals("100", planPart.headers["Content-Length"])
    assertEquals("bytes 100-199/5000", planPart.headers["Content-Range"])
  }

  @Test fun invalidOrUnsatisfiableRangesAndUnsupportedMethodsReturnNullBodyErrorPlans() {
    for (bad in listOf("bytes=200-", "bytes=250-300", "bytes=10-5", "bytes=-0", "bytes=abc-", "items=0-9")) {
      val plan = planMediaResponse("GET", "video/mp4", 200L, bad)
      assertEquals("range=$bad", 416, plan.statusCode)
      assertNull("416 must return null stream so Chromium skips Seek()", plan.streamEndExclusive)
      assertEquals("bytes */200", plan.headers["Content-Range"])
      assertEquals("bytes", plan.headers["Accept-Ranges"])
    }

    val methodBad = planMediaResponse("POST", "video/mp4", 200L, null)
    assertEquals(405, methodBad.statusCode)
    assertNull(methodBad.streamEndExclusive)

    for (code in listOf(403, 404, 410, 502, 503)) {
      val errPlan = planMediaError(code)
      assertEquals(code, errPlan.statusCode)
      assertNull(errPlan.streamEndExclusive)
      assertEquals("no-store", errPlan.headers["Cache-Control"])
    }
  }

  @Test fun eofUnsignedSingleByteReadAndBoundsValidation() {
    val data = byteArrayOf(0x00, 0x7F, 0x80.toByte(), 0xFF.toByte())
    val stream = HcMediaInputStream(4L, 4L, FakeSource(data), chunkBytes = 2)

    assertEquals(0, stream.read())
    assertEquals(0x7F, stream.read())
    assertEquals(0x80, stream.read())
    assertEquals(0xFF, stream.read()) // must NOT be -1!
    assertEquals(-1, stream.read())
    assertEquals(-1, stream.read()) // repeated EOF stays -1

    val buf = ByteArray(4)
    assertEquals(0, stream.read(buf, 0, 0))
    assertEquals(-1, stream.read(buf, 0, 4))

    try {
      stream.read(buf, -1, 2)
      fail("expected IndexOutOfBoundsException")
    } catch (_: IndexOutOfBoundsException) {
    }
    try {
      stream.read(buf, 3, 2)
      fail("expected IndexOutOfBoundsException")
    } catch (_: IndexOutOfBoundsException) {
    }
    stream.close()
  }

  @Test fun closeCancelsOnceBlocksSubsequentReadsAndInterruptsConcurrentFetch() {
    val started = CountDownLatch(1)
    val unblock = CountDownLatch(1)
    val cancelled = AtomicInteger(0)

    val blockingSource = object : HcMediaSource {
      override fun readChunk(start: Long, endInclusive: Long): ByteArray {
        started.countDown()
        unblock.await(5, TimeUnit.SECONDS)
        throw IOException("cancelled")
      }

      override fun cancel() {
        cancelled.incrementAndGet()
        unblock.countDown()
      }
    }

    val stream = HcMediaInputStream(1000L, 1000L, blockingSource, chunkBytes = 64)
    val caught = AtomicReference<Throwable?>(null)
    val reader = Thread {
      try {
        stream.read(ByteArray(16), 0, 16)
      } catch (t: Throwable) {
        caught.set(t)
      }
    }
    reader.start()
    assertTrue("reader entered readChunk", started.await(2, TimeUnit.SECONDS))

    stream.close()
    stream.close() // idempotent
    reader.join(2000)
    assertFalse("reader must unblock promptly after close()", reader.isAlive)
    assertTrue("in-flight read must fail with IOException on close", caught.get() is IOException)
    assertEquals("cancel() called exactly once", 1, cancelled.get())
    assertEquals(0, stream.available())

    try {
      stream.read()
      fail("read() after close() must throw IOException")
    } catch (_: IOException) {
    }
  }

  @Test fun sourceErrorsAndPrematureEmptyChunksPropagateAsIOException() {
    val data = patternedBytes(32)
    val failing = FakeSource(data, failAt = { start, _ -> if (start >= 16) IOException("hub 502") else null })
    val s1 = HcMediaInputStream(32L, 32L, failing, chunkBytes = 16)
    val buf = ByteArray(16)
    assertEquals(16, s1.read(buf, 0, 16))
    try {
      s1.read(buf, 0, 16)
      fail("expected IOException from failing second chunk")
    } catch (e: IOException) {
      assertTrue(e.message!!.contains("502"))
    }
    s1.close()

    val emptyShort = FakeSource(ByteArray(0))
    val s2 = HcMediaInputStream(32L, 32L, emptyShort, chunkBytes = 16)
    try {
      s2.read(buf, 0, 16)
      fail("expected IOException on empty chunk before endExclusive")
    } catch (_: IOException) {
    }
    s2.close()

    // Short non-empty chunk (< requested) is handled seamlessly by advancing pos
    val shortChunks = FakeSource(data, maxReturnBytes = 5)
    val s3 = HcMediaInputStream(32L, 32L, shortChunks, chunkBytes = 16)
    assertArrayEquals(data, readAll(s3, step = 11))
    s3.close()
  }
}
