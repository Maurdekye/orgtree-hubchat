// Unit & contract tests for "Take a photo" in Hubchat's composer attachments list
// (Android app + Hubchat Web installed on a phone; docket hubchat-android-take-a-photo-entry-in-the-attach).
import assert from "node:assert/strict";
import { existsSync, readFileSync } from "node:fs";
import { test } from "node:test";

const repoFile = (rel: string) => new URL("../" + rel, import.meta.url);
const readRepo = (rel: string) => readFileSync(repoFile(rel), "utf8");

async function loadPhotoModule() {
  const url = repoFile("src/lib/photo.ts");
  assert.ok(existsSync(url), "src/lib/photo.ts must exist");
  return await import(url.href);
}

function makeEnv(opts: {
  standalone?: boolean;
  fullscreen?: boolean;
  iosStandalone?: boolean;
  coarse?: boolean;
  ua?: string;
  uaMobile?: boolean;
}) {
  return {
    matchMedia: (q: string) => ({
      matches:
        (q === "(display-mode: standalone)" && !!opts.standalone) ||
        (q === "(display-mode: fullscreen)" && !!opts.fullscreen) ||
        (q === "(pointer: coarse)" && !!opts.coarse),
    }),
    navigator: {
      standalone: opts.iosStandalone,
      userAgent: opts.ua ?? "",
      userAgentData: typeof opts.uaMobile === "boolean" ? { mobile: opts.uaMobile } : undefined,
    },
  };
}

test("canTakePhoto enables entry only on Android app and Hubchat Web installed on a phone", async () => {
  const { canTakePhoto } = await loadPhotoModule();

  // Native apps
  assert.equal(canTakePhoto("android", false), true, "Android app shows Take a photo");
  assert.equal(canTakePhoto("desktop", false), false, "Windows/desktop app hides Take a photo");

  // Hubchat Web: desktop browser tab & installed desktop PWA (even touchscreen)
  assert.equal(
    canTakePhoto("desktop", true, makeEnv({ ua: "Mozilla/5.0 (Windows NT 10.0; Win64; x64) Chrome/131.0.0.0", uaMobile: false })),
    false,
    "desktop browser tab hides Take a photo",
  );
  assert.equal(
    canTakePhoto("desktop", true, makeEnv({ standalone: true, ua: "Mozilla/5.0 (Windows NT 10.0; Win64; x64) Chrome/131.0.0.0", uaMobile: false })),
    false,
    "installed desktop PWA hides Take a photo",
  );
  assert.equal(
    canTakePhoto("desktop", true, makeEnv({ standalone: true, coarse: true, ua: "Mozilla/5.0 (Windows NT 10.0; Win64; x64) Chrome/131.0.0.0", uaMobile: false })),
    false,
    "installed desktop touchscreen PWA hides Take a photo",
  );
  assert.equal(
    canTakePhoto("android", true, makeEnv({ standalone: true, coarse: false, ua: "Mozilla/5.0 (Windows NT 10.0; Win64; x64) Chrome/131.0.0.0", uaMobile: false })),
    false,
    "narrow installed desktop PWA hides Take a photo",
  );

  // Hubchat Web: plain phone browser tab (NOT installed)
  assert.equal(
    canTakePhoto("android", true, makeEnv({ coarse: true, ua: "Mozilla/5.0 (Linux; Android 15; Pixel 8) AppleWebKit/537.36 Mobile Safari/537.36", uaMobile: true })),
    false,
    "plain Android phone browser tab hides Take a photo",
  );
  assert.equal(
    canTakePhoto("android", true, makeEnv({ coarse: true, ua: "Mozilla/5.0 (iPhone; CPU iPhone OS 18_0 like Mac OS X) AppleWebKit/605.1.15 Mobile/15E148 Safari/604.1" })),
    false,
    "plain iPhone browser tab hides Take a photo",
  );

  // Hubchat Web: installed on a phone (standalone, fullscreen, or iOS navigator.standalone)
  assert.equal(
    canTakePhoto("android", true, makeEnv({ standalone: true, coarse: true, ua: "Mozilla/5.0 (Linux; Android 15; Pixel 8) AppleWebKit/537.36 Mobile Safari/537.36", uaMobile: true })),
    true,
    "installed standalone Android phone PWA shows Take a photo",
  );
  assert.equal(
    canTakePhoto("android", true, makeEnv({ fullscreen: true, coarse: true, ua: "Mozilla/5.0 (Linux; Android 15; Pixel 8) AppleWebKit/537.36 Mobile Safari/537.36", uaMobile: true })),
    true,
    "installed fullscreen Android phone PWA shows Take a photo",
  );
  assert.equal(
    canTakePhoto("android", true, makeEnv({ standalone: true, coarse: true, ua: "Mozilla/5.0 (Android 15; Mobile; rv:130.0) Gecko/130.0 Firefox/130.0" })),
    true,
    "installed standalone mobile Firefox PWA (no userAgentData) shows Take a photo",
  );
  assert.equal(
    canTakePhoto("android", true, makeEnv({ iosStandalone: true, coarse: true, ua: "Mozilla/5.0 (iPhone; CPU iPhone OS 18_0 like Mac OS X) AppleWebKit/605.1.15 Mobile/15E148" })),
    true,
    "installed iPhone Home Screen PWA shows Take a photo",
  );
  assert.equal(
    canTakePhoto("android", true, makeEnv({ standalone: true, coarse: true, ua: "Mozilla/5.0 (Linux; Android 14; Pixel Tablet) AppleWebKit/537.36 Safari/537.36", uaMobile: false })),
    false,
    "installed Android tablet PWA with userAgentData.mobile=false hides Take a photo",
  );
  assert.equal(
    canTakePhoto("android", true, makeEnv({ standalone: true, coarse: true, ua: "Mozilla/5.0 (iPad; CPU OS 18_0 like Mac OS X) AppleWebKit/605.1.15 Mobile/15E148" })),
    false,
    "installed iPad PWA hides Take a photo",
  );
});

test("composerAttachEntries places Take a photo with camera icon next to Attach files only when enabled", async () => {
  const { composerAttachEntries, CAMERA_DENIED_ERROR } = await loadPhotoModule();
  const noop = () => {};

  const shown = composerAttachEntries({ showTakePhoto: true, onAttach: noop, onTakePhoto: noop, onSketch: noop });
  assert.deepEqual(
    shown.map((e: { label: string; icon: string }) => [e.label, e.icon]),
    [
      ["Attach files", "upload"],
      ["Take a photo", "camera"],
      ["New Sketch", "edit"],
    ],
  );

  const hidden = composerAttachEntries({ showTakePhoto: false, onAttach: noop, onTakePhoto: noop, onSketch: noop });
  assert.deepEqual(
    hidden.map((e: { label: string; icon: string }) => [e.label, e.icon]),
    [
      ["Attach files", "upload"],
      ["New Sketch", "edit"],
    ],
  );

  assert.equal(CAMERA_DENIED_ERROR, "Camera access is off. Allow it in Android settings to take photos.");
});

test("photoName formats local timestamp as photo-YYYYMMDD-HHMMSS.jpg", async () => {
  const { photoName } = await loadPhotoModule();
  const d = new Date(2026, 11, 7, 9, 5, 3); // 2026-12-07 09:05:03 local time
  assert.equal(photoName(d), "photo-20261207-090503.jpg");
  const d2 = new Date(2026, 0, 15, 23, 59, 59); // 2026-01-15 23:59:59 local time
  assert.equal(photoName(d2), "photo-20260115-235959.jpg");
});

test("Web takePhotoFile uses hidden input[type=file][accept='image/*'][capture=environment] and handles capture and cancel", async () => {
  const filesMod = await import(repoFile("src/web/files.ts").href);
  assert.equal(typeof filesMod.takePhotoFile, "function", "src/web/files.ts must export takePhotoFile");

  const makeFakeDoc = () => {
    const attrs = new Map<string, string>();
    const listeners = new Map<string, Array<() => void>>();
    let clicked = false;
    let appended = false;
    let removed = false;
    const input = {
      type: "",
      accept: "",
      style: { display: "" },
      files: null as unknown as FileList | null,
      onchange: null as null | (() => void),
      setAttribute: (k: string, v: string) => attrs.set(k, v),
      getAttribute: (k: string) => attrs.get(k) ?? null,
      addEventListener: (ev: string, fn: () => void) => {
        const list = listeners.get(ev) ?? [];
        list.push(fn);
        listeners.set(ev, list);
      },
      dispatch: (ev: string) => {
        if (ev === "change") input.onchange?.();
        for (const fn of listeners.get(ev) ?? []) fn();
      },
      click: () => { clicked = true; },
      remove: () => { removed = true; },
    };
    const doc = {
      createElement: (tag: string) => {
        assert.equal(tag, "input");
        return input;
      },
      body: {
        appendChild: (node: unknown) => {
          assert.equal(node, input);
          appended = true;
        },
      },
    };
    return { doc, input, attrs, get clicked() { return clicked; }, get appended() { return appended; }, get removed() { return removed; } };
  };

  // Success path
  const okHarness = makeFakeDoc();
  const okPromise = filesMod.takePhotoFile(okHarness.doc);
  assert.equal(okHarness.appended, true);
  assert.equal(okHarness.clicked, true);
  assert.equal(okHarness.input.type, "file");
  assert.equal(okHarness.input.accept, "image/*");
  assert.equal(okHarness.attrs.get("capture"), "environment");
  assert.equal(okHarness.input.style.display, "none");
  const fakeFile = new File([new Uint8Array([0xff, 0xd8, 0xff, 0xd9])], "IMG_0001.jpg", { type: "image/jpeg" });
  okHarness.input.files = [fakeFile] as unknown as FileList;
  okHarness.input.dispatch("change");
  const got = await okPromise;
  assert.equal(got, fakeFile);
  assert.equal(okHarness.removed, true);

  // Cancel path
  const cancelHarness = makeFakeDoc();
  const cancelPromise = filesMod.takePhotoFile(cancelHarness.doc);
  cancelHarness.input.dispatch("cancel");
  const cancelled = await cancelPromise;
  assert.equal(cancelled, null);
  assert.equal(cancelHarness.removed, true);
});

test("Android and Tauri native wiring uses ACTION_IMAGE_CAPTURE, FileProvider cache URI, on-demand CAMERA check, and test identity isolation", () => {
  const commands = readRepo("src-tauri/src/commands.rs");
  assert.match(commands, /pub async fn hc_take_photo\(\) -> R<Option<String>>/);
  assert.match(commands, /crate::android::take_photo\(\)\.await/);

  const libRs = readRepo("src-tauri/src/lib.rs");
  assert.match(libRs, /commands::hc_take_photo/);

  const androidRs = readRepo("src-tauri/src/android.rs");
  assert.match(androidRs, /pub async fn take_photo\(\)/);
  assert.match(androidRs, /"takePhoto"/);
  assert.match(androidRs, /Java_dev_orgtree_hubchat_ConnectionService_photoCaptureResult/);

  const ktDir = "src-tauri/gen/android/app/src/main/java/dev/orgtree/hubchat/";
  assert.ok(existsSync(repoFile(ktDir + "PhotoCapture.kt")), "PhotoCapture.kt must exist");
  assert.ok(existsSync(repoFile(ktDir + "PhotoCapturePolicy.kt")), "PhotoCapturePolicy.kt must exist");

  const captureKt = readRepo(ktDir + "PhotoCapture.kt");
  for (const token of [
    "MediaStore.ACTION_IMAGE_CAPTURE",
    "MediaStore.EXTRA_OUTPUT",
    "FileProvider.getUriForFile",
    "PhotoCapturePolicy.cameraAuthority(activity.packageName)",
    "FLAG_GRANT_WRITE_URI_PERMISSION",
    "FLAG_GRANT_READ_URI_PERMISSION",
    "Manifest.permission.CAMERA",
    "cacheDir",
  ]) {
    assert.ok(captureKt.includes(token), "PhotoCapture.kt must include: " + token);
  }
  assert.ok(!captureKt.includes("\".fileprovider\""), "PhotoCapture.kt must not use the legacy broad .fileprovider authority");
  assert.ok(!captureKt.includes("MediaStore.Images"), "must never write to the user's gallery MediaStore");
  assert.ok(!captureKt.includes("USE_FRONT_CAMERA") && !captureKt.includes("LENS_FACING_FRONT"), "must default to rear camera");

  assert.ok(existsSync(repoFile(ktDir + "CameraFileProvider.kt")), "dedicated CameraFileProvider.kt must exist");
  const cameraProviderKt = readRepo(ktDir + "CameraFileProvider.kt");
  assert.match(cameraProviderKt, /class\s+CameraFileProvider\s*:\s*FileProvider\(\)/);

  const policyKt = readRepo(ktDir + "PhotoCapturePolicy.kt");
  assert.ok(policyKt.includes("Camera access is off. Allow it in Android settings to take photos."));
  assert.ok(policyKt.includes("photo-%04d%02d%02d-%02d%02d%02d.jpg"));
  assert.ok(policyKt.includes("\".camera\""));

  const mainActivity = readRepo(ktDir + "MainActivity.kt");
  assert.ok(mainActivity.includes("ActivityResultContracts.RequestPermission"));
  assert.ok(mainActivity.includes("ActivityResultContracts.StartActivityForResult"));
  assert.ok(mainActivity.includes("PhotoCapture."));

  const cameraPathsRel = "src-tauri/gen/android/app/src/main/res/xml/camera_paths.xml";
  assert.ok(existsSync(repoFile(cameraPathsRel)), "dedicated camera_paths.xml must exist");
  const cameraPaths = readRepo(cameraPathsRel);
  assert.match(cameraPaths, /<cache-path[^>]*name="camera"[^>]*path="camera\/"/);
  assert.ok(!cameraPaths.includes("files-path") && !cameraPaths.includes("external-path") && !cameraPaths.includes('path="."'),
    "camera_paths.xml must expose only cache-path camera/");

  const filePaths = readRepo("src-tauri/gen/android/app/src/main/res/xml/file_paths.xml");
  assert.ok(!filePaths.includes('path="camera/"'), "legacy file_paths.xml must remain untouched without camera/");

  const manifest = readRepo("src-tauri/gen/android/app/src/main/AndroidManifest.xml");
  assert.match(manifest, /android\.media\.action\.IMAGE_CAPTURE/);
  assert.match(manifest, /android:authorities="\$\{applicationId\}\.fileprovider"/);
  assert.match(manifest, /android:name="\.CameraFileProvider"[\s\S]*?android:authorities="\$\{applicationId\}\.camera"[\s\S]*?@xml\/camera_paths/);
  assert.match(readRepo("src-tauri/gen/android/app/build.gradle.kts"), /applicationIdSuffix = "\.test"/);
});

test("Android camera cleanup releases staged captures after commit while protecting unsent drafts", async () => {
  const engineRs = readRepo("crates/hubchat-core/src/engine.rs");
  assert.match(engineRs, /fn release_staged_source\(&self,\s*_source:\s*&str\)/);
  assert.match(engineRs, /prepared\.commit\(\);[\s\S]*?self\.host\.release_staged_source\(&a\.source\)/);

  const coreRs = readRepo("src-tauri/src/core.rs");
  assert.match(coreRs, /fn release_staged_source\(&self,\s*_source:\s*&str\)/);
  assert.match(coreRs, /fn set_draft_captures\(&self,\s*_sources:\s*&\[String\],\s*_sending:\s*&\[String\]\)/);

  const androidRs = readRepo("src-tauri/src/android.rs");
  assert.match(androidRs, /fn release_staged_source\(&self,\s*source:\s*&str\)[\s\S]*"releaseCameraCapture"/);
  assert.match(androidRs, /fn set_draft_captures\(&self,\s*sources:\s*&\[String\],\s*sending:\s*&\[String\]\)[\s\S]*"setDraftCameraCaptures"/);

  const commandsRs = readRepo("src-tauri/src/commands.rs");
  assert.match(commandsRs, /pub fn hc_set_draft_captures\(sources:\s*Vec<String>,\s*sending:\s*Option<Vec<String>>\)/);
  assert.match(readRepo("src-tauri/src/lib.rs"), /commands::hc_set_draft_captures/);

  const mediaRs = readRepo("src-tauri/src/media.rs");
  assert.match(mediaRs, /a\s*\.\s*staged_path\s*\.\s*as_ref\(\)/, "outgoing preview must still read staged_path after camera cache cleanup");

  const connKt = readRepo("src-tauri/gen/android/app/src/main/java/dev/orgtree/hubchat/ConnectionService.kt");
  assert.match(connKt, /fun releaseCameraCapture\(uri:\s*String\)/);
  assert.match(connKt, /fun setDraftCameraCaptures\(uris:\s*String,\s*sendingUris:\s*String\)/);

  const photo = await loadPhotoModule();
  assert.equal(typeof photo.isCameraCaptureUri, "function");
  assert.equal(typeof photo.setComposerDraftCaptures, "function");
  assert.equal(typeof photo.handoffDraftCapturesToSend, "function");
  assert.equal(typeof photo.beginSendDraftCaptures, "function");
  assert.equal(typeof photo.completeSendDraftCaptures, "function");
  assert.equal(typeof photo.failSendDraftCaptures, "function");
  assert.equal(typeof photo.restoreDraftCapturesToComposer, "function");
  assert.equal(typeof photo.retainFailedDraftCaptures, "function");
  assert.equal(typeof photo.clearFailedDraftCaptures, "function");
  assert.equal(typeof photo.activeDraftCaptures, "function");
  assert.equal(typeof photo.activeSendingCaptures, "function");
  assert.equal(typeof photo.activeProtectedCaptures, "function");
  assert.equal(typeof photo.flushDraftCaptureSync, "function");
  assert.equal(typeof photo.resetDraftCaptures, "function");

  const cap1 = "content://dev.orgtree.hubchat.test.camera/camera/abc123/photo-20261207-143025.jpg";
  const cap2 = "content://dev.orgtree.hubchat.camera/camera/def456/photo-20261207-143026.jpg";
  const picked = "content://dev.orgtree.hubchat.test.fileprovider/downloads/doc.pdf";

  assert.equal(photo.isCameraCaptureUri(cap1), true);
  assert.equal(photo.isCameraCaptureUri(cap2), true);
  assert.equal(photo.isCameraCaptureUri(picked), false);
  assert.equal(photo.isCameraCaptureUri("C:\\existing.txt"), false);

  photo.resetDraftCaptures();
  const synced: Array<{ drafts: string[]; sending: string[]; protected: string[] }> = [];
  const sync = async (drafts: string[], sending: string[] = []) => {
    synced.push({
      drafts: [...drafts],
      sending: [...sending],
      protected: [...new Set([...drafts, ...sending])].sort(),
    });
  };

  // Unsent draft in composer A protects cap1 (non-camera paths are ignored)
  await photo.setComposerDraftCaptures("c1", [cap1, picked], sync);
  assert.deepEqual(photo.activeDraftCaptures(), [cap1]);
  assert.deepEqual(photo.activeSendingCaptures(), []);
  assert.deepEqual(photo.activeProtectedCaptures(), [cap1]);
  assert.deepEqual(synced.at(-1), { drafts: [cap1], sending: [], protected: [cap1] });

  // Send handoff from composer A keeps cap1 continuously protected while preparing (never drops to [])
  synced.length = 0;
  await photo.handoffDraftCapturesToSend("c1", "msg-1", [cap1, picked], sync);
  await photo.setComposerDraftCaptures("c1", [], sync);
  await photo.beginSendDraftCaptures("msg-1", [cap1, picked], sync);
  await photo.flushDraftCaptureSync();
  assert.ok(synced.length >= 1, "handoff must sync updated ownership");
  for (const snap of synced) {
    assert.ok(snap.protected.includes(cap1), "cap1 must never become unprotected before staging commits: " + JSON.stringify(snap));
  }
  assert.deepEqual(photo.activeDraftCaptures(), [], "composer A draft cleared so post-commit release can delete cap1");
  assert.deepEqual(photo.activeSendingCaptures(), [cap1], "in-flight send holds cap1 against stale sweep");
  assert.deepEqual(photo.activeProtectedCaptures(), [cap1]);

  // Staging commit completes -> JS relinquishes sending ref
  await photo.completeSendDraftCaptures("msg-1", sync);
  assert.deepEqual(photo.activeProtectedCaptures(), []);

  // Failed send keeps cap1 continuously protected across handoff -> fail -> retry -> restore (zero gap)
  await photo.setComposerDraftCaptures("c1", [cap1], sync);
  synced.length = 0;
  await photo.handoffDraftCapturesToSend("c1", "msg-fail-1", [cap1], sync);
  await photo.failSendDraftCaptures("msg-fail-1", [cap1], sync);
  assert.deepEqual(photo.activeDraftCaptures(), [cap1]);
  assert.deepEqual(photo.activeSendingCaptures(), []);
  await photo.beginSendDraftCaptures("msg-fail-1", [cap1], sync);
  assert.deepEqual(photo.activeDraftCaptures(), []);
  assert.deepEqual(photo.activeSendingCaptures(), [cap1]);
  await photo.failSendDraftCaptures("msg-fail-1", [cap1], sync);
  await photo.restoreDraftCapturesToComposer("c1", "msg-fail-1", [cap1], sync);
  for (const snap of synced) {
    assert.ok(snap.protected.includes(cap1), "cap1 must stay continuously protected across fail/retry/restore: " + JSON.stringify(snap));
  }
  assert.deepEqual(photo.activeDraftCaptures(), [cap1]);
  assert.deepEqual(photo.activeSendingCaptures(), []);

  // If composer B also references cap1 while composer A sends it, drafts still holds cap1 so post-commit release preserves it
  await photo.setComposerDraftCaptures("c2", [cap1], sync);
  await photo.handoffDraftCapturesToSend("c1", "msg-shared", [cap1], sync);
  assert.deepEqual(photo.activeDraftCaptures(), [cap1], "composer B keeps cap1 in drafts");
  assert.deepEqual(photo.activeSendingCaptures(), [cap1], "msg-shared holds cap1 in sending");
  await photo.completeSendDraftCaptures("msg-shared", sync);
  assert.deepEqual(photo.activeDraftCaptures(), [cap1], "composer B still protects cap1 after msg-shared completes");
  await photo.setComposerDraftCaptures("c2", [], sync);
  assert.deepEqual(photo.activeProtectedCaptures(), []);

  // Discarding/giving up a failed send clears protection
  await photo.retainFailedDraftCaptures("msg-giveup", [cap1, picked], sync);
  assert.deepEqual(photo.activeProtectedCaptures(), [cap1]);
  await photo.clearFailedDraftCaptures("msg-giveup", sync);
  assert.deepEqual(photo.activeProtectedCaptures(), []);
  photo.resetDraftCaptures();
});

test("Web photo staging sniffs format from bytes without transcoding and matches filename extension", async () => {
  const photo = await loadPhotoModule();
  assert.equal(typeof photo.sniffImageExtension, "function", "src/lib/photo.ts must export sniffImageExtension");

  const pngBytes = new Uint8Array([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d]);
  const jpgBytes = new Uint8Array([0xff, 0xd8, 0xff, 0xe1, 0x00, 0x10]);
  const webpBytes = new Uint8Array([0x52, 0x49, 0x46, 0x46, 0x24, 0x00, 0x00, 0x00, 0x57, 0x45, 0x42, 0x50, 0x56, 0x50, 0x38, 0x20]);
  const heicBytes = new Uint8Array([
    0x00, 0x00, 0x00, 0x18, 0x66, 0x74, 0x79, 0x70, 0x68, 0x65, 0x69, 0x63,
    0x00, 0x00, 0x00, 0x00, 0x6d, 0x69, 0x66, 0x31, 0x68, 0x65, 0x69, 0x63,
  ]);
  const avifBytes = new Uint8Array([
    0x00, 0x00, 0x00, 0x1c, 0x66, 0x74, 0x79, 0x70, 0x6d, 0x69, 0x66, 0x31,
    0x00, 0x00, 0x00, 0x00, 0x6d, 0x69, 0x66, 0x31, 0x61, 0x76, 0x69, 0x66,
  ]);
  const gifBytes = new Uint8Array([0x47, 0x49, 0x46, 0x38, 0x39, 0x61, 0x01, 0x00]);

  assert.equal(photo.sniffImageExtension(jpgBytes, "image/jpeg"), "jpg");
  assert.equal(photo.sniffImageExtension(pngBytes, "image/png"), "png");
  assert.equal(photo.sniffImageExtension(pngBytes, "image/jpeg", "IMG_001.jpg"), "png", "sniffed PNG bytes win over wrong MIME/name");
  assert.equal(photo.sniffImageExtension(webpBytes, ""), "webp");
  assert.equal(photo.sniffImageExtension(heicBytes, ""), "heic");
  assert.equal(photo.sniffImageExtension(avifBytes, ""), "avif");
  assert.equal(photo.sniffImageExtension(gifBytes, ""), "gif");
  assert.equal(photo.sniffImageExtension(new Uint8Array([1, 2, 3, 4]), "image/heic"), "heic");
  assert.equal(photo.sniffImageExtension(new Uint8Array([1, 2, 3, 4]), "", "capture.webp"), "webp");

  const d = new Date(2026, 11, 7, 14, 30, 25);
  assert.equal(photo.photoName(d, "png"), "photo-20261207-143025.png");
  assert.equal(photo.photoName(d, "heic"), "photo-20261207-143025.heic");
  assert.equal(photo.photoName(d, ".webp"), "photo-20261207-143025.webp");

  const filesMod = await import(repoFile("src/web/files.ts").href);
  assert.equal(typeof filesMod.stageWebPhoto, "function", "src/web/files.ts must export stageWebPhoto");

  const staged: Array<{ blob: Blob; name: string; bytes: Uint8Array }> = [];
  const keepFile = async (blob: Blob, name: string) => {
    const bytes = new Uint8Array(await blob.arrayBuffer());
    staged.push({ blob, name, bytes });
    return "/picked/test/" + name;
  };

  // Non-JPEG PNG fixture (even when browser reports wrong image/jpeg type): bytes untouched, extension .png
  const pngFile = new File([pngBytes], "IMG_9999.jpg", { type: "image/jpeg" });
  const pngPath = await filesMod.stageWebPhoto(pngFile, keepFile, d);
  assert.equal(pngPath, "/picked/test/photo-20261207-143025.png");
  assert.equal(staged[0].blob, pngFile, "original File passed without transcoding");
  assert.deepEqual(staged[0].bytes, pngBytes, "PNG bytes preserved verbatim");

  // Non-JPEG HEIC fixture: bytes untouched, extension .heic
  const heicFile = new File([heicBytes], "capture.heic", { type: "" });
  const heicPath = await filesMod.stageWebPhoto(heicFile, keepFile, d);
  assert.equal(heicPath, "/picked/test/photo-20261207-143025.heic");
  assert.equal(staged[1].blob, heicFile, "original HEIC File passed without transcoding");
  assert.deepEqual(staged[1].bytes, heicBytes, "HEIC bytes preserved verbatim");

  const webApiSrc = readRepo("src/web/webApi.ts");
  assert.match(webApiSrc, /stageWebPhoto\(file,\s*keepFile\)/, "webApi.ts must route takePhoto through stageWebPhoto");
});
