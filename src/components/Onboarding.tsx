// First run. The fork: create a new identity (id → address → hubs → recovery
// words) or bring an existing one. Main path (user 19:12-19:13Z): the other
// device shows a link QR, this phone scans it (or types its code), joins
// through the hub and waits for the other device to approve; what arrives is
// reviewed (its hubs, as this device reaches them: user 20:38Z) and saved
// only on Confirm. Also: this device shows a code for the other one to
// approve, a key QR, a key file, or the recovery words. A bundle that brings
// hubs goes straight to the app; the words (or a bundle without hubs) go on
// to the add-hubs step.
import { useEffect, useRef, useState, type DragEvent, type ReactNode, type RefObject } from "react";
import { copyWords, downloadWords } from "../lib/recovery";
import { RECOVERY_FILE_ERROR, RECOVERY_FILE_LIMIT, recoveryFileWords } from "../lib/recoveryFile";
import { api, type KeyLost, type LinkEvent, type LinkStart, type Probe } from "../api";
import { Icon, Logo, type IconName } from "../lib/icons";
import { useFileDrop } from "../lib/drop";
import { isFileDragEvent, isWebReachableHubUrl, readDroppedInviteFile, safeInviteError, stripControls, validateInviteForSetup, type ParsedInviteFile } from "../lib/inviteFile";
import { baseName, copyText, errText, pickInviteFile, pickKeyFile, scanQr, serverName, suggestedHubs } from "../lib/native";
import { getSnap, refreshAll, refreshDirectory, refreshState, setOnboarding, useSnap } from "../lib/store";
import { splitAddr } from "../lib/peers";
import { classifyCredentialInput, parseHubInviteLink } from "../lib/secureHubs";
import { toast } from "../lib/toast";
import { acceptInviteWithLocalNetwork, allowLocalNetwork, isLocalNetworkBlockedState, isVpnActive, openLocalNetworkSettings, refreshLocalNetworkPermission, resolveLocalNetworkPermission, useOnResume, type LocalNetworkBlockedState } from "../lib/localNetwork";
import { HubAdder, type Suggested } from "./HubAdder";
import { HubReview, useHubReview } from "./HubReview";
import { SHOW_HUB_VERIFICATION } from "./HubVerification";
import { clearHeldInviteFile, holdInviteFileForLater, InvitePreviewCard, openInviteFileDialog, releaseHeldInviteFile, useOnboardingInvite, type OnboardingInviteReq } from "./InviteFileModal";
import { LocalNetworkCard } from "./LocalNetworkCard";
import { chatLinkTarget } from "../lib/chatlink";
import { usePendingLink } from "../lib/visibility";
import { hasActiveSetup, isSetupLink, scanSetup, startSetup, useLinkInstead } from "../lib/setup";
import { FINISH_IDENTITY_NOTICE, isMismatchRefusal, isMismatchState } from "../lib/mismatchFlow";
import { unsent } from "../lib/voice";
import { stoppedText, unreachedText } from "../lib/signOut";
import { formatCode } from "./LinkDevice";
import { closeGuide, openGuide } from "./Guide";
import { Confirm, NoteCard, QR, defaultDeviceName, useDeviceWord, useIsWindowsDesktop, useNow, useOs, usePlatform, useWeb } from "./ui";
import footerCrop from "../assets/desktop-footer-qr.png";
import footerQr from "../assets/desktop-footer-qr.json";

// review: the hubs a linked identity brings (shown by LinkWait once it arrives)
type Step = "welcome" | "inviteaddr" | "invite" | "id" | "addr" | "hub" | "key" | "method" | "restore" | "linkhub" | "linkcode" | "scan" | "keyfile"
  | "typecode" | "joinname" | "joinhub" | "join" | "needgive" | "review";
// join: scan the other device's link QR; type: type its code (and the hub); invite: join from a .mailhub-invite file
type Flow = "new" | "invite" | "words" | "link" | "qr" | "file" | "join" | "type";
const FLOW: Record<Flow, Step[]> = {
  new: ["welcome", "id", "addr", "hub", "key"],
  invite: ["welcome", "invite", "id", "hub", "key"],
  words: ["welcome", "method", "restore", "hub"],
  link: ["welcome", "method", "linkhub", "linkcode", "review"],
  qr: ["welcome", "method", "scan", "hub"],
  file: ["welcome", "method", "keyfile", "hub"],
  join: ["welcome", "method", "scan", "joinname", "join", "review"],
  type: ["welcome", "method", "typecode", "joinname", "join", "review"],
};
const VIA: Record<Flow, string> = { new: "", invite: "", words: "Your words", link: "Linking", qr: "The QR code", file: "Your key file", join: "Linking", type: "Linking" };

/** Validated invite file held in-memory while progressing through first-run invite setup. */
interface SetupInvite {
  parsed: ParsedInviteFile;
  expiry: { text: string; expired: boolean } | null;
  name: string | null;
  targetHub: string | null;
}

interface DropProps {
  dropRef?: RefObject<HTMLDivElement | null>;
  dropActive?: boolean;
  onDragOver?: (e: DragEvent<HTMLDivElement>) => void;
  onDragLeave?: (e: DragEvent<HTMLDivElement>) => void;
  onDrop?: (e: DragEvent<HTMLDivElement>) => void;
  notice?: { kind: "ok" | "bad"; text: string } | null;
}

/** The other device's code, and the hub to join it through (verified: this device reached it). */
interface Join { code: string; hub: string | null; hubs?: string[]; hubName?: string | null; ok?: { url: string; name: string; token?: string | null; invite?: string | null }; needsToken?: { url: string; name: string } }

interface Action { label: ReactNode; onClick: () => void; primary?: boolean; disabled?: boolean }

function Frame({ step, flow, back, actions, wide, drop, children }: { step: Step; flow: Flow; back?: () => void; actions: Action[]; wide?: boolean; drop?: DropProps; children: ReactNode }) {
  const platform = usePlatform();
  const cur = step === "joinhub" ? "joinname" : step === "needgive" ? "scan" : step === "inviteaddr" ? "invite" : step;
  const dots = step === "welcome" ? null : <div className="dots">{FLOW[flow].map((s) => <i key={s} className={s === cur ? "on" : ""} />)}</div>;
  const btn = (a: Action, i: number, block: boolean) => (
    <button key={i} className={"btn" + (a.primary ? " primary" : " ghost") + (block ? " block" : "")} onClick={a.onClick} disabled={a.disabled}>{a.label}</button>
  );
  const noticeBanner = drop?.notice ? (
    <div className={"probe-card " + drop.notice.kind} role={drop.notice.kind === "bad" ? "alert" : "status"}>
      <Icon name={drop.notice.kind === "bad" ? "error" : "check_circle"} />
      <div><bdi>{drop.notice.text}</bdi></div>
    </div>
  ) : null;
  if (platform === "android") {
    return (
      <div className="screen" ref={drop?.dropRef} onDragOver={drop?.onDragOver} onDragLeave={drop?.onDragLeave} onDrop={drop?.onDrop}>
        <div className={"ob" + (drop?.dropActive ? " drop-on" : "")}>
          {back ? <button className="icon-btn obback" onClick={back} aria-label="Back"><Icon name="back" /></button> : null}
          <div className="ob-body" style={back ? { paddingTop: 4 } : undefined}>{noticeBanner}{children}</div>
          {step !== "welcome" ? <div className="ob-foot">{dots}{actions.map((a, i) => btn(a, i, true))}</div> : null}
        </div>
      </div>
    );
  }
  return (
    <div className="app"><div className="body"><div className="ob" ref={drop?.dropRef} onDragOver={drop?.onDragOver} onDragLeave={drop?.onDragLeave} onDrop={drop?.onDrop}>
      <div className={"ob-card" + (wide ? " wide" : "") + (drop?.dropActive ? " drop-on" : "")}>
        {noticeBanner}
        {children}
        {step !== "welcome" ? (
          <div className="ob-foot">
            {back ? <button className="btn ghost" onClick={back}><Icon name="back" />Back</button> : <span />}
            {dots}
            <div style={{ display: "flex", gap: 8 }}>{[...actions].reverse().map((a, i) => btn(a, i, false))}</div>
          </div>
        ) : null}
      </div>
    </div></div></div>
  );
}

const ObAddr = ({ a }: { a: string }) => { const [h, t] = splitAddr(a); return <span className="mono obaddr">@net:{h}<span className="tg acc">{t}</span></span>; };

function Feat({ ic, t, s }: { ic: IconName; t: string; s: string }) {
  return <div className="ob-feat"><span className="fi"><Icon name={ic} /></span><div><b>{t}</b><span>{s}</span></div></div>;
}
function MismatchLinkGuard() {
  usePendingLink((input) => {
    if (isSetupLink(input)) { startSetup(input); return; }
    toast(FINISH_IDENTITY_NOTICE);
  });
  return null;
}

/** This device had an identity, but its key is gone (user 2026-10-10: Windows
 *  lost every saved sign-in after a crash, and Hubchat started over as if
 *  new, without a word): say so, and bring the key back. The chats stay. */
export function LostKey({ lost, err, onPick }: { lost: KeyLost; err?: string | null; onPick: (s: "method" | "restore") => void }) {
  const platform = usePlatform();
  // Hubchat Web: the device is this browser, which keeps the key itself
  const web = useWeb();
  const device = useDeviceWord();
  const windows = useIsWindowsDesktop();
  const [confirm, setConfirm] = useState(false);
  const [useFoundAsk, setUseFoundAsk] = useState(false);
  const [busy, setBusy] = useState(false);
  const [tries, setTries] = useState(0);
  const found = lost.found ?? null;
  const stopped = stoppedText(device);
  const finishSignOut = async () => {
    setBusy(true);
    try {
      const missed = await api.signOut();
      unsent.clear();
      await refreshAll();
      const note = unreachedText(missed, device);
      if (note) toast(note);
    } catch (e) { toast(errText(e)); setBusy(false); await refreshAll(); }
  };
  const who = lost.address ? <b className="mono inl">{lost.address}</b> : "your identity";
  const foundWho = found ? <b className="mono inl">{found}</b> : null;
  // a key store that doesn't answer may only be slow (just after signing
  // in): ask again every 5 s for a minute, and on Try again
  const retrying = lost.unreadable && tries < 12;
  const retry = async () => {
    try { await api.retryKey(); } catch { /* still not answering */ }
    setTries((n) => n + 1);
    await refreshAll();
  };
  useEffect(() => {
    if (!retrying) return;
    const t = setTimeout(() => void retry(), 5000);
    return () => clearTimeout(t);
  }, [retrying, tries]);
  const startOver = async () => {
    setBusy(true);
    try { await api.startOver(); await refreshAll(); } catch (e) { toast(errText(e)); setBusy(false); }
  };
  const useFound = async () => {
    if (!found) return;
    setBusy(true);
    try {
      await api.useFoundIdentity(found);
      await refreshAll();
    } catch (e) {
      toast(errText(e));
      setUseFoundAsk(false);
      setBusy(false);
      await refreshAll();
    }
  };
  if (lost.signing_out) {
    return (
      <Frame step="welcome" flow="new" actions={[]}>
        <div className="lk">
          <Icon name="logout" />
          <h2>{stopped.title}</h2>
          <p className="lead">{stopped.body}</p>
          <div className="lk-acts">
            <button className="btn primary" onClick={() => void finishSignOut()} disabled={busy}>{busy ? stopped.busy : stopped.retry}</button>
          </div>
        </div>
      </Frame>
    );
  }
  if (confirm) {
    return (
      <Frame step="welcome" flow="new" actions={[]}>
        <h2>Start over with a new identity?</h2>
        <p className="lead">This removes this {device}'s chats, hubs and settings for {who}. Your address keeps working on your other devices, and you can bring it back here later by linking.</p>
        <div className="lk-acts">
          <button className="btn primary" onClick={() => void startOver()} disabled={busy}>{busy ? "Removing…" : "Start over"}</button>
          <button className="btn ghost" onClick={() => setConfirm(false)} disabled={busy}>Keep them</button>
        </div>
      </Frame>
    );
  }
  const keeper = web ? "This browser" : windows ? "Windows" : platform === "android" ? "Android" : "This computer's keychain";
  return (
    <Frame step="welcome" flow="new" actions={[]}>
      <div className="lk">
        <Icon name="key" />
        {found ? <>
          <MismatchLinkGuard />
          <h2>Different identity in this session's key store</h2>
          <p className="lead">This device's chats belong to {who}. The key store in this session holds a different identity, {foundWho}.</p>
          {err ? <div className="probe-card bad" role="alert"><Icon name="error" /><div>{err}</div></div> : null}
          <div className="probe-card">
            <Icon name="key" />
            <div>Check this session's key store again if you switched or unlocked it.</div>
            <button className="btn sm" onClick={() => void retry()} disabled={busy}>Try again</button>
          </div>
          <div className="ob-sub">Choose which identity to use</div>
        </> : lost.unreadable ? <>
          <h2>Hubchat can't read its key yet</h2>
          <p className="lead">{windows ? "Windows' Credential Manager" : platform === "android" ? "Android" : "The keychain"} isn't answering, so Hubchat can't open the key for {who} yet. This can happen just after you sign in. Your chats are still on this {device}.</p>
          <div className={"probe-card" + (retrying ? " busy" : "")}>
            {retrying ? <span className="spin" /> : <Icon name="error_outline" />}
            <div>{retrying ? "Trying again…" : "It still isn't answering."}</div>
            <button className="btn sm" onClick={() => void retry()}>Try again</button>
          </div>
          <div className="ob-sub">If it doesn't come back</div>
        </> : <>
          <h2>Hubchat lost its key on this {device}</h2>
          <p className="lead">{keeper} no longer has the key Hubchat saved for {who}.{windows ? " This can happen when Windows resets its saved sign-ins, for example after it crashes." : ""} Your chats are still on this {device}.</p>
          <div className="ob-sub">Bring your key back</div>
        </>}
        <div className="methods">
          {found ? <Opt cls="method" ic="person" t={`Use ${found} here`} s={`Remove ${lost.address ?? "the previous identity"}'s chats, hubs and drafts from this ${device} and sign in as ${found}.`} onClick={() => setUseFoundAsk(true)} /> : null}
          <Opt cls="method" ic="link" t="Link from your other device" s={"Your phone, or another device with your identity, approves this " + device + ". Your key comes back, and your chats stay."} onClick={() => onPick("method")} />
          <Opt cls="method" ic="key" t="Recovery words" s="Type the 24 words you saved when you made your identity." onClick={() => onPick("restore")} />
          {retrying || found ? null : <Opt cls="method" ic="add" t="Start over with a new identity" s={"This " + device + "'s chats, hubs and settings are removed. Your address keeps working on your other devices."} onClick={() => setConfirm(true)} />}
        </div>
      </div>
      {useFoundAsk && found ? (
        <Confirm title={`Use ${found} here?`} okLabel={`Use ${found} here`} danger busy={busy} onOk={() => void useFound()} onCancel={() => { if (!busy) setUseFoundAsk(false); }}>
          <p>This removes {who}'s chats, hubs and drafts from this device. {who} keeps working on its other devices and through its recovery words.</p>
        </Confirm>
      ) : null}
    </Frame>
  );
}

function Opt({ cls, ic, t, s, tag, onClick }: { cls: string; ic: IconName; t: string; s: ReactNode; tag?: ReactNode; onClick?: () => void }) {
  return (
    <button className={cls} onClick={onClick}>
      <span className="fi"><Icon name={ic} /></span>
      <span className="t"><b>{t}{tag}</b><span>{s}</span></span>
      <Icon name="chevron_right" className="chev" />
    </button>
  );
}
const Tag = ({ acc, children }: { acc?: boolean; children: ReactNode }) => <> <span className={"chip" + (acc ? " acc" : "")}>{children}</span></>;
const pad = (platform: string) => (platform === "android" ? { padding: "0 20px" } : undefined);

/** Under Scan setup code (hubchat-ux-flow.md §5): where the code comes from. */
export function NoCode() {
  const isWin = useIsWindowsDesktop();
  return (
    <p className="nocode">No code? On {isWin ? "your PC" : "the device running Orgtree"}, open <b>Orgtree › App settings › Mail hub › Connect your phone</b>. No Orgtree? <button className="link" onClick={() => openGuide()}>See the guide.</button></p>
  );
}

/** What the browser mock's camera reads by default: a PC's link QR. */
const MOCK_LINK_QR = "hubchat://link?code=M3PX-7QRT-K2ZD-9HAW&hub=" + encodeURIComponent("http://hub.office.lan:7370") + "&role=give";

/** A real crop of the desktop sidebar footer (tools/make-footer-crop.mjs) with
 *  its QR button ringed: where to click on the PC to show the link QR. */
function FooterHint() {
  const q = footerQr;
  const isWin = useIsWindowsDesktop();
  return (
    <figure className="fhint">
      <div className="fhint-img">
        <img src={footerCrop} alt={isWin
          ? "The bottom of Hubchat's chat list on a PC: your address, the copy button and the QR code button"
          : "The bottom of Hubchat's chat list on desktop: your address, the copy button and the QR code button"} />
        <i className="fhint-ring" style={{ left: `calc(${q.x}% - 5px)`, top: `calc(${q.y}% - 5px)`, width: `calc(${q.w}% + 10px)`, height: `calc(${q.h}% + 10px)` }} />
      </div>
      <figcaption>{isWin ? "On your PC" : "On your other device"}, click this button in Hubchat to show the code.</figcaption>
    </figure>
  );
}

// ------------------------------------------------- link: this device waits
type Arrived = Extract<LinkEvent, { state: "review" }>;
type Wait = { k: "starting" } | { k: "waiting"; s: LinkStart; until: number } | { k: "failed"; msg: string } | { k: "expired" }
  | { k: "review"; ev: Arrived; busy?: boolean; err?: string | null };

/** An identity arrived: its hubs, as this device reaches them, to check
 *  before anything is saved. Confirm adopts it with the ticked hubs. */
function ReviewStep({ ev, flow, busy, err, onConfirm, onCancel }: { ev: Arrived; flow: Flow; busy?: boolean; err?: string | null; onConfirm: (urls: string[]) => void; onCancel: () => void }) {
  const device = useDeviceWord();
  const rev = useHubReview(ev.hubs);
  const back = () => { if (!busy) onCancel(); };
  return (
    <Frame step="review" flow={flow} back={back} wide
      actions={[{ label: busy ? "Saving…" : "Confirm", primary: true, disabled: busy || rev.blocked, onClick: () => onConfirm(rev.urls) }, { label: "Cancel", disabled: busy, onClick: back }]}>
      <h2>Bring these hubs to this {device}?</h2>
      <p className="lead"><ObAddr a={ev.to} />{ev.name ? <> ({ev.name})</> : null} arrived. {ev.hubs.length
        ? <>These hubs come with it. Check the address this {device} should use for each; untick any you don't want.</>
        : <>No hubs came with it. Add the one this {device} should use.</>}</p>
      <HubReview rev={rev} disabled={busy} />
      {err ? <div className="probe-card bad"><Icon name="error" /><div><b>Couldn't save it</b>{err}</div></div> : null}
    </Frame>
  );
}

/** Show the code and its QR, listen for approval, count down 10 minutes,
 *  then review what arrived. With `code` (the other device's code, scanned
 *  or typed) this device joins that code instead and shows no code of its
 *  own; `other` then offers a new scan (or a new typed code) when it fails
 *  or runs out. */
function LinkWait({ hub, hubName, name, code, aliases, token, invite, other, confirmReplace, onRefused, onDone, onCancel, step, flow }: { hub: string; hubName: string; name: string; code?: string; aliases?: string[]; token?: string | null; invite?: string | null; other?: Action; confirmReplace?: (run: () => void) => void; onRefused?: (msg: string) => boolean; onDone: (address: string) => void; onCancel: () => void; step: Step; flow: Flow }) {
  const platform = usePlatform();
  const [st, setSt] = useState<Wait>({ k: "starting" });
  const [attempt, setAttempt] = useState(0);
  const now = useNow(st.k === "waiting");
  const startedFor = useRef(-1);
  const alive = useRef(false);
  /** live: listening; review: an identity waits for Confirm; over: confirmed or cancelled. */
  const phase = useRef<"live" | "review" | "over">("live");
  const onDoneRef = useRef(onDone);
  onDoneRef.current = onDone;

  // leaving this screen stops listening, or drops what arrived unconfirmed
  // (not on StrictMode's re-mount)
  useEffect(() => {
    alive.current = true;
    return () => {
      alive.current = false;
      setTimeout(() => {
        if (alive.current) return;
        if (phase.current === "live") void api.linkCancel().catch(() => {});
        else if (phase.current === "review") void api.linkDiscard().catch(() => {});
      }, 0);
    };
  }, []);
  useEffect(() => {
    let un: (() => void) | null = null; let gone = false;
    void api.onLink((e) => {
      if (e.state === "waiting") setSt((s) => (s.k === "waiting" ? { ...s, until: Date.now() + e.expires_in_s * 1000 } : s));
      else if (e.state === "review") { phase.current = "review"; setSt({ k: "review", ev: e }); }
      else if (e.state === "failed") setSt({ k: "failed", msg: e.error });
      else if (e.state === "expired") setSt({ k: "expired" });
    }).then((u) => { if (gone) u(); else un = u; });
    return () => { gone = true; un?.(); };
  }, []);
  useEffect(() => {
    if (startedFor.current === attempt) return;
    startedFor.current = attempt;
    setSt({ k: "starting" });
    api.linkStart(hub, name, code ?? null, aliases ?? null, token ?? null, invite ?? null).then(
      (s) => setSt({ k: "waiting", s, until: Date.now() + 600e3 }),
      (e) => setSt({ k: "failed", msg: errText(e) }),
    );
  }, [attempt, hub, name, code, token, invite]);

  const cancel = () => {
    const was = phase.current;
    phase.current = "over";
    if (was === "review") void api.linkDiscard().catch(() => {});
    else void api.linkCancel().catch(() => {});
    onCancel();
  };
  const again = () => setAttempt((a) => a + 1);
  const confirm = async (urls: string[]) => {
    setSt((s) => (s.k === "review" ? { ...s, busy: true, err: null } : s));
    let address: string;
    try { address = await api.linkConfirm(urls); }
    catch (e) {
      const msg = errText(e);
      if (onRefused?.(msg)) { phase.current = "over"; return; }
      setSt((s) => (s.k === "review" ? { ...s, busy: false, err: msg } : s));
      return;
    }
    phase.current = "over";
    onDoneRef.current(address);
  };
  const device = useDeviceWord();
  const isWin = useIsWindowsDesktop();
  const otherDev = "your other device";
  if (st.k === "review") return <ReviewStep ev={st.ev} flow={flow} busy={st.busy} err={st.err} onConfirm={(urls) => (confirmReplace ? confirmReplace(() => void confirm(urls)) : void confirm(urls))} onCancel={cancel} />;
  if (code) {
    let jb: ReactNode;
    if (st.k === "waiting") {
      const left = Math.max(0, Math.ceil((st.until - now) / 1000));
      const mmss = Math.floor(left / 60) + ":" + String(left % 60).padStart(2, "0");
      jb = (
        <>
          <div className="approve"><Icon name={platform === "android" ? "phone" : "computer"} /><div className="t"><b>“{name}”</b><span>Asking to be linked · code {st.s.code}</span></div></div>
          <div className="waiting"><span className="spin" /><span>Waiting for you to approve it on {otherDev}…</span><span className="cd" title="The code works for 10 minutes">{mmss}</span></div>
          <div className="help" style={{ marginTop: 10, ...pad(platform) }}>Your other device shows <b>Link “{name}”?</b> under <b>Link a device › Show a QR code</b>. Your key, hub list and profile come back sealed with the code through {hubName}: the hub carries them but can't read them.</div>
        </>
      );
    } else if (st.k === "starting") {
      jb = <div className="probe-card busy"><span className="spin" /><div>Joining through {hubName}…</div></div>;
    } else if (st.k === "expired") {
      jb = <div className="probe-card bad"><Icon name="hourglass" /><div><b>The code expired</b>It wasn't approved within 10 minutes. Show a new code on {otherDev} ({platform === "android" ? "the QR button, or " : ""}Link a device › Show a QR code) and try again.</div></div>;
    } else {
      jb = <div className="probe-card bad"><Icon name="error" /><div><b>Linking didn't work</b>{st.msg}</div></div>;
    }
    const acts: Action[] = st.k === "waiting" || st.k === "starting"
      ? [{ label: "Cancel", onClick: cancel }]
      : [...(other ? [{ ...other, primary: true }] : []), ...(st.k === "failed" ? [{ label: "Try again", primary: !other, onClick: again }] : []), { label: "Cancel", onClick: cancel }];
    return (
      <Frame step={step} flow={flow} back={cancel} wide actions={acts}>
        <h2>Approve this {device} on {otherDev}</h2>
        <p className="lead">A request from <b>“{name}”</b> is waiting there. Tap <b>Approve</b> on {otherDev} to bring your identity to this {device}.</p>
        {jb}
      </Frame>
    );
  }
  let body: ReactNode;
  if (st.k === "waiting") {
    const left = Math.max(0, Math.ceil((st.until - now) / 1000));
    const mmss = Math.floor(left / 60) + ":" + String(left % 60).padStart(2, "0");
    body = (
      <>
        {platform === "android"
          ? <div className="obpair"><QR text={st.s.qr} size={190} /><div className="paircode long">{st.s.code}</div></div>
          : <div className="pair"><QR text={st.s.qr} size={168} /><div style={{ minWidth: 0 }}><div className="help">This {device}'s code</div><div className="paircode long">{st.s.code}</div>
              <ol><li>A phone scans the QR code.</li><li>{isWin ? "A PC types the code." : "Another device types the code."}</li><li>Check that it names <b>{name}</b>, then approve.</li></ol></div></div>}
        <div className="waiting"><span className="spin" /><span>Waiting for your other device to approve…</span><span className="cd" title="The code works for 10 minutes">{mmss}</span></div>
        <div className="help" style={{ marginTop: 10, ...pad(platform) }}>The code works once, for 10 minutes, through {hubName}. Your key, hub list and profile come back sealed with it: the hub carries them but can't read them.</div>
      </>
    );
  } else if (st.k === "starting") {
    body = <div className="probe-card busy"><span className="spin" /><div>Getting a code from {hubName}…</div></div>;
  } else if (st.k === "expired") {
    body = <div className="probe-card bad"><Icon name="hourglass" /><div><b>The code expired</b>Nobody approved it within 10 minutes. Get a new code and approve it from your other device.</div></div>;
  } else {
    body = <div className="probe-card bad"><Icon name="error" /><div><b>Linking didn't work</b>{st.msg}</div></div>;
  }
  const actions: Action[] = st.k === "waiting" || st.k === "starting"
    ? [{ label: "Cancel", onClick: cancel }]
    : [{ label: "Get a new code", primary: true, onClick: again }, { label: "Cancel", onClick: cancel }];
  return (
    <Frame step={step} flow={flow} back={cancel} wide actions={actions}>
      <h2>Approve this {device} from your other device</h2>
      <p className="lead">On a device that already uses Hubchat: <b>Settings › Devices › Link a device</b>, then scan this code or type it.</p>
      {body}
    </Frame>
  );
}

/** `start`: open at that step (the lost-key screen's choices); `home`: Back
 *  from the first steps returns there instead of to the welcome screen. */
export function Onboarding({ start, home, onMismatchRefused }: { start?: "method" | "restore"; home?: () => void; onMismatchRefused?: (msg: string) => void } = {}) {
  const snap = useSnap();
  const platform = usePlatform();
  // Hubchat Web: a page scans nothing, and for now recovery words are its one way to bring an identity
  const web = useWeb();
  const os = useOs();
  const device = useDeviceWord();
  const isWin = useIsWindowsDesktop();
  const [step, setStep] = useState<Step>(start ?? "welcome");
  const [flow, setFlow] = useState<Flow>(start ? "words" : "new");
  const [id, setId] = useState("");
  const [name, setName] = useState("");
  // The id follows the display name until the user edits it (user 18:24Z).
  const [idTouched, setIdTouched] = useState(false);
  const [idCheck, setIdCheck] = useState<{ ok: boolean; error: string | null; max_len: number }>({ ok: false, error: null, max_len: 24 });
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState<string | null>(null);
  const [address, setAddress] = useState("");
  const [added, setAdded] = useState<{ url: string; name: string }[]>([]);
  const [more, setMore] = useState(false);
  const [setupInvite, setSetupInvite] = useState<SetupInvite | null>(null);
  const [failedInvite, setFailedInvite] = useState<SetupInvite | null>(null);
  const [joinedInviteHub, setJoinedInviteHub] = useState<{ url: string; name: string } | null>(null);
  const [inviteHubInput, setInviteHubInput] = useState("");
  const [inviteOpenedMidStep, setInviteOpenedMidStep] = useState(false);
  const [inviteJoinState, setInviteJoinState] = useState<
    | null
    | { k: "retrying"; hubName: string }
    | { k: "error"; hubName: string; reason: string }
    | { k: "local-network"; hubName: string; state: LocalNetworkBlockedState }
  >(null);
  const [welcomeErr, setWelcomeErr] = useState<string | null>(null);
  const [idInviteNotice, setIdInviteNotice] = useState<{ kind: "ok" | "bad"; text: string } | null>(null);
  const [stepInviteNotice, setStepInviteNotice] = useState<{ kind: "ok" | "bad"; text: string } | null>(null);
  const [webOver, setWebOver] = useState(false);
  const dropRef = useRef<HTMLDivElement>(null);
  const creatingRef = useRef(false);
  const inviteRetryRef = useRef(false);
  const mountedRef = useRef(true);
  useEffect(() => {
    mountedRef.current = true;
    return () => { mountedRef.current = false; };
  }, []);
  /** The hubs suggested to someone who just made an identity (Hubchat Web, spec R6.2a): offered,
   *  never added unasked. Hubs the server lists show whatever their check finds; with none listed,
   *  only a hub that answers where the page is served from shows. */
  const [nearby, setNearby] = useState<Suggested[]>([]);
  const probed = async (address: string): Promise<Probe> => {
    const p = await api.probeHub(address).catch((e): Probe => ({ result: "invalid", error: errText(e) }));
    return p.result === "connected" ? { ...p, discovered: true } : p;
  };
  useEffect(() => {
    if (step !== "hub" || (flow !== "new" && flow !== "invite")) return;
    let live = true;
    void (async () => {
      const { listed, addresses } = await suggestedHubs();
      const seen = new Set<string>();
      for (const address of addresses) {
        const p = await probed(address);
        if (!live) return;
        if (p.result === "invalid" || seen.has(p.url)) continue;
        if (!listed && p.result !== "connected") continue;
        seen.add(p.url);
        setNearby((l) => [...l.filter((x) => x.address !== address), { address, p }]);
        // the page's own address: one hub is the answer
        if (!listed) return;
      }
    })();
    return () => { live = false; };
  }, [step, flow]);
  const recheck = (address: string) => {
    setNearby((l) => l.map((x) => (x.address === address ? { address, p: null } : x)));
    void probed(address).then((p) => setNearby((l) => l.map((x) => (x.address === address ? { address, p } : x))));
  };
  const [words, setWords] = useState<string[]>([]);
  const [restore, setRestore] = useState("");
  const [readingWords, setReadingWords] = useState(false);
  const recoveryInput = useRef<HTMLInputElement>(null);
  // Invalidate reads before any navigation/edit, including unmount. Never
  // retain the File or its name in state, storage, diagnostics or an API call.
  const recoveryRead = useRef(0);
  useEffect(() => () => { recoveryRead.current++; }, []);
  const [linkHub, setLinkHub] = useState<{ url: string; name: string; token?: string | null; invite?: string | null } | null>(null);
  // what the other device shows when it asks to approve: this device's own name
  const devName = snap.state?.device_name || defaultDeviceName(platform, web, os);
  const [keyFile, setKeyFile] = useState<string | null>(null);
  const [pass, setPass] = useState("");
  const [join, setJoin] = useState<Join | null>(null);
  const [joinProbe, setJoinProbe] = useState<Probe | null>(null);
  const [joinTok, setJoinTok] = useState("");
  const [joinTokErr, setJoinTokErr] = useState<string | null>(null);
  const [joinLn, setJoinLn] = useState<LocalNetworkBlockedState | null>(null);
  const [joinAttempt, setJoinAttempt] = useState(0);
  const joinPromptRef = useRef(true);
  const [code, setCode] = useState("");
  const otherDev = "your other device";
  const replaceFound = snap.state?.key_lost?.found ?? null;
  const replaceOwner = snap.state?.key_lost?.address ?? "your identity";
  const [replaceRun, setReplaceRun] = useState<(() => void) | null>(null);
  const confirmReplace = (run: () => void) => {
    if (replaceFound) setReplaceRun(() => run);
    else run();
  };
  const handleMismatchRefusal = (msg: string): boolean => {
    if (isMismatchRefusal(msg, replaceFound) && onMismatchRefused) {
      onMismatchRefused(msg);
      void refreshState();
      return true;
    }
    return false;
  };
  const replaceDialog = replaceRun && replaceFound ? (
    <Confirm
      title={`Restore ${replaceOwner}?`}
      okLabel={`Restore ${replaceOwner}`}
      danger
      busy={busy}
      onOk={() => { const fn = replaceRun; setReplaceRun(null); fn(); }}
      onCancel={() => setReplaceRun(null)}
    >
      <p>This replaces <b className="mono inl">{replaceFound}</b> in this session's key store with <b className="mono inl">{replaceOwner}</b>.</p>
    </Confirm>
  ) : null;

  const finish = async () => { setOnboarding(false); await refreshAll(); };
  useEffect(() => {
    let live = true;
    api.checkId(id).then((r) => { if (live) setIdCheck(r); }, () => {});
    return () => { live = false; };
  }, [id]);
  useEffect(() => {
    if (step !== "key" || words.length) return;
    api.recoveryWords().then(setWords, (e) => setErr(errText(e)));
  }, [step, words.length]);

  const go = (s: Step) => {
    if (step === "restore" && s !== "restore") {
      recoveryRead.current++; setRestore(""); setReadingWords(false);
    }
    if (s === "welcome") {
      clearHeldInviteFile();
      setSetupInvite(null);
      setFailedInvite(null);
      setJoinedInviteHub(null);
      setInviteJoinState(null);
      setInviteOpenedMidStep(false);
      setInviteHubInput("");
      setIdInviteNotice(null);
      setStepInviteNotice(null);
    }
    if (s !== "id") setIdInviteNotice(null);
    if (s === "welcome" || s === "invite" || s === "inviteaddr" || s === "hub" || s === "key") {
      setStepInviteNotice(null);
    }
    setErr(null); setBusy(false); setStep(s);
  };
  const pick = (f: Flow, s: Step) => { setWelcomeErr(null); setFlow(f); go(s); };
  const toWelcome = () => (home ? home() : go("welcome"));
  /** Combined hubs added in this session or via InviteFileModal (fixes disabled Continue when joining on "This is you"). */
  const stateHubs = snap.state?.hubs ?? [];
  const hubItems = [...added];
  for (const h of stateHubs) {
    if (!hubItems.some((a) => a.url === h.url)) {
      hubItems.push({ url: h.url, name: h.name || h.url });
    }
  }
  const hasInnerHubAdder = (step === "hub" && (!hubItems.length || more))
    || step === "linkhub"
    || step === "joinhub"
    || (step === "typecode" && !/^hubchat:\/\//i.test(code.trim()) && !linkHub);

  // Release any invite file kept for "Add your hub" as soon as the user reaches that step with an identity.
  useEffect(() => {
    if (step === "hub" && snap.state?.me && !isMismatchState(snap.state)) {
      releaseHeldInviteFile();
    }
  }, [step, snap.state?.me, snap.state?.key_lost]);

  const receiveInviteFile = (req: OnboardingInviteReq) => {
    if (hasActiveSetup()) {
      openInviteFileDialog(req);
      return;
    }
    const st = getSnap().state;
    // Once an account already exists (e.g. "This is you", "Add your hub", "Save your recovery words"),
    // open the normal InviteFileModal directly without losing setup state.
    if (st?.me) {
      openInviteFileDialog(req);
      return;
    }
    const fail = (msg: string) => {
      if (creatingRef.current || busy) {
        toast(msg);
        return;
      }
      if (step === "welcome") {
        setWelcomeErr(msg);
      } else if (step === "invite" || step === "inviteaddr") {
        setErr(msg);
      } else if (step === "id") {
        setIdInviteNotice({ kind: "bad", text: msg });
      } else {
        setStepInviteNotice({ kind: "bad", text: msg });
      }
    };
    if (req.error) {
      fail(safeInviteError(req.error));
      return;
    }
    const checked = validateInviteForSetup(req.raw ?? "", web);
    if (!checked.ok) {
      fail(checked.error);
      return;
    }
    const { parsed, expiry } = checked;
    const fixedHub = req.fixedHub?.trim() || null;
    const cleanName = req.name ? stripControls(req.name, 80) : null;
    const hubLabel = parsed.hubName || fixedHub || parsed.hubs[0] || cleanName || "this invite";

    // Never replace or corrupt an in-flight account creation / restore: keep the invite for next.
    if (creatingRef.current || busy) {
      holdInviteFileForLater({ raw: parsed.raw, name: cleanName, fixedHub });
      toast(`Invite file for ${hubLabel} saved — Hubchat will offer it next.`);
      return;
    }

    // Never offer to make a new account while recovering a lost key or store mismatch.
    if (st?.key_lost) {
      holdInviteFileForLater({ raw: parsed.raw, name: cleanName, fixedHub });
      setStepInviteNotice({ kind: "ok", text: `Invite file for ${hubLabel} saved — Hubchat will offer to join once your identity is ready.` });
      return;
    }

    closeGuide();

    // First screen or already in the invite preview/address steps: enter/update the invite setup flow directly.
    if (step === "welcome" || step === "inviteaddr" || step === "invite") {
      clearHeldInviteFile();
      setWelcomeErr(null);
      setFailedInvite(null);
      setJoinedInviteHub(null);
      setInviteJoinState(null);
      setInviteOpenedMidStep(false);
      setSetupInvite({ parsed, expiry, name: cleanName, targetHub: fixedHub });
      setInviteHubInput(fixedHub ?? "");
      setFlow("invite");
      go(parsed.hubs.length === 0 && !fixedHub ? "inviteaddr" : "invite");
      return;
    }

    // User is already typing their name/id: preserve what they typed and either offer the invite right here
    // or (for an address-less invite) hold it for "Add your hub" and say so.
    if (step === "id") {
      if (parsed.hubs.length > 0 || fixedHub) {
        clearHeldInviteFile();
        setFailedInvite(null);
        setJoinedInviteHub(null);
        setInviteJoinState(null);
        setIdInviteNotice(null);
        setSetupInvite({ parsed, expiry, name: cleanName, targetHub: fixedHub });
        setInviteOpenedMidStep(true);
        setFlow("invite");
      } else {
        holdInviteFileForLater({ raw: parsed.raw, name: cleanName, fixedHub: null });
        setIdInviteNotice({
          kind: "ok",
          text: `Invite file${cleanName ? ` (${cleanName})` : ""} saved — you'll enter its hub address on Add your hub.`,
        });
      }
      return;
    }

    // User is in another setup step (e.g. typing recovery words, passphrase or link code):
    // never discard what they typed; hold the invite for "Add your hub" or once their identity is ready.
    holdInviteFileForLater({ raw: parsed.raw, name: cleanName, fixedHub });
    setStepInviteNotice({
      kind: "ok",
      text: `Invite file for ${hubLabel} saved — Hubchat will offer to join on Add your hub or once your identity is ready.`,
    });
  };

  const retryFailedInvite = async (opts?: { promptIfCanAsk?: boolean; skipLocalCheck?: boolean }) => {
    const inv = failedInvite;
    if (!inv || inviteRetryRef.current) return;
    inviteRetryRef.current = true;
    const hubs = inv.targetHub ? [inv.targetHub] : inv.parsed.hubs;
    const hubName = inv.parsed.hubName || hubs[0] || "this mail hub";
    setInviteJoinState({ k: "retrying", hubName });
    try {
      const outcome = await acceptInviteWithLocalNetwork({
        raw: inv.parsed.raw,
        targetHub: inv.targetHub,
        candidates: hubs,
        platform,
        web,
        promptIfCanAsk: opts?.promptIfCanAsk ?? true,
        skipLocalCheck: opts?.skipLocalCheck ?? false,
      });
      if (!mountedRef.current) return;
      if (outcome.ok) {
        await refreshState();
        await refreshDirectory().catch(() => {});
        if (!mountedRef.current) return;
        setAdded((l) => (l.some((x) => x.url === outcome.res.url) ? l : [...l, { url: outcome.res.url, name: outcome.res.hub_name }]));
        setJoinedInviteHub({ url: outcome.res.url, name: outcome.res.hub_name });
        setFailedInvite(null);
        setInviteJoinState(null);
        return;
      }
      if (outcome.kind === "local-network") {
        setInviteJoinState({ k: "local-network", hubName, state: outcome.state });
        return;
      }
      setInviteJoinState({ k: "error", hubName, reason: outcome.error });
    } finally {
      inviteRetryRef.current = false;
    }
  };

  const allowRetryFailedInvite = async () => {
    const inv = failedInvite;
    if (!inv || inviteRetryRef.current) return;
    inviteRetryRef.current = true;
    const hubs = inv.targetHub ? [inv.targetHub] : inv.parsed.hubs;
    const hubName = inv.parsed.hubName || hubs[0] || "this mail hub";
    setInviteJoinState({ k: "retrying", hubName });
    const next = await allowLocalNetwork();
    inviteRetryRef.current = false;
    if (!mountedRef.current) return;
    if (!isLocalNetworkBlockedState(next)) {
      await retryFailedInvite({ skipLocalCheck: true });
    } else {
      setInviteJoinState({ k: "local-network", hubName, state: next });
    }
  };

  useOnResume(
    platform === "android" && !web && step === "hub" && !hubItems.length && inviteJoinState?.k === "local-network" && failedInvite !== null,
    () => {
      void api.localNetworkPermission().then((p) => {
        if (mountedRef.current && !inviteRetryRef.current && !isLocalNetworkBlockedState(p)) {
          void retryFailedInvite({ skipLocalCheck: true });
        }
      }, () => {});
    },
  );

  const importInviteFromPath = async (source: string) => {
    try {
      const raw = await api.readInviteFile(source);
      receiveInviteFile({ raw, name: baseName(source) });
    } catch (e) {
      receiveInviteFile({ error: safeInviteError(errText(e)) });
    }
  };

  const pickSetupInvite = async () => {
    setWelcomeErr(null);
    try {
      const source = await pickInviteFile(platform);
      if (!source) return;
      await importInviteFromPath(source);
    } catch (e) {
      setWelcomeErr(safeInviteError(errText(e)));
    }
  };

  useOnboardingInvite(!snap.state?.me && !snap.state?.key_lost, receiveInviteFile);

  const nativeOver = useFileDrop(dropRef, !web && platform === "desktop" && !hasInnerHubAdder, (paths) => {
    if (paths[0]) void importInviteFromPath(paths[0]);
  });

  const onWebDragOver = (e: DragEvent<HTMLDivElement>) => {
    if (!web || !isFileDragEvent(e.dataTransfer)) return;
    e.preventDefault();
    setWebOver(true);
  };
  const onWebDragLeave = (e: DragEvent<HTMLDivElement>) => {
    if (!web) return;
    if (!e.currentTarget.contains(e.relatedTarget as Node | null)) setWebOver(false);
  };
  const onWebDrop = async (e: DragEvent<HTMLDivElement>) => {
    if (!web || !isFileDragEvent(e.dataTransfer)) return;
    e.preventDefault();
    setWebOver(false);
    const file = e.dataTransfer?.files?.[0];
    if (!file) return;
    try {
      const { raw, name: fname } = await readDroppedInviteFile(file);
      receiveInviteFile({ raw, name: fname });
    } catch (err) {
      receiveInviteFile({ error: safeInviteError(errText(err)) });
    }
  };

  const dropProps: DropProps = {
    dropRef,
    dropActive: nativeOver || webOver,
    onDragOver: onWebDragOver,
    onDragLeave: onWebDragLeave,
    onDrop: (e) => void onWebDrop(e),
    notice: step !== "welcome" && step !== "id" ? stepInviteNotice : null,
  };
  /** An identity arrived (link, QR, key file): into the app if it brought hubs, else add some. */
  const arrived = async (a: string) => {
    setAddress(a);
    await refreshAll();
    if (getSnap().state?.hubs.length) { toast("Welcome back"); await finish(); }
    else go("hub");
  };

  /** Join the other device's code through `hub` (checked next, on the name step). */
  const joinWith = (c: string, hub: string | null, f: Flow, hubs: string[] = [], hubName: string | null = null) => {
    setJoinLn(null); joinPromptRef.current = true;
    setJoin({ code: c, hub, hubs, hubName }); setJoinProbe(null); setFlow(f); go("joinname");
  };
  // a phone camera opened a hubchat:// link: a signed-in device's QR (role
  // give) is joined straight away; a waiting device's (role take) can't be
  // served from here, this device has no identity to give
  usePendingLink((input) => {
    if (isSetupLink(input)) { startSetup(input); return; }
    if (getSnap().state?.me) return;
    if (chatLinkTarget(input) !== null) { toast("Set up Hubchat first, then open the chat link again."); return; }
    api.parseLink(input).then((p) => { if (p.role === "take") { setFlow("join"); go("needgive"); } else joinWith(p.code, p.hub, "join", p.hubs, p.hub_name); }, (e) => toast(errText(e)));
  });
  // the name step checks that this device reaches the code's hub; if not, ask for an address that works
  useEffect(() => {
    if (step !== "joinname" || !join || joinLn || join.needsToken) return;
    if (join.ok) { go("join"); return; }
    if (!join.hub) { go("joinhub"); return; }
    let live = true;
    const promptIfCanAsk = joinPromptRef.current;
    joinPromptRef.current = true;
    const candidates = join.hubs && join.hubs.length > 0 ? join.hubs : [join.hub];
    const runProbe = () =>
      (join.hubs && join.hubs.length > 0 ? api.probeLinkHubs(join.hubs, join.hubName ?? null) : api.probeHub(join.hub!));
    const applyConnected = (p: Extract<Probe, { result: "connected" }>) => {
      if (p.secure && !p.token?.valid) {
        setJoinTok(""); setJoinTokErr(null);
        setJoin((j) => (j ? { ...j, needsToken: { url: p.url, name: p.name } } : j));
      } else {
        setJoin((j) => (j ? { ...j, ok: { url: p.url, name: p.name }, needsToken: undefined } : j));
      }
    };
    void (async () => {
      if (platform === "android" && !web) {
        const flags = await Promise.all(candidates.map((c) => api.isLocalNetworkTarget(c).catch(() => false)));
        if (!live) return;
        const anyLocal = flags.some(Boolean);
        const allLocal = anyLocal && flags.every(Boolean);
        const vpn = anyLocal ? await isVpnActive() : false;
        if (!live) return;
        // Android 17 exempts TRANSPORT_VPN traffic: only short-circuit before probing
        // when no VPN is active, so VPN-routed RFC1918 hubs still probe normally.
        if (allLocal && !vpn) {
          const ln = await resolveLocalNetworkPermission(promptIfCanAsk);
          if (!live) return;
          if (ln !== "ok") {
            setJoinLn(ln);
            return;
          }
        }
        const p = await runProbe();
        if (!live) return;
        if (p.result === "connected") {
          applyConnected(p);
          return;
        }
        if (anyLocal && (!allLocal || vpn)) {
          const before = await refreshLocalNetworkPermission();
          if (!live) return;
          if (isLocalNetworkBlockedState(before)) {
            const after = await resolveLocalNetworkPermission(promptIfCanAsk);
            if (!live) return;
            if (after === "ok") {
              const p2 = await runProbe();
              if (!live) return;
              if (p2.result === "connected") {
                applyConnected(p2);
                return;
              }
              setJoinProbe(p2);
              go("joinhub");
              return;
            }
            setJoinLn(after);
            return;
          }
        }
        setJoinProbe(p);
        go("joinhub");
        return;
      }
      // the link may name its hub several ways (a PC's localhost hub: its Tailscale name and addresses)
      const p = await runProbe();
      if (!live) return;
      if (p.result === "connected") applyConnected(p);
      else { setJoinProbe(p); go("joinhub"); }
    })().catch((e) => {
      if (live) { setJoinProbe({ result: "invalid", error: errText(e) }); go("joinhub"); }
    });
    return () => { live = false; };
  }, [step, join, joinLn, joinAttempt, platform, web]);

  useOnResume(platform === "android" && !web && step === "joinname" && joinLn !== null, () => {
    void api.localNetworkPermission().then((p) => {
      if (!isLocalNetworkBlockedState(p)) {
        joinPromptRef.current = false;
        setJoinLn(null);
        setJoinAttempt((a) => a + 1);
      }
    }, () => {});
  });

  /** Scan the other device's link QR (a key QR restores straight away, as before). */
  const scanLink = async () => {
    setBusy(true); setErr(null);
    try {
      const t = (await scanQr(MOCK_LINK_QR))?.trim();
      if (!t) { setBusy(false); return; }
      if (/^hubchat-key/i.test(t)) {
        setBusy(false);
        confirmReplace(() => {
          setBusy(true); setErr(null); setFlow("qr");
          void api.restoreQr(t).then(arrived, (e) => {
            const msg = errText(e);
            if (!handleMismatchRefusal(msg)) setErr(msg);
            setBusy(false);
          });
        });
        return;
      }
      if (chatLinkTarget(t) !== null) {
        setErr("That's someone's chat QR code, not a link code. On your other device, click the QR button at the bottom of Hubchat's chat list, then scan the code it shows.");
        setBusy(false); return;
      }
      if (!/^(hubchat:\/\/|hubchat-link:)/i.test(t)) {
        setErr("That QR code isn't from Hubchat. On your other device, click the QR button at the bottom of Hubchat's chat list, then scan the code it shows.");
        setBusy(false); return;
      }
      const p = await api.parseLink(t);
      if (p.role === "take") { go("needgive"); return; }
      joinWith(p.code, p.hub, "join", p.hubs, p.hub_name);
    } catch (e) { setErr(errText(e)); setBusy(false); }
  };
  const startScan = () => { pick("join", "scan"); void scanLink(); };
  // Scan setup code's name step: "Link this phone instead" (gap 4)
  useLinkInstead(() => pick("words", "method"));
  // the label the operator gave this Hubchat Web server (HUBCHAT_WEB_NAME); the apps come from no server
  const [served, setServed] = useState("");
  useEffect(() => { void serverName().then(setServed); }, []);

  if (step === "welcome") {
    return (
      <Frame step={step} flow={flow} actions={[]} drop={dropProps}>
        <Logo size={64} />
        <h1>Hubchat</h1>
        {served ? <p className="lead web-served">{served}</p> : null}
        <p className="lead" style={{ marginBottom: 0 }}>Chat with your agents, and people, over your own Orgtree mail hub.</p>
        <div className="ob-feats">
          <Feat ic="key" t="Your key is your identity" s={(web ? "Made in this browser" : "Made on your " + device) + "; your address comes from it. No account, and nobody issues it."} />
          <Feat ic="dns" t="Your hub, your network" s="Messages travel through a hub you choose. Nothing goes to a cloud." />
          <Feat ic="bot" t="Agents are first-class" s="Talk to Orgtree orgs and AI agent sessions, such as Claude Code or Codex, the way you talk to people." />
        </div>
        <div className="fork" style={pad(platform)}>
          {platform === "android" && !web ? <Opt cls="fork-opt primary" ic="qr" t="Scan setup code" s="From Orgtree on your other device" onClick={() => void scanSetup()} /> : null}
          <Opt cls={"fork-opt" + (platform === "android" && !web ? "" : " primary")} ic="add" t="Create a new identity" s="Choose an id. Hubchat makes your key and your address." onClick={() => pick("new", "id")} />
          <Opt cls="fork-opt" ic="file" t="I have an invite file" s={<>Someone sent you a <span className="mono">.mailhub-invite</span> file. Hubchat joins their mail hub for you.</>} onClick={() => void pickSetupInvite()} />
          <Opt cls="fork-opt" ic="sync" t="I already use Hubchat" s={"Bring your identity from another device, a key file or your recovery words."} onClick={() => pick("words", "method")} />
        </div>
        {welcomeErr ? (
          <div className="probe-card bad ob-invite-err" role="alert">
            <Icon name="error" />
            <div><b>Couldn't open invite file</b><bdi>{welcomeErr}</bdi></div>
          </div>
        ) : null}
        {platform === "android" && !web ? <NoCode /> : null}
      </Frame>
    );
  }

  if (step === "inviteaddr" && setupInvite) {
    const continueAddr = () => {
      const trimmed = inviteHubInput.trim();
      if (!trimmed) {
        setErr("Enter the mail hub address first.");
        return;
      }
      if (web && !isWebReachableHubUrl(trimmed)) {
        setErr("Hubchat Web can only reach a hub over HTTPS (https://…).");
        return;
      }
      setErr(null);
      setSetupInvite((cur) => (cur ? { ...cur, targetHub: trimmed } : cur));
      go("invite");
    };
    return (
      <Frame step={step} flow={flow} back={toWelcome} drop={dropProps}
        actions={[{ label: "Continue", primary: true, disabled: !inviteHubInput.trim(), onClick: continueAddr }]}>
        <h2>Enter hub address</h2>
        <p className="lead">
          This invite file{setupInvite.name ? <> (<span className="mono">{setupInvite.name}</span>)</> : null} doesn't include a hub address.
          Enter the hub address to connect to first.
        </p>
        {setupInvite.parsed.label ? <div className="help" style={{ marginBottom: 8, ...pad(platform) }}>Invite label: <b>{setupInvite.parsed.label}</b></div> : null}
        {setupInvite.expiry ? (
          <div className="help" style={{ marginBottom: 8, ...pad(platform) }}>
            Expires: {setupInvite.expiry.text}
          </div>
        ) : null}
        <div className="field">
          <label htmlFor="ob-invite-hub">Hub address</label>
          <label className={"input" + (err ? " bad" : "")}>
            <Icon name="dns" />
            <input
              id="ob-invite-hub"
              value={inviteHubInput}
              autoFocus
              placeholder={web ? "https://mailhub.example.com" : "hub.office.lan or https://mailhub.example.com"}
              autoComplete="off"
              spellCheck={false}
              autoCapitalize="off"
              inputMode="url"
              onChange={(e) => { setInviteHubInput(e.target.value); setErr(null); }}
              onKeyDown={(e) => { if (e.key === "Enter") { e.preventDefault(); continueAddr(); } }}
            />
          </label>
          <div className="help">
            {web
              ? "Hubchat Web reaches a hub only over HTTPS."
              : "You can try this invite against any hub; a wrong hub refuses it without spending it."}
          </div>
        </div>
        {err ? <div className="probe-card bad" role="alert"><Icon name="error" /><div><bdi>{err}</bdi></div></div> : null}
      </Frame>
    );
  }

  if (step === "invite" && setupInvite) {
    const displayHubs = setupInvite.targetHub ? [setupInvite.targetHub] : setupInvite.parsed.hubs;
    const hubTitle = setupInvite.parsed.hubName || displayHubs[0] || "Mail hub";
    const backFromPreview = () => {
      if (setupInvite.parsed.hubs.length === 0) go("inviteaddr");
      else toWelcome();
    };
    return (
      <Frame step={step} flow={flow} back={backFromPreview} drop={dropProps}
        actions={[{ label: "Continue", primary: true, onClick: () => go("id") }]}>
        <h2>Join mail hub</h2>
        <p className="lead">Check who this invite is from. Hubchat joins this hub after you've chosen your name.</p>
        <InvitePreviewCard
          hubName={hubTitle}
          hubs={displayHubs}
          label={setupInvite.parsed.label}
          expiry={setupInvite.expiry}
        />
        <NoteCard icon="privacy">
          <b>The hub can read your messages.</b> The hub's operator can read messages that pass through it; everyone on a hub is listed in its directory. Only use hubs run by people you trust.{SHOW_HUB_VERIFICATION && " Participating operators may see which hubs accepted a message, including their UUIDs, public names and acceptance times. Your private labels and saved addresses stay on your device."}
        </NoteCard>
        {err ? <div className="probe-card bad" role="alert"><Icon name="error" /><div><bdi>{err}</bdi></div></div> : null}
      </Frame>
    );
  }

  if (step === "id") {
    const showErr = id && !idCheck.ok ? idCheck.error : null;
    const inv = setupInvite;
    const invHubs = inv ? (inv.targetHub ? [inv.targetHub] : inv.parsed.hubs) : [];
    const invTitle = inv ? (inv.parsed.hubName || invHubs[0] || "this mail hub") : "";
    const bringExistingInstead = () => {
      if (!inv || busy) return;
      holdInviteFileForLater({ raw: inv.parsed.raw, name: inv.name, fixedHub: inv.targetHub });
      setSetupInvite(null);
      setInviteOpenedMidStep(false);
      setStepInviteNotice({
        kind: "ok",
        text: `Invite file for ${invTitle} saved — Hubchat will offer to join on Add your hub or once your identity is ready.`,
      });
      setFlow("words");
      go("method");
    };
    const removeMidStepInvite = () => {
      setSetupInvite(null);
      setInviteOpenedMidStep(false);
      setIdInviteNotice(null);
      setFlow("new");
    };
    const create = async () => {
      if (creatingRef.current) return;
      creatingRef.current = true;
      setBusy(true); setErr(null);
      try {
        let a: string;
        try {
          a = await api.createIdentity(id, name.trim());
          setAddress(a);
          await refreshState();
        } catch (e) {
          setErr(errText(e));
          return;
        }
        if (!inv) {
          go("addr");
          return;
        }
        const outcome = await acceptInviteWithLocalNetwork({
          raw: inv.parsed.raw,
          targetHub: inv.targetHub,
          candidates: invHubs,
          platform,
          web,
          promptIfCanAsk: true,
        });
        if (!mountedRef.current) return;
        if (outcome.ok) {
          await refreshState();
          await refreshDirectory().catch(() => {});
          if (!mountedRef.current) return;
          setAdded((l) => (l.some((x) => x.url === outcome.res.url) ? l : [...l, { url: outcome.res.url, name: outcome.res.hub_name }]));
          setJoinedInviteHub({ url: outcome.res.url, name: outcome.res.hub_name });
          setSetupInvite(null);
          setFailedInvite(null);
          setInviteJoinState(null);
          setInviteOpenedMidStep(false);
          go("hub");
          return;
        }
        await refreshState();
        if (!mountedRef.current) return;
        setSetupInvite(null);
        setInviteOpenedMidStep(false);
        setFailedInvite(inv);
        setJoinedInviteHub(null);
        setInviteJoinState(
          outcome.kind === "local-network"
            ? { k: "local-network", hubName: invTitle, state: outcome.state }
            : { k: "error", hubName: invTitle, reason: outcome.error },
        );
        go("hub");
      } finally {
        creatingRef.current = false;
        if (mountedRef.current) setBusy(false);
      }
    };
    const backFromId = inv
      ? (inviteOpenedMidStep ? toWelcome : () => go("invite"))
      : toWelcome;
    return (
      <Frame step={step} flow={flow} back={busy ? undefined : backFromId} drop={dropProps}
        actions={[{ label: busy ? (inv ? "Creating & joining…" : "Creating…") : "Continue", primary: true, disabled: !idCheck.ok || busy, onClick: create }]}>
        <h2>Who are you?</h2>
        <p className="lead">
          {inv
            ? <>This creates a new Hubchat identity on this {device}, then joins <b><bdi>{invTitle}</bdi></b>. People and agents reach you by your address. Your id becomes part of it and can't change later; your display name can.</>
            : "People and agents reach you by your address. Your id becomes part of it and can't change later; your display name can."}
        </p>
        {inv ? (
          <div className="ob-invite-mid">
            <InvitePreviewCard
              hubName={invTitle}
              hubs={invHubs}
              label={inv.parsed.label}
              expiry={inv.expiry}
            />
            {inviteOpenedMidStep ? (
              <>
                <div className="ob-invite-mid-foot">
                  <button type="button" className="link" disabled={busy} onClick={removeMidStepInvite}>Don't join this hub</button>
                </div>
                <NoteCard icon="privacy">
                  <b>The hub can read your messages.</b> The hub's operator can read messages that pass through it; everyone on a hub is listed in its directory. Only use hubs run by people you trust.{SHOW_HUB_VERIFICATION && " Participating operators may see which hubs accepted a message, including their UUIDs, public names and acceptance times. Your private labels and saved addresses stay on your device."}
                </NoteCard>
              </>
            ) : null}
          </div>
        ) : null}
        {idInviteNotice ? (
          <div className={"probe-card " + idInviteNotice.kind} role={idInviteNotice.kind === "bad" ? "alert" : "status"}>
            <Icon name={idInviteNotice.kind === "bad" ? "error" : "check_circle"} />
            <div><bdi>{idInviteNotice.text}</bdi></div>
          </div>
        ) : null}
        <div className="field">
          <label htmlFor="ob-name">Display name</label>
          <label className="input"><input id="ob-name" value={name} autoFocus placeholder="e.g. Alex Rivera" maxLength={48} autoComplete="off"
            onChange={(e) => { setName(e.target.value); if (!idTouched) setId(idFromName(e.target.value, idCheck.max_len)); }}
            onKeyDown={(e) => { if (e.key === "Enter" && idCheck.ok && !busy) void create(); }} /></label>
          <div className="help">How you appear to others. You can change it later.</div>
        </div>
        <div className="field">
          <label htmlFor="ob-id">Your id</label>
          <label className={"input" + (showErr ? " bad" : "")}>
            <input id="ob-id" value={id} placeholder="e.g. alex-rivera" maxLength={idCheck.max_len} autoComplete="off" autoCapitalize="off" spellCheck={false}
              onChange={(e) => { setIdTouched(true); setId(e.target.value.toLowerCase().replace(/\s+/g, "-")); }}
              onKeyDown={(e) => { if (e.key === "Enter" && idCheck.ok && !busy) void create(); }} />
          </label>
          <div className={"help" + (showErr ? " bad" : "")}>{showErr || (idTouched ? "" : "Made from your display name until you edit it. ") + "Lowercase letters, numbers, “.”, “_” and “-”, up to " + idCheck.max_len + " characters."}</div>
        </div>
        <div className="addrprev">
          {platform === "desktop" ? <Icon name="at" /> : null}
          <span>Your address will be</span>
          <span className="mono">@net:{idCheck.ok ? id : <span className="faint">your-id</span>}.<span className="tg pend">······</span></span>
        </div>
        <div className="help" style={{ marginTop: 8, ...pad(platform) }}>The 6-character tag comes from the key Hubchat makes next. It keeps your address unique: two people can both be “{idCheck.ok ? id : "alex"}”.</div>
        {inv ? (
          <p className="setup-instead">
            <button type="button" className="link" disabled={busy} onClick={bringExistingInstead}>
              Already use Hubchat on another device? Bring your existing identity instead.
            </button>
          </p>
        ) : null}
        {err ? <div className="help bad" style={{ marginTop: 8, ...pad(platform) }}>{err}</div> : null}
      </Frame>
    );
  }

  if (step === "addr") {
    const [h, t] = splitAddr(address);
    return (
      <Frame step={step} flow={flow} drop={dropProps} actions={[{ label: "Continue", primary: true, onClick: () => go("hub") }]}>
        <h2>This is you</h2>
        <p className="lead">Hubchat made your key on this {device}. Your address is your id plus a tag taken from the key.</p>
        <div className="addr-hero">
          <div className="ah">@net:{h}<span className="tg acc">{t}</span></div>
          <div className="ah-parts"><span><b>{h.replace(/\.$/, "")}</b>your id</span><span><b className="acc">{t}</b>from your key</span></div>
        </div>
        <NoteCard icon="key"><b>Your key is your identity.</b> Whoever holds it is you, on every hub. Next: add a hub, then save your recovery words.</NoteCard>
      </Frame>
    );
  }

  if (step === "hub") {
    const isNewAccount = flow === "new" || flow === "invite";
    const next = () => (isNewAccount ? go("key") : void finish());
    const existing = stateHubs.map((h) => h.url);
    const myAddr = address || snap.state?.me?.address || "";
    const joinedHubName = flow === "invite" && joinedInviteHub
      ? (stateHubs.find((h) => h.url === joinedInviteHub.url)?.name || joinedInviteHub.name)
      : null;
    return (
      <Frame step={step} flow={flow} drop={dropProps}
        actions={[{ label: "Continue", primary: true, disabled: !hubItems.length, onClick: next }, ...(hubItems.length ? [] : [{ label: "Skip for now", onClick: next }])]}>
        <h2>{joinedHubName ? <>You've joined <bdi>{joinedHubName}</bdi></> : isNewAccount ? "Add your hub" : "Add your hubs"}</h2>
        <p className="lead">
          {flow === "words"
            ? <>Your words brought back <ObAddr a={myAddr} />. Hubs don't travel in the words: add the ones you use, and Hubchat signs in to each with your key.</>
            : flow === "link" || flow === "join" || flow === "type"
              // the review may have left every hub out
              ? <>{VIA[flow]} brought back <ObAddr a={myAddr} /> without a hub. Add the ones you use, and Hubchat signs in to each with your key.</>
              : flow === "invite"
                ? (hubItems.length
                  ? "Add another hub if you use one, or continue to save your recovery words."
                  : inviteJoinState?.k === "local-network"
                    ? "Your new identity is ready, but Hubchat needs local network access to join this hub. Allow access below, add another hub, or skip for now."
                    : "Your new identity is ready, but Hubchat couldn't join the hub from your invite file. Try again below, add another hub, or skip for now.")
                : flow !== "new"
                  ? <>{VIA[flow]} brought back <ObAddr a={myAddr} />, but no hubs came with it. Add the ones you use, and Hubchat signs in to each with your key.</>
                  : "Hubchat talks through an Orgtree mail hub on your network. Ask whoever runs it for the address."}
        </p>
        {flow === "invite" && myAddr ? (
          <div className="addrprev ob-myaddr">
            <div className="ob-myaddr-text">
              <span>Your address</span>
              <ObAddr a={myAddr} />
            </div>
            <button type="button" className="btn sm" onClick={() => void copyText("@net:" + myAddr, "Address copied")}>
              <Icon name="copy" />Copy address
            </button>
          </div>
        ) : null}
        {!hubItems.length && inviteJoinState?.k === "retrying" ? (
          <div className="probe-card busy">
            <span className="spin" />
            <div>Joining <bdi>{inviteJoinState.hubName}</bdi>…</div>
          </div>
        ) : null}
        {!hubItems.length && inviteJoinState?.k === "local-network" && failedInvite ? (
          <LocalNetworkCard
            state={inviteJoinState.state}
            onAllow={() => void allowRetryFailedInvite()}
            onOpenSettings={() => void openLocalNetworkSettings()}
            onRetry={() => void retryFailedInvite({ promptIfCanAsk: false })}
          />
        ) : null}
        {!hubItems.length && inviteJoinState?.k === "error" ? (
          <div className="probe-card bad" role="alert">
            <Icon name="error" />
            <div>
              <b>Couldn't join <bdi>{inviteJoinState.hubName}</bdi></b>
              <bdi>{inviteJoinState.reason}</bdi>
              {failedInvite ? (
                <div className="acts">
                  <button type="button" className="btn" onClick={() => void retryFailedInvite({ promptIfCanAsk: true })}>
                    <Icon name="refresh" />Try again
                  </button>
                </div>
              ) : null}
            </div>
          </div>
        ) : null}
        {hubItems.length ? (
          <div className="hublist-ob">
            {hubItems.map((a) => {
              const st = stateHubs.find((h) => h.url === a.url);
              return <div className="hl" key={a.url}><Icon name="check_circle" /><span><b>{st?.name || a.name}</b> <span className="mono">{a.url}</span></span>
                <span className="dim" style={{ marginLeft: "auto", fontSize: 12 }}>{st?.state === "connected" ? "connected" : st?.state === "connecting" ? "connecting…" : "will keep trying"}</span></div>;
            })}
          </div>
        ) : null}
        {!hubItems.length || more
          ? <HubAdder existing={existing} autoFocus found={nearby} onRecheck={recheck}
              // other suggested hubs stay in view after one is added
              onAdded={(url, n) => { setFailedInvite(null); setInviteJoinState(null); setAdded((l) => (l.some((x) => x.url === url) ? l : [...l, { url, name: n }])); setMore(nearby.some((x) => x.p?.result !== "invalid" && x.p?.url !== url && !existing.includes(x.p?.url ?? ""))); }} onCancel={hubItems.length ? () => setMore(false) : undefined} />
          : <>
              <div style={{ margin: "-4px 0 14px", ...pad(platform) }}><button className="link" onClick={() => setMore(true)}>+ Add another hub</button></div>
              <NoteCard icon="privacy"><b>The hub can read your messages.</b> The hub's operator can read messages that pass through it; everyone on a hub is listed in its directory.</NoteCard>
            </>}
      </Frame>
    );
  }

  if (step === "key") {
    const saved = async () => { try { await api.recoverySaved(); } catch (e) { setErr(errText(e)); return; } await finish(); };
    return (
      <Frame step={step} flow={flow} wide drop={dropProps} actions={[{ label: "I've saved them", primary: true, disabled: !words.length, onClick: saved }, ...(web ? [] : [{ label: "Later", onClick: () => void finish() }])]}>
        <h2>Save your recovery words</h2>
        <p className="lead">These 24 words hold your key and your id. If you lose every device, they bring back {address ? <ObAddr a={address} /> : "your address"} on a new one.</p>
        {words.length ? <ol className="words">{words.map((w, i) => <li key={i}>{w}</li>)}</ol> : <div className="probe-card busy"><span className="spin" /><div>Reading your words…</div></div>}
        <div className={"keyacts" + (platform === "android" ? " pad" : "")} style={{ marginTop: 10 }}>
          <button className="btn" disabled={!words.length} onClick={() => void copyWords(words)}><Icon name="copy" />Copy words</button>
          <button className="btn" disabled={!words.length} onClick={() => void downloadWords(platform, snap.state?.me?.id || "words")}><Icon name="download" />Download</button>
        </div>
        <NoteCard icon="warning" warn><b>Keep them private.</b> Anyone with these words can read your messages and send as you. Write them down, or keep them in a password manager.</NoteCard>
        {err ? <div className="help bad">{err}</div> : null}
      </Frame>
    );
  }

  if (step === "method") {
    if (platform === "android") {
      return (
        <Frame step={step} flow={flow} back={toWelcome} wide drop={dropProps} actions={[]}>
          <h2>Bring your identity to this {device}</h2>
          <p className="lead">Your identity is a key, and your address comes with it: there is no id to choose. The easiest way: your other device shows a QR code, this {device} scans it.</p>
          <div className="methods">
            <Opt cls="method primary" ic="qr" t="Scan the QR code from your other device" s={"This " + device + " joins through your hub; you approve it on the other device. Your key, hubs and profile arrive sealed."} onClick={startScan} />
          </div>
          <FooterHint />
          <div className="ob-alt"><button className="link" onClick={() => { setCode(""); pick("type", "typecode"); }}>Type the code instead</button></div>
          <div className="ob-sub">Other ways</div>
          <div className="methods">
            <Opt cls="method" ic="link" t={"Show a code on this " + device + " instead"} s={"This " + device + " shows a code and your other device approves it."} onClick={() => pick("link", "linkhub")} />
            <Opt cls="method" ic="file" t="Key file" s="Open a key file saved from Hubchat, with its passphrase." onClick={() => pick("file", "keyfile")} />
            <Opt cls="method" ic="key" t="Recovery words" s="Type the 24 words you saved when you made your identity." onClick={() => pick("words", "restore")} />
          </div>
        </Frame>
      );
    }
    return (
      <Frame step={step} flow={flow} back={toWelcome} wide drop={dropProps} actions={[]}>
        <h2>Bring your identity to this {device}</h2>
        <p className="lead">Your identity is a key, and your address comes with it: there is no id to choose. How should this {device} get it?</p>
        <div className="methods">
          <Opt cls="method" ic="link" t="Link through a hub" s={"This " + device + " shows a code and your other device approves it. Your key, hubs and profile arrive sealed with that code."} tag={<Tag acc>Recommended</Tag>} onClick={() => pick("link", "linkhub")} />
          <Opt cls="method" ic="dialpad" t="Type a code from your other device" s={"Your other device shows a code under Link a device › Show a QR code. Type it here, and approve this " + device + " there."} onClick={() => { setCode(""); pick("type", "typecode"); }} />
          <Opt cls="method" ic="qr" t="Scan a QR code" s="Your other device shows your key as a QR code. No network needed." tag={<Tag>Needs a camera</Tag>} onClick={() => pick("qr", "scan")} />
          <Opt cls="method" ic="file" t="Key file" s="Open a key file saved from Hubchat, with its passphrase." onClick={() => pick("file", "keyfile")} />
          <Opt cls="method" ic="key" t="Recovery words" s="Choose your saved recovery words file, or type your 24 words." onClick={() => pick("words", "restore")} />
        </div>
      </Frame>
    );
  }

  if (step === "linkhub") {
    return (
      <Frame step={step} flow={flow} back={() => go("method")} wide actions={[]}>
        <h2>Which hub does your other device use?</h2>
        <p className="lead">Linking travels through a hub, so this {device} needs to reach one that your other device uses. Nothing is added yet: the hubs you use come with your identity.</p>
        <HubAdder existing={[]} autoFocus onPick={(url, n, cred) => { setLinkHub({ url, name: n, token: cred?.token ?? null, invite: cred?.invite ?? null }); go("linkcode"); }} />
      </Frame>
    );
  }

  if (step === "linkcode" && linkHub) {
    return <><LinkWait step={step} flow={flow} hub={linkHub.url} hubName={linkHub.name} name={devName.trim()} token={linkHub.token} invite={linkHub.invite} confirmReplace={confirmReplace} onRefused={handleMismatchRefusal} onDone={(a) => void arrived(a)} onCancel={() => go("method")} />{replaceDialog}</>;
  }

  if (step === "typecode") {
    const isUrl = /^hubchat:\/\//i.test(code.trim());
    const ok = isUrl || code.replace(/[^A-Za-z0-9]/g, "").length === 16;
    const ready = ok && (!!linkHub || isUrl) && !busy;
    const typed = async () => {
      if (!ready) return;
      setBusy(true); setErr(null);
      try {
        const p = await api.parseLink(code);
        if (p.role === "take") { go("needgive"); return; }
        const hub = p.hub ?? linkHub?.url ?? null;
        setJoinLn(null); joinPromptRef.current = true;
        setJoin({ code: p.code, hub, hubs: p.hubs, hubName: p.hub_name, ok: linkHub && hub === linkHub.url ? linkHub : undefined }); setJoinProbe(null);
        go("joinname");
      } catch (e) { setErr(errText(e)); setBusy(false); }
    };
    return (
      <Frame step={step} flow={flow} back={() => go("method")} wide drop={dropProps}
        actions={[{ label: busy ? "Checking…" : "Continue", primary: true, disabled: !ready, onClick: () => void typed() }]}>
        <h2>Type the code from your other device</h2>
        <p className="lead">On {otherDev}: {platform === "android" ? "click the QR button at the bottom of Hubchat's chat list" : "Settings › Devices › Link a device › Show a QR code"}. Type the code it shows under the QR code, and the hub it names.</p>
        <div className="field">
          <label htmlFor="ob-code">Code</label>
          <label className={"input lc-code" + (err ? " bad" : "")} style={{ height: 50 }}>
            <input id="ob-code" value={code} placeholder="XXXX-XXXX-XXXX-XXXX" autoFocus autoComplete="off" autoCapitalize="characters" spellCheck={false}
              onChange={(e) => { setCode(formatCode(e.target.value)); setErr(null); }} onKeyDown={(e) => { if (e.key === "Enter") void typed(); }} />
          </label>
          {err ? <div className="help bad">{err}</div> : <div className="help">16 letters and digits. Capitals and dashes don't matter.</div>}
        </div>
        {isUrl ? null : linkHub ? (
          <div className="field">
            <label>Hub</label>
            <div className="hublist-ob" style={{ margin: 0 }}><div className="hl"><Icon name="check_circle" /><span><b>{linkHub.name}</b> <span className="mono">{linkHub.url}</span></span>
              <button className="link" style={{ marginLeft: "auto" }} onClick={() => setLinkHub(null)}>Change</button></div></div>
          </div>
        ) : <HubAdder existing={[]} onPick={(url, n, cred) => setLinkHub({ url, name: n, token: cred?.token ?? null, invite: cred?.invite ?? null })} />}
      </Frame>
    );
  }

  if (step === "joinname" && join) {
    // no name to type (user 00:16Z): this step only reaches the code's hub, then goes on
    const retryJoinProbe = () => {
      joinPromptRef.current = false;
      setJoinLn(null);
      setJoinAttempt((a) => a + 1);
    };
    const allowJoinProbe = () => {
      void allowLocalNetwork().then((next) => {
        if (!isLocalNetworkBlockedState(next)) retryJoinProbe();
        else setJoinLn(next);
      }, () => {});
    };
    if (join.needsToken) {
      const target = join.needsToken;
      const raw = joinTok.trim();
      const kind = classifyCredentialInput(raw);
      const submitTok = () => {
        if (kind === "empty") return;
        setJoin({
          ...join,
          needsToken: undefined,
          ok: {
            url: target.url,
            name: target.name,
            token: kind === "token" ? raw : null,
            invite: kind === "invite" ? raw : null,
          },
        });
      };
      return (
        <Frame step={step} flow={flow} back={() => { setJoin({ ...join, needsToken: undefined }); go(flow === "type" ? "typecode" : "method"); }}
          actions={[
            { label: "Continue", primary: true, disabled: kind === "empty", onClick: submitTok },
            { label: "Use another address", onClick: () => { setJoin({ ...join, needsToken: undefined }); go("joinhub"); } },
          ]}>
          <h2>Access token required</h2>
          <p className="lead"><b>{target.name}</b> (<span className="mono">{target.url}</span>) is a secure hub. Enter an access token or invite code to link through it.</p>
          <div className="field">
            <label htmlFor="ob-join-tok">Access token or invite code</label>
            <label className="input">
              <Icon name="key" />
              <input id="ob-join-tok" type="password" data-streamer-field="1" value={joinTok} autoFocus
                placeholder="mht1_… token, mhi1_… invite, or hubchat://hub link"
                autoComplete="off" spellCheck={false} autoCapitalize="off"
                onChange={(e) => {
                  const inv = parseHubInviteLink(e.target.value);
                  if (inv) {
                    setJoinTok(inv.invite);
                    setJoinTokErr(inv.url.toLowerCase() !== target.url.toLowerCase()
                      ? `That invite link is for ${inv.url}, not ${target.url}.` : null);
                  } else {
                    setJoinTok(e.target.value);
                    setJoinTokErr(null);
                  }
                }}
                onKeyDown={(e) => { if (e.key === "Enter") { e.preventDefault(); submitTok(); } }} />
            </label>
            <div className="help">Used only for linking until you confirm. Nothing is saved if you cancel.</div>
            {joinTokErr ? <div className="help bad">{joinTokErr}</div> : null}
          </div>
        </Frame>
      );
    }
    return (
      <Frame step={step} flow={flow} back={() => { setJoinLn(null); go(flow === "type" ? "typecode" : "method"); }} actions={[]}>
        <h2>Linking this {device}</h2>
        {joinLn ? (
          <>
            <p className="lead">The code goes through <span className="mono">{join.hub}</span> on your local network.</p>
            <LocalNetworkCard
              state={joinLn}
              onAllow={allowJoinProbe}
              onOpenSettings={() => void openLocalNetworkSettings()}
              onRetry={retryJoinProbe}
              extra={<button className="btn ghost" onClick={() => { setJoinLn(null); setJoinProbe({ result: "unreachable", url: join.hub!, error: "local network access is off" }); go("joinhub"); }}>Use another address</button>}
            />
          </>
        ) : (
          <div className="probe-card busy"><span className="spin" /><div>Reaching the hub at <span className="mono">{join.hub}</span>…</div></div>
        )}
      </Frame>
    );
  }

  if (step === "joinhub" && join) {
    const why = joinProbe && joinProbe.result !== "connected" ? joinProbe.error : null;
    return (
      <Frame step={step} flow={flow} back={() => go(flow === "type" ? "typecode" : "method")} wide actions={[]}>
        <h2>Which address reaches your hub?</h2>
        {join.hub
          ? <p className="lead">The code goes through <span className="mono">{join.hub}</span>, but this {device} can't reach that address{why ? <> ({why})</> : null}.</p>
          : <p className="lead">Enter the hub {otherDev} uses.</p>}
        {join.hub ? <NoteCard icon="dns">Your other device reached the hub at this address; enter the address this {device} can use (for example its Tailscale name).</NoteCard> : null}
        <HubAdder key={join.hub ?? ""} existing={[]} initial={join.hub ?? ""} autoFocus onPick={(url, n, cred) => { setJoin({ ...join, hub: url, needsToken: undefined, ok: { url, name: n, token: cred?.token ?? null, invite: cred?.invite ?? null } }); go("joinname"); }} />
      </Frame>
    );
  }

  if (step === "join" && join?.ok) {
    const other: Action | undefined = flow === "type"
      ? { label: "Type a new code", onClick: () => { setCode(""); go("typecode"); } }
      : platform === "android" ? { label: <><Icon name="camera" />Scan again</>, onClick: () => { go("scan"); void scanLink(); } } : undefined;
    return <><LinkWait step={step} flow={flow} hub={join.ok.url} hubName={join.ok.name} name={devName.trim()} code={join.code} aliases={join.hubs} token={join.ok.token} invite={join.ok.invite} other={other} confirmReplace={confirmReplace} onRefused={handleMismatchRefusal} onDone={(a) => void arrived(a)} onCancel={() => go("method")} />{replaceDialog}</>;
  }

  if (step === "scan") {
    // a browser scans in either layout: a laptop's camera reads a screen held up to it
    if (platform === "desktop" && !web) {
      return (
        <Frame step={step} flow={flow} back={() => go("method")} wide actions={[]}>
          <h2>This {device} can't scan a code</h2>
          <p className="lead">{isWin
            ? "Scanning your key needs a camera, and PCs rarely have one that can read a phone's screen. Use one of these instead:"
            : "Scanning your key needs a camera, and desktop devices rarely have one that can read a phone's screen. Use one of these instead:"}</p>
          <div className="methods">
            <Opt cls="method" ic="link" t="Link through a hub" s={"This " + device + " shows a code and your phone approves it."} tag={<Tag acc>Recommended</Tag>} onClick={() => pick("link", "linkhub")} />
            <Opt cls="method" ic="dialpad" t="Type a code from your other device" s="Your phone shows a code under Link a device › Show a QR code. Type it here." onClick={() => { setCode(""); pick("type", "typecode"); }} />
            <Opt cls="method" ic="file" t="Key file" s="Save a key file on your other device, then open it here." onClick={() => pick("file", "keyfile")} />
            <Opt cls="method" ic="key" t="Recovery words" s="Type the 24 words you saved." onClick={() => pick("words", "restore")} />
          </div>
        </Frame>
      );
    }
    return (
      <>
      <Frame step={step} flow={flow} back={() => go("method")} actions={[{ label: busy ? "Scanning…" : <><Icon name="camera" />Open the camera</>, primary: true, disabled: busy, onClick: () => void scanLink() }]}>
        <h2>Scan the QR code from your other device</h2>
        <p className="lead">On your other device, open Hubchat and click the QR button at the bottom of the chat list (or <b>Settings › Devices › Link a device</b>). Then scan the code it shows.</p>
        <FooterHint />
        {err ? <div className="probe-card bad"><Icon name="error" /><div><b>Couldn't use that code</b>{err}</div></div>
          : <div className="help" style={{ marginTop: 12, ...pad(platform) }}>A QR code of your key (<b>Link a device › My key as a QR code</b>) works here too, with no network.</div>}
        <div className="ob-alt"><button className="link" onClick={() => { setCode(""); pick("type", "typecode"); }}>Type the code instead</button></div>
      </Frame>
      {replaceDialog}
      </>
    );
  }

  if (step === "needgive") {
    const acts: Action[] = platform === "android"
      ? [{ label: busy ? "Scanning…" : <><Icon name="camera" />Scan the right QR code</>, primary: true, disabled: busy, onClick: () => { setFlow("join"); go("scan"); void scanLink(); } }]
      : [{ label: "Type its code instead", primary: true, onClick: () => { setCode(""); pick("type", "typecode"); } }];
    return (
      <Frame step={step} flow={flow} back={() => go("method")} wide actions={acts}>
        <h2>That device is waiting for an identity too</h2>
        <p className="lead">The code you {platform === "android" ? "scanned" : "entered"} comes from a device that is waiting to be given an identity, and this {device} has none to give yet.</p>
        <NoteCard icon="qr"><b>Scan the QR your signed-in device shows (Settings › Devices › Link a device).</b> {platform === "android" ? "On desktop, the QR button at the bottom of Hubchat's chat list shows it too." : `This ${device} can also type the code shown under that QR code.`}</NoteCard>
      </Frame>
    );
  }

  if (step === "keyfile") {
    const choose = async () => {
      setErr(null);
      try { const f = await pickKeyFile(); if (f) { setKeyFile(f); setPass(""); } } catch (e) { setErr(errText(e)); }
    };
    const unlock = async () => {
      if (!keyFile || !pass) return;
      setBusy(true); setErr(null);
      try { const a = await api.keyFileImport(keyFile, pass); await arrived(a); }
      catch (e) { const msg = errText(e); if (!handleMismatchRefusal(msg)) setErr(msg); setBusy(false); }
    };
    const startUnlock = () => { if (!keyFile || !pass || busy) return; confirmReplace(() => void unlock()); };
    return (
      <>
      <Frame step={step} flow={flow} back={() => go("method")} wide drop={dropProps} actions={keyFile ? [{ label: busy ? "Unlocking…" : <><Icon name="lock" />Unlock</>, primary: true, disabled: !pass || busy, onClick: startUnlock }] : []}>
        <h2>Open your key file</h2>
        <p className="lead">A key file saved from Hubchat holds your key, your id, your profile and your hubs, locked with the passphrase you chose.</p>
        {!keyFile
          ? <div className="kdrop"><Icon name="file" /><b>Choose your key file</b><span>Usually <span className="mono">hubchat-key.hubchat-key</span>, saved from <b>Settings › Devices › Link a device › Key file</b>.</span><button className="btn" onClick={choose}>Choose file…</button></div>
          : <>
              <div className="kfile"><Icon name="key" /><div className="t"><b>{baseName(keyFile)}</b><span>Locked with a passphrase</span></div><button className="link" onClick={choose}>Change</button></div>
              <div className="field">
                <label htmlFor="ob-pass">Passphrase</label>
                <label className={"input" + (err ? " bad" : "")}><Icon name="lock" />
                  <input id="ob-pass" type="password" value={pass} autoFocus placeholder="The passphrase you chose when saving it" autoComplete="off"
                    onChange={(e) => { setPass(e.target.value); setErr(null); }} onKeyDown={(e) => { if (e.key === "Enter") startUnlock(); }} />
                </label>
              </div>
            </>}
        {err ? <div className="probe-card bad"><Icon name="error" /><div><b>Couldn't open it</b>{err}</div></div> : null}
      </Frame>
      {replaceDialog}
      </>
    );
  }

  // restore (recovery words)
  const n = restore.toLowerCase().split(/[^a-z]+/).filter(Boolean).length;
  const readWordsFile = async (file: File | undefined) => {
    if (!file || busy) return; // Cancelling the picker preserves the input.
    const version = ++recoveryRead.current;
    setReadingWords(true); setRestore(""); setErr(null);
    try {
      if (file.size > RECOVERY_FILE_LIMIT) throw Error(RECOVERY_FILE_ERROR);
      const text = await file.text();
      if (version !== recoveryRead.current) return;
      setRestore(recoveryFileWords(text));
    } catch {
      if (version === recoveryRead.current) setErr(RECOVERY_FILE_ERROR);
    } finally {
      if (version === recoveryRead.current) setReadingWords(false);
    }
  };
  const doRestore = async () => {
    if (busy || readingWords) return;
    recoveryRead.current++;
    setBusy(true); setErr(null);
    // the words of the identity whose key this device lost: its hubs are still here
    try { const a = await api.restoreWords(restore); setRestore(""); await arrived(a); }
    catch (e) { const msg = errText(e); if (!handleMismatchRefusal(msg)) setErr(msg); }
    finally { setBusy(false); }
  };
  const startRestore = () => { if (!n || busy || readingWords) return; confirmReplace(() => void doRestore()); };
  return (
    <>
    <Frame step={step} flow={flow} back={busy ? undefined : () => go("method")} wide drop={dropProps} actions={[{ label: busy ? "Checking…" : "Continue", primary: true, disabled: !n || busy || readingWords, onClick: startRestore }]}>
      <h2>Recovery words</h2>
      <p className="lead">Your words carry your key and your id, so your address comes back exactly as it was.</p>
      <div className="field">
        <button className="btn" disabled={busy} onClick={() => recoveryInput.current?.click()}><Icon name="file" />Choose recovery words file</button>
        <input ref={recoveryInput} type="file" accept=".txt,text/plain" hidden disabled={busy} aria-label="Recovery words file"
          onChange={(e) => { const file = e.currentTarget.files?.[0]; e.currentTarget.value = ""; void readWordsFile(file); }} />
        <div className="help">Read only on this device. You can also type or paste your words below.</div>
      </div>
      <div className="field">
        <label htmlFor="ob-words">Your 24 recovery words, in order</label>
        <textarea id="ob-words" className="wordsin" rows={4} value={restore} autoFocus placeholder="amber lantern …" spellCheck={false} autoComplete="off" autoCapitalize="off" disabled={busy}
          onChange={(e) => { recoveryRead.current++; setReadingWords(false); setRestore(e.target.value); setErr(null); }} />
      </div>
      <div className={"wstat" + (err ? " bad" : "")}>
        <span role={err ? "alert" : "status"}>{err ? <><Icon name="error" />{err}</> : readingWords ? "Reading recovery words…" : n + " of 24 words"}</span>
      </div>
    </Frame>
    {replaceDialog}
    </>
  );
}

/** An id made from a display name: lowercase, accents dropped, spaces and
 *  other separators as "-", only a-z 0-9 . _ -, starting with a letter or
 *  digit, at most `max` characters. */
export function idFromName(name: string, max: number): string {
  let s = name.normalize("NFKD").replace(/[\u0300-\u036f]/g, "").toLowerCase();
  s = s.replace(/[\s/\,;:+&]+/g, "-").replace(/[^a-z0-9._-]/g, "").replace(/[-._]*-[-._]*/g, "-");
  s = s.replace(/^[^a-z0-9]+/, "").slice(0, max).replace(/[._-]+$/, "");
  return s;
}
