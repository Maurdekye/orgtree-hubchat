// Confirm dialog for opening or importing a `.mailhub-invite` file (Hubchat 1.8.1).
//
// Rules enforced:
// - Double-click / OS Open With / Android Share never redeems until the user clicks Join.
// - Address-less files (including legacy 2.10.0 `invite create --json` output) open on
//   Step 1 ("Enter hub address") first, then move to Step 2 (confirm details + Join).
// - Files with `hubs` open directly on Step 2 (hub name & address, label, expiry, Join).
// - If opened before an identity exists or during Linux store-mismatch, held in memory
//   until the identity is ready.
import { useEffect, useState, useSyncExternalStore, type ReactNode } from "react";
import { api, type AcceptInviteFileResult, type PendingInviteFile } from "../api";
import { Icon } from "../lib/icons";
import { formatInviteExpiry, hubOfInvite, parseInviteFile, stripControls, type ParsedInviteFile } from "../lib/inviteFile";
import { errText } from "../lib/native";
import { FINISH_IDENTITY_NOTICE, isMismatchState } from "../lib/mismatchFlow";
import { getSnap, refreshDirectory, refreshState, useSnap } from "../lib/store";
import { toast } from "../lib/toast";
import { useBackCloses } from "./HubHelp";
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

let activeReq: InviteFileDialogReq | null = null;
let heldReq: Omit<InviteFileDialogReq, "n"> | null = null;
let seq = 0;
const subs = new Set<() => void>();
const notify = () => subs.forEach((f) => f());

export function openInviteFileDialog(req: Omit<InviteFileDialogReq, "n">): void {
  const st = getSnap().state;
  if (isMismatchState(st)) {
    heldReq = req;
    toast(FINISH_IDENTITY_NOTICE);
    notify();
    return;
  }
  if (!st?.me) {
    heldReq = req;
    toast("Finish setting up your identity to join this hub.");
    notify();
    return;
  }
  heldReq = null;
  activeReq = { ...req, n: ++seq };
  notify();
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
  notify();
}

export function syncInviteFileGate(mismatch: boolean, canOpen: boolean): void {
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
    }
    return;
  }
  if (canOpen && !activeReq && heldReq) {
    const next = heldReq;
    heldReq = null;
    activeReq = { ...next, n: ++seq };
    notify();
  }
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
  let parseErr: string | null = req.error ?? null;
  if (!parseErr) {
    try {
      parsed = parseInviteFile(req.raw ?? "");
    } catch (e) {
      parseErr = errText(e);
    }
  }

  const fixedHub = req.fixedHub?.trim() || null;
  const needsAddress = Boolean(parsed && parsed.hubs.length === 0 && !fixedHub);
  const [step, setStep] = useState<"address" | "confirm">(needsAddress ? "address" : "confirm");
  const [enteredHub, setEnteredHub] = useState(fixedHub ?? "");
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState<string | null>(null);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape" && !busy) {
        e.preventDefault();
        closeInviteFileDialog();
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [busy]);

  const close = () => {
    if (!busy) closeInviteFileDialog();
  };
  // Android's Back closes this screen, and leaves the chat under it
  useBackCloses(platform === "android", () => { close(); return !busy; });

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
    if (web && !/^https:\/\//i.test(trimmed) && !/^http:\/\/(localhost|127\.0\.0\.1|\[::1\])(?::|\/|$)/i.test(trimmed)) {
      setErr("Hubchat Web can only reach a hub over HTTPS (https://…).");
      return;
    }
    setErr(null);
    setStep("confirm");
  };

  const join = async () => {
    if (busy) return;
    setBusy(true);
    setErr(null);
    req.onTry?.({ busy: true, error: null });
    try {
      const target = fixedHub || (needsAddress ? enteredHub.trim() : null);
      const res = await api.acceptHubInviteFile(parsed!.raw, target);
      await refreshState();
      await refreshDirectory();
      toast(
        res.already_connected
          ? (res.re_enabled ? `Re-enabled ${res.hub_name} with new token` : `Updated access token for ${res.hub_name}`)
          : `Joined ${res.hub_name}`,
      );
      req.onTry?.({ busy: false, error: null, url: res.url });
      req.onJoined?.(res);
      closeInviteFileDialog();
    } catch (e) {
      // it can quote the hub's own words; "invalid input: " is the core's own prefix
      const why = stripControls(errText(e).replace(/^invalid input: /, ""), 500) ?? "Joining failed.";
      setErr(why);
      req.onTry?.({ busy: false, error: why });
    } finally {
      setBusy(false);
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
      <div className="probe-card" style={{ marginTop: 0, marginBottom: 10 }}>
        <Icon name="dns" />
        <div style={{ minWidth: 0 }}>
          <b><bdi>{matchedExisting?.name || parsed.hubName || displayHubs[0]}</bdi></b>
          {displayHubs.map((u) => (
            <div key={u} className="mono" style={{ fontSize: 12.5, wordBreak: "break-all" }}>{u}</div>
          ))}
          {parsed.label ? <div className="help" style={{ marginTop: 4 }}>Label: <b>{parsed.label}</b></div> : null}
          {expiry ? (
            <div className={"help" + (expiry.expired ? " bad" : "")} style={{ marginTop: 2 }}>
              Expires: {expiry.text}
            </div>
          ) : null}
        </div>
      </div>
      <div className="help" style={{ marginBottom: 8 }}>
        {matchedExisting
          ? (matchedExisting.state === "disabled"
            ? "This hub is already in Hubchat (disabled). Joining will redeem the invite, save the new access token, and re-enable it."
            : "This hub is already in Hubchat. Joining will redeem the invite and update its saved access token.")
          : "Nothing is redeemed until you click Join. Hubchat will redeem this invite for this device's own access token and add the hub."}
      </div>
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
        <button type="button" className="btn ghost" disabled={busy} onClick={() => { setErr(null); setStep("address"); }}>
          Back
        </button>
      ) : null}
      <button type="button" className="btn ghost" disabled={busy} onClick={close}>Cancel</button>
      <button type="button" className="btn primary" disabled={busy} onClick={() => void join()}>
        {busy ? "Joining…" : matchedExisting ? "Redeem & update" : "Join"}
      </button>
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
