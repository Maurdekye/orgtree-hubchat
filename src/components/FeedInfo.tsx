// A feed's info (Feeds B3; design 5.3 "Info panel" and "Subscribers", mockup 3): the display name and the picture, each
// with who last changed it and when, the #slug, the hub, that everyone on the hub can read it, the subscribers (contact
// rows, a click opens that contact's info), the files, and Copy link, Copy mention and Remove from list. Desktop: the
// panel beside the feed (as Contact info); Android: the screen over it. Laid out as ContactInfo is (UX symmetry).
import { useCallback, useEffect, useMemo, useState, type ReactNode } from "react";
import { api, type Contact, type Feed, type FeedFilesPage, type FeedSubscribers, type Message } from "../api";
import { Icon, type IconName } from "../lib/icons";
import { closeMenu } from "../lib/ctxmenu";
import { copyText, errText } from "../lib/native";
import { fullWhen } from "../lib/format";
import { displayName, hubName } from "../lib/peers";
import { onFeedChange, useSnap } from "../lib/store";
import { toast } from "../lib/toast";
import { feedTitle } from "../lib/feedview";
import { postMessage } from "../lib/feedpost";
import { seedFeedPicture, useFeedPicture } from "../lib/pictures";
import { ContactFile } from "./ContactFile";
import { ContactRow } from "./Directory";
import { PictureModal } from "./ThreadPictureModal";
import { usePlatform } from "./ui";

/** A feed's own actions, for the info panel and Android's feed menu: Copy link, Copy mention, Remove from list (asks
 *  first when subscribed; `removed` runs once it is out of the list). Stand-ins until the list's shared feed entries
 *  (piece B2) are on the team branch: then these come from there. */
export function feedActions(f: Feed, removed: () => void): { id: "link" | "mention" | "remove"; label: string; icon: IconName; bad?: boolean; run: () => void }[] {
  return [
    { id: "link", label: "Copy link", icon: "link", run: () => void copyText(f.link, "Link copied") },
    { id: "mention", label: "Copy mention", icon: "copy", run: () => void copyText(f.mention, "Mention copied") },
    { id: "remove", label: "Remove from list", icon: "delete", bad: true, run: () => {
      if (f.state === "subscribed" && !window.confirm("Remove " + feedTitle(f) + " from your list? This also unsubscribes you, on all your devices.")) return;
      api.feedRemoveFromList(f.key).then(removed, (e) => toast(errText(e)));
    } },
  ];
}

/** Stand-in for B2's FeedAvatar (ui.tsx on feeds-hc-list-opus/list), with its props, until it is on the team branch:
 *  the picture when there is one, else the initials. */
export function FeedMark({ name, slug, size, src }: { name: string | null; slug: string; size: number; src?: string | null }) {
  const s = (name || slug).replace(/[^\p{L}\p{N}]+/gu, " ").trim().split(/\s+/);
  const initials = ((s[0]?.[0] ?? "") + (s[1]?.[0] ?? "")).toUpperCase() || "#";
  return (
    <span className="av k-feed feed-av-standin" style={{ width: size, height: size, fontSize: Math.round(size / 3) }} aria-hidden="true">
      {src ? <img className="feed-pic" src={src} alt="" /> : initials}
    </span>
  );
}

/** "Changed by <name> · <when>" under the name or the picture; nothing when it was never set. */
function changedLine(by: string | null, at: string | null, nameOf: (a: string) => string): string | null {
  if (!at) return null;
  const when = fullWhen(Date.parse(at));
  return by ? "Changed by " + nameOf(by) + " · " + when : "Changed " + when;
}

/** `onClose`: desktop closes the panel, Android goes back to the feed. `onContactInfo`: a subscriber's row. `onShowPost`:
 *  a file's "Show in chat", in the feed. */
export function FeedInfo({ feedKey: key, onClose, onContactInfo, onShowPost }: { feedKey: string; onClose: () => void; onContactInfo: (address: string) => void; onShowPost: (id: string) => void }) {
  const platform = usePlatform();
  const snap = useSnap();
  const owner = snap.state?.me?.address ?? "";
  const hubs = snap.state?.hubs || [];
  useEffect(() => () => { closeMenu(); }, [key, owner]);
  const f: Feed | null = snap.feeds.find((x) => x.key === key) ?? null;
  const hub = f ? hubName(hubs, f.hub) : "";
  const nameOf = useCallback((a: string) => displayName(snap.byAddr.get(a), a), [snap.byAddr]);

  // the subscribers, a hub call: read when the panel opens and when your own state on the feed changes (subscribe,
  // unsubscribe), never on the feed's posts, reactions or removals (the contract: refresh on open, discard stale rows on
  // access changes); a page at a time. The files are local and follow every change of the feed.
  const [subs, setSubs] = useState<{ key: string; page: FeedSubscribers | null; error: string | null }>({ key, page: null, error: null });
  const [tick, setTick] = useState(0);
  const [retry, setRetry] = useState(0);
  useEffect(() => onFeedChange(key, () => setTick((t) => t + 1)), [key]);
  const access = f ? f.state + (f.gone ? "/gone" : "") + (f.unavailable ? "/unavailable" : "") : null;
  useEffect(() => {
    let live = true;
    api.feedSubscribers(key).then((page) => { if (live) setSubs({ key, page, error: null }); }, (e) => { if (live) setSubs({ key, page: null, error: errText(e) }); });
    return () => { live = false; };
  }, [key, access, retry]);
  const more = () => {
    const next = subs.page?.next; if (!next) return;
    api.feedSubscribers(key, next).then((p) => setSubs((s) => (s.key === key && s.page ? { key, page: { rows: [...s.page.rows, ...p.rows], count: p.count, next: p.next }, error: null } : s)), (e) => toast(errText(e)));
  };
  // the files: this device's stored posts with files, newest first (no hub call, nothing marked)
  const [files, setFiles] = useState<{ key: string; page: FeedFilesPage | null; error: string | null }>({ key, page: null, error: null });
  useEffect(() => {
    let live = true;
    api.feedFiles(key).then((page) => { if (live) setFiles({ key, page, error: null }); }, (e) => { if (live) setFiles({ key, page: null, error: errText(e) }); });
    return () => { live = false; };
  }, [key, tick]);
  const fileRows = useMemo(() => {
    const out: { m: Message; a: Message["attachments"][number] }[] = [];
    for (const p of files.page?.posts ?? []) { const m = postMessage(p, f?.hub ?? ""); for (const a of m.attachments) out.push({ m, a }); }
    return out;
  }, [files.page, f?.hub]);

  const picSrc = useFeedPicture(f?.key ?? null, f?.picture);
  const [picOpen, setPicOpen] = useState(false);
  useEffect(() => { setPicOpen(false); }, [key, owner]);
  // the display name's Change: in place, saved through the core (anyone who can post may set or clear it, design 4.1)
  const [editing, setEditing] = useState<string | null>(null);
  const saveName = () => {
    if (editing === null) return;
    const v = editing.trim();
    api.feedSetName(key, v ? v : null).then(() => setEditing(null), (e) => toast(errText(e)));
  };

  if (!f) return null;
  const subRows = (subs.key === key ? subs.page?.rows : null) ?? [];
  const count = subs.key === key ? subs.page?.count ?? null : null;
  const contactOf = (a: string): Contact => snap.byAddr.get(a) ?? ({ address: a, kind: "person", org_name: "", username: "", blurb: "", online: false, busy: false, last_seen: null, hubs: [f.hub], picture: null } as unknown as Contact);
  const nameLine = changedLine(f.name_by, f.name_at, nameOf), picLine = changedLine(f.picture_by, f.picture_at, nameOf);
  const canEdit = !f.gone && !f.unavailable;
  const note = (text: ReactNode) => <div className="dim" role="status" style={{ fontSize: 13 }}>{text}</div>;

  const nameSec = (
    <div className="info-sec feed-name">
      <h4 aria-level={2}>Name</h4>
      {editing !== null ? (
        <div className="addrbox">
          <input className="feed-name-in" value={editing} maxLength={48} autoFocus aria-label="Display name" placeholder={"#" + f.slug}
            onChange={(e) => setEditing(e.target.value)} onKeyDown={(e) => { if (e.key === "Enter") saveName(); if (e.key === "Escape") setEditing(null); }} />
          <button className="link" onClick={saveName}>Save</button>
        </div>
      ) : (
        <div className="addrbox"><span>{f.name ?? "#" + f.slug}</span>{canEdit ? <button className="link" onClick={() => setEditing(f.name ?? "")}>Change</button> : null}</div>
      )}
      {nameLine ? <div className="help">{nameLine}</div> : null}
    </div>
  );
  const picSec = (
    <div className="info-sec feed-picture">
      <h4 aria-level={2}>Picture</h4>
      <div className="feed-pic-row"><FeedMark name={f.name} slug={f.slug} size={48} src={picSrc} />{f.picture?.sha256 ? null : <span className="dim">None</span>}<span className="sp" />{canEdit ? <button className="link" onClick={() => setPicOpen(true)}>Change</button> : null}</div>
      {picLine ? <div className="help">{picLine}</div> : null}
    </div>
  );
  const body = (
    <>
      <div className="info-hero">
        <FeedMark name={f.name} slug={f.slug} size={96} src={picSrc} />
        <div className="name">{feedTitle(f)}</div>
        {f.name ? <div className="slug">#{f.slug}</div> : null}
        <span className="chip k-feed">Feed</span>
      </div>
      {nameSec}
      {picSec}
      <div className="info-sec"><h4 aria-level={2}>Id</h4><div className="addrbox"><span className="mono">#{f.slug}</span></div></div>
      <div className="info-sec">
        <h4 aria-level={2}>Hub</h4>
        <div style={{ fontSize: 13 }}>{hub}</div>
        <div className="help" style={{ marginTop: 6 }}>Everyone on {hub} can read it and post in it.</div>
      </div>
      <div className="info-sec feed-subs">
        <h4 aria-level={2}>Subscribers{count !== null ? " (" + count + ")" : ""}</h4>
        {subs.error && subs.key === key ? note(<>{subs.error} <button className="link" onClick={() => setRetry((t) => t + 1)}>Retry</button></>) : null}
        {subRows.map((r) => <ContactRow key={r.address + "/" + r.author_ref} c={contactOf(r.address)} hubs={hubs} onOpen={onContactInfo} onInfo={onContactInfo} />)}
        {subs.page?.next ? <button className="link" onClick={more}>Show more</button> : null}
        {!subs.error && subs.key === key && subs.page && !subRows.length ? note("Nobody is subscribed") : null}
      </div>
      <div className="info-sec">
        <h4 aria-level={2}>Files</h4>
        {files.error && files.key === key ? note(files.error) : null}
        {fileRows.map(({ a, m }) => <ContactFile key={owner + "/" + key + "/" + a.local_id} a={a} m={m} owner={owner} onShowMessage={(id) => onShowPost(id)} />)}
        {!files.error && files.key === key && files.page && !fileRows.length ? note("No files yet") : null}
      </div>
      <div className="info-sec feed-acts">
        {feedActions(f, onClose).map((a) => <button key={a.id} className={"btn sm" + (a.bad ? " bad" : "")} onClick={a.run}><Icon name={a.icon} />{a.label}</button>)}
      </div>
    </>
  );

  // the picture's Change: the thread picture's editor (a file, its square crop, Remove), through the core
  const picModal = picOpen ? (
    <PictureModal resetKey={owner + "/" + key} kind="feed" name={feedTitle(f)} mark={<FeedMark name={f.name} slug={f.slug} size={72} src={picSrc} />}
      hasPic={!!f.picture?.sha256} help={"Static PNG, JPEG or WebP · up to 5 MiB and 16 megapixels. Everyone on " + hub + " can see it."}
      off={f.unavailable ?? (f.gone ? "This feed was removed by the hub's operator." : f.pending_create ? "Send the first post to create this feed, then change it." : null)} onClose={() => setPicOpen(false)}
      store={async (data, crop) => {
        const rec = await api.feedSetPicture(key, data, crop);
        seedFeedPicture(owner, key, rec);
        return data === null ? "Feed picture removed" : "Feed picture saved";
      }} />
  ) : null;

  if (platform === "android") {
    return (
      <>
        {picModal}
        <div className="appbar flat"><button className="icon-btn" onClick={onClose} aria-label="Back"><Icon name="back" /></button><div className="title">Feed info</div></div>
        <div className="scr-body feed-info">{body}</div>
      </>
    );
  }
  return (
    <aside className="info feed-info" aria-label="Feed info">
      <div className="info-head"><span>Feed info</span><button className="icon-btn" onClick={onClose} title="Close" aria-label="Close"><Icon name="close" /></button></div>
      <div className="info-body scroll">{body}</div>
      {picModal}
    </aside>
  );
}
