// Fullscreen- and playback-safe off-screen / visibility release lifecycle for AttMedia.tsx,
// plus soft-keyboard focus isolation helpers for inline audio/video controls.
// Android WebView's onShowCustomView hides system bars and resizes the viewport under
// enableEdgeToEdge(), which can transiently mark the inline card !isIntersecting before
// document.fullscreenElement settles. Actively playing media also stays alive if scrolled or
// pushed off screen (unloading once paused/ended off screen, or immediately on document.hidden
// or component unmount). Debouncing !inView (while keeping document.hidden and unmount release
// immediate) prevents stripping `src` mid-maximize.

export const OFFSCREEN_RELEASE_MS = 250;

export interface FullscreenDocumentLike {
  fullscreenElement?: Element | null;
  webkitFullscreenElement?: Element | null;
}

export interface MediaPlaybackLike {
  paused?: boolean;
  ended?: boolean;
  currentSrc?: string;
  getAttribute?: (name: string) => string | null;
}

export function isMediaActivelyPlaying(media: MediaPlaybackLike | null | undefined): boolean {
  if (!media) return false;
  if (media.paused !== false || media.ended === true) return false;
  const src = typeof media.getAttribute === "function" ? media.getAttribute("src") : undefined;
  return Boolean(src || media.currentSrc);
}

export function isSoftKeyboardOpen(doc: Document | { documentElement?: { dataset?: Record<string, string | undefined> } | null } = document): boolean {
  const ds = doc?.documentElement?.dataset;
  if (!ds) return false;
  return ds.hcIme === "1" || ds.keyboard === "open";
}

export function isEditableElement(el: Element | { tagName?: string; isContentEditable?: boolean; closest?: (sel: string) => Element | null } | null): boolean {
  if (!el) return false;
  const tag = (el.tagName || "").toUpperCase();
  if (tag === "TEXTAREA" || tag === "INPUT") return true;
  const h = el as HTMLElement;
  if (h.isContentEditable) return true;
  return Boolean(typeof h.closest === "function" && h.closest("[contenteditable='true'], [contenteditable='']"));
}

/** Blur a focused editable element outside the media player so tapping media controls
 *  (play/pause/seek/volume/fullscreen) never leaves stale composer focus that causes
 *  Android WebView to open the soft keyboard on GestureTap. */
export function blurEditableForMediaControl(
  mediaOrCard: Element | { contains?: (other: unknown) => boolean } | null,
  doc: Document | { activeElement?: unknown; body?: unknown; documentElement?: unknown } = document,
): boolean {
  const active = doc?.activeElement as (HTMLElement & { blur?: () => void }) | null | undefined;
  if (!active || active === doc.body || active === doc.documentElement) return false;
  if (mediaOrCard && typeof mediaOrCard.contains === "function" && mediaOrCard.contains(active)) return false;
  if (!isEditableElement(active)) return false;
  if (typeof active.blur === "function") {
    active.blur();
    return true;
  }
  return false;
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
  isPlaying?: () => boolean;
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
  onPlaybackChange: () => void;
  dispose: () => void;
}

export function createAttMediaLifecycle<T = ReturnType<typeof setTimeout>>(
  opts: AttMediaLifecycleOptions<T>,
): AttMediaLifecycle {
  const debounceMs = opts.debounceMs ?? OFFSCREEN_RELEASE_MS;
  const setTimer = opts.setTimer ?? ((fn, ms) => setTimeout(fn, ms) as unknown as T);
  const clearTimer = opts.clearTimer ?? ((id) => clearTimeout(id as unknown as ReturnType<typeof setTimeout>));
  const playing = () => Boolean(opts.isPlaying?.());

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
    if (inView || playing()) {
      cancelTimer();
      opts.setOnScreen(true);
      return;
    }
    if (timer === null) {
      timer = setTimer(() => {
        timer = null;
        if (disposed || opts.isFullscreen() || inView || playing()) return;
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
    onPlaybackChange() {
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
