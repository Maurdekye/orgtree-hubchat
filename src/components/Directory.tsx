// Directory: everyone on all your hubs in one merged list, online first, then
// busy, then Do not disturb (Mail hub 2.3.0), then seen in the last 7 days,
// then the rest. Filters:
// the hub's address kinds (people, orgs, chats) and, with several hubs, the hub.
// Feeds (the user's request 2026-12-19 14:15:55Z): a Feeds chip after the kinds lists the feeds on your hubs instead
// of contacts, and All ends with them: each hub's list (`findFeeds`, the search New chat and `#` use; with nothing
// typed it browses) asked once per visit and once per typed pause, never per row. Typing narrows what the visit has at
// once, by any part of a name (lib/directoryFeeds.ts); the hub's search adds what lies past a hub's first page. A hub
// without feeds adds nothing; a hub with feeds that didn't answer is named with why, as New chat names it.
import { useEffect, useMemo, useRef, useState } from "react";
import { api, type Contact, type FeedHit, type FeedSearch, type HubStatus } from "../api";
import { dirFeedRows, feedsCountLine, mergeFeedHits, unansweredFeedHubs } from "../lib/directoryFeeds";
import { knownHubs } from "../lib/hubchips";
import { Icon } from "../lib/icons";
import { displayName, kindBase, kindOf, lastAround, presence, type KindBase } from "../lib/peers";
import { useSnap } from "../lib/store";
import { useHubChipsFit } from "../lib/useHubChipsFit";
import { HubChips } from "./HubChips";
import { HubHelpLink } from "./HubHelp";
import { chatMenu } from "./ChatList";
import { FeedHitRow, openFeedHit } from "./NewChat";
import { Addr, KindGlyph, Modal, ModalHead, PeerAvatar, pressKeys, usePlatform, useSeenTick } from "./ui";

type KindF = "all" | KindBase | "feeds";

/** The feeds on your hubs while `on`: `browse`, each hub's first page (`findFeeds("")`, once per visit), and `seen`,
 *  that with the hits of the hub's search for what is typed (a moment after typing stops, as New chat asks; the same
 *  text is asked once per visit), merged by key. */
function useDirectoryFeeds(q: string, on: boolean): { browse: FeedSearch | null; seen: FeedHit[] } {
  const [browse, setBrowse] = useState<FeedSearch | null>(null);
  const [seen, setSeen] = useState<FeedHit[]>([]);
  const asked = useRef(new Set<string>());
  const qq = q.trim().replace(/^#/, "").toLowerCase();
  const browsed = browse !== null;
  useEffect(() => {
    if (!on || browsed) return;
    let live = true;
    api.findFeeds("").then((found) => { if (live) { setBrowse(found); setSeen((s) => mergeFeedHits(found.hits, s)); } }, () => {});
    return () => { live = false; };
  }, [on, browsed]);
  useEffect(() => {
    if (!on || !qq || asked.current.has(qq)) return;
    const t = setTimeout(() => {
      asked.current.add(qq);
      api.findFeeds(qq).then((found) => setSeen((s) => mergeFeedHits(s, found.hits)), () => {});
    }, 180);
    return () => clearTimeout(t);
  }, [qq, on]);
  return { browse: on ? browse : null, seen: on ? seen : [] };
}

/** What a device waiting to be linked says about itself (src-tauri/src/link.rs). */
const LINK_WAITING = "Waiting to be linked to a Hubchat identity";
/** A throwaway link-a-device address (`link.<tag>` with that about line), never
 *  a person; a real "link" with any other about line is listed as usual. */
export const isLinkWaiting = (c: Contact) => /^link\.[^.]+$/.test(c.address) && c.blurb === LINK_WAITING;
/** The directory as people see it: without you and without waiting link addresses. */
export const listed = (dir: Contact[], me: string | undefined) => dir.filter((c) => c.address !== me && !isLinkWaiting(c));

/** One contact as the Directory lists it: avatar, name, address, about line, one chip per hub that lists it (a hub
 *  that is not connected is dashed) and presence. New chat lists its contacts with this same row (symmetry audit
 *  ux05 S3/S4), so a contact reads the same wherever it is listed. Click, tap or Enter/Space opens its chat; a
 *  desktop right-click offers the chat menu. In Forward to the same row is picked instead (`pick`): its chips and
 *  presence stay, a check beside them shows when it is on, it says why when it cannot be (`off`, the words its chat
 *  shows in place of the message box), and it has no menu. */
export function ContactRow({ c, hubs, onOpen, onInfo, pick }: { c: Contact; hubs: HubStatus[]; onOpen: (address: string) => void; onInfo?: (address: string) => void; pick?: { on: boolean; off?: string } }) {
  const platform = usePlatform();
  const p = presence(c, hubs);
  const rowRef = useRef<HTMLDivElement>(null);
  const name = displayName(c, c.address);
  const kind = kindOf(c);
  const known = useMemo(() => knownHubs(c.hubs, hubs), [c.hubs, hubs]);
  const fitKey = name + "\0" + kind + "\0" + p.short + "\0" + (pick ? "1" : "0") + "\0" + known.map((h) => h.name).join("\0");
  const { mode, rWrap } = useHubChipsFit(rowRef, known, platform, fitKey);
  // names win over chips (user 2026-12-19 19:06Z): normal -> "+N" (all hubs) -> hidden before the name truncates
  const via = mode !== "none" ? <HubChips urls={c.hubs} hubs={hubs} mode={mode} /> : null;
  return (
    <div ref={rowRef} className={"nc-row dir-row" + (via ? "" : " via-off") + (pick ? " pick" + (pick.on ? " on" : "") + (pick.off ? " off" : "") : "")} data-pick={pick ? c.address : undefined}
      onClick={() => { if (!pick?.off) onOpen(c.address); }} role={pick ? "checkbox" : "button"} aria-checked={pick ? pick.on : undefined} aria-disabled={pick?.off ? true : undefined}
      title={pick?.off} tabIndex={0} onKeyDown={pressKeys(() => { if (!pick?.off) onOpen(c.address); })}
      onContextMenu={platform === "desktop" && !pick ? (e) => chatMenu(e, c.address, onOpen, onInfo, "Message") : undefined}>
      <PeerAvatar address={c.address} c={c} hubs={hubs} size={platform === "android" ? 44 : 40} />
      <div className="t">
        <div className="t1"><span className="nm">{name}</span> <KindGlyph kind={kind} /></div>
        <div className="t2" title={c.address}><Addr a={c.address} /></div>
        {pick?.off ? <div className="t3 pick-why">{pick.off}</div> : c.blurb ? <div className="t3" title={c.blurb}>{c.blurb}</div> : null}
        {platform === "android" && via ? <div className="via">{via}</div> : null}
      </div>
      {platform === "desktop" && via ? <div className="via">{via}</div> : null}
      <div className={"r" + (rWrap ? " r-wrap" : "")}><span>{p.short}</span></div>
      {pick ? <span className="pick-mark" aria-hidden="true">{pick.on ? <Icon name="check_circle" /> : null}</span> : null}
    </div>
  );
}

export function Directory({ onOpen, onOpenFeed, onClose, onBack, onInfo }: { onOpen: (address: string) => void; onOpenFeed?: (key: string) => void; onClose?: () => void; onBack?: () => void; onInfo?: (address: string) => void }) {
  const snap = useSnap();
  const platform = usePlatform();
  const hubs = snap.state?.hubs || [];
  const me = snap.state?.me;
  const [q, setQ] = useState("");
  const [kf, setKf] = useState<KindF>("all");
  const [hub, setHub] = useState<string>("all");

  const all = listed(snap.directory, me?.address);
  const hasSystem = all.some((c) => kindBase(c) === "system") || kf === "system";
  const hasCustom = all.some((c) => kindBase(c) === "custom") || kf === "custom";
  const qq = q.trim().toLowerCase();
  const fx = useDirectoryFeeds(q, kf === "all" || kf === "feeds");
  // a hub chip is one saved address; its feeds are its hub's, by id
  const hubId = hub === "all" ? null : hubs.find((h) => h.url === hub)?.hub_id ?? "\u0000";
  const feeds = dirFeedRows(fx.seen, q, hubId);
  const unanswered = fx.browse ? unansweredFeedHubs(fx.browse.unavailable, hubs).filter((u) => !hubId || hubs.find((h) => h.url === u.hub)?.hub_id === hubId) : [];
  const shown = all.filter((c) => {
    if (kf === "feeds") return false;
    if (kf !== "all" && kindBase(c) !== kf) return false;
    if (hub !== "all" && !c.hubs.includes(hub)) return false;
    if (qq && !(displayName(c, c.address).toLowerCase().includes(qq) || c.address.includes(qq) || c.blurb.toLowerCase().includes(qq))) return false;
    return true;
  });
  const week = Date.now() - 7 * 864e5;
  const live = (c: Contact) => presence(c, hubs).state;
  const byName = (a: Contact, b: Contact) => displayName(a, a.address).localeCompare(displayName(b, b.address));
  const online = shown.filter((c) => live(c) === "online").sort(byName);
  const busy = shown.filter((c) => live(c) === "busy").sort(byName);
  const dnd = shown.filter((c) => live(c) === "dnd").sort(byName);
  const rest = shown.filter((c) => live(c) !== "online" && live(c) !== "busy" && live(c) !== "dnd");
  useSeenTick(shown.some((c) => presence(c, hubs).ticks));
  const recent = rest.filter((c) => lastAround(c) >= week).sort((a, b) => lastAround(b) - lastAround(a));
  const quiet = rest.filter((c) => lastAround(c) < week).sort((a, b) => lastAround(b) - lastAround(a) || byName(a, b));
  const onlineCount = all.filter((c) => live(c) === "online").length;

  const row = (c: Contact) => <ContactRow key={c.address} c={c} hubs={hubs} onOpen={onOpen} onInfo={onInfo} />;
  const sec = (title: string, l: Contact[]) => (l.length ? <><div className="nc-sec">{title} · {l.length}</div>{l.map(row)}</> : null);
  const hubName = (url: string) => hubs.find((h) => h.url === url)?.name ?? url;
  const feedChip = (url: string) => { const h = hubs.find((x) => x.url === url); return <span className={"chip hubchip" + (!h || h.state === "connected" ? "" : " stale")}>{hubName(url)}</span>; };
  const feedSec = feeds.length || unanswered.length ? (
    <><div className="nc-sec">Feeds · {feeds.length}</div>
      {feeds.map((h) => <FeedHitRow key={h.key} h={h} hub={hubName(h.hub)} hubChip={feedChip(h.hub)} quiet={snap.feeds.find((x) => x.key === h.key)?.references_only === true} onOpen={() => openFeedHit(h, hubName, onOpenFeed)} />)}
      {unanswered.map((u) => <div key={u.hub} className="help">{u.name}: {u.reason}</div>)}</>
  ) : null;

  const fchip = (k: KindF, label: string) => <button key={k} className={"fchip" + (kf === k ? " on" : "")} onClick={() => setKf(k)}>{label}</button>;
  const hchip = (u: string, label: string) => <button key={u} className={"fchip hubf" + (hub === u ? " on" : "")} onClick={() => setHub(u)}>{label}</button>;
  const filters = (
    <>
      {fchip("all", "All")}{fchip("person", "People")}{fchip("org", "Orgs")}{fchip("agent", "Agents")}{hasSystem ? fchip("system", "Systems") : null}{hasCustom ? fchip("custom", "Other") : null}{fchip("feeds", "Feeds")}
      {hubs.length > 1 ? <><span className="fsep" />{platform === "desktop" ? <span className="flabel">Hubs</span> : null}{hchip("all", platform === "android" ? "All hubs" : "All")}{hubs.map((h) => hchip(h.url, h.name))}</> : null}
    </>
  );
  const stale = hubs.filter((h) => h.state !== "connected");
  const body = (
    <>
      {!hubs.length ? <div className={platform === "android" ? "empty" : "list-empty"}><b>No hubs</b>Add a hub to see who is on it.<div className="hubhelp-cta"><HubHelpLink label="Don't have a mail hub?" /></div></div> : null}
      {stale.map((h) => (
        <div key={h.url} className="note-card warn" style={{ margin: platform === "android" ? "6px 20px 10px" : "0 0 10px" }}>
          <Icon name="cloud_off" /><div><b>{h.state === "disabled" ? h.name + " is disabled on this device." : "Can't reach " + h.name + "."}</b> Its part of the list may be out of date; status is unknown for anyone only on {h.name}. {h.state !== "disabled" ? <HubHelpLink /> : null}</div>
        </div>
      ))}
      {sec("Online now", online)}{sec("Busy now", busy)}{sec("Do not disturb", dnd)}{sec("Seen in the last 7 days", recent)}{sec("Not seen in over 7 days", quiet)}
      {feedSec}
      {hubs.length && kf === "feeds" && fx.browse && !feeds.length && !unanswered.length ? (
        <div className={platform === "android" ? "empty" : "list-empty"}>{qq || hub !== "all" ? <><b>No feeds match</b>Try another filter.</> : <><b>No feeds on your hubs yet</b>Create one in New chat.</>}</div>
      ) : null}
      {hubs.length && kf !== "feeds" && !shown.length && !feeds.length ? (
        <div className={platform === "android" ? "empty" : "list-empty"}>{qq || kf !== "all" || hub !== "all" ? <><b>No one matches</b>Try another filter, or type a full address in New chat.</> : <><b>No one else is on your hubs yet</b>Share your address so people and agents can reach you.</>}</div>
      ) : null}
    </>
  );
  const sub = kf === "feeds" ? (fx.browse ? feedsCountLine(fx.browse.hits.length, hubs.length) : "…") : all.length + " on your " + (hubs.length > 1 ? hubs.length + " hubs" : "hub") + " · " + onlineCount + " online";
  const search = <input autoFocus={platform === "desktop"} value={q} onChange={(e) => setQ(e.target.value)} placeholder={platform === "android" ? "Search everyone" : "Search everyone by name, address or about"} autoComplete="off" autoCapitalize="off" spellCheck={false} />;

  if (platform === "android") {
    return (
      <div className="scr">
        <div className="appbar flat">
          <button className="icon-btn" onClick={onBack} aria-label="Back"><Icon name="back" /></button>
          <div className="title">Directory<span className="sub">{sub}</span></div>
        </div>
        <label className="to-field"><span className="pre"><Icon name="search" /></span>{search}</label>
        <div className="fchips dir-f">{filters}</div>
        <div className="scr-body">{body}</div>
      </div>
    );
  }
  return (
    <Modal onClose={onClose!} className="dir1">
      <ModalHead title={<>Directory <span className="dim" style={{ fontSize: 13, fontWeight: 400 }}>Everyone on your hubs · {sub}</span></>} onClose={onClose} />
      <div className="dir-tools">
        <label className="input"><Icon name="search" />{search}</label>
        <div className="filters">{filters}</div>
      </div>
      <div className="dir-list scroll">{body}</div>
    </Modal>
  );
}
