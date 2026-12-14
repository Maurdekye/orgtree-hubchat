import { createRoot } from "react-dom/client";
import { api, type HubStatus } from "../src/api";
import { Icon } from "../src/lib/icons";
import * as store from "../src/lib/store";
import { SettingsModal, SettingsSection } from "../src/components/Settings";
import { PlatformCtx, WebCtx } from "../src/components/ui";

declare global {
  interface Window {
    hubTokenVisualReady?: boolean;
    hubTokenVisualError?: string;
  }
}

const params = new URLSearchParams(location.search);
const platform = (params.get("platform") === "android" ? "android" : "desktop") as "desktop" | "android";
const theme = params.get("theme") === "light" ? "light" : "dark";
document.documentElement.className = theme === "light" ? "theme-light" : "theme-dark";
document.documentElement.dataset.platform = platform;

const HUBS: HubStatus[] = [
  {
    url: "https://office.invalid:8443",
    name: "Office",
    state: "connected",
    error: null,
    retry_at_ms: null,
    max_attachment_bytes: 25 * 1024 * 1024,
    features: ["secure_hubs"],
    version: "2.10.0",
    secure: true,
    has_token: true,
    token_hint: "••••a7f2",
    token_error: null,
  },
  {
    url: "https://vault.invalid:8443",
    name: "Vault",
    state: "token_required",
    error: "Access token required",
    retry_at_ms: null,
    max_attachment_bytes: 25 * 1024 * 1024,
    features: ["secure_hubs"],
    version: "2.10.0",
    secure: true,
    has_token: false,
    token_hint: null,
    token_error: "hub_token_required",
  },
  {
    url: "http://lab.invalid:7378",
    name: "Lab",
    state: "disabled",
    error: null,
    retry_at_ms: null,
    max_attachment_bytes: 25 * 1024 * 1024,
    features: [],
    version: "2.10.0",
    secure: false,
    has_token: false,
    token_hint: null,
    token_error: null,
  },
];

Object.assign(api, {
  state: async () => ({
    me: { id: "me", address: "me.aaaaaa", name: "Me", about: "" },
    hubs: structuredClone(HUBS),
    platform,
    recovery_saved: true,
    read_receipts: true,
    file_background_hint: null,
  }),
  chats: async () => [],
  threads: async () => [],
  directory: async () => [],
  transfers: async () => ({ rows: [], next: null }),
  retryNow: async () => {},
});

(async () => {
  try {
    await store.refreshAll();
    const root = createRoot(document.getElementById("root")!);
    const body = platform === "desktop"
      ? <SettingsModal tab="hubs" setTab={() => {}} onClose={() => {}} />
      : (
        <div className="scr">
          <div className="appbar flat">
            <button className="icon-btn" aria-label="Back"><Icon name="back" /></button>
            <div className="title">Hubs</div>
          </div>
          <div className="scr-body">
            <SettingsSection tab="hubs" />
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
    window.hubTokenVisualReady = true;
  } catch (e) {
    window.hubTokenVisualError = e instanceof Error ? e.stack || e.message : String(e);
  }
})();
