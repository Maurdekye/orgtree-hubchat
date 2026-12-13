// Mounted App, synthetic API only: attachment card metadata wrapping and fit at narrow and normal widths
// (desktop 1028x760 with Contact info open + after fullscreen Escape, 1080x760 with Contact info,
// 1180x760 with Contact info, 1280x800 wide, and Android 390x800). Driven by tools/proof-att-meta-wrap.mjs.
import { createRoot } from "react-dom/client";
import App from "../src/App";
import { api, type Attachment, type Contact, type HubStatus, type Message } from "../src/api";
import { mockApi } from "../src/lib/mock";

type Check = { name: string; ok: boolean; detail?: unknown };
type Box = { x: number; y: number; width: number; height: number; left: number; right: number; top: number; bottom: number };
type CardMetrics = {
  att: string;
  bubble: Box | null;
  media: Box | null;
  file: Box | null;
  ic: Box | null;
  t: Box | null;
  n: Box | null;
  s: Box | null;
  dl: Box | null;
  actions: Box | null;
  timeline: Box | null;
  sText: string;
  sTitle: string | null;
  sLineHeight: number;
  sLineCount: number;
  sLineWidths: number[];
  sScrollWidth: number;
  sClientWidth: number;
  sWhiteSpace: string;
  sOverflowWrap: string;
};

declare global {
  interface Window {
    attMetaFixture?: {
      platform: string;
      infoOpen: boolean;
      measure: (phase: string) => { checks: Check[]; cards: CardMetrics[] };
      videoFirstFrame: () => Promise<boolean>;
    };
    attMetaError?: string;
  }
}

const sleep = (ms: number) => new Promise<void>((r) => setTimeout(r, ms));
const until = async (f: () => boolean, ms: number) => {
  const t = performance.now();
  while (performance.now() - t < ms) {
    if (f()) return true;
    await sleep(25);
  }
  return f();
};
const round = (n: number) => Math.round(n * 10) / 10;
const box = (e: Element | null | undefined): Box | null => {
  if (!e) return null;
  const r = e.getBoundingClientRect();
  return { x: round(r.x), y: round(r.y), width: round(r.width), height: round(r.height), left: round(r.left), right: round(r.right), top: round(r.top), bottom: round(r.bottom) };
};

const HUB = "wss://hub-a.invalid";
const ME = "media.397704";
const PAT = "testpeer.0fc046";

async function run() {
  const denyClip = () => Promise.reject(new DOMException("blocked by renderer proof", "NotAllowedError"));
  for (const k of ["read", "readText", "write", "writeText"]) {
    try { Object.defineProperty(navigator.clipboard, k, { value: denyClip, configurable: true }); } catch {}
  }
  const params = new URLSearchParams(location.search);
  const platform = params.get("platform") === "android" ? "android" : "desktop";
  const wantInfo = platform === "desktop" && params.get("info") === "1";

  const contact = (address: string, name: string): Contact =>
    ({ address, kind: "person", org_name: "", username: name, blurb: "", online: true, last_seen: null, hubs: [HUB], picture: null });
  const directory: Contact[] = [contact(ME, "Media Test"), contact(PAT, "Pat Media")];
  const hubs: HubStatus[] = [{ url: HUB, name: "media-e2e-hub", state: "connected", error: null, retry_at_ms: null, max_attachment_bytes: 1 << 30, features: ["v2"] }];
  const att = (local_id: string, name: string, bytes: number, extra: Partial<Attachment> = {}): Attachment =>
    ({ local_id, hub_id: "h-" + local_id, name, bytes, source: null, local_path: null, state: "remote", error: null, download: null, ...extra });
  let seq = 0;
  const msg = (body: string, attachments: Attachment[]): Message => ({
    id: "pat-" + seq,
    peer: PAT,
    outgoing: false,
    hub: HUB,
    body,
    kind: null,
    reply_to: null,
    created_at: new Date(1700000000000 + seq++ * 60000).toISOString(),
    sent_at: null,
    received_at: null,
    state: "received",
    fetched_at: null,
    delivered_at: null,
    read_at: null,
    error: null,
    seen: true,
    attachments,
  } as Message);

  const messages: Message[] = [
    msg("Here's the clip", [att("vid", "clip.mp4", 7_444_889)]),
    msg("", [att("only", "demo-only.mp4", 14_680_064)]),
    msg("Downloading clip", [
      att("busy", "in-flight.mp4", 7_444_889, {
        state: "downloading",
        download: { state: "running", confirmed: 2_516_582, retry_at: 0, error: null },
      }),
    ]),
    msg("Retrying clip", [
      att("fail", "failed-clip.mp4", 7_444_889, {
        state: "failed",
        download: { state: "failed", confirmed: 0, retry_at: 0, error: "connection timed out" },
      }),
    ]),
  ];

  Object.assign(api, mockApi, {
    state: async () => ({ ...await mockApi.state(), me: { id: "media", address: ME, name: "Media Test", about: "" }, hubs, platform, recovery_saved: true, file_background_hint: null }),
    directory: async () => directory,
    chats: async () => [{ peer: PAT, last: messages.at(-1), unread: 0 }],
    chat: async (p: string) => (p === PAT ? messages : []),
    message: async (id: string) => messages.find((m) => m.id === id) ?? null,
    picture: async () => null,
    transfers: async () => ({ rows: [], next: null }),
    onEvent: async () => () => {},
    openDm: async () => {},
    markRead: async () => {},
    draft: async () => "",
    setDraft: async () => {},
    draftAnswers: async () => ({ replies: [], picks: {} }),
    setupStatus: async () => null,
    sendRoute: async () => ({ pinned: null, automatic: HUB, next: HUB, hubs: [] }),
    loadOlder: async () => ({ added: 0, more: [], unreachable: [] }),
    mediaUrl: (m: string, lid: string) => "hcmedia://media/" + encodeURIComponent(m) + "/" + encodeURIComponent(lid),
  });

  createRoot(document.getElementById("root")!).render(<App />);
  await sleep(250);

  const patRow = () => [...document.querySelectorAll<HTMLElement>(".crow")].find((e) => e.querySelector(".crow-name")?.textContent === "Pat Media");
  const header = () => (platform === "desktop" ? document.querySelector(".conv-head .name") : document.querySelector(".appbar .who .n .ell"))?.textContent ?? "";
  await until(() => !!patRow(), 5000);
  patRow()?.click();
  await until(() => header() === "Pat Media", 5000);
  await sleep(200);

  if (wantInfo) {
    document.querySelector<HTMLButtonElement>('button[aria-label="Contact info"]')?.click();
    await until(() => !!document.querySelector('aside.info[aria-label="Contact info"]'), 4000);
    await sleep(200);
  }

  const videoFirstFrame = async () => {
    const first = document.querySelector<HTMLVideoElement>('.att-media[data-att="vid"] video');
    first?.scrollIntoView({ block: "center" });
    return until(() => {
      const v = document.querySelector<HTMLVideoElement>('.att-media[data-att="vid"] video');
      return !!v && v.readyState >= 2 && v.videoWidth > 0;
    }, 8000);
  };
  await videoFirstFrame();
  await sleep(150);

  const measureCard = (lid: string): CardMetrics => {
    const media = document.querySelector<HTMLElement>(`.att-media[data-att="${lid}"]`);
    const file = document.querySelector<HTMLElement>(`.att-file[data-att="${lid}"]`);
    const bubble = file?.closest<HTMLElement>(".bubble") ?? null;
    const msgEl = file?.closest<HTMLElement>(".msg") ?? null;
    const actions = msgEl?.querySelector<HTMLElement>(".msg-actions") ?? null;
    const timeline = file?.closest<HTMLElement>(".timeline") ?? null;
    const ic = file?.querySelector<HTMLElement>(".att-ic") ?? null;
    const t = file?.querySelector<HTMLElement>(".att-t") ?? null;
    const n = file?.querySelector<HTMLElement>(".att-n") ?? null;
    const s = file?.querySelector<HTMLElement>(".att-s") ?? null;
    const dl = file?.querySelector<HTMLElement>(".att-dl, .att-x") ?? null;

    let sLineHeight = 17;
    let sWhiteSpace = "";
    let sOverflowWrap = "";
    const sLineWidths: number[] = [];
    if (s) {
      const cs = getComputedStyle(s);
      sWhiteSpace = cs.whiteSpace;
      sOverflowWrap = cs.overflowWrap;
      const lh = parseFloat(cs.lineHeight);
      const fs = parseFloat(cs.fontSize) || 12;
      sLineHeight = Number.isFinite(lh) ? lh : fs * 1.45;
      // Group text client rects into visual lines by vertical midpoint.
      const lines: { top: number; bottom: number; left: number; right: number }[] = [];
      const walk = document.createTreeWalker(s, NodeFilter.SHOW_TEXT);
      for (let node = walk.nextNode(); node; node = walk.nextNode()) {
        if (!node.textContent?.trim()) continue;
        const range = document.createRange();
        range.selectNodeContents(node);
        for (const r of range.getClientRects()) {
          if (r.width <= 0 && r.height <= 0) continue;
          const mid = (r.top + r.bottom) / 2;
          const hit = lines.find((l) => mid >= l.top - 2 && mid <= l.bottom + 2);
          if (hit) {
            hit.left = Math.min(hit.left, r.left);
            hit.right = Math.max(hit.right, r.right);
            hit.top = Math.min(hit.top, r.top);
            hit.bottom = Math.max(hit.bottom, r.bottom);
          } else {
            lines.push({ top: r.top, bottom: r.bottom, left: r.left, right: r.right });
          }
        }
      }
      for (const l of lines) sLineWidths.push(round(l.right - l.left));
    }

    return {
      att: lid,
      bubble: box(bubble),
      media: box(media),
      file: box(file),
      ic: box(ic),
      t: box(t),
      n: box(n),
      s: box(s),
      dl: box(dl),
      actions: box(actions),
      timeline: box(timeline),
      sText: s?.textContent ?? "",
      sTitle: s?.getAttribute("title") ?? null,
      sLineHeight: round(sLineHeight),
      sLineCount: sLineWidths.length,
      sLineWidths,
      sScrollWidth: s ? s.scrollWidth : 0,
      sClientWidth: s ? s.clientWidth : 0,
      sWhiteSpace,
      sOverflowWrap,
    };
  };

  const measure = (phase: string) => {
    const checks: Check[] = [];
    const check = (name: string, ok: unknown, detail?: unknown) => checks.push({ name: `${phase}: ${name}`, ok: !!ok, ...(ok ? {} : { detail }) });
    const cards = ["vid", "only", "busy", "fail"].map(measureCard);
    check("Pat Media chat is open", header() === "Pat Media", header());
    if (wantInfo) {
      check("Contact info panel is open", !!document.querySelector('aside.info[aria-label="Contact info"]'));
    }

    for (const c of cards) {
      check(`${c.att} file card rendered inside its bubble`,
        !!c.file && !!c.bubble && c.file.left >= c.bubble.left - 0.5 && c.file.right <= c.bubble.right + 0.5,
        { file: c.file, bubble: c.bubble });

      const children = [
        ["att-ic", c.ic],
        ["att-t", c.t],
        ["att-n", c.n],
        ["att-s", c.s],
        ...(c.dl ? [["att-dl", c.dl] as const] : []),
      ] as const;
      const overflowing = children.filter(([, b]) => !b || !c.file || b.left < c.file.left - 0.5 || b.right > c.file.right + 0.5);
      check(`${c.att} file card children stay inside .att-file`,
        overflowing.length === 0,
        { file: c.file, overflowing });

      if (platform === "desktop" && c.actions && c.timeline) {
        check(`${c.att} desktop hover actions stay inside the timeline`,
          c.actions.right <= c.timeline.right + 0.5,
          { actions: c.actions, timeline: c.timeline });
      }

      check(`${c.att} filename and metadata keep legible width (>= 44 px)`,
        !!c.n && !!c.s && c.n.width >= 44 && c.s.width >= 44,
        { n: c.n, s: c.s, file: c.file });

      check(`${c.att} metadata exposes its full text as title tooltip`,
        !!c.sTitle && c.sTitle === c.sText,
        { title: c.sTitle, text: c.sText });

      const isNarrow = (c.file?.width ?? 0) <= 200;
      if (c.att === "vid" || c.att === "only") {
        // Short attachment metadata ("7.1 MB · Download") must stay on one clean line (truncated with ellipsis if narrow), never wrapping character-by-character.
        const maxH = c.sLineHeight * 1.6;
        check(`${c.att} metadata stays on a single line without character-by-character wrapping`,
          !!c.s && c.s.height <= maxH && c.sLineCount === 1,
          { height: c.s?.height, maxH, lineCount: c.sLineCount, lineWidths: c.sLineWidths, s: c.s, whiteSpace: c.sWhiteSpace, overflowWrap: c.sOverflowWrap });
      } else if (isNarrow) {
        // Long progress/error metadata at narrow width truncates cleanly onto one line rather than exploding vertically one character at a time.
        const maxH = c.sLineHeight * 1.6;
        check(`${c.att} narrow metadata truncates onto one line (no vertical char stack)`,
          !!c.s && c.s.height <= maxH && c.sLineCount === 1,
          { height: c.s?.height, maxH, lineCount: c.sLineCount, lineWidths: c.sLineWidths, s: c.s, whiteSpace: c.sWhiteSpace, overflowWrap: c.sOverflowWrap });
      } else if (c.att === "busy") {
        // At normal card widths (> 200 px), progress metadata wraps cleanly at word boundaries without clipping or single-char lines.
        const minW = c.sLineWidths.length ? Math.min(...c.sLineWidths) : 0;
        check(`${c.att} normal-width progress metadata wraps sensibly without single-char lines`,
          !!c.s && c.s.height <= c.sLineHeight * 3.5 && c.sLineCount <= 3 && minW >= 14 && c.sScrollWidth <= c.sClientWidth + 1 && c.sText.includes("Downloading"),
          { height: c.s?.height, lineCount: c.sLineCount, lineWidths: c.sLineWidths, scrollW: c.sScrollWidth, clientW: c.sClientWidth, text: c.sText });
      } else {
        // At normal card widths (> 200 px), long error/retry metadata wraps cleanly at word boundaries without clipping "Retry" or creating single-character lines.
        const minW = c.sLineWidths.length ? Math.min(...c.sLineWidths) : 0;
        check(`${c.att} normal-width error metadata wraps sensibly without losing Retry`,
          !!c.s && c.s.height <= c.sLineHeight * 4.5 && c.sLineCount <= 4 && minW >= 14 && c.sScrollWidth <= c.sClientWidth + 1 && c.sText.includes("Retry"),
          { height: c.s?.height, lineCount: c.sLineCount, lineWidths: c.sLineWidths, scrollW: c.sScrollWidth, clientW: c.sClientWidth, text: c.sText });
      }

      if (!isNarrow) {
        check(`${c.att} normal width keeps icon and text side-by-side on one row`,
          !!c.ic && !!c.t && c.t.left >= c.ic.right - 1,
          { ic: c.ic, t: c.t, file: c.file });
      }
    }

    // Video-only bubble ("only") must keep its normal media width on wide desktop and Android (guards against container-type collapsing intrinsic width).
    const only = cards.find((c) => c.att === "only");
    if (platform === "desktop" && !wantInfo && innerWidth >= 1200) {
      check("wide desktop video-only bubble keeps its 360 px media width",
        !!only?.media && only.media.width >= 340,
        { media: only?.media, bubble: only?.bubble });
    }
    if (platform === "android" && innerWidth >= 380) {
      check("Android video-only bubble keeps its 270 px media width",
        !!only?.media && only.media.width >= 250,
        { media: only?.media, bubble: only?.bubble });
    }

    return { checks, cards };
  };

  window.attMetaFixture = { platform, infoOpen: wantInfo, measure, videoFirstFrame };
}

run().catch((e) => {
  window.attMetaError = String(e?.stack || e);
});
