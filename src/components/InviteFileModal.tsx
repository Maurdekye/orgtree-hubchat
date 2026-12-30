// Confirm dialog for opening or importing a `.mailhub-invite` file (Hubchat 1.8.1).
//
// Rules enforced:
// - Double-click / OS Open With / Android Share never redeems until the user clicks Join.
// - Address-less files (including legacy 2.10.0 `invite create --json` output) open on
//   Step 1 ("Enter hub address") first, then move to Step 2 (confirm details + Join).
// - Files with `hubs` open directly on Step 2 (hub name & address, label, expiry, Join).
// - If opened before an identity exists or during Linux store-mismatch, held in memory
//   until the identity is ready.
import { useEffect, useRef, useState, useSyncExternalStore, type CSSProperties, type ReactNode } from "react";
import { api, type AcceptInviteFileResult, type PendingInviteFile } from "../api";
import { Icon } from "../lib/icons";
import { formatInviteExpiry, hubOfInvite, isWebReachableHubUrl, parseInviteFile, safeInviteError, type ParsedInviteFile } from "../lib/inviteFile";
import { acceptInviteWithLocalNetwork, allowLocalNetwork, isLocalNetworkBlockedState, openLocalNetworkSettings, useOnResume, type LocalNetworkBlockedState } from "../lib/localNetwork";
import { errText } from "../lib/native";
import { FINISH_IDENTITY_NOTICE, isMismatchState } from "../lib/mismatchFlow";
import { hasActiveSetup } from "../lib/setup";
import { getSnap, refreshDirectory, refreshState, useSnap } from "../lib/store";
import { toast } from "../lib/toast";
import { closeGuide } from "./Guide";
import { useBackCloses } from "./HubHelp";
import { LocalNetworkCard } from "./LocalNetworkCard";
import { Modal, ModalHead, usePlatform, useWeb } from "./ui";

export interface InviteFileDialogReq {
  n: number;
  raw?: string | null;
  error?: string | null;
  name?: string | null;
  fixedHub?: string | null;
  onJoined?: (res: AcceptInviteFileResult) => void;
  /** Joining started, or ended: with this error, or at the hub `url`. */
  onTry?: (t: { busy: boolean; error: string | null; url?: string }) => void;
}

export type OnboardingInviteReq = Omit<InviteFileDialogReq, "n">;

let activeReq: InviteFileDialogReq | null = null;
let heldReq: OnboardingInviteReq | null = null;
let setupHeldReq: OnboardingInviteReq | null = null;
let pendingOnboardingReq: OnboardingInviteReq | null = null;
let onboardingHandler: ((req: OnboardingInviteReq) => void) | null = null;
let seq = 0;
const subs = new Set<() => void>();
const notify = () => subs.forEach((f) => f());

const LOST_KEY_INVITE_NOTICE = "Finish bringing your identity back to join this hub.";
const SETUP_ACTIVE_INVITE_NOTICE = "Finish or close setup first — Hubchat kept your invite file.";

export function openInviteFileDialog(req: OnboardingInviteReq): void {
  const st = getSnap().state;
  if (isMismatchState(st)) {
    heldReq = req;
    setupHeldReq = null;
    pendingOnboardingReq = null;
    toast(FINISH_IDENTITY_NOTICE);
    notify();
    return;
  }
  if (st && !st.me && st.key_lost) {
    heldReq = req;
    setupHeldReq = null;
    pendingOnboardingReq = null;
    toast(LOST_KEY_INVITE_NOTICE);
    notify();
    return;
  }
  if (hasActiveSetup()) {
    setupHeldReq = req;
    heldReq = null;
    pendingOnboardingReq = null;
    toast(SETUP_ACTIVE_INVITE_NOTICE);
    notify();
    return;
  }
  if (!st || !st.me) {
    // Route directly into Onboarding's setup invite flow when no identity exists.
    // If Onboarding isn't mounted yet (early boot), park it cleanly without a toast.
    if (st && onboardingHandler) {
      closeGuide();
      pendingOnboardingReq = null;
      setupHeldReq = null;
      onboardingHandler(req);
    } else {
      pendingOnboardingReq = req;
    }
    notify();
    return;
  }
  closeGuide();
  heldReq = null;
  setupHeldReq = null;
  pendingOnboardingReq = null;
  activeReq = { ...req, n: ++seq };
  notify();
}

/** Hold an invite file until the user reaches "Add your hub" or finishes setup with an identity. */
export function holdInviteFileForLater(req: OnboardingInviteReq): void {
  heldReq = req;
  setupHeldReq = null;
  pendingOnboardingReq = null;
  notify();
}

/** Clear any invite file previously held for "Add your hub" (e.g. replaced by a newly chosen setup invite). */
export function clearHeldInviteFile(): void {
  if (!heldReq) return;
  heldReq = null;
  notify();
}

/** Open a held invite file immediately if an identity now exists and no mismatch/setup/dialog is active. */
export function releaseHeldInviteFile(): void {
  const st = getSnap().state;
  if (!st?.me || isMismatchState(st) || hasActiveSetup() || activeReq || !heldReq) return;
  const next = heldReq;
  heldReq = null;
  closeGuide();
  activeReq = { ...next, n: ++seq };
  notify();
}

/** Subscribe Onboarding to receive OS-opened invite files while no identity exists. */
export function useOnboardingInvite(active: boolean, onInvite: (req: OnboardingInviteReq) => void): void {
  const ref = useRef(onInvite);
  ref.current = onInvite;
  useEffect(() => {
    if (!active) return;
    const handler = (req: OnboardingInviteReq) => ref.current(req);
    onboardingHandler = handler;
    if (pendingOnboardingReq && !hasActiveSetup()) {
      const next = pendingOnboardingReq;
      pendingOnboardingReq = null;
      closeGuide();
      handler(next);
    }
    return () => {
      if (onboardingHandler === handler) onboardingHandler = null;
    };
  }, [active]);
}

export function requestPendingInviteFile(file: PendingInviteFile): void {
  openInviteFileDialog({
    raw: file.text ?? null,
    error: file.error ?? null,
    name: file.name ?? null,
  });
}

export function closeInviteFileDialog(): void {
  activeReq = null;
  heldReq = null;
  setupHeldReq = null;
  pendingOnboardingReq = null;
  notify();
}

export function syncInviteFileGate(
  mismatch: boolean,
  canOpenHeld: boolean,
  hasMe = canOpenHeld,
  lostKey = false,
  setupActive = false,
): void {
  if (mismatch) {
    if (activeReq) {
      heldReq = {
        raw: activeReq.raw,
        error: activeReq.error,
        name: activeReq.name,
        fixedHub: activeReq.fixedHub,
        onJoined: activeReq.onJoined,
        onTry: activeReq.onTry,
      };
      activeReq = null;
      notify();
    } else if (setupHeldReq) {
      heldReq = setupHeldReq;
      setupHeldReq = null;
      toast(FINISH_IDENTITY_NOTICE);
      notify();
    } else if (pendingOnboardingReq) {
      heldReq = pendingOnboardingReq;
      pendingOnboardingReq = null;
      toast(FINISH_IDENTITY_NOTICE);
      notify();
    }
    return;
  }
  if (lostKey) {
    if (setupHeldReq) {
      heldReq = setupHeldReq;
      setupHeldReq = null;
      toast(LOST_KEY_INVITE_NOTICE);
      notify();
    } else if (pendingOnboardingReq) {
      heldReq = pendingOnboardingReq;
      pendingOnboardingReq = null;
      toast(LOST_KEY_INVITE_NOTICE);
      notify();
    }
    return;
  }
  if (setupActive) {
    if (pendingOnboardingReq) {
      setupHeldReq = pendingOnboardingReq;
      pendingOnboardingReq = null;
      toast(SETUP_ACTIVE_INVITE_NOTICE);
      notify();
    }
    return;
  }
  if (setupHeldReq) {
    if (hasMe && !activeReq) {
      const next = setupHeldReq;
      setupHeldReq = null;
      closeGuide();
      activeReq = { ...next, n: ++seq };
      notify();
      return;
    }
    if (!hasMe) {
      const next = setupHeldReq;
      setupHeldReq = null;
      if (onboardingHandler) {
        closeGuide();
        onboardingHandler(next);
      } else {
        pendingOnboardingReq = next;
      }
      notify();
      return;
    }
  }
  if (hasMe && !activeReq && pendingOnboardingReq) {
    const next = pendingOnboardingReq;
    pendingOnboardingReq = null;
    closeGuide();
    activeReq = { ...next, n: ++seq };
    notify();
    return;
  }
  if (canOpenHeld && !activeReq && heldReq) {
    const next = heldReq;
    heldReq = null;
    closeGuide();
    activeReq = { ...next, n: ++seq };
    notify();
  }
}

/** Shared hub details preview card used by both InviteFileModal and first-screen Onboarding. */
export function InvitePreviewCard({
  hubName,
  hubs,
  label,
  expiry,
  style,
}: {
  hubName: string;
  hubs: readonly string[];
  label?: string | null;
  expiry?: { text: string; expired: boolean } | null;
  style?: CSSProperties;
}) {
  return (
    <div className="probe-card invite-preview" style={style}>
      <Icon name="dns" />
      <div style={{ minWidth: 0 }}>
        <b><bdi>{hubName}</bdi></b>
        {hubs.map((u) => (
          <div key={u} className="mono" style={{ fontSize: 12.5, wordBreak: "break-all" }}>{u}</div>
        ))}
        {label ? <div className="help" style={{ marginTop: 4 }}>Label: <b className="inl">{label}</b></div> : null}
        {expiry ? (
          <div className={"help" + (expiry.expired ? " bad" : "")} style={{ marginTop: 2 }}>
            Expires: {expiry.text}
          </div>
        ) : null}
      </div>
    </div>
  );
}

export function useInviteFileReq(): InviteFileDialogReq | null {
  return useSyncExternalStore(
    (f) => {
      subs.add(f);
      return () => {
        subs.delete(f);
      };
    },
    () => activeReq,
  );
}

export function InviteFileModal() {
  const req = useInviteFileReq();
  if (!req) return null;
  return <InviteFileModalInner key={req.n} req={req} />;
}

function InviteFileModalInner({ req }: { req: InviteFileDialogReq }) {
  const platform = usePlatform();
  const web = useWeb();
  const snap = useSnap();
  const hubs = snap.state?.hubs ?? [];

  let parsed: ParsedInviteFile | null = null;
  let parseErr: string | null = req.error ? safeInviteError(req.error) : null;
  if (!parseErr) {
    try {
      parsed = parseInviteFile(req.raw ?? "");
    } catch (e) {
      parseErr = safeInviteError(errText(e), "Not a valid .mailhub-invite file.");
    }
  }

  const fixedHub = req.fixedHub?.trim() || null;
  const needsAddress = Boolean(parsed && parsed.hubs.length === 0 && !fixedHub);
  const [step, setStep] = useState<"address" | "confirm">(needsAddress ? "address" : "confirm");
  const [enteredHub, setEnteredHub] = useState(fixedHub ?? "");
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState<string | null>(null);
  const [lnState, setLnState] = useState<LocalNetworkBlockedState | null>(null);
  const busyRef = useRef(false);
  const aliveRef = useRef(true);
  const joinRef = useRef<(opts?: { promptIfCanAsk?: boolean; skipLocalCheck?: boolean }) => Promise<void>>(async () => {});

  useEffect(() => {
    aliveRef.current = true;
    return () => { aliveRef.current = false; };
  }, []);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape" && !busyRef.current) {
        e.preventDefault();
        closeInviteFileDialog();
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);

  const close = () => {
    if (!busyRef.current) closeInviteFileDialog();
  };
  // Android's Back closes this screen, and leaves the chat under it
  useBackCloses(platform === "android", () => { close(); return !busyRef.current; });

  useOnResume(
    platform === "android" && !web && !parseErr && !!parsed && step === "confirm" && lnState !== null,
    () => {
      void api.localNetworkPermission().then((p) => {
        if (aliveRef.current && !busyRef.current && !isLocalNetworkBlockedState(p)) {
          void joinRef.current({ skipLocalCheck: true });
        }
      }, () => {});
    },
  );

  if (parseErr || !parsed) {
    const body = (
      <>
        <div className="probe-card bad" style={{ marginTop: 0 }}>
          <Icon name="error" />
          <div>
            <b>Couldn't open invite file</b>
            {parseErr || "Not a valid .mailhub-invite file."}
          </div>
        </div>
      </>
    );
    const actions = (
      <button type="button" className="btn primary" onClick={close}>Close</button>
    );
    return renderDialog(platform, "Mail hub invite", body, actions, close);
  }

  const expiry = formatInviteExpiry(parsed.expiresAt);
  const explicitTarget = fixedHub || (needsAddress ? enteredHub.trim() : "");
  const displayHubs = explicitTarget ? [explicitTarget] : parsed.hubs;
  const matchedExisting = hubOfInvite(displayHubs, hubs)?.hub;

  const continueFromAddress = () => {
    const trimmed = enteredHub.trim();
    if (!trimmed) {
      setErr("Enter the mail hub address first.");
      return;
    }
    if (web && !isWebReachableHubUrl(trimmed)) {
      setErr("Hubchat Web can only reach a hub over HTTPS (https://…).");
      return;
    }
    setErr(null);
    setLnState(null);
    setStep("confirm");
  };

  const join = async (opts?: { promptIfCanAsk?: boolean; skipLocalCheck?: boolean }) => {
    if (busyRef.current) return;
    busyRef.current = true;
    setBusy(true);
    setErr(null);
    setLnState(null);
    req.onTry?.({ busy: true, error: null });
    try {
      const target = fixedHub || (needsAddress ? enteredHub.trim() : null);
      const outcome = await acceptInviteWithLocalNetwork({
        raw: parsed!.raw,
        targetHub: target,
        candidates: displayHubs,
        platform,
        web,
        promptIfCanAsk: opts?.promptIfCanAsk ?? true,
        skipLocalCheck: opts?.skipLocalCheck ?? false,
      });
      if (!aliveRef.current) return;
      if (outcome.ok) {
        await refreshState();
        await refreshDirectory();
        toast(
          outcome.res.already_connected
            ? (outcome.res.re_enabled ? `Re-enabled ${outcome.res.hub_name} with new token` : `Updated access token for ${outcome.res.hub_name}`)
            : `Joined ${outcome.res.hub_name}`,
        );
        req.onTry?.({ busy: false, error: null, url: outcome.res.url });
        req.onJoined?.(outcome.res);
        closeInviteFileDialog();
        return;
      }
      if (outcome.kind === "local-network") {
        setLnState(outcome.state);
        req.onTry?.({ busy: false, error: null });
        return;
      }
      setErr(outcome.error);
      req.onTry?.({ busy: false, error: outcome.error });
    } finally {
      busyRef.current = false;
      if (aliveRef.current) setBusy(false);
    }
  };
  joinRef.current = join;

  const allowJoin = async () => {
    if (busyRef.current) return;
    busyRef.current = true;
    setBusy(true);
    const next = await allowLocalNetwork();
    busyRef.current = false;
    if (!aliveRef.current) return;
    setBusy(false);
    if (!isLocalNetworkBlockedState(next)) {
      await join({ skipLocalCheck: true });
    } else {
      setLnState(next);
    }
  };

  if (step === "address") {
    const body = (
      <>
        <p style={{ marginTop: 0 }}>
          This invite file{req.name ? <> (<span className="mono">{req.name}</span>)</> : null} doesn't include a hub address.
          Enter the hub address to connect to first.
        </p>
        {parsed.label ? <div className="help" style={{ marginBottom: 8 }}>Invite label: <b>{parsed.label}</b></div> : null}
        {expiry ? (
          <div className={"help" + (expiry.expired ? " bad" : "")} style={{ marginBottom: 8 }}>
            Expires: {expiry.text}
          </div>
        ) : null}
        <div className="field">
          <label htmlFor="invite-hub-addr">Hub address</label>
          <label className="input">
            <Icon name="dns" />
            <input
              id="invite-hub-addr"
              value={enteredHub}
              autoFocus
              placeholder={web ? "https://mailhub.example.com" : "hub.office.lan or https://mailhub.example.com"}
              autoComplete="off"
              spellCheck={false}
              autoCapitalize="off"
              inputMode="url"
              onChange={(e) => { setEnteredHub(e.target.value); setErr(null); }}
              onKeyDown={(e) => { if (e.key === "Enter") { e.preventDefault(); continueFromAddress(); } }}
            />
          </label>
          <div className="help">
            {web
              ? "Hubchat Web reaches a hub only over HTTPS."
              : "You can try this invite against any hub; a wrong hub refuses it without spending it."}
          </div>
        </div>
        {hubs.length > 0 ? (
          <div style={{ marginTop: 6, marginBottom: 8 }}>
            <div className="help" style={{ marginBottom: 4 }}>Or pick an existing hub:</div>
            <div style={{ display: "flex", gap: 6, flexWrap: "wrap" }}>
              {hubs.map((h) => (
                <button
                  key={h.url}
                  type="button"
                  className="btn sm"
                  onClick={() => { setEnteredHub(h.url); setErr(null); }}
                >
                  {h.name}
                </button>
              ))}
            </div>
          </div>
        ) : null}
        {err ? <div className="help bad" style={{ marginTop: 6 }}>{err}</div> : null}
      </>
    );
    const actions = (
      <>
        <button type="button" className="btn ghost" onClick={close}>Cancel</button>
        <button type="button" className="btn primary" disabled={!enteredHub.trim()} onClick={continueFromAddress}>
          Continue
        </button>
      </>
    );
    return renderDialog(platform, "Enter hub address", body, actions, close);
  }

  const title = matchedExisting ? "Update hub access token" : "Join secure mail hub";
  const body = (
    <>
      <InvitePreviewCard
        hubName={matchedExisting?.name || parsed.hubName || displayHubs[0]}
        hubs={displayHubs}
        label={parsed.label}
        expiry={expiry}
        style={{ marginTop: 0, marginBottom: 10 }}
      />
      <div className="help" style={{ marginBottom: 8 }}>
        {matchedExisting
          ? (matchedExisting.state === "disabled"
            ? "This hub is already in Hubchat (disabled). Joining will redeem the invite, save the new access token, and re-enable it."
            : "This hub is already in Hubchat. Joining will redeem the invite and update its saved access token.")
          : "Nothing is redeemed until you click Join. Hubchat will redeem this invite for this device's own access token and add the hub."}
      </div>
      {lnState ? (
        <LocalNetworkCard
          state={lnState}
          onAllow={() => void allowJoin()}
          onOpenSettings={() => void openLocalNetworkSettings()}
          onRetry={() => void join({ promptIfCanAsk: false })}
          busy={busy}
        />
      ) : null}
      {err ? (
        <div className="probe-card bad" style={{ marginBottom: 8 }}>
          <Icon name="error" />
          <div><bdi>{err}</bdi></div>
        </div>
      ) : null}
    </>
  );
  const actions = (
    <>
      {needsAddress ? (
        <button type="button" className="btn ghost" disabled={busy} onClick={() => { setErr(null); setLnState(null); setStep("address"); }}>
          Back
        </button>
      ) : null}
      <button type="button" className="btn ghost" disabled={busy} onClick={close}>Cancel</button>
      {lnState ? null : (
        <button type="button" className="btn primary" disabled={busy} onClick={() => void join()}>
          {busy ? "Joining…" : matchedExisting ? "Redeem & update" : "Join"}
        </button>
      )}
    </>
  );
  return renderDialog(platform, title, body, actions, close);
}

function renderDialog(
  platform: "desktop" | "android",
  title: string,
  body: ReactNode,
  actions: ReactNode,
  onClose: () => void,
) {
  if (platform === "android") {
    return (
      <>
        <div className="sheet-scrim" onClick={onClose} />
        <div className="dialog" role="dialog" aria-modal="true" aria-labelledby="invite-file-title">
          <h4 id="invite-file-title">{title}</h4>
          {body}
          <div className="acts">{actions}</div>
        </div>
      </>
    );
  }
  return (
    <Modal onClose={onClose} className="confirm">
      <ModalHead title={title} onClose={onClose} />
      <div className="modal-b">{body}</div>
      <div className="modal-f">{actions}</div>
    </Modal>
  );
}
