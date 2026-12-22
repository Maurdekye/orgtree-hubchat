// The hub picker (user 2026-10-09 08:41Z; extended to cover threads user
// 2026-12-07): when someone is on two or more of my hubs, choose which one
// messages to them go through. Automatic is the core's own stable choice
// (online first, then the hub the chat last used); a chosen hub is the priority
// hub (user 2026-12-20) of the contact as a whole (main chat and all its threads)
// on this device. With multi-hub delivery others help when it can't reach them.
// Desktop: the header's "via" chip opens a popover; Android: "Send through…"
// in the ⋮ menu opens a bottom sheet with the same choices.
import { useEffect, useRef, useState } from "react";
import { api, type HubStatus, type SendRoute } from "../api";
import { threadOf } from "../lib/chatkey";
import { Icon } from "../lib/icons";
import { errText } from "../lib/native";
import { hubByUrl, hubName } from "../lib/peers";
import { useSnap } from "../lib/store";
import { toast } from "../lib/toast";

/** Hubs shown as choices in the picker: for a thread, the contact's full hub list
 *  when wider than the thread's own hubs so the contact's one pin is always visible
 *  and changeable from inside any thread. */
export const pickerHubs = (r: SendRoute | null) =>
  !r ? [] : r.contact_hubs && r.contact_hubs.length > r.hubs.length ? r.contact_hubs : r.hubs;

/** The hub a chat's messages go through now, as the header names it: the
 *  next hub, else the pinned one (waiting), else Automatic's, else the first
 *  hub holding the chat (e.g. a thread whose only hub is disconnected, so the
 *  header names that hub honestly and keeps the desktop hub picker clickable). */
export const routeVia = (r: SendRoute | null) =>
  r && (r.hubs.length || r.pinned || (r.contact_hubs?.length ?? 0) > 0)
    ? r.next ?? r.pinned ?? r.automatic ?? r.hubs[0]?.url ?? null
    : null;

/** "via office" or "via office · priority"; another hub that stands in for the priority hub is named alone. */
export function routeLabel(r: SendRoute | null, hubs: HubStatus[]): string {
  const via = routeVia(r);
  return via ? "via " + hubName(hubs, via) + (r?.pinned === via ? " · priority" : "") : "";
}

/** There is a choice to make: two or more of my hubs list the contact, or a
 *  pin points to a hub outside the contact's current hubs. */
export const hasChoice = (r: SendRoute | null) => {
  if (!r) return false;
  const list = pickerHubs(r);
  return list.length >= 2 || (!!r.pinned && !list.some((h) => h.url === r.pinned));
};

/** What the chip's tooltip adds while another hub stands in for the priority hub. */
const standIn = (r: SendRoute | null, hubs: HubStatus[], who: string) =>
  r?.pinned && r.next && r.next !== r.pinned ? `. ${hubName(hubs, r.pinned)} has priority, but doesn't reach ${who} right now` : "";

/** One choice in a picker (the hub picker; your status): checked when in use, a presence dot or Automatic's icon,
 *  its name and what it means. `cls` names the picker's rows. */
export function ChoiceRow({ cls, sel, label, sub, run, dot }: { cls?: string; sel: boolean; label: string; sub: string; run: () => void; dot?: string }) {
  return (
    <button type="button" className={["mi hubopt", cls, sel ? "sel" : ""].filter(Boolean).join(" ")} role="menuitemradio" aria-checked={sel} onClick={run}>
      <span className="ck">{sel ? <Icon name="check" /> : null}</span>
      {dot ? <span className="hic"><span className={"hdot " + dot} /></span> : <Icon name="sync" />}
      <span className="t"><b>{label}</b><small>{sub}</small></span>
    </button>
  );
}

type HubAt = "online" | "busy" | "dnd" | "offline" | "down";
/** How "<who> is ... here" reads for each state. */
const AT_WORD: Record<Exclude<HubAt, "down">, string> = { online: "online", busy: "busy", dnd: "on Do not disturb", offline: "offline" };

/** Best connected hub supporting threads that lists this thread's contact but does not yet
 *  hold the thread (for the Automatic-mode offline banner's one-click "Move to <hub>"). */
export function pickMoveTarget(route: SendRoute | null, hubs: HubStatus[]): HubStatus | null {
  if (!route || !route.contact_hubs?.length) return null;
  const held = new Set(route.hubs.map((h) => h.url));
  const candidates = route.contact_hubs
    .filter((c) => !held.has(c.url))
    .map((c) => ({ c, hub: hubByUrl(hubs, c.url) }))
    .filter((x): x is { c: NonNullable<SendRoute["contact_hubs"]>[number]; hub: HubStatus } =>
      !!x.hub && x.hub.state === "connected" && x.hub.features.includes("threads"),
    );
  if (!candidates.length) return null;
  candidates.sort((a, b) => {
    const score = (c: { online: boolean; busy?: boolean; dnd?: boolean }) =>
      c.online ? (c.dnd ? 2 : c.busy ? 1 : 0) : 3;
    return score(a.c) - score(b.c) || a.hub.url.localeCompare(b.hub.url);
  });
  return candidates[0].hub;
}

/** Automatic and each hub, with their state there (shared by both layouts). */
function Choices({ peer, route, who, onDone }: { peer: string; route: SendRoute; who: string; onDone: () => void }) {
  const hubs = useSnap().state?.hubs || [];
  const isThread = threadOf(peer) !== null;
  const list = pickerHubs(route);
  // two hubs that can share a message (Mail hub 2.12.0)
  const helped = list.filter((h) => hubByUrl(hubs, h.url)?.features.includes("message_copies_v1")).length > 1;
  const threadUrls = isThread ? new Set(route.hubs.map((h) => h.url)) : null;
  const pick = (hub: string | null) => {
    onDone();
    if (hub !== route.pinned) api.setSendHub(peer, hub).catch((e) => toast(errText(e)));
  };
  const row = (key: string, sel: boolean, label: string, sub: string, run: () => void, dot?: HubAt) =>
    <ChoiceRow key={key} sel={sel} label={label} sub={sub} run={run} dot={dot} />;
  const missingPin = route.pinned && !list.some((h) => h.url === route.pinned) ? route.pinned : null;
  return (
    <>
      <div className="hubnote">Applies to the main chat and all threads with {who}. {helped
        ? "The hub you choose goes first. Other hubs are used too when it can't reach all of their devices."
        : "Messages wait while the hub you choose can't reach them."}</div>
      {row("auto", !route.pinned, "Automatic",
        route.automatic
          ? "Now: " + hubName(hubs, route.automatic)
          : isThread && route.hubs.length > 0
          ? (route.hubs.length > 1 ? "None of this thread's hubs are connected right now." : "This thread's hub isn't connected right now.")
          : "None of your hubs can reach " + who + " right now.",
        () => pick(null))}
      {list.map(({ url, online, busy, dnd }) => {
        const sel = route.pinned === url;
        const hub = hubByUrl(hubs, url);
        const at: HubAt = hub?.state !== "connected" ? "down" : online ? (dnd ? "dnd" : busy ? "busy" : "online") : "offline";
        const status = hub?.state === "disabled" ? "Disabled on this device" : at === "down" ? "Can't reach this hub" : who + " is " + AT_WORD[at] + " here";
        const parts: string[] = [];
        if (isThread && sel) parts.push("Priority, as in the main chat");
        if (threadUrls && !threadUrls.has(url)) {
          const noThreads = hub?.state === "connected" && !hub.features.includes("threads");
          if (sel && route.thread_move?.hub === url) {
            if (route.thread_move.state === "moving") parts.push("Moving thread here…");
            else if (route.thread_move.state === "refused") parts.push(route.thread_move.error || "Can't move thread here");
            else parts.push("Waiting to move thread here");
          } else if (noThreads) {
            parts.push("Doesn't support threads");
          } else {
            parts.push("Will move open threads here");
          }
        }
        parts.push(status);
        return row(url, sel, hubName(hubs, url), parts.join(" · "), () => pick(url), at);
      })}
      {missingPin ? (() => {
        const st = hubByUrl(hubs, missingPin)?.state;
        const at: HubAt = st !== "connected" ? "down" : "offline";
        const status = st === "disabled" ? "Disabled on this device" : st !== "connected" ? "Can't reach this hub" : "Doesn't list " + who;
        const parts = isThread ? ["Priority, as in the main chat", status] : [status];
        return row(missingPin, true, hubName(hubs, missingPin), parts.join(" · "), () => pick(missingPin), at);
      })() : null}
    </>
  );
}

/** Desktop: the header chip; a button with the choices when there are any. */
export function HubChip({ peer, route, who }: { peer: string; route: SendRoute | null; who: string }) {
  const hubs = useSnap().state?.hubs || [];
  const [open, setOpen] = useState(false);
  const btn = useRef<HTMLButtonElement>(null);
  const pop = useRef<HTMLDivElement>(null);
  const [pos, setPos] = useState({ x: 0, y: 0 });
  const via = routeVia(route);

  useEffect(() => {
    if (!open) return;
    const r = btn.current?.getBoundingClientRect();
    if (r) setPos({ x: Math.max(8, Math.min(r.left, window.innerWidth - 340)), y: r.bottom + 6 });
    const down = (e: MouseEvent) => {
      if (pop.current?.contains(e.target as Node) || btn.current?.contains(e.target as Node)) return;
      setOpen(false);
    };
    const key = (e: KeyboardEvent) => { if (e.key === "Escape") { e.stopPropagation(); setOpen(false); } };
    window.addEventListener("mousedown", down);
    window.addEventListener("keydown", key, true);
    return () => { window.removeEventListener("mousedown", down); window.removeEventListener("keydown", key, true); };
  }, [open]);
  useEffect(() => { if (!hasChoice(route)) setOpen(false); }, [route]);

  if (!via) return null;
  if (!hasChoice(route)) return <span className={"chip hubchip" + (route?.pinned ? " pinned" : "")} title={"Messages go through hub " + hubName(hubs, via) + standIn(route, hubs, who)}>{routeLabel(route, hubs)}</span>;
  return (
    <>
      <button ref={btn} type="button" className={"chip hubchip pick" + (open ? " on" : "") + (route!.pinned ? " pinned" : "")}
        title={threadOf(peer) !== null ? "Choose the hub that goes first for the main chat and all threads with " + who + standIn(route, hubs, who) : "Choose the hub your messages go through first" + standIn(route, hubs, who)} aria-haspopup="menu" aria-expanded={open}
        onClick={(e) => { e.stopPropagation(); setOpen((o) => !o); }}>
        {routeLabel(route, hubs)}<Icon name="expand_more" />
      </button>
      {open ? (
        <div className="pop hubpop" ref={pop} role="menu" aria-label="Send through" style={{ left: pos.x, top: pos.y }} onClick={(e) => e.stopPropagation()}>
          <div className="pop-h">Send through</div>
          <Choices peer={peer} route={route!} who={who} onDone={() => setOpen(false)} />
        </div>
      ) : null}
    </>
  );
}

/** Android: the bottom sheet "Send through…" opens. */
export function HubSheet({ peer, route, who, onClose }: { peer: string; route: SendRoute; who: string; onClose: () => void }) {
  return (
    <>
      <div className="sheet-scrim" onClick={onClose} />
      <div className="sheet" role="menu" aria-label="Send through">
        <div className="grip" />
        <h4>Send through</h4>
        <Choices peer={peer} route={route} who={who} onDone={onClose} />
      </div>
    </>
  );
}
