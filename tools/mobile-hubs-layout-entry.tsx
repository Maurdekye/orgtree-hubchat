// Synthetic Hubs screen fixture for tools/proof-mobile-hubs-layout.mjs.
// Uses only RFC 2606 .invalid addresses and synthetic hub records; no live hub or network access.
import { createRoot } from "react-dom/client";
import { api, type HubStatus } from "../src/api";
import { Icon } from "../src/lib/icons";
import { startLocalNetworkWatch } from "../src/lib/localNetwork";
import * as store from "../src/lib/store";
import { SettingsModal, SettingsSection } from "../src/components/Settings";
import { PlatformCtx, WebCtx } from "../src/components/ui";

declare global {
  interface Window {
    mobileHubsReady?: boolean;
    mobileHubsError?: string;
    mobileHubsHarness?: {
      getCalls: () => {
        setHubEnabled: { url: string; enabled: boolean }[];
        retryNow: number;
        openApp: string[];
        removeHub: { url: string; unregister: boolean }[];
      };
      resetCalls: () => void;
      scrollBody: (top: number) => { scrollTop: number; scrollHeight: number; clientHeight: number } | null;
      setRootFontSize: (px: number) => void;
    };
  }
}

const params = new URLSearchParams(location.search);
const platform = (params.get("platform") === "desktop" ? "desktop" : "android") as "desktop" | "android";
const theme = params.get("theme") === "light" ? "light" : "dark";
const largeFont = params.get("largefont") === "1";
const lanMode = params.get("lan") || "";

document.documentElement.className = theme === "light" ? "theme-light" : "theme-dark";
document.documentElement.dataset.platform = platform;
if (largeFont) {
  document.documentElement.style.fontSize = "22px";
}

const baseNow = Date.now();
const hubs: HubStatus[] = [
  {
    url: "http://hub-lan-north.invalid:7378",
    name: "studio-hub",
    state: "disconnected",
    error: "hub unreachable",
    retry_at_ms: baseNow + 16_400,
    max_attachment_bytes: 1024 ** 3,
    features: ["secure_hubs"],
    version: "2.10.0",
    secure: false,
    has_token: false,
    token_hint: null,
    token_error: null,
  },
  {
    url: "https://relay-eu-west-02.northwind-research.invalid:8443/mailhub/v2",
    name: "Northwind Research Collective Primary Relay",
    state: "disconnected",
    error: "hub unreachable",
    retry_at_ms: baseNow + 16_400,
    max_attachment_bytes: 16 * 1024 ** 3,
    features: ["secure_hubs"],
    version: "2.11.0",
    secure: true,
    has_token: true,
    token_hint: "••••a7f2",
    token_error: null,
  },
  {
    url: "https://mailhub.example.invalid",
    name: "Example Public Hub",
    state: "connected",
    error: null,
    retry_at_ms: null,
    max_attachment_bytes: 1024 ** 3,
    features: ["secure_hubs"],
    version: "2.11.0",
    secure: true,
    has_token: true,
    token_hint: "••••9c1e",
    token_error: null,
  },
  {
    url: "https://archive-storage.northwind-research.invalid:9443/backup",
    name: "archive-backup-secondary-relay-east-01",
    state: "disabled",
    error: null,
    retry_at_ms: null,
    max_attachment_bytes: 25 * 1024 ** 2,
    features: ["secure_hubs"],
    version: "2.10.0",
    secure: true,
    has_token: false,
    token_hint: null,
    token_error: null,
  },
  {
    url: "https://vault.example.invalid:8443",
    name: "Vault Hub",
    state: "token_required",
    error: "Access token required",
    retry_at_ms: null,
    max_attachment_bytes: 100 * 1024 ** 2,
    features: ["secure_hubs"],
    version: "2.11.0",
    secure: true,
    has_token: false,
    token_hint: null,
    token_error: "hub_token_required",
  },
];

const calls = {
  setHubEnabled: [] as { url: string; enabled: boolean }[],
  retryNow: 0,
  openApp: [] as string[],
  removeHub: [] as { url: string; unregister: boolean }[],
};

Object.assign(api, {
  state: async () => ({
    me: { id: "alex", address: "alex.111111", name: "Alex", about: "" },
    hubs: structuredClone(hubs),
    platform,
    os: platform === "android" ? "android" : "windows",
    recovery_saved: true,
    read_receipts: true,
    file_background_hint: null,
  }),
  chats: async () => [],
  threads: async () => [],
  directory: async () => [],
  transfers: async () => ({ rows: [], next: null }),
  onEvent: async () => () => {},
  setHubEnabled: async (url: string, enabled: boolean) => {
    calls.setHubEnabled.push({ url, enabled });
    const h = hubs.find((x) => x.url === url);
    if (h) {
      h.state = enabled ? "connected" : "disabled";
      h.retry_at_ms = null;
    }
  },
  retryNow: async () => {
    calls.retryNow++;
  },
  removeHub: async (url: string, unregister: boolean) => {
    calls.removeHub.push({ url, unregister });
  },
  openApp: async (what: string) => {
    calls.openApp.push(what);
    return true;
  },
  localNetworkPermission: async () => (lanMode === "denied" ? "denied_permanently" : "not_needed"),
  isLocalNetworkTarget: async (url: string) => lanMode === "denied" && url === hubs[0].url,
});

window.mobileHubsHarness = {
  getCalls: () => structuredClone(calls),
  resetCalls: () => {
    calls.setHubEnabled.length = 0;
    calls.retryNow = 0;
    calls.openApp.length = 0;
    calls.removeHub.length = 0;
  },
  scrollBody: (top: number) => {
    const el = document.querySelector<HTMLElement>(".scr-body, .set-body");
    if (!el) return null;
    el.scrollTop = top;
    return { scrollTop: el.scrollTop, scrollHeight: el.scrollHeight, clientHeight: el.clientHeight };
  },
  setRootFontSize: (px: number) => {
    document.documentElement.style.fontSize = `${px}px`;
  },
};

(async () => {
  try {
    if (platform === "android" && lanMode === "denied") {
      startLocalNetworkWatch();
    }
    await store.refreshAll();
    const root = createRoot(document.getElementById("root")!);
    const body = platform === "desktop"
      ? <SettingsModal tab="hubs" setTab={() => {}} onClose={() => {}} />
      : (
        <div className="screen">
          <div className="viewport">
            <div className="scr">
              <div className="appbar flat">
                <button className="icon-btn" aria-label="Back"><Icon name="back" /></button>
                <div className="title">Hubs</div>
              </div>
              <div className="scr-body">
                <SettingsSection tab="hubs" />
              </div>
            </div>
          </div>
        </div>
      );
    root.render(
      <WebCtx.Provider value={false}>
        <PlatformCtx.Provider value={platform}>
          {body}
        </PlatformCtx.Provider>
      </WebCtx.Provider>,
    );
    await new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)));
    if (lanMode === "denied") {
      await new Promise((r) => setTimeout(r, 120));
      await new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)));
    }
    window.mobileHubsReady = true;
  } catch (e) {
    window.mobileHubsError = e instanceof Error ? e.stack || e.message : String(e);
  }
})();
