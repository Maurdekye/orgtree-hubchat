import test from 'node:test'
import assert from 'node:assert/strict'
import { HOME, MAX_SCALE, MIN_SCALE, clampView, panView, pinchView, resetPageZoom, toggleZoom, wheelView, wheelZoom, type ZoomDoc } from '../src/components/pinchmath'

const IMG = { w: 300, h: 200 }

test('a pinch scales the picture about the fingers and keeps the point under them', () => {
  const v = pinchView(HOME, { x: -10, y: 0 }, { x: 10, y: 0 }, { x: -20, y: 0 }, { x: 20, y: 0 }, IMG)
  assert.equal(v.scale, 2)
  assert.equal(v.x, 0)
  const off = pinchView(HOME, { x: 40, y: 0 }, { x: 60, y: 0 }, { x: 30, y: 0 }, { x: 70, y: 0 }, IMG)
  assert.equal(off.scale, 2)
  assert.equal(off.x, 50 - (50 - 0) * 2, 'the point at x=50 stays at x=50')
})

test('the scale never leaves 1..MAX and a picture at 1 cannot be panned', () => {
  assert.equal(pinchView(HOME, { x: 0, y: 0 }, { x: 10, y: 0 }, { x: 0, y: 0 }, { x: 1000, y: 0 }, IMG).scale, MAX_SCALE)
  assert.equal(pinchView({ scale: 2, x: 0, y: 0 }, { x: 0, y: 0 }, { x: 100, y: 0 }, { x: 0, y: 0 }, { x: 1, y: 0 }, IMG).scale, 1)
  assert.deepEqual(panView(HOME, 50, 50, IMG), HOME)
})

test('a zoomed picture pans only until its edge meets the box', () => {
  const v = panView({ scale: 2, x: 0, y: 0 }, 999, -999, IMG)
  assert.deepEqual(v, { scale: 2, x: 150, y: -100 })
  assert.deepEqual(clampView({ scale: 1, x: 40, y: 40 }, IMG), HOME)
})

test('double tap toggles between fit and 2.5x, wheel zooms about the pointer', () => {
  assert.equal(toggleZoom(HOME, { x: 0, y: 0 }, IMG).scale, 2.5)
  assert.deepEqual(toggleZoom({ scale: 3, x: 10, y: 10 }, { x: 0, y: 0 }, IMG), HOME)
  assert.ok(wheelView(HOME, -300, { x: 0, y: 0 }, IMG).scale > 1)
  assert.equal(wheelView(HOME, 300, { x: 0, y: 0 }, IMG).scale, 1)
})

const fakeDoc = (content: string) => {
  const attrs = new Map([['content', content]])
  const frames: (() => void)[] = []
  const meta = { getAttribute: (n: string) => attrs.get(n) ?? null, setAttribute: (n: string, v: string) => { attrs.set(n, v) } }
  const doc: ZoomDoc = {
    querySelector: () => meta,
    defaultView: { requestAnimationFrame: (cb) => frames.push(cb), setTimeout: (cb) => frames.push(cb) },
  }
  return { doc, attrs, frames }
}

test('resetPageZoom pins the viewport scale to 1, then restores the original content', () => {
  const orig = 'width=device-width, initial-scale=1.0, viewport-fit=cover'
  const { doc, attrs, frames } = fakeDoc(orig)
  assert.equal(resetPageZoom(doc), true)
  assert.match(attrs.get('content')!, /minimum-scale=1, maximum-scale=1$/)
  assert.match(attrs.get('content')!, /initial-scale=1\.0/)
  while (frames.length) frames.shift()!()
  assert.equal(attrs.get('content'), orig, 'restored after two frames')
})

test('resetPageZoom without a viewport meta does nothing', () => {
  const doc: ZoomDoc = { querySelector: () => null, defaultView: null }
  assert.equal(resetPageZoom(doc), false)
})

test('a reset inside another restores the original content once, at the end', () => {
  const orig = 'width=device-width, initial-scale=1.0'
  const { doc, attrs, frames } = fakeDoc(orig)
  resetPageZoom(doc)
  resetPageZoom(doc)
  assert.match(attrs.get('content')!, /maximum-scale=1$/)
  let guard = 0
  while (frames.length && guard++ < 20) frames.shift()!()
  assert.equal(attrs.get('content'), orig, 'never left pinned, never saved as the pinned value')
})

// The sketch's Pan/Crop wheel (user 2026-12-19 m3bf69896f016): the mouse wheel and a trackpad pinch
// (ctrl+wheel) zoom about the cursor, with the image viewer's step (wheelView), in 1..6.
const near = (a: number, b: number, what: string) => assert.ok(Math.abs(a - b) < 1e-9, `${what}: ${a} vs ${b}`)
const under = (v: { scale: number; x: number; y: number }, at: { x: number; y: number }) => ({ x: (at.x - v.x) / v.scale, y: (at.y - v.y) / v.scale })

test("wheelZoom: wheel up zooms in, wheel down zooms out, one notch the image viewer's step", () => {
  const up = wheelZoom(HOME, { deltaY: -100, deltaMode: 0 }, { x: 0, y: 0 }, IMG)
  near(up.scale, Math.exp(1 / 3), 'one notch up')
  near(up.scale, wheelView(HOME, -100, { x: 0, y: 0 }, IMG).scale, 'the same step as the viewer')
  const down = wheelZoom(up, { deltaY: 100, deltaMode: 0 }, { x: 0, y: 0 }, IMG)
  near(down.scale, 1, 'one notch down undoes it')
})

test('wheelZoom keeps the image point under the cursor where it was', () => {
  const v = { scale: 2, x: 10, y: -6 }
  const at = { x: 50, y: 20 }
  const next = wheelZoom(v, { deltaY: -100, deltaMode: 0 }, at, IMG)
  assert.ok(next.scale > v.scale)
  near(under(next, at).x, under(v, at).x, 'x under the cursor')
  near(under(next, at).y, under(v, at).y, 'y under the cursor')
  const out = wheelZoom(next, { deltaY: 40, deltaMode: 0 }, at, IMG)
  assert.ok(out.scale < next.scale)
  near(under(out, at).x, under(v, at).x, 'x under the cursor, zooming out')
})

test('wheelZoom is clamped to the zoom range at both ends', () => {
  let v = HOME
  for (let i = 0; i < 40; i++) v = wheelZoom(v, { deltaY: -100, deltaMode: 0 }, { x: 30, y: 10 }, IMG)
  assert.equal(v.scale, MAX_SCALE)
  for (let i = 0; i < 40; i++) v = wheelZoom(v, { deltaY: 100, deltaMode: 0 }, { x: 30, y: 10 }, IMG)
  assert.equal(v.scale, MIN_SCALE)
  assert.ok(v.x === 0 && v.y === 0, 'all the way out is the whole page, centred')
})

test('wheelZoom: a wheel counted in lines steps as in pixels, a trackpad pinch takes its finer deltas', () => {
  const px = wheelZoom(HOME, { deltaY: -100, deltaMode: 0 }, { x: 0, y: 0 }, IMG)
  const lines = wheelZoom(HOME, { deltaY: -3, deltaMode: 1 }, { x: 0, y: 0 }, IMG)
  near(lines.scale, px.scale, 'three lines are one notch')
  const pinch = wheelZoom(HOME, { deltaY: -4, deltaMode: 0, ctrlKey: true }, { x: 0, y: 0 }, IMG)
  assert.ok(pinch.scale > 1 && pinch.scale < 1.05, `a small step: ${pinch.scale}`)
})
