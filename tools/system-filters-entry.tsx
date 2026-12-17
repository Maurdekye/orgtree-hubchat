// Mounted visual & layout fixture for tools/proof-system-filters.mjs (offscreen Session 0 Electron).
// Mounts real Desktop and Android Chats views with all five chat filter buckets (All, Agents, People, Systems, Other)
// on synthetic state with zero network, zero live data, zero clipboard access.
import { useEffect, useState } from "react";
import { createRoot } from "react-dom/client";
import { installApi, type ChatSummary, type Contact, type HubStatus, type Message } from "../src/api";
import { mockApi } from "../src/lib/mock";
import { refreshAll } from "../src/lib/store";
import { Desktop } from "../src/components/Desktop";
import { Chats } from "../src/components/Android";
import { PlatformCtx } from "../src/components/ui";

declare global {
  interface Window {
    __SYS_PNG_B64?: string;
    __clipboardCalls?: number;
    __sysFiltersError?: string;
    __sysFilters?: {
      ready: boolean;
      inspect: () => unknown;
      clickFilter: (labelPrefix: string) => boolean;
    };
  }
}

const params = new URLSearchParams(location.search);
const platform: "desktop" | "android" = params.get("platform") === "android" ? "android" : "desktop";
document.documentElement.className = "theme-dark";
document.documentElement.dataset.theme = "dark";
document.documentElement.dataset.platform = platform;

const HUB: HubStatus = {
  url: "https://hub.invalid",
  name: "Synthetic Hub",
  state: "connected",
  error: null,
  retry_at_ms: null,
  max_attachment_bytes: 1024 * 1024 * 1024,
  version: "2.9.0",
  features: ["v2", "sync", "profile", "profile_pictures", "threads", "client_kinds", "client_kind_system"],
  clock_offset_ms: 0,
};

const PIC = {
  revision: "00000000000000000001-aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
  sha256: "a".repeat(64),
  width: 64,
  height: 64,
  bytes: 100,
};

const makeContact = (address: string, org_name: string, kind: string, extra: Partial<Contact> = {}): Contact => ({
  address,
  org_name,
  username: address.split(".")[0]!,
  kind,
  blurb: "",
  hubs: [HUB.url],
  online: true,
  busy: false,
  dnd: false,
  active: true,
  active_at: null,
  last_seen: null,
  picture: null,
  language: null,
  blocked: false,
  blocked_by: false,
  locked: null,
  ...extra,
});

const CONTACTS: Contact[] = [
  makeContact("alice.111111", "Alice", "person", { blurb: "Product design" }),
  makeContact("acme.222222", "Acme Labs", "agent/org", { blurb: "Platform engineering org" }),
  makeContact("claude.333333", "Claude Code", "agent/claude-code", { blurb: "Coding agent session" }),
  makeContact("cmd.444444", "Command Bot", "system", { blurb: "Deterministic /help command bot" }),
  makeContact("weather.555555", "Weather Bot", "system/Weather", { blurb: "Responds to /forecast <city>", busy: true }),
  makeContact("deploy.666666", "Deploy Bot", "system/Deploy", { blurb: "Deterministic deploy commands", picture: PIC }),
  makeContact("bridge.777777", "Slack Bridge", "Bridge/Slack", { blurb: "Channel bridge relay" }),
];

const CHATS: ChatSummary[] = CONTACTS.map((c, idx) => ({
  peer: c.address,
  last: {
    id: `m-${idx + 1}`,
    peer: c.address,
    dir: "in",
    body: c.blurb || c.org_name,
    created_at: new Date(Date.UTC(2026, 11, 6, 19, 0, 50 - idx)).toISOString(),
    state: "delivered",
    attachments: [],
  } as unknown as Message,
  unread: 0,
  needs_answer: 0,
}));

installApi({
  ...mockApi,
  state: async () => ({
    ...(await mockApi.state()),
    platform,
    me: { id: "me", address: "me.000000", name: "Me", about: "" },
    hubs: [HUB],
    recovery_saved: true,
  }),
  directory: async () => CONTACTS,
  chats: async () => CHATS,
  threads: async () => [],
  // the five chat buckets only: the mock's sample feeds (Mail hub feeds) would add rows and a sixth chip, Feeds
  feeds: async () => [],
  localOrgtreeOrgs: async () => [],
  orgtreeLinks: async () => false,
  onEvent: async () => () => {},
  picture: async (address: string) => (address === "deploy.666666" && window.__SYS_PNG_B64
    ? { ...PIC, data: window.__SYS_PNG_B64 }
    : null),
});

function hitMatches(el: Element, x: number, y: number): boolean {
  if (x < 0 || y < 0 || x >= window.innerWidth || y >= window.innerHeight) return false;
  const hit = document.elementFromPoint(x, y);
  return !!hit && (hit === el || el.contains(hit));
}

function inspectLayout() {
  const containerSel = platform === "desktop" ? ".filters" : ".fchips";
  const boundsEl = platform === "desktop" ? document.querySelector("aside.side") : document.querySelector(".scr");
  const container = document.querySelector(containerSel);
  const listEl = platform === "desktop" ? document.querySelector(".clist") : document.querySelector(".scr-body");
  const cRect = container?.getBoundingClientRect() ?? null;
  const bRect = boundsEl?.getBoundingClientRect() ?? null;
  const lRect = listEl?.getBoundingClientRect() ?? null;
  const boundsLeft = bRect ? Math.max(bRect.left, 0) : 0;
  const boundsRight = bRect ? Math.min(bRect.right, window.innerWidth) : window.innerWidth;
  const boundsTop = bRect ? Math.max(bRect.top, 0) : 0;
  const boundsBottom = bRect ? Math.min(bRect.bottom, window.innerHeight) : window.innerHeight;

  const chips = [...document.querySelectorAll(`${containerSel} .fchip`)].map((el) => {
    const r = el.getBoundingClientRect();
    const cy = (r.top + r.bottom) / 2;
    const cx = (r.left + r.right) / 2;
    const inset = Math.min(4, Math.max(1, r.width / 4));
    const insideX = r.left >= boundsLeft - 0.5 && r.right <= boundsRight + 0.5;
    const insideY = r.top >= boundsTop - 0.5 && r.bottom <= boundsBottom + 0.5;
    const hitLeft = hitMatches(el, r.left + inset, cy);
    const hitCenter = hitMatches(el, cx, cy);
    const hitRight = hitMatches(el, r.right - inset, cy);
    const hitAll = hitLeft && hitCenter && hitRight;
    return {
      text: el.textContent?.trim() ?? "",
      active: el.classList.contains("on"),
      left: Math.round(r.left * 10) / 10,
      right: Math.round(r.right * 10) / 10,
      top: Math.round(r.top * 10) / 10,
      bottom: Math.round(r.bottom * 10) / 10,
      width: Math.round(r.width * 10) / 10,
      height: Math.round(r.height * 10) / 10,
      insideX,
      insideY,
      hitLeft,
      hitCenter,
      hitRight,
      fullyVisible: r.width > 0 && r.height > 0 && insideX && insideY && hitAll,
    };
  });

  const rows = [...document.querySelectorAll(".crow[data-peer]")].map((el) => el.getAttribute("data-peer"));
  const rowNames = [...document.querySelectorAll(".crow .crow-name")].map((el) => el.textContent?.trim() ?? "");
  const noListOverlap = !cRect || !lRect ? true : lRect.top >= cRect.bottom - 0.5;

  return {
    platform,
    windowWidth: window.innerWidth,
    windowHeight: window.innerHeight,
    docOverflowX: document.documentElement.scrollWidth > window.innerWidth,
    boundsOverflowX: boundsEl ? boundsEl.scrollWidth > boundsEl.clientWidth + 1 : false,
    containerRect: cRect ? { left: Math.round(cRect.left * 10) / 10, right: Math.round(cRect.right * 10) / 10, top: Math.round(cRect.top * 10) / 10, bottom: Math.round(cRect.bottom * 10) / 10, width: Math.round(cRect.width * 10) / 10, height: Math.round(cRect.height * 10) / 10 } : null,
    boundsRect: bRect ? { left: Math.round(bRect.left * 10) / 10, right: Math.round(bRect.right * 10) / 10, width: Math.round(bRect.width * 10) / 10, height: Math.round(bRect.height * 10) / 10 } : null,
    listTop: lRect ? Math.round(lRect.top * 10) / 10 : null,
    noListOverlap,
    chips,
    allFullyVisible: chips.length === 5 && chips.every((c) => c.fullyVisible),
    rows,
    rowNames,
  };
}

function FixtureApp() {
  const [ready, setReady] = useState(false);

  useEffect(() => {
    void refreshAll().then(() => setReady(true));
  }, []);

  useEffect(() => {
    if (!ready) return;
    window.__sysFilters = {
      ready: true,
      inspect: inspectLayout,
      clickFilter: (labelPrefix: string) => {
        const sel = platform === "desktop" ? ".filters .fchip" : ".fchips .fchip";
        const btn = [...document.querySelectorAll(sel)].find((el) => (el.textContent?.trim() ?? "").startsWith(labelPrefix)) as HTMLButtonElement | undefined;
        if (!btn) return false;
        btn.click();
        return true;
      },
    };
  }, [ready]);

  if (!ready) return null;
  if (platform === "android") {
    return (
      <PlatformCtx.Provider value="android">
        <div className="screen">
          <div className="viewport">
            <div className="scr">
              <Chats go={() => {}} close={() => {}} showQuestion={() => {}} />
            </div>
          </div>
        </div>
      </PlatformCtx.Provider>
    );
  }
  return (
    <PlatformCtx.Provider value="desktop">
      <Desktop />
    </PlatformCtx.Provider>
  );
}

createRoot(document.getElementById("root")!).render(<FixtureApp />);
