// A real Android WebView lost 371.69 CSS px to the keyboard and removed 25 px of navigation
// padding. Layout had already clamped the feed by 25 px when the first resize callback saw
// the final, smaller box. Force each layout but allow the notifications to arrive together.
// Keep this independent of the fixture so it can also run on a mounted Android conversation.
export async function keyboardInsets(el: HTMLElement) {
  const screen = el.closest<HTMLElement>(".screen")!;
  const jump = el.parentElement!.querySelector<HTMLButtonElement>(".jump")!;
  const { bottom, paddingBottom } = screen.style;
  const paint = async () => {
    for (let i = 0; i < 4; i++) await new Promise<void>(resolve => requestAnimationFrame(() => resolve()));
  };
  const layout = (keyboard: number, nav: number) => {
    screen.style.paddingBottom = nav + "px";
    screen.style.bottom = keyboard + "px";
    return el.parentElement!.getBoundingClientRect().height;
  };
  const results = [];
  try {
    const full = layout(0, 25);
    const ime = Math.min(371.69, full - 80);
    for (const order of ["single shrink", "keyboard first", "navigation first", "split insets"]) {
      layout(0, 25);
      await paint();
      jump.click();
      await paint();
      const start = el.scrollHeight - el.clientHeight - el.scrollTop;
      const nav = order === "single shrink" ? 25 : 0;
      if (order === "navigation first") layout(0, 0);
      if (order === "keyboard first") layout(ime, 25);
      if (order === "split insets") {
        layout(0, 10);
        layout(ime / 2, 10);
        await paint();
        layout(ime / 2, 0);
      }
      const expected = layout(ime, nav);
      window.dispatchEvent(new Event("resize"));
      await paint();
      const gap = () => el.scrollHeight - el.clientHeight - el.scrollTop;
      const follows = () => el.dataset.follow === "following" && Math.abs(gap()) <= 2;
      const height = el.getBoundingClientRect().height;
      const opened = gap(), pinned = follows();
      // The WebView can grow again before its navigation padding returns.
      layout(0, nav);
      layout(0, 25);
      window.dispatchEvent(new Event("resize"));
      await paint();
      const ok = ime > 25 && Math.abs(start) <= 2 && Math.abs(full - height - (ime + nav - 25)) <= 2 &&
        Math.abs(height - expected) <= 1 && pinned && follows() && Math.abs(el.getBoundingClientRect().height - full) <= 1;
      results.push({ order, ok, start, full, height, opened, closed: gap() });
    }
  } finally {
    screen.style.paddingBottom = paddingBottom;
    screen.style.bottom = bottom;
    await paint();
    jump.click();
    await paint();
  }
  return results;
}
