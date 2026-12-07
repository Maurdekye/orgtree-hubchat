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
    "packageName + \".fileprovider\"",
    "FLAG_GRANT_WRITE_URI_PERMISSION",
    "FLAG_GRANT_READ_URI_PERMISSION",
    "Manifest.permission.CAMERA",
    "cacheDir",
  ]) {
    assert.ok(captureKt.includes(token), "PhotoCapture.kt must include: " + token);
  }
  assert.ok(!captureKt.includes("MediaStore.Images"), "must never write to the user's gallery MediaStore");
  assert.ok(!captureKt.includes("USE_FRONT_CAMERA") && !captureKt.includes("LENS_FACING_FRONT"), "must default to rear camera");

  const policyKt = readRepo(ktDir + "PhotoCapturePolicy.kt");
  assert.ok(policyKt.includes("Camera access is off. Allow it in Android settings to take photos."));
  assert.ok(policyKt.includes("photo-%04d%02d%02d-%02d%02d%02d.jpg"));

  const mainActivity = readRepo(ktDir + "MainActivity.kt");
  assert.ok(mainActivity.includes("ActivityResultContracts.RequestPermission"));
  assert.ok(mainActivity.includes("ActivityResultContracts.StartActivityForResult"));
  assert.ok(mainActivity.includes("PhotoCapture."));

  const filePaths = readRepo("src-tauri/gen/android/app/src/main/res/xml/file_paths.xml");
  assert.match(filePaths, /<cache-path[^>]*name="camera"[^>]*path="camera\/"/);

  const manifest = readRepo("src-tauri/gen/android/app/src/main/AndroidManifest.xml");
  assert.match(manifest, /android\.media\.action\.IMAGE_CAPTURE/);
  assert.match(manifest, /android:authorities="\$\{applicationId\}\.fileprovider"/);
  assert.match(readRepo("src-tauri/gen/android/app/build.gradle.kts"), /applicationIdSuffix = "\.test"/);
});
