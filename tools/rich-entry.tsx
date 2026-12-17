// Mounted App, synthetic API only: rich messages (docs/rich-messages.md). An agent and the user
// exchange messages with headings, callouts, highlights and coloured/sized spans; text that only
// looks like them stays as typed, and the chat list reads a callout as words.
// No hub, no network. Results go to <pre id="rich-result"> (JSON) for tools/proof-rich.mjs.
// ?platform=desktop|android&theme=dark|light
import { createRoot } from "react-dom/client";
import App from "../src/App";
import { api, type Contact, type Message } from "../src/api";
import { md, plain } from "../src/lib/md";
import { mockApi } from "../src/lib/mock";

type Check = { name: string; ok: boolean; detail?: unknown };
const sleep = (ms: number) => new Promise<void>((r) => setTimeout(r, ms));
const until = async (f: () => boolean, ms: number) => { const t = performance.now(); while (performance.now() - t < ms) { if (f()) return true; await sleep(25); } return f(); };
const BOT = "release-bot.itamar.5c11e0", ME = "scratch.abcdef";

export const BODIES: [id: string, outgoing: boolean, body: string][] = [
  ["m-report", false, [
    "## Release 1.5.2 status",
    "> [!WARNING] Deploy freeze",
    "> No merges to `main` until the ==Windows signing fix== lands.",
    "",
    "**Builds:** [3 passed]{.green} · [1 failed]{.red .hl} · [2 queued]{.gray}",
    "",
    "> [!TIP]",
    "> Run the proof before you push.",
  ].join("\n")],
  ["m-me", true, [
    "[Good news]{.big .purple}: the installer is ==signed==.",
    "",
    "> [!NOTE]",
    "> I'll watch the next build. [details in the log]{.small .gray}",
  ].join("\n")],
  ["m-kinds", false, [
    "# Heading one",
    "### A smaller heading",
    "> [!IMPORTANT]",
    "> Back up your recovery words.",
    "",
    "> [!CAUTION] Irreversible",
    "> Removing a hub forgets its sync state.",
  ].join("\n")],
  ["m-colors", true, "[red]{.red} [orange]{.orange} [yellow]{.yellow} [green]{.green} [blue]{.blue} [purple]{.purple} [gray]{.gray}\n" +
    "[red]{.red .hl} [green]{.green .hl} [blue]{.blue .hl} ==yellow== [small]{.small} [big]{.big}"],
  ["m-plain", false, "Plain stays plain: a == b, x==y==z, [x]{.pink}, a > [!TODO] and `==code==` and a typed <mark>tag</mark>.\n> just a quote"],
  ["m-last", false, "> [!WARNING] Disk almost full\n> 95% used"],
];

async function run() {
  const q = new URLSearchParams(location.search);
  const platform = q.get("platform") === "android" ? "android" : "desktop";
  const theme = q.get("theme") === "light" ? "light" : "dark";
  document.documentElement.classList.remove("theme-dark", "theme-light");
  document.documentElement.classList.add("theme-" + theme);
  document.documentElement.dataset.theme = theme;
  const checks: Check[] = [];
  const check = (name: string, ok: unknown, detail?: unknown) => { checks.push({ name, ok: !!ok, ...(ok ? {} : { detail }) }); };
  const directory: Contact[] = [{ address: BOT, kind: "chat", org_name: "release-bot", username: "itamar", blurb: "release agent", online: true, busy: false, last_seen: null, hubs: ["wss://hub-a.invalid"], picture: null } as unknown as Contact];
  const chat: Message[] = BODIES.map(([id, outgoing, body], i) => ({ id, peer: BOT, outgoing, hub: "wss://hub-a.invalid", body, kind: null, reply_to: null,
    created_at: new Date(1796371200000 + i * 60000).toISOString(), sent_at: null, received_at: null, state: outgoing ? "read" : "received", fetched_at: null, delivered_at: null, read_at: null,
    error: null, seen: true, attachments: [] } as unknown as Message));
  Object.assign(api, mockApi, {
    state: async () => ({ ...await mockApi.state(), me: { id: "scratch", address: ME, name: "Itamar", about: "" }, hubs: [{ url: "wss://hub-a.invalid", name: "Hub A", state: "connected", error: null, retry_at_ms: null, max_attachment_bytes: 1 << 30, features: ["v2"] }], platform, recovery_saved: true, file_background_hint: null }),
    directory: async () => directory,
    chats: async () => [{ peer: BOT, last: chat.at(-1), unread: 0 }],
    chat: async () => chat,
    message: async (id: string) => chat.find((m) => m.id === id) ?? null,
    picture: async () => null,
    transfers: async () => ({ rows: [], next: null }), onEvent: async () => () => {},
    openDm: async () => {}, markRead: async () => {}, draft: async () => "", setDraft: async () => {}, draftAnswers: async () => ({ replies: [], picks: {} }),
    setupStatus: async () => null,
    sendRoute: async () => ({ pinned: null, automatic: "wss://hub-a.invalid", next: "wss://hub-a.invalid", hubs: [] }),
    loadOlder: async () => ({ added: 0, more: [], unreachable: [] }),
  });
  try { localStorage.clear(); sessionStorage.clear(); } catch { /* file:// */ }
  createRoot(document.getElementById("root")!).render(<App />);
  await sleep(300);
  // the bot's row: since B2 (48b8d31) the mock's feeds are rows of the list too, and one with a preview line comes first
  const row = () => [...document.querySelectorAll<HTMLElement>(`.crow[data-chat="${BOT}"]`)].find((e) => e.querySelector(".crow-prev"));
  await until(() => !!row(), 3000);
  const preview = row()?.querySelector(".crow-prev")?.textContent ?? "";
  row()?.click();
  const bubble = (id: string) => document.querySelector<HTMLElement>(`.msg[data-id="${id}"] .bubble`);
  await until(() => BODIES.every(([id]) => !!bubble(id)), 4000);
  await sleep(250);
  const scroller = document.querySelector<HTMLElement>(".timeline");
  if (scroller) scroller.scrollTop = 0;
  await sleep(150);

  // a token's colour as computed here, to compare with what a span shows
  const probe = (value: string) => { const p = document.createElement("span"); p.style.color = value; bubble("m-report")!.appendChild(p); const c = getComputedStyle(p).color; p.remove(); return c; };
  const text = (el: Element | null | undefined) => (el?.textContent ?? "").replace(/\s+/g, " ").trim();
  const report = bubble("m-report"), me = bubble("m-me"), kinds = bubble("m-kinds"), colors = bubble("m-colors"), plainB = bubble("m-plain");

  const warn = report?.querySelector(".callout.co-warning"), tip = report?.querySelector(".callout.co-tip");
  check("a callout shows its kind's box, icon and title, without the [!MARKER]", !!warn && text(warn.querySelector(".callout-h")) === "Deploy freeze"
    && !!warn.querySelector(".callout-h svg") && !!tip && text(tip.querySelector(".callout-h")) === "Tip" && !text(report).includes("[!"), report?.innerHTML.slice(0, 600));
  check("markdown inside a callout still renders", warn?.querySelector("code")?.textContent === "main" && warn?.querySelector("mark.rx-hl")?.textContent === "Windows signing fix", warn?.innerHTML);
  const borders = [...document.querySelectorAll<HTMLElement>(".bubble .callout")].map((c) => [c.className, getComputedStyle(c).borderInlineStartColor]);
  check("the five callout kinds have five colours", new Set(borders.map((b) => b[1])).size === 5 && borders.length === 6, borders);
  check("a callout's accent is its theme colour (warning = --warn)", warn && getComputedStyle(warn).borderInlineStartColor === probe("var(--warn)"), warn && getComputedStyle(warn).borderInlineStartColor);
  const mark = report?.querySelector<HTMLElement>("mark.rx-hl");
  check("==text== highlights, keeping the text's own colour", !!mark && getComputedStyle(mark).backgroundColor !== "rgba(0, 0, 0, 0)" && getComputedStyle(mark).color === getComputedStyle(report!).color,
    mark && [getComputedStyle(mark).backgroundColor, getComputedStyle(mark).color]);
  const green = report?.querySelector<HTMLElement>("span.rx-green"), redHl = report?.querySelector<HTMLElement>("mark.rx-red.rx-hl");
  check("[text]{.green} is the theme's green; {.red .hl} a red highlight", !!green && getComputedStyle(green).color === probe("var(--ok)")
    && !!redHl && redHl.textContent === "1 failed" && getComputedStyle(redHl).backgroundColor !== getComputedStyle(mark!).backgroundColor, green?.outerHTML);
  const seven = ["red", "orange", "yellow", "green", "blue", "purple", "gray"].map((c) => colors?.querySelector<HTMLElement>("span.rx-" + c));
  check("all seven colours render, each different", seven.every(Boolean) && new Set(seven.map((e) => getComputedStyle(e!).color)).size === 7, seven.map((e) => e && getComputedStyle(e).color));
  const big = me?.querySelector<HTMLElement>(".rx-big.rx-purple"), small = me?.querySelector<HTMLElement>(".rx-small.rx-gray");
  const base = me ? parseFloat(getComputedStyle(me).fontSize) : 0;
  check("sizes: .big is larger, .small smaller, in the user's own bubble too", !!big && !!small && parseFloat(getComputedStyle(big).fontSize) > base * 1.2
    && parseFloat(getComputedStyle(small).fontSize) < base * 0.9 && !!me?.querySelector(".callout.co-note"), [base, big && getComputedStyle(big).fontSize, small && getComputedStyle(small).fontSize]);
  check("headings render at their levels", !!kinds?.querySelector("h1.md-h1") && !!kinds?.querySelector("h3.md-h3") && !!kinds?.querySelector(".co-important") && text(kinds?.querySelector(".co-caution .callout-h")) === "Irreversible", kinds?.innerHTML.slice(0, 400));
  check("look-alikes stay as typed: comparisons, unknown classes and kinds, code, a typed tag",
    !!plainB && !plainB.querySelector(".rx, mark, .callout") && text(plainB).includes("Plain stays plain: a == b, x==y==z, [x]{.pink}, a > [!TODO] and ==code== and a typed <mark>tag</mark>.")
    && plainB.querySelector("code")?.textContent === "==code==" && !!plainB.querySelector("blockquote"), plainB?.innerHTML);
  const stray = [...document.querySelectorAll<HTMLElement>(".bubble [style]")].length;
  check("no message markup carries a style attribute", stray === 0, stray);
  check("the chat list reads a callout as words", preview.includes("Disk almost full: 95% used") && !preview.includes("[!"), preview);

  // cost (review 2026-12-06): the whole renderer, sanitizer included, stays fast on text built to make the rules
  // backtrack or rescan (before the fix, 32 KB of " ==a *b*" took 26 s); tools/rich.test.ts holds the rules' bound,
  // a long line of "[!" included (here marked alone already spends about 1 s on it, too close to this bound)
  const nl = String.fromCharCode(10), n = 64000;
  const adversarial = [" ==a *b*", " ==a `b`", "[a", " ==a [x]{.red}", "> [!NOTE] x" + nl, " ==" + "a ".repeat(600)]
    .map((u) => u.repeat(Math.ceil(n / u.length)).slice(0, n));
  const costMs = adversarial.map((s) => { const t0 = performance.now(); md(s); plain(s); return Math.round(performance.now() - t0); });
  check("each adversarial 64 KB message renders in under 2 s (no ReDoS)", Math.max(...costMs) < 2000, costMs);

  const out = document.createElement("pre");
  out.id = "rich-result"; out.style.display = "none";
  out.textContent = JSON.stringify({ platform, theme, passed: checks.every((c) => c.ok), failed: checks.filter((c) => !c.ok).length, costMs, checks });
  document.body.appendChild(out);
}
run().catch((e) => {
  const out = document.createElement("pre");
  out.id = "rich-result"; out.style.display = "none";
  out.textContent = JSON.stringify({ passed: false, error: String(e?.stack || e) });
  document.body.appendChild(out);
});
