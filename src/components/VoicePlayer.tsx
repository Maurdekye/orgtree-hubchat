import { useLayoutEffect, useRef, useState, type RefObject } from "react";
import "./voice.css";

export const voiceTime = (n: number) => Math.floor(n / 60) + ":" + String(Math.floor(n % 60)).padStart(2, "0");

// Decorative seek track, not a decoded copy of a potentially large file.
const bars = [30, 52, 38, 72, 58, 90, 66, 40, 24, 35, 57, 79, 49, 72, 46, 24, 44, 69,
  94, 66, 45, 57, 32, 26, 42, 74, 54, 82, 70, 49, 28, 37, 61, 41, 28];

export function VoicePlayer({ media, seconds = 0, disabled, onError }: {
  media: RefObject<HTMLMediaElement | null>; seconds?: number; disabled?: boolean; onError: () => void;
}) {
  const [playing, setPlaying] = useState(false);
  const [elapsed, setElapsed] = useState(0);
  const [length, setLength] = useState(seconds);
  const play = useRef<HTMLButtonElement>(null);
  useLayoutEffect(() => {
    const a = media.current;
    if (!a) return;
    const sync = () => {
      setPlaying(!a.paused);
      setElapsed(a.currentTime);
      const end = a.seekable.length ? a.seekable.end(a.seekable.length - 1) : 0;
      setLength(Number.isFinite(a.duration) ? a.duration : seconds || (Number.isFinite(end) ? end : 0));
    };
    const events = ["loadedmetadata", "durationchange", "timeupdate", "progress", "play", "pause", "emptied"];
    events.forEach(e => a.addEventListener(e, sync));
    sync();
    return () => events.forEach(e => a.removeEventListener(e, sync));
  }, [media, seconds]);
  return <div className="voice-player">
    <button ref={play} data-focus className="icon-btn" disabled={disabled} aria-label={playing ? "Pause" : "Play voice note"}
      onClick={() => {
        const a = media.current;
        if (!a) return;
        if (a.paused) void a.play().catch(e => { if (e.name !== "AbortError" && play.current) onError(); });
        else a.pause();
      }}>{playing ? "Ⅱ" : "▶"}</button>
    <div className="voice-track">
      <div className="voice-wave" aria-hidden="true">
        {bars.map((height, i) => <i key={i} style={{ height: height + "%" }}
          className={length && i / bars.length < elapsed / length ? "played" : ""} />)}
      </div>
      <input type="range" aria-label="Seek voice note" min="0" max={length} step="0.1" disabled={!length || disabled}
        value={Math.min(elapsed, length)} onChange={e => { if (media.current) media.current.currentTime = Number(e.target.value); }} />
      <div className="voice-time"><span>{voiceTime(elapsed)}</span><span>{length ? voiceTime(Math.ceil(length)) : "–:––"}</span></div>
    </div>
  </div>;
}
