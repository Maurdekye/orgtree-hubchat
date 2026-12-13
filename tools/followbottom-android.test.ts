// Android WebView can report a visual viewport resize before the window or the observer delivers the new box.
// Feed the actual DOM adapter a scrolling element with the WebView's frame and a separately controlled viewport.
// The content has no message nodes here. The shared vectors cover row anchoring and gesture sequences.
import test from "node:test";
import assert from "node:assert/strict";
import { attachFollow } from "../src/lib/followbottom.ts";

function webView() {
  const viewport = Object.assign(new EventTarget(), { height: 800 });
  const frames = new Map<number, () => void>();
  let next = 0, reads = 0;
  const win = Object.assign(new EventTarget(), {
    performance, devicePixelRatio: 2.625, visualViewport: viewport,
    requestAnimationFrame(fn: () => void) { frames.set(++next, fn); return next; },
    cancelAnimationFrame(id: number) { frames.delete(id); },
    getComputedStyle: () => ({ paddingBottom: "14px" }),
  });
  const doc = Object.assign(new EventTarget(), { defaultView: win });
  let height = 600, content = 1214, top = content - height;
  const writes: number[] = [];
  const el = Object.assign(new EventTarget(), {
    isConnected: true, dataset: {}, ownerDocument: doc,
    style: { getPropertyValue: () => "", setProperty() {}, removeProperty() {} },
    querySelectorAll: () => [],
    getBoundingClientRect: () => { reads++; return { top: 0, height }; },
  });
  Object.defineProperties(el, {
    scrollHeight: { get: () => Math.round(content) },
    clientHeight: { get: () => Math.round(height) },
    offsetHeight: { get: () => Math.round(height) },
    scrollTop: { get: () => top, set: (y: number) => { top = Math.min(content - height, y); writes.push(top); } },
  });
  const feed = attachFollow(el as unknown as HTMLElement);
  feed.open();
  return {
    feed, writes, reads: () => reads, gap: () => content - height - top,
    resize(visible: number) { viewport.height = visible; viewport.dispatchEvent(new Event("resize")); },
    layout(mediaGrowth = 0) { height = viewport.height - 200; content += mediaGrowth; top = Math.min(top, content - height); },
    frame() { for (const [id, fn] of [...frames]) { frames.delete(id); fn(); } },
    up() { top -= 1 / win.devicePixelRatio; },
  };
}

test("Android keyboard opens at the bottom and closes before the next message", () => {
  const v = webView();
  v.resize(520); v.layout(); v.frame();
  assert.equal(v.gap(), 0);
  v.resize(800); v.layout(); v.frame();
  assert.equal(v.gap(), 0);
  assert.equal(v.feed.state().mode, "following");
  assert.deepEqual(v.writes, [894]);
  v.feed.detach();
});

test("Android keyboard opens while media loads and two viewport signals precede layout", () => {
  const v = webView();
  v.resize(690); v.resize(520); v.layout(160); v.frame();
  assert.deepEqual(v.writes, [1054]);
  v.feed.changed(); // delayed ResizeObserver delivery must not write twice
  assert.equal(v.gap(), 0);
  assert.equal(v.writes.length, 1);
  v.feed.detach();
});

test("Android keyboard cannot pull back a one-device-pixel move before the resize frame", () => {
  const v = webView();
  v.resize(520); v.layout(); v.up(); v.frame();
  assert.equal(v.feed.state().mode, "reading");
  v.resize(800); v.layout(); v.frame();
  assert.deepEqual(v.writes, []);
  assert.equal(v.feed.state().mode, "reading");
  v.feed.detach();
});

test("Android changing threads cancels the old viewport callback and listener", () => {
  const v = webView();
  v.resize(520); v.layout(); v.feed.detach();
  const before = v.reads();
  v.frame(); v.resize(800); v.frame();
  assert.equal(v.reads(), before);
  assert.deepEqual(v.writes, []);
});
