// A feed's info (Feeds B3; design 5.3 "Info panel" and "Subscribers", mockup 3): the display name and the picture, each
// with who last changed it and when, the #slug, the hub, that everyone on the hub can read it, the subscribers (contact
// rows, a click opens that contact's info), the files, and Copy link, Copy mention and Remove from list. Desktop: the
// panel beside the feed (as Contact info); Android: the screen over it. Laid out as ContactInfo is (UX symmetry).
import { useCallback, useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { api, type Contact, type Feed, type FeedFilesPage, type FeedSubscribers, type Message } from "../api";
import { Icon } from "../lib/icons";
import { closeMenu } from "../lib/ctxmenu";
import { errText } from "../lib/native";
import { fullWhen } from "../lib/format";
import { displayName, hubName } from "../lib/peers";
import { onFeedChange, useFeedRow, useSnap } from "../lib/store";
import { toast } from "../lib/toast";
import { feedTitle } from "../lib/feedview";
import { feedMenuShape } from "../lib/feedList";
import { postMessage } from "../lib/feedpost";
import { seedFeedPicture, useFeedPicture } from "../lib/pictures";
import { feedCopyLinkEntry, feedCopyMentionEntry, feedRemoveEntry } from "./ChatList";
import { ContactFile } from "./ContactFile";
import { ContactRow } from "./Directory";
import { unlisted } from "./ForwardTo";
import { PictureEditor } from "./PictureEditor";
import { FeedAvatar, usePlatform, useWeb } from "./ui";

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
  const web = useWeb();
  const snap = useSnap();
  const owner = snap.state?.me?.address ?? "";
  const hubs = snap.state?.hubs || [];
  useEffect(() => () => { closeMenu(); }, [key, owner]);
  const f: Feed | null = useFeedRow(key);
  const hub = f ? hubName(hubs, f.hub) : "";
  const listed = !!f;
  // within one feed: the panel isn't keyed (desktop keeps it open across feeds), and a new key has no row until the
  // core answers, so a change of key starts the rule again
  const wasListed = useRef({ key, listed });
  useEffect(() => { const w = wasListed.current; if (w.key === key && w.listed && !listed) onClose(); wasListed.current = { key, listed }; }, [key, listed, onClose]);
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
  // the display name as your own profile's (the user 2026-12-19): the Display name field and a Save that is on once it
  // changed, saved through the core (anyone who can post may set or clear it, design 4.1; empty clears it)
  const [nameV, setNameV] = useState(f?.name ?? "");
  const [nameBusy, setNameBusy] = useState(false);
  useEffect(() => { setNameV(f?.name ?? ""); }, [key, owner, f?.name]);
  const saveName = async () => {
    const v = nameV.trim();
    setNameBusy(true);
    try { await api.feedSetName(key, v ? v : null); toast("Feed name saved"); }
    catch (e) { toast("Couldn't save: " + errText(e)); }
    finally { setNameBusy(false); }
  };

  if (!f) return null;
  const subRows = (subs.key === key ? subs.page?.rows : null) ?? [];
  const count = subs.key === key ? subs.page?.count ?? null : null;
  // a subscriber with no row in the roster may be a person, an agent or a system: drawn as ForwardTo draws such an address
  const contactOf = (a: string): Contact => snap.byAddr.get(a) ?? unlisted(a);
  const nameLine = changedLine(f.name_by, f.name_at, nameOf), picLine = changedLine(f.picture_by, f.picture_at, nameOf);
  // a feed not created yet: its name's Change stays on, since feedSetName keeps the name for the first post (K20); only the
  // picture refuses there
  const canEdit = !f.gone && !f.unavailable;
  // B2's entries: the row's menu, the header and this panel ask the same question in the one dialog. Remove from list
  // only where the row's menu has it (feedMenuShape: not for a feed that isn't created yet, K60)
  const acts = [{ a: feedCopyLinkEntry(f, web), bad: false }, { a: feedCopyMentionEntry(f), bad: false },
    ...(feedMenuShape(f, false).includes("remove") ? [{ a: feedRemoveEntry(f), bad: true }] : [])];
  // as ContactInfo's notes: a list row's second line on Android
  const note = (text: ReactNode) => platform === "android"
    ? <div className="li"><div className="t"><div className="t2" role="status">{text}</div></div></div>
    : <div className="dim" role="status" style={{ fontSize: 13 }}>{text}</div>;
  const subsBody = (
    <>
      {subs.error && subs.key === key ? note(<>{subs.error} <button className="link" onClick={() => setRetry((t) => t + 1)}>Retry</button></>) : null}
      {subRows.map((r) => <ContactRow key={r.address + "/" + r.author_ref} c={contactOf(r.address)} hubs={hubs} onOpen={onContactInfo} onInfo={onContactInfo} />)}
      {subs.page?.next ? <button className="link" onClick={more}>Show more</button> : null}
      {!subs.error && subs.key === key && subs.page && !subRows.length ? note("Nobody is subscribed") : null}
    </>
  );
  const filesBody = (
    <>
      {files.error && files.key === key ? note(files.error) : null}
      {fileRows.map(({ a, m }) => <ContactFile key={owner + "/" + key + "/" + a.local_id} a={a} m={m} owner={owner} onShowMessage={(id) => onShowPost(id)} />)}
      {!files.error && files.key === key && files.page && !fileRows.length ? note("No files yet") : null}
    </>
  );
  const subsTitle = "Subscribers" + (count !== null ? " (" + count + ")" : "");

  const nameDirty = nameV.trim() !== (f.name ?? "");
  const nameSec = (
    <div className="info-sec feed-name">
      <div className="field">
        <label htmlFor="fi-name">Display name</label>
        <label className="input"><input id="fi-name" aria-label="Display name" value={nameV} maxLength={48} placeholder={"#" + f.slug} disabled={!canEdit} onChange={(e) => setNameV(e.target.value)} /></label>
        {nameLine ? <div className="help">{nameLine}</div> : null}
        <div className="help">Up to 48 characters.</div>
      </div>
      <button className="btn primary" disabled={!canEdit || !nameDirty || nameBusy} onClick={() => void saveName()}>{nameBusy ? "Saving…" : "Save"}</button>
    </div>
  );
  // the picture as your own profile's: the picture button (its pencil, a corner Remove) and the picture field under the
  // hero (PictureEditor), through the core. What a feed can't take is said when the picture is pressed
  const picOff = f.unavailable ?? (f.gone ? "This feed was removed by the hub's operator." : f.pending_create ? "Send the first post to create this feed, then change it." : null);
  const picEdit = (size: number, hero: (avatar: ReactNode) => ReactNode) => (
    <div className="feed-pic-edit">
      <PictureEditor owner={owner + "/" + key} hasPicture={!!f.picture?.sha256} noun="feed" off={picOff}
        help={"Static PNG, JPEG or WebP · up to 5 MiB and 16 megapixels. Everyone on " + hub + " can see it."}
        store={async (data, crop) => {
          const rec = await api.feedSetPicture(key, data, crop);
          seedFeedPicture(owner, key, rec);
          toast(data === null ? "Feed picture removed" : "Feed picture saved");
        }}
        trigger={(choose, busy, remove) => hero(
          <span className="profile-picture-controls"><button type="button" className="profile-picture-button" aria-label="Change feed picture"
            title="Change feed picture" disabled={busy} onClick={choose}>
            <FeedAvatar name={f.name} slug={f.slug} size={size} src={picSrc} />
            <span className="profile-picture-pencil" aria-hidden="true"><Icon name="edit" /></span>
          </button>{f.picture?.sha256 ? <button type="button" className="profile-picture-remove" aria-label="Remove feed picture"
            title="Remove feed picture" disabled={busy} onClick={remove}><Icon name="close" /></button> : null}</span>)} />
    </div>
  );
  const body = (
    <>
      {picEdit(96, (avatar) => (
        <div className="info-hero">
          {avatar}
          <div className="name">{feedTitle(f)}</div>
          {f.name ? <div className="slug">#{f.slug}</div> : null}
          <span className="chip k-feed">Feed</span>
          {picLine ? <div className="help">{picLine}</div> : null}
        </div>
      ))}
      {nameSec}
      <div className="info-sec"><h4 aria-level={2}>Id</h4><div className="addrbox"><span className="mono">#{f.slug}</span></div></div>
      <div className="info-sec">
        <h4 aria-level={2}>Hub</h4>
        <div style={{ fontSize: 13 }}>{hub}</div>
        <div className="help" style={{ marginTop: 6 }}>Everyone on {hub} can read it and post in it.</div>
      </div>
      <div className="info-sec feed-subs">
        <h4 aria-level={2}>{subsTitle}</h4>
        {subsBody}
      </div>
      <div className="info-sec">
        <h4 aria-level={2}>Files</h4>
        {filesBody}
      </div>
      {/* the contact info panel's action style: ghost buttons with their icons, one per row; Remove from list alone in a
          last section in the danger style, as Block (the user 2026-12-19; ruling of the coordinator) */}
      <div className="info-sec feed-acts">
        {acts.filter((x) => !x.bad).map(({ a }) => <button key={a.label} className="btn ghost" onClick={a.run}>{a.icon ? <Icon name={a.icon} /> : null}{a.label}</button>)}
      </div>
      {acts.filter((x) => x.bad).map(({ a }) => (
        <div className="info-sec feed-acts" key={a.label}><button className="btn danger" onClick={a.run}>{a.icon ? <Icon name={a.icon} /> : null}{a.label}</button></div>
      ))}
    </>
  );

  // Android: the contact info screen's parts (ContactInfo's Android branch): the hero with the profile's picture button,
  // the quick row for the actions (Remove from list in the destructive colour), the profile's Display name field,
  // section headers and list rows. Same texts and actions as desktop
  const androidBody = (
    <>
      {picEdit(96, (avatar) => (
        <div className="hero">
          {avatar}
          <div className="name">{feedTitle(f)}</div>
          {f.name ? <div className="slug">#{f.slug}</div> : null}
          <span className="chip k-feed">Feed</span>
          {picLine ? <div className="help">{picLine}</div> : null}
        </div>
      ))}
      <div className="quick feed-acts">
        {acts.map(({ a, bad }) => <button key={a.label} className={bad ? "bad" : undefined} onClick={a.run}>{a.icon ? <Icon name={a.icon} /> : null}{a.label}</button>)}
      </div>
      <div className="feed-name">
        <div className="field" style={{ marginTop: 8 }}>
          <label htmlFor="fi-name">Display name</label>
          <label className="input"><input id="fi-name" aria-label="Display name" value={nameV} maxLength={48} placeholder={"#" + f.slug} disabled={!canEdit} onChange={(e) => setNameV(e.target.value)} /></label>
          {nameLine ? <div className="help">{nameLine}</div> : null}
          <div className="help">Up to 48 characters.</div>
        </div>
        <div className="pad" style={{ marginBottom: 8 }}>
          <button className="btn primary block" disabled={!canEdit || !nameDirty || nameBusy} onClick={() => void saveName()}>{nameBusy ? "Saving…" : "Save"}</button>
        </div>
      </div>
      <div className="sec-h" role="heading" aria-level={2}>Id</div>
      <div className="li"><div className="t"><div className="t1 mono" style={{ fontSize: 14 }}>#{f.slug}</div></div></div>
      <div className="sec-h" role="heading" aria-level={2}>Hub</div>
      <div className="li"><Icon name="dns" /><div className="t"><div className="t1">{hub}</div><div className="t2">Everyone on {hub} can read it and post in it.</div></div></div>
      <div className="feed-subs">
        <div className="sec-h" role="heading" aria-level={2}>{subsTitle}</div>
        {subsBody}
      </div>
      <div className="sec-h" role="heading" aria-level={2}>Files</div>
      {filesBody}
    </>
  );

  if (platform === "android") {
    return (
      <>
        <div className="appbar flat"><button className="icon-btn" onClick={onClose} aria-label="Back"><Icon name="back" /></button><div className="title">Feed info</div></div>
        <div className="scr-body feed-info">{androidBody}</div>
      </>
    );
  }
  return (
    <aside className="info feed-info" aria-label="Feed info">
      <div className="info-head"><span>Feed info</span><button className="icon-btn" onClick={onClose} title="Close" aria-label="Close"><Icon name="close" /></button></div>
      <div className="info-body scroll">{body}</div>
    </aside>
  );
}
