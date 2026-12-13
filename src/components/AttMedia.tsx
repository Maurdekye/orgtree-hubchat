// Inline video and audio (Hubchat 1.2.7; user 2026-10-30 14:24Z and 14:33Z), as Orgtree's media card plays them
// (renderer canvas/media.tsx after its 4.5.3 fix, kept in step for symmetry): a video opens on render, its player and
// first frame showing while it is on screen (preload="metadata"), and only its own controls play it, fullscreen
// included; audio is the same (user 2026-11-10, "audio ... should work like video": its player is visible on render, no
// Play audio button, no autoplay). Scrolled away, hidden, or gone with its chat, a
// player lets go of its file and comes back paused: it never plays on its own. The file row below keeps Download,
// Open and progress. The bytes come through hcmedia (lib/media.ts), never a download.
import { useEffect, useRef, useState, type ReactNode } from "react";
import { api, type Attachment, type Message } from "../api";
import { createAttMediaLifecycle, exitMediaFullscreen, isElementFullscreen } from "../lib/attMediaLifecycle";
import { MEDIA_MAX_BYTES, NOT_SUPPORTED, TOO_BIG, UNAVAILABLE, mediaFormat } from "../lib/media";

export function AttMedia({ a, m, fallback }: { a: Attachment; m: Message; fallback: ReactNode }) {
  const format = mediaFormat(a.name);
  const kind = format?.[0] ?? "video";
  const src = format ? api.mediaUrl(m.id, a.local_id) : null;
  const tooBig = a.bytes > MEDIA_MAX_BYTES;
  const [error, setError] = useState("");
  const [onScreen, setOnScreen] = useState(typeof IntersectionObserver === "undefined");
  const element = useRef<HTMLMediaElement | null>(null), card = useRef<HTMLDivElement>(null);
  const version = useRef(0);
  const release = (media = element.current) => {
    version.current++;
    if (media?.hasAttribute("src")) { media.pause(); media.removeAttribute("src"); media.load(); }
  };
  useEffect(() => {
    const lifecycle = createAttMediaLifecycle({
      initialInView: typeof IntersectionObserver === "undefined",
      initialHidden: document.hidden,
      // Dynamic ref lookup: a player in fullscreen stays alive whatever its card reports.
      isFullscreen: () => isElementFullscreen(element.current, card.current),
      setOnScreen,
      onRelease: () => release(),
    });
    const observer = typeof IntersectionObserver === "undefined" ? null : new IntersectionObserver((entries) => {
      const latest = entries[entries.length - 1];
      if (latest) lifecycle.setInView(latest.isIntersecting);
    });
    if (card.current) observer?.observe(card.current);
    const visibility = () => lifecycle.setHidden(document.hidden);
    const onFullscreen = () => lifecycle.onFullscreenChange();
    document.addEventListener("visibilitychange", visibility);
    document.addEventListener("fullscreenchange", onFullscreen);
    document.addEventListener("webkitfullscreenchange", onFullscreen);
    return () => {
      lifecycle.dispose(); observer?.disconnect();
      document.removeEventListener("visibilitychange", visibility);
      document.removeEventListener("fullscreenchange", onFullscreen);
      document.removeEventListener("webkitfullscreenchange", onFullscreen);
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);
  // a player asks for its metadata (a video also its first frame) while its card is on screen, and lets go when it is not
  useEffect(() => {
    const media = element.current;
    if (!onScreen || !media || !format || !src || tooBig) return;
    if (!media.canPlayType(format[1])) { setError(NOT_SUPPORTED); return; }
    setError("");
    media.src = src;
    return () => release(media);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [onScreen]);
  const fail = () => {
    const media = element.current;
    // Ignore stale error events after release() already stripped src.
    if (!media?.hasAttribute("src")) return;
    if (isElementFullscreen(media, card.current)) exitMediaFullscreen();
    release(media);
    setError(UNAVAILABLE);
  };
  const player = !tooBig && !!src && !!format;
  return (
    <div ref={card} className={"att-media " + kind} data-att={a.local_id}>
      {player ? (kind === "video"
        ? <video ref={(n) => { element.current = n; }} controls preload="metadata" playsInline hidden={!!error} aria-label={a.name} onError={fail} />
        : <audio ref={(n) => { element.current = n; }} controls preload="metadata" hidden={!!error} aria-label={a.name} onError={fail} />) : null}
      {fallback}
      {error || tooBig ? <span className="att-note" role="status">{tooBig ? TOO_BIG : error}</span> : null}
    </div>
  );
}
