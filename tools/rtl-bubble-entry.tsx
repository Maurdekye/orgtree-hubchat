// Synthetic real-layout regression. No App/store startup, hub, media or native calls.
import { createRoot } from "react-dom/client";
import { flushSync } from "react-dom";
import { MessageView } from "../src/components/MessageView";
import { PlatformCtx, type Platform } from "../src/components/ui";
import { type Message } from "../src/api";

const hebrew = "שלום לכולם זאת הודעה בעברית עם כמה שורות כדי לבדוק שהמילים נשארות בתוך הבועה ואפשר לקרוא את כל ההודעה בלי חיתוך";
const multi = hebrew + "\n" + hebrew + "\n" + "שורה אחרונה עם עוד מילים בעברית";
const noop = () => {};
const base: Message = {
  id: "", peer: "fixture.abcdef", outgoing: true, hub: null, body: "", kind: null, reply_to: null,
  created_at: "2026-11-02T12:00:00Z", sent_at: "2026-11-02T12:00:00Z", received_at: null,
  state: "delivered", fetched_at: null, delivered_at: "2026-11-02T12:00:01Z", read_at: null,
  error: null, seen: true, attachments: [],
};
const cases = [
  { id: "sent-hebrew", body: multi, dir: "rtl" },
  { id: "received-hebrew", body: multi, dir: "rtl", outgoing: false },
  { id: "sent-latin", body: "Hello everyone, this message has several lines to check the bubble.\nAnother line with ordinary Latin text.\nThe last line stays readable.", dir: "ltr" },
  { id: "sent-mixed", body: hebrew + "\nבדיקה 12345 hello world 67890 " + hebrew, dir: "rtl" },
  { id: "sent-url", body: "קישור לבדיקה https://example.invalid/" + "0123456789".repeat(25), dir: "rtl" },
  { id: "received-url", body: "קישור לבדיקה https://example.invalid/" + "0123456789".repeat(25), dir: "rtl", outgoing: false },
  { id: "sent-paragraphs", body: hebrew + "\nשורה שניה\n\n" + hebrew + " 🙂 🚀 סוף", dir: "rtl" },
  { id: "sent-quote", body: multi, dir: "rtl", reply_to: "quoted" },
  { id: "sent-long", body: (hebrew + "\n\n").repeat(30), dir: "rtl" },
  { id: "sent-own-translation", body: multi, dir: "rtl", translation: { lang: "en", status: "translated" as const, body: "MUST NOT SHOW" } },
];
const root = createRoot(document.getElementById("root")!);
const rect = (e: Element) => { const r = e.getBoundingClientRect(); return { x: r.x, y: r.y, width: r.width, height: r.height }; };
const frames = () => new Promise<void>(resolve => requestAnimationFrame(() => requestAnimationFrame(() => resolve())));
const textRects = (e: HTMLElement) => {
  const walker = document.createTreeWalker(e, NodeFilter.SHOW_TEXT), rs: DOMRect[] = [];
  for (let n = walker.nextNode(); n; n = walker.nextNode()) {
    if (n.parentElement?.closest(".meta")) continue;
    const range = document.createRange(); range.selectNodeContents(n);
    rs.push(...Array.from(range.getClientRects()));
  }
  return rs.filter(r => r.width > 0 && r.height > 0);
};
async function run(platform: Platform, theme: string, width: number) {
  document.documentElement.className = "theme-" + theme;
  document.documentElement.dataset.platform = platform;
  const container = document.getElementById("root")!;
  container.style.width = width + "px";
  flushSync(() => root.render(<PlatformCtx.Provider value={platform}><div className="tl-inner">
    {cases.map(c => <MessageView key={c.id} m={{ ...base, ...c }} first peerName="Fixture" peerKind="person" quoted={{ ...base, id: "quoted", outgoing: false, body: hebrew }}
      hover={false} onReply={noop} onInfo={noop} onDelete={noop} onJump={noop} onOpenAddr={noop} />)}
  </div></PlatformCtx.Provider>));
  await frames();
  return cases.map(c => {
    const row = document.getElementById("m-" + c.id)!, bubble = row.querySelector<HTMLElement>(".bubble")!;
    const text = bubble.querySelector<HTMLElement>(".mtext, .mbody")!, meta = bubble.querySelector<HTMLElement>(".meta")!;
    const tr = textRects(text), br = bubble.getBoundingClientRect(), mr = meta.getBoundingClientRect();
    const overlap = tr.some(r => r.left < mr.right - .5 && r.right > mr.left + .5 && r.top < mr.bottom - .5 && r.bottom > mr.top + .5);
    return { id: c.id, platform, theme, width, direction: getComputedStyle(text).direction,
      bubble: { ...rect(bubble), scrollWidth: bubble.scrollWidth, clientWidth: bubble.clientWidth },
      text: { ...rect(text), scrollWidth: text.scrollWidth, clientWidth: text.clientWidth },
      meta: rect(meta), color: getComputedStyle(bubble).color, background: getComputedStyle(bubble).backgroundColor,
      maxWidth: getComputedStyle(bubble).maxWidth,
      checks: {
        "nonzero real layout": text.clientWidth > 0 && bubble.clientWidth > 0,
        "text has no horizontal overflow": text.scrollWidth <= text.clientWidth,
        "bubble has no horizontal overflow": bubble.scrollWidth <= bubble.clientWidth,
        "resolved first-strong direction": getComputedStyle(text).direction === c.dir,
        "text stays inside bubble edges": tr.every(r => r.left >= br.left - .5 && r.right <= br.right + .5),
        "metadata does not overlap text": !overlap,
        "bubble stays on its conversation side": c.outgoing === false ? Math.abs(br.left - row.getBoundingClientRect().left) < 1 : Math.abs(br.right - row.getBoundingClientRect().right) < 1,
        "own translation stays hidden": !bubble.textContent?.includes("MUST NOT SHOW"),
        "explicit breaks remain": !c.body.includes("\n") || text.querySelectorAll("br").length > 0,
        "paragraphs remain": !c.body.includes("\n\n") || text.querySelectorAll("p").length > 1,
        "quote retains own direction": !c.reply_to || getComputedStyle(bubble.querySelector(".q-txt")!).direction === "rtl",
      },
    };
  });
}
Object.assign(window, { rtlFixture: { run } });
