// Fullscreen-safe off-screen / visibility release lifecycle for AttMedia.tsx.
// Android WebView's onShowCustomView hides system bars and resizes the viewport under
// enableEdgeToEdge(), which can transiently mark the inline card !isIntersecting before
// document.fullscreenElement settles. Debouncing !inView (while keeping document.hidden
// and unmount release immediate) prevents stripping `src` mid-maximize.

export const OFFSCREEN_RELEASE_MS = 250;

export interface FullscreenDocumentLike {
  fullscreenElement?: Element | null;
  webkitFullscreenElement?: Element | null;
}

export function fullscreenTarget(doc: FullscreenDocumentLike = document as FullscreenDocumentLike): Element | null {
  return doc.fullscreenElement ?? doc.webkitFullscreenElement ?? null;
}

export function isElementFullscreen(
  media: Element | null,
  card: Element | null,
  doc: FullscreenDocumentLike = document as FullscreenDocumentLike,
): boolean {
  if (!media) return false;
  const fs = fullscreenTarget(doc);
  if (!fs) return false;
  return fs === media || (!!card && fs === card) || (typeof fs.contains === "function" && fs.contains(media));
}

export function exitMediaFullscreen(doc: Document = document): void {
  const d = doc as Document & { webkitExitFullscreen?: () => Promise<void> | void };
  if (typeof d.exitFullscreen === "function") {
    void d.exitFullscreen().catch(() => {});
  } else if (typeof d.webkitExitFullscreen === "function") {
    try {
      void d.webkitExitFullscreen();
    } catch {
      // ignore if fullscreen already ended
    }
  }
}

export interface AttMediaLifecycleOptions<T = ReturnType<typeof setTimeout>> {
  initialInView: boolean;
  initialHidden: boolean;
  isFullscreen: () => boolean;
  setOnScreen: (on: boolean) => void;
  onRelease: () => void;
  debounceMs?: number;
  setTimer?: (fn: () => void, ms: number) => T;
  clearTimer?: (id: T) => void;
}

export interface AttMediaLifecycle {
  setInView: (inView: boolean) => void;
  setHidden: (hidden: boolean) => void;
  onFullscreenChange: () => void;
  dispose: () => void;
}

export function createAttMediaLifecycle<T = ReturnType<typeof setTimeout>>(
  opts: AttMediaLifecycleOptions<T>,
): AttMediaLifecycle {
  const debounceMs = opts.debounceMs ?? OFFSCREEN_RELEASE_MS;
  const setTimer = opts.setTimer ?? ((fn, ms) => setTimeout(fn, ms) as unknown as T);
  const clearTimer = opts.clearTimer ?? ((id) => clearTimeout(id as unknown as ReturnType<typeof setTimeout>));

  let inView = opts.initialInView;
  let hidden = opts.initialHidden;
  let disposed = false;
  let timer: T | null = null;

  const cancelTimer = () => {
    if (timer !== null) {
      clearTimer(timer);
      timer = null;
    }
  };

  const settle = () => {
    if (disposed) return;
    if (opts.isFullscreen()) {
      cancelTimer();
      opts.setOnScreen(true);
      return;
    }
    if (hidden) {
      cancelTimer();
      opts.setOnScreen(false);
      opts.onRelease();
      return;
    }
    if (inView) {
      cancelTimer();
      opts.setOnScreen(true);
      return;
    }
    if (timer === null) {
      timer = setTimer(() => {
        timer = null;
        if (disposed || opts.isFullscreen() || inView) return;
        opts.setOnScreen(false);
        opts.onRelease();
      }, debounceMs);
    }
  };

  return {
    setInView(v: boolean) {
      inView = v;
      settle();
    },
    setHidden(v: boolean) {
      hidden = v;
      settle();
    },
    onFullscreenChange() {
      settle();
    },
    dispose() {
      if (disposed) return;
      disposed = true;
      cancelTimer();
      opts.onRelease();
    },
  };
}
