// AttMedia fullscreen/error lifecycle and Android VideoFullscreen.kt hardening checks.
//   node --test tools/att-media-lifecycle.test.ts
import test from "node:test";
import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";

const ROOT = path.resolve(import.meta.dirname, "..");

async function loadLifecycle() {
  return await import("../src/lib/attMediaLifecycle.ts");
}

function fakeClock() {
  let now = 0;
  let nextId = 1;
  const timers = new Map<number, { at: number; fn: () => void }>();
  return {
    setTimeout: (fn: () => void, ms: number) => {
      const id = nextId++;
      timers.set(id, { at: now + ms, fn });
      return id;
    },
    clearTimeout: (id: number) => {
      timers.delete(id);
    },
    advance(ms: number) {
      now += ms;
      while (true) {
        const due = [...timers.entries()].filter(([, t]) => t.at <= now).sort((a, b) => a[1].at - b[1].at)[0];
        if (!due) break;
        timers.delete(due[0]);
        due[1].fn();
      }
    },
    pending: () => timers.size,
  };
}

test("transient !inView while entering fullscreen does NOT release the video", async () => {
  const { createAttMediaLifecycle, OFFSCREEN_RELEASE_MS } = await loadLifecycle();
  assert.ok(OFFSCREEN_RELEASE_MS >= 150 && OFFSCREEN_RELEASE_MS <= 350, `debounce ${OFFSCREEN_RELEASE_MS} ms`);

  const clock = fakeClock();
  let fs = false;
  let onScreen = true;
  let releases = 0;
  const lc = createAttMediaLifecycle({
    initialInView: true,
    initialHidden: false,
    isFullscreen: () => fs,
    setOnScreen: (on: boolean) => { onScreen = on; },
    onRelease: () => { releases++; },
    setTimer: clock.setTimeout,
    clearTimer: clock.clearTimeout,
  });

  // Android onShowCustomView hides system bars and shifts layout before fullscreenElement settles.
  lc.setInView(false);
  assert.equal(releases, 0, "must not release synchronously on transient !inView");
  assert.equal(onScreen, true);

  // Fullscreen finishes entering 80ms later -> pending offscreen release is cancelled.
  clock.advance(80);
  fs = true;
  lc.onFullscreenChange();
  clock.advance(1000);
  assert.equal(releases, 0, "fullscreen video must never be released");
  assert.equal(onScreen, true);
  assert.equal(clock.pending(), 0);
});

test("genuine scroll-away releases after debounce, and returning cancels it", async () => {
  const { createAttMediaLifecycle, OFFSCREEN_RELEASE_MS } = await loadLifecycle();
  const clock = fakeClock();
  let onScreen = true;
  let releases = 0;
  const lc = createAttMediaLifecycle({
    initialInView: true,
    initialHidden: false,
    isFullscreen: () => false,
    setOnScreen: (on: boolean) => { onScreen = on; },
    onRelease: () => { releases++; },
    setTimer: clock.setTimeout,
    clearTimer: clock.clearTimeout,
  });

  // Brief flicker out and back within debounce -> no release.
  lc.setInView(false);
  clock.advance(OFFSCREEN_RELEASE_MS - 50);
  lc.setInView(true);
  clock.advance(1000);
  assert.equal(releases, 0);
  assert.equal(onScreen, true);

  // Real scroll away -> releases after debounce (still well inside proof's 600ms window).
  lc.setInView(false);
  clock.advance(OFFSCREEN_RELEASE_MS);
  assert.equal(releases, 1);
  assert.equal(onScreen, false);
});

test("leaving fullscreen while card is off-screen releases after debounce; hidden and dispose release immediately", async () => {
  const { createAttMediaLifecycle, OFFSCREEN_RELEASE_MS } = await loadLifecycle();
  const clock = fakeClock();
  let fs = true;
  let onScreen = true;
  let releases = 0;
  const lc = createAttMediaLifecycle({
    initialInView: false,
    initialHidden: false,
    isFullscreen: () => fs,
    setOnScreen: (on: boolean) => { onScreen = on; },
    onRelease: () => { releases++; },
    setTimer: clock.setTimeout,
    clearTimer: clock.clearTimeout,
  });

  // Leaving fullscreen while off-screen settles via debounce.
  fs = false;
  lc.onFullscreenChange();
  assert.equal(releases, 0, "layout restore after exitFullscreen gets the debounce window");
  clock.advance(OFFSCREEN_RELEASE_MS);
  assert.equal(releases, 1);
  assert.equal(onScreen, false);

  // Return on-screen, then hide tab/app -> immediate release.
  lc.setInView(true);
  assert.equal(onScreen, true);
  lc.setHidden(true);
  assert.equal(releases, 2, "document.hidden must release immediately");
  assert.equal(onScreen, false);

  // Unmount/dispose cancels pending timer and releases immediately.
  lc.setHidden(false);
  lc.setInView(false);
  assert.equal(clock.pending(), 1);
  lc.dispose();
  assert.equal(clock.pending(), 0);
  assert.equal(releases, 3);
});

test("isElementFullscreen checks both standard and webkit fullscreenElement dynamically", async () => {
  const { isElementFullscreen } = await loadLifecycle();
  const video = { tagName: "VIDEO" } as unknown as Element;
  const card = { tagName: "DIV", contains: (n: unknown) => n === video } as unknown as Element;
  const other = { tagName: "DIV", contains: () => false } as unknown as Element;

  assert.equal(isElementFullscreen(video, card, { fullscreenElement: video }), true);
  assert.equal(isElementFullscreen(video, card, { fullscreenElement: null, webkitFullscreenElement: video }), true);
  assert.equal(isElementFullscreen(video, card, { fullscreenElement: card }), true);
  assert.equal(isElementFullscreen(video, card, { fullscreenElement: other }), false);
  assert.equal(isElementFullscreen(null, card, { fullscreenElement: video }), false);
});

test("AttMedia.tsx uses dynamic element lookup, webkit fullscreen support, and exits fullscreen on error", () => {
  const src = fs.readFileSync(path.join(ROOT, "src/components/AttMedia.tsx"), "utf8");
  assert.match(src, /createAttMediaLifecycle/);
  assert.match(src, /webkitfullscreenchange/);
  assert.match(src, /exitMediaFullscreen/);
  assert.doesNotMatch(src, /const mounted = element\.current;[\s\S]*document\.fullscreenElement === mounted/,
    "must not capture stale mounted ref for fullscreen checks");
});

test("VideoFullscreen.kt wraps Chromium FullScreenView in an app-owned FrameLayout with insets and lifecycle cleanup", () => {
  const kt = fs.readFileSync(
    path.join(ROOT, "src-tauri/gen/android/app/src/main/java/dev/orgtree/hubchat/VideoFullscreen.kt"),
    "utf8",
  );
  assert.doesNotMatch(kt, /\bview\.setBackgroundColor\(/, "must not mutate Chromium FullScreenView background directly");
  assert.match(kt, /FrameLayout\(activity\)/, "must host custom view in an app-owned FrameLayout container");
  assert.match(kt, /isClickable\s*=\s*true/, "container must consume clicks");
  assert.match(kt, /displayCutout\(\)/, "must handle display cutout insets under edge-to-edge");
  assert.match(kt, /DefaultLifecycleObserver/, "must clean up fullscreen on Activity onStop/onDestroy");
  assert.match(kt, /--hc-safe-top/, "must restore safe-area CSS insets after Chromium DidExitFullscreen zeroes env()");
  const baseCss = fs.readFileSync(path.join(ROOT, "src/styles/base.css"), "utf8");
  assert.match(baseCss, /--safe-top:\s*max\(env\(safe-area-inset-top,\s*0px\),\s*var\(--hc-safe-top,\s*0px\)\)/);
});
