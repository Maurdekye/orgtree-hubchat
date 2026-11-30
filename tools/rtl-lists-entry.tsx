// Synthetic real-layout regression for right-to-left Markdown blocks (docket
// hubchat-hebrew-rtl-text-overflows-the-user-s-own): list markers, nested and loose lists,
// task lists and blockquotes, in received and sent bubbles. The text is made up; no App/store
// startup, hub, media or native calls. Driven by tools/proof-rtl-bubble.mjs --suite lists.
import { createRoot } from "react-dom/client";
import { flushSync } from "react-dom";
import { MessageView } from "../src/components/MessageView";
import { PlatformCtx, type Platform } from "../src/components/ui";
import { type Message } from "../src/api";

const he = "זאת שורה לדוגמה בעברית שמספיק ארוכה כדי להישבר לכמה שורות בתוך הבועה";
const item = (n: number) => `פריט ${n}: ${he} עם המילים "Hubchat" ו-release notes, וקישור https://example.invalid/page-${n}`;
const ordered = "פסקה פותחת בעברית לפני הרשימה.\n\n" + [1, 2, 3, 4, 5].map(n => `${n}. ${item(n)}`).join("\n");
const unordered = [1, 2, 3].map(n => `- ${item(n)}`).join("\n");
const nested = `1. ${item(1)}\n   - ${item(2)}\n   - ${item(3)}\n2. ${item(4)}`;
const loose = [1, 2, 3].map(n => `${n}. ${item(n)}`).join("\n\n");
const tasks = `- [ ] ${item(1)}\n- [x] ${item(2)}`;
const quote = `> ${he} ${he}\n\nתשובה אחרי הציטוט.`;
const mixed = `1. ${item(1)}\n2. A Latin item in a Hebrew list, ending with a full stop.\n3. ${item(3)}`;
const neutral = [1, 2, 3].map(n => `${n}. (${n}2) 🙂 "${item(n)}"`).join("\n");
const rlm = [1, 2, 3].map(n => `${n}. \u200FItem ${n}: Latin words in a list marked right-to-left, long enough to wrap`).join("\n");
const lrm = [1, 2, 3].map(n => `${n}. \u200E${item(n)}`).join("\n");
// lists and a quote that open with a strong right-to-left mark or Hebrew punctuation before Latin
// words: the browser's own dir="auto" decides, so these must come out right-to-left
const ledList = (lead: string) => [1, 2].map(n => `${n}. ${lead}Item ${n}: Latin words after a right-to-left lead, long enough to wrap`).join("\n");
const rtlLeads = { alm: "\u061C", maqaf: "\u05BE ", gershayim: "\u05F4 ", paseq: "\u05C0 ", sofpasuq: "\u05C3 " };
const quoteRlm = `> \u200FA Latin quote marked right-to-left, long enough to wrap over two lines`;
const latin = "An opening paragraph.\n\n" + [1, 2, 3].map(n => `${n}. Item ${n}: a Latin line long enough to wrap over several lines inside the bubble`).join("\n") + "\n\n> A quoted Latin line.";

const noop = () => {};
const base: Message = {
  id: "", peer: "fixture.abcdef", outgoing: true, hub: null, body: "", kind: null, reply_to: null,
  created_at: "2026-11-30T12:00:00Z", sent_at: "2026-11-30T12:00:00Z", received_at: null,
  state: "delivered", fetched_at: null, delivered_at: "2026-11-30T12:00:01Z", read_at: null,
  error: null, seen: true, attachments: [],
};
const bodies = [
  { id: "ordered", body: ordered, dir: "rtl" },
  { id: "unordered", body: unordered, dir: "rtl" },
  { id: "nested", body: nested, dir: "rtl" },
  { id: "loose", body: loose, dir: "rtl" },
  { id: "tasks", body: tasks, dir: "rtl" },
  { id: "quote", body: quote, dir: "rtl" },
  { id: "mixed", body: mixed, dir: "rtl" },
  { id: "neutral", body: neutral, dir: "rtl" },
  { id: "rlm", body: rlm, dir: "rtl" },
  { id: "lrm", body: lrm, dir: "ltr" },
  ...Object.entries(rtlLeads).map(([id, lead]) => ({ id, body: ledList(lead), dir: "rtl" })),
  { id: "quote-rlm", body: quoteRlm, dir: "rtl" },
  { id: "latin", body: latin, dir: "ltr" },
];
export const cases = bodies.flatMap(b => [{ ...b, id: "received-" + b.id, outgoing: false }, { ...b, id: "sent-" + b.id, outgoing: true }]);

const root = createRoot(document.getElementById("root")!);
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
// An outside list marker sits just before its item's inline-start edge; it fits only when the
// space between that edge and the bubble's content edge on the same side holds it.
const MARKER_ROOM = 12;

async function run(platform: Platform, theme: string, width: number) {
  document.documentElement.className = "theme-" + theme;
  document.documentElement.dataset.platform = platform;
  const container = document.getElementById("root")!;
  container.style.width = width + "px";
  flushSync(() => root.render(<PlatformCtx.Provider value={platform}><div className="tl-inner">
    {cases.map(c => <MessageView key={c.id} m={{ ...base, ...c }} first peerName="Fixture" peerKind="person"
      hover={false} onReply={noop} onInfo={noop} onDelete={noop} onJump={noop} onOpenAddr={noop} />)}
  </div></PlatformCtx.Provider>));
  await frames();
  return cases.map(c => {
    const row = document.getElementById("m-" + c.id)!, bubble = row.querySelector<HTMLElement>(".bubble")!;
    const text = bubble.querySelector<HTMLElement>(".mtext, .mbody")!;
    const br = bubble.getBoundingClientRect(), bs = getComputedStyle(bubble);
    const inner = { left: br.left + parseFloat(bs.paddingLeft), right: br.right - parseFloat(bs.paddingRight) };
    const lis = Array.from(text.querySelectorAll<HTMLElement>("li"));
    const marked = lis.filter(li => getComputedStyle(li).listStyleType !== "none");
    const room = marked.map(li => {
      const r = li.getBoundingClientRect(), rtl = getComputedStyle(li).direction === "rtl";
      return rtl ? inner.right - r.right : r.left - inner.left;
    });
    const tickBoxes = Array.from(text.querySelectorAll<HTMLElement>(".md-task")).map(t => t.getBoundingClientRect());
    const quotes = Array.from(text.querySelectorAll<HTMLElement>("blockquote")).map(q => getComputedStyle(q));
    const lists = Array.from(text.querySelectorAll<HTMLElement>("ol, ul"));
    const tr = textRects(text);
    return { id: c.id, platform, theme, width,
      listDirections: lists.map(l => getComputedStyle(l).direction), itemDirections: lis.map(li => getComputedStyle(li).direction),
      markerRoom: room.map(n => Math.round(n * 10) / 10),
      bubble: { scrollWidth: bubble.scrollWidth, clientWidth: bubble.clientWidth },
      checks: {
        "nonzero real layout": text.clientWidth > 0 && bubble.clientWidth > 0,
        "bubble has no horizontal overflow": bubble.scrollWidth <= bubble.clientWidth,
        "text stays inside bubble edges": tr.every(r => r.left >= br.left - .5 && r.right <= br.right + .5),
        "every list marker has room inside the bubble": room.every(n => n >= MARKER_ROOM),
        "each item runs in its list's direction": lis.every(li => getComputedStyle(li).direction === getComputedStyle(li.parentElement!).direction),
        "lists take the text's direction": lists.length === 0 || getComputedStyle(lists[0]).direction === c.dir,
        "task boxes stay inside the bubble": tickBoxes.every(r => r.left >= inner.left - .5 && r.right <= inner.right + .5),
        "blockquotes take the text's direction": quotes.every(q => q.direction === c.dir),
        "blockquote rule on the reading side": quotes.every(q => (q.direction === "rtl" ? parseFloat(q.borderRightWidth) > 0 && parseFloat(q.borderLeftWidth) === 0 : parseFloat(q.borderLeftWidth) > 0 && parseFloat(q.borderRightWidth) === 0)),
        "bubble stays on its conversation side": c.outgoing === false ? Math.abs(br.left - row.getBoundingClientRect().left) < 1 : Math.abs(br.right - row.getBoundingClientRect().right) < 1,
      },
    };
  });
}
Object.assign(window, { rtlFixture: { run } });
