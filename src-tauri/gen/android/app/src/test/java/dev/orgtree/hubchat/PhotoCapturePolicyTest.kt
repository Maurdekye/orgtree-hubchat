package dev.orgtree.hubchat

import org.junit.Assert.*
import org.junit.Test
import java.io.File
import java.nio.file.Files
import java.util.Calendar
import java.util.GregorianCalendar

class PhotoCapturePolicyTest {
  @Test fun photoFileNameFormatsLocalTimestampWithAsciiDigits() {
    val cal = GregorianCalendar(2026, Calendar.DECEMBER, 7, 9, 5, 3)
    assertEquals("photo-20261207-090503.jpg", PhotoCapturePolicy.photoFileName(cal))
    val cal2 = GregorianCalendar(2026, Calendar.JANUARY, 15, 23, 59, 59)
    assertEquals("photo-20260115-235959.jpg", PhotoCapturePolicy.photoFileName(cal2))
  }

  @Test fun cameraPermissionIsRequestedOnlyWhenManifestDeclaresItAndNotYetGranted() {
    assertTrue(PhotoCapturePolicy.needsCameraPermission(manifestDeclaresCamera = true, alreadyGranted = false))
    assertFalse(PhotoCapturePolicy.needsCameraPermission(manifestDeclaresCamera = true, alreadyGranted = true))
    assertFalse(PhotoCapturePolicy.needsCameraPermission(manifestDeclaresCamera = false, alreadyGranted = false))
    assertFalse(PhotoCapturePolicy.needsCameraPermission(manifestDeclaresCamera = false, alreadyGranted = true))
    assertEquals(
      "Camera access is off. Allow it in Android settings to take photos.",
      PhotoCapturePolicy.CAMERA_DENIED_ERROR,
    )
  }

  @Test fun sweepStaleRemovesEmptyAndExpiredDirsWhileKeepingFreshAndActive() {
    val root = Files.createTempDirectory("hubchat-photo-sweep-").toFile()
    try {
      val now = 1_800_000_000_000L
      val emptyStub = File(root, "empty-stub").apply { mkdirs() }
      File(emptyStub, "photo-20261207-120000.jpg").writeBytes(ByteArray(0))

      val activeEmpty = File(root, "active-inflight").apply { mkdirs() }
      File(activeEmpty, "photo-20261207-120001.jpg").writeBytes(ByteArray(0))

      val oldDir = File(root, "old-dir").apply { mkdirs() }
      val oldFile = File(oldDir, "photo-20261206-110000.jpg").apply {
        writeBytes(byteArrayOf(1, 2, 3, 4))
        setLastModified(now - PhotoCapturePolicy.STALE_MAX_AGE_MS - 1_000L)
      }
      assertTrue(oldFile.exists())

      val freshDir = File(root, "fresh-dir").apply { mkdirs() }
      val freshFile = File(freshDir, "photo-20261207-115900.jpg").apply {
        writeBytes(byteArrayOf(5, 6, 7, 8))
        setLastModified(now - 60_000L)
      }
      assertTrue(freshFile.exists())

      PhotoCapturePolicy.sweepStale(root, now, activeDirName = "active-inflight")

      assertFalse("empty stub removed", emptyStub.exists())
      assertFalse("expired dir removed", oldDir.exists())
      assertTrue("in-flight dir preserved", activeEmpty.exists())
      assertTrue("fresh dir preserved", freshDir.exists())
    } finally {
      root.deleteRecursively()
    }
  }
}
