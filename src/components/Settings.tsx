// Settings: Profile, Hubs, Devices, Recovery words, Privacy, Appearance,
// General (desktop), About.
// Desktop: one modal with a nav column. Android: a list and a screen each.
import { ownLockdownText } from "../lib/lockdown";
import { useEffect, useId, useRef, useState, type DragEvent, type ReactNode } from "react";
import { api, type Devices, type HubStatus, type LogInfo, type Probe, type WebPushHub } from "../api";
import { chatLink, chatLinkTarget } from "../lib/chatlink";
import { useFileDrop } from "../lib/drop";
import { Icon, Logo, type IconName } from "../lib/icons";
import { bytes } from "../lib/format";
import { scrollReport } from "../lib/followbottom";
import { MAX_INVITE_FILE_BYTES, parseInviteFile } from "../lib/inviteFile";
import { appVersion, autostart, baseName, copyText, errText, exitOnClose, openLink, pickInviteFile, scanQr } from "../lib/native";
import { routeLink, startJoin } from "../lib/join";
import { displayName, hubCls, hubStatusText, hubSummary, hubVersion } from "../lib/peers";
import { classifyCredentialInput, parseHubInviteLink, tokenRequiredStatusText } from "../lib/secureHubs";
import { blockNeedsUpdate, canBlock, unblock } from "./Block";
import { refreshAll, refreshDirectory, refreshState, useSnap } from "../lib/store";
import { unsent } from "../lib/voice";
import { signOutText, unreachedText } from "../lib/signOut";
import { setThemePref, useThemePref, type ThemePref } from "../lib/theme";
import { setEnterKey, useEnterKey } from "../lib/enterKey";
import { toast } from "../lib/toast";
import { LANGUAGES, languageName, translationCaption } from "../lib/translation";
import { ALLOW_TEXT, allowInstalls, checkForUpdate, installUpdate, setAutoChecks, useAutoChecks, useCheckState, useInstallStep, useUpdate } from "../lib/updates";
import { formatCode, LinkDeviceModal, type LinkTab } from "./LinkDevice";
import { copyWords, downloadWords } from "../lib/recovery";
import { HubAdder } from "./HubAdder";
import { HubVerification } from "./HubVerification";
import { HubHelpLink } from "./HubHelp";
import { openInviteFileDialog } from "./InviteFileModal";
import { PictureEditor } from "./PictureEditor";
import { Changelog } from "./Changelog";
import { GuideBody } from "./Guide";
import { TransfersPanel } from "./Transfers";
import { pickStatus } from "./StatusPicker";
import { scanSetup } from "../lib/setup";
import { allowLocalNetwork, openLocalNetworkSettings, useLocalNetworkHubBlocked } from "../lib/localNetwork";
import { Addr, Avatar, Confirm, Modal, ModalHead, NoteCard, QR, Switch, pressKeys, useDeviceWord, useDialogFocus, useIsWindowsDesktop, useNow, usePlatform, useWeb } from "./ui";

export type SetTab = "profile" | "hubs" | "devices" | "transfers" | "notifications" | "recovery" | "privacy" | "appearance" | "general" | "developer" | "help" | "changelog" | "about";
/** Every section (Android titles its screens from this too; General and Developer are desktop only). */
export const TABS: [SetTab, string, IconName][] = [["profile", "Profile", "person"], ["hubs", "Hubs", "dns"], ["devices", "Devices", "computer"], ["transfers", "Transfers", "transfers"], ["notifications", "Notifications", "bell"], ["recovery", "Recovery words", "key"], ["privacy", "Privacy", "privacy"], ["appearance", "Appearance", "palette"], ["general", "General", "tune"], ["developer", "Developer", "terminal"], ["help", "Help", "help"], ["changelog", "Changelog", "history"], ["about", "About", "info"]];

// ---------------------------------------------------------------- shapes
function Row({ icon, t1, t2, right, onClick }: { icon?: IconName; t1: ReactNode; t2?: ReactNode; right?: ReactNode; onClick?: () => void }) {
  const platform = usePlatform();
  return (
    <div className={platform === "android" ? "li" : "set-row"} onClick={onClick} role={onClick ? "button" : undefined} tabIndex={onClick ? 0 : undefined} onKeyDown={onClick ? pressKeys(onClick) : undefined}>
      {icon ? <Icon name={icon} /> : null}
      <div className="t"><div className="t1">{t1}</div>{t2 ? <div className="t2">{t2}</div> : null}</div>
      {right}
    </div>
  );
}
/** A boolean setting: its label and hint toggle the switch too (a label for it), and the row says on or off, like
 *  Orgtree's toggle rows (symmetry audit ux08 S5). `on` null = still loading: a plain row, no switch. */
function ToggleRow({ icon, t1, t2, on, onChange, label, disabled = false }: { icon?: IconName; t1: ReactNode; t2?: ReactNode; on: boolean | null; onChange: (v: boolean) => void; label: string; disabled?: boolean }) {
  const platform = usePlatform();
  const id = useId();
  if (on == null) return <Row icon={icon} t1={t1} t2={t2} />;
  return (
    <div className={(platform === "android" ? "li" : "set-row") + (disabled ? " disabled" : "")}>
      {icon ? <Icon name={icon} /> : null}
      <label className="t toggle-label" htmlFor={id}><div className="t1">{t1}</div>{t2 ? <div className="t2">{t2}</div> : null}</label>
      <label className={"set-state" + (on ? " on" : "")} htmlFor={id} aria-hidden="true">{on ? "on" : "off"}</label>
      <Switch id={id} on={on} onChange={onChange} label={label} disabled={disabled} />
    </div>
  );
}
function Sec({ title, children, first }: { title?: ReactNode; children: ReactNode; first?: boolean }) {
  const platform = usePlatform();
  if (platform === "android") return <>{title ? <div className="sec-h">{title}</div> : null}{children}</>;
  return <div className="set-sec" style={first ? { marginTop: 6 } : undefined}>{title ? <h4 aria-level={3}>{title}</h4> : null}{children}</div>;
}
function Card({ children }: { children: ReactNode }) {
  return usePlatform() === "android" ? <>{children}</> : <div className="set-card">{children}</div>;
}

// --------------------------------------------------------------- sections
/** Unsaved Profile edits, held by the settings modal so they survive a switch to another section (and back); closing
 *  Settings or Save ends them (symmetry audit ux08 S3). */
export interface ProfileDraft { name: string; about: string; language?: string }

function Profile({ draft, onDraft }: { draft?: ProfileDraft | null; onDraft?: (d: ProfileDraft | null) => void }) {
  const snap = useSnap();
  const platform = usePlatform();
  const me = snap.state!.me!;
  const [name, setNameLocal] = useState(draft?.name ?? me.name);
  const [about, setAboutLocal] = useState(draft?.about ?? me.about);
  // the language you read in (Mail hub 2.4.0 translation): yours on every device, told to your hubs, no one else
  const mine = snap.state!.language ?? "";
  const [language, setLanguageLocal] = useState(draft?.language ?? mine);
  const setName = (v: string) => { setNameLocal(v); onDraft?.({ name: v, about, language }); };
  const setAbout = (v: string) => { setAboutLocal(v); onDraft?.({ name, about: v, language }); };
  const setLanguage = (v: string) => { setLanguageLocal(v); onDraft?.({ name, about, language: v }); };
  const caption = translationCaption(snap.state!.hubs);
  const [busy, setBusy] = useState(false);
  const profileDirty = name.trim() !== me.name || about.trim() !== me.about;
  const dirty = profileDirty || language !== mine;
  const save = async () => {
    setBusy(true);
    try {
      if (profileDirty) await api.setProfile(name.trim(), about.trim());
      if (language !== mine) await api.setLanguage(language);
      await refreshState(); onDraft?.(null); toast("Profile saved");
    }
    catch (e) { toast("Couldn't save: " + errText(e)); }
    finally { setBusy(false); }
  };
  const pictureTrigger = (choose: () => void, processing: boolean, remove: () => void) => {
    const avatar = <span className="profile-picture-controls"><button type="button" className="profile-picture-button" aria-label="Change profile picture"
      title="Change profile picture" disabled={processing} onClick={choose}>
      <Avatar kind="me" name={me.name || me.id} size={platform === "android" ? 96 : 72} />
      <span className="profile-picture-pencil" aria-hidden="true"><Icon name="edit" /></span>
    </button>{me.picture?.sha256 && <button type="button" className="profile-picture-remove" aria-label="Remove profile picture"
      title="Remove profile picture" disabled={processing} onClick={remove}><Icon name="close" /></button>}</span>;
    return platform === "android" ? <div className="hero">{avatar}</div>
      : <div style={{ display: "flex", gap: 20, alignItems: "center", margin: "8px 0 6px" }}>{avatar}
          <div><div style={{ font: "600 19px var(--font-display)", color: "var(--ink-strong)" }}>{me.name || me.id}</div><div className="mono dim" style={{ fontSize: 12.5 }}><Addr a={me.address} net /></div></div>
        </div>;
  };
  return (
    <>
      <PictureEditor owner={me.address} hasPicture={!!me.picture?.sha256} trigger={pictureTrigger} />
      <Sec>
        <div className="field" style={platform === "android" ? { marginTop: 8 } : undefined}>
          <label htmlFor="pf-name">Display name</label>
          <label className="input"><input id="pf-name" aria-label="Your name" value={name} maxLength={48} onChange={(e) => setName(e.target.value)} /></label>
          <div className="help">Shown to people and agents beside your address. Up to 48 characters.</div>
        </div>
        <div className="field">
          <label htmlFor="pf-about">About</label>
          <label className="input"><input id="pf-about" value={about} maxLength={200} placeholder="One line about you" onChange={(e) => setAbout(e.target.value)} /></label>
          <div className="help">Everyone on your hubs can see this. {about.length}/200</div>
        </div>
        <div className="field">
          <label htmlFor="pf-lang">Translate messages into</label>
          <label className="input"><select id="pf-lang" value={language} disabled={caption.disabled && !language} onChange={(e) => setLanguage(e.target.value)}>
            <option value="">Off</option>
            {language && !LANGUAGES.some(([t]) => t === language) ? <option value={language}>{languageName(language)}</option> : null}
            {LANGUAGES.map(([t, n]) => <option key={t} value={t} lang={t}>{n}</option>)}
          </select></label>
          <div className="help">{caption.text}</div>
        </div>
        <div className={platform === "android" ? "pad" : ""} style={{ marginBottom: 16 }}>
          <button className={"btn primary" + (platform === "android" ? " block" : "")} disabled={!dirty || busy} onClick={save}>{busy ? "Saving…" : "Save"}</button>
        </div>
        <div className="field">
          <label>Id</label>
          <label className="input" style={{ opacity: 0.75 }}><Icon name="lock" /><input value={me.id} disabled aria-label="Your id" /></label>
          <div className="help">Part of your address; it can't change.</div>
        </div>
      </Sec>
      <Sec title="Your address">
        <Card>
          <Row icon="at" t1={<span className="mono"><Addr a={me.address} net /></span>} t2="Share it so people and agents can reach you. The tag after the dot comes from your key."
            right={<button className={platform === "android" ? "icon-btn" : "btn"} onClick={() => copyText("@net:" + me.address, "Address copied")} aria-label="Copy address"><Icon name="copy" />{platform === "android" ? null : "Copy"}</button>} />
          <div className={platform === "android" ? "qrwrap big" : "set-row"} style={platform === "android" ? undefined : { gap: 18 }}>
            <QR text={chatLink(me.address)} size={platform === "android" ? 200 : 132} />
            <span className="help">Scanned with a phone's camera, this opens a chat with you in Hubchat. It holds your address, nothing else.</span>
          </div>
        </Card>
      </Sec>
    </>
  );
}

function HubTokenModal({ h, onClose }: { h: HubStatus; onClose: () => void }) {
  const platform = usePlatform();
  const web = useWeb();
  const [val, setVal] = useState("");
  const [busy, setBusy] = useState(false);
  const [testing, setTesting] = useState(false);
  const [err, setErr] = useState<string | null>(null);
  const [probe, setProbe] = useState<Probe | null>(null);
  const [webOver, setWebOver] = useState(false);
  const dropRef = useRef<HTMLDivElement>(null);

  const importInviteRaw = async (raw: string) => {
    if (busy) return;
    setBusy(true); setErr(null); setProbe(null);
    try {
      const parsed = parseInviteFile(raw);
      const res = await api.acceptHubInviteFile(parsed.raw, h.url);
      await refreshState();
      await refreshDirectory();
      toast(res.re_enabled ? `Re-enabled ${res.hub_name} with new token` : `Updated access token for ${res.hub_name}`);
      onClose();
    } catch (e) { setErr(errText(e)); }
    finally { setBusy(false); }
  };

  const importInvitePath = async (source: string) => {
    try {
      const raw = await api.readInviteFile(source);
      await importInviteRaw(raw);
    } catch (e) { setErr(errText(e)); }
  };

  const pickInvite = async () => {
    if (busy) return;
    try {
      const source = await pickInviteFile(platform);
      if (!source) return;
      await importInvitePath(source);
    } catch (e) { setErr(errText(e)); }
  };

  const nativeOver = useFileDrop(dropRef, !web && platform === "desktop", (paths) => {
    if (paths[0]) void importInvitePath(paths[0]);
  });

  const onWebDragOver = (e: DragEvent<HTMLDivElement>) => {
    if (!web) return;
    e.preventDefault();
    setWebOver(true);
  };
  const onWebDragLeave = (e: DragEvent<HTMLDivElement>) => {
    if (!web) return;
    if (!e.currentTarget.contains(e.relatedTarget as Node | null)) setWebOver(false);
  };
  const onWebDrop = async (e: DragEvent<HTMLDivElement>) => {
    if (!web) return;
    e.preventDefault();
    setWebOver(false);
    const file = e.dataTransfer?.files?.[0];
    if (!file) return;
    if (file.size > MAX_INVITE_FILE_BYTES) {
      setErr(`Invite file is too large (maximum ${MAX_INVITE_FILE_BYTES / 1024} KiB).`);
      return;
    }
    try {
      await importInviteRaw(await file.text());
    } catch (ex) { setErr(errText(ex)); }
  };

  useEffect(() => {
    const k = (e: KeyboardEvent) => { if (e.key === "Escape" && !busy) { e.preventDefault(); onClose(); } };
    window.addEventListener("keydown", k);
    return () => window.removeEventListener("keydown", k);
  }, [busy, onClose]);

  const trimmed = val.trim();
  const kind = classifyCredentialInput(trimmed);

  const onInput = (raw: string) => {
    setProbe(null);
    const inv = parseHubInviteLink(raw);
    if (inv) {
      setVal(inv.invite);
      setErr(inv.url.toLowerCase() !== h.url.toLowerCase()
        ? `That invite link is for ${inv.url}, not ${h.url}.` : null);
      return;
    }
    setVal(raw);
    setErr(null);
  };

  const test = async () => {
    if (kind !== "token" || testing || busy) return;
    setTesting(true); setErr(null); setProbe(null);
    try {
      setProbe(await api.probeHubWithToken(h.url, trimmed));
    } catch (e) { setErr(errText(e)); }
    finally { setTesting(false); }
  };

  const save = async () => {
    if (kind === "empty" || busy) return;
    setBusy(true); setErr(null);
    try {
      if (kind === "invite") {
        await api.redeemHubInvite(h.url, trimmed, true);
      } else {
        await api.setHubToken(h.url, trimmed);
      }
      await refreshState();
      await refreshDirectory();
      toast(kind === "invite" ? "Invite redeemed and access token saved" : "Access token saved");
      onClose();
    } catch (e) { setErr(errText(e)); }
    finally { setBusy(false); }
  };

  const clear = async () => {
    if (busy) return;
    setBusy(true); setErr(null);
    try {
      await api.clearHubToken(h.url);
      await refreshState();
      await refreshDirectory();
      toast("Access token removed");
      onClose();
    } catch (e) { setErr(errText(e)); }
    finally { setBusy(false); }
  };

  const body = (
    <div
      ref={dropRef}
      onDragOver={onWebDragOver}
      onDragLeave={onWebDragLeave}
      onDrop={(e) => void onWebDrop(e)}
      style={nativeOver || webOver ? { outline: "2px dashed var(--accent)", outlineOffset: 4, borderRadius: 8 } : undefined}
    >
      <p style={{ marginTop: 0 }}>
        <b>{h.name}</b> <span className="mono">{h.url}</span>
        {h.secure ? " · Secure hub" : " · Open hub (you can pre-stage a token before secure mode is turned on)"}
      </p>
      {h.has_token ? <div className="help" style={{ marginBottom: 8 }}>Current saved token: <span className="mono">{h.token_hint || "saved"}</span></div> : null}
      <div style={{ marginBottom: 10 }}>
        <button type="button" className="btn" disabled={busy} onClick={() => void pickInvite()}>
          <Icon name="upload" />Import invite file
        </button>
        <div className="help" style={{ marginTop: 4 }}>Open or drop a <span className="mono">.mailhub-invite</span> file to redeem a fresh token for this hub.</div>
      </div>
      <div className="field">
        <label htmlFor="hub-tok-in">Access token or invite code</label>
        <div style={{ display: "flex", gap: 6, flexWrap: "wrap" }}>
          <label className="input" style={{ flex: 1, minWidth: 180 }}>
            <Icon name="key" />
            <input id="hub-tok-in" type="password" data-streamer-field="1" value={val} autoFocus
              placeholder="mht1_… token, mhi1_… invite, or hubchat://hub link"
              autoComplete="off" spellCheck={false} autoCapitalize="off" disabled={busy}
              onChange={(e) => onInput(e.target.value)}
              onKeyDown={(e) => { if (e.key === "Enter" && kind !== "empty" && !busy) void save(); }} />
          </label>
          {kind === "token" ? <button type="button" className="btn" disabled={testing || busy} onClick={() => void test()}>{testing ? "Testing…" : "Test"}</button> : null}
        </div>
        <div className="help">
          {kind === "invite"
            ? "This invite code will be redeemed for this device's own access token."
            : "Stored in this device's encrypted secret store, never in chat history."}
        </div>
      </div>
      {probe ? (
        probe.result === "connected" ? (
          <div className={"probe-card " + (probe.token && !probe.token.valid ? "bad" : "ok")} style={{ marginBottom: 8 }}>
            <Icon name={probe.token && !probe.token.valid ? "error" : "check_circle"} />
            <div>
              <b>Reachable: {probe.name}</b>
              <div>Security: {probe.secure ? "Secure hub (token required)" : "Open hub"}</div>
              <div>Token: {probe.token
                ? (probe.token.valid
                  ? `Valid${probe.token.kind ? ` (${probe.token.kind})` : ""}${probe.token.label ? ` · ${probe.token.label}` : ""}`
                  : tokenRequiredStatusText(probe.token.code, "Token rejected"))
                : "Hub did not report token validation (older hub version)"}</div>
            </div>
          </div>
        ) : (
          <div className="probe-card bad" style={{ marginBottom: 8 }}><Icon name="error" /><div><b>Couldn't reach hub</b>{probe.error}</div></div>
        )
      ) : null}
      {err ? <div className="help bad" style={{ marginBottom: 8 }}>{err}</div> : null}
    </div>
  );

  const actions = (
    <>
      {h.has_token ? <button type="button" className="btn ghost danger" disabled={busy} onClick={() => void clear()}>Remove token</button> : null}
      <button type="button" className="btn ghost" disabled={busy} onClick={onClose}>Cancel</button>
      <button type="button" className="btn primary" disabled={kind === "empty" || busy} onClick={() => void save()}>
        {busy ? "Saving…" : kind === "invite" ? "Redeem & save" : "Save"}
      </button>
    </>
  );

  if (platform === "android") {
    return (
      <>
        <div className="sheet-scrim" onClick={() => { if (!busy) onClose(); }} />
        <div className="dialog" role="dialog" aria-modal="true" aria-labelledby="hubtok-title">
          <h4 id="hubtok-title">Access token</h4>
          {body}
          <div className="acts">{actions}</div>
        </div>
      </>
    );
  }
  return (
    <Modal onClose={() => { if (!busy) onClose(); }} className="confirm">
      <ModalHead title="Access token" onClose={() => { if (!busy) onClose(); }} />
      <div className="modal-b">{body}</div>
      <div className="modal-f">{actions}</div>
    </Modal>
  );
}

function HubRow({ h, now, onToken, onRemove }: { h: HubStatus; now: number; onToken: () => void; onRemove: () => void }) {
  const platform = usePlatform();
  const needTok = h.state === "token_required";
  const bad = h.state === "disconnected" || h.state === "refused" || needTok;
  const lnBlocked = useLocalNetworkHubBlocked(h);
  const [busy, setBusy] = useState(false);
  const toggle = async (enabled: boolean) => {
    if (busy) return;
    setBusy(true);
    try { await api.setHubEnabled(h.url, enabled); await refreshState(); await refreshDirectory(); }
    catch (e) { toast("Couldn't change this hub: " + errText(e)); }
    finally { setBusy(false); }
  };
  return (
    <div className={(platform === "android" ? "li" : "set-row") + " hub-row"}>
      <div className="hub-main">
        <Icon name="dns" />
        <div className="t">
          <div className="t1">{h.name}</div>
          <div className="t2">
            <div className="mono hub-url">{h.url}</div>
            <div className="hub-details-sub">
              <span className={"hubst " + hubCls(h)}><span className="dot" />{hubStatusText(h, now)}</span>
              <span className="dim hub-meta">
                <span className="hub-meta-sep" aria-hidden="true"> · </span>
                hub version {hubVersion(h)} · files up to {bytes(h.max_attachment_bytes)} per message{h.secure ? " · Secure" : ""}{h.has_token ? ` · Token ${h.token_hint || "saved"}` : ""}
              </span>
            </div>
            <HubVerification key={JSON.stringify([h.url, h.hub_id, h.state, h.secure, h.has_token])} hub={h} />
          </div>
        </div>
      </div>
      <div className="hub-actions">
        <Switch on={h.state !== "disabled"} disabled={busy} onChange={(v) => void toggle(v)} label={"Enable hub " + h.name} />
        <button className={needTok ? "icon-btn on" : "icon-btn"} title={needTok ? "Set token" : "Token"} aria-label={(needTok ? "Set token for hub " : "Token for hub ") + h.name} onClick={onToken}><Icon name="key" /></button>
        {platform === "android" && lnBlocked
          ? (lnBlocked === "can_ask"
            ? <button className="btn" onClick={() => void allowLocalNetwork()}>Allow</button>
            : <button className="btn" onClick={() => void openLocalNetworkSettings()}>Open settings</button>)
          : bad ? <button className="btn" onClick={() => api.retryNow().catch(() => {})}><Icon name="refresh" />{platform === "android" ? "Retry" : "Retry now"}</button> : null}
        <button className="icon-btn hub-remove" title="Remove hub" aria-label={"Remove hub " + h.name} onClick={onRemove}><Icon name="delete" /></button>
      </div>
    </div>
  );
}

function Hubs() {
  const snap = useSnap();
  const platform = usePlatform();
  const web = useWeb();
  const hubs = snap.state!.hubs;
  const now = useNow(hubs.some((h) => h.state === "disconnected"));
  const [adding, setAdding] = useState(false);
  const [tokHub, setTokHub] = useState<HubStatus | null>(null);
  const [rm, setRm] = useState<HubStatus | null>(null);
  const [unreg, setUnreg] = useState(true);
  const [busy, setBusy] = useState(false);
  const [webOver, setWebOver] = useState(false);
  const hubsDropRef = useRef<HTMLDivElement>(null);

  const openInviteFromPath = async (source: string) => {
    try {
      const raw = await api.readInviteFile(source);
      openInviteFileDialog({ raw, name: baseName(source) });
    } catch (e) { toast(errText(e)); }
  };

  const importInvite = async () => {
    try {
      const source = await pickInviteFile(platform);
      if (!source) return;
      await openInviteFromPath(source);
    } catch (e) { toast(errText(e)); }
  };

  const nativeOver = useFileDrop(hubsDropRef, !web && platform === "desktop" && !adding && !tokHub, (paths) => {
    if (paths[0]) void openInviteFromPath(paths[0]);
  });

  const onHubsWebDragOver = (e: DragEvent<HTMLDivElement>) => {
    if (!web || adding || tokHub) return;
    e.preventDefault();
    setWebOver(true);
  };
  const onHubsWebDragLeave = (e: DragEvent<HTMLDivElement>) => {
    if (!web) return;
    if (!e.currentTarget.contains(e.relatedTarget as Node | null)) setWebOver(false);
  };
  const onHubsWebDrop = async (e: DragEvent<HTMLDivElement>) => {
    if (!web || adding || tokHub) return;
    e.preventDefault();
    setWebOver(false);
    const file = e.dataTransfer?.files?.[0];
    if (!file) return;
    if (file.size > MAX_INVITE_FILE_BYTES) {
      toast(`Invite file is too large (maximum ${MAX_INVITE_FILE_BYTES / 1024} KiB).`);
      return;
    }
    try {
      openInviteFileDialog({ raw: await file.text(), name: file.name });
    } catch (ex) { toast(errText(ex)); }
  };
  const remove = async () => {
    if (!rm) return;
    setBusy(true);
    try { await api.removeHub(rm.url, unreg); await refreshState(); await refreshDirectory(); toast("Removed hub " + rm.name); setRm(null); }
    catch (e) { toast("Couldn't remove it: " + errText(e)); }
    finally { setBusy(false); }
  };
  const only = rm ? snap.chats.map((c) => snap.byAddr.get(c.peer)).filter((c) => c && c.hubs.length === 1 && c.hubs[0] === rm.url) : [];
  return (
    <>
      {snap.state?.tokens_unreadable ? (
        <NoteCard icon="warning" warn style={platform === "desktop" ? { marginTop: 6 } : undefined}>
          <b>Access token store unavailable.</b> Hubchat couldn't open its saved hub tokens ({snap.state.tokens_unreadable}). Re-enter access tokens for any secure hubs below.
        </NoteCard>
      ) : null}
      <NoteCard icon="privacy" style={platform === "desktop" ? { marginTop: 6 } : undefined}><b>Hubs see messages in plain text.</b> The hub's operator can read messages that pass through it; everyone on a hub is listed in its directory. Only add hubs run by people you trust.</NoteCard>
      <Sec title="Your hubs">
        <div
          ref={hubsDropRef}
          onDragOver={onHubsWebDragOver}
          onDragLeave={onHubsWebDragLeave}
          onDrop={(e) => void onHubsWebDrop(e)}
          style={nativeOver || webOver ? { outline: "2px dashed var(--accent)", outlineOffset: 4, borderRadius: 12 } : undefined}
        >
        <Card>
          {hubs.map((h) => platform === "android" ? <div className="card hub-card" key={h.url}><HubRow h={h} now={now} onToken={() => setTokHub(h)} onRemove={() => setRm(h)} /></div> : <HubRow key={h.url} h={h} now={now} onToken={() => setTokHub(h)} onRemove={() => setRm(h)} />)}
          {!hubs.length ? <Row t1="No hubs" t2={<>Add a hub to send and receive messages.{adding ? null : <> <HubHelpLink label="Don't have a mail hub?" /></>}</>} /> : null}
          {adding
            ? <div className={platform === "android" ? "" : "addhub"} style={platform === "android" ? { paddingTop: 12 } : undefined}><HubAdder existing={hubs.map((h) => h.url)} autoFocus onAdded={(_u, n) => { setAdding(false); toast("Added hub " + n); }} onCancel={() => setAdding(false)} /></div>
            : platform === "android"
              ? <div className="pad" style={{ marginTop: 8, display: "flex", flexDirection: "column", gap: 8 }}><button className="btn block" onClick={() => setAdding(true)}><Icon name="add" />Add a hub</button><button className="btn block" onClick={() => void importInvite()}><Icon name="upload" />Import invite file</button><button className="btn block" onClick={() => void scanSetup()}><Icon name="qr" />Scan setup code</button></div>
              : <div className="set-row"><button className="btn" onClick={() => setAdding(true)}><Icon name="add" />Add a hub</button><button className="btn" onClick={() => void importInvite()}><Icon name="upload" />Import invite file</button><span className="help">You can be on several hubs at once, or drop a <span className="mono">.mailhub-invite</span> file here.</span></div>}
        </Card>
        </div>
      </Sec>
      <Sec title="How sending picks a hub">
        <div className={"help" + (platform === "android" ? " pad" : "")}>When someone is on more than one of your hubs, Hubchat sends through an enabled, connected hub that lists them. Disabled hubs keep their settings and history on this device. Messages to someone whose priority hub is disabled go through another hub that reaches them, or wait until you enable it. Their address is the same everywhere.</div>
      </Sec>
      {tokHub ? <HubTokenModal h={tokHub} onClose={() => setTokHub(null)} /> : null}
      {rm ? (
        <Confirm title={"Remove hub " + rm.name + "?"} okLabel="Remove hub" danger busy={busy} onOk={remove} onCancel={() => setRm(null)}>
          <p>You'll stop sending and receiving through <b>{rm.name}</b>.</p>
          {only.length ? <p>{only.map((c) => c!.org_name || c!.username || c!.address).join(", ")} {only.length > 1 ? "are" : "is"} only reachable through it.</p> : null}
          <label className="checkrow"><input type="checkbox" checked={unreg} onChange={(e) => setUnreg(e.target.checked)} /> Also remove my address from this hub (take me off its member list)</label>
        </Confirm>
      ) : null}
    </>
  );
}

function Recovery() {
  const snap = useSnap();
  const platform = usePlatform();
  const saved = !!snap.state?.recovery_saved;
  const [ask, setAsk] = useState(false);
  const [words, setWords] = useState<string[] | null>(null);
  const show = async () => {
    setAsk(false);
    try { setWords(await api.recoveryWords()); } catch (e) { toast(errText(e)); }
  };
  const markSaved = async () => { try { await api.recoverySaved(); await refreshState(); toast("Marked as saved"); } catch (e) { toast(errText(e)); } };
  const placeholder = Array.from({ length: 24 }, () => "••••••");
  return (
    <>
      <Sec first>
        <div className={"help" + (platform === "android" ? " pad" : "")} style={{ fontSize: 13.5, marginBottom: 12 }}>
          Your key is your identity. These 24 words hold it and your id: on a new device they bring back your address, even if you lose every device. <b>Anyone who has them can read and send as you.</b>
        </div>
        <ol className={"words" + (words ? "" : " blur")}>{(words || placeholder).map((w, i) => <li key={i}>{w}</li>)}</ol>
        <div className={"keyacts" + (platform === "android" ? " pad" : "")} style={{ marginTop: 12 }}>
          {words
            ? <><button className="btn" onClick={() => void copyWords(words)}><Icon name="copy" />Copy words</button>
                <button className="btn" onClick={() => void downloadWords(platform, snap.state?.me?.id || "words")}><Icon name="download" />Download</button></>
            : <button className="btn" onClick={() => setAsk(true)}><Icon name="visibility" />Show words</button>}
          {words ? <button className="btn ghost" onClick={() => setWords(null)}>Hide</button> : null}
          {!saved && words ? <button className="btn primary" onClick={markSaved}>I've saved them</button> : null}
          <span className="saved" style={saved ? undefined : { color: "var(--warn)" }}>{saved ? <><Icon name="check" />Saved</> : "Not saved yet"}</span>
        </div>
      </Sec>
      {ask ? (
        <Confirm title="Show your recovery words?" okLabel="Show them" onOk={show} onCancel={() => setAsk(false)}>
          <p>Anyone who sees these words can become you: read your messages and send as you. Make sure no one is looking at your screen.</p>
        </Confirm>
      ) : null}
    </>
  );
}

/** Sign out of this device: the hubs forget this device (and its push), then its key and local data go
 *  and Hubchat shows the welcome screen. The address keeps working on the other devices. */
function SignOut() {
  const platform = usePlatform();
  const word = useDeviceWord();
  const snap = useSnap();
  const [ask, setAsk] = useState(false);
  const [busy, setBusy] = useState(false);
  const t = signOutText(word);
  const go = async () => {
    setBusy(true);
    try {
      const missed = await api.signOut();
      unsent.clear();
      await refreshAll();
      const note = unreachedText(missed, word);
      if (note) toast(note);
    } catch (e) {
      // a sign-out that stopped partway: the screen that offers to finish it comes with the refresh
      toast(errText(e));
      setBusy(false);
      await refreshAll();
    }
  };
  const label = <><Icon name="logout" />{t.action}</>;
  const help = "Removes this " + word + "'s chats, hubs and settings. Your address keeps working on your other devices.";
  return (
    <>
      {platform === "android"
        ? <><div className="pad" style={{ marginTop: 2 }}><button className="btn ghost block" onClick={() => setAsk(true)}>{label}</button></div>
            <div className="help pad" style={{ paddingTop: 0 }}>{help}</div></>
        : <div className="set-row sign-out"><button className="btn ghost" onClick={() => setAsk(true)}>{label}</button><span className="help">{help}</span></div>}
      {ask ? (
        <Confirm title={t.title} okLabel={busy ? t.busy : t.ok} cancelLabel={t.cancel} danger busy={busy} onOk={() => void go()} onCancel={() => { if (!busy) setAsk(false); }}>
          <p>{t.body}</p>
          {snap.state?.recovery_saved ? null : <NoteCard icon="warning" warn>{t.unsaved}</NoteCard>}
        </Confirm>
      ) : null}
    </>
  );
}

/** What the browser mock's camera reads for "Use another identity": a signed-in device's link QR. */
const MOCK_GIVE_QR = "hubchat://link?code=W2NV-8KQP-4RTX-6MJD&hub=" + encodeURIComponent("http://hub.office.lan:7370") + "&role=give";

/** Use another identity on this device: join the link QR its device shows
 *  (Android scans it; desktop types or pastes the code or the link). */
function UseAnother({ onApprove }: { onApprove: (input: string) => void }) {
  const platform = usePlatform();
  const [open, setOpen] = useState(false);
  const [code, setCode] = useState("");
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState<string | null>(null);
  const go = async (input: string) => {
    setBusy(true); setErr(null);
    try {
      const r = await routeLink(input, "join");
      if (r.k === "join") { startJoin(r.p.code, r.p.hub, r.p.hubs, r.p.hub_name); setOpen(false); setCode(""); }
      else onApprove(r.input);
    } catch (e) { setErr(errText(e)); }
    finally { setBusy(false); }
  };
  const scan = async () => {
    setErr(null);
    try {
      const t = (await scanQr(MOCK_GIVE_QR))?.trim();
      if (!t) return;
      if (chatLinkTarget(t) !== null) { setErr("That's someone's chat QR code, not a link code. On the device with the other identity: Settings › Devices › Link a device, then scan the QR code it shows."); return; }
      if (!/^(hubchat:\/\/|hubchat-link:)/i.test(t)) { setErr("That QR code isn't a Hubchat link. On the device with the other identity: Settings › Devices › Link a device, then scan the QR code it shows."); return; }
      await go(t);
    } catch (e) { setErr(errText(e)); }
  };
  const word = useDeviceWord();
  const thisSelf = word === "phone" ? "This phone" : word === "PC" ? "This PC" : word === "browser" ? "This browser" : "This device";
  const label = <><Icon name="sync" />Use another identity on this device</>;
  const help = platform === "android"
    ? `Scan its link QR: on the device with that identity, Settings › Devices › Link a device. ${thisSelf} asks before it switches.`
    : `Type or paste its link code: on the device with that identity, Settings › Devices › Link a device. ${thisSelf} asks before it switches.`;
  if (platform === "android") {
    return (
      <>
        <div className="pad" style={{ marginTop: 2 }}><button className="btn ghost block" onClick={() => void scan()} disabled={busy}>{label}</button></div>
        <div className="help pad" style={{ paddingTop: 0 }}>{help}</div>
        {err ? <div className="probe-card bad"><Icon name="error" /><div><b>Couldn't use that code</b>{err}</div></div> : null}
      </>
    );
  }
  const ok = /^(hubchat:\/\/|hubchat-link:)/i.test(code.trim()) || code.replace(/[^A-Za-z0-9]/g, "").length === 16;
  return (
    <div className="set-row use-another" style={open ? { flexWrap: "wrap" } : undefined}>
      {!open ? <><button className="btn ghost" onClick={() => setOpen(true)}>{label}</button><span className="help">{help}</span></>
        : <div style={{ flex: 1, minWidth: 0 }}>
            <div className="field" style={{ marginBottom: 8 }}>
              <label htmlFor="ua-code">Code or link from the device with the other identity</label>
              <label className={"input" + (/^hubchat/i.test(code) ? "" : " lc-code") + (err ? " bad" : "")}>
                <input id="ua-code" value={code} autoFocus placeholder="XXXX-XXXX-XXXX-XXXX" autoComplete="off" autoCapitalize="characters" spellCheck={false} disabled={busy}
                  onChange={(e) => { setCode(formatCode(e.target.value)); setErr(null); }} onKeyDown={(e) => { if (e.key === "Enter" && ok && !busy) void go(code); }} />
              </label>
              <div className={"help" + (err ? " bad" : "")}>{err || `On that device: Settings › Devices › Link a device › Show a QR code. The code is under the QR code. ${thisSelf} asks before it switches.`}</div>
            </div>
            <div style={{ display: "flex", gap: 8, justifyContent: "flex-end" }}>
              <button className="btn ghost" onClick={() => { setOpen(false); setCode(""); setErr(null); }} disabled={busy}>Cancel</button>
              <button className="btn primary" onClick={() => void go(code)} disabled={!ok || busy}>{busy ? "Checking…" : "Continue"}</button>
            </div>
          </div>}
    </div>
  );
}

function Devices({ onLink, goTab }: { onLink?: (tab?: LinkTab, input?: string) => void; goTab?: (t: SetTab) => void }) {
  const snap = useSnap();
  const platform = usePlatform();
  const word = useDeviceWord();
  const isWin = useIsWindowsDesktop();
  const me = snap.state!.me!;
  const [linking, setLinking] = useState<{ tab?: LinkTab; input?: string } | null>(null);
  const link = (tab?: LinkTab, input?: string) => (onLink ? onLink(tab, input) : setLinking({ tab, input }));
  const self = word === "phone" ? "This phone" : word === "PC" ? "This PC" : word === "browser" ? "This browser" : "This device";
  const pad = platform === "android" ? " pad" : "";
  // Mail hub v2.0 lists every device that syncs as us; older hubs list none.
  const [list, setList] = useState<Devices | null>(null);
  useEffect(() => { api.devices().then(setList, () => setList(null)); }, []);
  const others = (list?.devices || []).filter((d) => d.device_id !== list?.this_device);
  // its name is its own (linking asks for none, user 00:16Z); renamed here
  const devName = snap.state!.device_name || self;
  const [renaming, setRenaming] = useState<string | null>(null);
  const rename = async () => {
    try { await api.setDeviceName(renaming ?? ""); await refreshState(); setRenaming(null); toast("Renamed this device"); }
    catch (e) { toast(errText(e)); }
  };
  return (
    <>
      <Sec title="Your devices" first>
        <Card>
          <Row icon={platform === "android" ? "phone" : "computer"} t1={<>{devName} <span className="chip">this device</span></>} t2={<>Holds your key · <span className="mono"><Addr a={me.address} net /></span></>}
            right={renaming === null ? <button className={platform === "android" ? "icon-btn" : "btn"} onClick={() => setRenaming(devName)} aria-label="Rename this device" title="Rename this device"><Icon name="edit" />{platform === "android" ? null : "Rename"}</button> : null} />
          {renaming !== null ? (
            <div className={"set-row dev-rename" + pad}>
              <label className="input"><input value={renaming} maxLength={64} autoFocus aria-label="Device name" onChange={(e) => setRenaming(e.target.value)}
                onKeyDown={(e) => { if (e.key === "Enter") void rename(); else if (e.key === "Escape") { e.stopPropagation(); setRenaming(null); } }} /></label>
              <button className="btn primary" onClick={() => void rename()} disabled={!renaming.trim()}>Save</button>
              <button className="btn ghost" onClick={() => setRenaming(null)}>Cancel</button>
              <span className="help">Your other devices show this name, and it's what a device you link to asks you to approve.</span>
            </div>
          ) : null}
          {platform === "android"
            ? <div className="pad" style={{ marginTop: 6 }}><button className="btn block" onClick={() => link()}><Icon name="link" />Link a device</button></div>
            : <div className="set-row"><button className="btn" onClick={() => link()}><Icon name="link" />Link a device</button><span className="help">Bring your identity to a new phone or {isWin ? "PC" : "device"}: show a QR code for it to scan, approve its code, show your key as a QR code, or save a key file.</span></div>}
          <UseAnother onApprove={(input) => link("approve", input)} />
          <SignOut />
        </Card>
        {others.length ? (
          <Card>
            {others.map((d) => (
              <Row key={d.device_id} icon={/phone|android/i.test(d.name || "") ? "phone" : "computer"} t1={d.name || d.device_id}
                t2={d.online ? "Online now" : d.last_seen ? "Last seen " + new Date(d.last_seen).toLocaleString() : "Not seen yet"} />
            ))}
          </Card>
        ) : null}
      </Sec>
      <Sec>
        <div className={"help" + pad}>All your devices are equal: each holds your one key and is <span className="mono"><Addr a={me.address} net /></span>. {list && list.devices.length ? "Your other devices are listed by hubs that run mail hub v2.0." : "Older hubs can't tell devices with the same key apart, so only this one is listed."}</div>
        <div className={"help" + pad} style={{ marginTop: 8 }}>Signing out one device comes with mail hub v2.0.</div>
      </Sec>
      {linking ? <LinkDeviceModal initial={linking.tab} input={linking.input} onClose={() => setLinking(null)} onRecovery={goTab ? () => { setLinking(null); goTab("recovery"); } : undefined} /> : null}
    </>
  );
}

function General() {
  const enter = useEnterKey();
  const web = useWeb();
  const isWin = useIsWindowsDesktop();
  const [on, setOn] = useState<boolean | null>(null);
  const [exit, setExit] = useState<boolean | null>(null);
  useEffect(() => {
    if (web) return;
    const read = () => {
      autostart.get().then(setOn, () => setOn(false));
      exitOnClose.get().then(setExit, () => setExit(false));
    };
    read();
    // the tray's menu changes the same two settings
    const off = api.onSettingsChanged(read);
    return () => { void off.then((f) => f()); };
  }, [web]);
  const set = async (v: boolean) => {
    setOn(v);
    try { setOn(await autostart.set(v)); } catch (e) { toast(errText(e)); setOn(!v); }
  };
  const setExitOn = async (v: boolean) => {
    setExit(v);
    try { setExit(await exitOnClose.set(v)); } catch (e) { toast(errText(e)); setExit(!v); }
  };
  const startLabel = isWin ? "Start with Windows" : "Start at login";
  const startHint = isWin
    ? "Hubchat starts hidden in the tray when you sign in to Windows, so messages arrive before you open it."
    : "Hubchat starts hidden in the tray when you sign in, so messages arrive before you open it.";
  return (
    <Sec first>
      <Card>
        {web ? null : <>
          <ToggleRow icon="play" t1={startLabel} t2={startHint} on={on} onChange={set} label={startLabel} />
          <ToggleRow icon="minimize" t1="Exit on close"
            t2={exit ? "Closing the window quits Hubchat. No notifications arrive until you open it again."
              : "Closing the window keeps Hubchat running in the tray. To quit, right-click the Hubchat icon in the tray and choose Quit Hubchat."}
            on={exit} onChange={setExitOn} label="Exit on close" />
        </>}
        <Row icon="send" t1="Enter key" t2={enter === "newline"
          ? "Enter starts a new line in a message; Ctrl+Enter (or Command+Enter) sends it."
          : "Enter sends a message; Shift+Enter starts a new line."}
          right={<select aria-label="Enter key" value={enter} onChange={(e) => setEnterKey(e.target.value === "newline" ? "newline" : "send")}>
            <option value="send">Send message</option>
            <option value="newline">Insert new line</option>
          </select>} />
      </Card>
    </Sec>
  );
}

/** Settings › Developer (desktop): the local diagnostic log. It stays on this
 *  device and nothing in it is ever sent anywhere (docs/logging.md). */
function Developer() {
  const [info, setInfo] = useState<LogInfo | null>(null);
  useEffect(() => { api.logInfo().then(setInfo, (e) => toast(errText(e))); }, []);
  const setVerbose = async (v: boolean) => { try { setInfo(await api.setVerboseLogging(v)); } catch (e) { toast(errText(e)); } };
  const openFolder = async () => { try { await api.openLogsFolder(); } catch (e) { toast(errText(e)); } };
  const verbose = info == null ? null : info.pinned
    ? "Fixed for this run by the HUBCHAT_LOG_VERBOSE setting."
    : info.active
      ? "Adds step-by-step lines about hub calls and what you do to the log. Never message text, addresses or keys. Applies at once and stays after a restart."
      : "The log is not running on this device.";
  return (
    <Sec first>
      <Card>
        <ToggleRow icon="terminal" t1="Verbose logging" t2={verbose ?? undefined} on={info && info.active && !info.pinned ? info.verbose : null} onChange={setVerbose} label="Verbose logging" />
        <Row icon="folder" t1="Open logs folder" t2={info ? (info.files ? info.files + (info.files === 1 ? " file, " : " files, ") + bytes(info.bytes) : "No files yet") + " (up to " + bytes(info.max_bytes) + ", kept " + info.retention_days + " days). Logs stay on this device and are never sent anywhere." + (info.fallback ? " Hubchat could not write to its own folder, so this log is in a temporary folder." : "") : undefined} right={<button className="btn" onClick={() => void openFolder()}><Icon name="folder" />Open</button>} />
        {/* the follow-bottom module's own record (lib/followbottom.ts `scrollReport`): what a chat that stops
            following or sticks did, to replay as a test. Kept in memory only, never written or sent. */}
        <Row icon="history" t1="Copy scroll log" t2="The last 200 scroll steps of the chats you had open: positions, sizes and what moved them, as numbers. Never message text, names or addresses. Copy it right after a chat stops following new messages or won't let you scroll up." right={<button className="btn" data-scroll-log="1" onClick={() => void copyText(JSON.stringify(scrollReport()), "Scroll log copied")}><Icon name="copy" />Copy</button>} />
      </Card>
    </Sec>
  );
}

/** Settings › Notifications (design): notify, show the text, sound on
 *  desktop; on Android, stay connected or check every 15 minutes (D6). */
/** Hubchat Web: the hubs that can't send this browser its notifications, each named (spec R4.6). */
function WebPushHubs({ on }: { on: boolean }) {
  const snap = useSnap();
  const [hubs, setHubs] = useState<WebPushHub[]>([]);
  const states = (snap.state?.hubs ?? []).map((h) => h.url + h.state).join(" ");
  useEffect(() => {
    if (!on) { setHubs([]); return; }
    let live = true;
    const read = () => api.webPush().then((p) => { if (live) setHubs(p.hubs); }, () => {});
    void read();
    // a hub is told at its next turn: look again shortly
    const t = window.setTimeout(read, 3000);
    return () => { live = false; window.clearTimeout(t); };
  }, [on, states]);
  const cannot = hubs.filter((h) => h.state === "needs_update" || h.state === "refused");
  return <>{cannot.map((h) => (
    <NoteCard key={h.url} icon="dns" className="push-hub-note"><b>{h.name || h.url}</b> {h.state === "needs_update"
      ? "needs an update before it can send notifications to this device."
      : "refused to send notifications to this device. Its owner decides where it may send them."}</NoteCard>
  ))}</>;
}

function Notifications() {
  const snap = useSnap();
  const platform = usePlatform();
  const web = useWeb();
  const n = snap.state?.notifications ?? { enabled: true, preview: true, sound: false, reactions: false };
  const stay = snap.state?.stay_connected;
  const push = snap.state?.push;
  const [chosen, setChosen] = useState("");
  const distributor = chosen || push?.distributor || (push?.distributors.length === 1 ? push.distributors[0] : "");
  // A distributor that was uninstalled stays saved, but can't be retried.
  const installed = !!push?.distributors.includes(distributor);
  const pushApp = (d: string) => d === "io.heckel.ntfy" ? "ntfy" : d;
  const [busy, setBusy] = useState(false);
  useEffect(() => {
    if (platform !== "android") return;
    const timer = window.setInterval(() => void refreshState(), 2000);
    return () => window.clearInterval(timer);
  }, [platform]);
  const set = async (p: Partial<typeof n>) => { try { await api.setNotifications({ ...n, ...p }); await refreshState(); } catch (e) { toast(errText(e)); } };
  const setStay = async (v: boolean) => {
    setBusy(true);
    try { await api.setStayConnected(v); await refreshState(); } catch (e) { toast(errText(e)); }
    setBusy(false);
  };
  const setPush = async (on: boolean, selected = distributor) => {
    if (on && !selected) { toast("Select a UnifiedPush distributor first."); return; }
    setBusy(true);
    try { await api.setPush(on, selected); await refreshState(); } catch (e) { toast(errText(e)); }
    setBusy(false);
  };
  return (
    <>
      {/* your status on Do not disturb (user 2026-10-31 08:52Z): these settings stay, but nothing shows or sounds */}
      {snap.state?.status === "dnd" ? <NoteCard icon="bell" className="dnd-note" style={platform === "desktop" ? { marginTop: 6 } : undefined}><b>Do not disturb is on.</b> Hubchat
        shows no notifications and plays no sound on any of your devices. Messages still arrive. <button type="button" className="link" onClick={() => void pickStatus("auto")}>Turn it off</button></NoteCard> : null}
      <Sec first>
        <Card>
          <ToggleRow icon="bell" t1={web || platform === "android" ? "Notifications" : "Show notifications"} t2={web ? "For new messages while Hubchat is closed or in the background. Your hubs send them." : platform === "android" ? "For chats that are not on screen." : "When a message arrives in a chat that is not on screen."} on={n.enabled} onChange={(v) => void set({ enabled: v })} label="Show notifications" />
          <ToggleRow icon="visibility" t1="Show message text" t2={web ? "Off: notifications only say that there is a new message." : "Off: notifications only say who wrote."} on={n.preview} onChange={(v) => void set({ preview: v })} label="Show message text" />
          <ToggleRow icon="add_reaction" t1="Reactions" t2="Off: reactions update silently. On: notify whenever someone reacts to a message." on={!!n.reactions} disabled={!n.enabled} onChange={(v) => void set({ reactions: v })} label="Reactions" />
          {/* a browser decides the sound itself */}
          {platform === "desktop" && !web ? <ToggleRow icon="bell" t1="Play a sound" on={n.sound} onChange={(v) => void set({ sound: v })} label="Play a sound" /> : null}
        </Card>
      </Sec>
      {web ? <WebPushHubs on={n.enabled} /> : null}
      {platform === "android" && stay != null ? (
        <Sec title="Background">
          {push ? <>
            <Card>
              <ToggleRow icon="bell" t1="Use UnifiedPush" t2="Receive a wake-up through your chosen distributor, then fetch messages from your hubs." on={push.enabled} onChange={(v) => { if (!busy) void setPush(v); }} label="Use UnifiedPush" />
              {push.distributors.length ? <Row t1="Distributor" right={<select aria-label="UnifiedPush distributor" disabled={busy} value={distributor} onChange={(e) => {
                const next = e.target.value; setChosen(next); if (push.enabled) void setPush(true, next);
              }}>
                <option value="" disabled>Select a distributor</option>
                {push.distributors.map((d) => <option key={d} value={d}>{pushApp(d)}</option>)}
              </select>} /> : <Row t1="Install a distributor" t2="UnifiedPush needs a distributor app on this phone. ntfy supports public and self-hosted servers." right={<button className="btn" onClick={() => void openLink("https://ntfy.sh/docs/subscribe/phone/")}>Get ntfy</button>} />}
              {push.enabled ? <Row t1={push.active ? "Push is on" : "Push is not ready"} t2={push.active ? "Hubchat fetches on wake, without its persistent connection notification." : push.status} right={!push.active && installed ? <button className="btn" disabled={busy} onClick={() => void setPush(true)}>Retry</button> : null} /> : null}
            </Card>
            <div className="pad">
              {/* Android pauses a push app that saves battery, and its wake-ups
                  stop (device test 2026-10-10; user 17:42Z: tell people). Its
                  own ongoing notification then stands where Hubchat's was. */}
              {push.enabled && installed ? <NoteCard icon="battery"><b>Let {pushApp(distributor)} run in the background.</b> Android may pause it to save battery. Then messages wait for Hubchat's backup check, about every 15 minutes. In Android's app settings for {pushApp(distributor)}, set battery use to <b>Unrestricted</b> (battery optimization off). {pushApp(distributor)} may show its own quiet notification while it waits for wake-ups. {distributor === "io.heckel.ntfy" ? <>To hide it, turn off ntfy's <b>Background service</b> notifications in Android's settings.</> : <>You can hide it in Android's notification settings for {pushApp(distributor)}.</>}</NoteCard> : null}
              <NoteCard icon="info">Your hub sends only a wake-up signal, with no message content, to the distributor's server. Hubchat then gets your messages from your hub as usual. If your hub is private (for example only reachable over Tailscale), it must still be able to reach the distributor's server.</NoteCard>
            </div>
          </> : null}
          {!push?.active ? <>
          <Card>
            <ToggleRow icon="sync" t1="Stay connected" t2="Messages arrive instantly. Android requires a quiet ongoing notification (“Hubchat is connected”) while Hubchat waits for mail." on={stay} onChange={(v) => { if (!busy) void setStay(v); }} label="Stay connected" />
          </Card>
          <div className="pad"><NoteCard icon="info">{stay ? <><b>On:</b> instant messages, a little more battery.</> : <><b>Off:</b> Hubchat checks about every 15 minutes, so messages and receipts can arrive late. Your status shows offline in between.</>} This setting is used when UnifiedPush is off or still being set up.</NoteCard></div>
          {stay && !push?.active && (snap.state?.device_maker ?? "").toLowerCase() === "samsung" ? <SamsungHide /> : null}
          </> : null}
        </Sec>
      ) : null}
    </>
  );
}

/** Samsung (One UI 6 and later) shows one switch for all of an app's
 *  notifications until its categories are turned on, so hiding only the
 *  ongoing notification takes these steps (user 2026-10-10 12:01Z). */
function SamsungHide() {
  const open = async () => {
    if (!(await api.openApp("connection_notification").catch(() => false))) toast("Android didn't open its settings. Find them in Settings › Apps › Hubchat › Notifications.");
  };
  return (
    <div className="pad samsung-hide">
      <NoteCard icon="bell">
        <b>Hide only the connection notification.</b> On a Samsung phone, Android first shows one switch for all of Hubchat's notifications. To turn off just this one and keep message notifications:
        <ol>
          <li>In your phone's <b>Settings › Notifications › Advanced settings</b>, turn on <b>Manage notification categories for each app</b>.</li>
          <li>In Hubchat's notification settings, turn off <b>Background connection</b> and keep <b>Messages</b> on.</li>
        </ol>
        Or long-press the Hubchat notification and tap the gear.
      </NoteCard>
      <button className="btn block" onClick={() => void open()}><Icon name="settings" />Open notification settings</button>
    </div>
  );
}

function Privacy() {
  const snap = useSnap();
  const on = !!snap.state?.read_receipts;
  const ks = snap.state?.key_storage;
  const ksLine = ks === "file"
    ? "Identity key: file protected by your account's permissions (no Secret Service in this session)"
    : ks === "keyring"
      ? "Identity key: system keyring"
      : null;
  const set = async (v: boolean) => { try { await api.setReadReceipts(v); await refreshState(); } catch (e) { toast(errText(e)); } };
  return (
    <>
    <Sec first>
      <Card>
        <ToggleRow icon="done_all" t1="Send read receipts" t2="Off: people and agents see your messages as delivered, never read. You still see theirs. Your own devices still stay in sync." on={on} onChange={set} label="Send read receipts" />
        {ksLine ? <Row icon="key" t1={ksLine} /> : null}
        <Row icon="contacts" t1="Directory" t2="Everyone on your hubs finds you in their directory: your name, address and about line. Being on a hub means being listed." />
        <Row icon="person" t1="Online status" t2="The hub shows you as online while Hubchat is connected, to everyone on that hub, and as busy once Hubchat hasn't been in front on any of your devices for an hour. This can't be hidden." />
        <Row icon="privacy" t1="Who can message you" t2="Anyone on your hubs who has your address, except contacts you block." />
      </Card>
    </Sec>
    <BlockedContacts />
    <OwnLockdown />
    </>
  );
}

/** Settings › Privacy: a read-only line while our own address is in lockdown on any hub (Mail hub 2.6.0; set by
 *  another client, as Hubchat 1.4.0 has no switch: review I9, or nobody could tell why no one reaches them). */
function OwnLockdown() {
  const snap = useSnap();
  const [hubs, setHubs] = useState<string[]>([]);
  useEffect(() => { let live = true; api.ownLockdown().then((l) => { if (live) setHubs(l); }).catch(() => { if (live) setHubs([]); }); return () => { live = false; }; }, [snap.directory]);
  const text = ownLockdownText(hubs);
  return text ? <Sec title="Lockdown"><Card><Row icon="lock" t1={text} /></Card></Sec> : null;
}

/** Settings › Privacy › Blocked contacts (Mail hub 2.6.0): whom you block, over every hub, each with Unblock. */
function BlockedContacts() {
  const snap = useSnap();
  const hubs = snap.state?.hubs || [];
  const [list, setList] = useState<string[] | null>(null);
  const known = snap.directory.filter((c) => c.blocked).map((c) => c.address).join(",");
  useEffect(() => { let live = true; api.blocked().then((l) => { if (live) setList(l); }).catch(() => { if (live) setList([]); }); return () => { live = false; }; }, [known]);
  return (
    <Sec title="Blocked contacts">
      <Card>
        {!canBlock(hubs) ? <Row icon="block" t1={blockNeedsUpdate(hubs)} /> : null}
        {list === null ? <Row t1="Loading…" /> : !list.length ? <Row icon="block" t1="No one" t2="Block a contact from their chat's menu or Contact info. They can't message you, and you can't message them until you unblock them." /> : list.map((a) => (
          <Row key={a} icon="block" t1={displayName(snap.byAddr.get(a), a)} t2={<Addr a={a} net />} right={<button className="btn ghost" onClick={() => { unblock(a); setList((l) => (l || []).filter((x) => x !== a)); }}>Unblock</button>} />
        ))}
      </Card>
    </Sec>
  );
}

function Appearance() {
  const platform = usePlatform();
  const pref = useThemePref();
  const opts: [ThemePref, string, IconName, string][] = [["dark", "Dark", "dark_mode", "The default, like Orgtree"], ["light", "Light", "light_mode", ""], ["system", "Match system", "contrast", "Follows your system's dark theme setting"]];
  if (platform === "android") {
    return (
      <Sec title="Theme">
        <div role="radiogroup" aria-label="Theme">
          {opts.map(([v, l, , d]) => (
            <label key={v} className="li">
              <input type="radio" name="theme" className="sr" value={v} checked={pref === v} onChange={() => setThemePref(v)} />
              <span className={"radio" + (pref === v ? " on" : "")} aria-hidden="true" />
              <div className="t"><div className="t1">{l}</div>{d ? <div className="t2">{d}</div> : null}</div>
            </label>
          ))}
        </div>
      </Sec>
    );
  }
  const mini = (t: string) => <span className={"mini " + t}><i className="ms" /><i className="mm"><i className="b1" /><i className="b2" /><i className="b3" /></i></span>;
  return (
    <Sec title="Theme" first>
      <div className="radio-cards">
        {opts.map(([v, l, ic]) => (
          <button key={v} className={"rcard" + (pref === v ? " on" : "")} onClick={() => setThemePref(v)} aria-pressed={pref === v}>
            <div className="pv">{v === "system" ? <>{mini("mt-dark")}{mini("mt-light")}</> : mini(v === "dark" ? "mt-dark" : "mt-light")}</div>
            <div className="t1"><Icon name={ic} />{l}</div>
          </button>
        ))}
      </div>
      <div className="help" style={{ marginTop: 10 }}>Dark is the default, like Orgtree. The accent is Orgtree's terracotta.</div>
    </Sec>
  );
}

function UpdateCheck() {
  const platform = usePlatform();
  const avail = useUpdate();
  const step = useInstallStep();
  const auto = useAutoChecks();
  // shared with the tray, which can check and install too (lib/updates.ts)
  const st = useCheckState();
  const check = () => { checkForUpdate().catch(() => {}); };
  const install = () => {
    if (!avail) return;
    // Android's steps show in the banner and here (useInstallStep)
    if (platform === "android") { void avail.install(); return; }
    installUpdate().catch(() => {});
  };
  const android = platform === "android" && avail && step.k !== "idle"
    ? step.k === "permission" ? ALLOW_TEXT.join(" ")
      : step.k === "downloading" ? "Downloading the update… " + step.pct + "%"
      : step.k === "failed" ? "The update didn't install. " + step.msg
      : "Installing. Android may ask you to confirm."
    : null;
  const text = android ?? (st.k === "checking" ? "Checking…" : st.k === "installing" ? "Downloading the update…"
    : st.k === "failed" ? "The update didn't install: " + st.msg : st.k === "error" ? "Couldn't check for updates: " + st.msg
    : avail ? "Hubchat " + avail.version + " is available." : st.k === "none" ? "You have the latest version."
    : auto ? "Hubchat checks for updates when it starts and every 6 hours." : "Automatic checks are off.");
  const busy = st.k === "installing" || st.k === "checking" || step.k === "downloading" || step.k === "installing" || step.k === "confirm";
  return (
    <>
      {/* the button first and the status under it, so the button never moves
          as the status changes (user 2026-10-09 22:58Z) */}
      <div className={platform === "android" ? "about-upd pad" : "about-upd"}>
        {/* Android hasn't let Hubchat install apps yet: Allow opens that setting,
            like the banner's (user 2026-10-10 06:40Z: Update only said so) */}
        {platform === "android" && avail && step.k === "permission"
          ? <button className="btn primary block" onClick={allowInstalls}><Icon name="settings" />Allow</button>
          : avail
          ? <button className={platform === "android" ? "btn primary block" : "btn primary"} onClick={install} disabled={busy}><Icon name="restart" />{platform === "android" ? "Update" : "Restart to update"}</button>
          : <button className={platform === "android" ? "btn block" : "btn"} onClick={check} disabled={st.k === "checking"}><Icon name="refresh" />Check for updates</button>}
        <span className={"help" + (st.k === "error" || st.k === "failed" || step.k === "failed" ? " bad" : "")}>{text}</span>
      </div>
      <Card>
        <ToggleRow icon="sync" t1="Check for updates automatically" t2="When Hubchat starts and every 6 hours. Updates never install on their own." on={auto} onChange={setAutoChecks} label="Check for updates automatically" />
      </Card>
    </>
  );
}

function useVersion(): string {
  const [v, setV] = useState("");
  useEffect(() => { appVersion().then(setV, () => setV("")); }, []);
  return v;
}

/** Settings › Changelog, with the running version to mark. */
function ChangelogTab() {
  return <Changelog running={useVersion()} />;
}

/** Hubchat Web's About, where the apps have their update check (a page is whatever its server serves): which
 *  server that is and what trusting it means, and whether the browser promised to keep Hubchat's data. */
function AboutWeb() {
  const platform = usePlatform();
  // null: not known yet
  const [kept, setKept] = useState<boolean | null>(null);
  useEffect(() => {
    let live = true;
    try { navigator.storage.persisted().then((p) => { if (live) setKept(p); }, () => { /* stays unknown */ }); } catch { /* a browser without it */ }
    return () => { live = false; };
  }, []);
  return (
    <div className={platform === "android" ? "pad" : undefined} style={{ marginTop: 14 }}>
      <NoteCard icon="dns"><b>Served by <span className="mono">{location.origin}</span>.</b> Whoever runs that server controls the code this browser runs. Use a server you or your organisation run.</NoteCard>
      {kept === false ? <NoteCard icon="warning" warn><b>This browser may delete Hubchat's data if you don't open it for a while.</b> Keep your recovery words.</NoteCard> : null}
    </div>
  );
}

function About() {
  const platform = usePlatform();
  const web = useWeb();
  const version = useVersion();
  const ver = version ? "Version " + version : "\u00a0";
  const text = "Hubchat is a chat client for the Orgtree mail hub. It talks to Orgtree orgs, AI agent sessions (such as Claude Code or Codex) and people by address. There is no account and no cloud: your identity lives on your devices and your messages travel through hubs you choose.";
  if (platform === "android") return <><div className="hero"><Logo size={72} /><div className="name">Hubchat</div><div className="dim">{ver}</div></div><div className="pad help" style={{ fontSize: 14, lineHeight: 1.55 }}>{text}</div>{web ? <AboutWeb /> : <UpdateCheck />}</>;
  return (
    <>
      <div style={{ display: "flex", gap: 16, alignItems: "center", margin: "10px 0 18px" }}><Logo size={56} /><div><div style={{ font: "600 20px var(--font-display)", color: "var(--ink-strong)" }}>Hubchat</div><div className="dim">{ver}</div></div></div>
      <div className="help" style={{ fontSize: 13.5, lineHeight: 1.55 }}>{text}</div>
      {web ? <AboutWeb /> : <UpdateCheck />}
    </>
  );
}

export function SettingsSection({ tab, onLink, goTab, onOpenChat, profileDraft, onProfileDraft }: { tab: SetTab; onLink?: (tab?: LinkTab, input?: string) => void; goTab?: (t: SetTab) => void; onOpenChat?: (peer: string) => void; profileDraft?: ProfileDraft | null; onProfileDraft?: (d: ProfileDraft | null) => void }) {
  switch (tab) {
    case "profile": return <Profile draft={profileDraft} onDraft={onProfileDraft} />;
    case "hubs": return <Hubs />;
    case "devices": return <Devices onLink={onLink} goTab={goTab} />;
    case "transfers": return <TransfersPanel onOpen={onOpenChat} />;
    case "notifications": return <Notifications />;
    case "general": return <General />;
    case "developer": return <Developer />;
    case "recovery": return <Recovery />;
    case "privacy": return <Privacy />;
    case "appearance": return <Appearance />;
    case "help": return <GuideBody />;
    case "changelog": return <ChangelogTab />;
    default: return <About />;
  }
}

/** Desktop: the settings modal. */
export function SettingsModal({ tab, setTab, onClose, onOpenChat }: { tab: SetTab; setTab: (t: SetTab) => void; onClose: () => void; onOpenChat?: (peer: string) => void }) {
  const snap = useSnap();
  const hubBad = snap.state?.hubs.some((h) => h.state === "disconnected" || h.state === "refused");
  const dlg = useDialogFocus();
  // Quit Hubchat and Developer logs: a page has no desktop process or local log folder
  const web = useWeb();
  const tabs = web ? TABS.filter(([k]) => k !== "developer") : TABS;
  const activeTab: SetTab = tabs.some(([k]) => k === tab) ? tab : "general";
  const [profileDraft, setProfileDraft] = useState<ProfileDraft | null>(null);
  // the section list is a tab list, as Orgtree's SettingsTabs: the open section is announced as selected, one tab
  // stop for the list, and arrows, Home and End move between sections (symmetry audit ux08 S4)
  const tabRefs = useRef<(HTMLButtonElement | null)[]>([]);
  const go = (to: number) => { setTab(tabs[to]![0]); tabRefs.current[to]?.focus(); };
  return (
    <div className="scrim" onMouseDown={(e) => { if (e.target === e.currentTarget) onClose(); }}>
      <div className="modal settings" role="dialog" aria-modal="true" aria-labelledby="settings-title" tabIndex={-1} ref={dlg.ref} onKeyDown={dlg.onKeyDown}>
        <nav className="set-nav">
          <h3 id="settings-title" aria-level={2}>Settings</h3>
          <div role="tablist" aria-label="Settings sections" aria-orientation="vertical" className="set-tabs">
            {tabs.map(([k, label, ic], i) => (
              <button key={k} type="button" role="tab" id={"settab-" + k} aria-selected={activeTab === k} aria-controls={activeTab === k ? "set-panel" : undefined}
                tabIndex={activeTab === k ? 0 : -1} className={activeTab === k ? "on" : ""} ref={(el) => { tabRefs.current[i] = el; }} onClick={() => setTab(k)}
                onKeyDown={(e) => {
                  if (e.altKey || e.ctrlKey || e.metaKey || e.nativeEvent.isComposing) return;
                  if (e.key === "ArrowDown" || e.key === "ArrowRight") { e.preventDefault(); go((i + 1) % tabs.length); }
                  else if (e.key === "ArrowUp" || e.key === "ArrowLeft") { e.preventDefault(); go((i - 1 + tabs.length) % tabs.length); }
                  else if (e.key === "Home") { e.preventDefault(); go(0); }
                  else if (e.key === "End") { e.preventDefault(); go(tabs.length - 1); }
                }}>
                <Icon name={ic} />{label}
                {k === "recovery" && !snap.state?.recovery_saved ? <span className="warnmark" title="Recovery words not saved" /> : null}
                {k === "hubs" && hubBad ? <span className="warnmark" title="A hub is unreachable" /> : null}
              </button>
            ))}
          </div>
          {web ? null : <>
            <div className="sep" role="separator" />
            <button type="button" onClick={() => { api.quit().catch((e) => toast(errText(e))); }}><Icon name="logout" />Quit Hubchat</button>
          </>}
        </nav>
        <div className="set-main">
          <div className="modal-h"><h3>{tabs.find((t) => t[0] === activeTab)![1]}</h3><button className="icon-btn" onClick={onClose} title="Close (Esc)" aria-label="Close"><Icon name="close" /></button></div>
          <div className="set-body scroll" key={activeTab} role="tabpanel" id="set-panel" aria-labelledby={"settab-" + activeTab}><SettingsSection tab={activeTab} goTab={setTab} onOpenChat={onOpenChat} profileDraft={profileDraft} onProfileDraft={setProfileDraft} /></div>
        </div>
      </div>
    </div>
  );
}

/** Android: the settings list. */
export function SettingsList({ onOpen, onBack }: { onOpen: (t: SetTab) => void; onBack: () => void }) {
  const snap = useSnap();
  const me = snap.state!.me!;
  const pref = useThemePref();
  const version = useVersion();
  const hs = hubSummary(snap.state!.hubs);
  const chev = <Icon name="chevron_right" className="chev" />;
  const warn = <span className="warnmark" />;
  return (
    <div className="scr">
      <div className="appbar flat"><button className="icon-btn" onClick={onBack} aria-label="Back"><Icon name="back" /></button><div className="title">Settings</div></div>
      <div className="scr-body">
        <div className="profile-card" onClick={() => onOpen("profile")} role="button" tabIndex={0} onKeyDown={pressKeys(() => onOpen("profile"))}>
          <Avatar kind="me" name={me.name || me.id} size={56} />
          <div className="t"><div className="n">{me.name || me.id}</div><div className="a"><Addr a={me.address} net /></div></div>
          <button className="icon-btn" onClick={(e) => { e.stopPropagation(); void copyText("@net:" + me.address, "Address copied"); }} aria-label="Copy address"><Icon name="copy" /></button>
        </div>
        <Row icon="dns" t1="Hubs" t2={hs.text} right={<>{snap.state!.hubs.some((h) => h.state === "disconnected" || h.state === "refused") ? warn : null}{chev}</>} onClick={() => onOpen("hubs")} />
        <Row icon="phone" t1="Devices" t2="Link a device · key file" right={chev} onClick={() => onOpen("devices")} />
        <Row icon="transfers" t1="Transfers" t2="In progress · transfer history" right={chev} onClick={() => onOpen("transfers")} />
        <Row icon="bell" t1="Notifications" t2={snap.state!.push?.active ? "UnifiedPush" : snap.state!.stay_connected === false ? "Checks every 15 minutes" : "Connected in the background"} right={chev} onClick={() => onOpen("notifications")} />
        <Row icon="key" t1="Recovery words" t2={snap.state!.recovery_saved ? "Saved" : <span style={{ color: "var(--warn)" }}>Not saved yet</span>} right={<>{snap.state!.recovery_saved ? null : warn}{chev}</>} onClick={() => onOpen("recovery")} />
        <Row icon="privacy" t1="Privacy" t2="Read receipts · who can reach you" right={chev} onClick={() => onOpen("privacy")} />
        <Row icon="palette" t1="Appearance" t2={pref === "system" ? "Match system" : pref === "light" ? "Light" : "Dark"} right={chev} onClick={() => onOpen("appearance")} />
        <Row icon="help" t1="Help" t2="Setting up Hubchat" right={chev} onClick={() => onOpen("help")} />
        <Row icon="history" t1="Changelog" t2="What changed in each version" right={chev} onClick={() => onOpen("changelog")} />
        <Row icon="info" t1="About" t2={version ? "Version " + version : undefined} right={chev} onClick={() => onOpen("about")} />
      </div>
    </div>
  );
}
