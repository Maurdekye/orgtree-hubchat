// Offscreen visual fixture for Hubchat's first-screen invite-file setup flow
// (@ticket:orgtree/hubchat-i-have-an-invite-file-on-the-first-setup).
import { createRoot } from "react-dom/client";
import { api } from "../src/api";
import { mockApi } from "../src/lib/mock";
import * as store from "../src/lib/store";
import App from "../src/App";

declare global {
  interface Window {
    setupInviteVisualReady?: boolean;
    setupInviteVisualError?: string;
  }
}

const params = new URLSearchParams(location.search);
const platform = (params.get("platform") === "android" ? "android" : "desktop") as "desktop" | "android";
const theme = params.get("theme") === "light" ? "light" : "dark";
const scene = params.get("scene") || "welcome";
const web = params.get("web") === "1";

document.documentElement.className = theme === "light" ? "theme-light" : "theme-dark";
document.documentElement.dataset.platform = platform;

const SAMPLE_INVITE = JSON.stringify({
  format: "orgtree-mailhub-invite",
  version: 1,
  invite: "mhi1_visualfixtureplaceholder",
  hubs: ["https://team.hub.example:7378"],
  hub_name: "Team Mail Hub",
  label: "New workstation",
  expires_at: "2099-06-15T12:00:00Z",
});

let curState: any = {
  me: null,
  key_lost: null,
  key_restored: false,
  key_storage: "dpapi",
  recovery_saved: false,
  read_receipts: true,
  status: "auto",
  notify: { enabled: true, preview: true, sound: false },
  device_name: platform === "android" ? "Android phone" : "Windows PC",
  platform,
  shell: web ? "web" : platform,
  os: platform === "android" ? "android" : "windows",
  version: "1.14.0",
  hubs: [],
};

let pendingInvite: any = scene === "preview" || scene === "hubdone"
  ? { text: SAMPLE_INVITE, error: null, name: "team.mailhub-invite" }
  : null;

Object.assign(api, mockApi, {
  state: async () => curState,
  chats: async () => [],
  directory: async () => [],
  threads: async () => [],
  feeds: async () => [],
  transfers: async () => ({ rows: [], next: null }),
  onEvent: async () => () => {},
  setupStatus: async () => null,
  takePendingLink: async () => null,
  onPendingLink: async () => () => {},
  takePendingInviteFile: async () => {
    const f = pendingInvite;
    pendingInvite = null;
    return f;
  },
  onPendingInviteFile: async () => () => {},
  checkId: async (id: string) => ({
    ok: /^[a-z0-9][a-z0-9._-]{0,23}$/.test(id),
    error: id ? null : "Enter an id",
    max_len: 24,
  }),
  createIdentity: async (id: string, name: string) => {
    const addr = `${id}.a1b2c3`;
    curState = { ...curState, me: { id, address: addr, name, about: "" } };
    return addr;
  },
  acceptHubInviteFile: async () => {
    const url = "https://team.hub.example:7378";
    curState = {
      ...curState,
      hubs: [{
        url,
        name: "Team Mail Hub",
        state: "connected",
        error: null,
        retry_at_ms: null,
        max_attachment_bytes: 25 * 1024 * 1024,
        features: ["v2", "secure_hubs"],
        version: "2.10.1",
        secure: true,
        has_token: true,
        token_hint: "••••9a3f",
        token_error: null,
      }],
    };
    return {
      url,
      hub_name: "Team Mail Hub",
      token_id: "tok_vis",
      kind: "member",
      label: curState.device_name,
      already_connected: false,
      re_enabled: false,
    };
  },
  recoveryWords: async () => Array.from({ length: 24 }, (_, i) => `word${i + 1}`),
});

const waitFrame = () => new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)));
const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms));

(async () => {
  try {
    await store.startStore();
    const root = createRoot(document.getElementById("root")!);
    root.render(<App />);
    await waitFrame();
    await sleep(60);

    if (scene === "hubdone") {
      // Advance preview -> Who are you? -> fill name -> Continue -> Add your hub
      const cont1 = [...document.querySelectorAll("button")].find((b) => b.textContent?.trim() === "Continue");
      cont1?.click();
      await sleep(60);
      const nameIn = document.querySelector("#ob-name") as HTMLInputElement | null;
      if (nameIn) {
        Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")?.set?.call(nameIn, "Alex Rivera");
        nameIn.dispatchEvent(new Event("input", { bubbles: true }));
      }
      await sleep(80);
      const cont2 = [...document.querySelectorAll("button")].find((b) => b.textContent?.trim() === "Continue");
      cont2?.click();
      await sleep(100);
      await waitFrame();
    }

    window.setupInviteVisualReady = true;
  } catch (e) {
    window.setupInviteVisualError = e instanceof Error ? e.stack || e.message : String(e);
  }
})();
