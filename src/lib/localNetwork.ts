// Android 17 (API 37+) Local Network Protection state and helpers, mirroring
// lib/tailnet.ts: tracks ACCESS_LOCAL_NETWORK permission state without ever
// prompting at cold start, classifies disconnected hubs through the Rust
// classifier (which excludes Tailscale ranges and resolves split-DNS hosts),
// exposes Allow / Open settings actions, and re-checks on app resume (both
// visibilitychange and native MainActivity.onResume hc-resume).
import { useEffect, useRef, useSyncExternalStore } from "react";
import { api, type AcceptInviteFileResult, type HubStatus, type LocalNetworkPermission } from "../api";
import { safeInviteError } from "./inviteFile";
import { errText } from "./native";
import { getSnap, subscribeSnap, useSnap } from "./store";
import { toast } from "./toast";

export type LocalNetworkBlockedState = "can_ask" | "denied_permanently";

export function isLocalNetworkBlockedState(p: LocalNetworkPermission): p is LocalNetworkBlockedState {
  return p === "can_ask" || p === "denied_permanently";
}

let perm: LocalNetworkPermission = "not_needed";
const localByUrl = new Map<string, boolean>();
const classifying = new Set<string>();
let version = 0;
const subs = new Set<() => void>();

function notify() {
  version += 1;
  subs.forEach((f) => f());
}

const subscribe = (f: () => void) => {
  subs.add(f);
  return () => { subs.delete(f); };
};

function hasDisconnectedLocalHub(): boolean {
  return (getSnap().state?.hubs || []).some((h) => h.state === "disconnected" && localByUrl.get(h.url) === true);
}

export async function refreshLocalNetworkPermission(): Promise<LocalNetworkPermission> {
  const prev = perm;
  const next = await api.localNetworkPermission().catch(() => "not_needed" as const);
  if (next !== perm) {
    perm = next;
    notify();
  }
  if (isLocalNetworkBlockedState(prev) && next === "granted" && hasDisconnectedLocalHub()) {
    void api.retryNow().catch(() => {});
  }
  return next;
}

function classifyHub(url: string) {
  if (localByUrl.has(url) || classifying.has(url)) return;
  classifying.add(url);
  void api.isLocalNetworkTarget(url).then(
    (isLocal) => {
      classifying.delete(url);
      if (localByUrl.get(url) !== isLocal) {
        localByUrl.set(url, isLocal);
        notify();
      }
    },
    () => {
      classifying.delete(url);
    },
  );
}

function scanDisconnectedHubs() {
  const hubs = getSnap().state?.hubs || [];
  let anyDown = false;
  for (const h of hubs) {
    if (h.state === "disconnected") {
      anyDown = true;
      classifyHub(h.url);
    }
  }
  if (anyDown) void refreshLocalNetworkPermission();
}

let started = false;

/**
 * Android: watch disconnected saved hubs and keep local-network permission
 * state fresh on resume without ever prompting at cold start.
 */
export function startLocalNetworkWatch(): void {
  if (started) return;
  started = true;
  subscribeSnap(() => {
    scanDisconnectedHubs();
  });
  scanDisconnectedHubs();
  const onResume = () => {
    const hubs = getSnap().state?.hubs || [];
    const anyDown = hubs.some((h) => h.state === "disconnected");
    if (anyDown || isLocalNetworkBlockedState(perm)) {
      void refreshLocalNetworkPermission().then((next) => {
        // Re-classify disconnected hubs on resume so split-DNS hosts pick up
        // network changes (e.g. moving from cellular to home Wi-Fi).
        if (anyDown && isLocalNetworkBlockedState(next)) {
          for (const h of getSnap().state?.hubs || []) {
            if (h.state === "disconnected") localByUrl.delete(h.url);
          }
          scanDisconnectedHubs();
        }
      });
    }
  };
  document.addEventListener("visibilitychange", () => {
    if (document.visibilityState === "visible") onResume();
  });
  window.addEventListener("hc-resume", onResume);
}

/**
 * The disconnected LAN hub currently blocked by Android 17's local-network
 * permission, or null when permission is not needed / granted or no LAN hub is down.
 */
export function useLocalNetworkBlocked(): { hub: HubStatus; state: LocalNetworkBlockedState } | null {
  useSyncExternalStore(subscribe, () => version);
  const hubs = useSnap().state?.hubs || [];
  if (!isLocalNetworkBlockedState(perm)) return null;
  const hub = hubs.find((h) => h.state === "disconnected" && localByUrl.get(h.url) === true);
  return hub ? { hub, state: perm } : null;
}

/** Per-hub blocked state for Settings > Hubs rows. */
export function useLocalNetworkHubBlocked(hub: HubStatus): LocalNetworkBlockedState | null {
  useSyncExternalStore(subscribe, () => version);
  if (hub.state !== "disconnected" || !isLocalNetworkBlockedState(perm)) return null;
  return localByUrl.get(hub.url) === true ? perm : null;
}

/** Request ACCESS_LOCAL_NETWORK in context and retry immediately on grant. */
export async function allowLocalNetwork(): Promise<LocalNetworkPermission> {
  const next = await api.requestLocalNetworkPermission().catch(() => perm);
  if (next !== perm) {
    perm = next;
    notify();
  }
  if (next === "granted") {
    void api.retryNow().catch(() => {});
  }
  return next;
}

/** Open Android Settings > Apps > Hubchat so the user can turn on Nearby devices. */
export async function openLocalNetworkSettings(): Promise<boolean> {
  const ok = await api.openApp("app_settings").catch(() => false);
  if (!ok) toast("Couldn't open Android's app settings.");
  return ok;
}

/** True when Android reports an active VPN (Android 17 LNP exempts TRANSPORT_VPN traffic). */
export async function isVpnActive(): Promise<boolean> {
  return (await api.vpnActive().catch(() => null)) === true;
}

/**
 * Resolve current local-network permission for a LAN-classified target.
 * When `promptIfCanAsk` is true and permission is `can_ask`, requests it once.
 * Returns `"ok"` when granted/not_needed, otherwise the blocked state.
 */
export async function resolveLocalNetworkPermission(
  promptIfCanAsk: boolean,
): Promise<"ok" | LocalNetworkBlockedState> {
  let p = await refreshLocalNetworkPermission();
  if (!isLocalNetworkBlockedState(p)) return "ok";
  if (p === "can_ask" && promptIfCanAsk) {
    p = await api.requestLocalNetworkPermission().catch(() => p);
    if (p !== perm) {
      perm = p;
      notify();
    }
    if (!isLocalNetworkBlockedState(p)) return "ok";
  }
  return p;
}

/**
 * Contextual pre-check before probing `target` on Android:
 * - Non-LAN targets (Tailscale, public hosts, loopback) return "ok" without prompting.
 * - LAN targets when `can_ask` prompt once if `promptIfCanAsk` is true, returning "ok" on grant.
 * - Blocked targets return "can_ask" or "denied_permanently".
 */
export async function checkLocalNetworkFor(
  target: string,
  promptIfCanAsk: boolean,
): Promise<"ok" | LocalNetworkBlockedState> {
  const local = await api.isLocalNetworkTarget(target).catch(() => false);
  if (!local) return "ok";
  return resolveLocalNetworkPermission(promptIfCanAsk);
}

const HUB_INVITE_REFUSAL_RE = /refused this invite|could not redeem this invite|different hub|does not support secure-hub invites|already used|expired|revoked|not a valid|has no hub address|only reach a hub over https/i;

export type InviteJoinOutcome =
  | { ok: true; res: AcceptInviteFileResult }
  | { ok: false; kind: "local-network"; state: LocalNetworkBlockedState }
  | { ok: false; kind: "error"; error: string };

/**
 * Shared Android 17 Local Network Protection guard for joining a hub via a
 * `.mailhub-invite` file (used by both first-run Onboarding and InviteFileModal).
 * Matches HubAdder / SetupFlow / JoinLink:
 * - Non-LAN targets (Tailscale, public HTTPS, loopback) skip prompting.
 * - LAN-only targets with no active VPN resolve permission before calling the hub.
 * - Active VPN (Android 17 TRANSPORT_VPN exemption) or mixed non-LAN + LAN targets
 *   attempt the join first; only on a reachability error (not a hub-level refusal)
 *   do they check/request local network permission and retry once on grant.
 */
export async function acceptInviteWithLocalNetwork(opts: {
  raw: string;
  targetHub: string | null;
  candidates: readonly string[];
  platform: "desktop" | "android";
  web: boolean;
  promptIfCanAsk?: boolean;
  skipLocalCheck?: boolean;
}): Promise<InviteJoinOutcome> {
  const runAccept = async (): Promise<
    { ok: true; res: AcceptInviteFileResult } | { ok: false; kind: "error"; error: string }
  > => {
    try {
      return { ok: true, res: await api.acceptHubInviteFile(opts.raw, opts.targetHub) };
    } catch (e) {
      return { ok: false, kind: "error", error: safeInviteError(errText(e), "Joining failed.") };
    }
  };
  if (opts.platform !== "android" || opts.web || opts.skipLocalCheck || opts.candidates.length === 0) {
    return runAccept();
  }
  const promptIfCanAsk = opts.promptIfCanAsk ?? true;
  const flags = await Promise.all(opts.candidates.map((c) => api.isLocalNetworkTarget(c).catch(() => false)));
  const anyLocal = flags.some(Boolean);
  if (!anyLocal) return runAccept();
  const allLocal = flags.every(Boolean);
  const vpn = await isVpnActive();
  if (allLocal && !vpn) {
    const ln = await resolveLocalNetworkPermission(promptIfCanAsk);
    if (ln !== "ok") return { ok: false, kind: "local-network", state: ln };
    return runAccept();
  }
  const first = await runAccept();
  if (first.ok || HUB_INVITE_REFUSAL_RE.test(first.error)) return first;
  const before = await refreshLocalNetworkPermission();
  if (isLocalNetworkBlockedState(before)) {
    const after = await resolveLocalNetworkPermission(promptIfCanAsk);
    if (after !== "ok") return { ok: false, kind: "local-network", state: after };
    return runAccept();
  }
  return first;
}

/**
 * Subscribe to app resume via both document visibilitychange and native
 * MainActivity.onResume (`hc-resume`), covering split-screen / multi-window Settings.
 */
export function useOnResume(active: boolean, onResume: () => void): void {
  const ref = useRef(onResume);
  ref.current = onResume;
  useEffect(() => {
    if (!active) return;
    const onVis = () => {
      if (document.visibilityState === "visible") ref.current();
    };
    const onNative = () => {
      ref.current();
    };
    document.addEventListener("visibilitychange", onVis);
    window.addEventListener("hc-resume", onNative);
    return () => {
      document.removeEventListener("visibilitychange", onVis);
      window.removeEventListener("hc-resume", onNative);
    };
  }, [active]);
}
