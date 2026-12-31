// Inline video and audio (Hubchat 1.2.7; user 2026-10-30 14:24Z and 14:33Z), as Orgtree's media card plays them
// (renderer canvas/media.tsx after its 4.5.3 fix, kept in step for symmetry): a video opens on render, its player and
// first frame showing while it is on screen (preload="metadata"), and only its own controls play it, fullscreen
// included; audio is the same (user 2026-11-10, "audio ... should work like video": its player is visible on render, no
// Play audio button, no autoplay). Scrolled away, hidden, or gone with its chat, a
// player lets go of its file and comes back paused: it never plays on its own. The file row below keeps Download,
// Open and progress. The bytes come through hcmedia (lib/media.ts), never a download.
// A voice note shows only its player (user 2026-12-31): the card comes back when it can't be played, and `state` is what
// a transfer has to say. Hubchat Web has no hcmedia, so a voice note's bytes are read whole there, as a picture's are.
import { useEffect, useRef, useState, type ReactNode } from "react";
import type { Attachment, Message } from "../api";
import { VoicePlayer } from "./VoicePlayer";
import { pauseOthers } from "../lib/voice";
import { attMediaUrl, attPreview } from "../lib/attops";
import { PREVIEW_MAX } from "../lib/images";
import {
  blurEditableForMediaControl,
  createAttMediaLifecycle,
  exitMediaFullscreen,
  isElementFullscreen,
  isMediaActivelyPlaying,
  isSoftKeyboardOpen,
  type AttMediaLifecycle,
} from "../lib/attMediaLifecycle";
import { MEDIA_MAX_BYTES, NOT_SUPPORTED, TOO_BIG, UNAVAILABLE, isVoiceNote, mediaFormat } from "../lib/media";

export function AttMedia({ a, m, fallback, state }: { a: Attachment; m: Message; fallback: ReactNode; /** a voice note's line under its player */ state?: ReactNode }) {
  const format = mediaFormat(a.name);
  const voice = isVoiceNote(a.name);
  const kind = format?.[0] ?? "video";
  const src = format ? attMediaUrl(m, a) : null;
  const tooBig = a.bytes > MEDIA_MAX_BYTES;
  const whole = voice && !src && a.bytes <= PREVIEW_MAX;
  const player = !tooBig && !!format && (!!src || whole);
  const [ready, setReady] = useState(!whole);
  const [error, setError] = useState("");
  const [onScreen, setOnScreen] = useState(typeof IntersectionObserver === "undefined");
  const element = useRef<HTMLMediaElement | null>(null), card = useRef<HTMLDivElement>(null);
  const lifecycleRef = useRef<AttMediaLifecycle | null>(null);
  const version = useRef(0);
  const release = (media = element.current) => {
    version.current++;
    if (media?.hasAttribute("src")) { media.pause(); media.removeAttribute("src"); media.load(); }
  };
  useEffect(() => {
    const lifecycle = createAttMediaLifecycle({
      initialInView: typeof IntersectionObserver === "undefined",
      initialHidden: document.hidden,
      // Dynamic ref lookup: a player in fullscreen or actively playing stays alive even off screen.
      isFullscreen: () => isElementFullscreen(element.current, card.current),
      isPlaying: () => isMediaActivelyPlaying(element.current),
      setOnScreen,
      onRelease: () => release(),
    });
    lifecycleRef.current = lifecycle;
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
      lifecycleRef.current = null;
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
    if (!onScreen || !media || !format || !player) return;
    if (!media.canPlayType(format[1])) { setError(NOT_SUPPORTED); return; }
    setError("");
    if (src) {
      media.src = src;
      return () => release(media);
    }
    let live = true, url = "";
    attPreview(m, a).then((buf) => {
      if (!live) return;
      media.src = url = URL.createObjectURL(new Blob([buf], { type: format[1] }));
      setReady(true);
    }, () => { if (live) setError(UNAVAILABLE); });
    return () => { live = false; setReady(false); release(media); if (url) URL.revokeObjectURL(url); };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [onScreen]);
  // Clear stale composer focus before Android GestureTap when the keyboard is closed (no layout shift);
  // if the keyboard is already open, wait until click/play lands so the controls do not jump under the tap.
  const onMediaPress = () => {
    if (!isSoftKeyboardOpen()) blurEditableForMediaControl(element.current);
  };
  const onMediaCommit = () => {
    blurEditableForMediaControl(element.current);
  };
  const onPlaybackChange = () => {
    lifecycleRef.current?.onPlaybackChange();
  };
  const onPlay = () => {
    if (element.current) pauseOthers(element.current);
    blurEditableForMediaControl(element.current);
    lifecycleRef.current?.onPlaybackChange();
  };
  const fail = () => {
    const media = element.current;
    // Ignore stale error events after release() already stripped src.
    if (!media?.hasAttribute("src")) return;
    if (isElementFullscreen(media, card.current)) exitMediaFullscreen();
    release(media);
    setError(UNAVAILABLE);
  };
  const alone = voice && player && !error;
  const mediaHandlers = {
    onTouchStartCapture: onMediaPress,
    onPointerDownCapture: onMediaPress,
    onClickCapture: onMediaCommit,
    onPlay,
    onPlaying: onPlaybackChange,
    onPause: onPlaybackChange,
    onEnded: onPlaybackChange,
    onError: fail,
  };
  return (
    <div ref={card} className={"att-media " + kind + (voice ? " voice-note" : "")} data-att={a.local_id}>
      {player ? (kind === "video"
        ? <video ref={(n) => { element.current = n; }} controls preload="metadata" playsInline hidden={!!error} aria-label={a.name} {...mediaHandlers} />
        : <audio ref={(n) => { element.current = n; }} controls={!voice} preload="metadata" hidden={voice || !!error} aria-label={a.name} {...mediaHandlers} />) : null}
      {alone ? <><VoicePlayer media={element} disabled={!ready} onError={fail} />{state}</> : fallback}
      {error || tooBig ? <span className="att-note" role="status">{tooBig ? TOO_BIG : error}</span> : null}
    </div>
  );
}
