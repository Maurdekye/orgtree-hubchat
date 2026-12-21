import { useLayoutEffect, useRef, useState } from "react";
import { api, newId } from "../api";
import { Icon } from "../lib/icons";
import { errText } from "../lib/native";
import { holdMs, pauseOthers, recordVoice, tooLarge, type Clip } from "../lib/voice";
import { VoicePlayer, voiceTime } from "./VoicePlayer";

type Props = { peer: string; of?: string; disabled: boolean; limit: number; queued: () => void };
type Take = { id: string; capture?: ReturnType<typeof recordVoice>; clip?: Clip; source?: string; sending?: boolean };

// Mobile Chromium can synthesize a click at the release coordinates,
// targeting a different control (including Send) after the row changed.
// Keep the guard through a remount, but never suppress keyboard activation
// or the next genuine press.
function guardReleaseClick() {
  const clear = () => {
    window.removeEventListener("pointerdown", clear, true);
    window.removeEventListener("click", guard, true);
  };
  const guard = (e: MouseEvent) => {
    if (!e.detail) return;
    clear();
    e.preventDefault();
    e.stopImmediatePropagation();
  };
  window.addEventListener("pointerdown", clear, true);
  window.addEventListener("click", guard, true);
}

export function VoiceNote({ peer, of, disabled, limit, queued }: Props) {
  const root = useRef<HTMLDivElement>(null);
  const audio = useRef<HTMLAudioElement>(null);
  const press = useRef<{ id: number; down: number } | null>(null);
  const active = useRef<Take | null>(null);
  const [phase, setPhase] = useState<"idle" | "waiting" | "recording" | "preview" | "error" | "sending">("idle");
  const [error, setError] = useState("");
  const [elapsed, setElapsed] = useState(0);
  const [holding, setHolding] = useState(false);
  const clip = active.current?.clip;
  const reset = () => {
    active.current?.capture?.dispose();
    active.current = null;
    press.current = null;
    setHolding(false); setError(""); setElapsed(0); setPhase("idle");
  };
  function begin() {
    if (disabled || active.current || document.hidden) return;
    pauseOthers();
    const take: Take = { id: newId() };
    active.current = take;
    setPhase("waiting"); setError("");
    take.capture = recordVoice(limit, () => setPhase("recording"), result => {
      if (active.current !== take) return;
      take.capture = undefined;
      setElapsed(0);
      if (typeof result === "string") {
        setError(result); setPhase("error"); active.current = null;
      } else {
        take.clip = result; setPhase("preview");
      }
    });
  }
  async function send() {
    const take = active.current;
    if (!take?.clip || take.sending || disabled || press.current) return;
    if (take.clip.blob.size > limit) return setError(tooLarge);
    const { name, blob } = take.clip;
    take.sending = true;
    audio.current?.pause();
    setPhase("sending"); setError("");
    try {
      const data = take.source ? null : new Uint8Array(await blob.arrayBuffer());
      if (active.current !== take) return;
      if (data) take.source = await api.savePasted(name, data);
      if (active.current !== take || !take.source) return;
      // Queue directly. Text sends save and clear the draft, consume replies
      // and commit answer picks. A voice note must do none of those things.
      await api.send({ id: take.id, peer, of, body: "", kind: null, reply_to: null,
        attachments: [{ name, bytes: blob.size, source: take.source }] });
      if (active.current === take) reset();
      queued();
    } catch (e) {
      if (active.current !== take) return;
      take.sending = false; setError(errText(e)); setPhase("preview");
    }
  }
  useLayoutEffect(() => {
    if (phase !== "recording") return;
    const at = performance.now();
    const timer = setInterval(() => setElapsed((performance.now() - at) / 1000), 250);
    return () => clearInterval(timer);
  }, [phase]);
  useLayoutEffect(() => {
    const player = audio.current;
    if (!player || !clip) return;
    const url = URL.createObjectURL(clip.blob);
    player.src = url;
    return () => { player.pause(); player.removeAttribute("src"); player.load(); URL.revokeObjectURL(url); };
  }, [clip]);
  useLayoutEffect(() => () => {
    active.current?.capture?.dispose();
    active.current = null;
  }, []);
  useLayoutEffect(() => {
    const hidden = () => {
      if (!document.hidden) return;
      audio.current?.pause();
      if (press.current) reset();
      else active.current?.capture?.stop();
    };
    const key = (e: KeyboardEvent) => {
      if (e.repeat || e.isComposing || !root.current?.getClientRects().length ||
          document.querySelector(".modal, .dialog, [role=menu]")) return;
      if (e.key === "Escape" && phase !== "idle" && phase !== "sending") reset();
      else if (e.altKey && !e.ctrlKey && !e.metaKey && !e.shiftKey && !e.getModifierState("AltGraph")
        && e.code === "KeyR" && phase === "idle" && !disabled && !e.defaultPrevented) {
        // Only the chat background, this voice control or its message box.
        // A search field, inline editor or other composer owns its own keys.
        const target = e.composedPath()[0];
        const box = root.current.closest(".comp-row")?.querySelector(".comp-box textarea");
        if (target !== document.body && target !== document.documentElement && target !== box
          && !(target instanceof Node && root.current.contains(target))) return;
        begin();
      } else return;
      e.preventDefault(); e.stopImmediatePropagation();
    };
    document.addEventListener("visibilitychange", hidden);
    window.addEventListener("keydown", key, true);
    return () => {
      document.removeEventListener("visibilitychange", hidden);
      window.removeEventListener("keydown", key, true);
    };
  });
  useLayoutEffect(() => {
    if (!press.current) root.current?.querySelector<HTMLButtonElement>("[data-focus]")?.focus({ preventScroll: true });
  }, [phase, holding]);
  const cancel = (e: React.PointerEvent) => { if (e.pointerId === press.current?.id) reset(); };
  return <div ref={root} className={"voice" + (phase === "idle" ? "" : " active")}
    onPointerCancel={cancel} onLostPointerCapture={cancel}
    onPointerUp={e => {
      const p = press.current;
      if (e.pointerId !== p?.id) return;
      press.current = null; setHolding(false);
      if (e.timeStamp - p.down >= holdMs) active.current?.capture?.stop();
    }}>
    {phase === "idle" ? <button type="button" className="icon-btn voice-start" disabled={disabled}
      aria-label="Record voice note" title="Hold to record or tap to start (Alt+R)"
      onContextMenu={e => e.preventDefault()}
      onPointerDown={e => {
        if (e.button !== 0 || !e.isPrimary || press.current || disabled) return;
        e.preventDefault();
        root.current!.setPointerCapture(e.pointerId);
        guardReleaseClick();
        press.current = { id: e.pointerId, down: e.timeStamp };
        setHolding(true); begin();
      }} onClick={e => { if (e.detail === 0) begin(); }}>
      <svg width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2.2" strokeLinecap="round" aria-hidden="true">
        <path d="M3 10v4 M7.5 6v12 M12 3v18 M16.5 7v10 M21 10v4" />
      </svg>
    </button> : <>
      {error && <span className="voice-error" role="alert">{error}</span>}
      <button className="icon-btn" aria-label={clip ? "Discard voice note" : "Cancel recording"}
        disabled={phase === "sending"} onClick={reset}><Icon name="close" /></button>
      {clip ? <>
        <audio ref={audio} preload="metadata" onPlay={e => pauseOthers(e.currentTarget)}
          onError={() => setError("Can't play this recording here.")} />
        <VoicePlayer media={audio} seconds={clip.seconds} disabled={phase === "sending"}
          onError={() => setError("Can't play this recording here.")} />
        <button className="sendbtn" aria-label="Send voice note" disabled={disabled || phase === "sending" || holding}
          onClick={send}><Icon name="send" /></button>
      </> : phase === "error" ? <button data-focus className="link" disabled={disabled} onClick={begin}>Retry</button> : <>
        <span role="status">{phase === "waiting" ? "Opening microphone…" : holding ? "Release to preview" : "Recording"}</span>
        <span>{voiceTime(elapsed)}</span>
        <button data-focus className="voice-stop" aria-label="Stop recording" disabled={phase !== "recording"}
          onClick={() => active.current?.capture?.stop()}>■ Stop</button>
      </>}
    </>}
  </div>;
}
