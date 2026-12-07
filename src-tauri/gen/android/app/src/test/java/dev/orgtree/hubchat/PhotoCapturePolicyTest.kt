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

      val draftOldDir = File(root, "draft-kept-old").apply { mkdirs() }
      File(draftOldDir, "photo-20261205-100000.jpg").apply {
        writeBytes(byteArrayOf(9, 10, 11, 12))
        setLastModified(now - PhotoCapturePolicy.STALE_MAX_AGE_MS - 10_000L)
      }

      val freshDir = File(root, "fresh-dir").apply { mkdirs() }
      val freshFile = File(freshDir, "photo-20261207-115900.jpg").apply {
        writeBytes(byteArrayOf(5, 6, 7, 8))
        setLastModified(now - 60_000L)
      }
      assertTrue(freshFile.exists())

      PhotoCapturePolicy.sweepStale(root, now, protectedDirs = setOf("active-inflight", "draft-kept-old"))

      assertFalse("empty stub removed", emptyStub.exists())
      assertFalse("expired unreferenced dir removed", oldDir.exists())
      assertTrue("in-flight dir preserved", activeEmpty.exists())
      assertTrue("old dir still referenced by unsent draft preserved", draftOldDir.exists())
      assertTrue("fresh dir preserved", freshDir.exists())
    } finally {
      root.deleteRecursively()
    }
  }

  @Test fun dedicatedCameraAuthorityAndUriParsingRejectLegacyProviderAndTraversal() {
    assertEquals("dev.orgtree.hubchat.camera", PhotoCapturePolicy.cameraAuthority("dev.orgtree.hubchat"))
    assertEquals("dev.orgtree.hubchat.test.camera", PhotoCapturePolicy.cameraAuthority("dev.orgtree.hubchat.test"))

    assertEquals(
      "abc123",
      PhotoCapturePolicy.parseCameraCaptureDirName(
        "content://dev.orgtree.hubchat.camera/camera/abc123/photo-20261207-143025.jpg",
        "dev.orgtree.hubchat",
      ),
    )
    assertEquals(
      "def456",
      PhotoCapturePolicy.parseCameraCaptureDirName(
        "content://dev.orgtree.hubchat.test.camera/camera/def456/photo-20261207-143025.jpg",
        "dev.orgtree.hubchat.test",
      ),
    )
    assertNull(
      "legacy broad .fileprovider URI must not match camera authority",
      PhotoCapturePolicy.parseCameraCaptureDirName(
        "content://dev.orgtree.hubchat.fileprovider/camera/abc123/photo-20261207-143025.jpg",
        "dev.orgtree.hubchat",
      ),
    )
    assertNull(
      "release package must not match .test camera authority",
      PhotoCapturePolicy.parseCameraCaptureDirName(
        "content://dev.orgtree.hubchat.test.camera/camera/abc123/photo-20261207-143025.jpg",
        "dev.orgtree.hubchat",
      ),
    )
    assertNull(
      "path traversal must be rejected",
      PhotoCapturePolicy.parseCameraCaptureDirName(
        "content://dev.orgtree.hubchat.camera/camera/../downloads/photo.jpg",
        "dev.orgtree.hubchat",
      ),
    )
    assertNull(
      "user gallery URI must be rejected",
      PhotoCapturePolicy.parseCameraCaptureDirName(
        "content://com.android.providers.media.documents/document/image:42",
        "dev.orgtree.hubchat",
      ),
    )
  }

  @Test fun releaseCaptureDirDeletesUnreferencedImmediatelyAndPreservesUnsentDraftCapture() {
    val root = Files.createTempDirectory("hubchat-photo-release-").toFile()
    try {
      val sentDir = File(root, "sent123").apply { mkdirs() }
      val sentFile = File(sentDir, "photo-20261207-143025.jpg").apply { writeBytes(byteArrayOf(1, 2, 3)) }
      val draftDir = File(root, "draft456").apply { mkdirs() }
      val draftFile = File(draftDir, "photo-20261207-143026.jpg").apply { writeBytes(byteArrayOf(4, 5, 6)) }

      // Capture still referenced by an unsent draft is never deleted on release
      assertFalse(PhotoCapturePolicy.releaseCaptureDir(root, "draft456", protectedDirs = setOf("draft456")))
      assertTrue("unsent draft capture remains on disk", draftFile.exists())

      // Unreferenced capture is deleted immediately once send staging owns its copy
      assertTrue(PhotoCapturePolicy.releaseCaptureDir(root, "sent123", protectedDirs = setOf("draft456")))
      assertFalse("staged capture dir removed immediately", sentDir.exists())
      assertFalse("staged capture file removed immediately", sentFile.exists())
      assertTrue("unsent draft capture still untouched", draftFile.exists())
    } finally {
      root.deleteRecursively()
    }
  }
}
