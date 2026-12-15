# Follow-bottom: how the chat follows its newest message

One behaviour for every feed that follows its newest item, in Hubchat and in Orgtree (user 2026-12-08
mc05cd7d8a475: one solution "that fixes this problem once and for all", and "make sure those fixes dont make it too
sticky"; design approved with all five decisions, user 2026-12-08 mf364dac5fa5f). The design is the consensus of a
three-member committee; its text is in the Orgtree docket, ticket
`feed-scroll-committee-one-unified-follow-bottom-b`.

In Hubchat it drives the conversation's timeline on desktop, Android and Web (`src/components/Conversation.tsx`).

## The rules

There are two modes.

- **Following.** The newest message stays in view: when rows arrive, grow or shrink, or the timeline changes height,
  the view goes to the end.
- **Reading.** The view never moves toward the newest by itself. The only thing written is what keeps the row the
  reader is on where it was (a picture loading above them, an older page arriving, rows changing height).

**A scroll up lets go at once, at any size.**

- A wheel step or a key toward older messages, the moment it is received (when the view can move up).
- A finger or a pressed mouse button: the first pixel the view moves up under it. A finger also once it has dragged
  8 px toward older messages, before the view reports anything.
- An upward move nobody asked for (find in page, autoscroll, an accessibility tool), unless it is proven to be the
  browser's own doing: the view clamped after content shrank, a rebound from an elastic overscroll, or a zoom.

**Following comes back only through the reader.**

- Moving down to the end. "The end" is inside the blank padding under the last message (`tailFor`: the bottom
  padding plus 2 px, never under 8 or over 32; 20 px on desktop, 16 px on Android). A move that went up first in the
  same gesture has to reach the very end (2 px).
- A wheel step, a key or an 8 px drag toward newer messages at the very end, where nothing can move.
- An explicit action: the jump control, End, sending a message, opening the chat.

Coming back writes nothing by itself: the next change of the content goes to the end. Position alone, content
shrinking, a timer or a resize never bring following back.

**The end is where the view rests**, not where its whole-number sizes put it. At a fractional scale or zoom an
engine rounds `scrollTop`, `scrollHeight` and `clientHeight` each on its own, and the view rests up to 1 px past
`scrollHeight - clientHeight` (Chromium at scale 1.5: 0.67 px; WebKitGTK at page zoom 1.25: exactly 1 px, for some
content heights). A move up from that rest is a move like any other, also when it ends on the whole-number end or
still past it. The module knows the rest from its own write to the end (the engine stops it there), or from finding
the view standing still there when a finger or a mouse button comes down. Everything from the rest on counts as
the end, so an elastic overscroll and its way back are no moves. One case is left: for a second after the reader's
own return to the end, before anything was written, the rest is not known, and a finger's first pixel up from it
is not seen; the second is.

**The engine's own end.** The thread that scrolls for a finger or a wheel rounds the end by itself. Where the feed's
box is a fraction of a pixel tall, that end is up to 1 px short of the whole-number end a write reaches (Chromium,
measured at scale 1). A reader at the end who pushes on toward newer content is taken there: the view moves up 1 px
under their finger or their wheel, by nobody's wish. That is no move up of the reader's, and only that: the view was
at the end, it rose by no more than 1 px, and the scrolling in force points toward newer content (a finger that has
dragged 8 px that way and is still moving that way, or a wheel, a key or a lifted finger's momentum within its
second, with no mouse button down). Under a finger that rests, has turned back or has travelled less, under a
press, with no input, or by 2 px, the first pixel up releases as everywhere else. A finger that has turned toward
newer content also no longer counts against the browser's clamp for a move up it made earlier in the same touch.

**A finger or a pressed button holds every write**, so nothing moves under a thumb. A tap, also one whose finger
drifts a few pixels without scrolling anything, leaves following on; what waited is written 300 ms after the finger
lifts (at once after a clean tap). A contact whose end never arrives (a lost touch end) is given up after 10 s into
Reading, never into a write under a resting finger; a later sign that it did end (the touch's own end, a touch
pointer's release, a later touch that no longer lists it) puts the earlier mode back if nothing moved since.

**A jump the reader asked for holds its message**, also when it is the last one: a reply's quote, Contact info's
"Show in chat". It ends when the reader scrolls, sends or presses the jump control. **Opening** a chat is not a
jump: it opens where a refresh left it, else on the "new messages" line, else on its waiting question or the message
just forwarded into it, else at the newest, and it follows when that leaves the end in view.

**Tab and Shift+Tab through the messages** are the reader's own scrolling with the keys: a step up reads there, a
step back down to the newest message follows again.

**The jump control** shows while the reader reads and either the end is further away than the blank padding or
something new is below (it counts the new messages), and during a jump's hold. A chat that fits its view never
shows it. (Before: only more than 300 px from the end.)

## The module

- `src/lib/followbottom.ts`: the rules as a core with no DOM (`createFollow(port)`), the player of the shared
  vectors (`runVector`), and the DOM side (`attachFollow`).
- `src/lib/usefollowbottom.ts`: the React hook.

**Both files, and `tools/followbottom.vectors.json`, are the same byte for byte in Orgtree**
(`apps/desktop/renderer/src/lib/`). `tools/followbottom.test.ts` pins their SHA-256 (line endings aside). Change them
in both repositories or in neither, update the three pins in both, and raise `FOLLOW_SPEC` when the behaviour
changes.

A surface uses it like this:

```tsx
const feed = useFollowBottom({ identity: peer, rows: ".tl-inner > [id^='m-']" });
<div ref={feed.scroller}><div ref={feed.content}>rows</div></div>
useLayoutEffect(() => { first ? feed.open({ mark }) : feed.changed({ arrived }); }, [rows]);
<button hidden={!feed.showJump} onClick={() => feed.follow()} />
```

- **The module alone writes the scroller's `scrollTop`.** A jump is `feed.reveal(id)`, the first placement
  `feed.open(...)`, "to the newest" `feed.follow()`, a keyboard step to a row `feed.step(id)`. Never call
  `scrollIntoView` on a row of the timeline or set its `scrollTop`: the module takes a move it did not make for the
  reader's, and lets go. `feed.reveal(id, { block: "start", offset })` puts the row's top edge `offset` px under the
  feed's (under an overlay; a negative offset shows a part further down a tall row).
- `feed.rev()` changes whenever the reader scrolls or acts, in either mode (and with every call that moves the
  view). "Only if the reader did nothing since" is `feed.follow(rev)` for a send's echo, or `feed.rev() !== then`
  for anything else a surface wants to drop once the reader has moved.
- Give it the content wrapper (`feed.content`): its exact height is how the module tells the browser clamping the
  view after content shrank by a fraction of a pixel from the reader moving up. A feed without one keeps the
  whole-number end, and a move that stays past that end is not seen there.
- Call `feed.changed()` in a layout effect after every commit that can change the rows' heights (the typing row is
  one of them). A `ResizeObserver` on the scroller and on the content wrapper covers what React does not commit
  (a picture decoding, fonts). The surface's word is enough: at every `changed()` a reader's row is looked at
  again, also when the feed is no taller or shorter than it was (a row dropped above them for one added below, two
  rows changing size against each other). Only the surface can say so; no size shows it.
- The browser's own scroll anchoring is turned off on the scroller (`overflow-anchor: none`); the module keeps the
  reader's row itself, the same on every engine.
  It does so when the surface calls `changed()` and, for what no commit of the surface announces (a picture's box,
  late text in a row), in the frame's own observers, before that frame is painted. So the reader's row is in its
  place in every painted frame, but a script that reads positions between such a change and the frame's observers
  can find it out of place (the long-chat bench: 163 px low, then 402 px high, each for less than a frame). A test
  reads the row's place where a frame's layout is final: in a `ResizeObserver` on the content wrapper made after
  the module's own, as `tools/long-chat-entry.tsx` does.
- `feed.canTrim()`: old rows are dropped only while following with nothing held (`TRIM_AT`, docs/long-chat.md).

Two fixes outside the module came with it: a picture's placeholder keeps its 150 px until the picture itself has
loaded (`AttImage.tsx`; it used to collapse to 0 px in between), and the places a chat opens at (a waiting question,
a forward, a chat link) are open placements, not jumps (`showMessage.open` in `Desktop.tsx` and `Android.tsx`).

### Keyboard and touch (revision 4, 2026-12-13)

Android sizes the WebView for the keyboard. A visual viewport resize can arrive before layout, so the adapter
checks the feed's own dimensions on the next frame, at most once per frame. It leaves the insets to the host.
The window and size observers still work independently. Detaching the feed cancels its pending viewport check.

On Android the navigation bar can give back space before the keyboard takes it away. On one
phone the WebView lost about 372 CSS pixels. By the first resize notification, the scroll
position had already moved up 25 pixels. We reproduced this by removing 25 pixels of bottom
padding before shrinking the window. The browser clamped the position to fit the intermediate
view. With only the final height to compare against, that looked like a reader scrolling up.

### Composer resizing (2026-12-15)

Each edit of a multiline draft briefly sets the text box to one line to measure its contents.
On desktop this could move the transcript up even when typing a single character without
adding a line. A draft growing while an attachment preview loads can have the same effect.

In both layouts, including their Web versions, let `.tl-wrap` follow the available space.
Size the timeline to the wrapper's observed height before paint. Check for reader movement
just before resizing and let the feed measure again immediately afterwards. This way the feed
sees each change in its scrolling area together with any movement the browser made to fit it.
Opening the keyboard or editing a draft never requests a jump to the newest message.

A resize or arrival under a finger may still need a scroll when the finger lifts. The next frame checks for
movement first, even if no final scroll event arrives. A new touch starts its own direction history. A reversal
within one drag still needs to reach the very end. Once it does, lifting toward the newest message lets the
browser clamp the view as the keyboard closes. The last position of a fling is read at `scrollend` before
clearing its direction. None of these checks widens the thresholds for releasing or resuming following.

## The scroll log

Settings › Developer › **Copy scroll log** copies the last 200 lines of what every feed saw and decided
(`scrollReport()`), with the window's scale, size and engine. It holds numbers and fixed words only: no message
text, no names, no addresses, no identifiers of rows or chats (`tools/followbottom.test.ts` and the mounted proof
check that). A line is `{ t, f, e, m, y, x, c, r, n, k }`: time in ms, the feed (a counter), the event (`in` an
input, `see` a look that found a move or a layout change, `release`, `follow`, `write`, ...), the mode (`F` or `R`),
scrollTop, the furthest scrollTop, the view's height, the input count, a fixed word or number, and how many like it
in a row it stands for. A failure on a device becomes a test by turning its log into a vector.

## Tests

- `node --test tools/followbottom.test.ts`: 127 shared vectors, each with fractional and with whole-pixel positions
  (a few only with a fractional layout), and the complete series of writes of each. Never-sticky vectors may write
  only to keep the reader's row. 58 planted faults in the module were each caught by a named vector (2026-12-09).
- `node --test tools/followbottom-android.test.ts` simulates viewport events arriving before layout, including
  keyboard opening, closing, media growth, a one-device-pixel move away and detaching the timeline.
- The mounted `android-keyboard` step exercises a single shrink, either order of keyboard and
  navigation changes, and a split across frames (`tools/keyboard-insets.ts`). It forces layout
  between changes so a browser can clamp the scroll position before the first event. It also
  checks a quick return swipe and a finger holding the view through the resize. On a phone,
  check the real keyboard opening, closing and reopening, then repeat after scrolling up.
- `tools/proof-follow-bottom.mjs`: the real App in offscreen Electron (Session 0, muted, no network), desktop
  1280x800 and Android 412x800, at device scale 1, 1.25, 1.5 and 2.625. It ends with real input sent through the
  debugger protocol: the browser's own wheel scrolling, and its own touch scrolling (a drag up, the smallest move a
  finger can make, drags back down, a drifting tap, a clean tap, a push on toward newer messages at the very end).
  `HUBCHAT_PROOF_PHASE=red` expects exactly the failures of the source before the module.
- `tools/follow-bottom-webkitgtk.py`: the same fixture in a real WebKitGTK web view, desktop and Android layout at
  page zoom 1, 1.25 and 1.5 (the advisory job `follow-bottom-webkitgtk` of `.github/workflows/build-linux.yml`; it
  runs anywhere with `xvfb-run`, GTK 3 and WebKit2 4.1, on pages built by `tools/follow-bottom-page.mjs`).
  `FOLLOW_LAYOUTS`, `FOLLOW_ZOOMS` and `FOLLOW_STEPS` narrow a local run. Its input is script-made events: real
  touches, kinetic scrolling and the overlay scrollbar under a finger belong to the check on the device.
- The fixture measures what the engine itself does before it judges the feed: how far a script-made wheel event
  moves a plain scroller (`engine.wheel`), where the view rests against its whole-number end (`rest`), and how far
  a move it asked for really went (`by`). Each result carries those numbers.
- `tools/proof-open-bottom.mjs`, `tools/proof-send-scroll.mjs`, `tools/proof-long-chat.mjs`: the earlier scroll
  proofs. Their synthetic wheel now carries its direction, as a real wheel does: a move down with no input behind
  it no longer follows again. (At `a7185a1` the first and the third no longer started: their pages named no
  charset, and the bench's stub lacked `threads`. Both are repaired.)

Measured on 2026-12-09 (Electron 44, offscreen):

- Before the module (`a7185a1`), both layouts failed: a return that stops a pixel or two short of the end, or 12 px
  short inside the blank padding; a chat that fits opened with an unread message, once it overflows; a chat opened
  on its waiting question; sending after a jump to a quote; the picture placeholder (150, 0, then 320 px); a move
  up with no input, pulled back; the jump control missing after a small nudge up. Desktop also did not follow
  again after Tab back down past the newest message; Android let a held jump slip 4 px.
- It already passed, and still passes: every small move up staying put through arrivals (wheel, 1 px and 3 px
  touch moves, a slow drag, a scrollbar drag), the real wheel and the real finger, and the reader's row under a
  late picture and an older page.
- The end written 1,000 times with no input and no layout change never changed the position, at any of the four
  scales. So no allowance for drift exists: an upward move with no input lets go at 0 px.
- Chromium sends a touch pointer's `pointercancel` when panning starts and the `touchend` when the finger lifts;
  only the latter (or a touch pointer's `pointerup`) counts as a lift.
- At a fractional scale the view rests up to 1 px past the end that `scrollHeight - clientHeight` gives (whole
  numbers over a fractional layout): 0.4 px at scale 1.25, 0.67 px at 1.5, 0.33 px at 2.625 in the fixture's
  chats. Only more than 1 px counts as an overscroll.

Measured on 2026-12-09 in WebKitGTK 2.50.4 (GTK 3, the engine of Hubchat on Linux and on the Frame; the hosted
advisory job and the same runner in a local container gave the same numbers):

- The first run of the job failed 7 of 78 checks. Six were the fixture's: WebKit scrolls an element when a script
  sends it a wheel event (smoothly, over about a dozen frames: 100 px at zoom 1, 80 px at 1.25, 67 px at 1.5),
  Chromium does not, and the step took the view's own move for the feed's. The step now measures that move on a
  plain scroller and expects exactly it.
- The seventh was the module's (spec 1). Under page zoom WebKit reports whole-pixel positions and rounds the three
  numbers each on its own: for some content heights the view rests exactly 1 px past `scrollHeight - clientHeight`
  (Android layout at zoom 1.25), for others 1 px short of it (desktop layout at 1.25 and 1.5). The module took the
  whole-number end for the end, so a finger's 1 px up from a rest past it went unseen and the next message pulled
  the view back. Chromium at scale 1.5 showed the same for a move of 0.67 px. Spec 2 (the rest, above) fixes it:
  84 of 84 checks pass in WebKitGTK at all three zooms, and the fixture's step `past-the-end` looks for such a rest
  at every scale and zoom.
- Setting `scrollTop` to one less than it reads always moved the view 1 px at every zoom tried.

Not measured: real touches, kinetic scrolling and the overlay scrollbar in WebKitGTK (the device), and Safari, whose
elastic overscroll moves `scrollTop` past the end. The module decides from what the engine reports, and the vectors
fix what it decides for given facts; a failure on a device is copied out as a scroll log.

## Spec 3 (2026-12-09)

Three changes that Orgtree's desk transcript needed, none of which changes what Hubchat's conversation does:

- The reader's row is looked at again at every `changed()`, also when no size changed. Before, rows that moved
  above a reader while the feed stayed exactly as tall were not seen (found in Orgtree's chats panel, whose drawn
  window drops a row above for each one added below).
- `reveal` takes `block: "start"` with an `offset`.
- A move of the reader's while reading (a scrollbar drag) changes `rev()` too. Before, only inputs and the moves
  that changed the mode did, so a `follow(rev)` deferred from before such a drag would still have acted.

And one fault that every feed had, found by Orgtree's mounted proof (real Chromium 152, real touch through the
debugger protocol, scale 1): **the engine's own end**, above. Orgtree's chats panel sits in a centred window, so its
feed's box was 596.3125 px tall at y 117.6875. A write put the view at 3235 (`scrollHeight - clientHeight`); a
finger dragging on toward newer messages there, or one wheel notch, left it at 3234. Spec 2 read that as the
reader's move up: following stopped 1 px from the end, the jump control stayed hidden (nothing new, and inside the
blank padding), and the next message was not followed. The wheel got away with it: the engine had moved the view
before the wheel event was seen, so the same event stopped following and started it again (a push at the end). A
finger did not. Pressing the scrollbar's thumb on down moved nothing. In a feed whose box is a whole number of
pixels tall (Orgtree's desk transcript, helper transcript and files feed in the same run) the view did not move.
The source before the module followed again by position, so it never showed this.

`tools/proof-follow-bottom.mjs` now pushes on at the end with a real finger at every scale and with one real wheel
notch at scale 1 ("pushing on toward newer messages at the very end leaves the chat following").

## What it replaced

Hubchat 1.4.1 to 1.7.2 kept `pinned`, `lastTop`, `touching`, `gestureUntil` and `jumpHold` in the conversation, with
three writers (a layout effect, a `ResizeObserver`, the jump button) and a position rule outside gestures (pinned
again under 80 px). docs/long-chat.md has that history. All of it is gone; the rules above are the only ones.
