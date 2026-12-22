// Mounted check of the Directory's line about hubs that aren't connected (@ticket:orgtree/hubchat-directory-one-short-line-for-hubs-that-a,
// user 2026-12-22): the real Directory with the real styles. Driven by tools/hubsaway-electron.cjs.
// ?platform=desktop|android &c=two-off|one-lost|mixed|long
import { createRoot } from "react-dom/client";
import { api, type Contact, type HubStatus } from "../src/api";
import { mockApi } from "../src/lib/mock";
import { refreshAll } from "../src/lib/store";
import { Directory } from "../src/components/Directory";
import { PlatformCtx } from "../src/components/ui";

type Check = { name: string; ok: boolean; red?: boolean; detail?: unknown };
declare global {
  interface Window {
    hubsawayFixture?: { checks: Check[]; step: (name: string) => Promise<unknown> };
    hubsawayFixtureError?: string;
  }
}
const sleep = (ms: number) => new Promise<void>((r) => setTimeout(r, ms));
const q = new URLSearchParams(location.search);
const hub = (name: string, state = "connected"): HubStatus =>
  ({ url: "wss://" + name.toLowerCase().replace(/ /g, "-") + ".invalid", name, state, error: null, retry_at_ms: null, max_attachment_bytes: 1 << 30, features: ["v2"] }) as HubStatus;
const LONG = ["the-very-long-name-of-the-riverbend-community-hub", "another-quite-long-hub-name-for-the-meadow", "and-one-more-hub-with-a-long-name", "last-of-the-long-hub-names"];
const CASES: Record<string, HubStatus[]> = {
  "two-off": [hub("riverbend-net"), hub("meadowlark-hub", "disabled"), hub("pine-hub", "disabled")],
  "one-lost": [hub("riverbend-net"), hub("pine-hub", "disconnected")],
  mixed: [hub("riverbend-net"), hub("meadowlark-hub", "disabled"), hub("pine-hub", "disconnected")],
  long: [hub("riverbend-net"), hub(LONG[0], "disconnected"), ...LONG.slice(1).map((n) => hub(n, "disabled"))],
};

async function run() {
  const platform = q.get("platform") === "android" ? "android" : "desktop";
  const hubs = CASES[q.get("c") || "two-off"];
  const lost = hubs.filter((h) => h.state === "disconnected").map((h) => h.name), off = hubs.filter((h) => h.state === "disabled").map((h) => h.name);
  const state = await mockApi.state();
  Object.assign(api, mockApi, { picture: async () => null, onEvent: async () => () => {}, state: async () => ({ ...state, platform, hubs }) });
  const person = (n: number, name: string): Contact => ({ address: name.toLowerCase() + "." + String(n).repeat(6), kind: "person", org_name: "", username: name, blurb: "", online: true, busy: false, active: false, active_at: null, active_hub: hubs[0].url, last_seen: null, hubs: [hubs[n % hubs.length].url, hubs[0].url], picture: null }) as Contact;
  Object.assign(api, { directory: async () => ["Maya", "Pat", "Sam", "Alex", "Robin", "Kim"].map((x, i) => person(i + 1, x)) });
  await refreshAll();
  createRoot(document.getElementById("root")!).render(<PlatformCtx.Provider value={platform}><Directory onOpen={() => {}} onClose={() => {}} onBack={() => {}} /></PlatformCtx.Provider>);
  await sleep(600);
  const checks: Check[] = [];
  const check = (name: string, ok: unknown, detail?: unknown, red = false) => { checks.push({ name, ok: !!ok, ...(red ? { red } : {}), ...(ok ? {} : { detail }) }); };
  const btn = () => document.querySelector<HTMLButtonElement>(".hubs-away > button");
  const more = () => document.querySelector<HTMLElement>(".ha-more");
  const steps: Record<string, () => Promise<unknown>> = {
    closed: async () => {
      const b = btn(), r = b?.getBoundingClientRect(), t = b?.textContent ?? "", first = document.querySelector(".dir-row")?.getBoundingClientRect();
      check("one notice for all hubs, no card per hub", document.querySelectorAll(".hubs-away").length === 1 && !document.querySelector(".note-card"), null, true);
      check("it takes two lines at most", r && r.height <= 48, r?.toJSON(), true);
      check("it names every hub, by what happened to it", [...lost, ...off].every((n) => t.includes(n)) && t.includes("Not connected:") === !!lost.length && t.includes("Off:") === !!off.length, t, true);
      if (q.get("c") === "two-off") check("two hubs with ordinary names take one line", r && r.height <= 42 && (document.querySelector(".ha-t")?.getBoundingClientRect().height ?? 99) < 25, r?.toJSON(), true);
      check("only a lost connection looks like a warning", !!document.querySelector(".hubs-away.warn") === !!lost.length);
      check("contacts are listed below it", first && (!r || first.top >= r.bottom), first?.toJSON());
      check("it is a closed button a screen reader can name", b?.getAttribute("aria-expanded") === "false" && b.tabIndex === 0 && !!more()?.hidden && document.getElementById(b.getAttribute("aria-controls") || "") === more(), null, true);
      return { height: r?.height, firstRow: first?.top, text: t };
    },
    open: async () => {
      btn()?.focus(); btn()?.click(); await sleep(150);
      const m = more(), t = m?.textContent ?? "";
      check("pressed, it explains", btn()?.getAttribute("aria-expanded") === "true" && !!m && !m.hidden && m.getBoundingClientRect().height > 20 && t.includes("may be out of date") && t.includes("isn't known"), t, true);
      check("the help is there for a lost connection only", !!m && !!m.querySelector(".hubhelp-open") === !!lost.length, t, true);
      check("nothing is wider than the screen", document.documentElement.scrollWidth <= innerWidth, document.documentElement.scrollWidth);
      return t;
    },
    shut: async () => { btn()?.click(); await sleep(100); check("pressed again, it closes", btn()?.getAttribute("aria-expanded") === "false" && !!more()?.hidden, null, true); return null; },
  };
  window.hubsawayFixture = { checks, step: async (n) => steps[n]() };
}
run().catch((e) => { window.hubsawayFixtureError = String(e?.stack || e); });
