// Scan setup code (user 2026-10-09 10:38Z, mockup v2): Orgtree on a PC
// shows a hubchat://setup QR; Hubchat checks the phone side, joins the PC's
// hub and messages the org with the code. The request lives here so the
// welcome screen, New chat, Settings › Hubs or a deep link can start it and
// App shows it (Android: a screen; desktop: a modal).
import { useEffect, useRef, useSyncExternalStore } from "react";
import { api } from "../api";
import { errText, openLink, scanQr } from "./native";
import { checkForUpdate, installUpdate, type Available } from "./updates";
import { toast } from "./toast";
import { getSnap } from "./store";
import { FINISH_IDENTITY_NOTICE, isMismatchState, SetupGate, type SetupReq } from "./mismatchFlow";
import { startTake } from "./visibility";

export type { SetupReq };

const gate = new SetupGate();
const subs = new Set<() => void>();
const changed = () => subs.forEach((f) => f());

export function startSetup(input: string): void {
  if (!gate.request(input, isMismatchState(getSnap().state))) {
    toast(FINISH_IDENTITY_NOTICE);
    return;
  }
  changed();
}
export function endSetup(): void { gate.end(); changed(); }
export function syncSetupGate(mismatch: boolean, canOpen: boolean): void {
  if (gate.sync(mismatch, canOpen)) changed();
}
export function useSetup(): SetupReq | null {
  return useSyncExternalStore((f) => { subs.add(f); return () => { subs.delete(f); }; }, () => gate.active());
}
export function hasActiveSetup(): boolean { return gate.active() !== null; }

/** A hubchat://setup link (a deep link from the phone's camera, or a scan). */
export const isSetupLink = (t: string) => /^hubchat:\/\/setup(?:[/?#]|$)/i.test(t.trim());

export const NOT_SETUP = "That isn't a setup code. On the device running Orgtree, open Orgtree › App settings › Mail hub › Connect your phone.";

/** What the browser mock's camera reads by default: Orgtree's setup QR. */
export const MOCK_SETUP_QR = "hubchat://setup?v=1&hub=" + encodeURIComponent("http://100.101.102.103:7371") +
  "&org=my-org.alex.3f9c2a&orgname=" + encodeURIComponent("My Org") + "&pc=home-pc&ts=" + encodeURIComponent("alex@example.com") +
  "&code=K7QD-4MXP&net=tailscale&hubname=home-pc";

/** Scan Orgtree's setup QR and start the flow. */
export async function scanSetup(): Promise<void> {
  let t: string | null;
  try { t = (await scanQr(MOCK_SETUP_QR))?.trim() ?? null; } catch (e) { toast(errText(e)); return; }
  if (!t) return;
  if (!isSetupLink(t)) { toast(NOT_SETUP); return; }
  startSetup(t);
}

// The chat to open once the flow is done: the layout may only mount then
// (a new identity leaves onboarding first).
let chatToOpen: string | null = null;
const chatSubs = new Set<() => void>();
export function openAfterSetup(peer: string): void { chatToOpen = peer; chatSubs.forEach((f) => f()); }
/** The layout opens the chat a finished setup asks for (now, or when it comes). */
export function useSetupChat(open: (peer: string) => void): void {
  const ref = useRef(open);
  ref.current = open;
  useEffect(() => {
    const take = () => { const p = chatToOpen; chatToOpen = null; if (p) ref.current(p); return !!p; };
    // a setup's chat waiting at start wins over the last open chat
    startTake(Promise.resolve(take()));
    chatSubs.add(take);
    return () => { chatSubs.delete(take); };
  }, []);
}

/** Android's fixed-name APK: Update's fallback when the check fails. */
const APK = "https://github.com/Maurdekye/orgtree-hubchat/releases/latest/download/Hubchat-android.apk";

/** "This code needs a newer Hubchat" › Update (hubchat-opus 11:38Z, 15:32Z,
 *  16:12Z): the updates module installs the update it knows of, checking
 *  first if it knows none (on Android the in-app update, with its steps in
 *  the update banner, so this screen closes). When nothing newer is out (this
 *  Orgtree is ahead of every Hubchat release) it says so; when the check
 *  fails, Android opens the newest APK in the browser to try by hand. */
export async function updateHubchat(platform: "desktop" | "android", known: Available | null): Promise<void> {
  let a = known;
  if (!a) {
    try { a = await checkForUpdate(); }
    catch (e) {
      console.warn("update check", e);
      if (platform === "android") await openLink(APK);
      else toast("Couldn't check for a newer Hubchat.");
      return;
    }
  }
  if (!a) { toast("No newer Hubchat is out yet."); return; }
  // the app restarts once installed, and the code is scanned again then.
  // Desktop: the one guarded install the banner, Settings and the tray use
  endSetup();
  if (platform === "android") await a.install();
  else await installUpdate();
}

/** Open Tailscale or the Wi-Fi settings (Android); false when nothing opened. */
export async function openOther(what: "get_tailscale" | "open_tailscale" | "wifi_settings"): Promise<void> {
  let ok = false;
  try { ok = await api.openApp(what); } catch { /* no such app */ }
  if (!ok && what === "get_tailscale") await openLink("https://play.google.com/store/apps/details?id=com.tailscale.ipn");
  else if (!ok) toast(what === "open_tailscale" ? "Couldn't open Tailscale." : "Couldn't open the Wi-Fi settings.");
}

// "Already use Hubchat on another device? Link this phone instead." on the
// name step (gap 4: a second device gets no second identity): onboarding
// opens today's device linking.
const insteadSubs = new Set<() => void>();
export function wantLinkInstead(): void { insteadSubs.forEach((f) => f()); }
export function useLinkInstead(f: () => void): void {
  const ref = useRef(f);
  ref.current = f;
  useEffect(() => {
    const g = () => ref.current();
    insteadSubs.add(g);
    return () => { insteadSubs.delete(g); };
  }, []);
}
