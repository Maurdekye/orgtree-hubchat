// A signed-in device joins another device's link (user 19:21-19:22Z): reach
// the link's hub (or ask for an address that works), join, wait for the other
// device to approve. What arrives is either this device's own identity
// ("same": nothing changes) or another one ("review": the switch screen with
// the hubs that come with it, user 20:38Z; switch to it with the hubs kept,
// or keep this identity). Nothing is saved before Switch. Desktop: a modal;
// Android: a full screen.
import { useEffect, useRef, useState, type ReactNode } from "react";
import { api, type LinkEvent, type LinkStart, type Probe } from "../api";
import { Icon } from "../lib/icons";
import { endJoin, type JoinReq } from "../lib/join";
import { errText } from "../lib/native";
import { copyWords, downloadWords } from "../lib/recovery";
import { classifyCredentialInput, parseHubInviteLink } from "../lib/secureHubs";
import { getSnap, reloadAfterSwitch, useSnap } from "../lib/store";
import { toast } from "../lib/toast";
import { allowLocalNetwork, isLocalNetworkBlockedState, isVpnActive, openLocalNetworkSettings, refreshLocalNetworkPermission, resolveLocalNetworkPermission, useOnResume, type LocalNetworkBlockedState } from "../lib/localNetwork";
import { HubAdder } from "./HubAdder";
import { HubReview, useHubReview } from "./HubReview";
import { LocalNetworkCard } from "./LocalNetworkCard";
import { Acts, Lead } from "./LinkDevice";
import { Addr, Modal, ModalHead, NoteCard, defaultDeviceName, useDeviceWord, useNow, useOs, usePlatform, useWeb } from "./ui";

type Hub = { url: string; name: string; token?: string | null; invite?: string | null };
type Arrived = Extract<LinkEvent, { state: "review" }>;
type St =
  | { k: "probe"; hub: string; all?: string[]; prompt?: boolean }
  | { k: "local-network"; hub: string; all?: string[]; state: LocalNetworkBlockedState }
  | { k: "hub"; hub: string | null; why: string | null }
  | { k: "token"; hub: Hub; err?: string | null }
  | { k: "starting"; hub: Hub }
  | { k: "waiting"; hub: Hub; s: LinkStart; until: number }
  | { k: "failed"; hub: Hub | null; msg: string }
  | { k: "expired"; hub: Hub }
  | { k: "same"; address: string }
  | { k: "review"; ev: Arrived; busy?: boolean };

/** Desktop: a modal titled `heading` (else `title`); Android: a screen with
 *  `title` in its app bar and `heading` on top of the body. */
function Shell({ title, heading, onClose, children }: { title: ReactNode; heading?: ReactNode; onClose: () => void; children: ReactNode }) {
  const platform = usePlatform();
  if (platform === "android") {
    return (
      <div className="scr">
        <div className="appbar flat"><button className="icon-btn" onClick={onClose} aria-label="Back"><Icon name="back" /></button><div className="title">{title}</div></div>
        <div className="scr-body lc-pane join">{heading ? <h2 className="join-h">{heading}</h2> : null}{children}</div>
      </div>
    );
  }
  return (
    <Modal onClose={() => {}} className="link3 join">
      <ModalHead title={heading ?? title} onClose={onClose} />
      <div className="modal-b">{children}</div>
    </Modal>
  );
}

/** What arrived, to check before anything is saved: the hubs it brings (one
 *  row each) and, on a device that has an identity, the switch away from it.
 *  With no identity here (`from` null) it is a plain Confirm, as onboarding. */
function ReviewScreen({ ev, busy, onKeep, onConfirm }: { ev: Arrived; busy?: boolean; onKeep: () => void; onConfirm: (urls: string[]) => void }) {
  const platform = usePlatform();
  const snap = useSnap();
  const self = useDeviceWord();
  const blk = platform === "android" ? " block" : "";
  const rev = useHubReview(ev.hubs);
  const [ack, setAck] = useState(false);
  const close = () => { if (!busy) onKeep(); };
  const to = <span className="mono"><Addr a={ev.to} net /></span>;
  const check = <>Check the address this {self} should use for each; untick any you don't want.</>;

  if (!ev.from) {
    const cancelBtn = <button className={"btn ghost" + blk} onClick={close} disabled={busy}>Cancel</button>;
    const okBtn = <button className={"btn primary" + blk} onClick={() => onConfirm(rev.urls)} disabled={busy || rev.blocked}>Confirm</button>;
    return (
      <Shell title="Use another identity" heading={<>Bring these hubs to this {self}?</>} onClose={close}>
        <Lead>{to}{ev.name ? <> ({ev.name})</> : null} arrived. {ev.hubs.length ? <>These hubs come with it. {check}</> : <>No hubs came with it. Add the one this {self} should use.</>}</Lead>
        <HubReview rev={rev} disabled={busy} />
        {busy ? <div className="probe-card busy"><span className="spin" /><div>Bringing {to} to this {self}…</div></div> : null}
        {platform === "android" ? <div className="pad join-stack">{okBtn}{cancelBtn}</div> : <Acts>{cancelBtn}{okBtn}</Acts>}
      </Shell>
    );
  }

  const from = <span className="mono"><Addr a={ev.from} net /></span>;
  const id = ev.from.split(".")[0];
  const keepBtn = <button className={"btn ghost" + blk} onClick={close} disabled={busy}><span>Keep <Addr a={ev.from} net /></span></button>;
  const switchBtn = <button className={"btn primary" + blk} onClick={() => onConfirm(rev.urls)} disabled={!ack || busy || rev.blocked}><Icon name="sync" /><span>Switch to <Addr a={ev.to} net /></span></button>;
  return (
    <Shell title="Switch identity" heading={<>Switch this {self} to <Addr a={ev.to} net />?</>} onClose={close}>
      <Lead>This device is {from} now. Switching signs it out of {from} and removes {from}'s chats and settings from this device; {from} keeps working on your other devices.</Lead>
      <div className="switch-warn">
        <NoteCard icon="warning" warn>
          <b>If this is the last device with {from}, you can only get it back with its recovery words.</b>
          <div className="keyacts">
            <button className="btn" onClick={() => { api.recoveryWords().then((w) => copyWords(w), (e) => toast(errText(e))); }}><Icon name="copy" />Copy words</button>
            <button className="btn" onClick={() => void downloadWords(platform, snap.state?.me?.id || id)}><Icon name="download" />Download</button>
          </div>
        </NoteCard>
      </div>
      <label className="checkrow" style={platform === "android" ? { padding: "6px 20px" } : undefined}>
        <input type="checkbox" checked={ack} onChange={(e) => setAck(e.target.checked)} disabled={busy} />
        <span>I have {from}'s recovery words, or I don't need {from} on this device any more</span>
      </label>
      <HubReview rev={rev} disabled={busy} head={<><b>Hubs that come with {to}</b><span>{check}</span></>} />
      {busy ? <div className="probe-card busy"><span className="spin" /><div>Signing this {self} out of {from} and switching to {to}…</div></div> : null}
      {platform === "android"
        ? <div className="pad join-stack">{switchBtn}{keepBtn}</div>
        : <Acts>{keepBtn}{switchBtn}</Acts>}
    </Shell>
  );
}

export function JoinFlow({ req }: { req: JoinReq }) {
  const platform = usePlatform();
  const snap = useSnap();
  const web = useWeb();
  const os = useOs();
  const self = useDeviceWord();
  const [st, setSt] = useState<St>(() => (req.hub ? { k: "probe", hub: req.hub, all: req.hubs } : { k: "hub", hub: null, why: null }));
  const [tokInput, setTokInput] = useState("");
  const [attempt, setAttempt] = useState(0);
  const now = useNow(st.k === "waiting");
  const stRef = useRef(st);
  stRef.current = st;
  const done = useRef(false);
  /** The hub this device joins through, once reached. */
  const hubRef = useRef<Hub | null>(null);
  const blk = platform === "android" ? " block" : "";

  // leaving this flow undoes what is in flight (not on StrictMode's re-mount)
  const alive = useRef(false);
  useEffect(() => {
    alive.current = true;
    return () => {
      alive.current = false;
      setTimeout(() => {
        if (alive.current || done.current) return;
        const k = stRef.current.k;
        if (k === "review") void api.linkDiscard().catch(() => {});
        else if (k === "starting" || k === "waiting") void api.linkCancel().catch(() => {});
      }, 0);
    };
  }, []);

  useEffect(() => {
    let un: (() => void) | null = null; let gone = false;
    void api.onLink((e) => {
      if (e.state === "waiting") setSt((s) => (s.k === "waiting" ? { ...s, until: Date.now() + e.expires_in_s * 1000 } : s));
      else if (e.state === "same") setSt({ k: "same", address: e.address });
      else if (e.state === "review") setSt({ k: "review", ev: e });
      else if (e.state === "failed") setSt({ k: "failed", hub: hubRef.current, msg: e.error });
      else if (e.state === "expired") setSt((s) => (s.k === "waiting" ? { k: "expired", hub: s.hub } : s));
    }).then((u) => { if (gone) u(); else un = u; });
    return () => { gone = true; un?.(); };
  }, []);

  // reach the link's hub; if this device can't, ask for an address that works
  useEffect(() => {
    if (st.k !== "probe") return;
    let live = true;
    const promptIfCanAsk = st.prompt !== false;
    const candidates = st.all && st.all.length > 0 ? st.all : [st.hub];
    // the link may name its hub several ways (a PC's localhost hub: its Tailscale name and addresses)
    const runProbe = () =>
      (st.all && st.all.length > 0 ? api.probeLinkHubs(st.all, req.hubName) : api.probeHub(st.hub));
    const afterProbe = (p: Extract<Probe, { result: "connected" }>): St =>
      p.secure && !p.token?.valid
        ? { k: "token", hub: { url: p.url, name: p.name } }
        : { k: "starting", hub: { url: p.url, name: p.name } };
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
            setSt({ k: "local-network", hub: st.hub, all: st.all, state: ln });
            return;
          }
        }
        const p = await runProbe();
        if (!live) return;
        if (p.result === "connected") {
          setSt(afterProbe(p));
          return;
        }
        // Mixed candidates (e.g. Tailscale + LAN) where non-LAN failed, or all-LAN
        // probed over an active VPN that didn't route the target.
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
                setSt(afterProbe(p2));
                return;
              }
              setSt({ k: "hub", hub: st.hub, why: p2.error });
              return;
            }
            setSt({ k: "local-network", hub: st.hub, all: st.all, state: after });
            return;
          }
        }
        setSt({ k: "hub", hub: st.hub, why: p.error });
        return;
      }
      const p = await runProbe();
      if (!live) return;
      if (p.result === "connected") setSt(afterProbe(p));
      else setSt({ k: "hub", hub: st.hub, why: p.error });
    })().catch((e) => {
      if (live) setSt({ k: "hub", hub: st.hub, why: errText(e) });
    });
    return () => { live = false; };
  }, [st, platform, web, req.hubName]);

  useOnResume(platform === "android" && !web && st.k === "local-network", () => {
    void api.localNetworkPermission().then((p) => {
      if (!isLocalNetworkBlockedState(p) && stRef.current.k === "local-network") {
        setSt({ k: "probe", hub: stRef.current.hub, all: stRef.current.all, prompt: false });
      }
    }, () => {});
  });

  // join: this device's name is what the other device shows when it asks to approve
  const startedFor = useRef("");
  useEffect(() => {
    if (st.k !== "starting") return;
    const key = attempt + "|" + st.hub.url + "|" + (st.hub.token ?? "") + "|" + (st.hub.invite ?? "");
    if (startedFor.current === key) return;
    startedFor.current = key;
    const hub = st.hub;
    hubRef.current = hub;
    void (async () => {
      const name = getSnap().state?.device_name || defaultDeviceName(platform, web, os);
      try {
        const s = await api.linkStart(hub.url, name, req.code, req.hubs, hub.token ?? null, hub.invite ?? null);
        setSt((c) => (c.k === "starting" ? { k: "waiting", hub, s, until: Date.now() + 600e3 } : c));
      } catch (e) { setSt({ k: "failed", hub, msg: errText(e) }); }
    })();
  }, [st, attempt, platform, web, os, req.code]);

  const close = () => endJoin();
  const again = (hub: Hub) => { setAttempt((a) => a + 1); setSt({ k: "starting", hub }); };
  const keep = async () => { done.current = true; try { await api.linkDiscard(); } catch { /* nothing was adopted */ } endJoin(); };
  /** Adopt what arrived with exactly these hubs (signing out of this identity first, if any). */
  const confirm = async (urls: string[]) => {
    if (st.k !== "review") return;
    const ev = st.ev;
    setSt({ ...st, busy: true });
    let address: string;
    try { address = await api.linkConfirm(urls); }
    catch (e) { toast((ev.from ? "Couldn't switch: " : "Couldn't save it: ") + errText(e)); setSt((s) => (s.k === "review" ? { ...s, busy: false } : s)); return; }
    done.current = true;
    endJoin();
    await reloadAfterSwitch();
    toast("This device is now @net:" + (address || ev.to));
  };

  // Escape: Keep (review), Cancel (otherwise); Android's back does the same
  const escRef = useRef<() => void>(close);
  escRef.current = st.k === "review" ? () => { if (!st.busy) void keep(); } : close;
  useEffect(() => {
    if (platform === "android") return;
    const k = (e: KeyboardEvent) => { if (e.key === "Escape") { e.preventDefault(); e.stopPropagation(); escRef.current(); } };
    window.addEventListener("keydown", k, true);
    return () => window.removeEventListener("keydown", k, true);
  }, [platform]);

  if (st.k === "same") {
    return (
      <Shell title="Already this identity" onClose={close}>
        <div className="probe-card ok"><Icon name="check_circle" /><div><b>This {self} is already <span className="mono"><Addr a={st.address} net /></span></b>The other device offered the identity this {self} already has. Nothing changed.</div></div>
        <Acts><button className={"btn primary" + blk} onClick={close}>OK</button></Acts>
      </Shell>
    );
  }

  if (st.k === "review") return <ReviewScreen ev={st.ev} busy={st.busy} onKeep={() => void keep()} onConfirm={(urls) => void confirm(urls)} />;

  const title = "Use another identity";
  if (st.k === "local-network") {
    const retryProbe = () => setSt({ k: "probe", hub: st.hub, all: st.all, prompt: false });
    const allowProbe = () => {
      void allowLocalNetwork().then((next) => {
        if (!isLocalNetworkBlockedState(next)) setSt({ k: "probe", hub: st.hub, all: st.all, prompt: false });
        else setSt((s) => (s.k === "local-network" ? { ...s, state: next } : s));
      }, () => {});
    };
    return (
      <Shell title={title} onClose={close}>
        <Lead>The code goes through <span className="mono">{st.hub}</span> on your local network.</Lead>
        <LocalNetworkCard
          state={st.state}
          onAllow={allowProbe}
          onOpenSettings={() => void openLocalNetworkSettings()}
          onRetry={retryProbe}
          extra={<button className="btn ghost" onClick={() => setSt({ k: "hub", hub: st.hub, why: null })}>Use another address</button>}
        />
        {platform === "desktop" ? <Acts><button className="btn ghost" onClick={close}>Cancel</button></Acts> : null}
      </Shell>
    );
  }
  if (st.k === "token") {
    const raw = tokInput.trim();
    const kind = classifyCredentialInput(raw);
    const submit = () => {
      if (kind === "empty") return;
      const hub: Hub = {
        url: st.hub.url,
        name: st.hub.name,
        token: kind === "token" ? raw : null,
        invite: kind === "invite" ? raw : null,
      };
      setSt({ k: "starting", hub });
    };
    return (
      <Shell title={title} onClose={close}>
        <Lead><b>{st.hub.name}</b> (<span className="mono">{st.hub.url}</span>) is a secure hub. Enter an access token or invite code to link through it.</Lead>
        <div className="field">
          <label htmlFor="join-tok-in">Access token or invite code</label>
          <label className="input">
            <Icon name="key" />
            <input id="join-tok-in" type="password" data-streamer-field="1" value={tokInput} autoFocus
              placeholder="mht1_… token, mhi1_… invite, or hubchat://hub link"
              autoComplete="off" spellCheck={false} autoCapitalize="off"
              onChange={(e) => {
                const inv = parseHubInviteLink(e.target.value);
                if (inv) {
                  setTokInput(inv.invite);
                  setSt((s) => (s.k === "token" ? {
                    ...s,
                    err: inv.url.toLowerCase() !== s.hub.url.toLowerCase() ? `That invite link is for ${inv.url}, not ${s.hub.url}.` : null,
                  } : s));
                } else {
                  setTokInput(e.target.value);
                  setSt((s) => (s.k === "token" ? { ...s, err: null } : s));
                }
              }}
              onKeyDown={(e) => { if (e.key === "Enter") { e.preventDefault(); submit(); } }} />
          </label>
          <div className="help">Used only for linking until you confirm. Nothing is saved if you cancel.</div>
          {st.err ? <div className="help bad">{st.err}</div> : null}
        </div>
        <Acts>
          <button className={"btn ghost" + blk} onClick={() => setSt({ k: "hub", hub: st.hub.url, why: null })}>Use another address</button>
          <button className={"btn primary" + blk} disabled={kind === "empty"} onClick={submit}>Continue</button>
        </Acts>
      </Shell>
    );
  }
  if (st.k === "hub") {
    const mine = snap.state?.hubs || [];
    return (
      <Shell title={title} onClose={close}>
        {st.hub
          ? <Lead>The code goes through <span className="mono">{st.hub}</span>, but this {self} can't reach that address{st.why ? <> ({st.why})</> : null}. Enter the address this {self} can use (for example its Tailscale name).</Lead>
          : <Lead>Which hub does the other device use? Code <span className="mono">{req.code}</span> waits there.</Lead>}
        {!st.hub && mine.length ? (
          <div className={"keyacts join-hubs" + (platform === "android" ? " pad" : "")}>
            <span className="help">One of this {self}'s hubs:</span>
            {mine.map((h) => <button key={h.url} className="btn" title={h.url} onClick={() => setSt({ k: "probe", hub: h.url })}><Icon name="dns" />{h.name}</button>)}
          </div>
        ) : null}
        <HubAdder key={st.hub ?? ""} existing={[]} initial={st.hub ?? ""} autoFocus={platform === "desktop"} onPick={(url, name, cred) => setSt({ k: "starting", hub: { url, name, token: cred?.token ?? null, invite: cred?.invite ?? null } })} />
        {platform === "desktop" ? <Acts><button className="btn ghost" onClick={close}>Cancel</button></Acts> : null}
      </Shell>
    );
  }

  let body: ReactNode;
  let acts: ReactNode;
  if (st.k === "waiting") {
    const left = Math.max(0, Math.ceil((st.until - now) / 1000));
    const mmss = Math.floor(left / 60) + ":" + String(left % 60).padStart(2, "0");
    body = (
      <>
        <div className="approve"><Icon name={platform === "android" ? "phone" : "computer"} /><div className="t"><b>This {self} is asking to be linked</b><span>Code {st.s.code} · through {st.hub.name}</span></div></div>
        <div className="waiting"><span className="spin" /><span>Waiting for you to approve it on the other device…</span><span className="cd" title="The code works for 10 minutes">{mmss}</span></div>
      </>
    );
    acts = <button className={"btn ghost" + blk} onClick={close}>Cancel</button>;
  } else if (st.k === "probe" || st.k === "starting") {
    body = <div className="probe-card busy"><span className="spin" /><div>{st.k === "probe" ? <>Reaching the hub at <span className="mono">{st.hub}</span>…</> : <>Joining through {st.hub.name}…</>}</div></div>;
    acts = <button className={"btn ghost" + blk} onClick={close}>Cancel</button>;
  } else {
    const hub = st.hub;
    body = st.k === "expired"
      ? <div className="probe-card bad"><Icon name="hourglass" /><div><b>The code expired</b>It wasn't approved within 10 minutes. Show a new code on the other device and scan it again.</div></div>
      : <div className="probe-card bad"><Icon name="error" /><div><b>Linking didn't work</b>{st.msg}</div></div>;
    acts = <>
      <button className={"btn ghost" + blk} onClick={close}>Close</button>
      {st.k === "failed" && hub ? <button className={"btn" + blk} onClick={() => { setTokInput(""); setSt({ k: "token", hub: { url: hub.url, name: hub.name } }); }}><Icon name="key" />Enter token</button> : null}
      {st.k === "failed" && hub ? <button className={"btn primary" + blk} onClick={() => again(hub)}><Icon name="refresh" />Try again</button> : null}
    </>;
  }
  return (
    <Shell title={title} onClose={close}>
      <Lead>On the other device, approve this {self}. Its identity then comes here sealed with the code; this {self} asks before it replaces <span className="mono"><Addr a={snap.state?.me?.address || ""} net /></span>.</Lead>
      {body}
      <Acts>{acts}</Acts>
    </Shell>
  );
}
