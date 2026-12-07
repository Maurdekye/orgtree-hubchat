# Sketches

A sketch is a drawing sent as an ordinary PNG attachment: on a blank page, over a picture ("Sketch on it"), or a
sketch opened again ("Edit sketch"). No hub, protocol or storage change: older Hubchats, Orgtree and the Mail hub
see a picture. Itamar's fork brought it (his commits are kept with his authorship); Hubchat 1.7.0 takes it in with
the review's hardening (@doc:orgtree/sketch-fork-review) and the user's rulings of 2026-12-06 (docket
hubchat-take-in-itamar-s-sketch-sketch-on-it-fea; approved "keep Attach").

## What people do

- The paperclip folds out **Attach files** and **Sketch** (a blank page).
- A picture's menu (bubble right-click, Android long-press, the zoomed viewer, Contact info) and the viewer's caption
  offer **Sketch on it**, or **Edit sketch** on a sketch made in Hubchat: never both.
- Every picture attached in the message box and not sent yet has a pencil: Sketch on it (saving replaces it, Cancel
  keeps it), or Edit sketch for a sketch made there (saving swaps its pin lines in the text; typed words stay).
- Tools: pen, line, arrow, box, text, numbered pin, Pan/Crop. Six colours, three widths, Undo, Redo, Clear. Options
  show only where they apply: colour and width for pen/line/arrow/box, colour for text and pins, none for Pan/Crop.
- Pin notes and text are typed in place, WYSIWYG (user 2026-12-07): the page itself draws the words as they will be
  committed (Sketch.tsx `editStroke`), and the field lies exactly over them in the same font and size at the current
  zoom (`labelGeom` in lib/sketch.ts, the one rule for the painter, the hit test and the field), with no background,
  border or padding and its own text transparent: only its caret, selection and a faint dashed outline show. Enter
  moves nothing. Under 16 px the field types at 16 px scaled down (phone browsers zoom into smaller fields). Trailing
  spaces are dropped on commit, leading ones kept (dropping them would move the words). Proof:
  tools/proof-sketch-wysiwyg.mjs (typing vs committed pixels, 1x and 2x, desktop and phone).
- A placed pin drags with its note (Undo covers it), a tap edits its note (or a text), its × deletes it and the later pins renumber. Each pin's note becomes a line of the message: `1: make this bigger`.
- Pan/Crop: the handles grow or shrink the page (100..2000 px a side); dragging inside moves all content, the
  picture included.
- **Attach** puts the PNG in the message box (with the pins' lines and, for a picture from a message, a reply to it);
  the user sends as with any attachment. The sheet closes only once the box took it.

## Rules

- The model and validation are pure (`src/lib/sketch.ts`, `src/lib/pngmeta.ts`); the sheet is
  `src/components/Sketch.tsx`, mounted once at the layout root (`SketchHost`, beside `ImageViewer`); opening from a
  picture is `src/lib/sketchOpen.ts`.
- A sketch PNG carries its shapes in a `tEXt` chunk `hubchat-sketch`: `{ v: 1, w, h, over, strokes }` (ASCII JSON,
  non-ASCII as `\uXXXX`). `over`: drawn on a picture, whose pixels are not in it.
- **Received PNGs are untrusted.** Reading walks only the chunks before `IDAT` (at most 64), bounds-checks every
  length, verifies the CRC, compares the keyword byte by byte (never spread into `String.fromCharCode`), and caps the
  text at 512 KiB. `parseDoc` refuses the whole document when anything is out of bounds (sides 1..2000 integers,
  <= 1000 strokes and 100,000 points, palette colours only, widths 0.5..64, finite points near the page, labels
  <= 120, pin numbers 1..999) and returns a field-by-field copy.
- Only pins placed or edited in the sheet put their notes into the message. A received sketch's notes never do.
- Sketch on it / Edit sketch is decided from the scan made when the picture's preview loaded (`lib/images.ts` keeps
  the Blob beside its URL): no second fetch.
- A picture over 40 megapixels is refused before it reaches a canvas; a page is at most 2000 px a side.
- The export is a PNG of at most 12 MiB (`SEND_MAX`); a larger one is drawn again at 3/4 until it fits, with a note.
  On Android the bytes go to `hc_save_pasted` as one base64 string (`src/api.ts`), never Tauri's JSON number array.
- Drawing keeps one points array per stroke (sub-pixel points dropped, tenths kept) on a live canvas above the
  committed page; the page redraws only when it changes.

## Tests

- `node --test tools/sketch.test.ts`: the rules, crafted PNGs included (CI: build-linux).
- `node tools/proof-sketch.mjs [repo]`: the mounted sheet in Session 0 Electron (desktop and phone widths, dark and
  light), including a crafted PNG that must open nothing and crash nothing.
- Rust: `media::tests::pasted_bytes_come_raw_or_as_a_json_array` (the base64 body).

## Not done

- No eraser and no pinch-zoom while drawing (deferred by the user).
