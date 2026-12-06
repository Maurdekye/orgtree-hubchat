// Fork: drawings (user 2026-12-05). A blank sheet, or lines drawn over a picture, sent as an ordinary PNG
// attachment. This file is the drawing model and the requests from the picture viewer to a chat's composer.
import { useSyncExternalStore } from "react";

export type Tool = "pen" | "line" | "arrow" | "box" | "text" | "pin";
export type Pt = { x: number; y: number };
export type Stroke = { tool: Tool; color: string; width: number; pts: Pt[]; /** text, or a pin's note */ text?: string; /** a pin's number */ n?: number };

/** What a sketch png carries in its text chunk (`SKETCH_KEY`): the page and every shape, in drawing order.
 *  `over`: drawn on a picture, whose pixels are not in here. docs/sketches.md */
export type SketchDoc = { v: 1; w: number; h: number; over: boolean; strokes: Stroke[] };
export const SKETCH_KEY = "hubchat-sketch";

export function parseDoc(text: string | null): SketchDoc | null {
  try {
    const d = text ? JSON.parse(text) : null;
    return d && d.v === 1 && d.w > 0 && d.h > 0 && Array.isArray(d.strokes) ? d : null;
  } catch { return null; }
}

/** The pins' notes as lines for the message: `1: make this bigger`. */
export const pinNotes = (strokes: Stroke[]): string[] => strokes.filter((s) => s.tool === "pin" && s.text?.trim()).map((s) => s.n + ": " + s.text!.trim());

/** A drawing is at most this long on its longer side. */
export const MAX_SIDE = 2000;

export function sheetSize(w: number, h: number): { w: number; h: number } {
  const k = Math.min(1, MAX_SIDE / Math.max(w, h, 1));
  return { w: Math.max(1, Math.round(w * k)), h: Math.max(1, Math.round(h * k)) };
}

/** The two barb ends of an arrow from `a` to `b`. */
export function arrowHead(a: Pt, b: Pt, size: number): [Pt, Pt] {
  const t = Math.atan2(b.y - a.y, b.x - a.x);
  const barb = (d: number): Pt => ({ x: b.x - size * Math.cos(t + d), y: b.y - size * Math.sin(t + d) });
  return [barb(Math.PI / 7), barb(-Math.PI / 7)];
}

/** The stroke after the pointer reaches `p`: a pen keeps every point, the shapes only their two ends. */
export function extend(s: Stroke, p: Pt): Stroke {
  if (s.tool === "text" || s.tool === "pin") return s;
  return { ...s, pts: s.tool === "pen" ? [...s.pts, p] : [s.pts[0]!, p] };
}

export function paintStroke(g: CanvasRenderingContext2D, s: Stroke): void {
  const a = s.pts[0]!, b = s.pts[s.pts.length - 1]!;
  g.strokeStyle = s.color; g.lineWidth = s.width; g.lineCap = "round"; g.lineJoin = "round";
  if (s.tool === "text" || s.tool === "pin") { paintLabel(g, s, a); return; }
  g.beginPath();
  if (s.tool === "box") g.rect(a.x, a.y, b.x - a.x, b.y - a.y);
  else {
    g.moveTo(a.x, a.y);
    // a single tap is a dot
    if (s.pts.length === 1) g.lineTo(a.x, a.y);
    else for (const p of s.pts.slice(1)) g.lineTo(p.x, p.y);
    if (s.tool === "arrow" && s.pts.length > 1) for (const e of arrowHead(a, b, s.width * 4)) { g.moveTo(b.x, b.y); g.lineTo(e.x, e.y); }
  }
  g.stroke();
}

const DARK_INK = new Set(["#ffffff", "#ffcc00"]);
function paintLabel(g: CanvasRenderingContext2D, s: Stroke, at: Pt): void {
  g.textBaseline = "middle"; g.textAlign = "left";
  if (s.tool === "text") { g.fillStyle = s.color; g.font = `600 ${s.width * 6}px sans-serif`; g.fillText(s.text ?? "", at.x, at.y); return; }
  // a pin: a numbered disc, its note beside it
  const r = s.width * 5;
  g.beginPath(); g.arc(at.x, at.y, r, 0, Math.PI * 2); g.fillStyle = s.color; g.fill();
  g.lineWidth = Math.max(1, s.width / 2); g.strokeStyle = DARK_INK.has(s.color) ? "#111111" : "#ffffff"; g.stroke();
  g.fillStyle = DARK_INK.has(s.color) ? "#111111" : "#ffffff"; g.textAlign = "center"; g.font = `700 ${r * 1.3}px sans-serif`;
  g.fillText(String(s.n ?? ""), at.x, at.y + r * 0.05);
  if (s.text) { g.textAlign = "left"; g.fillStyle = s.color; g.font = `600 ${s.width * 5}px sans-serif`; g.fillText(s.text, at.x + r * 1.4, at.y); }
}

const two = (n: number) => String(n).padStart(2, "0");

/** `sketch-YYYYMMDD-HHMMSS.png`, or `<picture>-drawn.png` for lines over a picture. */
export function sketchName(over: string | null, when: Date): string {
  // (plain letters only: the name travels in a request header)
  if (over) return (over.replace(/\.[^.]*$/, "").replace(/-drawn$/, "").replace(/[^\x20-\x7e]+/g, "").trim().slice(0, 100) || "picture") + "-drawn.png";
  return "sketch-" + when.getFullYear() + two(when.getMonth() + 1) + two(when.getDate()) + "-" + two(when.getHours()) + two(when.getMinutes()) + two(when.getSeconds()) + ".png";
}

// ------------------------------------------------------------ "Draw on it" from the picture viewer

/** `url` is the picture to draw over; `reply` the message it came in. */
export type SketchRequest = { peer: string; url: string; name: string; reply: string; /** a sketch to edit, as it was drawn */ doc?: SketchDoc };

let request: SketchRequest | null = null;
/** Chats whose message box is on screen: only those can take a drawing. */
const boxes = new Set<string>();
const subs = new Set<() => void>();
const notify = () => subs.forEach((f) => f());
const subscribe = (f: () => void) => { subs.add(f); return () => { subs.delete(f); }; };

function drop(): void { if (request) URL.revokeObjectURL(request.url); request = null; }
export function requestSketch(r: SketchRequest | null): void { drop(); request = r; notify(); }
export function useSketchRequest(peer: string): SketchRequest | null {
  return useSyncExternalStore(subscribe, () => (request?.peer === peer ? request : null));
}
export function registerBox(peer: string): () => void {
  boxes.add(peer); notify();
  return () => { boxes.delete(peer); if (request?.peer === peer) drop(); notify(); };
}
export function useHasBox(peer: string): boolean {
  return useSyncExternalStore(subscribe, () => boxes.has(peer));
}
