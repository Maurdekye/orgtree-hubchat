// Attach's safety net (user 2026-12-23 mb00582b7bcd9: "sits on attaching... forever, but if i back out the attachment is
// there already"; docs/sketches.md, "When Attach gets stuck"). The sheet closes itself when its Attach is done. Should
// that ever get lost, it closes because the message box shows the picture, and one line in the diagnostic log says
// which step was the last. The line holds words from fixed lists, a duration and whether the app was hidden: nothing of
// the picture, its name or the chat. Android and Hubchat Web keep no log: there the user is told, step included, so a
// screenshot says what the line would (coordinator 2026-12-23 m509f6721ecb5).
import { androidApp, api, isWeb } from "../api";
import { closeSketch, openSketchId } from "./sketch";
import { toast } from "./toast";

/** The steps of one Attach, in order. */
export type AttachStep = "draw" | "save" | "read" | "shown" | "taken" | "failed";
/** What the log line is about: closed by the net, given up at the limit, or closed and not redrawn. */
type Note = "rescued" | "timed out" | "not drawn";

/** After the app slept past the limit, what finished meanwhile gets this long to arrive. */
export const ATTACH_GRACE_MS = 2_000;
const DRAWN_MS = 3_000;

let step: AttachStep = "draw", began = 0, landed = 0;
const note = (what: Note) => { void api.sketchNote(what, step, Math.max(0, Date.now() - began), document.visibilityState !== "visible").catch(() => {}); };

const TOLD_MS = 10_000;
const tell = (at: string) => { if (isWeb || androidApp()) toast(`Your picture is attached. The drawing screen had got stuck (step: ${at}).`, TOLD_MS); };
/** The step the last Attach got to. */
export const stuckAt = (): AttachStep => step;

export function attachStep(s: AttachStep): void {
  if (s === "draw") began = Date.now();
  step = s;
}
/** The message box shows the picture sheet `id` made. The sheet closes itself in the same moment, before this timer. */
export function sketchLanded(id: number): void {
  if (openSketchId() !== id) return;
  landed = id;
  setTimeout(settleSketch, 0);
}
/** Closes the open sheet if its picture is in the message box already. */
export function settleSketch(): boolean {
  if (!landed || openSketchId() !== landed) return false;
  note("rescued");
  closeSketch(landed);
  tell(step);
  return true;
}
export const noteTimedOut = () => note("timed out");
/** After the sheet closed: a screen that shows no new frame would still show "Attaching…". The user is told with the
 *  first frame that comes after all (back in the app, a touch). */
export function expectFrame(): void {
  let drawn = false, noted = false;
  requestAnimationFrame(() => { drawn = true; if (noted) tell("not drawn"); });
  const wait = () => {
    const due = Date.now() + DRAWN_MS;
    setTimeout(() => {
      if (drawn || document.visibilityState !== "visible") return;
      // much too late: the app slept, and the first frame since may only be on its way
      if (Date.now() - due > 1000) { wait(); return; }
      noted = true;
      note("not drawn");
    }, DRAWN_MS);
  };
  wait();
}
