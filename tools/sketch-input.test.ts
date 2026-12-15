// Which input makes a sketch gesture (src/lib/sketchInput.ts; docs/sketches.md "Touch"): the exact event sequences
// each engine sends, recorded as the gestures the page sees. User 2026-12-08: "i cant draw on a sketch on hubuchat on
// my frame" (touchscreen, Hubchat 1.7.1, Linux = WebKitGTK), "i can seemingly write text fine".
//   node --test tools/sketch-input.test.ts
import { test } from "node:test";
import assert from "node:assert/strict";
import { SketchInput, SUPPRESS_MS, type PointerIn, type TouchIn } from "../src/lib/sketchInput.ts";
import { HOME, MAX_SCALE, MIN_SCALE, pinchView, type View } from "../src/components/pinchmath.ts";

type Tool = "pen" | "text" | "crop";
/** The page: a pen/crop press starts a gesture that follows moves; a text press only places a field; "bg" starts nothing. */
function rig(tool: Tool = "pen") {
  let t = 1000;
  const log: string[] = [];
  const page = {
    tool,
    canPinch() { return page.tool === "crop"; },
    start(p: { clientX: number; clientY: number }, where: string) {
      if (where === "bg") return false;
      log.push(`start ${where} ${p.clientX},${p.clientY}`);
      return page.tool === "pen" || page.tool === "crop";
    },
    move(p: { clientX: number; clientY: number }) { log.push(`move ${p.clientX},${p.clientY}`); },
    end() { log.push("end"); },
    cancel() { log.push("cancel"); },
    pinchStart(a: { clientX: number; clientY: number }, b: { clientX: number; clientY: number }) {
      log.push(`pinchStart ${a.clientX},${a.clientY} ${b.clientX},${b.clientY}`);
    },
    pinchMove(a: { clientX: number; clientY: number }, b: { clientX: number; clientY: number }) {
      log.push(`pinchMove ${a.clientX},${a.clientY} ${b.clientX},${b.clientY}`);
    },
    pinchEnd() { log.push("pinchEnd"); },
  };
  const input = new SketchInput<string>(page, () => t);
  const noop = () => {};
  const pd = (o: Partial<PointerIn>, capture: () => void = noop, where = "page", prevent: () => void = noop) =>
    input.pointerDown({ pointerId: 1, pointerType: "mouse", button: 0, clientX: 0, clientY: 0, ...o }, where, capture, prevent);
  const pm = (o: Partial<PointerIn>) => input.pointerMove({ pointerId: 1, pointerType: "mouse", button: -1, clientX: 0, clientY: 0, ...o });
  const pu = (o: Partial<PointerIn>) => input.pointerUp({ pointerId: 1, pointerType: "mouse", button: 0, clientX: 0, clientY: 0, ...o });
  const tc = (id: number, x: number, y: number): TouchIn[] => [{ identifier: id, clientX: x, clientY: y }];
  return {
    log, page, input, pd, pm, pu, tc,
    wait(ms: number) { t += ms; },
    strokes() { return log.filter((l) => l.startsWith("start")).length; },
  };
}

test("RED WebKitGTK finger drag: touch events, then a late mouse press at the lift: one stroke of 6 points, no dot", () => {
  const r = rig("pen");
  let prevented = 0;
  const prevent = () => { prevented++; };
  r.input.touchStart(r.tc(0, 10, 10), "page", prevent);
  for (let i = 1; i <= 5; i++) { r.wait(16); r.input.touchMove(r.tc(0, 10 + i * 10, 10), prevent); }
  r.wait(16); r.input.touchEnd(r.tc(0, 60, 10), prevent);
  // WebKitGTK's emulation: press and release together where the finger lifted
  r.wait(30); r.pd({ clientX: 60, clientY: 10 }); r.pu({ clientX: 60, clientY: 10 });
  assert.deepEqual(r.log, ["start page 10,10", "move 20,10", "move 30,10", "move 40,10", "move 50,10", "move 60,10", "end"]);
  assert.equal(prevented, 7, "every touch event's default is cancelled (no scroll, no emulated click)");
});

test("WebKitGTK tap with Text: one field, the late mouse press opens no second one (1.7.1 placed it by that press)", () => {
  const r = rig("text");
  r.input.touchStart(r.tc(0, 40, 40), "page", () => {});
  r.wait(80); r.input.touchEnd(r.tc(0, 40, 40), () => {});
  r.wait(40); r.pd({ clientX: 40, clientY: 40 }); r.pu({ clientX: 40, clientY: 40 });
  assert.deepEqual(r.log, ["start page 40,40"]);
});

test("RED pointer capture throwing does not stick: the stroke goes on and the next press still starts", () => {
  const r = rig("pen");
  assert.doesNotThrow(() => r.pd({ pointerType: "pen", clientX: 5, clientY: 5 }, () => { throw new DOMException("No active pointer", "NotFoundError"); }));
  r.pm({ pointerType: "pen", clientX: 9, clientY: 5 });
  r.pu({ pointerType: "pen", clientX: 9, clientY: 5 });
  r.page.tool = "text";
  r.pd({ pointerType: "pen", clientX: 30, clientY: 30 });
  assert.deepEqual(r.log, ["start page 5,5", "move 9,5", "end", "start page 30,30"]);
});

test("Chromium finger: touch pointers AND touch events for one contact make one stroke, from the pointers", () => {
  const r = rig("pen");
  r.pd({ pointerType: "touch", pointerId: 7, clientX: 10, clientY: 10 });
  r.input.touchStart(r.tc(0, 10, 10), "page", () => {});
  r.pm({ pointerType: "touch", pointerId: 7, clientX: 20, clientY: 10 }); r.input.touchMove(r.tc(0, 20, 10), () => {});
  r.pu({ pointerType: "touch", pointerId: 7, clientX: 20, clientY: 10 }); r.input.touchEnd(r.tc(0, 20, 10), () => {});
  assert.deepEqual(r.log, ["start page 10,10", "move 20,10", "end"]);
});

test("Chromium tap with Text: one field, the touch events after the pointer place nothing", () => {
  const r = rig("text");
  r.pd({ pointerType: "touch", pointerId: 3, clientX: 40, clientY: 40 });
  r.input.touchStart(r.tc(0, 40, 40), "page", () => {});
  r.pu({ pointerType: "touch", pointerId: 3, clientX: 40, clientY: 40 }); r.input.touchEnd(r.tc(0, 40, 40), () => {});
  assert.deepEqual(r.log, ["start page 40,40"]);
});

test("pressure is never read: a touch pointer, a pen at pressure 0 and an emulated mouse at pressure 0 each draw", () => {
  for (const pointerType of ["touch", "pen", "mouse"]) {
    const r = rig("pen");
    const o = { pointerType, pressure: 0 } as Partial<PointerIn>;
    r.pd({ ...o, clientX: 1, clientY: 1 }); r.pm({ ...o, clientX: 2, clientY: 1 }); r.pu({ ...o, clientX: 2, clientY: 1 });
    assert.deepEqual(r.log, ["start page 1,1", "move 2,1", "end"], pointerType);
  }
});

test("a hovering pen (moves with no press) draws nothing; a barrel or right button starts nothing", () => {
  const r = rig("pen");
  r.pm({ pointerType: "pen", clientX: 3, clientY: 3 });
  r.pd({ pointerType: "pen", button: 2, clientX: 3, clientY: 3 }); r.pm({ pointerType: "pen", clientX: 4, clientY: 3 });
  assert.deepEqual(r.log, []);
});

test("one contact at a time: a second finger or pointer starts nothing and ends nothing", () => {
  const r = rig("pen");
  r.input.touchStart(r.tc(0, 10, 10), "page", () => {});
  r.input.touchStart(r.tc(1, 90, 90), "page", () => {});
  r.input.touchMove(r.tc(1, 95, 90), () => {}); r.input.touchEnd(r.tc(1, 95, 90), () => {});
  r.pd({ pointerType: "mouse", pointerId: 2, clientX: 200, clientY: 200 });
  r.input.touchEnd(r.tc(0, 10, 10), () => {});
  assert.deepEqual(r.log, ["start page 10,10", "end"]);
});

test("pointercancel ends the stroke; the lostpointercapture after an up ends nothing more", () => {
  const r = rig("pen");
  r.pd({ clientX: 1, clientY: 1 }); r.pm({ clientX: 5, clientY: 1 }); r.pu({ clientX: 5, clientY: 1 }); r.pu({ clientX: 5, clientY: 1 });
  assert.deepEqual(r.log, ["start page 1,1", "move 5,1", "end"]);
});

test("touchcancel ends a touch stroke (what was drawn stays)", () => {
  const r = rig("pen");
  r.input.touchStart(r.tc(4, 1, 1), "page", () => {}); r.input.touchMove(r.tc(4, 6, 1), () => {}); r.input.touchEnd(r.tc(4, 6, 1), () => {});
  assert.deepEqual(r.log, ["start page 1,1", "move 6,1", "end"]);
});

test("a real mouse after a touch: a press elsewhere, or later than the emulation window, draws", () => {
  const r = rig("pen");
  r.input.touchStart(r.tc(0, 10, 10), "page", () => {}); r.input.touchEnd(r.tc(0, 10, 10), () => {});
  r.wait(20); r.pd({ clientX: 300, clientY: 10 }); r.pu({ clientX: 300, clientY: 10 });
  r.wait(SUPPRESS_MS + 1); r.pd({ clientX: 10, clientY: 10 }); r.pu({ clientX: 10, clientY: 10 });
  assert.deepEqual(r.log, ["start page 10,10", "end", "start page 300,10", "end", "start page 10,10", "end"]);
});

test("a crop handle pressed by touch is the gesture's `where`", () => {
  const r = rig("pen");
  r.input.touchStart(r.tc(0, 0, 0), "se", () => {}); r.input.touchMove(r.tc(0, 8, 8), () => {}); r.input.touchEnd(r.tc(0, 8, 8), () => {});
  assert.deepEqual(r.log, ["start se 0,0", "move 8,8", "end"]);
});

test("RED a touch-type pointer during a touch-event stroke: the stroke still moves and ends, and a later mouse draws", () => {
  const r = rig("pen");
  r.input.touchStart(r.tc(0, 10, 10), "page", () => {});
  // an engine that also sends touch pointers, AFTER the touch event: ignored while the touch-event stroke is down
  r.pd({ pointerType: "touch", pointerId: 9, clientX: 10, clientY: 10 });
  r.input.touchMove(r.tc(0, 20, 10), () => {});
  r.pm({ pointerType: "touch", pointerId: 9, clientX: 20, clientY: 10 });
  r.input.touchEnd(r.tc(0, 20, 10), () => {});
  r.pu({ pointerType: "touch", pointerId: 9, clientX: 20, clientY: 10 });
  r.wait(SUPPRESS_MS + 1); r.pd({ clientX: 300, clientY: 300 }); r.pu({ clientX: 300, clientY: 300 });
  assert.deepEqual(r.log, ["start page 10,10", "move 20,10", "end", "start page 300,300", "end"]);
});

// ---- Pan/Crop two-finger pinch-to-zoom (USER 2026-12-15 mbf02c0bbdd14) -----------------------------------------------

test("RED Chromium two-finger pinch under crop & pan cancels uncommitted pan, zooms & pans, drains lift, keeps 1-finger crop/pan", () => {
  const r = rig("crop");
  let prevented = 0;
  const prevent = () => { prevented++; };
  // Finger 1 lands on page and wiggles slightly before finger 2 arrives
  r.pd({ pointerType: "touch", pointerId: 1, clientX: 100, clientY: 200 }, () => {}, "page", prevent);
  r.input.touchStart(r.tc(0, 100, 200), "page", () => {});
  r.pm({ pointerType: "touch", pointerId: 1, clientX: 104, clientY: 200 });
  r.input.touchMove(r.tc(0, 104, 200), () => {});
  // Finger 2 lands -> uncommitted 1-finger pan is cancelled (not ended), pinch starts from current positions
  r.pd({ pointerType: "touch", pointerId: 2, clientX: 200, clientY: 200 }, () => {}, "page", prevent);
  r.input.touchStart(r.tc(1, 200, 200), "page", () => {});
  // Spread + drag midpoint
  r.pm({ pointerType: "touch", pointerId: 1, clientX: 60, clientY: 220 });
  r.pm({ pointerType: "touch", pointerId: 2, clientX: 240, clientY: 220 });
  // Finger 2 lifts first; finger 1 wiggles while lifting -> MUST NOT start a 1-finger pan
  r.pu({ pointerType: "touch", pointerId: 2, clientX: 240, clientY: 220 });
  r.pm({ pointerType: "touch", pointerId: 1, clientX: 68, clientY: 226 });
  r.pu({ pointerType: "touch", pointerId: 1, clientX: 68, clientY: 226 });
  // After all fingers lift, normal 1-finger pan and 1-finger crop handle still work
  r.pd({ pointerType: "touch", pointerId: 3, clientX: 50, clientY: 50 }, () => {}, "page", prevent);
  r.pm({ pointerType: "touch", pointerId: 3, clientX: 70, clientY: 60 });
  r.pu({ pointerType: "touch", pointerId: 3, clientX: 70, clientY: 60 });
  r.pd({ pointerType: "touch", pointerId: 4, clientX: 300, clientY: 200 }, () => {}, "e", prevent);
  r.pm({ pointerType: "touch", pointerId: 4, clientX: 280, clientY: 200 });
  r.pu({ pointerType: "touch", pointerId: 4, clientX: 280, clientY: 200 });

  assert.deepEqual(r.log, [
    "start page 100,200",
    "move 104,200",
    "cancel",
    "pinchStart 104,200 200,200",
    "pinchMove 60,220 200,200",
    "pinchMove 60,220 240,220",
    "pinchEnd",
    "start page 50,50",
    "move 70,60",
    "end",
    "start e 300,200",
    "move 280,200",
    "end",
  ]);
  assert.ok(prevented >= 1, "pinch pointerDown must cancel default");
});

test("RED WebKitGTK two-finger pinch under crop & pan (staggered and simultaneous) suppresses late emulated mouse", () => {
  const r = rig("crop");
  let prevented = 0;
  const prevent = () => { prevented++; };
  // Staggered arrival
  r.input.touchStart(r.tc(0, 100, 100), "page", prevent);
  r.wait(16); r.input.touchMove(r.tc(0, 103, 100), prevent);
  r.wait(16); r.input.touchStart(r.tc(1, 200, 100), "page", prevent);
  r.wait(16); r.input.touchMove([{ identifier: 0, clientX: 80, clientY: 110 }, { identifier: 1, clientX: 220, clientY: 110 }], prevent);
  r.wait(16); r.input.touchEnd(r.tc(1, 220, 110), prevent);
  // Remaining finger wiggles then lifts
  r.wait(16); r.input.touchMove(r.tc(0, 84, 112), prevent);
  r.wait(16); r.input.touchEnd(r.tc(0, 84, 112), prevent);
  // Late emulated mouse at lift point must be ignored
  r.wait(30); r.pd({ pointerType: "mouse", clientX: 84, clientY: 112 }); r.pu({ pointerType: "mouse", clientX: 84, clientY: 112 });
  // Simultaneous two-finger touchStart starts pinch directly without calling start/cancel
  r.wait(SUPPRESS_MS + 1);
  r.input.touchStart([{ identifier: 2, clientX: 120, clientY: 120 }, { identifier: 3, clientX: 180, clientY: 120 }], "page", prevent);
  r.wait(16); r.input.touchMove([{ identifier: 2, clientX: 100, clientY: 120 }, { identifier: 3, clientX: 200, clientY: 120 }], prevent);
  r.wait(16); r.input.touchEnd([{ identifier: 2, clientX: 100, clientY: 120 }, { identifier: 3, clientX: 200, clientY: 120 }], prevent);

  assert.deepEqual(r.log, [
    "start page 100,100",
    "move 103,100",
    "cancel",
    "pinchStart 103,100 200,100",
    "pinchMove 80,110 220,110",
    "pinchEnd",
    "pinchStart 120,120 180,120",
    "pinchMove 100,120 200,120",
    "pinchEnd",
  ]);
  assert.equal(prevented, 10, "every WebKitGTK touch event cancels default");
});

test("RED crop & pan pinch supports margin first finger and seamless re-pinch before lifting remaining finger", () => {
  const r = rig("crop");
  // Finger 1 starts in margin ("bg" -> start returns false), moves slightly, then finger 2 lands on page
  r.pd({ pointerType: "touch", pointerId: 10, clientX: 20, clientY: 200 }, () => {}, "bg");
  r.pm({ pointerType: "touch", pointerId: 10, clientX: 25, clientY: 200 });
  r.pd({ pointerType: "touch", pointerId: 11, clientX: 125, clientY: 200 }, () => {}, "page");
  r.pm({ pointerType: "touch", pointerId: 11, clientX: 175, clientY: 200 });
  r.pu({ pointerType: "touch", pointerId: 11, clientX: 175, clientY: 200 });
  // Before lifting finger 10, finger 12 touches down -> resumes a fresh pinch
  r.pd({ pointerType: "touch", pointerId: 12, clientX: 150, clientY: 200 }, () => {}, "page");
  r.pm({ pointerType: "touch", pointerId: 12, clientX: 200, clientY: 200 });
  r.pu({ pointerType: "touch", pointerId: 12, clientX: 200, clientY: 200 });
  r.pu({ pointerType: "touch", pointerId: 10, clientX: 25, clientY: 200 });

  assert.deepEqual(r.log, [
    "pinchStart 25,200 125,200",
    "pinchMove 25,200 175,200",
    "pinchEnd",
    "pinchStart 25,200 150,200",
    "pinchMove 25,200 200,200",
    "pinchEnd",
  ]);
});

test("RED pinch driven into pinchView zooms around midpoint, pans on 2-finger drag, and obeys MIN/MAX_SCALE", () => {
  const center = { x: 200, y: 200 };
  const img = { w: 300, h: 200 };
  let view: View = HOME;
  let anchor: { view: View; a: { x: number; y: number }; b: { x: number; y: number } } | null = null;
  const rel = (p: { clientX: number; clientY: number }) => ({ x: p.clientX - center.x, y: p.clientY - center.y });
  const input = new SketchInput<string>({
    canPinch: () => true,
    start: () => true,
    move: () => {},
    end: () => {},
    cancel: () => {},
    pinchStart: (a, b) => { anchor = { view, a: rel(a), b: rel(b) }; },
    pinchMove: (a, b) => { if (anchor) view = pinchView(anchor.view, anchor.a, anchor.b, rel(a), rel(b), img); },
    pinchEnd: () => { anchor = null; },
  });
  const noop = () => {};
  // Midpoint at (250, 200) -> +50 right of center; spread 2x around (250, 200)
  input.pointerDown({ pointerId: 1, pointerType: "touch", button: 0, clientX: 240, clientY: 200 }, "page", noop, noop);
  input.pointerDown({ pointerId: 2, pointerType: "touch", button: 0, clientX: 260, clientY: 200 }, "page", noop, noop);
  input.pointerMove({ pointerId: 1, pointerType: "touch", button: -1, clientX: 230, clientY: 200 });
  input.pointerMove({ pointerId: 2, pointerType: "touch", button: -1, clientX: 270, clientY: 200 });
  assert.equal(view.scale, 2);
  assert.equal(view.x, -50, "point at +50 stays pinned at +50 under midpoint");
  assert.equal(view.y, 0);
  // Two-finger drag right by +30, down by +20 while holding 2x spacing
  input.pointerMove({ pointerId: 1, pointerType: "touch", button: -1, clientX: 260, clientY: 220 });
  input.pointerMove({ pointerId: 2, pointerType: "touch", button: -1, clientX: 300, clientY: 220 });
  assert.equal(view.scale, 2);
  assert.equal(view.x, -20);
  assert.equal(view.y, 20);
  // Over-spread clamps to MAX_SCALE
  input.pointerMove({ pointerId: 1, pointerType: "touch", button: -1, clientX: 0, clientY: 200 });
  input.pointerMove({ pointerId: 2, pointerType: "touch", button: -1, clientX: 400, clientY: 200 });
  assert.equal(view.scale, MAX_SCALE);
  // Pinch shut clamps to MIN_SCALE and re-centers to HOME
  input.pointerMove({ pointerId: 1, pointerType: "touch", button: -1, clientX: 249, clientY: 200 });
  input.pointerMove({ pointerId: 2, pointerType: "touch", button: -1, clientX: 251, clientY: 200 });
  assert.deepEqual(view, { scale: MIN_SCALE, x: 0, y: 0 });
  input.pointerUp({ pointerId: 1, pointerType: "touch", button: 0, clientX: 249, clientY: 200 });
  input.pointerUp({ pointerId: 2, pointerType: "touch", button: 0, clientX: 251, clientY: 200 });
});

test("other tools are unchanged: two-finger touch under pen does not pinch and makes no second stroke", () => {
  const r = rig("pen");
  r.pd({ pointerType: "touch", pointerId: 1, clientX: 100, clientY: 100 });
  r.pd({ pointerType: "touch", pointerId: 2, clientX: 200, clientY: 100 });
  r.pm({ pointerType: "touch", pointerId: 2, clientX: 240, clientY: 100 });
  r.pm({ pointerType: "touch", pointerId: 1, clientX: 110, clientY: 100 });
  r.pu({ pointerType: "touch", pointerId: 2, clientX: 240, clientY: 100 });
  r.pu({ pointerType: "touch", pointerId: 1, clientX: 110, clientY: 100 });
  assert.deepEqual(r.log, ["start page 100,100", "move 110,100", "end"]);
});

test("mouse under crop & pan keeps normal 1-contact pan and never triggers pinch", () => {
  const r = rig("crop");
  r.pd({ pointerType: "mouse", pointerId: 1, clientX: 40, clientY: 40 });
  r.pm({ pointerType: "mouse", pointerId: 1, clientX: 80, clientY: 70 });
  r.pu({ pointerType: "mouse", pointerId: 1, clientX: 80, clientY: 70 });
  assert.deepEqual(r.log, ["start page 40,40", "move 80,70", "end"]);
});
