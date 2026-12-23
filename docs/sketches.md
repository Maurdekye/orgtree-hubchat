# Sketches

A sketch is a drawing sent as an ordinary PNG attachment: on a blank page, over a picture ("Sketch on it"), or a
sketch opened again ("Edit sketch"). No hub, protocol or storage change: older Hubchats, Orgtree and the Mail hub
see a picture. Itamar's fork brought it (his commits are kept with his authorship); Hubchat 1.7.0 takes it in with
the review's hardening (@doc:orgtree/sketch-fork-review) and the user's rulings of 2026-12-06 (docket
hubchat-take-in-itamar-s-sketch-sketch-on-it-fea; approved "keep Attach").

## What people do

- The paperclip folds out **Attach files** and **New Sketch** (a blank page; the sheet is titled Sketch).
- A picture's menu (bubble right-click, Android long-press, the zoomed viewer, Contact info) and the viewer's caption
  offer **Sketch on it**, or **Edit sketch** on a sketch made in Hubchat: never both. Edit sketch is offered on every
  picture that carries a sketch it can open again: sent or received, from a blank page or over a picture (user
  2026-12-07 m36513e69b6cd; cases: a sent blank sketch, a photo uploaded and sketched on before sending, a sent or
  received photo sketched on and sent, and the recipient's copy of each).
- Every picture attached in the message box and not sent yet has a pencil: Sketch on it (saving replaces it, Cancel
  keeps it), or Edit sketch for a sketch made there (saving replaces it).
- Tools: pen, line, arrow, box, text, numbered pin, Pan/Crop. Six colours, three widths, four text sizes, Undo, Redo,
  Clear. Options show only where they apply: colour and width for pen/line/arrow/box, colour and Text size for text,
  colour for pins, none for Pan/Crop.
- Text size (user 2026-12-07 m8a299d2ba642): Small, Medium, Large, Extra large (`TEXT_SIZES`, in the widths' unit;
  Medium is the size every text had before). New text takes the chosen size. With a text being typed or edited (tap
  it), Text size resizes that text in place; the field keeps focus, and Enter commits it as one step of Undo. The
  size is the text's stroke width, so the png's `hubchat-sketch` chunk carries it and older Hubchats draw it right.
  Pins keep one size.
- Pin notes and text are typed in place, WYSIWYG (user 2026-12-07): the page itself draws the words as they will be
  committed (Sketch.tsx `editStroke`), and the field lies exactly over them in the same font and size at the current
  zoom (`labelGeom` in lib/sketch.ts, the one rule for the painter, the hit test and the field), with no background,
  border or padding and its own text transparent: only its caret, selection and a faint dashed outline show. Enter
  moves nothing. Under 16 px the field types at 16 px scaled down (phone browsers zoom into smaller fields). Trailing
  spaces are dropped on commit, leading ones kept (dropping them would move the words). Proof:
  tools/proof-sketch-wysiwyg.mjs (typing vs committed pixels, 1x and 2x, desktop and phone).
- A placed pin drags with its note (Undo covers it), a tap edits its note (or a text), its × deletes it and the later pins renumber.
- Pin notes are never written into the message box (user 2026-12-07 ma72307ab8a62): they travel in the PNG's shapes
  chunk, and Orgtree tells an agent that receives the PNG `pin notes: 1: make this bigger; 2: …` on its attachment
  line. People see the pins and notes drawn in the picture.
- A sketch opened again (Edit sketch) comes back as the steps that drew it (user 2026-12-07 mc8d6a4c101d3): every shape,
  text and pin is one Undo step, newest first, and Redo puts them back; Undo is disabled at the blank page.
- Pan/Crop: one-finger handle drags grow or shrink the page (100..2000 px a side) and one-finger dragging inside
  moves all content, the picture included. On touch devices (user 2026-12-15 mbf02c0bbdd14), a two-finger pinch under
  Pan/Crop zooms the sketch view around the pinch midpoint (and two-finger drag pans it), reusing `pinchmath.ts`
  (`1×..6×`, clamped to the sheet bounds) and `resetPageZoom` so the WebView/page never zooms; switching to another tool
  keeps the zoomed view for detail work. On desktop (user 2026-12-19 m3bf69896f016), the mouse wheel over the image under
  Pan/Crop zooms the same view about the pointer: wheel up zooms in, down out, a trackpad pinch (ctrl+wheel) in finer
  steps, with the image viewer's step (`wheelZoom` -> `wheelView`) and the same `1×..6×`. Its listener on `.sk-page` is
  not passive, so the page and the chat under the editor don't scroll; with any other tool, over the margin or in the
  text field the wheel is left alone, and during a pan or crop drag it is taken but zooms nothing.
- **Attach** puts the PNG in the message box (and, for a picture from a message, a reply to it; never text);
  the user sends as with any attachment. The sheet closes only once the box took it. Attach is guarded by a
  synchronous re-entry ref, commits any active in-place pin/text edit synchronously before export, releases each
  offscreen canvas immediately after `toBlob`, and bounds export + native save with `ATTACH_TIMEOUT_MS` (20 s) and an
  `AbortSignal` so a stalled `toBlob` or Android IPC never spins on "Attaching…" forever and a late completion cannot
  attach a ghost copy or close a newer sheet. `SketchHost` keys each open sheet by monotonic request id (`useSketchEntry`
  / `closeSketch`) and resets `busy` before `onClose()`. On Android, attaching does not call `ta.current?.focus()`
  behind the closing sheet (desktop keeps composer focus unchanged), and `openSketch` keeps its double-tap guard latched
  across `ImageViewer`'s async `history.back()` → `popstate` handoff with a bounded fallback that removes the listener
  and closes the viewer if WebView skips `popstate`.

### When Attach gets stuck

A user's phone showed "Attaching…" for good with the picture already in the message box (2026-12-23 mb00582b7bcd9). The
cause is NOT known: the Android emulator didn't show it (plain, interrupted, slowed, 39 MP photo, 50 pictures in the
chat). `src/lib/sketchAttach.ts` is the net under it:

- The sheet closes as soon as the message box shows the picture (`sketchLanded`, from the composer's attachments), even
  if Attach never hears of its own end. The same sheet's picture is replaced, never added twice.
- The 20 s are also checked by the clock when the app comes back, at a touch and at Back: timers stand still while the
  app sleeps. After a sleep, what finished meanwhile has 2 s to arrive.
- Each such case leaves one line in the diagnostic log, `sketch attach: rescued | timed out | not drawn, last step …,
  … ms, app shown | hidden`. "not drawn": the sheet closed but the screen showed no new frame for 3 s. The steps are
  draw, save, read, shown, taken, failed. Nothing of the picture, its name or the chat is in it.
- Android and Hubchat Web keep no log (docs/logging.md). There a rescue tells the user for 10 s: "Your picture is
  attached. The drawing screen had got stuck (step: …)."; "not drawn" is told with the next frame. When nothing was
  attached, the sheet's own message names the step.

## Rules

- The model and validation are pure (`src/lib/sketch.ts`, `src/lib/pngmeta.ts`); the sheet is
  `src/components/Sketch.tsx`, mounted once at the layout root (`SketchHost`, beside `ImageViewer`); opening from a
  picture is `src/lib/sketchOpen.ts`.
- A sketch PNG carries its shapes in a `tEXt` chunk `hubchat-sketch`: `{ v: 1, w, h, over, bg?, strokes }` (ASCII JSON,
  non-ASCII as `\uXXXX`). `over`: drawn on a picture. Such a sketch also carries that picture, as drawn (JPEG for a
  photo, else PNG; at most 3 MiB, `PICTURE_MAX`), in a private ancillary chunk `skPc`, and `bg`, where it sits on the
  page; then Edit sketch reopens it with the picture under the page. Above the cap nothing is embedded and it stays
  Sketch on it, as do sketches over a picture made before 1.7.0-alpha.2 (no `bg`). `lib/sketch.ts` `exportSketch` is
  the one renderer (the sheet's Attach and the proof fixture).
- **Received PNGs are untrusted.** Reading walks only the chunks before `IDAT` (at most 64), bounds-checks every
  length, verifies the CRC, compares the keyword byte by byte (never spread into `String.fromCharCode`), and caps the
  text at 512 KiB. `parseDoc` refuses the whole document when anything is out of bounds (sides 1..2000 integers,
  <= 1000 strokes and 100,000 points, palette colours only, widths 0.5..64, finite points near the page, labels
  <= 120, pin numbers 1..999, `bg` only over a picture and within 4x the largest page) and returns a field-by-field
  copy. The picture chunk is read with the same walk, a CRC check and its cap, and is only ever drawn as an image.
- Sketch on it / Edit sketch is decided from the scan made when the picture's preview loaded (`lib/images.ts` keeps
  the Blob beside its URL): no second fetch.
- A picture over 40 megapixels is refused before it reaches a canvas; a page is at most 2000 px a side.
- The export is a PNG of at most 12 MiB (`SEND_MAX`); a larger one is drawn again at 3/4 until it fits, with a note.
  On Android the bytes go to `hc_save_pasted` as one base64 string (`src/api.ts`), never Tauri's JSON number array.
- **Touch** (user 2026-12-08, the Frame: "i cant draw on a sketch on hubuchat on my frame"): presses, moves and
  releases go through `src/lib/sketchInput.ts`, pure. Mouse, pen and (on Chromium: Windows, Android) touch come as
  pointer events; WebKitGTK (Linux) sends a finger only as touch events, then one late mouse-type press and release
  where it lifted (WebKit r279944). So the sheet also listens to touch events (not passive, default cancelled) on the
  page and the crop edges; once a touch-type pointer was seen they are ignored (Chromium sends both, pointer first);
  while a touch is down every pointer event is ignored, and so is a mouse press within 600 ms and 12 px of the last
  touch. Drawing and editing tools take one contact at a time (a second finger starts no stroke and triggers no pinch);
  under Pan/Crop, a second touch finger cancels any uncommitted one-finger pan/crop and enters two-finger pinch-zoom,
  draining remaining contacts on lift so no stray pan occurs, while `.sk-page` keeps `touch-action: none` and cancels
  touch defaults: two fingers' to prevent page/WebView zoom, and every move's, because Android took the end of a stroke
  for a scroll still coasting and swallowed the next tap (no click on Attach for about 0.3 s, measured 2026-12-23). Pointer capture is asked for, never relied on (a throw is ignored).
  Pressure and `buttons` are never read.
- Drawing keeps one points array per stroke (sub-pixel points dropped, tenths kept) on a live canvas above the
  committed page; the page redraws only when it changes.

## Tests

- `node --test tools/sketch.test.ts`: the rules, crafted PNGs included (CI: build-linux).
- `node --test tools/sketch-input.test.ts`: which input makes a gesture, from each engine's exact sequences
  (WebKitGTK touch, Chromium touch, Pan/Crop two-finger pinch, pen, mouse; CI: build-linux). Nothing here runs WebKitGTK itself.
- `node --test tools/sketch-crop-pinch.test.mjs`: mounted headless tests of Pan/Crop two-finger pinch-zoom around
  midpoint, two-finger pan, zoom limits (`1×..6×`), preserved 1-finger crop/pan, unchanged Pen tool, page/WebView
  zoom protection, and the desktop wheel under Pan/Crop (about the cursor, not passive, untouched under Pen).
- `node --test tools/mobile-sketch-attach.test.mjs`: headless real-module lifecycle tests for mobile/desktop Sketch
  Attach (bounded `savePasted` and `toBlob` timeouts, late-completion isolation, rapid double-tap guard, per-request
  `SketchHost` isolation, Android `openSketch` `popstate` double-tap/fallback, Android vs desktop composer focus, and
  committing an active pin note on Attach).
- `node tools/proof-sketch-touch.mjs [repo]`: touch in the mounted sheet (Session 0 Electron): CDP touch (Chromium's
  pointers plus touch events) and WebKitGTK's sequence replayed as synthetic touch events plus the late mouse press.
- `node tools/proof-sketch-textsize.mjs [repo]`: Text size in the mounted sheet (Session 0 Electron, desktop and phone).
- `node tools/proof-sketch.mjs [repo]`: the mounted sheet in Session 0 Electron (desktop and phone widths, dark and
  light), including a crafted PNG that must open nothing and crash nothing.
- Rust: `media::tests::pasted_bytes_come_raw_or_as_a_json_array` (the base64 body).

## Not done

- No eraser and no pinch-zoom while drawing (other tools stay unchanged; pinch-zoom is available under Pan/Crop).
