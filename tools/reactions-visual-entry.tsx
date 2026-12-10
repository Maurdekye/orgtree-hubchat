// Mounted visual fixture for tools/proof-reactions-visual.mjs (offscreen Session 0 Electron).
// Renders real Conversation, MessageInfoBody, SettingsSection, ReactionPicker, ReactionSheet and CtxMenu
// on synthetic state with zero network, zero live data, zero clipboard access.
import { useState } from "react";
import { createRoot } from "react-dom/client";
import { api, type Contact, type HubStatus, type Message, type NotifySettings, type State } from "../src/api";
import { Conversation } from "../src/components/Conversation";
import { CtxMenu } from "../src/components/CtxMenu";
import { MessageInfoBody } from "../src/components/MessageInfo";
import { SettingsSection } from "../src/components/Settings";
import { OsCtx, PlatformCtx, WebCtx } from "../src/components/ui";
import * as store from "../src/lib/store";

const params = new URLSearchParams(location.search);
const mode = params.get("mode") || params.get("platform") || "desktop";
const platform: "desktop" | "android" = mode === "desktop" ? "desktop" : "android";
const isWebMode = mode === "web-mobile" || params.get("web") === "1";
const theme: "dark" | "light" = params.get("theme") === "light" ? "light" : "dark";
document.documentElement.className = "theme-" + theme;
document.documentElement.dataset.platform = platform;

// Block clipboard access on renderer side too (Electron session denies permissions as well)
try {
  Object.defineProperty(navigator, "clipboard", {
    value: {
      readText: async () => { throw new Error("clipboard denied"); },
      writeText: async () => { throw new Error("clipboard denied"); },
    },
    configurable: true,
  });
} catch { /* non-configurable in some environments */ }

const HUB_REACT = "https://react-hub.invalid";
const HUB_LEGACY = "https://legacy-hub.invalid";
const ME = "me.000001";
const MAYA = "maya.e71f2b";
const DAN = "dan.112233";

const hubs: HubStatus[] = [
  { url: HUB_REACT, name: "modern", state: "connected", error: null, retry_at_ms: null, max_attachment_bytes: 1e9, features: ["sync", "delete", "reactions"] },
  { url: HUB_LEGACY, name: "legacy", state: "connected", error: null, retry_at_ms: null, max_attachment_bytes: 1e9, features: ["sync", "delete"] },
];
const directory: Contact[] = [
  { address: MAYA, kind: "person", org_name: "Maya Lin", username: "maya", blurb: "", online: true, last_seen: null, hubs: [HUB_REACT] },
  { address: DAN, kind: "person", org_name: "Dan Park", username: "dan", blurb: "", online: true, last_seen: null, hubs: [HUB_LEGACY] },
];

const mkMsg = (id: string, peer: string, body: string, opts: Partial<Message> = {}): Message => ({
  id,
  peer,
  outgoing: opts.outgoing ?? false,
  hub: opts.hub ?? HUB_REACT,
  body,
  kind: null,
  reply_to: null,
  sent_at: "2026-12-06T12:00:00Z",
  received_at: "2026-12-06T12:00:00Z",
  created_at: "2026-12-06T12:00:00Z",
  state: "sent",
  fetched_at: null,
  delivered_at: null,
  read_at: null,
  error: null,
  seen: true,
  attachments: [],
  reactions: opts.reactions ?? [],
});

const msgs: Message[] = [
  mkMsg("m-peer-1", MAYA, "Can we ship Hubchat 1.7.0 reactions today?", {
    outgoing: false,
    reactions: [
      { emoji: "👍", by: MAYA, at: "2026-12-06T12:01:00Z" },
      { emoji: "❤️", by: ME, at: "2026-12-06T12:02:00Z" },
      { emoji: "❤️", by: MAYA, at: "2026-12-06T12:03:00Z" },
    ],
  }),
  mkMsg("m-mine-1", MAYA, "All Rust, TypeScript and mounted proofs are green!", {
    outgoing: true,
    reactions: [
      { emoji: "✅", by: MAYA, at: "2026-12-06T12:04:00Z" },
      { emoji: "👀", by: ME, at: "2026-12-06T12:05:00Z" },
    ],
  }),
];

let notify: NotifySettings = { enabled: true, preview: true, sound: false, reactions: false };
let emitEvent: ((ev: import("../src/api").HcEvent) => void) | null = null;

const fakeState = (): State => ({
  me: { address: ME, username: "me", org_name: "", blurb: "", status: "available", status_at: null, has_picture: false, picture_at: null },
  hubs,
  notifications: { ...notify },
  stay_connected: null,
  push: null,
  file_background_hint: null,
  key_lost: null,
  key_storage: "keyring",
});

Object.assign(api, {
  state: async () => fakeState(),
  uiState: async () => {},
  directory: async () => directory,
  chats: async () => [{ peer: MAYA, last: msgs[1], unread: 0, needs_answer: 0 }],
  threads: async () => [],
  transfers: async () => ({ rows: [], next: null }),
  chat: async () => msgs,
  loadOlder: async () => ({ added: 0, more: false, unreachable: [] }),
  message: async (id: string) => msgs.find((m) => m.id === id) ?? null,
  sendRoute: async () => ({ pinned: null, automatic: HUB_REACT, next: HUB_REACT, hubs: [{ url: HUB_REACT, online: true }] }),
  markRead: async () => {},
  draft: async () => null,
  setDraft: async () => {},
  draftAnswers: async () => null,
  setDraftAnswers: async () => {},
  cardAnswers: async () => [],
  composing: async () => {},
  picture: async () => null,
  blocked: async () => [],
  ownLockdown: async () => [],
  onEvent: async (cb) => {
    emitEvent = cb;
    return () => {
      emitEvent = null;
    };
  },
  react: async () => {},
  setNotifications: async (n: NotifySettings) => {
    notify = { ...notify, ...n };
    await store.refreshState();
  },
});

type Scene = "chat" | "info-settings";
let setSceneGlobal: ((s: Scene) => void) | null = null;

function FixtureApp() {
  const [scene, setScene] = useState<Scene>("chat");
  setSceneGlobal = setScene;

  const content =
    scene === "chat" ? (
      <div className={platform === "desktop" ? "app" : "scr"} style={{ height: "100vh", display: "flex", flexDirection: "column" }}>
        <div className={platform === "desktop" ? "main" : "scr"} style={{ flex: 1, minHeight: 0, display: "flex", flexDirection: "column" }}>
          <Conversation peer={MAYA} onBack={() => {}} onInfo={() => {}} />
        </div>
      </div>
    ) : (
      <div
        className="app"
        style={{
          height: "100vh",
          display: "grid",
          gridTemplateColumns: "1fr 1fr",
          gap: "16px",
          padding: "20px",
          background: "var(--bg)",
          overflow: "auto",
        }}
      >
        <div style={{ background: "var(--panel)", border: "1px solid var(--line)", borderRadius: "12px", padding: "16px", overflow: "auto" }}>
          <h3 style={{ margin: "0 0 12px", color: "var(--ink-strong)" }}>Message info</h3>
          <MessageInfoBody m={msgs[0]} />
        </div>
        <div style={{ background: "var(--panel)", border: "1px solid var(--line)", borderRadius: "12px", padding: "16px", overflow: "auto" }}>
          <h3 style={{ margin: "0 0 12px", color: "var(--ink-strong)" }}>Settings › Notifications</h3>
          <SettingsSection tab="notifications" />
        </div>
      </div>
    );

  return (
    <PlatformCtx.Provider value={platform}>
      <OsCtx.Provider value={platform === "desktop" ? "windows" : "android"}>
        <WebCtx.Provider value={isWebMode}>
          {content}
          <CtxMenu />
        </WebCtx.Provider>
      </OsCtx.Provider>
    </PlatformCtx.Provider>
  );
}

declare global {
  interface Window {
    reactionsVisualReady?: boolean;
    reactionsVisualError?: string;
    reactionsVisual?: {
      setScene: (s: Scene) => void;
      addFlagMessage: () => Promise<void>;
    };
  }
}

(async () => {
  try {
    await store.startStore();
    createRoot(document.getElementById("root")!).render(<FixtureApp />);
  window.reactionsVisual = {
    setScene: (s: Scene) => setSceneGlobal?.(s),
    addFlagMessage: async () => {
      if (!msgs.some((m) => m.id === "m-flags-1")) {
        msgs.push(
          mkMsg("m-flags-1", MAYA, "Flags check: 🇧🇸 🇺🇸 🇨🇶 🏴󠁧󠁢󠁥󠁮󠁧󠁿 · pirate: 🏴‍☠️ 👍", {
            outgoing: false,
            sent_at: "2026-12-06T12:06:00Z",
            received_at: "2026-12-06T12:06:00Z",
            created_at: "2026-12-06T12:06:00Z",
            reactions: [
              { emoji: "🇧🇸", by: MAYA, at: "2026-12-06T12:06:10Z" },
            ],
          }),
        );
        emitEvent?.({ type: "chat_filled", peer: MAYA });
        await store.refreshAll();
      }
    },
  };
    await new Promise((r) => setTimeout(r, 150));
    window.reactionsVisualReady = true;
  } catch (e) {
    window.reactionsVisualError = e instanceof Error ? e.stack || e.message : String(e);
  }
})();
