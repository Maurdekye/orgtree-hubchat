// Contact info (the prototype's contactHTML on desktop, SCR.info on Android):
// who an address is, which of your hubs reach it, and the files in the chat.
// Desktop shows it in the right-hand panel (the conversation header, its info
// button, Ctrl+I); Android as a screen from the conversation's menu or a tap
// on its name. An address no hub lists still opens: its name is the address.
import { useEffect, useMemo, type ReactNode } from "react";
import { contactOf } from "../lib/chatkey";
import { api } from "../api";
import { Icon } from "../lib/icons";
import { closeMenu } from "../lib/ctxmenu";
import { forgetLocalOrgtreeOrg, useLocalOrgtreeOrg } from "../lib/localOrgtree";
import { copyText } from "../lib/native";
import { displayName, hubCls, hubStatusText, isOrg, kindInfo, kindOf, msgTime, peerHubs, presence, splitAddr, viaHub, type KindBase } from "../lib/peers";
import { useChatsMessages, useMessages, useSnap } from "../lib/store";
import { toast } from "../lib/toast";
import { languageName } from "../lib/translation";
import { Addr, KindChip, PeerAvatar, PresText, pressKeys, useNow, usePlatform } from "./ui";
import { ContactFile } from "./ContactFile";
import { blockEntry } from "./Block";
import { newThreadEntry } from "../lib/threadui";

const ONLINE_NOTE = "“Online” means its Orgtree is connected to the hub — not that an agent is typing.";
/** What busy means (Mail hub 2.3.0; user 2026-10-30), said while they are busy. */
const BUSY_NOTE: Record<KindBase, string> = {
  person: "“Busy” means they set themselves busy, or Hubchat hasn't been in front on any of their devices for an hour.",
  org: "“Busy” means it is connected, but none of the agents who answer its outside mail can start a turn right now.",
  agent: "“Busy” means this agent is connected, but marked itself busy or idle.",
  system: "“Busy” means this system is connected, but marked itself busy or idle.",
  custom: "“Busy” means this client is connected, but marked itself busy or idle.",
};
/** What Do not disturb means (Mail hub 2.3.0; user 2026-10-31), said while it is on: an org's outside mail on hold,
 *  as Orgtree's own setting warns ("kept but not read or delivered automatically"). */
const DND_NOTE: Record<KindBase, string> = {
  person: "“Do not disturb” means they've turned off notifications on all their devices: your messages still arrive, and they'll see them when they look.",
  org: "“Do not disturb” means its outside mail is on hold: your messages are kept, but no agent there sees them until one checks its mailbox.",
  agent: "“Do not disturb” means this agent has paused notifications or automatic handling; your messages still arrive.",
  system: "“Do not disturb” means this system has paused notifications or automatic handling; your messages still arrive.",
  custom: "“Do not disturb” means this client has paused notifications or automatic handling; your messages still arrive.",
};
const bare = (url: string) => url.replace(/^https?:\/\//, "");

/** `onClose`: desktop closes the panel; Android goes back to the chat. `peer` is the CONTACT's address (of a thread's
 *  chat too: `contactOf(key)`). `onShowMessage`: a file's message and the chat it is in, which may be a thread. */
export function ContactInfo({ peer, onClose, onShowMessage }: { peer: string; onClose: () => void; onShowMessage: (id: string, chat: string) => void }) {
  const platform = usePlatform();
  const snap = useSnap();
  const owner = snap.state?.me?.address ?? "";
  useEffect(() => () => { closeMenu(); }, [peer, owner]);
  const hubs = snap.state?.hubs || [];
  const c = snap.byAddr.get(peer);
  const name = displayName(c, peer);
  const kind = kindOf(c);
  const k = kindInfo(kind);
  // An org the Orgtree install on this PC hosts: its badge opens it in Orgtree
  // (user 2026-10-29). Desktop only, a phone hosts no Orgtree; the header's
  // badge stays plain.
  const local = useLocalOrgtreeOrg(peer, platform !== "android" && !!c && isOrg(kind));
  const openLocal = local ? {
    title: "Open in Orgtree", label: "Open " + name + " in Orgtree",
    onOpen: () => { api.openOrgtreeOrg(local.slug).catch(() => { toast("Orgtree couldn't be opened"); forgetLocalOrgtreeOrg(local.slug); }); },
  } : undefined;
  const ph = peerHubs(c, hubs);
  const pres = presence(c, hubs).state;
  // Block / Unblock (Mail hub 2.6.0): as every contact menu offers it
  const block = blockEntry(peer, c, hubs);
  // "New thread…" (docs/threads.md): its draft row opens in the chat list, under this contact. Off, with the reason
  // in view, when no hub of ours that lists the contact has threads.
  const fresh = newThreadEntry(peer, c, hubs);
  const stateNote = pres === "busy" ? BUSY_NOTE[k.base] : pres === "dnd" ? DND_NOTE[k.base] : undefined;
  const via = viaHub(c, hubs);
  const now = useNow(ph.some((h) => h.state === "disconnected"));
  const main = useMessages(peer, 5000); // every file in the chat, not just the newest page
  // The contact's threads' files too (docs/threads.md): every thread this device knows with it, and any it only
  // holds messages of. A contact without threads reads its main conversation alone, exactly as before.
  const threadKeys = useMemo(() => [...new Set([
    ...snap.threads.filter((t) => t.contact === peer).map((t) => t.key),
    ...snap.chats.map((s) => s.peer).filter((k) => k !== peer && contactOf(k) === peer),
  ])].sort(), [snap.threads, snap.chats, peer]);
  const inThreads = useChatsMessages(threadKeys, 5000);
  const loaded = main.loaded && inThreads.loaded, error = main.error || inThreads.error;
  const reload = () => { main.reload(); inThreads.reload(); };
  // one list, oldest first, as the main conversation's alone was
  const msgs = useMemo(() => (inThreads.msgs.length ? [...main.msgs, ...inThreads.msgs].sort((x, y) => msgTime(x) - msgTime(y)) : main.msgs), [main.msgs, inThreads.msgs]);
  const files = msgs.flatMap((m) => m.attachments.map((a) => ({ a, m })));
  const tag = splitAddr(peer)[1];
  const blurb = (c?.blurb || "").trim();
  // the language they read in, in its own name (user 2026-11-01 16:13Z), as Orgtree's hover says it
  const language = c?.language ? languageName(c.language) : null;
  const copy = () => void copyText("@net:" + peer, "Address copied");
  // The Files section says what state it is in (symmetry audit ux07 S4, like Transfers history): still reading, why
  // a read failed with Retry (files already read stay), and "No files yet" only after a read that answered.
  const note = (text: ReactNode, status = true) => platform === "android"
    ? <div className="li"><div className="t"><div className="t2" role={status ? "status" : undefined}>{text}</div></div></div>
    : <div className="dim" role={status ? "status" : undefined} style={{ fontSize: 13 }}>{text}</div>;
  const filesBody = (
    <>
      {error ? note(<>{error} <button className="link" onClick={reload}>Retry</button></>) : null}
      {files.map(({ a, m }) => <ContactFile key={owner + "/" + peer + "/" + a.local_id} a={a} m={m} owner={owner} onShowMessage={onShowMessage} />)}
      {!error && !loaded ? note("Loading files…") : null}
      {!error && loaded && !files.length ? note("No files yet", false) : null}
    </>
  );

  if (platform === "android") {
    return (
      <>
        <div className="appbar flat"><button className="icon-btn" onClick={onClose} aria-label="Back"><Icon name="back" /></button><div className="title">Contact info</div></div>
        <div className="scr-body">
          <div className="hero">
            <PeerAvatar address={peer} c={c} hubs={hubs} size={96} dm />
            <div className="name">{name}</div>
            {c ? <KindChip kind={kind} /> : null}
            <div><PresText c={c} hubs={hubs} dm /></div>
          </div>
          <div className="quick">
            <button onClick={onClose}><Icon name="forum" />Message</button>
            <button onClick={copy}><Icon name="copy" />Copy address</button>
            <button onClick={block.run} disabled={block.disabled} title={block.title} className={block.bad ? "bad" : undefined}><Icon name="block" />{block.label}</button>
          </div>
          <div className="li" role="button" tabIndex={0} aria-disabled={fresh.disabled || undefined} onClick={fresh.disabled ? undefined : fresh.run} onKeyDown={fresh.disabled ? undefined : pressKeys(fresh.run)}>
            <Icon name="thread" />
            <div className="t"><div className="t1">{fresh.label}</div>{fresh.disabled && fresh.title ? <div className="t2">{fresh.title}</div> : null}</div>
          </div>
          <div className="sec-h">Address</div>
          <div className="li">
            <Icon name="at" />
            <div className="t">
              <div className="t1 mono" style={{ fontSize: 14 }}><span style={{ overflowWrap: "anywhere" }}><Addr a={peer} net /></span></div>
              {tag ? <div className="t2">The tag <span className="mono">{tag}</span> comes from their key. Two people can share an id; the tag tells them apart.</div> : null}
            </div>
          </div>
          {blurb ? <><div className="sec-h">About</div><div className="li"><Icon name="info" /><div className="t"><div className="t1" style={{ fontSize: 15, overflowWrap: "anywhere" }}>{blurb}</div></div></div></> : null}
          {language ? <><div className="sec-h">Language</div><div className="li"><Icon name="translate" /><div className="t"><div className="t1" style={{ fontSize: 15 }}>{language}</div></div></div></> : null}
          {c ? <><div className="sec-h">What this is</div><div className="li"><Icon name={k.icon} /><div className="t"><div className="t2" style={{ fontSize: 14, color: "var(--ink)" }}>{k.what}{isOrg(kind) ? " " + ONLINE_NOTE : ""}{stateNote ? " " + stateNote : ""}</div></div></div></> : null}
          <div className="sec-h">Reachable through</div>
          {ph.length ? ph.map((h) => (
            <div className="li" key={h.url}>
              <Icon name="dns" />
              <div className="t"><div className="t1">{h.name}</div><div className="t2 mono">{bare(h.url)}</div></div>
              <span className={"hubst " + hubCls(h)}><span className="dot" />{h.state === "connected" ? "connected" : hubCls(h)}</span>
            </div>
          )) : <div className="li"><div className="t"><div className="t2">None of your hubs</div></div></div>}
          <div className="sec-h">Files</div>
          {filesBody}
        </div>
      </>
    );
  }

  return (
    <aside className="info" aria-label="Contact info">
      <div className="info-head"><span>Contact info</span><button className="icon-btn" onClick={onClose} title="Close" aria-label="Close"><Icon name="close" /></button></div>
      <div className="info-body scroll">
        <div className="info-hero">
          <PeerAvatar address={peer} c={c} hubs={hubs} size={96} dm />
          <div className="name">{name}</div>
          {c ? <KindChip kind={kind} open={openLocal} /> : null}
          <div style={{ marginTop: 4 }}><PresText c={c} hubs={hubs} dm /></div>
        </div>
        <div className="info-sec">
          <h4 aria-level={2}>Address</h4>
          <div className="addrbox"><span title={"@net:" + peer}><Addr a={peer} net /></span><button className="icon-btn" onClick={copy} title="Copy" aria-label="Copy address"><Icon name="copy" /></button></div>
          {tag ? <div className="help" style={{ marginTop: 6 }}>The last part, <span className="mono">{tag}</span>, comes from their key. Two people can share an id; the tag tells them apart.</div> : null}
        </div>
        {blurb ? <div className="info-sec"><h4 aria-level={2}>About</h4><div style={{ fontSize: 13, overflowWrap: "anywhere" }}>{blurb}</div></div> : null}
        {language ? <div className="info-sec"><h4 aria-level={2}>Language</h4><div style={{ fontSize: 13 }}>{language}</div></div> : null}
        {c ? (
          <div className="info-sec">
            <h4 aria-level={2}>What this is</h4>
            <div style={{ fontSize: 13, color: "var(--ink)" }}>{k.what}{isOrg(kind) ? <> <span className="dim">{ONLINE_NOTE}</span></> : null}{stateNote ? <> <span className="dim">{stateNote}</span></> : null}</div>
          </div>
        ) : null}
        <div className="info-sec">
          <h4 aria-level={2}>Reachable through</h4>
          {ph.length ? ph.map((h) => (
            <div className="hubline" key={h.url}>
              <Icon name="dns" />
              <span className="hl-t"><b>{h.name}</b> <span className="mono dim" style={{ fontSize: 11.5 }}>{bare(h.url)}</span></span>
              <span className={"st" + (h.state === "connected" ? " ok" : "")}>{h.state === "connected" ? (h.url === via?.url ? "in use" : "connected") : hubStatusText(h, now)}</span>
            </div>
          )) : <div className="dim" style={{ fontSize: 13 }}>None of your hubs</div>}
        </div>
        <div className="info-sec">
          <h4 aria-level={2}>Files</h4>
          {filesBody}
        </div>
        <div className="info-sec">
          <h4 aria-level={2}>Threads</h4>
          <button className="btn ghost" onClick={fresh.run} disabled={fresh.disabled} title={fresh.title}><Icon name="thread" />{fresh.label}</button>
          {fresh.disabled && fresh.title ? <div className="help" style={{ marginTop: 6 }}>{fresh.title}</div> : null}
        </div>
        <div className="info-sec">
          <button className={"btn " + (block.bad ? "danger" : "ghost")} onClick={block.run} disabled={block.disabled} title={block.title}><Icon name="block" />{block.label} {name}</button>
        </div>
      </div>
    </aside>
  );
}
