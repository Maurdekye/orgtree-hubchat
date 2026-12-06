// Fork: the drawing sheet (user 2026-12-05): pen, line, arrow and box on a white page or over a picture.
import { useEffect, useRef, useState, type PointerEvent as ReactPointerEvent } from "react";
import { errText } from "../lib/native";
import { addTextChunk, ascii } from "../lib/pngmeta";
import { extend, paintStroke, pinNotes, sheetSize, sketchName, SKETCH_KEY, type Pt, type SketchDoc, type Stroke, type Tool } from "../lib/sketch";
import { useBackCloses } from "./HubHelp";
import { Modal, ModalHead, usePlatform } from "./ui";
import "../styles/sketch.css";

const COLORS = [["#e5322d", "Red"], ["#1668dc", "Blue"], ["#1a9c46", "Green"], ["#111111", "Black"], ["#ffffff", "White"], ["#ffcc00", "Yellow"]] as const;
const TOOLS: [Tool, string][] = [["pen", "Pen"], ["line", "Line"], ["arrow", "Arrow"], ["box", "Box"], ["text", "Text"], ["pin", "Pin"]];
const WIDTHS: [number, string][] = [[1, "Thin"], [2.2, "Medium"], [5, "Thick"]];

interface Props {
  /** The chat is preparing a send: it cannot take the drawing yet. */
  busy?: boolean;
  /** A picture to draw over; none for a blank page. */
  over?: { url: string; name: string } | null;
  /** A sketch to change: its page and shapes (a blank page only). */
  edit?: SketchDoc | null;
  /** The drawing as a png, and the pins' notes as lines for the message. */
  onDone: (png: File, notes: string[]) => void;
  onClose: () => void;
}

export function Sketch({ over, edit, busy, onDone, onClose }: Props) {
  const android = usePlatform() === "android";
  const canvas = useRef<HTMLCanvasElement>(null);
  const [size, setSize] = useState<{ w: number; h: number } | null>(() =>
    over ? null : edit ? { w: edit.w, h: edit.h } : window.innerHeight > window.innerWidth ? { w: 1200, h: 1600 } : { w: 1600, h: 1200 });
  const picture = useRef<HTMLImageElement | null>(null);
  const [strokes, setStrokes] = useState<Stroke[]>(() => edit?.strokes ?? []);
  const [label, setLabel] = useState("");
  const [live, setLive] = useState<Stroke | null>(null);
  const liveRef = useRef<Stroke | null>(null);
  const pointer = useRef<number | null>(null);
  const [tool, setTool] = useState<Tool>("pen");
  const [color, setColor] = useState<string>(COLORS[0][0]);
  const [thick, setThick] = useState(WIDTHS[1]![0]);
  const [asked, setAsked] = useState(false);
  const [err, setErr] = useState<string | null>(null);

  useEffect(() => {
    if (!over) return;
    let alive = true;
    const img = new Image();
    img.src = over.url;
    img.decode().then(() => {
      if (!alive) return;
      picture.current = img;
      setSize(sheetSize(img.naturalWidth, img.naturalHeight));
    }, (e) => { if (alive) setErr("Can't open the picture: " + errText(e)); });
    return () => { alive = false; };
  }, [over?.url]);

  useEffect(() => {
    const g = canvas.current?.getContext("2d");
    if (!g || !size) return;
    g.fillStyle = "#ffffff";
    g.fillRect(0, 0, size.w, size.h);
    if (picture.current) g.drawImage(picture.current, 0, 0, size.w, size.h);
    for (const s of strokes) paintStroke(g, s);
    if (live) paintStroke(g, live);
  }, [size, strokes, live]);

  // closing with lines on the page takes a second press
  const close = () => { if (strokes.length && !asked) { setAsked(true); return false; } onClose(); return true; };
  const closeRef = useRef(close);
  closeRef.current = close;
  useBackCloses(android, close);
  const sent = useRef(false);
  const undo = () => { setAsked(false); setStrokes((s) => s.slice(0, -1)); };
  useEffect(() => {
    const key = (e: KeyboardEvent) => {
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "z") { e.preventDefault(); undo(); }
      // Escape is the sheet's: nothing behind it closes
      else if (e.key === "Escape") { e.preventDefault(); e.stopPropagation(); closeRef.current(); }
    };
    window.addEventListener("keydown", key, true);
    return () => window.removeEventListener("keydown", key, true);
  }, []);

  const at = (e: ReactPointerEvent): Pt => {
    const c = canvas.current!, r = c.getBoundingClientRect();
    return { x: (e.clientX - r.left) * c.width / r.width, y: (e.clientY - r.top) * c.height / r.height };
  };
  const put = (s: Stroke | null) => { liveRef.current = s; setLive(s); };
  const down = (e: ReactPointerEvent) => {
    // one finger at a time: a second one does not start a line
    if (pointer.current !== null || e.button !== 0 || !size) return;
    e.preventDefault();
    pointer.current = e.pointerId;
    e.currentTarget.setPointerCapture(e.pointerId);
    setAsked(false);
    const s: Stroke = { tool, color, width: Math.max(1, thick * Math.max(size.w, size.h) / 500), pts: [at(e)] };
    if (tool === "text" && !label.trim()) { setErr("Type the text first."); pointer.current = null; return; }
    setErr(null);
    // a text or a pin lands where it is pressed; the box above stays for the next one
    if (tool === "text") s.text = label.trim();
    if (tool === "pin") { s.text = label.trim(); s.n = strokes.filter((x) => x.tool === "pin").length + 1; }
    put(s);
  };
  const move = (e: ReactPointerEvent) => {
    if (e.pointerId === pointer.current && liveRef.current) put(extend(liveRef.current, at(e)));
  };
  const up = (e: ReactPointerEvent) => {
    if (e.pointerId !== pointer.current) return;
    pointer.current = null;
    const s = liveRef.current;
    put(null);
    if (s) setStrokes((all) => [...all, s]);
  };

  const done = () => {
    const name = sketchName(over?.name ?? null, new Date());
    // one press, one drawing
    if (sent.current) return;
    sent.current = true;
    canvas.current!.toBlob(async (blob) => {
      if (!blob) { sent.current = false; setErr("Couldn't make the picture"); return; }
      try {
        // the shapes go inside the png: an agent reads exact positions, and Hubchat can open the sketch again
        const doc: SketchDoc = { v: 1, w: size!.w, h: size!.h, over: !!over, strokes };
        const png = addTextChunk(new Uint8Array(await blob.arrayBuffer()), SKETCH_KEY, ascii(JSON.stringify(doc)));
        onDone(new File([png as BlobPart], name, { type: "image/png" }), pinNotes(strokes));
      } catch (e) { sent.current = false; setErr("Couldn't make the picture: " + errText(e)); }
    }, "image/png");
  };

  return (
    <Modal onClose={close} className="sketch">
      <ModalHead title={over ? "Draw on the picture" : "Drawing"} onClose={close} />
      <div className="sk-tools">
        <span className="sk-group" role="group" aria-label="Tool">
          {TOOLS.map(([t, label]) => <button key={t} className="sk-btn" aria-pressed={tool === t} onClick={() => setTool(t)}>{label}</button>)}
        </span>
        <span className="sk-group" role="group" aria-label="Colour">
          {COLORS.map(([c, label]) => <button key={c} className="sk-color" style={{ background: c }} title={label} aria-label={label} aria-pressed={color === c} onClick={() => setColor(c)} />)}
        </span>
        <span className="sk-group" role="group" aria-label="Thickness">
          {WIDTHS.map(([w, label]) => <button key={w} className="sk-btn" aria-pressed={thick === w} onClick={() => setThick(w)}>{label}</button>)}
        </span>
        <button className="sk-btn" disabled={!strokes.length} onClick={undo}>Undo</button>
      </div>
      {tool === "text" || tool === "pin" ? (
        <div className="sk-tools">
          <input className="sk-label" value={label} onChange={(e) => setLabel(e.target.value)} maxLength={120} dir="auto" aria-label={tool === "pin" ? "Note for the next pin" : "Text to place"}
            placeholder={tool === "pin" ? "Note for the next pin (it goes in your message), then tap the spot" : "Text to place, then tap the page"} />
        </div>
      ) : null}
      <div className="sk-page">
        {size ? <canvas ref={canvas} width={size.w} height={size.h} aria-label="Drawing page"
          onPointerDown={down} onPointerMove={move} onPointerUp={up} onPointerCancel={up} /> : <span className="spin" />}
      </div>
      {err ? <div className="sk-err" role="alert">{err}</div> : null}
      <div className="sk-foot">
        <button className="sk-btn" onClick={close}>{asked ? "Discard drawing?" : "Cancel"}</button>
        <button className="sk-btn primary" disabled={busy || !size || (!!over && !strokes.length)} onClick={done}>Attach to message</button>
      </div>
    </Modal>
  );
}
