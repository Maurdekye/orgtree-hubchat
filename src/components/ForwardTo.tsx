// Forward to: the chats and feeds one message or feed post, or several, are forwarded to (docs/question-cards.md, "A forwarded message").
// The list is the chat list's own rows: open chats first, then the contacts on your hubs, and whatever the New chat
// field's resolver finds for what is typed. Under a contact come its open threads (docs/threads.md: Forward is the way
// to carry a message into another thread or chat). Any number of chats are picked; a note, if any, follows as an ordinary
// message of its own. Ctrl+Enter (Command+Enter) sends, from the note or the list, as the composer's does. The core is asked first what the forward takes (a file downloaded first, a file left out, a
// message that cannot go), then builds each message itself: this view only names messages and chats.
import { useEffect, useMemo, useRef, useState } from "react";
import { api, newId, type Contact, type Feed, type ForwardCheck, type Message, type SendRoute, type Thread } from "../api";
import { openDm } from "../lib/dm";
import { forwardDoneText, forwardFileNotes, forwardHubs, forwardPlan, forwardSendLabel, type ForwardPlan } from "../lib/forward";
import { bytes } from "../lib/format";
import { Icon } from "../lib/icons";
import { sendsOnEnter } from "../lib/enterKey";
import { canMessage, lockBarText } from "../lib/lockdown";
import { isVoiceNote, VOICE_NOTE } from "../lib/media";
import { errText } from "../lib/native";
import { displayName, limitFor, notOnYourHubs, preview } from "../lib/peers";
import { refreshChats, useFeedTimeline, useSnap } from "../lib/store";
import { toast } from "../lib/toast";
import { ContactRow, isLinkWaiting, listed } from "./Directory";
import { useResolve } from "./NewChat";
import { Confirm, FeedAvatar, Modal, ModalHead, ThreadMark, pressKeys, usePlatform } from "./ui";
import { chatKey, contactOf, threadOf } from "../lib/chatkey";
import { findThread, forwardThreads } from "../lib/threads";
import { isFeedKey } from "../lib/feedkey";
import { isFullAccessName } from "../lib/orgtreeInvite";
import { feedTitle } from "../lib/feedview";
import { useFeedPicture } from "../lib/pictures";

interface Props {
  /** The messages, in timeline order; a feed's posts as `<feed key>/<post id>` (the core's engine_forward.rs). */
  ids: string[];
  /** The chat or feed they are in: it is no destination. */
  from: string;
  onClose: () => void;
  /** They went to at least one chat: `first` is the first chat picked that took them all, and the first message
   *  forwarded to it, which the view opens and shows (USER 2026-11-30 m532a18ff0027, as Orgtree's chats do). */
  onDone: (first: { peer: string; id: string }) => void;
}

/** A chat whose other side no hub lists any more still shows in the list, as its address. */
/** An address with no row in the roster: drawn as an address, with no kind claimed (also FeedInfo's subscribers). */
export const unlisted = (address: string): Contact => ({ address, kind: "", org_name: "", username: "", blurb: "", online: false, last_seen: null, hubs: [] });

/** One of your feeds as a destination: its hexagon, its name and its #slug. */
function FeedPick({ f, on, off, onPick }: { f: Feed; on: boolean; off?: string; onPick: (key: string) => void }) {
  const platform = usePlatform();
  const src = useFeedPicture(f.key, f.picture);
  const pick = () => { if (!off) onPick(f.key); };
  return (
    <div className={"nc-row dir-row pick nc-feed" + (on ? " on" : "") + (off ? " off" : "")} data-pick={f.key} onClick={pick} role="checkbox" aria-checked={on} aria-disabled={off ? true : undefined} title={off} tabIndex={0} onKeyDown={pressKeys(pick)}>
      <FeedAvatar name={f.name} slug={f.slug} size={platform === "android" ? 52 : 40} src={src} />
      <div className="t"><div className="t1">{feedTitle(f)}</div>{off ? <div className="t3 pick-why">{off}</div> : f.name ? <div className="t2">#{f.slug}</div> : null}</div>
      <span className="pick-mark" aria-hidden="true">{on ? <Icon name="check_circle" /> : null}</span>
    </div>
  );
}

export function ForwardTo({ ids, from, onClose, onDone }: Props) {
  const snap = useSnap();
  const platform = usePlatform();
  const hubs = snap.state?.hubs || [];
  const me = snap.state?.me?.address;
  const [q, setQ] = useState("");
  const found = useResolve(q);
  const [picked, setPicked] = useState<string[]>([]);
  const [note, setNote] = useState("");
  const [checks, setChecks] = useState<ForwardCheck[] | null>(null);
  const [first, setFirst] = useState<Message | null>(null);
  const inFeed = isFeedKey(from);
  const posts = useFeedTimeline(inFeed ? from : null)?.posts;
  const [err, setErr] = useState<string | null>(null);
  const [busy, setBusy] = useState<string | null>(null);

  // what the forward takes, asked before anything is sent
  useEffect(() => {
    let live = true;
    api.forwardCheck(ids).then((c) => { if (live) setChecks(c); }, (e) => { if (live) setErr(errText(e)); });
    if (!inFeed) api.message(ids[0]).then((m) => { if (live) setFirst(m); }, () => {});
    return () => { live = false; };
  }, [ids, inFeed]);
  // where each picked chat's messages can go, asked of the core (its hubs, its pin): a file its hub copies itself
  // is downloaded only for a chat that hub cannot copy it for. Until the answer is here the line stays.
  const [routes, setRoutes] = useState<Record<string, SendRoute>>({});
  useEffect(() => {
    let live = true;
    // (by the chat's own key: for a thread the core answers with the hubs that hold that thread)
    // (a feed's posts go through its one hub, and its files always through this device)
    for (const p of picked) if (!routes[p] && !isFeedKey(p)) api.sendRoute(p).then((r) => { if (live) setRoutes((all) => ({ ...all, [p]: r })); }, () => {});
    return () => { live = false; };
  }, [picked, routes]);
  const pickedHubs = useMemo(() => picked.map((p) => forwardHubs(routes[p])), [picked, routes]);
  const plan = useMemo(() => (checks ? forwardPlan(checks, pickedHubs) : null), [checks, pickedHubs]);
  const files = plan ? forwardFileNotes(plan) : { download: null, gone: null };

  // the rows: open chats, then everyone else on your hubs, each once
  const qq = q.trim().toLowerCase();
  const { chats, contacts } = useMemo(() => {
    const match = (c: Contact) => !qq || displayName(c, c.address).toLowerCase().includes(qq) || c.address.includes(qq);
    // a thread's summary is its contact's chat too (lib/chatkey.ts): each contact once, its threads under it
    const open = [...new Set(snap.chats.map((c) => contactOf(c.peer)))].map((a) => snap.byAddr.get(a) ?? unlisted(a));
    const seen = new Set(open.map((c) => c.address));
    // what the New chat field would find for the typed text (an id, an address), beside the names that match
    const resolved = found ? [...(found.exact ? [found.exact] : []), ...found.matches] : [];
    const rest = [...resolved, ...listed(snap.directory, me)].filter((c) => !isLinkWaiting(c) && c.address !== me && !seen.has(c.address) && (seen.add(c.address), true));
    return { chats: open.filter((c) => match(c) || forwardThreads(c.address, snap.threads, qq).length > 0), contacts: rest.filter((c) => match(c) || resolved.includes(c) || forwardThreads(c.address, snap.threads, qq).length > 0) };
  }, [snap.chats, snap.threads, snap.byAddr, snap.directory, me, qq, found]);

  const feeds = snap.feeds.filter((f) => !f.pending_create && (!qq || feedTitle(f).toLowerCase().includes(qq) || f.slug.includes(qq.replace(/^#/, ""))));
  const feedOff = (f: Feed): string | undefined => (f.key === from ? "These posts are already in this feed" : f.unavailable ?? (f.gone ? "This feed was removed from its hub" : undefined));

  /** Why a row cannot be picked: the words the chat itself shows in place of its message box. */
  const off = (c: Contact, thread?: string): string | undefined => {
    const name = displayName(c, c.address);
    if (chatKey(c.address, thread) === from) return thread ? "These messages are already in this thread" : "These messages are already in this chat";
    if (c.blocked) return "You blocked " + name;
    if (c.blocked_by) return "You have been blocked by @" + name + " and cannot message them";
    if (!canMessage(c)) return lockBarText(name);
    if (!snap.byAddr.get(c.address) && snap.directory.length > 0) return notOnYourHubs(name);
    return undefined;
  };
  /** Picks a chat by its key: a contact's address, or `<address>/<thread>`. */
  const toggle = (key: string) => {
    if (busy) return;
    // a thread is picked as the conversation it is NOW (`Thread.of`): everything forwarded to it, and the note,
    // goes into that one only, also when the thread goes and another takes its name while files are prepared
    if (threadOf(key) && !picked.includes(key)) ofs.current.set(key, findThread(snap.threads, key)?.of);
    setPicked((p) => (p.includes(key) ? p.filter((x) => x !== key) : [...p, key]));
  };
  // (a chat's key names its contact, and its thread when it is one)
  const feedOf = (key: string) => snap.feeds.find((f) => f.key === key);
  const nameOf = (key: string) => { const f = feedOf(key); if (f) return feedTitle(f); const a = contactOf(key), t = threadOf(key); return displayName(snap.byAddr.get(a), a) + (t ? " · " + t : ""); };

  // the composer's size check, against the hub each picked chat goes through (a thread's: one that holds it)
  const tooBig = plan ? picked.flatMap((a) => { const f = feedOf(a), lim = f ? limitFor(undefined, hubs, null, f.hub) : limitFor(snap.byAddr.get(contactOf(a)), hubs, threadOf(a) ? findThread(snap.threads, a)?.hubs ?? [] : null, routes[a]?.next ?? routes[a]?.pinned); return lim && plan.largest > lim.bytes ? [nameOf(a) + " (hub " + lim.hub.name + " takes up to " + bytes(lim.bytes) + " per message)"] : []; }) : [];
  const can = !!plan && plan.ids.length > 0 && picked.length > 0 && !tooBig.length && !busy;

  // one forward at a time: a second Send or Ctrl+Enter before the first has set `busy` is ignored
  const sending = useRef(false);
  const ofs = useRef(new Map<string, string | undefined>());
  // a full access invite goes out only after one question: whoever has the file gets the access (docs/orgtree-invites.md)
  const full = !!checks?.some((c) => !c.refused && c.files.some((f) => f.state !== "gone" && isFullAccessName(f.name)));
  const [asking, setAsking] = useState(false);
  const send = async (sure = false) => {
    if (!can || !plan || sending.current || (asking && !sure)) return;
    if (full && !sure) { setAsking(true); return; }
    setAsking(false);
    sending.current = true;
    setBusy("Forwarding…");
    try { await sendAll(plan); } finally { sending.current = false; }
  };
  const sendAll = async (plan: ForwardPlan) => {
    setErr(null);
    const text = note.trim();
    const total = plan.ids.length * picked.length;
    const failed: string[] = [];
    let step = 0, went = 0;
    let first: { peer: string; id: string } | null = null;
    for (const peer of picked) {
      try {
        const toFeed = isFeedKey(peer);
        if (!toFeed) await openDm(contactOf(peer));
        // one after the other: the chat shows them in the order they were written
        let at: string | null = null;
        for (const source of plan.ids) {
          setBusy("Forwarding " + ++step + " of " + total + "…");
          const id = newId();
          await api.forward(id, peer, source, ofs.current.get(peer));
          at ??= id;
        }
        if (text && toFeed) await api.feedSend({ id: newId(), key: peer, body: text, reply_to: null, attachments: [] });
        else if (text) await api.send({ id: newId(), peer, body: text, kind: null, reply_to: null, attachments: [], of: ofs.current.get(peer) });
        went++;
        if (!first && at) first = { peer, id: at };
      } catch (e) {
        failed.push(nameOf(peer) + ": " + errText(e));
      }
    }
    setBusy(null);
    void refreshChats();
    if (!went || !first) { setErr(forwardDoneText(plan.ids.length, picked.length, failed)); return; }
    const toFeeds = picked.filter(isFeedKey).length;
    toast(failed.length ? "Forwarded to " + went + " of " + picked.length + ". " + forwardDoneText(plan.ids.length, picked.length, failed) : forwardDoneText(plan.ids.length, picked.length - toFeeds, [], toFeeds));
    onDone(first);
  };

  // Ctrl+Enter (Command+Enter) sends wherever the focus is in the picker, as the composer's does with Enter set to
  // make a new line (lib/enterKey); plain Enter keeps its own meaning, and nothing happens while Send is off
  const sendRef = useRef(send);
  sendRef.current = send;
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (!sendsOnEnter("newline", { key: e.key, shiftKey: e.shiftKey, ctrlKey: e.ctrlKey, metaKey: e.metaKey, isComposing: e.isComposing })) return;
      e.preventDefault(); e.stopPropagation();
      if (e.repeat) return;
      void sendRef.current();
    };
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  }, []);

  const threadRow = (c: Contact, t: Thread) => {
    const why = off(c, t.thread), on = picked.includes(t.key);
    const pick = () => { if (!why) toggle(t.key); };
    return (
      <div key={t.key} className={"nc-row dir-row pick thread-pick" + (on ? " on" : "") + (why ? " off" : "")} data-pick={t.key} onClick={pick} role="checkbox" aria-checked={on} aria-disabled={why ? true : undefined}
        title={why ?? "Thread " + t.thread} tabIndex={0} onKeyDown={pressKeys(pick)}>
        <span className={"thread-pick-mark" + (t.picture?.sha256 ? " has-pic" : "")}><ThreadMark t={t} size="chip" /></span>
        <div className="t"><div className="t1">{t.thread}</div>{why ? <div className="t3 pick-why">{why}</div> : null}</div>
        <span className="pick-mark" aria-hidden="true">{on ? <Icon name="check_circle" /> : null}</span>
      </div>
    );
  };
  const row = (c: Contact) => {
    const named = !qq || displayName(c, c.address).toLowerCase().includes(qq) || c.address.includes(qq);
    return [
      <ContactRow key={c.address} c={c} hubs={hubs} onOpen={toggle} pick={{ on: picked.includes(c.address), off: off(c) }} />,
      // with the contact found by its own name, all its open threads; else the ones the search names
      ...forwardThreads(c.address, snap.threads, named ? "" : qq).map((t) => threadRow(c, t)),
    ];
  };
  const feedRow = (f: Feed) => <FeedPick key={f.key} f={f} on={picked.includes(f.key)} off={feedOff(f)} onPick={toggle} />;
  const search = <input autoFocus={platform === "desktop"} value={q} onChange={(e) => setQ(e.target.value)} placeholder={platform === "android" ? "Search or type an address" : "Search chats, feeds and contacts, or type an address"} autoComplete="off" autoCapitalize="off" spellCheck={false} aria-label="Search chats, feeds and contacts" />;
  const list = (
    <>
      {chats.length ? <><div className="nc-sec">Chats</div>{chats.map(row)}</> : null}
      {feeds.length ? <><div className="nc-sec">Feeds</div>{feeds.map(feedRow)}</> : null}
      {contacts.length ? <><div className="nc-sec">On your hubs</div>{contacts.map(row)}</> : null}
      {!chats.length && !contacts.length && !feeds.length ? <div className={platform === "android" ? "empty" : "list-empty"}><b>No one matches</b>Forward to a chat or feed you have, or to someone on your hubs.</div> : null}
    </>
  );
  const post = posts?.find((p) => from + "/" + p.id === ids[0]);
  const said = post ? (post.outgoing ? "You" : nameOf(post.from)) + ": " + (post.body || post.files.map((f) => (isVoiceNote(f.name) ? VOICE_NOTE : f.name)).join(", ")).slice(0, 80)
    : first ? (first.outgoing ? "You" : nameOf(first.peer)) + ": " + (preview(first, snap.feeds) || "…").slice(0, 80) : "";
  const n = plan ? plan.ids.length : ids.length;
  const what = (n === 1 ? "1 message" : n + " messages") + (said ? " · " + said : "");
  const foot = (
    <div className="fwd-foot">
      <div className="fwd-what" title={what}>{what}</div>
      {plan?.refused.length ? <div className="fwd-line warn" role="status"><Icon name="warning" /><span>{plan.refused.length === 1 ? "1 message cannot be forwarded: " : plan.refused.length + " messages cannot be forwarded: "}{plan.refused[0].why}</span></div> : null}
      {files.download ? <div className="fwd-line" role="status"><Icon name="download" /><span>{files.download}</span></div> : null}
      {files.gone ? <div className="fwd-line warn" role="status"><Icon name="warning" /><span>{files.gone}</span></div> : null}
      {tooBig.length ? <div className="fwd-line warn" role="status"><Icon name="warning" /><span>Too large for {tooBig.join(", ")}</span></div> : null}
      {err ? <div className="fwd-line bad" role="alert"><Icon name="error" /><span>{err}</span></div> : null}
      <textarea className="fwd-note" value={note} onChange={(e) => setNote(e.target.value)} placeholder="Add a note (optional). It is sent after the forwarded messages." rows={2} disabled={!!busy} aria-label="Note" />
      <div className="fwd-acts">
        <span className="fwd-busy" role="status" aria-live="polite">{busy ? <><span className="spin" />{busy}</> : picked.length ? picked.map(nameOf).join(", ") : "Pick one or more chats or feeds"}</span>
        <button className="btn primary fwd-send" disabled={!can} onClick={() => void send()}><Icon name="forward" />{forwardSendLabel(n, picked.filter((p) => !isFeedKey(p)).length, picked.filter(isFeedKey).length)}</button>
      </div>
    </div>
  );

  const ask = asking ? (
    <Confirm title="Forward a full access invite?" okLabel="Forward" danger onOk={() => void send(true)} onCancel={() => setAsking(false)}>
      <p>Whoever has this file can get full access to another computer's Orgtree: all its organizations and its app settings. Forward it only to someone who should have that.</p>
    </Confirm>
  ) : null;

  if (platform === "android") {
    return (
      <>
        <div className="appbar flat"><button className="icon-btn" onClick={onClose} aria-label="Back"><Icon name="back" /></button><div className="title">Forward to{picked.length ? <span className="sub">{picked.length} picked</span> : null}</div></div>
        <label className="to-field"><span className="pre"><Icon name="search" /></span>{search}</label>
        <div className="scr-body fwd-list">{list}</div>
        {foot}
        {ask}
      </>
    );
  }
  return (
    <><Modal onClose={() => { if (!busy && !asking) onClose(); }} className="fwd1">
      <ModalHead title={<>Forward to{picked.length ? <span className="dim" style={{ fontSize: 13, fontWeight: 400 }}> · {picked.length} picked</span> : null}</>} onClose={busy ? undefined : onClose} />
      <div className="dir-tools"><label className="input"><Icon name="search" />{search}</label></div>
      <div className="fwd-list dir-list scroll">{list}</div>
      {foot}
    </Modal>{ask}</>
  );
}
