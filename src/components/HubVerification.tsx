import { useEffect, useId, useRef, useState, type ReactNode } from "react";
import { createPortal } from "react-dom";
import { api, type HubStatus, type RouteComparison, type RouteVerification } from "../api";
import { toast } from "../lib/toast";
import { Modal, ModalHead, useDialogFocus, usePlatform } from "./ui";

// The core independently refuses enrollment in production. Leave this
// surface dormant pending operator rollout and runtime verification.
export const SHOW_HUB_VERIFICATION = false;

const labels: Record<RouteVerification["status"], string> = {
  inactive: "",
  legacy: "This hub does not offer signing keys.",
  unavailable: "Signing key unavailable.",
  admission_required: "A valid member token is required.",
  unverified: "Signing key unverified.",
  verified: "Signing key verified.",
  suspended: "Signing key verification suspended.",
};

export function HubVerification({ hub }: { hub: HubStatus }) {
  const [state, setState] = useState<RouteVerification | null>(null);
  const [open, setOpen] = useState(false);
  useEffect(() => {
    if (!SHOW_HUB_VERIFICATION || open) return;
    let current = true;
    void api.routeVerification(hub.url).then(
      (next) => { if (current) setState(next); },
      () => { if (current) setState({ status: "unavailable", confirmed_ms: null }); },
    );
    return () => { current = false; };
  }, [hub, open]);
  if (!SHOW_HUB_VERIFICATION || !state || state.status === "inactive") return null;
  const canCheck = ["unverified", "verified", "suspended"].includes(state.status);
  return <>
    <br />{labels[state.status]}
    {state.confirmed_ms != null && <> Last confirmed here on {new Date(state.confirmed_ms).toLocaleString()}.</>}
    {canCheck && <> <button type="button" className="btn ghost" onClick={() => setOpen(true)}>Compare signing key</button></>}
    {open && createPortal(<CompareKey url={hub.url} onClose={() => setOpen(false)} />, document.body)}
  </>;
}

function cancel(id: string) {
  void api.cancelComparison(id).catch(() => { /* The original engine may already have stopped. */ });
}

function CompareKey({ url, onClose }: { url: string; onClose: () => void }) {
  const platform = usePlatform();
  const [choices, setChoices] = useState<RouteComparison[]>([]);
  const [choice, select] = useState<RouteComparison | null>(null);
  const [matched, setMatched] = useState(false);
  const [saving, setSaving] = useState(false);
  const [failed, setFailed] = useState(false);
  const active = useRef<{ id?: string; claimed?: boolean } | null>(null);
  function invalidate() {
    const attempt = active.current;
    active.current = null;
    if (attempt?.id) cancel(attempt.id);
  }
  function close() { invalidate(); onClose(); }

  useEffect(() => {
    const attempt: { id?: string } = {};
    active.current = attempt;
    const begin = async () => {
      try {
        const id = await api.beginComparison(url);
        if (active.current !== attempt) { cancel(id); return; }
        attempt.id = id;
        const rows = await api.comparisonChoices(id);
        if (active.current !== attempt) return;
        const current = rows.find((c) => c.role === "current");
        if (!current) throw new Error();
        setChoices(rows);
        select(current);
      } catch {
        if (active.current === attempt) { invalidate(); setFailed(true); }
      }
    };
    void begin();
    return invalidate;
  }, [url]);

  useEffect(() => {
    const escape = (e: KeyboardEvent) => {
      if (e.key === "Escape") { e.preventDefault(); e.stopPropagation(); close(); }
    };
    window.addEventListener("keydown", escape, true);
    return () => window.removeEventListener("keydown", escape, true);
  });

  async function confirm() {
    const attempt = active.current;
    if (!attempt?.id || attempt.claimed || !matched || !choice) return;
    attempt.claimed = true;
    setSaving(true);
    try {
      await api.confirmComparison(attempt.id, choice);
      if (active.current !== attempt) return;
      active.current = null;
      onClose();
      toast(choice.role === "current" ? "Signing key verified on this device" : "Historical key verified on this device");
    } catch {
      if (active.current === attempt) { invalidate(); setFailed(true); setSaving(false); }
    }
  }

  const body = <div style={{ overflowWrap: "anywhere" }}>
    <p>Check the saved address with the operator through a trusted channel. Compare every field with the operator?s local key list. Leave the key unverified if you cannot check it independently.</p>
    <b>Saved address</b><div className="mono" dir="ltr">{url}</div>
    {failed ? <p role="alert">Could not verify this key. Check the connection and membership, then start a new comparison.</p>
      : !choice ? <p role="status">Checking the saved hub?</p>
      : <>
        {choices.length > 1 && <label>Signing key <select value={choice.version} disabled={saving} onChange={(e) => {
          select(choices.find((c) => c.version === e.target.value) ?? null);
          setMatched(false);
        }}>{choices.map((c) => <option key={c.version} value={c.version}>{c.role} ? version {c.version}</option>)}</select></label>}
        <dl>
          <dt>Hub UUID</dt><dd className="mono" dir="ltr">{choice.hub_id}</dd>
          <dt>Version</dt><dd className="mono" dir="ltr">{choice.version}</dd>
          <dt>Role</dt><dd>{choice.role}</dd>
          <dt>Fingerprint</dt><dd className="mono" dir="ltr" style={{ whiteSpace: "normal", overflowWrap: "anywhere" }}>{choice.fingerprint}</dd>
        </dl>
        {choice.role === "historical" && <p>Verifying a historical key leaves the current key unchanged.</p>}
        <label><input type="checkbox" checked={matched} disabled={saving} onChange={(e) => setMatched(e.target.checked)} /> I independently checked the address, UUID, version, role and full fingerprint.</label>
      </>}
  </div>;
  const actions = <>
    <button type="button" className="btn ghost" onClick={close}>{failed ? "Close" : "Cancel"}</button>
    {!failed && <button type="button" className="btn primary" disabled={!matched || !choice || saving} onClick={() => void confirm()}>
      {saving ? "Checking?" : "Verify on this device"}
    </button>}
  </>;
  if (platform === "android") return <KeyDialog close={close} actions={actions}>{body}</KeyDialog>;
  return <Modal className="confirm" onClose={close}>
    <ModalHead title="Compare signing key" onClose={close} />
    <div className="modal-b">{body}</div>
    <div className="modal-f">{actions}</div>
  </Modal>;
}

function KeyDialog({ close, children, actions }: { close: () => void; children: ReactNode; actions: ReactNode }) {
  const title = useId();
  const dlg = useDialogFocus();
  return <>
    <div className="sheet-scrim" onClick={close} />
    <div className="dialog" role="dialog" aria-modal="true" aria-labelledby={title} tabIndex={-1} ref={dlg.ref} onKeyDown={dlg.onKeyDown}>
      <h4 id={title}>Compare signing key</h4>
      <div style={{ maxHeight: "55dvh", overflowY: "auto" }}>{children}</div>
      <div className="acts">{actions}</div>
    </div>
  </>;
}
