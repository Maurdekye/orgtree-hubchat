// "Take a photo" entry for the composer's attachments list: shown on the
// Android app and on Hubchat Web when installed on a phone (standalone or
// fullscreen display mode, coarse pointer, mobile user agent). Pure helpers
// here keep Composer.tsx's change small and directly testable in Node.
import type { MenuItem } from "./ctxmenu";

/** Exact inline composer error when Android's CAMERA permission is denied. */
export const CAMERA_DENIED_ERROR =
  "Camera access is off. Allow it in Android settings to take photos.";

export interface PhotoDetectEnv {
  matchMedia?: (query: string) => { matches: boolean };
  navigator?: {
    standalone?: boolean;
    userAgent?: string;
    userAgentData?: { mobile?: boolean };
  };
}

function getMatchMedia(env?: PhotoDetectEnv): ((q: string) => { matches: boolean }) | undefined {
  if (env && "matchMedia" in env) return env.matchMedia;
  if (typeof window !== "undefined" && typeof window.matchMedia === "function") {
    return window.matchMedia.bind(window);
  }
  return undefined;
}

function getNav(env?: PhotoDetectEnv): PhotoDetectEnv["navigator"] | undefined {
  if (env && "navigator" in env) return env.navigator;
  if (typeof navigator !== "undefined") return navigator as PhotoDetectEnv["navigator"];
  return undefined;
}

/** Hubchat Web opened as an installed web app (standalone or fullscreen). */
export function isInstalledWebApp(env?: PhotoDetectEnv): boolean {
  const nav = getNav(env);
  if (nav?.standalone === true) return true;
  const mm = getMatchMedia(env);
  if (!mm) return false;
  return Boolean(mm("(display-mode: standalone)").matches || mm("(display-mode: fullscreen)").matches);
}

/** A phone browser: coarse primary pointer plus a mobile user agent (preferring userAgentData.mobile). */
export function isPhoneBrowser(env?: PhotoDetectEnv): boolean {
  const mm = getMatchMedia(env);
  if (!mm || !mm("(pointer: coarse)").matches) return false;
  const nav = getNav(env);
  if (typeof nav?.userAgentData?.mobile === "boolean") {
    return nav.userAgentData.mobile;
  }
  const ua = nav?.userAgent ?? "";
  if (!ua || /\biPad\b/i.test(ua)) return false;
  return /\bMobile\b/i.test(ua) || /\b(?:iPhone|iPod)\b/i.test(ua);
}

/** Whether the composer's attachments list offers "Take a photo". */
export function canTakePhoto(platform: "desktop" | "android", web: boolean, env?: PhotoDetectEnv): boolean {
  if (!web) return platform === "android";
  return isInstalledWebApp(env) && isPhoneBrowser(env);
}

const two = (n: number) => String(n).padStart(2, "0");

/** photo-YYYYMMDD-HHMMSS.jpg in local time. */
export function photoName(when: Date = new Date()): string {
  const d =
    when.getFullYear() +
    two(when.getMonth() + 1) +
    two(when.getDate()) +
    "-" +
    two(when.getHours()) +
    two(when.getMinutes()) +
    two(when.getSeconds());
  return "photo-" + d + ".jpg";
}

/** Menu items for the composer's paperclip button. */
export function composerAttachEntries(opts: {
  showTakePhoto: boolean;
  onAttach: () => void;
  onTakePhoto: () => void;
  onSketch: () => void;
}): MenuItem[] {
  const items: MenuItem[] = [{ label: "Attach files", icon: "upload", run: opts.onAttach }];
  if (opts.showTakePhoto) {
    items.push({ label: "Take a photo", icon: "camera", run: opts.onTakePhoto });
  }
  items.push({ label: "New Sketch", icon: "edit", run: opts.onSketch });
  return items;
}
