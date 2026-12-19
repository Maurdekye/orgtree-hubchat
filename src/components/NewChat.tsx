// New chat: the To: field takes @net:slug, slug or a bare id and resolves it
// live against the directory. Starting a chat only opens it; nothing is sent
// until you write.
import { useEffect, useState, type ReactNode } from "react";
import { api, type Contact, type FeedHit, type FeedSearch, type Resolved } from "../api";
import { FEED_NAME_MAX, FEED_NAME_TOO_LONG, feedCreateView, newChatFeeds } from "../lib/feedList";
import { feedOpenFailText } from "../lib/feedRefs";
import { useFeedPicture, useOnScreen } from "../lib/pictures";
import { errText } from "../lib/native";
import { toast } from "../lib/toast";
import { Icon } from "../lib/icons";
import { displayName, kindInfo, kindOf, presence, viaHub } from "../lib/peers";
import { useSnap } from "../lib/store";
import { ContactRow, isLinkWaiting, listed } from "./Directory";
import { scanSetup } from "../lib/setup";
import { Addr, FeedAvatar, Modal, ModalHead, PeerAvatar, pressKeys, usePlatform, useSeenTick } from "./ui";
import { contactOf } from "../lib/chatkey";

export function useResolve(q: string): Resolved | null {
  const [r, setR] = useState<Resolved | null>(null);
  useEffect(() => {
    if (!q.trim()) { setR(null); return; }
    let live = true;
    const t = setTimeout(() => { api.resolve(q).then((x) => { if (live) setR(x); }, () => {}); }, 180);
    return () => { live = false; clearTimeout(t); };
  }, [q]);
  return q.trim() ? r : null;
}

export function NewChatInput({ q, setQ, onEnter }: { q: string; setQ: (v: string) => void; onEnter: () => void }) {
  const platform = usePlatform();
  const input = <input id="nc-q" autoFocus value={q} placeholder="address or id" autoComplete="off" autoCapitalize="off" spellCheck={false}
    onChange={(e) => setQ(e.target.value)} onKeyDown={(e) => { if (e.key === "Enter") onEnter(); }} />;
  if (platform === "android") return <label className="to-field"><span className="pre">@net:</span>{input}</label>;
  return (
    <>
      <label className="input" style={{ height: 44 }}><span className="pre">@net:</span>{input}</label>
      <div className="help" style={{ margin: "8px 2px 4px" }}>Type the address someone gave you, like <span className="mono">research.alex.a3f9c1</span>, or just their id.</div>
    </>
  );
}

// ---------------------------------------------------------------- feeds (Mail hub feeds, design 5.2, mockup section 6)

/** The feeds on your hubs whose slug or display name starts with what was typed (B1's `findFeeds`), asked a moment
 *  after typing stops, as the address lookup is. A leading `#` is the slug's mark. */
function useFeedSearch(q: string): FeedSearch | null {
  const [r, setR] = useState<{ q: string; found: FeedSearch } | null>(null);
  const qq = q.trim().replace(/^#/, "");
  useEffect(() => {
    if (!qq) return;
    let live = true;
    const t = setTimeout(() => { api.findFeeds(qq).then((found) => { if (live) setR({ q: qq, found }); }, () => {}); }, 180);
    return () => { live = false; clearTimeout(t); };
  }, [qq]);
  return qq && r?.q === qq ? r.found : null;
}

/** A feed found: its hexagon (with its badge when it is in your list), its name or #slug, then its #slug and hub. The
 *  Directory lists feeds with this same row, the hub as its chip there (`hubChip`), as a contact's row shows it. */
export function FeedHitRow({ h, hub, quiet, onOpen, hubChip }: { h: FeedHit; hub: string; quiet?: boolean; onOpen: () => void; hubChip?: ReactNode }) {
  const platform = usePlatform();
  // a feed that isn't in your list: its picture by the hub's picture_at, asked once the row is on screen (K68)
  const [row, setRow] = useState<HTMLDivElement | null>(null);
  const onScreen = useOnScreen(h.listed ? null : row);
  const src = useFeedPicture(h.key, h.picture, h.listed ? undefined : { at: h.picture_at, onScreen });
  return (
    <div ref={setRow} className="nc-row nc-feed" role="button" tabIndex={0} onClick={onOpen} onKeyDown={pressKeys(onOpen)}>
      <FeedAvatar name={h.name} slug={h.slug} size={platform === "android" ? 52 : 40} src={src} state={h.listed ? h.state : null} quiet={quiet} />
      <div className="t"><div className="t1">{h.name || "#" + h.slug}</div><div className="t2">{hubChip ? <>#{h.slug} {hubChip}</> : <>#{h.slug} · {hub}</>}</div></div>
    </div>
  );
}

/** Open a feed found (New chat, the Directory): inspected, as opening a feed does everywhere; what went wrong as a toast. */
export function openFeedHit(h: FeedHit, hubName: (url: string) => string, onOpenFeed?: (key: string) => void): void {
  void api.openFeed(h.hub, h.slug).then((res) => {
    if (res.result === "opened") onOpenFeed?.(res.feed.key);
    else toast(res.result === "missing" ? "#" + h.slug + " isn't on " + hubName(h.hub) + " any more." : feedOpenFailText(res));
  }, (e) => toast(errText(e)));
}

/** The create step (design 5.2, mockup 6): the name with the slug it gets under it, the Hub (a dropdown of the hubs you
 *  are connected to that support feeds, set to the first; a plain label for one), the warning line naming it, Cancel
 *  and Create. Create looks the slug up on that hub first: one that exists is offered to open instead; otherwise the
 *  empty feed opens there (`openFeed` with create and the name: the first post creates it, with the name). */
function FeedCreateStep({ initial, taken: found, onCancel, onOpenFeed }: { initial: string; /** the feeds New chat found: the Hub starts on one without this slug (K34) */ taken: readonly FeedHit[]; onCancel: () => void; onOpenFeed?: (key: string) => void }) {
  const platform = usePlatform();
  const hubs = useSnap().state?.hubs || [];
  const [name, setName] = useState(initial);
  const [chosen, setChosen] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [taken, setTaken] = useState<{ hub: string; slug: string; name: string } | null>(null);
  const v = feedCreateView(name, hubs, chosen, found);
  useEffect(() => {
    const k = (e: KeyboardEvent) => { if (e.key === "Escape") { e.preventDefault(); onCancel(); } };
    window.addEventListener("keydown", k);
    return () => window.removeEventListener("keydown", k);
  }, [onCancel]);
  const opened = (key: string) => { onCancel(); onOpenFeed?.(key); };
  const create = async () => {
    if (!v.can || !v.hub || busy) return;
    setBusy(true);
    try {
      const found = await api.resolveFeed(v.hub.url, v.slug);
      if (found.result === "opened") { setTaken({ hub: v.hub.url, slug: v.slug, name: v.hub.name }); return; }
      if (found.result === "unavailable") { toast(found.reason); return; }
      if (found.result === "gone") { toast("#" + v.slug + " was removed from " + v.hub.name + " and can't be used again."); return; }
      const res = await api.openFeed(v.hub.url, v.slug, true, v.name);
      if (res.result === "opened") opened(res.feed.key); else toast(res.result === "unavailable" ? res.reason : "#" + v.slug + " can't be created on " + v.hub.name + ".");
    } catch (e) { toast(errText(e)); } finally { setBusy(false); }
  };
  const openTaken = async () => {
    if (!taken) return;
    try {
      const res = await api.openFeed(taken.hub, taken.slug);
      if (res.result === "opened") opened(res.feed.key);
      else toast(res.result === "missing" ? "#" + taken.slug + " isn't on " + taken.name + " any more." : feedOpenFailText(res));
    } catch (e) { toast(errText(e)); }
  };
  const body = taken ? (
    <p>A feed named <b>#{taken.slug}</b> already exists on {taken.name}. Open it instead?</p>
  ) : (
    <>
      <div className="field">
        <label className="lbl" htmlFor="fc-name">Name</label>
        <label className="input"><input id="fc-name" autoFocus value={name} maxLength={FEED_NAME_MAX} onChange={(e) => setName(e.target.value)} autoComplete="off" spellCheck={false}
          onKeyDown={(e) => { if (e.key === "Enter") { e.preventDefault(); void create(); } }} /></label>
        {v.hint ? <div className={"help" + (v.slug && v.hint !== FEED_NAME_TOO_LONG ? "" : " bad")}>{v.slug && v.hint !== FEED_NAME_TOO_LONG ? <>Its id will be <span className="mono">#{v.slug}</span>. The id never changes; the name can.</> : v.hint}</div> : null}
      </div>
      <div className="field">
        <label className="lbl" htmlFor="fc-hub">Hub</label>
        {v.pick
          ? <label className="input"><select id="fc-hub" value={v.hub?.url ?? ""} onChange={(e) => setChosen(e.target.value)}>{v.hubs.map((h) => <option key={h.url} value={h.url}>{h.name}</option>)}</select></label>
          : <div className="feed-create-hub">{v.hub?.name ?? ""}</div>}
      </div>
      <div className="feed-warn">{v.warning}</div>
    </>
  );
  const acts = taken
    ? <><button className="btn ghost" onClick={() => setTaken(null)}>Back</button><button className="btn primary" onClick={() => void openTaken()}>Open it</button></>
    : <><button className="btn ghost" onClick={onCancel}>Cancel</button><button className="btn primary" disabled={!v.can || busy} onClick={() => void create()}>Create</button></>;
  if (platform === "android") {
    return (
      <>
        <div className="sheet-scrim" onClick={onCancel} />
        <div className="dialog feed-create" role="dialog" aria-modal="true" aria-labelledby="fc-title"><h4 id="fc-title">Create a feed</h4>{body}<div className="acts">{acts}</div></div>
      </>
    );
  }
  // `confirm` lets the desktop's Escape close this step alone, not New chat behind it (Desktop.tsx)
  return (
    <Modal onClose={onCancel} className="confirm feed-create">
      <ModalHead title="Create a feed" />
      <div className="modal-b">{body}</div>
      <div className="modal-f">{acts}</div>
    </Modal>
  );
}

/** New chat's feed part (design 5.2): the feeds found, under their own heading, each with its #slug and hub, and, for
 *  a slug none of them has, one "Create #slug…" entry that opens the create step. Opening a feed adds it to your list
 *  as inspected; it never subscribes you. */
function FeedResults({ q, onOpenFeed }: { q: string; onOpenFeed?: (key: string) => void }) {
  const snap = useSnap();
  const hubs = snap.state?.hubs || [];
  const found = useFeedSearch(q);
  const [creating, setCreating] = useState<string | null>(null);
  const view = newChatFeeds(q, found?.hits ?? [], hubs);
  const hubName = (url: string) => hubs.find((h) => h.url === url)?.name ?? url;
  const open = (h: FeedHit) => openFeedHit(h, hubName, onOpenFeed);
  if (!found && !view.create) return null;
  const c = view.create;
  return (
    <>
      <div className="nc-sec">Feeds</div>
      {view.hits.map((h) => <FeedHitRow key={h.key} h={h} hub={hubName(h.hub)} quiet={snap.feeds.find((x) => x.key === h.key)?.references_only === true} onOpen={() => open(h)} />)}
      {found?.unavailable.map((u) => <div key={u.hub} className="help">{hubName(u.hub)}: {u.reason}</div>)}
      {c ? (
        <button type="button" className="nc-row nc-feed-create" disabled={!!c.off} title={c.off ?? undefined} onClick={() => setCreating(c.name)}>
          <span className="nc-feed-add"><Icon name="add" /></span><div className="t"><div className="t1">{c.label}</div>{c.off ? <div className="t2">{c.off}</div> : null}</div>
        </button>
      ) : null}
      {creating !== null ? <FeedCreateStep initial={creating} taken={found?.hits ?? []} onCancel={() => setCreating(null)} onOpenFeed={onOpenFeed} /> : null}
    </>
  );
}

export function NewChatResults(props: { q: string; r: Resolved | null; onOpen: (address: string) => void; onInfo?: (address: string) => void; onDirectory: () => void; /** a feed was opened (inspected): show it (the layout's, B3) */ onOpenFeed?: (key: string) => void }) {
  // the address part is as it always was; the feeds follow it once something is typed
  return <><AddressResults {...props} />{props.q.trim() ? <FeedResults q={props.q} onOpenFeed={props.onOpenFeed} /> : null}</>;
}

function AddressResults({ q, r, onOpen, onInfo, onDirectory }: { q: string; r: Resolved | null; onOpen: (address: string) => void; onInfo?: (address: string) => void; onDirectory: () => void }) {
  const snap = useSnap();
  const platform = usePlatform();
  const hubs = snap.state?.hubs || [];
  const up = hubs.filter((h) => h.state === "connected");
  const down = hubs.filter((h) => h.state !== "connected" && h.state !== "disabled");
  const names = (l: typeof hubs) => l.map((h, i) => <span key={h.url}>{i ? " and " : ""}<b style={{ display: "inline" }}>{h.name}</b></span>);
  // (a thread's summary is its contact's chat too: lib/chatkey.ts)
  const started = (a: string) => snap.chats.some((c) => contactOf(c.peer) === a);
  // the Directory's own list and counts (no waiting link addresses, not you)
  const everyone = listed(snap.directory, snap.state?.me?.address);
  const onlineN = everyone.filter((c) => presence(c, hubs).state === "online").length;
  useSeenTick(everyone.some((c) => presence(c, hubs).ticks));

  // a contact is the Directory's own row here too (symmetry audit ux05 S3/S4): its about line, a chip per hub, its menu
  const row = (c: Contact) => <ContactRow key={c.address} c={c} hubs={hubs} onOpen={onOpen} onInfo={onInfo} />;

  if (!q.trim()) {
    // the newest four CONTACTS, each once, whichever of their chats was the newest
    const recent = [...new Set(snap.chats.map((c) => contactOf(c.peer)))].slice(0, 4);
    return (
      <>
        {recent.length ? <div className="nc-sec">Recent</div> : null}
        {recent.map((a) => { const ct = snap.byAddr.get(a); return ct ? row(ct) : null; })}
        <div className="nc-sec">Directory</div>
        <div className={platform === "android" ? "" : "dir-chips"}>
          {platform === "android"
            ? <>
              <div className="li" onClick={onDirectory} role="button" tabIndex={0} onKeyDown={pressKeys(onDirectory)}><Icon name="contacts" /><div className="t"><div className="t1">Browse the directory</div><div className="t2">{everyone.length} on your hubs · {onlineN} online</div></div><Icon name="chevron_right" className="chev" /></div>
              <div className="li" onClick={() => void scanSetup()} role="button" tabIndex={0} onKeyDown={pressKeys(() => void scanSetup())}><Icon name="qr" /><div className="t"><div className="t1">Scan setup code</div><div className="t2">From Orgtree</div></div><Icon name="chevron_right" className="chev" /></div>
            </>
            : <button className="btn" onClick={onDirectory}><Icon name="contacts" />Browse everyone on your hubs <span className="dim" style={{ fontWeight: 400 }}>{everyone.length} people and agents · {onlineN} online</span></button>}
        </div>
        <div className="nc-msg"><Icon name="at" /><div><b>Or type an address</b>Someone may give you theirs, or click an <span className="mono">@net:</span> link in any message.</div></div>
      </>
    );
  }
  if (!r) return <div className="nc-msg"><span className="spin" /><div>Looking it up…</div></div>;
  if (!r.valid) return <div className="nc-msg"><Icon name="error_outline" /><div><b>That is not an address</b>Addresses use a–z, 0–9, dots, “_” and “-”, like <span className="mono">maya.e71f2b</span>.</div></div>;
  if (r.is_me) return <div className="nc-msg"><Icon name="person" /><div><b>That's you</b>Share this address so others can reach you.</div></div>;
  if (r.exact) {
    const c = r.exact; const p = presence(c, hubs); const k = kindInfo(kindOf(c)); const h = viaHub(c, hubs);
    return (
      <>
        <div className="nc-card">
          <PeerAvatar address={c.address} c={c} hubs={hubs} size={platform === "android" ? 52 : 48} />
          <div className="t">
            <div className="t1">{displayName(c, c.address)} <span className={"chip " + k.cls}><Icon name={k.icon} />{platform === "android" ? k.short : k.label}</span></div>
            <div className="t2"><Addr a={c.address} net /></div>
            <div className="t3"><span className={"ptext p-" + p.state}>{p.text}</span>{h ? <span>· {c.hubs.length > 1 ? "on hubs " + c.hubs.map((u) => hubs.find((x) => x.url === u)?.name || u).join(", ") : "on hub " + h.name}</span> : null}</div>
          </div>
          {platform === "desktop" ? <button className="btn primary" onClick={() => onOpen(c.address)}>{started(c.address) ? "Open chat" : "Start chat"}</button> : null}
        </div>
        {platform === "android" ? <div style={{ padding: "4px 16px 8px" }}><button className="btn primary block" onClick={() => onOpen(c.address)}>{started(c.address) ? "Open chat" : "Start chat"}</button></div> : null}
      </>
    );
  }
  const matches = r.matches.filter((c) => !isLinkWaiting(c));
  if (matches.length) {
    return (
      <>
        <div className="nc-sec">On your hubs</div>
        {matches.map(row)}
        {matches.length > 1 ? <div className={"help" + (platform === "android" ? " pad" : "")} style={{ margin: platform === "android" ? undefined : "8px 4px" }}>Several share the id <b>{r.address}</b>: the tag after the dot tells them apart.</div> : null}
      </>
    );
  }
  // nothing by address: offer directory entries whose name or address starts with it
  const qq = r.address;
  const near = qq.length >= 2 ? everyone.filter((c) => c.address.startsWith(qq) || displayName(c, c.address).toLowerCase().split(/\s+/).some((w) => w.startsWith(qq))).slice(0, 6) : [];
  if (near.length) {
    return (
      <>
        <div className="nc-sec">On your hubs</div>
        {near.map(row)}
        <div className={"help" + (platform === "android" ? " pad" : "")} style={{ margin: platform === "android" ? "10px 0" : "10px 4px" }}>
          Not who you mean? <button className="link" onClick={() => onOpen(r.address)}>Start a chat with {r.address} anyway</button>
        </div>
      </>
    );
  }
  return (
    <div className={"nc-msg" + (down.length ? " warn" : "")}>
      <Icon name={down.length ? "warning" : "search"} />
      <div>
        <b>No one with that address on {up.length ? names(up) : "your hubs"}</b>
        {up.length ? <>Searched the directories of {names(up)}. </> : <>None of your hubs is connected, so nothing could be checked. </>}
        {down.length ? <>{names(down)} can't be reached right now. </> : null}
        You can start the chat anyway: if no hub knows <span className="mono">{r.address}</span>, your message fails visibly and you can retry or delete it.
        <div><button className="btn" onClick={() => onOpen(r.address)}>Start chat anyway</button></div>
      </div>
    </div>
  );
}
