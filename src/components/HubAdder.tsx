// Add a hub: type an address, Check it (GET /healthz through the core), then
// add it. A hub may be added while unreachable; the core keeps retrying.
// Used by onboarding and by Settings › Hubs. With `onPick` it only checks:
// linking a new device needs a reachable hub but adds nothing yet.
// "Don't have a mail hub?" under the field (and a link in the "Can't reach
// that hub" card) opens the hub help in place.
import { useEffect, useRef, useState } from "react";
import { api, type Probe } from "../api";
import { Icon } from "../lib/icons";
import { bytes } from "../lib/format";
import { copyText, errText } from "../lib/native";
import { hubVersion } from "../lib/peers";
import { refreshState } from "../lib/store";
import { allowLocalNetwork, isLocalNetworkBlockedState, isVpnActive, openLocalNetworkSettings, refreshLocalNetworkPermission, resolveLocalNetworkPermission, useOnResume, type LocalNetworkBlockedState } from "../lib/localNetwork";
import { HubHelp } from "./HubHelp";
import { foundWhere } from "./HubReview";
import { LocalNetworkCard } from "./LocalNetworkCard";
import { NoteCard, usePlatform, useWeb } from "./ui";

type Phase =
  | { k: "idle" }
  | { k: "checking"; input: string }
  | { k: "local-network"; input: string; state: LocalNetworkBlockedState }
  | { k: "result"; p: Probe }
  | { k: "adding" }
  | { k: "error"; msg: string };

/** A hub suggested to the person (Hubchat Web, spec R6.2a): its address and what its check found
 *  (null: being checked). */
export interface Suggested { address: string; p: Probe | null }

/** `initial`: an address to start from (a scanned link's hub this device couldn't reach).
 *  `found`: hubs already checked, each offered as the card its check gives, until the user types an
 *  address; `onRecheck`: check one of them again. */
export function HubAdder({ onAdded, onPick, existing, autoFocus, onCancel, initial, found, onRecheck }: { found?: Suggested[]; onRecheck?: (address: string) => void; onAdded?: (url: string, name: string) => void; onPick?: (url: string, name: string) => void; existing: string[]; autoFocus?: boolean; onCancel?: () => void; initial?: string }) {
  const platform = usePlatform();
  // Hubchat Web: a page may only call https (spec R2.2)
  const web = useWeb();
  const [value, setValue] = useState(initial ?? "");
  const [ph, setPh] = useState<Phase>({ k: "idle" });
  const [help, setHelp] = useState(false);
  const [helpAsk, setHelpAsk] = useState(0);
  const helpRef = useRef<HTMLDivElement>(null);
  // the card's link opens the help and brings it into view
  useEffect(() => { if (helpAsk) helpRef.current?.scrollIntoView({ block: "start", behavior: "smooth" }); }, [helpAsk]);
  const showHelp = () => { setHelp(true); setHelpAsk((n) => n + 1); };

  const runCheck = async (opts?: { prompt?: boolean; skipLocalCheck?: boolean }) => {
    const input = value.trim(); if (!input) return;
    setPh({ k: "checking", input });
    try {
      if (platform === "android" && !web && !opts?.skipLocalCheck) {
        const local = await api.isLocalNetworkTarget(input).catch(() => false);
        if (local) {
          const vpn = await isVpnActive();
          if (!vpn) {
            const ln = await resolveLocalNetworkPermission(opts?.prompt ?? true);
            if (ln !== "ok") {
              setPh({ k: "local-network", input, state: ln });
              return;
            }
          } else {
            // Active VPN: Android 17 exempts TRANSPORT_VPN traffic, so probe first
            // before showing a local-network permission prompt or denial card.
            const p = await api.probeHub(input);
            if (p.result !== "unreachable") {
              setPh({ k: "result", p });
              return;
            }
            const before = await refreshLocalNetworkPermission();
            if (isLocalNetworkBlockedState(before)) {
              const after = await resolveLocalNetworkPermission(opts?.prompt ?? true);
              if (after !== "ok") {
                setPh({ k: "local-network", input, state: after });
                return;
              }
              setPh({ k: "result", p: await api.probeHub(input) });
              return;
            }
            setPh({ k: "result", p });
            return;
          }
        }
      }
      setPh({ k: "result", p: await api.probeHub(input) });
    } catch (e) { setPh({ k: "error", msg: errText(e) }); }
  };
  const check = () => void runCheck({ prompt: true });
  const allowFromLocalNetwork = async (input: string) => {
    setPh({ k: "checking", input });
    const next = await allowLocalNetwork();
    if (!isLocalNetworkBlockedState(next)) {
      await runCheck({ skipLocalCheck: true });
      return;
    }
    setPh({ k: "local-network", input, state: next });
  };
  const retryFromLocalNetwork = async (input: string, state: LocalNetworkBlockedState) => {
    const p = await refreshLocalNetworkPermission();
    if (!isLocalNetworkBlockedState(p)) {
      await runCheck({ skipLocalCheck: true });
      return;
    }
    // WireGuard / corporate VPN escape hatch: Android 17 exempts TRANSPORT_VPN traffic.
    if (await isVpnActive()) {
      setPh({ k: "checking", input });
      try {
        const res = await api.probeHub(input);
        if (res.result !== "unreachable") {
          setPh({ k: "result", p: res });
          return;
        }
      } catch { /* fall back to local-network card */ }
      setPh({ k: "local-network", input, state: p });
      return;
    }
    setPh({ k: "local-network", input, state: p || state });
  };
  useOnResume(platform === "android" && !web && ph.k === "local-network", () => {
    void api.localNetworkPermission().then((p) => {
      if (!isLocalNetworkBlockedState(p)) void runCheck({ skipLocalCheck: true });
    }, () => {});
  });
  /** `found`: the address the check reached (a bare host's port, user 23:46Z). */
  const add = async (name: string, found?: string) => {
    const input = found || value.trim();
    setPh({ k: "adding" });
    try {
      const url = await api.addHub(input);
      await refreshState();
      setValue(""); setPh({ k: "idle" });
      onAdded?.(url, name);
    } catch (e) { setPh({ k: "error", msg: errText(e) }); }
  };

  let card = null;
  if (ph.k === "checking") card = <div className="probe-card busy"><span className="spin" /><div>Reaching <span className="mono">{ph.input}</span>…</div></div>;
  if (ph.k === "local-network") {
    card = (
      <LocalNetworkCard
        state={ph.state}
        onAllow={() => void allowFromLocalNetwork(ph.input)}
        onOpenSettings={() => void openLocalNetworkSettings()}
        onRetry={() => void retryFromLocalNetwork(ph.input, ph.state)}
        extra={onPick ? null : <button className="btn ghost" onClick={() => add(ph.input.replace(/^https?:\/\//, ""), ph.input)}>Add anyway and keep trying</button>}
      />
    );
  }
  if (ph.k === "adding") card = <div className="probe-card busy"><span className="spin" /><div>Adding the hub…</div></div>;
  if (ph.k === "error") card = <div className="probe-card bad"><Icon name="error" /><div><b>Couldn't add that hub</b>{ph.msg}</div></div>;
  /** What a check found, as a card. `retry`: check that address again. */
  const resultCard = (p: Probe, retry: () => void, key?: string) => {
    let card = null;
    const dupe = p.result !== "invalid" && existing.includes(p.url);
    if (dupe) card = <div key={key} className="probe-card bad"><Icon name="error" /><div><b>Already added</b>You already use <span className="mono">{p.url}</span>.</div></div>;
    else if (p.result === "connected") {
      card = (
        <div className="probe-card ok" key={key}><Icon name="check_circle" />
          <div><b>{p.discovered ? <>Found {p.name} {foundWhere(p.url)}</> : <>Connected to {p.name}</>}</b><span className="mono">{p.url}</span> · hub version {hubVersion(p)} · files up to {bytes(p.max_attachment_bytes)} per message
            <div className="acts">{onPick
              ? <button className="btn primary" onClick={() => onPick(p.url, p.name)}><Icon name="check" />Use {p.name}</button>
              : <button className="btn primary" onClick={() => add(p.name, p.url)}><Icon name="add" />Add {p.name}</button>}</div>
          </div>
        </div>
      );
    } else if (p.result === "unreachable") {
      card = (
        <div className="probe-card bad" key={key}><Icon name="error" />
          <div><b>Can't reach that hub</b>{key ? <><span className="mono">{p.url}</span> can't be reached right now: </> : null}{p.error}.{onPick ? " Linking needs a hub this device can reach." : ""} Check the address, that the hub is running, and that this device is on its network. <button type="button" className="link hubhelp-open" onClick={showHelp}>How to run and reach a hub</button>
            <div className="acts"><button className="btn" onClick={retry}><Icon name="refresh" />Try again</button>{onPick ? null : <button className="btn ghost" onClick={() => add(p.url.replace(/^https?:\/\//, ""), key ? p.url : undefined)}>Add anyway and keep trying</button>}</div>
          </div>
        </div>
      );
    } else if (p.result === "not_allowed") {
      card = (
        <div className="probe-card bad" key={key}><Icon name="error" />
          <div><b>This hub doesn't allow this web app yet</b>Something answers at <span className="mono">{p.url}</span>, but it doesn't let this web app in. If it is your hub, its owner needs to add <span className="mono">{p.origin}</span> to the hub's web app addresses.
            <div className="acts"><button className="btn" onClick={() => void copyText(p.origin, "Address copied")}><Icon name="copy" />Copy address</button><button className="btn" onClick={retry}><Icon name="refresh" />Try again</button></div>
          </div>
        </div>
      );
    } else if (p.result === "not_a_hub") {
      card = <div className="probe-card bad" key={key}><Icon name="error" /><div><b>Not an Orgtree mail hub</b>Something answered at <span className="mono">{p.url}</span>, but it isn't a hub: {p.error}</div></div>;
    } else {
      card = <div className="probe-card bad" key={key}><Icon name="error" /><div><b>Check the address</b>{p.error}</div></div>;
    }
    return card;
  };
  if (ph.k === "result") card = resultCard(ph.p, check);
  // suggestions show while the person has typed nothing; one already added is not offered again
  const offered = ph.k === "idle" && !value.trim()
    ? (found ?? []).filter((f) => !f.p || (f.p.result !== "invalid" && !existing.includes(f.p.url)))
    : [];
  const suggestions = offered.map((f) => f.p
    ? resultCard(f.p, () => onRecheck?.(f.address), "s:" + f.address)
    : <div className="probe-card busy" key={"s:" + f.address}><span className="spin" /><div>Reaching <span className="mono">{f.address}</span>…</div></div>);

  const busy = ph.k === "checking" || ph.k === "adding";
  const checkBtn = <button className={"btn" + (platform === "android" ? " block" : "")} onClick={check} disabled={!value.trim() || busy}><Icon name="link" />Check</button>;
  return (
    <>
      <div className="field">
        <label htmlFor="hub-in">Hub address</label>
        <div style={{ display: "flex", gap: 8 }}>
          <label className="input" style={{ flex: 1 }}>
            <Icon name="dns" />
            <input id="hub-in" value={value} autoFocus={autoFocus} placeholder="hub.office.lan or 10.0.0.5:7371" autoComplete="off" spellCheck={false} autoCapitalize="off" inputMode="url"
              onChange={(e) => { setValue(e.target.value); if (ph.k !== "checking" && ph.k !== "adding") setPh({ k: "idle" }); }}
              onKeyDown={(e) => { if (e.key === "Enter") { e.preventDefault(); void check(); } }} />
          </label>
          {platform === "desktop" ? checkBtn : null}
          {platform === "desktop" && onCancel ? <button className="btn ghost" onClick={onCancel}>Cancel</button> : null}
        </div>
        {web
          ? <div className="help">Hubchat Web reaches a hub only over HTTPS: enter its <span className="mono">https://</span> address.</div>
          : <div className="help">No <span className="mono">http://</span>? Hubchat adds it. No port? Hubchat tries the hub's usual ports.</div>}
      </div>
      {suggestions}
      {card}
      {platform === "android" ? <div className="pad" style={{ marginBottom: 8 }}>{checkBtn}</div> : null}
      <HubHelp ref={helpRef} open={help} onToggle={setHelp} />
      <NoteCard icon="privacy"><b>The hub can read your messages.</b> The hub's operator can read messages that pass through it; everyone on a hub is listed in its directory. Only use hubs run by people you trust.</NoteCard>
    </>
  );
}
