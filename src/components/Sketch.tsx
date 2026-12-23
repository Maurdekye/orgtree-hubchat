// The sketch sheet (Itamar's fork, taken in hardened for Hubchat 1.7.0; docs/sketches.md): pen, line, arrow, box,
// text and numbered pins, and Pan/Crop, on a white page, over a picture ("Sketch on it"), or a sketch opened again
// ("Edit sketch"). Mounted ONCE at the layout root (SketchHost, beside ImageViewer). User rulings 2026-12-06 (docket
// hubchat-take-in-itamar-s-sketch-sketch-on-it-fea): desktop is a centred modal with tool icons down the left and
// the tool's own options (colour; width for pen, line, arrow, box; text size for text) and Clear down the right,
// Undo/Redo in the header; phones show tool, colour and width or size as compact pickers and Cancel/Attach at the bottom. Pin notes and text are typed
// in place; a pin drags with its note, a tap edits it, its × deletes it and the others renumber. The result goes to
// the chat's message box (lib/sketch.ts registerBox); the sheet closes only once the box took it.
import { useEffect, useLayoutEffect, useRef, useState, type ReactNode, type PointerEvent as ReactPointerEvent } from "react";
import { errText } from "../lib/native";
import { SketchInput, type ClientPt, type TouchIn } from "../lib/sketchInput";
import { Icon, type IconName } from "../lib/icons";
import {
  ATTACH_TIMEOUT_MS, closeSketch, COLORS, exportSketch, extendInPlace, LABEL_FAMILY, LABEL_MAX, LABEL_WEIGHT, labelGeom, MAX_SIDE, nextPin, paintStroke, PICTURE_PIXELS_MAX, sheetSize, sketchName, sketchTaker, strokeWidth,
  TEXT_SIZE_DEFAULT, TEXT_SIZES, textSizeOf, WIDTHS,
  useSketchEntry, type Bg, type Pt, type SketchDoc, type SketchRequest, type Stroke, type Tool,
} from "../lib/sketch";
import { useBackCloses } from "./HubHelp";
import { ATTACH_GRACE_MS, attachStep, expectFrame, noteTimedOut, settleSketch, stuckAt } from "../lib/sketchAttach";
import { clampView, HOME, pinchView, resetPageZoom, wheelZoom, type View } from "./pinchmath";
import { Modal, ModalHead, usePlatform } from "./ui";
import "../styles/sketch.css";

type SheetTool = Tool | "crop";
const TOOL_INFO: [SheetTool, string, IconName][] = [["pen", "Pen", "edit"], ["line", "Line", "sk_line"], ["arrow", "Arrow", "sk_arrow"], ["box", "Box", "sk_box"], ["text", "Text", "sk_text"], ["pin", "Pin", "sk_pin"], ["crop", "Pan and crop", "sk_crop"]];
/** Which options a tool has (user 14:29Z, 14:30Z): every drawing tool a colour, the shapes also a width. */
const HAS_COLOR = (t: SheetTool) => t !== "crop";
const HAS_WIDTH = (t: SheetTool) => t === "pen" || t === "line" || t === "arrow" || t === "box";
/** The largest png a sketch is sent as; a bigger one is drawn again smaller, and says so. */
export const SEND_MAX = 12 * 1024 * 1024;
const MIN_SIDE = 100;

/** The sheet for the open request, if any. Keyed by monotonic request id so a fresh request never inherits state. */
export function SketchHost() {
  const e = useSketchEntry();
  return e ? <Sketch key={e.id} id={e.id} req={e.req} onClose={() => closeSketch(e.id)} /> : null;
}

function raceAbort<T>(p: Promise<T>, signal: AbortSignal): Promise<T> {
  const err = () => (signal.reason instanceof Error ? signal.reason : new Error("cancelled"));
  if (signal.aborted) {
    void p.catch(() => {});
    return Promise.reject(err());
  }
  return new Promise<T>((res, rej) => {
    const onAbort = () => {
      void p.catch(() => {});
      rej(err());
    };
    signal.addEventListener("abort", onAbort, { once: true });
    p.then(
      (v) => { signal.removeEventListener("abort", onAbort); res(v); },
      (e) => { signal.removeEventListener("abort", onAbort); rej(e); },
    );
  });
}

const TITLE = { blank: "Sketch", over: "Sketch on it", edit: "Edit sketch" } as const;
/** The page: its size, where the picture under it sits, and the shapes. Undo steps through whole pages. */
type Page = { w: number; h: number; bg: Bg | null; strokes: Stroke[] };
/** A label being typed in place: a new pin or text at `at`, or the placed one at `index`. A text's `width` is its size
 *  (a stroke width, labelGeom): the chosen text size for a new one, its own for a placed one, changed by Text size. */
type Editing = { index: number | null; tool: "pin" | "text"; at: Pt; value: string; width?: number };
/** A line's width in CSS px in the labels' font (labelGeom) at `size`, measured as the page draws it. */
let measurer: CanvasRenderingContext2D | null = null;
function textWidth(text: string, size: number): number {
  measurer ??= document.createElement("canvas").getContext("2d");
  if (!measurer) return text.length * size * 0.6;
  measurer.font = `${LABEL_WEIGHT} ${size}px ${LABEL_FAMILY}`;
  return measurer.measureText(text).width;
}
type Handle = "n" | "s" | "e" | "w" | "ne" | "nw" | "se" | "sw";
type Target = Handle | "page" | "bg";
/** What the pointer is doing: drawing, pressing a pin (a tap edits, a drag moves it), or panning/cropping the page. */
type Gesture =
  | { kind: "draw" }
  | { kind: "pin"; index: number; from: Pt; moved: boolean; origin: Page }
  | { kind: "pan"; from: Pt; origin: Page }
  | { kind: "crop"; handle: Handle; from: Pt; origin: Page };

const shift = (strokes: Stroke[], dx: number, dy: number): Stroke[] =>
  strokes.map((s) => ({ ...s, pts: s.pts.map((p) => ({ x: Math.round((p.x + dx) * 10) / 10, y: Math.round((p.y + dy) * 10) / 10 })) }));
const clampSide = (n: number) => Math.round(Math.min(MAX_SIDE, Math.max(MIN_SIDE, n)));
/** The page after dragging `handle` by (dx, dy): a left or top edge moves the content with it, so it stays put on screen. */
function cropped(o: Page, handle: Handle, dx: number, dy: number): Page {
  let w = o.w, h = o.h, ox = 0, oy = 0;
  if (handle.includes("e")) w = clampSide(o.w + dx);
  if (handle.includes("s")) h = clampSide(o.h + dy);
  if (handle.includes("w")) { w = clampSide(o.w - dx); ox = w - o.w; }
  if (handle.includes("n")) { h = clampSide(o.h - dy); oy = h - o.h; }
  return { w, h, bg: o.bg && { ...o.bg, x: o.bg.x + ox, y: o.bg.y + oy }, strokes: ox || oy ? shift(o.strokes, ox, oy) : o.strokes };
}
const panned = (o: Page, dx: number, dy: number): Page => ({ ...o, bg: o.bg && { ...o.bg, x: o.bg.x + dx, y: o.bg.y + dy }, strokes: shift(o.strokes, dx, dy) });

function labelHit(g: CanvasRenderingContext2D | null, s: Stroke, p: Pt): boolean {
  const a = s.pts[0]!;
  if (s.tool === "pin") {
    const r = s.width * 5;
    if (Math.hypot(p.x - a.x, p.y - a.y) <= r * 1.2) return true;
    if (!s.text || !g) return false;
    const l = labelGeom(s); g.font = l.font;
    const w = g.measureText(s.text).width, x = l.x;
    return p.x >= x - 4 && p.x <= x + w + 4 && Math.abs(p.y - a.y) <= s.width * 4;
  }
  if (s.tool === "text" && g) {
    g.font = labelGeom(s).font;
    const w = g.measureText(s.text ?? "").width;
    return p.x >= a.x - 4 && p.x <= a.x + w + 4 && Math.abs(p.y - a.y) <= s.width * 4.5;
  }
  return false;
}

/** The pages a sketch opened again went through: blank, then each shape added in drawing order (its Undo history). */
function drawnSteps(page: Page): Page[] {
  return page.strokes.map((_, i) => ({ ...page, strokes: page.strokes.slice(0, i) }));
}

/** A phone picker: shows only the current choice until tapped, then its options in a list below it. */
function Picker({ label, current, open, setOpen, children, keepFocus }: { label: string; current: ReactNode; open: boolean; setOpen: (o: boolean) => void; children: ReactNode; keepFocus?: boolean }) {
  return (
    <div className="sk-pick">
      <button type="button" className="btn sk-pickbtn" aria-haspopup="listbox" aria-expanded={open} aria-label={label} onClick={() => setOpen(!open)}
        onMouseDown={keepFocus ? (e) => e.preventDefault() : undefined}>
        {current}<Icon name={open ? "expand_less" : "expand_more"} />
      </button>
      {open ? <div className="sk-picklist" role="listbox" aria-label={label}>{children}</div> : null}
    </div>
  );
}

export function Sketch({ req, onClose, id = 0 }: { req: SketchRequest; onClose: () => void; /** the open sheet's (SketchHost) */ id?: number }) {
  const android = usePlatform() === "android";
  const base = useRef<HTMLCanvasElement>(null), top = useRef<HTMLCanvasElement>(null);
  const edit = req.mode === "edit" ? req.doc : null;
  const pictureUrl = req.mode === "over" ? req.url : req.mode === "edit" ? req.picture?.url : undefined;
  // A sketch opened again (Edit sketch) comes back as the steps that drew it (user 2026-12-07 mc8d6a4c101d3): every
  // shape, text and pin is one step of Undo, newest first, and Redo puts them back. `opened` is the page as it opened,
  // so closing or attaching an unchanged sketch is not a change.
  const opened = useRef<Page | null>(null);
  const [first] = useState(() => {
    if (pictureUrl) return { page: null, past: [] as Page[] };
    if (!edit) return { page: window.innerHeight > window.innerWidth ? { w: 1200, h: 1600, bg: null, strokes: [] } : { w: 1600, h: 1200, bg: null, strokes: [] }, past: [] as Page[] };
    const page: Page = { w: edit.w, h: edit.h, bg: null, strokes: edit.strokes };
    opened.current = page;
    return { page, past: drawnSteps(page) };
  });
  const [pg, setPg] = useState<Page | null>(first.page);
  const picture = useRef<HTMLImageElement | null>(null);
  const pictureBlob = useRef<Blob | null>(null);
  const [past, setPast] = useState<Page[]>(first.past);
  const [future, setFuture] = useState<Page[]>([]);
  const live = useRef<Stroke | null>(null);
  const gesture = useRef<Gesture | null>(null);
  const [tool, setTool] = useState<SheetTool>(edit ? "pin" : "pen");
  const [color, setColor] = useState<string>(COLORS[0][0]);
  const [thick, setThick] = useState(WIDTHS[1]![0]);
  const [textSize, setTextSize] = useState(TEXT_SIZE_DEFAULT);
  const [editing, setEditing] = useState<Editing | null>(null);
  const [moving, setMoving] = useState<number | null>(null);
  const [pick, setPick] = useState<"tool" | "color" | "width" | "size" | null>(null);
  const [asked, setAsked] = useState(false);
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState<string | null>(null);
  const [note, setNote] = useState<string | null>(null);
  const mountedRef = useRef(true);
  const attachingRef = useRef(false);
  const attachAbortRef = useRef<AbortController | null>(null);
  /** While Attach runs: looks whether it is done or over its time; true when that closed the sheet. */
  const wakeRef = useRef<(() => boolean) | null>(null);
  // Sketch view zoom (USER 2026-12-15 mbf02c0bbdd14): shares pinchmath.ts limits (1..6) and View state with
  // ImageViewer. Two-finger pinch/drag zooms & pans the viewport under Pan/Crop without moving page content or
  // scaling the WebView; resetPageZoom ensures opening/closing never leaves the app zoomed.
  const [view, setView] = useState<View>(HOME);
  const viewRef = useRef<View>(HOME);
  const appliedViewRef = useRef<View>(HOME);
  const pinchRef = useRef<{ view: View; centre: Pt; size: { w: number; h: number }; a: Pt; b: Pt } | null>(null);
  const fitRef = useRef<{ w: number; h: number } | null>(null);
  useEffect(() => {
    resetPageZoom(document);
    return () => { resetPageZoom(document); };
  }, []);
  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
      attachingRef.current = false;
      attachAbortRef.current?.abort(new Error("closed"));
      attachAbortRef.current = null;
    };
  }, []);
  const strokes = pg?.strokes ?? [];

  useEffect(() => {
    if (!pictureUrl) return;
    let alive = true;
    void fetch(pictureUrl).then((r) => r.blob()).then((b) => { pictureBlob.current = b; }, () => {});
    const img = new Image();
    img.src = pictureUrl;
    img.decode().then(() => {
      if (!alive) return;
      if (img.naturalWidth * img.naturalHeight > PICTURE_PIXELS_MAX) { setErr("This picture is too large to sketch on."); return; }
      picture.current = img;
      const s = sheetSize(img.naturalWidth, img.naturalHeight);
      const bg = req.mode === "edit" && req.picture ? req.picture.bg : { x: 0, y: 0, w: s.w, h: s.h };
      const page: Page = edit ? { w: edit.w, h: edit.h, bg, strokes: edit.strokes } : { w: s.w, h: s.h, bg, strokes: [] };
      if (edit) { opened.current = page; setPast(drawnSteps(page)); }
      setPg(page);
    }, (e) => { if (alive) setErr("Can't open the picture: " + errText(e)); });
    return () => { alive = false; };
  }, [req]);

  const paintPage = (g: CanvasRenderingContext2D, p: Page, skip: number | null) => {
    g.fillStyle = "#ffffff";
    g.fillRect(0, 0, p.w, p.h);
    if (picture.current && p.bg) g.drawImage(picture.current, p.bg.x, p.bg.y, p.bg.w, p.bg.h);
    p.strokes.forEach((s, i) => { if (skip !== i) paintStroke(g, s); });
  };
  // the committed page: redrawn only when it changes; the stroke or pin being moved goes on the layer above
  // (the text or pin being typed is drawn here too, as Enter will commit it: the field above shows only its caret)
  useLayoutEffect(() => {
    const g = base.current?.getContext("2d");
    if (!g || !pg) return;
    paintPage(g, pg, editing?.index ?? moving);
    if (editing) paintStroke(g, editStroke(editing, pg));
  }, [pg, editing, moving, color, thick, textSize]);
  const frame = useRef(0);
  const drawLive = () => {
    frame.current = 0;
    const g = top.current?.getContext("2d");
    if (!g || !pg) return;
    g.clearRect(0, 0, pg.w, pg.h);
    if (live.current) paintStroke(g, live.current);
  };
  const schedule = () => { if (!frame.current) frame.current = requestAnimationFrame(drawLive); };
  useEffect(() => () => cancelAnimationFrame(frame.current), []);

  const dirty = opened.current ? pg !== opened.current : past.length > 0;
  // closing with changes on the page takes a second press
  const close = () => { if (busy) return wakeRef.current?.() ?? false; if (editing) { setEditing(null); return false; } if (dirty && !asked) { setAsked(true); return false; } onClose(); return true; };
  const closeRef = useRef(close);
  closeRef.current = close;
  useBackCloses(android, close);
  /** One step of history: `from` is the page before it. */
  const step = (from: Page, next: Page) => { setAsked(false); setPast((p) => [...p, from]); setFuture([]); setPg(next); };
  const commit = (strokesNext: Stroke[]) => { if (pg) step(pg, { ...pg, strokes: strokesNext }); };
  const undo = () => { if (!past.length || !pg) return; setAsked(false); setEditing(null); setFuture((f) => [...f, pg]); setPg(past[past.length - 1]!); setPast(past.slice(0, -1)); };
  const redo = () => { if (!future.length || !pg) return; setEditing(null); setPast((p) => [...p, pg]); setPg(future[future.length - 1]!); setFuture(future.slice(0, -1)); };
  const clear = () => { if (strokes.length) { setEditing(null); commit([]); } };
  const undoRef = useRef({ undo, redo });
  undoRef.current = { undo, redo };
  useEffect(() => {
    const key = (e: KeyboardEvent) => {
      // a text field keeps its own undo
      const typing = e.target instanceof HTMLInputElement || e.target instanceof HTMLTextAreaElement;
      if ((e.ctrlKey || e.metaKey) && !typing && e.key.toLowerCase() === "z") { e.preventDefault(); if (e.shiftKey) undoRef.current.redo(); else undoRef.current.undo(); }
      else if ((e.ctrlKey || e.metaKey) && !typing && e.key.toLowerCase() === "y") { e.preventDefault(); undoRef.current.redo(); }
      // Escape is the sheet's: nothing behind it closes (in a note field it ends the edit, below)
      else if (e.key === "Escape" && !typing) { e.preventDefault(); e.stopPropagation(); closeRef.current(); }
    };
    window.addEventListener("keydown", key, true);
    return () => window.removeEventListener("keydown", key, true);
  }, []);

  // ---- typing a pin's note or a text in place; deleting a pin
  const width = () => strokeWidth(thick, pg!.w, pg!.h);
  // What is typed is committed as typed, less trailing spaces: leading spaces stay, so nothing moves on
  // Enter (user 2026-12-07: the typed text sits exactly where it is drawn).
  const typed = (ed: Editing) => ed.value.trimEnd().slice(0, LABEL_MAX);
  /** The stroke this edit makes: the edited one with its new words, or a new text or pin. The page draws
   *  it while it is typed (WYSIWYG), and Enter commits exactly it. */
  const editStroke = (ed: Editing, p: Page): Stroke => {
    const text = typed(ed);
    if (ed.index !== null) {
      const next: Stroke = { ...p.strokes[ed.index]! };
      if (text.trim()) next.text = text; else delete next.text;
      if (ed.width !== undefined) next.width = ed.width;
      return next;
    }
    // a pin's disc keeps the medium size; its colour is the chosen one (user 14:30Z); a text has the chosen text size
    const s: Stroke = { tool: ed.tool, color, width: ed.tool === "pin" ? strokeWidth(WIDTHS[1]![0], p.w, p.h) : ed.width ?? strokeWidth(textSize, p.w, p.h), pts: [ed.at] };
    if (text.trim()) s.text = text;
    if (ed.tool === "pin") s.n = nextPin(p.strokes);
    return s;
  };
  const appliedEdit = (ed: Editing, p: Page): Page => {
    const s = editStroke(ed, p);
    if (ed.index !== null) {
      const old = p.strokes[ed.index]!;
      if (((old.text ?? "") === (s.text ?? "") && old.width === s.width) || (old.tool === "text" && !s.text)) return p;
      return { ...p, strokes: p.strokes.map((x, i) => (i === ed.index ? s : x)) };
    }
    if (ed.tool === "text" && !s.text) return p;
    return { ...p, strokes: [...p.strokes, s] };
  };
  const finishEdit = (ed: Editing | null, keep: boolean): Page | null => {
    setEditing(null);
    if (!ed || !keep || !pg) return pg;
    const next = appliedEdit(ed, pg);
    if (next !== pg) step(pg, next);
    return next;
  };
  /** Deletes the pin at `index`; the pins after it move down a number (user 14:30Z). */
  const deletePin = (index: number) => {
    setEditing(null);
    const gone = strokes[index]!;
    commit(strokes.filter((_, i) => i !== index).map((s) => {
      if (s.tool !== "pin" || !s.n || !gone.n || s.n < gone.n) return s;
      return { ...s, n: s.n - 1 };
    }));
  };

  const at = (e: { clientX: number; clientY: number }): Pt => {
    const c = top.current!, r = c.getBoundingClientRect();
    return { x: Math.round((e.clientX - r.left) * c.width / r.width * 10) / 10, y: Math.round((e.clientY - r.top) * c.height / r.height * 10) / 10 };
  };
  // ---- presses, moves and releases (lib/sketchInput.ts decides which make a gesture: mouse, pen and touch as pointers,
  // or touch as touch events where WebKitGTK sends them so; docs/sketches.md "Touch")
  /** A press on the page, or on a crop edge `h`: starts a gesture and says whether it follows moves (a stroke, a pan,
   *  a pin or an edge dragged), or does all there is to do (a text or pin placed, an edit finished). */
  const begin = (e: ClientPt, where: Target, prevent: () => void): boolean => {
    if (!pg || busy) return false;
    if (where === "bg") { setPick(null); return false; }
    if (where !== "page") { prevent(); gesture.current = { kind: "crop", handle: where, from: at(e), origin: pg }; return true; }
    setPick(null);
    if (editing) { finishEdit(editing, true); return false; }
    const p = at(e);
    prevent();
    setErr(null);
    if (tool === "crop") { gesture.current = { kind: "pan", from: p, origin: pg }; return true; }
    // a placed pin: pressed and dragged it moves with its note, tapped it edits; a placed text: tapped it edits
    const g = base.current?.getContext("2d") ?? null;
    for (let i = strokes.length - 1; i >= 0; i--) {
      const s = strokes[i]!;
      if ((s.tool === "pin" || s.tool === "text") && labelHit(g, s, p)) {
        if (s.tool === "pin") { gesture.current = { kind: "pin", index: i, from: p, moved: false, origin: pg }; return true; }
        setEditing({ index: i, tool: "text", at: s.pts[0]!, value: s.text ?? "", width: s.width });
        return false;
      }
    }
    // a new pin or text: placed, then typed in place
    if (tool === "pin") { setEditing({ index: null, tool, at: p, value: "" }); return false; }
    if (tool === "text") { setEditing({ index: null, tool, at: p, value: "", width: strokeWidth(textSize, pg.w, pg.h) }); return false; }
    gesture.current = { kind: "draw" };
    live.current = { tool, color, width: width(), pts: [p] };
    schedule();
    return true;
  };
  const extend = (e: ClientPt) => {
    const gs = gesture.current;
    if (!gs) return;
    const p = at(e);
    if (gs.kind === "draw") { if (live.current && extendInPlace(live.current, p)) schedule(); return; }
    if (gs.kind === "pan") { setPg(panned(gs.origin, p.x - gs.from.x, p.y - gs.from.y)); return; }
    if (gs.kind === "crop") { setPg(cropped(gs.origin, gs.handle, p.x - gs.from.x, p.y - gs.from.y)); return; }
    const dx = p.x - gs.from.x, dy = p.y - gs.from.y;
    if (!gs.moved && Math.hypot(dx, dy) < Math.max(4, gs.origin.w / 200)) return;
    gs.moved = true;
    const old = gs.origin.strokes[gs.index]!;
    setMoving(gs.index);
    live.current = { ...old, pts: [{ x: old.pts[0]!.x + dx, y: old.pts[0]!.y + dy }] };
    schedule();
  };
  const finish = () => {
    const gs = gesture.current;
    gesture.current = null;
    const s = live.current;
    live.current = null;
    schedule();
    if (gs?.kind === "draw" && s) commit([...strokes, s]);
    else if (gs?.kind === "pan" || gs?.kind === "crop") { if (pg && pg !== gs.origin) step(gs.origin, pg); }
    else if (gs?.kind === "pin") {
      setMoving(null);
      const old = gs.origin.strokes[gs.index]!;
      if (gs.moved && s) step(gs.origin, { ...gs.origin, strokes: gs.origin.strokes.map((x, i) => (i === gs.index ? s : x)) });
      else setEditing({ index: gs.index, tool: "pin", at: old.pts[0]!, value: old.text ?? "" });
    }
  };
  const cancel = () => {
    const gs = gesture.current;
    gesture.current = null;
    live.current = null;
    schedule();
    if (!gs) return;
    if (gs.kind === "pan" || gs.kind === "crop") {
      setPg(gs.origin);
      if (gs.kind === "crop") {
        fitRef.current = { w: Math.floor(gs.origin.w * kRef.current), h: Math.floor(gs.origin.h * kRef.current) };
      }
    } else if (gs.kind === "pin") {
      setMoving(null);
    }
  };
  const sheetCentre = (): Pt => {
    const r = sheet.current?.getBoundingClientRect();
    return r
      ? { x: r.left + r.width / 2 - appliedViewRef.current.x, y: r.top + r.height / 2 - appliedViewRef.current.y }
      : { x: 0, y: 0 };
  };
  const canPinch = () => tool === "crop" && !!pg && !busy && !editing;
  const pinchStart = (a: ClientPt, b: ClientPt) => {
    const sz = fitRef.current;
    if (!sz || sz.w <= 0 || sz.h <= 0) return;
    setPick(null);
    setErr(null);
    const c = sheetCentre();
    pinchRef.current = {
      view: clampView(viewRef.current, sz),
      centre: c,
      size: sz,
      a: { x: a.clientX - c.x, y: a.clientY - c.y },
      b: { x: b.clientX - c.x, y: b.clientY - c.y },
    };
  };
  const pinchMove = (a: ClientPt, b: ClientPt) => {
    const p = pinchRef.current;
    if (!p) return;
    const next = pinchView(
      p.view,
      p.a,
      p.b,
      { x: a.clientX - p.centre.x, y: a.clientY - p.centre.y },
      { x: b.clientX - p.centre.x, y: b.clientY - p.centre.y },
      p.size,
    );
    viewRef.current = next;
    setView(next);
  };
  const pinchEnd = () => { pinchRef.current = null; };
  // The wheel over the image under Pan/Crop (desktop; user 2026-12-19 m3bf69896f016): zooms the same view as the
  // pinch, about the pointer, and keeps the page and the chat still; with any other tool it is left alone. Read
  // through a ref so the one listener below always sees this render's state.
  const wheelRef = useRef<(e: WheelEvent) => void>(() => {});
  wheelRef.current = (e: WheelEvent) => {
    if (!canPinch() || !(e.target instanceof Element) || !e.target.closest(".sk-sheet") || e.target.closest(".sk-inline")) return;
    if (e.cancelable) e.preventDefault();
    const sz = fitRef.current;
    // a drag in progress (a pan, a crop edge) keeps its own scale; the wheel waits for it
    if (!sz || sz.w <= 0 || sz.h <= 0 || gesture.current || pinchRef.current) return;
    const c = sheetCentre();
    const next = wheelZoom(clampView(viewRef.current, sz), e, { x: e.clientX - c.x, y: e.clientY - c.y }, sz);
    viewRef.current = next;
    setView(next);
  };

  const input = useRef<SketchInput<Target> | null>(null);
  input.current ??= new SketchInput<Target>({ start: () => false, move: () => {}, end: () => {} });
  input.current.sink = { start: begin, move: extend, end: finish, cancel, canPinch, pinchStart, pinchMove, pinchEnd };
  useEffect(() => {
    input.current?.resetGestures();
  }, [tool]);
  useEffect(() => {
    const onWinUp = (e: PointerEvent) => {
      if (e.pointerType === "touch") input.current?.pointerUp(e);
    };
    window.addEventListener("pointerup", onWinUp);
    window.addEventListener("pointercancel", onWinUp);
    return () => {
      window.removeEventListener("pointerup", onWinUp);
      window.removeEventListener("pointercancel", onWinUp);
    };
  }, []);
  const down = (w: Target) => (e: ReactPointerEvent) => {
    if (w === "bg") {
      if (e.target instanceof Element && e.target.closest(".sk-inline")) return;
    } else {
      e.stopPropagation();
    }
    const el = e.currentTarget, id = e.pointerId;
    input.current!.pointerDown(e, w, () => el.setPointerCapture(id), () => e.preventDefault());
  };
  const move = (stop: boolean) => (e: ReactPointerEvent) => { if (stop) e.stopPropagation(); input.current!.pointerMove(e); };
  const up = (stop: boolean) => (e: ReactPointerEvent) => { if (stop) e.stopPropagation(); input.current!.pointerUp(e); };
  // touch events, for an engine that sends a finger only so (WebKitGTK); the input ignores them where touch comes as
  // pointers, while two-finger touchstart/touchmove on .sk-page always cancel default so the WebView never zooms.
  // Attached to .sk-page (not passive): page, crop handles and surrounding margin take them; .sk-inline is left alone.
  const sheet = useRef<HTMLDivElement>(null);
  const pageRef = useRef<HTMLDivElement>(null);
  const hasPage = !!pg;
  useEffect(() => {
    const el = pageRef.current;
    if (!el) return;
    const list = (l: TouchList): TouchIn[] => Array.from(l, (t) => ({ identifier: t.identifier, clientX: t.clientX, clientY: t.clientY }));
    const where = (t: EventTarget | null): Target | undefined => {
      if (!(t instanceof Element) || t.closest(".sk-inline")) return undefined;
      if (t.classList.contains("sk-top")) return "page";
      return (t.closest<HTMLElement>(".sk-handle")?.dataset.handle as Handle | undefined) ?? "bg";
    };
    const start = (e: TouchEvent) => {
      const w = where(e.target);
      if (w === undefined) return;
      if (e.touches.length >= 2 && e.cancelable) e.preventDefault();
      input.current!.touchStart(list(e.changedTouches), w, () => { if (e.cancelable) e.preventDefault(); });
    };
    const moved = (e: TouchEvent) => {
      // (one finger too: Android takes the end of a stroke for a scroll still coasting, and the next tap, on Attach or
      // a tool, only "stops" it: no click for about 0.3 s after a stroke, measured 2026-12-23)
      if (e.cancelable && where(e.target) !== undefined) e.preventDefault();
      input.current!.touchMove(list(e.changedTouches), () => { if (e.cancelable) e.preventDefault(); });
    };
    const ended = (e: TouchEvent) => input.current!.touchEnd(list(e.changedTouches), () => { if (e.cancelable) e.preventDefault(); });
    const o: AddEventListenerOptions = { passive: false };
    el.addEventListener("touchstart", start, o); el.addEventListener("touchmove", moved, o);
    el.addEventListener("touchend", ended, o); el.addEventListener("touchcancel", ended, o);
    return () => {
      el.removeEventListener("touchstart", start, o); el.removeEventListener("touchmove", moved, o);
      el.removeEventListener("touchend", ended, o); el.removeEventListener("touchcancel", ended, o);
    };
  }, [hasPage]);
  // not passive: a passive listener's preventDefault is ignored and the page under the editor would scroll
  useEffect(() => {
    const el = pageRef.current;
    if (!el) return;
    const wheel = (e: WheelEvent) => wheelRef.current(e);
    const o: AddEventListenerOptions = { passive: false };
    el.addEventListener("wheel", wheel, o);
    return () => el.removeEventListener("wheel", wheel, o);
  }, [hasPage]);

  const make = async (p: Page, signal?: AbortSignal): Promise<{ png: File; scaled: boolean; doc: SketchDoc }> => {
    const over = req.mode === "over" ? req.name : req.mode === "edit" ? req.picture?.name ?? null : null;
    const name = sketchName(over, new Date());
    for (let k = 1; ; k *= 0.75) {
      const { png, w, h } = await exportSketch(p, picture.current, pictureBlob.current?.type, k, signal);
      if (png.length <= SEND_MAX || Math.max(w, h) < 600) {
        if (png.length > SEND_MAX) throw new Error("the sketch is too large to send");
        return { png: new File([png as BlobPart], name, { type: "image/png" }), scaled: k < 1, doc: { v: 1, w: p.w, h: p.h, over: !!picture.current, strokes: p.strokes } };
      }
    }
  };
  const attach = async () => {
    if (attachingRef.current || busy || !pg) return;
    const page = editing ? finishEdit(editing, true) ?? pg : pg;
    const take = sketchTaker(req.peer);
    if (!take) { setErr("That chat's message box is closed: the sketch has nowhere to go."); return; }
    const ac = new AbortController();
    attachAbortRef.current = ac;
    attachingRef.current = true;
    setBusy(true); setErr(null);
    let timedOut = false;
    // A timer stands still while the app sleeps, so the limit is also checked by the clock whenever the app comes back,
    // the screen is touched or Back is pressed. After a sleep, what finished meanwhile gets a moment to arrive.
    let ends = Date.now() + ATTACH_TIMEOUT_MS, slept = false;
    const expire = () => {
      if (settleSketch() || ac.signal.aborted) return;
      if (!slept && Date.now() - ends > 1000) { late(); return; }
      timedOut = true;
      noteTimedOut();
      ac.abort(new Error("timed out"));
    };
    const late = () => { slept = true; ends = Date.now() + ATTACH_GRACE_MS; clearTimeout(timer); timer = setTimeout(expire, ATTACH_GRACE_MS); };
    let timer = setTimeout(expire, ATTACH_TIMEOUT_MS);
    const wake = () => {
      if (settleSketch()) return true;
      if (Date.now() >= ends) { if (slept) expire(); else late(); }
      return false;
    };
    wakeRef.current = wake;
    const wakes = [[document, "visibilitychange"], [window, "focus"], [window, "hc-resume"], [window, "pointerdown"]] as const;
    for (const [on, type] of wakes) on.addEventListener(type, wake, true);
    attachStep("draw");
    try {
      const { png, scaled, doc } = await raceAbort(make(page, ac.signal), ac.signal);
      if (ac.signal.aborted || !mountedRef.current) return;
      if (scaled) setNote("Made smaller to send.");
      const over = req.mode === "over" ? req.name : req.mode === "edit" ? req.picture?.name : undefined;
      const attached = req.mode === "blank" ? undefined : req.attached;
      const made = { doc, ...(pictureBlob.current && over && page.bg ? { picture: { blob: pictureBlob.current, name: over, bg: page.bg } } : {}), ...(attached ? { replaces: attached } : {}), sheet: id };
      await raceAbort(take(png, req.mode === "blank" ? null : req.reply, made, ac.signal), ac.signal);
      if (ac.signal.aborted || !mountedRef.current) return;
      attachStep("taken");
      attachingRef.current = false;
      setBusy(false);
      onClose();
      expectFrame();
    } catch (e) {
      if (!mountedRef.current) return;
      attachingRef.current = false;
      setErr(timedOut ? `Couldn't attach the sketch: timed out. Try again. (step: ${stuckAt()})` : "Couldn't attach the sketch: " + errText(e));
      attachStep("failed");
      setBusy(false);
    } finally {
      clearTimeout(timer);
      for (const [on, type] of wakes) on.removeEventListener(type, wake, true);
      if (wakeRef.current === wake) wakeRef.current = null;
      if (attachAbortRef.current === ac) attachAbortRef.current = null;
      if (mountedRef.current && ac.signal.aborted) {
        attachingRef.current = false;
        setBusy(false);
      }
    }
  };
  const canAttach = !!pg && !busy && (req.mode === "blank" || dirty || editing !== null);

  // the page keeps its shape inside whatever room the sheet leaves it
  const [room, setRoom] = useState<{ w: number; h: number } | null>(null);
  useLayoutEffect(() => {
    const el = pageRef.current;
    if (!el) return;
    const measure = () => {
      const cs = getComputedStyle(el);
      setRoom({ w: el.clientWidth - parseFloat(cs.paddingLeft) - parseFloat(cs.paddingRight), h: el.clientHeight - parseFloat(cs.paddingTop) - parseFloat(cs.paddingBottom) });
    };
    measure();
    const ro = new ResizeObserver(measure);
    ro.observe(el);
    return () => ro.disconnect();
  }, [!!pg]);
  // while cropping the scale holds still, so a handle stays under the finger
  const kRef = useRef(1);
  if (pg && room && gesture.current?.kind !== "crop") kRef.current = Math.max(0, Math.min(room.w / pg.w, room.h / pg.h));
  const fit = pg && room ? { w: Math.floor(pg.w * kRef.current), h: Math.floor(pg.h * kRef.current) } : null;
  fitRef.current = fit;
  const shownView = fit ? clampView(view, fit) : HOME;
  useLayoutEffect(() => {
    appliedViewRef.current = shownView;
    viewRef.current = shownView;
    if (shownView.scale !== view.scale || shownView.x !== view.x || shownView.y !== view.y) {
      setView(shownView);
    }
  }, [shownView.scale, shownView.x, shownView.y, view.scale, view.x, view.y]);

  // The field typed in place (WYSIWYG, user 2026-12-07): the page draws the words as they will be committed
  // (editStroke above); this field lies exactly over them with the same font and size at this zoom, its own
  // text and background transparent, so only its caret, selection and a faint outline show. labelGeom is
  // the one rule for both, so committing moves nothing.
  const field = editing && pg && fit ? (() => {
    const k = fit.w / pg.w, s = editStroke(editing, pg), l = labelGeom(s);
    const n = editing.tool === "pin" ? s.n ?? null : null;
    const del = editing.tool === "pin" && editing.index !== null;
    const size = l.size * k, left = l.x * k, ph = editing.tool === "pin" ? "Note" : "Text";
    // as wide as its words (or the hint while empty), so it never scrolls them away from where they are drawn
    const fw = Math.ceil(textWidth(editing.value || ph, size)) + Math.ceil(size * 0.25) + 2;
    // A phone browser zooms the page into a field under 16 px: a smaller label types at 16 px, scaled down
    // to its size from its left end (the same glyphs, so the caret still sits where the page draws).
    const z = size < 16 ? size / 16 : 1;
    return (
      <div className="sk-inline" style={{ left, top: l.y * k }}>
        <input autoFocus className="sk-inline-in" value={editing.value} maxLength={LABEL_MAX} dir="ltr" spellCheck={false}
          style={{ width: fw / z, height: Math.ceil(size * 1.3) / z, fontSize: size / z, caretColor: s.color, ["--sk-ink" as string]: s.color,
            ...(z < 1 ? { transform: `scale(${z})`, transformOrigin: "0 50%", marginRight: fw - fw / z, marginTop: (Math.ceil(size * 1.3) - Math.ceil(size * 1.3) / z) / 2, marginBottom: (Math.ceil(size * 1.3) - Math.ceil(size * 1.3) / z) / 2 } : {}) }}
          aria-label={editing.tool === "pin" ? "Note for pin " + n : "Text"} placeholder={ph}
          onChange={(e) => setEditing({ ...editing, value: e.target.value })}
          onKeyDown={(e) => { if (e.key === "Enter") { e.preventDefault(); finishEdit(editing, true); } else if (e.key === "Escape") { e.preventDefault(); e.stopPropagation(); finishEdit(editing, editing.index === null && editing.tool === "pin"); } }}
          onBlur={() => finishEdit(editing, true)} />
        {del ? <button type="button" className="icon-btn sk-inline-del" title={"Delete pin " + n} aria-label={"Delete pin " + n}
          onMouseDown={(e) => e.preventDefault()} onClick={() => deletePin(editing.index!)}><Icon name="close" /></button> : null}
      </div>
    );
  })() : null;
  const HANDLES: Handle[] = ["nw", "n", "ne", "e", "se", "s", "sw", "w"];
  const zoomed = shownView.scale > 1 || shownView.x !== 0 || shownView.y !== 0;
  const sheetStyle = fit
    ? {
        width: fit.w,
        height: fit.h,
        ...(zoomed
          ? {
              transform: `translate(${shownView.x}px, ${shownView.y}px) scale(${shownView.scale})`,
              ["--sk-scale" as string]: shownView.scale,
            }
          : {}),
      }
    : { visibility: "hidden" as const };
  const page = (
    <div className="sk-page" ref={pageRef}
      onPointerDown={down("bg")} onPointerMove={move(false)} onPointerUp={up(false)} onPointerCancel={up(false)} onLostPointerCapture={up(false)}>
      {pg ? (
        <div ref={sheet} className={"sk-sheet" + (tool === "crop" ? " cropping" : "") + (zoomed ? " zoomed" : "")} style={sheetStyle}>
          <canvas ref={base} width={pg.w} height={pg.h} aria-hidden="true" />
          <canvas ref={top} width={pg.w} height={pg.h} aria-label="Sketch page" className={"sk-top" + (tool === "crop" ? " pan" : "")}
            onPointerDown={down("page")} onPointerMove={move(true)} onPointerUp={up(true)} onPointerCancel={up(true)} onLostPointerCapture={up(true)} />
          {tool === "crop" ? HANDLES.map((h) => <span key={h} className={"sk-handle h-" + h} data-handle={h} role="slider" aria-label={"Crop edge " + h}
            onPointerDown={down(h)} onPointerMove={move(true)} onPointerUp={up(true)} onPointerCancel={up(true)} onLostPointerCapture={up(true)} />) : null}
          {field}
        </div>
      ) : err ? null : <span className="spin" />}
    </div>
  );

  const toolBtn = ([t, l, ic]: [SheetTool, string, IconName]) =>
    <button key={t} type="button" className="icon-btn sk-tool" role={android ? "option" : undefined} aria-pressed={android ? undefined : tool === t} aria-selected={android ? tool === t : undefined}
      title={l} aria-label={l} onClick={() => { if (editing) finishEdit(editing, true); setTool(t); setPick(null); }}><Icon name={ic} />{android ? <span>{l}</span> : null}</button>;
  const colorBtn = ([c, l]: readonly [string, string]) =>
    <button key={c} type="button" className="sk-color" style={{ background: c }} title={l} aria-label={l} role={android ? "option" : undefined}
      aria-pressed={android ? undefined : color === c} aria-selected={android ? color === c : undefined} onClick={() => { setColor(c); setPick(null); }} />;
  // Text size: for a text, or the text being edited (it resizes in place: the field keeps focus, so a press here
  // doesn't end the edit; Enter commits it as one step of Undo). The chosen size also stays for the next new text.
  const sizing = tool === "text" || editing?.tool === "text";
  const sizeNow = editing?.tool === "text" && editing.width !== undefined && pg ? textSizeOf(editing.width, pg.w, pg.h) : textSize;
  const keepField = (e: { preventDefault: () => void }) => { if (editing) e.preventDefault(); };
  const chooseSize = (u: number) => {
    setTextSize(u); setPick(null);
    if (editing?.tool === "text" && pg) setEditing({ ...editing, width: strokeWidth(u, pg.w, pg.h) });
  };
  const sizeBtn = ([u, l]: [number, string]) =>
    <button key={u} type="button" className="icon-btn sk-size" title={l} aria-label={l} role={android ? "option" : undefined}
      aria-pressed={android ? undefined : sizeNow === u} aria-selected={android ? sizeNow === u : undefined}
      onMouseDown={keepField} onClick={() => chooseSize(u)}><span style={{ fontSize: Math.round(7 + u * 3.6) }}>A</span></button>;
  const widthBtn = ([w, l]: [number, string]) =>
    <button key={w} type="button" className="icon-btn sk-width" title={l} aria-label={l} role={android ? "option" : undefined}
      aria-pressed={android ? undefined : thick === w} aria-selected={android ? thick === w : undefined} onClick={() => { setThick(w); setPick(null); }}><span style={{ height: Math.max(2, w * 2.2) }} /></button>;
  const history = (
    <span className="sk-history" role="group" aria-label="Undo and redo">
      <button type="button" className="icon-btn" disabled={!past.length} onClick={undo} title="Undo (Ctrl+Z)" aria-label="Undo"><Icon name="undo" /></button>
      <button type="button" className="icon-btn" disabled={!future.length} onClick={redo} title="Redo (Ctrl+Shift+Z)" aria-label="Redo"><Icon name="redo" /></button>
    </span>
  );
  const clearBtn = <button type="button" className="icon-btn sk-clear" disabled={!strokes.length} onClick={clear} title="Clear" aria-label="Clear"><Icon name="delete" /></button>;
  const status = err ? <div className="sk-err" role="alert">{err}</div> : note ? <div className="sk-note" role="status">{note}</div> : null;
  const foot = (
    <div className="modal-f sk-foot">
      {status}
      <button type="button" className="btn ghost" onClick={() => close()}>{asked ? "Discard sketch?" : "Cancel"}</button>
      <button type="button" className="btn primary" disabled={!canAttach} onMouseDown={keepField} onClick={() => void attach()}>{busy ? "Attaching…" : "Attach"}</button>
    </div>
  );

  if (android) {
    const ti = TOOL_INFO.find(([t]) => t === tool)!;
    return (
      <div className="sketch-scr" role="dialog" aria-modal="true" aria-label={TITLE[req.mode]}>
        <div className="appbar flat">
          <button type="button" className="icon-btn" onClick={() => close()} aria-label={asked ? "Discard sketch" : "Back"}><Icon name="back" /></button>
          <div className="title">{asked ? "Discard?" : TITLE[req.mode]}</div>
          {history}
        </div>
        <div className="sk-pickers" role="toolbar" aria-label="Sketch tools">
          <Picker label="Tool" open={pick === "tool"} setOpen={(o) => setPick(o ? "tool" : null)} current={<><Icon name={ti[2]} /><span>{ti[1]}</span></>}>{TOOL_INFO.map(toolBtn)}</Picker>
          {HAS_COLOR(tool) ? <Picker label="Colour" open={pick === "color"} setOpen={(o) => setPick(o ? "color" : null)} current={<span className="sk-color sk-color-cur" style={{ background: color }} />}>{COLORS.map(colorBtn)}</Picker> : null}
          {sizing ? <Picker label="Text size" keepFocus={!!editing} open={pick === "size"} setOpen={(o) => setPick(o ? "size" : null)} current={<span className="sk-size-cur">{TEXT_SIZES.find(([u]) => u === sizeNow)?.[1] ?? "Size"}</span>}>{TEXT_SIZES.map(sizeBtn)}</Picker> : null}
          {HAS_WIDTH(tool) && !sizing ? <Picker label="Thickness" open={pick === "width"} setOpen={(o) => setPick(o ? "width" : null)} current={<span className="sk-width-cur"><span style={{ height: Math.max(2, thick * 2.2) }} /></span>}>{WIDTHS.map(widthBtn)}</Picker> : null}
          {clearBtn}
        </div>
        {page}
        {foot}
      </div>
    );
  }
  return (
    <Modal onClose={() => close()} className="sketch">
      <ModalHead title={TITLE[req.mode]} onClose={() => close()}>{history}</ModalHead>
      <div className="sk-body">
        <div className="sk-col sk-left" role="toolbar" aria-orientation="vertical" aria-label="Tool">{TOOL_INFO.map(toolBtn)}</div>
        {page}
        <div className="sk-col sk-right" role="toolbar" aria-orientation="vertical" aria-label="Tool options">
          {HAS_COLOR(tool) ? <>{COLORS.map(colorBtn)}<span className="sk-sep" /></> : null}
          {sizing ? <><span className="sk-sizes" role="group" aria-label="Text size">{TEXT_SIZES.map(sizeBtn)}</span><span className="sk-sep" /></> : null}
          {HAS_WIDTH(tool) && !sizing ? <>{WIDTHS.map(widthBtn)}<span className="sk-sep" /></> : null}
          {clearBtn}
        </div>
      </div>
      {foot}
    </Modal>
  );
}
