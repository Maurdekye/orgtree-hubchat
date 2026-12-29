// Shared by the client Avatar and Windows shortcut rasterization. Colors and
// geometry stay in .av CSS; initials stay in the existing formatter. A feed
// (Mail hub feeds) is a hexagon, lib/hexagon.ts: it is asked for by the explicit
// `feed` flag, never by a kind string, because "feed" can be any client's
// custom kind.
import { initials } from "./format";
import { iconPath } from "./icons";
import { kindBase, kindInfo, type Kind } from "./peers";
import { traceHex } from "./hexagon";

export function avatarFallback(kind: Kind | "me", name: string, feed = false) {
  return { cls: feed ? "k-feed" : kind === "me" ? "k-me" : kindInfo(kind).cls, text: initials(name) };
}

/** `kind` is a client's BASE kind (shortcutAvatars.ts), or "feed" for a feed's row: no client has the base kind
 *  "feed" (lib/kinds.ts files every other string under "custom"). */
export function avatarPng(kind: Kind, name: string, backgroundOnly = false): string {
  return drawAvatar(kind, name, backgroundOnly ? "background" : null);
}

/** The same with its picture on it, for a notification (noticeAvatars.ts). `kind` "thread": a thread's own picture, a
 *  rounded square as in its row. */
export function pictureAvatarPng(kind: Kind | "thread", name: string, picture: CanvasImageSource): string {
  return drawAvatar(kind, name, picture);
}

function drawAvatar(kind: Kind | "thread", name: string, on: "background" | CanvasImageSource | null): string {
  const feed = kind === "feed", thread = kind === "thread";
  const fallback = avatarFallback(thread ? "person" : kind, name, feed);
  const probe = document.createElement("span");
  probe.className = "av s44 " + fallback.cls;
  probe.style.cssText = "position:fixed;left:-1000px;top:0";
  probe.textContent = fallback.text;
  document.body.append(probe);
  try {
    const style = getComputedStyle(probe);
    const canvas = document.createElement("canvas");
    canvas.width = canvas.height = 128;
    const ctx = canvas.getContext("2d");
    if (!ctx) throw Error("Avatar canvas unavailable");
    // Match the 44px contact-list avatar, rendered at a shell-friendly size.
    ctx.scale(128 / 44, 128 / 44);
    const root = getComputedStyle(document.documentElement);
    if (feed) {
      // The list's hexagon: the polygon filled AND stroked, as its SVG mask is. Its tint is opaque; the Jump List
      // keeps this alpha as the shape when it composites a picture (jumplist_icons.rs profile_on).
      traceHex(ctx, 44);
      ctx.fillStyle = root.getPropertyValue("--k-feed-bg"); ctx.strokeStyle = ctx.fillStyle;
      ctx.fill(); ctx.stroke();
      ctx.fillStyle = root.getPropertyValue("--k-feed");
    } else {
      const radius = thread ? 11 : style.borderTopLeftRadius.endsWith("%")
        ? parseFloat(style.borderTopLeftRadius) * 44 / 100 : parseFloat(style.borderTopLeftRadius);
      ctx.beginPath(); ctx.roundRect(0, 0, 44, 44, radius);
      // Profiles and initials share the avatar tint over the contact-list surface;
      // a translucent initials tint must not blend with the shell's bright panel.
      ctx.fillStyle = root.getPropertyValue("--side"); ctx.fill();
      if (!thread) { ctx.fillStyle = style.backgroundColor; ctx.fill(); }
      ctx.fillStyle = style.color;
    }
    if (on === "background") return canvas.toDataURL("image/png");
    if (on) {
      // only where the shape is
      ctx.globalCompositeOperation = "source-atop";
      ctx.drawImage(on, 0, 0, 44, 44);
      return canvas.toDataURL("image/png");
    }
    if (kindBase(kind) === "agent") {
      // the list's terminal, 55% of the avatar (`.av .ic`)
      ctx.translate(22 - 12.1, 22 - 12.1); ctx.scale(24.2 / 24, 24.2 / 24);
      ctx.fill(new Path2D(iconPath("terminal")));
      return canvas.toDataURL("image/png");
    }
    ctx.font = `${style.fontWeight} ${style.fontSize} ${style.fontFamily}`;
    ctx.textAlign = "center"; ctx.textBaseline = "middle";
    ctx.fillText(fallback.text, 22, 22, 40);
    return canvas.toDataURL("image/png");
  } finally { probe.remove(); }
}
