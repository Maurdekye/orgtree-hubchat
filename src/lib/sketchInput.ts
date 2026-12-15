// Which presses, moves and releases on the sketch page make a gesture (docs/sketches.md, "Touch"). Pure: no DOM, so
// tools/sketch-input.test.ts drives it with the exact event sequences each engine sends.
//
// Two sources reach the page. Pointer events: mouse, pen and, on Chromium (Windows, Android), touch. Touch events: on
// Linux, WebKitGTK sends a finger only as touchstart/touchmove/touchend, then one LATE mouse-type pointerdown/up where
// the finger lifted (WebKit r279944; user 2026-12-08 "i cant draw on a sketch on hubuchat on my frame"). So:
//  - for drawing/editing tools, one contact at a time: a second finger, pen or button never starts a second gesture;
//  - when `canPinch()` is true (Pan/Crop on touch devices; user 2026-12-15 mbf02c0bbdd14), a second touch finger
//    cancels any uncommitted one-finger pan/crop and starts a two-finger pinch (`pinchStart`/`pinchMove`/`pinchEnd`);
//    lifting one finger drains remaining touch contacts until all lift (or a second finger lands again) so the lift
//    never triggers a stray one-finger pan;
//  - once a touch-type pointer was seen, the engine sends touch as pointers: touch events start nothing from then on
//    (Chromium sends both for one finger, and the pointer comes first); a touch-event contact already down still
//    moves and ends (it owns the gesture: first contact wins);
//  - while a touch-event contact is down, every pointer event is the engine's emulation and is ignored, and so is a
//    mouse press within SUPPRESS_MS and SUPPRESS_PX of where the last touch was (WebKitGTK's late press at the lift);
//  - pointer capture is asked for but not relied on: if it throws, the gesture goes on with the page's own events.
// Pressure and `buttons` are never read: a pen touching with pressure 0 and an emulated mouse still draw.

export type ClientPt = { clientX: number; clientY: number };
/** The page's gestures: `start` says whether this press starts one that follows moves (a stroke, a pan, a pin or a crop
 *  edge being dragged) or was all there was to it (a text or pin placed, an edit finished); `where` is what was
 *  pressed (the page, a crop handle, or the surrounding margin). `prevent` cancels the event's default (scrolling,
 *  emulated clicks, page zoom). Optional pinch callbacks run only when `canPinch()` returns true. */
export interface SketchSink<W> {
  start(p: ClientPt, where: W, prevent: () => void): boolean;
  move(p: ClientPt): void;
  end(): void;
  cancel?(): void;
  canPinch?(): boolean;
  pinchStart?(a: ClientPt, b: ClientPt, prevent: () => void): void;
  pinchMove?(a: ClientPt, b: ClientPt): void;
  pinchEnd?(): void;
}
export type PointerIn = ClientPt & { pointerId: number; pointerType: string; button: number };
export type TouchIn = ClientPt & { identifier: number };

export const SUPPRESS_MS = 600;
export const SUPPRESS_PX = 12;

type Active =
  | { kind: "single"; src: "pointer"; id: number }
  | { kind: "single"; src: "touch"; id: number; follow: boolean }
  | { kind: "pinch"; src: "pointer" | "touch"; a: number; b: number }
  | { kind: "drain"; src: "pointer" | "touch" };

export class SketchInput<W> {
  private active: Active | null = null;
  private touchPointers = false;
  private lastTouch: { at: number; x: number; y: number } | null = null;
  private ptrTouches = new Map<number, ClientPt>();
  private domTouches = new Map<number, ClientPt>();
  sink: SketchSink<W>;
  private now: () => number;
  // (no parameter properties: node --test strips types only)
  constructor(sink: SketchSink<W>, now: () => number = () => performance.now()) { this.sink = sink; this.now = now; }

  /** Abort any active gesture and clear tracked touch contacts without forgetting engine detection or emulation guard. */
  resetGestures(): void {
    const a = this.active;
    this.active = null;
    this.ptrTouches.clear();
    this.domTouches.clear();
    if (!a) return;
    if (a.kind === "pinch") this.sink.pinchEnd?.();
    else if (a.kind === "single" && (a.src === "pointer" || a.follow)) {
      if (this.sink.cancel) this.sink.cancel(); else this.sink.end();
    }
  }

  /** A pointerdown on `where`. `capture` asks for pointer capture (it may throw: ignored). */
  pointerDown(e: PointerIn, where: W, capture: () => void, prevent: () => void): void {
    if (e.pointerType === "touch") this.touchPointers = true;
    if (e.button !== 0 || this.emulated(e)) return;
    if (e.pointerType === "touch") {
      if (this.active?.src === "touch") return;
      if (this.sink.canPinch?.()) {
        this.ptrTouches.set(e.pointerId, { clientX: e.clientX, clientY: e.clientY });
        if (this.ptrTouches.size >= 2) {
          prevent();
          if (this.active?.kind === "single") {
            if (this.sink.cancel) this.sink.cancel(); else this.sink.end();
            this.active = null;
          }
          if (!this.active || this.active.kind === "drain") {
            const [[idA, ptA], [idB, ptB]] = [...this.ptrTouches.entries()];
            this.active = { kind: "pinch", src: "pointer", a: idA, b: idB };
            try { capture(); } catch { /* page/window listeners still receive pointer events */ }
            this.sink.pinchStart?.(ptA, ptB, prevent);
          } else {
            try { capture(); } catch { /* ignore */ }
          }
          return;
        }
        if (this.active) return;
        if (!this.sink.start(e, where, prevent)) {
          try { capture(); } catch { /* margin touch kept for a potential second-finger pinch */ }
          return;
        }
        this.active = { kind: "single", src: "pointer", id: e.pointerId };
        try { capture(); } catch { /* the page's own events still reach it while the pointer is over it */ }
        return;
      }
    }
    if (this.active) return;
    if (!this.sink.start(e, where, prevent)) return;
    this.active = { kind: "single", src: "pointer", id: e.pointerId };
    try { capture(); } catch { /* the page's own events still reach it while the pointer is over it */ }
  }
  pointerMove(e: PointerIn): void {
    if (e.pointerType === "touch" && this.ptrTouches.has(e.pointerId)) {
      this.ptrTouches.set(e.pointerId, { clientX: e.clientX, clientY: e.clientY });
    }
    const a = this.active;
    if (!a || a.src !== "pointer") return;
    if (a.kind === "pinch") {
      if (e.pointerId !== a.a && e.pointerId !== a.b) return;
      const ptA = this.ptrTouches.get(a.a), ptB = this.ptrTouches.get(a.b);
      if (ptA && ptB) this.sink.pinchMove?.(ptA, ptB);
      return;
    }
    if (a.kind === "single" && a.id === e.pointerId) this.sink.move(e);
  }
  /** pointerup, pointercancel and lostpointercapture alike (the first one ends it). */
  pointerUp(e: PointerIn): void {
    if (e.pointerType === "touch") this.ptrTouches.delete(e.pointerId);
    const a = this.active;
    if (!a || a.src !== "pointer") return;
    if (a.kind === "pinch") {
      if (e.pointerId !== a.a && e.pointerId !== a.b) return;
      this.sink.pinchEnd?.();
      this.active = this.ptrTouches.size > 0 ? { kind: "drain", src: "pointer" } : null;
      return;
    }
    if (a.kind === "drain") {
      if (this.ptrTouches.size === 0) this.active = null;
      return;
    }
    if (a.id !== e.pointerId) return;
    this.active = null;
    this.sink.end();
  }

  /** A touchstart on `where` with its changed touches. */
  touchStart(touches: TouchIn[], where: W, prevent: () => void): void {
    if (this.touchPointers || !touches.length) return;
    prevent();
    if (this.sink.canPinch?.()) {
      for (const t of touches) {
        this.note(t);
        this.domTouches.set(t.identifier, { clientX: t.clientX, clientY: t.clientY });
      }
      if (this.domTouches.size >= 2) {
        if (this.active?.kind === "single" && this.active.src === "touch") {
          if (this.active.follow) {
            if (this.sink.cancel) this.sink.cancel(); else this.sink.end();
          }
          this.active = null;
        }
        if (!this.active || this.active.kind === "drain") {
          const [[idA, ptA], [idB, ptB]] = [...this.domTouches.entries()];
          this.active = { kind: "pinch", src: "touch", a: idA, b: idB };
          this.sink.pinchStart?.(ptA, ptB, prevent);
        }
        return;
      }
      if (this.active) return;
      const t = touches[0]!;
      this.active = { kind: "single", src: "touch", id: t.identifier, follow: false };
      this.active.follow = this.sink.start(t, where, () => {});
      return;
    }
    if (this.active) return;
    const t = touches[0]!;
    this.note(t);
    this.active = { kind: "single", src: "touch", id: t.identifier, follow: false };
    this.active.follow = this.sink.start(t, where, () => {});
  }
  touchMove(touches: TouchIn[], prevent: () => void): void {
    for (const t of touches) {
      if (this.domTouches.has(t.identifier)) {
        this.note(t);
        this.domTouches.set(t.identifier, { clientX: t.clientX, clientY: t.clientY });
      }
    }
    const a = this.active;
    if (!a || a.src !== "touch") return;
    if (a.kind === "pinch") {
      if (!touches.some((x) => x.identifier === a.a || x.identifier === a.b)) return;
      prevent();
      const ptA = this.domTouches.get(a.a), ptB = this.domTouches.get(a.b);
      if (ptA && ptB) this.sink.pinchMove?.(ptA, ptB);
      return;
    }
    if (a.kind === "drain") {
      if (touches.some((x) => this.domTouches.has(x.identifier))) prevent();
      return;
    }
    const t = touches.find((x) => x.identifier === a.id);
    if (!t) return;
    prevent();
    this.note(t);
    if (a.follow) this.sink.move(t);
  }
  /** touchend and touchcancel alike. */
  touchEnd(touches: TouchIn[], prevent: () => void): void {
    for (const t of touches) {
      if (this.domTouches.has(t.identifier)) {
        this.note(t);
        this.domTouches.delete(t.identifier);
      }
    }
    const a = this.active;
    if (!a || a.src !== "touch") return;
    if (a.kind === "pinch") {
      const hit = touches.find((x) => x.identifier === a.a || x.identifier === a.b);
      if (!hit) return;
      prevent();
      this.note(hit);
      this.sink.pinchEnd?.();
      this.active = this.domTouches.size > 0 ? { kind: "drain", src: "touch" } : null;
      return;
    }
    if (a.kind === "drain") {
      prevent();
      for (const t of touches) this.note(t);
      if (this.domTouches.size === 0) this.active = null;
      return;
    }
    const t = touches.find((x) => x.identifier === a.id);
    if (!t) return;
    prevent();
    this.note(t);
    this.active = null;
    if (a.follow) this.sink.end();
  }

  private note(t: TouchIn) { this.lastTouch = { at: this.now(), x: t.clientX, y: t.clientY }; }
  private emulated(e: PointerIn): boolean {
    const l = this.lastTouch;
    return e.pointerType === "mouse" && !!l && this.now() - l.at < SUPPRESS_MS && Math.hypot(e.clientX - l.x, e.clientY - l.y) < SUPPRESS_PX;
  }
}
