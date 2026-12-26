import { androidApp, api, isWeb } from "../api";

// Recording belongs to one mounted composer. Never fall back to a network
// recorder or request even a temporary microphone until the user starts it.
const formats = [
  ["audio/mp4;codecs=mp4a.40.2", "m4a"],
  ["audio/mp4", "m4a"],
  ["audio/webm;codecs=opus", "webm"],
  ["audio/ogg;codecs=opus", "ogg"],
] as const;

// A browser's claimed support can differ from what its recorder emits.
// Recognize the container without decoding or rewriting the audio.
async function matchesContainer(blob: Blob, ext: string) {
  const b = new Uint8Array(await blob.slice(0, 12).arrayBuffer());
  if (b.length < 12) return false;
  if (ext === "m4a") return String.fromCharCode(...b.slice(4, 8)) === "ftyp";
  if (ext === "ogg") return String.fromCharCode(...b.slice(0, 4)) === "OggS";
  return b[0] === 0x1a && b[1] === 0x45 && b[2] === 0xdf && b[3] === 0xa3;
}

export const holdMs = 300;
export interface Clip { blob: Blob; name: string; seconds: number }
export const tooLarge = "Voice note too large. Try a shorter recording.";
const unavailable = "Recording unavailable. Use a secure connection and a browser with audio recording.";
const denied = "Microphone blocked. Allow microphone access in app or site settings, then retry.";

/** A recording and what became of it. */
export interface Take {
  id: string; capture?: ReturnType<typeof recordVoice>; started?: boolean; clip?: Clip; source?: string;
  sending?: boolean; sent?: boolean; failed?: string; error?: string; tell?: () => void;
}
/** Recordings left unsent when their chat was closed, by chat; in memory
 *  only, until sent, discarded or the app ends. */
export const unsent = new Map<string, Take>();

export function pauseOthers(except?: HTMLMediaElement) {
  document.querySelectorAll<HTMLMediaElement>("audio, video").forEach(m => {
    if (m !== except && !m.paused) m.pause();
  });
}

/** Whether the user is asked for access while the microphone opens, told once it is open. Android and a browser say
 *  beforehand whether they will ask: the Android app's page often has no focus to lose to the question (measured
 *  2026-12-26). On a desktop the question takes the focus from the window, which a slow microphone doesn't. */
function watchAsked(): () => Promise<boolean> {
  const before = isWeb ? navigator.permissions?.query({ name: "microphone" as PermissionName }).then(p => p.state === "prompt")
    : androidApp() ? api.microphoneAllowed().then(yes => yes === false) : null;
  if (isWeb || before) {
    const known = Promise.resolve(before ?? false).catch(() => false);
    return () => known;
  }
  let asked = false;
  const lost = () => { asked = true; };
  window.addEventListener("blur", lost);
  return async () => { window.removeEventListener("blur", lost); return asked; };
}

/** `finish("")`: it was stopped before the microphone was open because the user was asked for access (on Android the
 *  finger lets go for that): nothing was recorded, and that is no fault. */
export function recordVoice(limit: number, started: () => void, finish: (result: Clip | string) => void) {
  let live = true, stopping = false, bytes = 0, start = 0, end = 0;
  let stream: MediaStream | undefined, recorder: MediaRecorder | undefined;
  const chunks: Blob[] = [];
  const release = () => stream?.getTracks().forEach(t => t.stop());
  const dispose = () => {
    live = false;
    try { if (recorder?.state === "recording") recorder.stop(); } catch { /* track shutdown below */ }
    release();
  };
  const done = (result: Clip | string) => {
    if (!live) return;
    dispose();
    finish(result);
  };
  const stop = () => {
    if (!live || stopping) return;
    stopping = true;
    end = performance.now();
    if (!recorder) return; // still opening: `open` ends it, or says why it can't be opened
    try { if (recorder.state === "recording") recorder.stop(); }
    catch { done("Couldn't finish recording. Try again."); }
    release();
  };
  async function open() {
    if (!navigator.mediaDevices?.getUserMedia || typeof MediaRecorder === "undefined") return done(unavailable);
    const player = document.createElement("audio");
    const format = formats.find(([mime]) => MediaRecorder.isTypeSupported(mime) && player.canPlayType(mime));
    if (!format) return done(unavailable);
    const [mimeType, ext] = format;
    const wasAsked = watchAsked();
    try { stream = await navigator.mediaDevices.getUserMedia({ audio: { channelCount: 1 }, video: false }); }
    catch (e) { void wasAsked(); throw e; }
    const asked = wasAsked();
    if (live && stopping) return done(await asked ? "" : "Microphone wasn't ready. Try again.");
    if (!live || document.hidden) { release(); done("Recording interrupted."); return; }
    recorder = new MediaRecorder(stream, { mimeType, audioBitsPerSecond: 64000 });
    recorder.onerror = () => done("Recording failed. Check the microphone and try again.");
    recorder.ondataavailable = ({ data }) => {
      if (!live || !data.size) return;
      bytes += data.size;
      if (bytes > limit) return done(tooLarge);
      chunks.push(data);
      if (bytes >= limit - Math.min(16384, limit / 10)) stop();
    };
    recorder.onstop = () => {
      if (!live) return;
      if (!bytes) return done("No audio recorded. Try again.");
      const blob = new Blob(chunks, { type: mimeType });
      release();
      const seconds = ((end || performance.now()) - start) / 1000;
      void matchesContainer(blob, ext).then(ok => {
        if (!ok) return done("Unrecognized recording format. Try another browser.");
        done({ blob, name: "voice-note-" + Date.now() + "." + ext, seconds });
      }, () => done("Couldn't read the recording. Try again."));
    };
    stream.getAudioTracks().forEach(t => t.addEventListener("ended", stop, { once: true }));
    start = performance.now();
    recorder.start(500);
    started();
  }
  void open().catch(e => done(e?.name === "NotAllowedError" || e?.name === "SecurityError"
    ? denied : "Couldn't start the microphone. Check the device and try again."));
  return { stop, dispose };
}
