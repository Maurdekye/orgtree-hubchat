// Start the UI over whatever `api` is: the apps' commands, the browser mock
// (`npm run dev`), or Hubchat Web's core (src/web/start.tsx installs it first).
import React from "react";
import ReactDOM from "react-dom/client";
import "./styles/flagfont.css";
import "./styles/tokens.css";
import "./styles/base.css";
import "./styles/app.css";
import desktopCss from "./styles/desktop.css?inline";
import desktopApp from "./styles/app-desktop.css?inline";
import mobileCss from "./styles/mobile.css?inline";
import mobileApp from "./styles/app-mobile.css?inline";
import { api, installApi, isTauri, isWeb } from "./api";
import { applyTheme } from "./lib/theme";
import { startTray } from "./lib/tray";
import { startBeats } from "./lib/beat";
import App from "./App";

/** The desktop and Android sheets share class names, so only one is loaded. */
function platformStyles(platform: "desktop" | "android") {
  const el = document.createElement("style");
  el.dataset.platform = platform;
  el.textContent = platform === "android" ? mobileCss + "\n" + mobileApp : desktopCss + "\n" + desktopApp;
  document.head.appendChild(el);
  document.documentElement.dataset.platform = platform;
}

export async function boot() {
  applyTheme();
  // the web build has no demo data: the constant takes the branch and its files out (vite.web.config.ts)
  if (typeof HUBCHAT_WEB_BUILD === "undefined" && !isTauri && !isWeb) {
    const { mockApi } = await import("./lib/mock");
    installApi(mockApi);
  }
  let platform: "desktop" | "android" = "desktop";
  try {
    platform = (await api.state()).platform;
    startBeats(platform);
  } catch { /* App shows the error; don't guess whether this is desktop. */ }
  platformStyles(platform);
  if (isTauri && platform === "desktop") startTray();
  ReactDOM.createRoot(document.getElementById("root") as HTMLElement).render(
    <React.StrictMode>
      <App />
    </React.StrictMode>,
  );
}
