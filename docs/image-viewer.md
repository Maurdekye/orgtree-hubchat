# The image viewer zooms the picture, never the app

User report 2026-10-31 15:03:04Z (md50218422de7, via the phone link): "hubchat
android bug: when i zoom in on an image and close the image, the app stays
zoomed in and i cant undo it without restarting the app".

## What you see

Tap an image in a chat to open it full size. In the viewer:

- **Pinch** with two fingers (Android) to zoom the picture, from fit up to 6x.
  The point between your fingers stays where it is.
- **Drag** with one finger to move a zoomed picture. At fit there is nothing to
  move, and the picture never leaves its box: an edge stops at the edge of the
  screen.
- **Double tap** (desktop: double click) toggles between fit and 2.5x at the
  point you tapped.
- **Desktop trackpad pinch or Ctrl + mouse wheel** zooms about the pointer.
- **Close** with the back arrow, the system back gesture, a tap outside the
  picture (desktop: Esc too). The end of a pinch or a drag is never read as that
  tap, so letting go does not close the viewer.

- **Right-click** (Android: long-press) the picture for its menu: Copy image and the picture's other actions
  (docs/copy-image.md). Dismissing that menu does not close the viewer.

Closing, however it happens, leaves the app at its normal size. Zooming in the
viewer moves only the picture.

## Why it broke

The viewer was a plain picture in an overlay. The Android WebView lets a page
be pinch-zoomed (the viewport meta sets no limit), so a pinch over the viewer
scaled the whole page, and nothing put it back on close.

## What changed

- The overlay takes the touches itself (`touch-action: none` in
  `src/styles/images.css`), so the WebView no longer scales the page under a
  gesture on the viewer.
- Pinch, pan, double tap and Ctrl + wheel are `src/components/pinchmath.ts`
  (pure functions) driven by pointer events in `AttImage.tsx`; the picture is
  moved with a CSS transform.
- The overlay does NOT capture the pointer: capture retargets the click that
  ends a tap to the overlay, so the picture's own double click never arrived
  and the tap closed the viewer (found by the integrator's emulated-desktop
  capture, 2026-10-31). The close icon and caption sit above a zoomed picture
  (`z-index: 2`), which otherwise paints over them.
- On opening and on closing, `resetPageZoom` pins the viewport meta to
  `minimum-scale=1, maximum-scale=1` for two animation frames and restores its
  original content, which returns the page to 1:1 even if something else scaled
  it. Nested resets (open, then close; React's double effect) restore the
  original once, at the end.

## Proof, and what it does not show

- `tools/pinchmath.test.ts`: the math and the reset (7 Node tests).
- `tools/proof-image-zoom.mjs` (24 checks): the mounted viewer in jsdom, mock core only:
  overlay claims the touches, a pinch zooms the picture and not the page, the
  end of a pinch does not close, opening and closing pin and restore the
  viewport meta. At the predecessor 3c19428 it passes 10 of 20 checks; with the
  fix, all of them. The integrator's mobile-emulation capture reproduces the base (page scale
  2.87 after close) and shows 1.0 at the tip.
- jsdom has no pinch-zoom of its own, so this does not show the real WebView.
  The Android-viewport check (emulated mobile with touch pinch, reading
  `window.visualViewport.scale` before, during and after) is the integrator's;
  no device run is claimed here.

Orgtree's own inline image viewer (`canvas/gallery.tsx`) has no touch handling
either; its desktop is driven by a mouse and the bug was not checked there.

## The bubble shows a small version

The web view keeps every picture it draws decoded in full: 32 MB for a 4K screenshot, however small it is on screen.
So a bubble shows a smaller drawing of a large picture (`src/lib/smallPicture.ts`), at least twice the bubble's size,
and more on a screen of a higher density. The viewer, Copy image and sketches use the original, of which only the
latest 8 are kept in the page; an older one is read from the app again.

- Never drawn small: GIFs and other animations (they would stop), and pictures under one megapixel.
- One picture at a time, the newest message's first.
- Measured with WebKitGTK 2.50 in a container (2026-12-26): a page with 30 pictures of 3840 x 2160, scrolled down and
  up, took 393 MB instead of 1319 MB, at its peak 465 instead of 1818. Turned photos, see-through parts and very wide
  pictures came out as the originals. The finished app has not been measured with it yet.
