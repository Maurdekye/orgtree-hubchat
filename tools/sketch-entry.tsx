// Mounted App, synthetic API only: the sketch sheet and its entry points (docs/sketches.md), driven by
// tools/sketch-electron.cjs for tools/proof-sketch.mjs. ?scene=...&platform=desktop|android&theme=dark|light
// No hub, network, clipboard or media. Drawing is real pointer input sent by the driver to this window. Two crafted
// PNGs (a 65535 px page; a 300 KB keyword) sit in the chat: they must offer only "Sketch on it" and crash nothing.
import { createRoot } from "react-dom/client";
import App from "../src/App";
import { api, type Contact, type Message } from "../src/api";
import { mockApi } from "../src/lib/mock";
import { addTextChunk, ascii, readTextChunk } from "../src/lib/pngmeta";
import { paintStroke, parseDoc, requestSketch, SKETCH_KEY, type SketchDoc, type Stroke } from "../src/lib/sketch";
import { openSketch } from "../src/lib/sketchOpen";

declare global { interface Window { sketchFixture?: Record<string, (...a: never[]) => unknown>; sketchFixtureReady?: boolean; sketchFixtureError?: string } }
const sleep = (ms: number) => new Promise<void>((r) => setTimeout(r, ms));
const until = async (f: () => boolean, ms: number) => { const t = performance.now(); while (performance.now() - t < ms) { if (f()) return true; await sleep(25); } return f(); };
const KIM = "kim.19ac02", ME = "scratch.abcdef";
const png = (c: HTMLCanvasElement) => new Promise<ArrayBuffer>((ok) => c.toBlob((b) => void b!.arrayBuffer().then(ok), "image/png"));

// a synthetic screenshot: a login screen
async function loginShot(): Promise<ArrayBuffer> {
  const c = document.createElement("canvas"); c.width = 960; c.height = 640;
  const g = c.getContext("2d")!;
  const sky = g.createLinearGradient(0, 0, 960, 640); sky.addColorStop(0, "#3b4a7a"); sky.addColorStop(1, "#7a5ca8");
  g.fillStyle = sky; g.fillRect(0, 0, 960, 640);
  g.fillStyle = "#ffffff"; g.beginPath(); g.roundRect(300, 110, 360, 420, 18); g.fill();
  g.fillStyle = "#222"; g.font = "600 30px sans-serif"; g.fillText("Welcome back", 380, 180);
  g.strokeStyle = "#c8ccd4"; g.lineWidth = 2;
  for (const [y, t] of [[230, "Email"], [310, "Password"]] as const) { g.strokeRect(340, y, 280, 50); g.fillStyle = "#99a"; g.font = "18px sans-serif"; g.fillText(t, 356, y + 32); }
  g.fillStyle = "#9aa6b8"; g.beginPath(); g.roundRect(340, 400, 120, 40, 8); g.fill();
  g.fillStyle = "#fff"; g.font = "600 16px sans-serif"; g.fillText("Log in", 372, 426);
  g.fillStyle = "#c33"; g.font = "13px sans-serif"; g.fillText("Forgot your password?", 480, 425);
  return png(c);
}
// a crafted png: a hubchat-sketch text chunk with any keyword and body, CRC right (the reader must still refuse it)
function crafted(base: ArrayBuffer, key: string, body: string): ArrayBuffer {
  const src = new Uint8Array(base), at = 8 + 12 + 13;
  const td = new Uint8Array(4 + key.length + 1 + body.length);
  td.set([116, 69, 88, 116], 0);
  for (let i = 0; i < key.length; i++) td[4 + i] = key.charCodeAt(i) & 0xff;
  for (let i = 0; i < body.length; i++) td[5 + key.length + i] = body.charCodeAt(i) & 0xff;
  let c = ~0;
  for (const x of td) { c ^= x; for (let k = 0; k < 8; k++) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1; }
  const chunk = new Uint8Array(8 + td.length), dv = new DataView(chunk.buffer);
  dv.setUint32(0, td.length - 4); chunk.set(td, 4); dv.setUint32(4 + td.length, (~c) >>> 0);
  const out = new Uint8Array(src.length + chunk.length);
  out.set(src.subarray(0, at)); out.set(chunk, at); out.set(src.subarray(at), at + chunk.length);
  return out.buffer;
}

// a sketch as it arrives: a real Hubchat sketch png, its shapes in the hubchat-sketch chunk (painted by the app's own
// paintStroke), so Edit sketch opens it
const PEN = (x0: number, y0: number) => Array.from({ length: 30 }, (_, i) => ({ x: x0 + i * 20, y: y0 + Math.sin(i / 2) * 30 }));
export const DOC: SketchDoc = { v: 1, w: 1600, h: 1200, over: false, strokes: [
  { tool: "box", color: "#1a9c46", width: 7, pts: [{ x: 260, y: 260 }, { x: 1160, y: 780 }] },
  { tool: "arrow", color: "#1668dc", width: 7, pts: [{ x: 1450, y: 1000 }, { x: 1180, y: 800 }] },
  { tool: "pen", color: "#e5322d", width: 7, pts: PEN(320, 960) },
  { tool: "text", color: "#111111", width: 7, pts: [{ x: 270, y: 215 }], text: "Login card" },
  { tool: "pin", color: "#e5322d", width: 7, pts: [{ x: 420, y: 360 }], n: 1, text: "make this bigger" },
  { tool: "pin", color: "#e5322d", width: 7, pts: [{ x: 820, y: 640 }], n: 2, text: "wrong colour" },
  { tool: "pin", color: "#1668dc", width: 7, pts: [{ x: 420, y: 560 }], n: 3, text: "align left" },
] as Stroke[] };
async function sketchPng(doc: SketchDoc): Promise<ArrayBuffer> {
  const c = document.createElement("canvas"); c.width = doc.w; c.height = doc.h;
  const g = c.getContext("2d")!; g.fillStyle = "#fff"; g.fillRect(0, 0, doc.w, doc.h);
  for (const st of doc.strokes) paintStroke(g, st);
  const raw = new Uint8Array(await png(c));
  return addTextChunk(raw, SKETCH_KEY, ascii(JSON.stringify(doc))).slice().buffer;
}

async function run() {
  const q = new URLSearchParams(location.search);
  const platform = q.get("platform") === "android" ? "android" : "desktop";
  const theme = q.get("theme") === "light" ? "light" : "dark";
  const scene = q.get("scene") ?? "clip";
  document.documentElement.classList.remove("theme-dark", "theme-light");
  document.documentElement.classList.add("theme-" + theme);
  document.documentElement.dataset.theme = theme;
  const shot = await loginShot(), sk = await sketchPng(DOC);
  const directory: Contact[] = [{ address: KIM, kind: "person", org_name: "", username: "Kim", blurb: "", online: true, busy: false, last_seen: null, hubs: ["wss://hub-a.invalid"], picture: null } as unknown as Contact];
  let t = 0;
  const msg = (id: string, outgoing: boolean, body: string, attachments: Message["attachments"]): Message => ({ id, peer: KIM, outgoing, hub: "wss://hub-a.invalid", body, kind: null, reply_to: null,
    created_at: new Date(1796371200000 + (t += 60000)).toISOString(), sent_at: null, received_at: null, state: outgoing ? "read" : "received", fetched_at: null, delivered_at: null, read_at: null,
    error: null, seen: true, attachments } as Message);
  const att = (id: string, name: string, b: ArrayBuffer) => [{ local_id: id, hub_id: "h-" + id, name, bytes: b.byteLength, source: null, local_path: null, state: "remote", error: null }] as Message["attachments"];
  const chat: Message[] = [
    msg("m-ask", false, "Can you mark what's wrong on the login screen?", []),
    msg("m-shot", false, "", att("a-shot", "login-screen.png", shot)),
  ];
  if (scene === "menu" || scene === "reedit") chat.push(msg("m-ksk", false, "My first idea, as a sketch:", att("a-ksk", "sketch-20261206-140210.png", sk)));
  // crafted: a page far beyond 2000 px, and a 300 KB keyword (Itamar's reader spread it into fromCharCode)
  const bomb = crafted(shot, "hubchat-sketch", JSON.stringify({ v: 1, w: 65535, h: 65535, over: false, strokes: [] }));
  const longKey = crafted(shot, "k".repeat(300_000), "{}");
  if (scene === "crafted") {
    chat.push(msg("m-bomb", false, "", att("a-bomb", "sketch-20261206-150000.png", bomb)));
    chat.push(msg("m-long", false, "", att("a-long", "sketch-20261206-150100.png", longKey)));
  }
  if (scene === "sent") chat.push(msg("m-sent", true, "Here's what I mean:\n1: make this bigger\n2: wrong colour\n3: align left", att("a-sent", "sketch-20261206-141500.png", sk)));
  const bytes: Record<string, ArrayBuffer> = { "a-shot": shot, "a-ksk": sk, "a-sent": sk, "a-bomb": bomb, "a-long": longKey };
  // echo: the pngs phase 1 attached (the driver hands them back as base64), as sent messages and as the recipient's
  // copies of the same bytes (user 2026-12-07: every picture carrying a sketch offers Edit sketch)
  if (scene === "echo") {
    const w = window as unknown as { __echo?: Record<string, string> };
    for (let i = 0; !w.__echo && i < 400; i++) await sleep(25);
    for (const [key, b64] of Object.entries(w.__echo ?? {})) {
      const b = Uint8Array.from(atob(b64), (c) => c.charCodeAt(0)).buffer;
      bytes["a-out-" + key] = b; bytes["a-in-" + key] = b;
      chat.push(msg("m-out-" + key, true, "sent " + key, att("a-out-" + key, key + ".png", b)));
      chat.push(msg("m-in-" + key, false, "their copy of " + key, att("a-in-" + key, key + ".png", b)));
    }
  }
  const saved: Record<string, Uint8Array> = {};
  Object.assign(api, mockApi, {
    state: async () => ({ ...await mockApi.state(), me: { id: "scratch", address: ME, name: "Scratch", about: "" }, hubs: [{ url: "wss://hub-a.invalid", name: "Hub A", state: "connected", error: null, retry_at_ms: null, max_attachment_bytes: 1 << 30, features: ["v2"] }], platform, recovery_saved: true, file_background_hint: null }),
    directory: async () => directory,
    chats: async () => [{ peer: KIM, last: chat.at(-1), unread: 0 }],
    chat: async () => chat,
    message: async (id: string) => chat.find((m) => m.id === id) ?? null,
    attachmentPreview: async (_m: string, local: string) => (bytes[local] ?? shot).slice(0),
    picture: async () => null,
    transfers: async () => ({ rows: [], next: null }), onEvent: async () => () => {},
    openDm: async () => {}, markRead: async () => {}, draft: async () => "", setDraft: async () => {}, draftAnswers: async () => ({ replies: [], picks: {} }),
    setupStatus: async () => null,
    sendRoute: async () => ({ pinned: null, automatic: "wss://hub-a.invalid", next: "wss://hub-a.invalid", hubs: [] }),
    loadOlder: async () => ({ added: 0, more: [], unreachable: [] }),
    // what Attach hands the message box: kept, so the driver can send it back in phase 2
    savePasted: async (name: string, data: Uint8Array) => { const p = await mockApi.savePasted(name, data); saved[p] = data.slice(); return p; },
  });
  try { localStorage.clear(); sessionStorage.clear(); } catch { /* file:// */ }
  createRoot(document.getElementById("root")!).render(<App />);
  await sleep(300);
  const row = () => [...document.querySelectorAll<HTMLElement>(".crow")].find((e) => e.querySelector(".crow-name")?.textContent === "Kim");
  if (platform === "desktop" || scene !== "none") { await until(() => !!row(), 3000); row()?.click(); }
  await until(() => !!document.querySelector('.msg[data-id="m-shot"] img'), 4000);
  await until(() => !!document.querySelector(".comp-box"), 3000);
  await sleep(400);
  const setInput = (el: HTMLInputElement, v: string) => { Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(el, v); el.dispatchEvent(new Event("input", { bubbles: true })); };
  const byText = (sel: string, text: string) => [...document.querySelectorAll<HTMLElement>(sel)].find((e) => e.textContent?.trim() === text || e.getAttribute("aria-label") === text);
  window.sketchFixture = {
    clip: () => { document.querySelector<HTMLButtonElement>('.comp-box button[aria-label="Attach or sketch"]')!.click(); },
    menu: (id = "m-ksk") => {
      const img = document.querySelector<HTMLElement>(`.msg[data-id="${id}"] img`)!;
      img.scrollIntoView({ block: "center" });
      const r = img.getBoundingClientRect();
      img.dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, cancelable: true, clientX: r.left + r.width * 0.6, clientY: r.top + r.height * 0.4 }));
    },
    blank: () => requestSketch({ peer: KIM, mode: "blank" }),
    // Edit sketch on Kim's sketch: the menu offers only that (its png carries shapes)
    reedit: () => {
      const m = chat.find((x) => x.id === "m-ksk")!;
      void openSketch(m, m.attachments[0]!);
    },
    over: () => {
      const m = chat.find((x) => x.id === "m-shot")!;
      void openSketch(m, m.attachments[0]!);
    },
    tool: (name: string) => { byText(".sk-tool", name)?.click(); },
    color: (name: string) => { document.querySelector<HTMLButtonElement>(`.sk-color[aria-label="${name}"]`)?.click(); },
    width: (name: string) => { document.querySelector<HTMLButtonElement>(`.sk-width[aria-label="${name}"]`)?.click(); },
    label: (text: string) => { const el = document.querySelector<HTMLInputElement>(".sk-label"); if (el) setInput(el, text); },
    // the drawing layer's box in window (CSS) pixels, and its canvas size, for the driver's pointer input
    page: () => { const c = document.querySelector<HTMLCanvasElement>(".sk-top"); if (!c) return null; const r = c.getBoundingClientRect(); return { x: r.left, y: r.top, w: r.width, h: r.height, cw: c.width, ch: c.height }; },
    // the field typed in place, mid-edit (no commit)
    typeInline: (text: string) => { const el = document.querySelector<HTMLInputElement>(".sk-inline-in"); if (el) { setInput(el, text); el.setSelectionRange(text.length, text.length); } },
    pick: (label: string) => { document.querySelector<HTMLButtonElement>(`.sk-pickbtn[aria-label="${label}"]`)?.click(); },
    attach: () => { [...document.querySelectorAll<HTMLButtonElement>("button")].find((b) => b.textContent === "Attach")?.click(); },
    menuLabels: () => [...document.querySelectorAll(".ctxmenu button, [role=menu] [role=menuitem], .menu button")].map((e) => e.textContent?.trim()),
    // a photo pasted into the message box: a synthetic paste event carrying a File (nothing touches a real clipboard)
    // what the proof reads: the message box's text and attachments, the open sheet, the page
    composerText: () => document.querySelector<HTMLTextAreaElement>(".comp-box textarea")?.value ?? null,
    composerAtts: () => document.querySelectorAll(".attrow .attthumb, .attrow .attchip").length,
    sheetTitle: () => (document.querySelector(".modal.sketch .modal-h h3, .sketch-scr .appbar .title")?.textContent ?? null),
    pageSize: () => { const c = document.querySelector<HTMLCanvasElement>(".sk-top"); return c ? { w: c.width, h: c.height } : null; },
    options: () => ({ right: [...document.querySelectorAll(".sk-right button")].map((b) => b.getAttribute("aria-label")), pickers: [...document.querySelectorAll(".sk-pickbtn")].map((b) => b.getAttribute("aria-label")) }),
    closeMenu: () => { document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true })); },
    pastePhoto: () => {
      const ta = document.querySelector<HTMLTextAreaElement>(".comp-box textarea")!;
      const dt = new DataTransfer();
      dt.items.add(new File([shot], "screenshot.png", { type: "image/png" }));
      ta.dispatchEvent(new ClipboardEvent("paste", { bubbles: true, cancelable: true, clipboardData: dt }));
    },
    chipPencil: () => { document.querySelector<HTMLButtonElement>(".attthumb .att-edit")?.click(); },
    delPin: () => { document.querySelector<HTMLButtonElement>(".sk-inline-del")?.click(); },
    // the last png the message box took, as base64 (phase 1 of the echo cases)
    // the shapes inside the last png the message box took (what is sent)
    savedDoc: () => { const k = Object.keys(saved).at(-1); return k ? parseDoc(readTextChunk(saved[k]!, SKETCH_KEY)) : null; },
    // a control's box in window (CSS) pixels, for the driver's real pointer input (a click by script would not move focus)
    rectOf: (sel: string) => { const e = document.querySelector(sel); if (!e) return null; const r = e.getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2 }; },
    focusIsField: () => document.activeElement?.classList.contains("sk-inline-in") ?? false,
    pressed: () => [...document.querySelectorAll(".sk-size")].filter((b) => b.getAttribute("aria-pressed") === "true" || b.getAttribute("aria-selected") === "true").map((b) => b.getAttribute("aria-label")),
    lastSaved: () => { const k = Object.keys(saved).at(-1); if (!k) return null; let s = ""; const b = saved[k]!; for (let i = 0; i < b.length; i += 0x8000) s += String.fromCharCode(...b.subarray(i, i + 0x8000)); return btoa(s); },
    // the picture's menu on message `id`: its labels (the menu stays open: closeMenu)
    menuOf: async (id: string) => {
      const img = document.querySelector<HTMLElement>(`.msg[data-id="${id}"] img`);
      if (!img) return null;
      img.scrollIntoView({ block: "center" }); await sleep(250);
      const r = img.getBoundingClientRect();
      img.dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, cancelable: true, clientX: r.left + r.width * 0.6, clientY: r.top + r.height * 0.4 }));
      await sleep(400);
      return [...document.querySelectorAll(".ctxmenu button, [role=menu] [role=menuitem], .menu button")].map((e) => e.textContent?.trim());
    },
    openOn: (id: string) => { const m = chat.find((x) => x.id === id)!; void openSketch(m, m.attachments[0]!); },
    scrollBottom: () => { const s = document.querySelector<HTMLElement>(".timeline"); if (s) s.scrollTop = s.scrollHeight; },
  } as never;
  window.sketchFixtureReady = true;
}
run().catch((e) => { window.sketchFixtureError = String(e?.stack || e); });
