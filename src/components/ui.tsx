// Small shared pieces: platform context, avatar, address, chips, dialogs.
import { lockBadge } from "../lib/lockdown";
import { createContext, useContext, useEffect, useId, useRef, useState, type CSSProperties, type KeyboardEvent as ReactKeyEvent, type ReactNode, type Ref } from "react";
import QRCode from "qrcode";
import type { Contact, HubStatus, Message, PictureMeta, Thread } from "../api";
import { usePicture, useThreadPicture } from "../lib/pictures";
import { useSnap } from "../lib/store";
import { Icon, type IconName } from "../lib/icons";
import { avatarFallback } from "../lib/avatarFallback";
import { displayName, kindBase, kindInfo, kindOf, presence, splitAddr, tickInfo, type Kind, type ShownState, dmPresence } from "../lib/peers";
import { useToasts } from "../lib/toast";
import { appVersion } from "../lib/native";
import { FEED_QUIET_LINE } from "../lib/feedview";

export type Platform = "desktop" | "android";
export const PlatformCtx = createContext<Platform>("desktop");
export const usePlatform = () => useContext(PlatformCtx);
/** True in Hubchat Web (State.shell): the core runs in this page, and the UI leaves out what only an
 *  installed app can do. `usePlatform` stays the layout. */
export const WebCtx = createContext(false);
export const useWeb = () => useContext(WebCtx);
export type DesktopOs = "windows" | "linux" | "macos" | "android" | string;
export const OsCtx = createContext<DesktopOs | null>(null);
export function detectOs(platform: Platform): DesktopOs {
  if (platform === "android") return "android";
  const nav = typeof navigator === "undefined" ? undefined : navigator;
  const raw = `${nav?.platform ?? ""} ${nav?.userAgent ?? ""}`;
  if (/Mac/i.test(raw)) return "macos";
  if (/Windows|win32/i.test(raw)) return "windows";
  if (/Linux|X11/i.test(raw)) return "linux";
  return "windows";
}
export const useOs = (): DesktopOs => {
  const provided = useContext(OsCtx);
  const platform = usePlatform();
  return provided ?? detectOs(platform);
};
export const useIsWindowsDesktop = (): boolean => {
  const web = useContext(WebCtx);
  const platform = usePlatform();
  const os = useOs();
  return !web && platform === "desktop" && os === "windows";
};
/** What this device is called in a sentence: "this phone", "this PC" (Windows), "this device" (non-Windows), "this browser" (Hubchat Web). */
export const useDeviceWord = (): "browser" | "phone" | "PC" | "device" => {
  const web = useContext(WebCtx);
  const platform = usePlatform();
  const os = useOs();
  if (web) return "browser";
  if (platform === "android") return "phone";
  return os === "windows" ? "PC" : "device";
};
export function defaultDeviceName(platform: Platform, web: boolean, os: DesktopOs): string {
  if (web) return "Web browser";
  if (platform === "android") return "Android phone";
  if (os === "windows") return "Windows PC";
  if (os === "macos") return "Mac";
  if (os === "linux") return "Linux device";
  return "Desktop";
}

export function Avatar({ kind, name, size, pres, presTitle, address, picture, lock }: { kind: Kind | "me"; name: string; size: number; pres?: ShownState; presTitle?: string; address?: string; picture?: PictureMeta | null; /** in lockdown, their list counts us: a small lock in the status's corner */ lock?: boolean }) {
  const fallback = avatarFallback(kind, name);
  const me = useSnap().state?.me;
  const isAgentTerminal = kind !== "me" && kindBase(kind) === "agent";
  const src = usePicture(kind === "me" ? me?.address : address, kind === "me" ? me?.picture : picture);
  const [failed, setFailed] = useState<string | null>(null);
  return (
    <span className={"av s" + size + " " + fallback.cls}>
      {src && src !== failed ? <img src={src} alt="" style={{ width: "100%", height: "100%", objectFit: "cover", borderRadius: "inherit" }} onError={() => setFailed(src)} /> : isAgentTerminal ? <Icon name="terminal" /> : fallback.text}
      {pres === "locked" ? <i className="pres p-locked" title={presTitle}><Icon name="lock" /></i>
        : pres ? <i className={"pres p-" + pres} title={lock ? presTitle + " · in lockdown, you can message them" : presTitle}>{lock ? <Icon name="lock" className="pres-lock" /> : null}</i> : null}
    </span>
  );
}

/** A feed's state, as its badge shows it (Mail hub feeds; B1's `FeedState`). */
export type FeedBadgeState = "inspecting" | "subscribed";
/** What a feed's badge says on hover: the words of the feed's header line (design 5.3). */
export const FEED_BADGE_TITLE: Record<FeedBadgeState, string> = { inspecting: "Inspecting · no notifications", subscribed: "Subscribed" };
/** (5b, K56) A subscribed feed in "Only mentions and replies" mode: the badge stays the bell; its tooltip is the
 *  header's line. */
export const FEED_BADGE_QUIET = FEED_QUIET_LINE;

/** A feed's avatar (design 5.4): the flat hexagon (`.av.k-feed`, lib/hexagon.ts) with its picture cropped to it or
 *  the initials of its display name, else of its slug; in place of the status dot its state badge (5.1): a crossed
 *  bell in a hollow ring while you only inspect, a bell on a solid disc once subscribed. `state` null: no badge (a
 *  mention chip, New chat's search hits). `src`: the picture's data, from the feed picture hook. `quiet`: `Feed.references_only`
 *  (5b): the same bell, the mode in its tooltip. */
export function FeedAvatar({ name, slug, size, src, state, quiet, ref }: { name: string | null | undefined; slug: string; size: number; src?: string | null; state?: FeedBadgeState | null; quiet?: boolean; ref?: Ref<HTMLSpanElement> }) {
  const fallback = avatarFallback("person", name || slug, true);
  const [failed, setFailed] = useState<string | null>(null);
  return (
    <span ref={ref} className={"av s" + size + " " + fallback.cls}>
      {src && src !== failed ? <img src={src} alt="" style={{ width: "100%", height: "100%", objectFit: "cover" }} onError={() => setFailed(src)} /> : fallback.text}
      {state ? <i className={"fst " + (state === "subscribed" ? "sub" : "inspect")} title={state === "subscribed" && quiet ? FEED_BADGE_QUIET : FEED_BADGE_TITLE[state]}><Icon name={state === "subscribed" ? "bell" : "bell_off"} /></i> : null}
    </span>
  );
}

/** Avatar for an address, with presence from the directory. */
export function PeerAvatar({ address, c, hubs, size, withPres = true, dm = false, thread }: { address: string; c: Contact | undefined; hubs: HubStatus[]; size: number; withPres?: boolean; /** their DM or Contact info: a block shows (dmPresence) */ dm?: boolean; thread?: Thread }) {
  const p = dm ? dmPresence(c, hubs, thread) : presence(c, hubs, thread);
  return <Avatar kind={kindOf(c)} name={displayName(c, address)} address={address} picture={c?.picture} size={size} pres={withPres ? p.state : undefined} presTitle={p.text} lock={p.state !== "blocked" && lockBadge(c)} />;
}

/** A thread's optional picture (rounded square) or today's thread icon when unset or failed. */
export function ThreadMark({ t, size = "row" }: { t: Thread | null | undefined; size?: "row" | "chip" | "modal" }) {
  const src = useThreadPicture(t?.contact, t?.thread, t?.of, t?.picture);
  const [failed, setFailed] = useState<string | null>(null);
  if (src && src !== failed) {
    return <img className={"tpic tpic-" + size} src={src} alt="" onError={() => setFailed(src)} />;
  }
  return <Icon name="thread" />;
}

/** maya.<span class="tg">e71f2b</span> */
export function Addr({ a, net }: { a: string; net?: boolean }) {
  const [head, tag] = splitAddr(a);
  return <>{net ? "@net:" : ""}{head}{tag ? <span className="tg">{tag}</span> : null}</>;
}

export function PresText({ c, hubs, dm = false, thread }: { c: Contact | undefined; hubs: HubStatus[]; dm?: boolean; thread?: Thread }) {
  const p = dm ? dmPresence(c, hubs, thread) : presence(c, hubs, thread);
  useSeenTick(p.ticks);
  return <span className={"ptext p-" + p.state}>{p.state === "disconnected" ? <Icon name="cloud_off" /> : p.state === "blocked" ? <Icon name="block" /> : p.state === "locked" ? <Icon name="lock" /> : null}{p.text}</span>;
}

/** `open`: the chip is a button that does it (Contact info: a local Orgtree
 *  org's badge opens it in Orgtree), with that tooltip and spoken label. */
export function KindChip({ kind, short, open, extra }: { kind: Kind; short?: boolean; open?: { title: string; label: string; onOpen: () => void }; extra?: string }) {
  const k = kindInfo(kind);
  const text = short ? k.short : k.label;
  const body = <><Icon name={k.icon} />{text}</>;
  if (open) return <button type="button" className={"chip chip-open " + k.cls} title={open.title} aria-label={open.label} onClick={open.onOpen}>{body}</button>;
  return <span className={"chip " + k.cls + (extra ?? "")} title={k.full !== text ? k.full : undefined}>{body}</span>;
}

/** The small kind glyph after a name (bare people get none; subtypes and non-person kinds show their icon). */
export function KindGlyph({ kind }: { kind: Kind }) {
  const k = kindInfo(kind);
  if (k.base === "person" && !k.subtype) return null;
  return <span className={"crow-kind " + k.cls} title={k.full}><Icon name={k.icon} /></span>;
}

export function Tick({ m }: { m: Message }) {
  const t = tickInfo(m);
  return <span className={"tick " + t.cls} title={t.label} role="img" aria-label={t.label}><Icon name={t.ic} /></span>;
}

export function Switch({ on, onChange, label, disabled = false, id }: { on: boolean; onChange: (v: boolean) => void; label: string; disabled?: boolean; id?: string }) {
  return <button id={id} className={"switch" + (on ? " on" : "")} role="switch" disabled={disabled} aria-checked={on} aria-label={label} onClick={() => onChange(!on)} />;
}

/** A QR code of `text` (an address), drawn by the qrcode package. */
export function QR({ text, size }: { text: string; size: number }) {
  const [src, setSrc] = useState("");
  useEffect(() => {
    let live = true;
    QRCode.toDataURL(text, { margin: 1, width: size * 2, color: { dark: "#17191d", light: "#ffffff" } }).then((u) => { if (live) setSrc(u); }, () => setSrc(""));
    return () => { live = false; };
  }, [text, size]);
  return <span className="qrbox">{src ? <img src={src} width={size} height={size} alt={"QR code for " + text} /> : <span style={{ display: "block", width: size, height: size }} />}</span>;
}

/** onKeyDown for a div that acts as a button: Enter and Space press it (not
 *  when the key came from a control inside it). */
export const pressKeys = (fn: () => void) => (e: ReactKeyEvent<HTMLElement>) => {
  if (e.target !== e.currentTarget || (e.key !== "Enter" && e.key !== " ")) return;
  e.preventDefault();
  fn();
};

const FOCUSABLE = 'a[href], button:not([disabled]), input:not([disabled]):not([type=hidden]), textarea:not([disabled]), select:not([disabled]), [tabindex]:not([tabindex="-1"])';

/** A dialog's keyboard manners: focus goes in when it opens (unless a field
 *  inside already took it), Tab and Shift+Tab stay inside it, and closing it
 *  puts the focus back where it was. */
export function useDialogFocus(): { ref: React.RefObject<HTMLDivElement | null>; onKeyDown: (e: ReactKeyEvent<HTMLElement>) => void } {
  const ref = useRef<HTMLDivElement>(null);
  const [from] = useState(() => document.activeElement as HTMLElement | null);
  useEffect(() => {
    const box = ref.current;
    if (box && !box.contains(document.activeElement)) box.focus({ preventScroll: true });
    return () => { if (from && from !== document.body && document.contains(from)) from.focus({ preventScroll: true }); };
  }, [from]);
  const onKeyDown = (e: ReactKeyEvent<HTMLElement>) => {
    if (e.key !== "Tab" || e.defaultPrevented) return;
    const box = ref.current;
    if (!box) return;
    const all = [...box.querySelectorAll<HTMLElement>(FOCUSABLE)].filter((x) => x.offsetParent !== null || x === document.activeElement);
    if (!all.length) { e.preventDefault(); box.focus(); return; }
    const first = all[0], last = all[all.length - 1], at = document.activeElement;
    if (e.shiftKey && (at === first || at === box)) { e.preventDefault(); last.focus(); }
    else if (!e.shiftKey && at === last) { e.preventDefault(); first.focus(); }
    else if (!box.contains(at)) { e.preventDefault(); first.focus(); }
  };
  return { ref, onKeyDown };
}

/** The id its ModalHead title carries, which names the dialog. */
const ModalTitle = createContext<string | undefined>(undefined);

/** Desktop modal with scrim (Esc and scrim click close it). */
export function Modal({ onClose, className, children }: { onClose: () => void; className?: string; children: ReactNode }) {
  const id = useId();
  const dlg = useDialogFocus();
  return (
    <div className="scrim" onMouseDown={(e) => { if (e.target === e.currentTarget) onClose(); }}>
      <ModalTitle.Provider value={id}>
        <div className={"modal" + (className ? " " + className : "")} role="dialog" aria-modal="true" aria-labelledby={id} tabIndex={-1} ref={dlg.ref} onKeyDown={dlg.onKeyDown}>{children}</div>
      </ModalTitle.Provider>
    </div>
  );
}

export function ModalHead({ title, onClose, children }: { title: ReactNode; onClose?: () => void; children?: ReactNode }) {
  const id = useContext(ModalTitle);
  return (
    <div className="modal-h">
      <h3 id={id} aria-level={2}>{title}</h3>
      {children}
      {onClose ? <button className="icon-btn" onClick={onClose} title="Close (Esc)" aria-label="Close"><Icon name="close" /></button> : null}
    </div>
  );
}

/** A confirm dialog: a centred modal on desktop, a Material dialog on Android. */
export function Confirm({ title, children, okLabel, cancelLabel = "Cancel", danger, onOk, onCancel, busy }: { title: string; children: ReactNode; okLabel: string; cancelLabel?: string; danger?: boolean; onOk: () => void; onCancel: () => void; busy?: boolean }) {
  const platform = usePlatform();
  useEffect(() => {
    const k = (e: KeyboardEvent) => { if (e.key === "Escape") { e.preventDefault(); onCancel(); } };
    window.addEventListener("keydown", k);
    return () => window.removeEventListener("keydown", k);
  }, [onCancel]);
  if (platform === "android") {
    return (
      <>
        <div className="sheet-scrim" onClick={onCancel} />
        <div className="dialog" role="dialog" aria-modal="true" aria-labelledby="confirm-title">
          <h4 id="confirm-title">{title}</h4>
          {children}
          <div className="acts">
            <button className="btn ghost" onClick={onCancel}>{cancelLabel}</button>
            <button className={"btn ghost" + (danger ? " danger" : "")} onClick={onOk} disabled={busy}>{okLabel}</button>
          </div>
        </div>
      </>
    );
  }
  return (
    <Modal onClose={onCancel} className="confirm">
      <ModalHead title={title} />
      <div className="modal-b">{children}</div>
      <div className="modal-f">
        <button className="btn ghost" onClick={onCancel}>{cancelLabel}</button>
        <button className={"btn " + (danger ? "danger solid" : "primary")} onClick={onOk} disabled={busy}>{okLabel}</button>
      </div>
    </Modal>
  );
}

export function Toasts() {
  const list = useToasts();
  const platform = usePlatform();
  // the container stays in the page so a screen reader announces what lands in it
  if (platform === "android") return <div role="status" aria-live="polite">{list.length ? <div className="snack">{list[list.length - 1].text}</div> : null}</div>;
  return <div className="toasts" role="status" aria-live="polite">{list.map((t) => <div className="toast" key={t.id}>{t.text}</div>)}</div>;
}

export function NoteCard({ icon, warn, className, children, style }: { icon: IconName; warn?: boolean; className?: string; children: ReactNode; style?: CSSProperties }) {
  return <div className={"note-card" + (warn ? " warn" : "") + (className ? " " + className : "")} style={style}><Icon name={icon} /><div>{children}</div></div>;
}

let version: string | null = null;

/** The app's version (tauri.conf.json), quietly beside the app's name
 *  (user 2026-10-09 07:42Z: visible on the main screen; 19:00Z: in the
 *  desktop title bar). `drag` keeps the title bar draggable over it: Tauri
 *  only drags from an element that carries the attribute itself. */
export function AppVersion({ drag }: { drag?: boolean } = {}) {
  const [v, setV] = useState(version);
  useEffect(() => {
    if (!version) appVersion().then((x) => { version = x; setV(x); }, () => {});
  }, []);
  return v ? <span className="ver" title={"Hubchat " + v} data-tauri-drag-region={drag || undefined}>v{v}</span> : null;
}

/** Re-render every `ms` while `on` (countdowns, "last seen"). */
export function useNow(on: boolean, ms = 1000): number {
  const [n, setN] = useState(() => Date.now());
  useEffect(() => {
    if (!on) return;
    const t = setInterval(() => setN(Date.now()), ms);
    return () => clearInterval(t);
  }, [on, ms]);
  return n;
}

/** "last seen 3 min ago" is worked out when it is drawn: while one is on
 *  screen, draw it again every 30 s so it keeps counting. */
export const useSeenTick = (on: boolean): number => useNow(on, 30_000);
