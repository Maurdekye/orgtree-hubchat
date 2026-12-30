// Add a hub: type an address, Check it (GET /healthz through the core), then
// add it. A hub may be added while unreachable; the core keeps retrying.
// Used by onboarding and by Settings › Hubs. With `onPick` it only checks:
// linking a new device needs a reachable hub but adds nothing yet.
// "Don't have a mail hub?" under the field (and a link in the "Can't reach
// that hub" card) opens the hub help in place.
import { useEffect, useRef, useState, type DragEvent } from "react";
import { api, type Probe } from "../api";
import { SHOW_HUB_VERIFICATION } from "./HubVerification";
import { Icon } from "../lib/icons";
import { bytes } from "../lib/format";
import { useFileDrop } from "../lib/drop";
import { isFileDragEvent, parseInviteFile, readDroppedInviteFile, safeInviteError } from "../lib/inviteFile";
import { baseName, copyText, errText, pickInviteFile } from "../lib/native";
import { hubVersion } from "../lib/peers";
import { classifyCredentialInput, parseHubInviteLink, tokenRequiredStatusText } from "../lib/secureHubs";
import { refreshState } from "../lib/store";
import { allowLocalNetwork, isLocalNetworkBlockedState, isVpnActive, openLocalNetworkSettings, refreshLocalNetworkPermission, resolveLocalNetworkPermission, useOnResume, type LocalNetworkBlockedState } from "../lib/localNetwork";
import { HubHelp } from "./HubHelp";
import { foundWhere } from "./HubReview";
import { openInviteFileDialog } from "./InviteFileModal";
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

/** Ephemeral credential collected when picking a hub for linking (not persisted until Confirm). */
export interface HubCredential { token?: string; invite?: string }

/** `initial`: an address to start from (a scanned link's hub this device couldn't reach).
 *  `found`: hubs already checked, each offered as the card its check gives, until the user types an
 *  address; `onRecheck`: check one of them again. */
export function HubAdder({ onAdded, onPick, existing, autoFocus, onCancel, initial, found, onRecheck }: { found?: Suggested[]; onRecheck?: (address: string) => void; onAdded?: (url: string, name: string) => void; onPick?: (url: string, name: string, cred?: HubCredential) => void; existing: string[]; autoFocus?: boolean; onCancel?: () => void; initial?: string }) {
  const platform = usePlatform();
  // Hubchat Web: a page may only call https (spec R2.2)
  const web = useWeb();
  const [value, setValue] = useState(initial ?? "");
  const [ph, setPh] = useState<Phase>({ k: "idle" });
  const [cred, setCred] = useState("");
  const [credUrl, setCredUrl] = useState("");
  const [stageOpen, setStageOpen] = useState(false);
  const [testingTok, setTestingTok] = useState(false);
  const [credErr, setCredErr] = useState<string | null>(null);
  const [inviteFilled, setInviteFilled] = useState(false);
  const [inviteNote, setInviteNote] = useState<string | null>(null);
  const [webOver, setWebOver] = useState(false);
  const [help, setHelp] = useState(false);
  const [helpAsk, setHelpAsk] = useState(0);
  const helpRef = useRef<HTMLDivElement>(null);
  const dropRef = useRef<HTMLDivElement>(null);
  // the card's link opens the help and brings it into view
  useEffect(() => { if (helpAsk) helpRef.current?.scrollIntoView({ block: "start", behavior: "smooth" }); }, [helpAsk]);
  const showHelp = () => { setHelp(true); setHelpAsk((n) => n + 1); };

  const handleInviteText = async (raw: string, name?: string) => {
    setInviteNote(null);
    let parsed;
    try {
      parsed = parseInviteFile(raw);
    } catch (e) {
      setPh({ k: "error", msg: safeInviteError(errText(e), "Not a valid .mailhub-invite file.") });
      return;
    }
    if (onPick) {
      // Device linking: never redeem or persist before the user confirms the link.
      const hubArg = parsed.hubs.length > 0 ? null : (value.trim() || null);
      if (!hubArg && parsed.hubs.length === 0) {
        setCred(parsed.invite);
        setCredUrl("");
        setStageOpen(true);
        setInviteFilled(true);
        setInviteNote("Invite code loaded from file — enter the hub address and press Check.");
        setCredErr(null);
        return;
      }
      setPh({ k: "checking", input: hubArg || parsed.hubs[0] });
      try {
        const probed = await api.probeHubInviteFile(parsed.raw, hubArg);
        setValue(probed.url);
        setCred(parsed.invite);
        setCredUrl(probed.url);
        setStageOpen(true);
        setInviteFilled(true);
        setInviteNote(null);
        setCredErr(null);
        setPh({
          k: "result",
          p: {
            result: "connected",
            url: probed.url,
            name: probed.hub_name,
            version: probed.version,
            max_attachment_bytes: probed.max_attachment_bytes,
            features: probed.features,
            discovered: false,
            secure: probed.secure,
            hub_id: probed.hub_id ?? null,
          },
        });
      } catch (e) {
        setPh({ k: "error", msg: errText(e) });
      }
      return;
    }
    openInviteFileDialog({
      raw: parsed.raw,
      name: name ?? null,
      fixedHub: parsed.hubs.length === 0 && value.trim() ? value.trim() : null,
      onJoined: (res) => {
        setValue(""); setCred(""); setCredUrl(""); setStageOpen(false); setInviteFilled(false); setInviteNote(null); setPh({ k: "idle" });
        onAdded?.(res.url, res.hub_name);
      },
    });
  };

  const importInviteFromPath = async (source: string) => {
    try {
      const raw = await api.readInviteFile(source);
      await handleInviteText(raw, baseName(source));
    } catch (e) {
      setPh({ k: "error", msg: safeInviteError(errText(e)) });
    }
  };

  const pickInvite = async () => {
    try {
      const source = await pickInviteFile(platform);
      if (!source) return;
      await importInviteFromPath(source);
    } catch (e) {
      setPh({ k: "error", msg: safeInviteError(errText(e)) });
    }
  };

  const nativeOver = useFileDrop(dropRef, !web && platform === "desktop", (paths) => {
    if (paths[0]) void importInviteFromPath(paths[0]);
  });

  const onWebDragOver = (e: DragEvent<HTMLDivElement>) => {
    if (!web || !isFileDragEvent(e.dataTransfer)) return;
    e.preventDefault();
    e.stopPropagation();
    setWebOver(true);
  };
  const onWebDragLeave = (e: DragEvent<HTMLDivElement>) => {
    if (!web) return;
    if (!e.currentTarget.contains(e.relatedTarget as Node | null)) setWebOver(false);
  };
  const onWebDrop = async (e: DragEvent<HTMLDivElement>) => {
    if (!web || !isFileDragEvent(e.dataTransfer)) return;
    e.preventDefault();
    e.stopPropagation();
    setWebOver(false);
    const file = e.dataTransfer?.files?.[0];
    if (!file) return;
    try {
      const { raw, name } = await readDroppedInviteFile(file);
      await handleInviteText(raw, name);
    } catch (err) {
      setPh({ k: "error", msg: safeInviteError(errText(err)) });
    }
  };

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
  const add = async (name: string, found?: string, withoutToken = false) => {
    const input = found || value.trim();
    const prev = ph;
    const rawCred = withoutToken ? "" : cred.trim();
    const kind = classifyCredentialInput(rawCred);
    setCredErr(null);
    setPh({ k: "adding" });
    try {
      if (kind === "invite") {
        await api.redeemHubInvite(input, rawCred, true);
      } else if (kind === "token") {
        await api.setHubToken(input, rawCred);
      }
      const url = await api.addHub(input);
      await refreshState();
      setValue(""); setCred(""); setCredUrl(""); setStageOpen(false); setInviteFilled(false); setPh({ k: "idle" });
      onAdded?.(url, name);
    } catch (e) {
      if (prev.k === "result" && rawCred) {
        setPh(prev);
        setCredErr(errText(e));
      } else {
        setPh({ k: "error", msg: errText(e) });
      }
    }
  };
  const testToken = async (url: string) => {
    const raw = cred.trim();
    if (classifyCredentialInput(raw) !== "token") return;
    setTestingTok(true); setCredErr(null);
    try {
      const probed = await api.probeHubWithToken(url, raw);
      if (probed.result === "connected") {
        setPh({ k: "result", p: probed });
      } else {
        setCredErr(probed.error);
      }
    } catch (e) { setCredErr(errText(e)); }
    finally { setTestingTok(false); }
  };
  const onCredChange = (raw: string, targetUrl: string) => {
    const inv = parseHubInviteLink(raw);
    if (inv) {
      setCred(inv.invite);
      setCredUrl(targetUrl);
      setCredErr(inv.url.toLowerCase() !== targetUrl.toLowerCase()
        ? `That invite link is for ${inv.url}, not ${targetUrl}.` : null);
      return;
    }
    setCred(raw);
    setCredUrl(targetUrl);
    setCredErr(null);
  };
  const pickHub = (p: Extract<Probe, { result: "connected" }>) => {
    const raw = (!credUrl || credUrl === p.url) ? cred.trim() : "";
    const kind = classifyCredentialInput(raw);
    if (p.secure && !p.token?.valid && kind === "empty") {
      setCredErr("Enter an access token or invite code for this secure hub.");
      return;
    }
    onPick?.(p.url, p.name, kind === "invite" ? { invite: raw } : kind === "token" ? { token: raw } : undefined);
  };

  const busy = ph.k === "checking" || ph.k === "adding";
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
      const sameTarget = !credUrl || credUrl === p.url;
      const activeCred = sameTarget ? cred : "";
      const credKind = classifyCredentialInput(activeCred);
      const showCred = !!p.secure || (stageOpen && sameTarget) || activeCred.trim().length > 0;
      const needsCred = !!p.secure && !p.token?.valid && credKind === "empty";
      card = (
        <div className="probe-card ok" key={key}><Icon name="check_circle" />
          <div style={{ flex: 1, minWidth: 0 }}><b>{p.discovered ? <>Found {p.name} {foundWhere(p.url)}</> : <>Connected to {p.name}</>}</b><span className="mono">{p.url}</span> · hub version {hubVersion(p)} · files up to {bytes(p.max_attachment_bytes)} per message{p.secure ? " · Secure hub" : ""}
            {p.token ? (
              p.token.valid
                ? <div className="help" style={{ marginTop: 4 }}>Access token valid{p.token.kind ? ` (${p.token.kind})` : ""}{p.token.label ? ` · ${p.token.label}` : ""}.</div>
                : <div className="help bad" style={{ marginTop: 4 }}>{tokenRequiredStatusText(p.token.code, "Access token rejected")}</div>
            ) : null}
            {showCred ? (
              <div style={{ marginTop: 8 }}>
                <div style={{ display: "flex", gap: 6, flexWrap: "wrap" }}>
                  <label className="input" style={{ flex: 1, minWidth: 180 }}>
                    <Icon name="key" />
                    <input type="password" data-streamer-field="1" value={activeCred}
                      aria-label="Access token or invite code"
                      placeholder="Access token (mht1_…) or invite (mhi1_…)"
                      autoComplete="off" spellCheck={false} autoCapitalize="off"
                      onChange={(e) => onCredChange(e.target.value, p.url)} />
                  </label>
                  {credKind === "token"
                    ? <button type="button" className="btn" disabled={testingTok || busy} onClick={() => void testToken(p.url)}>{testingTok ? "Testing…" : "Test token"}</button>
                    : null}
                </div>
                <div className="help" style={{ marginTop: 4 }}>
                  {credKind === "invite"
                    ? (onPick ? "Invite code will be redeemed for linking only until you confirm." : "Invite code will be redeemed for this device's own access token.")
                    : p.secure
                      ? (onPick ? "Used only for linking until you confirm." : "Paste an access token or invite code (or a hubchat://hub invite link).")
                      : "Optional: pre-stage a token or invite before this hub turns on secure mode."}
                </div>
                {credErr ? <div className="help bad" style={{ marginTop: 4 }}>{credErr}</div> : null}
              </div>
            ) : (
              <div style={{ marginTop: 4 }}>
                <button type="button" className="link" onClick={() => { setStageOpen(true); setCredUrl(p.url); }}>Pre-stage access token or invite (optional)</button>
              </div>
            )}
            <div className="acts">{onPick
              ? <button className="btn primary" disabled={testingTok || needsCred} onClick={() => pickHub(p)}><Icon name="check" />Use {p.name}</button>
              : <>
                  <button className="btn primary" disabled={testingTok || needsCred} onClick={() => void add(p.name, p.url)}><Icon name="add" />{credKind === "invite" ? `Redeem & add ${p.name}` : `Add ${p.name}`}</button>
                  {needsCred ? <button className="btn ghost" disabled={testingTok} onClick={() => void add(p.name, p.url, true)}>Add without token</button> : null}
                </>}</div>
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

  const checkBtn = <button className={"btn" + (platform === "android" ? " block" : "")} onClick={check} disabled={!value.trim() || busy}><Icon name="link" />Check</button>;
  const importBtn = <button type="button" className={"btn" + (platform === "android" ? " block" : "")} onClick={() => void pickInvite()} disabled={busy}><Icon name="upload" />Import invite file</button>;
  const dropActive = nativeOver || webOver;
  return (
    <div
      ref={dropRef}
      onDragOver={onWebDragOver}
      onDragLeave={onWebDragLeave}
      onDrop={(e) => void onWebDrop(e)}
      style={dropActive ? { outline: "2px dashed var(--accent)", outlineOffset: 4, borderRadius: 10 } : undefined}
    >
      <div className="field">
        <label htmlFor="hub-in">Hub address</label>
        <div style={{ display: "flex", gap: 8, flexWrap: "wrap" }}>
          <label className="input" style={{ flex: 1, minWidth: 180 }}>
            <Icon name="dns" />
            <input id="hub-in" value={value} autoFocus={autoFocus} placeholder="hub.office.lan, 10.0.0.5:7371, or hubchat://hub invite link" autoComplete="off" spellCheck={false} autoCapitalize="off" inputMode="url"
              onChange={(e) => {
                const raw = e.target.value;
                const inv = parseHubInviteLink(raw);
                if (inv) {
                  setValue(inv.url);
                  setCred(inv.invite);
                  setCredUrl(inv.url);
                  setStageOpen(true);
                  setInviteFilled(true);
                  setInviteNote(null);
                  setCredErr(null);
                } else {
                  setValue(raw);
                  setInviteFilled(false);
                  setInviteNote(null);
                }
                if (ph.k !== "checking" && ph.k !== "adding") setPh({ k: "idle" });
              }}
              onKeyDown={(e) => { if (e.key === "Enter") { e.preventDefault(); void check(); } }} />
          </label>
          {platform === "desktop" ? checkBtn : null}
          {platform === "desktop" ? importBtn : null}
          {platform === "desktop" && onCancel ? <button className="btn ghost" onClick={onCancel}>Cancel</button> : null}
        </div>
        {inviteNote ? <div className="help">{inviteNote}</div> : inviteFilled ? <div className="help">Invite code filled from hub invite link — press Check to continue.</div> : null}
        {web
          ? <div className="help">Hubchat Web reaches a hub only over HTTPS: enter its <span className="mono">https://</span> address, or import/drop a <span className="mono">.mailhub-invite</span> file.</div>
          : <div className="help">No <span className="mono">http://</span>? Hubchat adds it. No port? Hubchat tries the hub's usual ports. Or import/drop a <span className="mono">.mailhub-invite</span> file.</div>}
      </div>
      {suggestions}
      {card}
      {platform === "android" ? <div className="pad" style={{ marginBottom: 8, display: "flex", flexDirection: "column", gap: 8 }}>{checkBtn}{importBtn}</div> : null}
      <HubHelp ref={helpRef} open={help} onToggle={setHelp} />
      <NoteCard icon="privacy"><b>The hub can read your messages.</b> The hub's operator can read messages that pass through it; everyone on a hub is listed in its directory. Only use hubs run by people you trust.{SHOW_HUB_VERIFICATION && " Participating operators may see which hubs accepted a message, including their UUIDs, public names and acceptance times. Your private labels and saved addresses stay on your device."}</NoteCard>
    </div>
  );
}
