import { useLayoutEffect, useRef, useState } from "react";
import { api, newId, type NewOutgoing } from "../api";
import { Icon } from "../lib/icons";
import { errText } from "../lib/native";
import { holdMs, pauseOthers, recordVoice, tooLarge, unsent, type Take } from "../lib/voice";
import { VoicePlayer, voiceTime } from "./VoicePlayer";

type Props = {
  peer: string; of?: string; disabled: boolean; limit: number;
  /** The message box has text: no new recording starts, and the button is gone (user 2026-12-23 m962149d94626). */
  typed: boolean;
  /** What the message box's next message answers: its replies and the options picked. */
  answering: () => Pick<NewOutgoing, "reply_to" | "replies" | "answers">;
  /** `m` is in the outbox: what it answered is done with. */
  queued: (m: NewOutgoing) => void;
  /** Hands the message to its outbox: a chat's, or a feed's (the same id twice is one message in both). */
  post: (m: NewOutgoing) => Promise<unknown>;
  /** The control has taken the message box's row, or given it back. While the button is held it isn't said yet: what is then
   *  shown under the row on Android would come under the finger, whose long press selects that text and ends the hold. */
  onOpen: (open: boolean) => void;
};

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

export function VoiceNote({ peer, of, disabled, limit, typed, answering, queued, post, onOpen }: Props) {
  const root = useRef<HTMLDivElement>(null);
  const audio = useRef<HTMLAudioElement>(null);
  const press = useRef<{ id: number; down: number } | null>(null);
  const active = useRef<Take | null>(null);
  const [phase, setPhase] = useState<"idle" | "waiting" | "recording" | "preview" | "error" | "sending">("idle");
  const [error, setError] = useState("");
  const [elapsed, setElapsed] = useState(0);
  const [holding, setHolding] = useState(false);
  const clip = active.current?.clip;
  const chat = JSON.stringify([peer, of]);
  const reset = () => {
    active.current?.capture?.dispose();
    active.current = null;
    unsent.delete(chat);
    press.current = null;
    setHolding(false); setError(""); setElapsed(0); setPhase("idle");
  };
  /** Shows `take` here: its later steps may end after another chat was opened. */
  function show(take: Take) {
    active.current = take;
    take.tell = () => {
      if (active.current !== take) return;
      if (take.sent) return reset();
      setElapsed(0);
      if (take.failed) {
        setError(take.failed); setPhase("error"); active.current = null;
        return;
      }
      setError(take.error ?? "");
      setPhase(take.sending ? "sending" : take.clip ? "preview" : take.started ? "recording" : "waiting");
    };
    take.tell();
  }
  /** The press was taken away: what it recorded goes. Before the microphone is open that is Android's question, which
   *  hides the page and takes the touch: the answer is waited for, as a refusal has to say where access is given. */
  function interrupted() {
    if (!active.current || active.current.started) return reset();
    press.current = null; setHolding(false);
    active.current.capture?.stop();
  }
  function begin() {
    if (disabled || typed || active.current || document.hidden) return;
    pauseOthers();
    const take: Take = { id: newId() };
    show(take);
    take.capture = recordVoice(limit, () => { take.started = true; take.tell?.(); }, result => {
      take.capture = undefined;
      if (result === "") { if (active.current === take) reset(); return; }
      if (typeof result === "string") {
        take.failed = result;
        if (unsent.get(chat) === take) unsent.delete(chat);
      } else take.clip = result;
      take.tell?.();
    });
  }
  async function send() {
    const take = active.current;
    if (!take?.clip || take.sending || disabled || press.current) return;
    if (take.clip.blob.size > limit) return setError(tooLarge);
    const { name, blob } = take.clip;
    // as they are when Send is pressed, in this chat
    const answers = answering();
    take.sending = true; take.error = undefined;
    audio.current?.pause();
    take.tell?.();
    try {
      const data = take.source ? null : new Uint8Array(await blob.arrayBuffer());
      if (data) take.source = await api.savePasted(name, data);
      if (!take.source) throw Error("Couldn't save the recording. Try again.");
      // Queue directly: the message box's files and question stay as they are.
      // Its replies and picks go along, as with a text message.
      const m = { id: take.id, peer, of, body: "", kind: null, attachments: [{ name, bytes: blob.size, source: take.source }], ...answers };
      await post(m);
      take.sent = true;
      if (unsent.get(chat) === take) unsent.delete(chat);
      queued(m);
    } catch (e) {
      take.error = errText(e);
    }
    take.sending = false;
    take.tell?.();
  }
  const open = phase !== "idle";
  useLayoutEffect(() => { onOpen(open && !holding); }, [open && !holding]);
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
  // What wasn't sent stays with its chat, as its text and files do. A
  // recording still under way ends here and waits as a preview.
  useLayoutEffect(() => {
    const left = unsent.get(chat);
    if (left) show(left);
    return () => {
      const take = active.current;
      active.current = null;
      if (!take) return;
      if (!take.clip && !take.started) return take.capture?.dispose();
      unsent.set(chat, take);
      take.capture?.stop();
    };
  }, []);
  useLayoutEffect(() => {
    const hidden = () => {
      if (!document.hidden) return;
      audio.current?.pause();
      if (press.current) interrupted();
      else active.current?.capture?.stop();
    };
    const key = (e: KeyboardEvent) => {
      if (e.repeat || e.isComposing || !root.current?.getClientRects().length ||
          document.querySelector(".modal, .dialog, [role=menu]")) return;
      if (e.key === "Escape" && phase !== "idle" && phase !== "sending") reset();
      else if (e.altKey && !e.ctrlKey && !e.metaKey && !e.shiftKey && !e.getModifierState("AltGraph")
        && e.code === "KeyR" && phase === "idle" && !disabled && !typed && !e.defaultPrevented) {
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
  const cancel = (e: React.PointerEvent) => { if (e.pointerId === press.current?.id) interrupted(); };
  // (hidden, its shortcut does nothing either)
  return <div ref={root} className={"voice" + (phase === "idle" ? "" : " active")} hidden={typed && phase === "idle"}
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
      </> : phase === "error" ? <button data-focus className="link" disabled={disabled || typed} onClick={begin}>Retry</button> : <>
        <span role="status">{phase === "waiting" ? "Opening microphone…" : holding ? "Release to preview" : "Recording"}</span>
        <span>{voiceTime(elapsed)}</span>
        <button data-focus className="voice-stop" aria-label="Stop recording" disabled={phase !== "recording"}
          onClick={() => active.current?.capture?.stop()}>■ Stop</button>
      </>}
    </>}
  </div>;
}
