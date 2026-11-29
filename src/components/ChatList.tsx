// The chat list rows (desktop sidebar and Android's first screen).
import { useRef, type MouseEvent as ReactMouseEvent } from "react";
import type { ChatSummary } from "../api";
import { Icon, Logo } from "../lib/icons";
import { shortWhen } from "../lib/format";
import { displayName, isAgent, kindOf, msgTime, preview } from "../lib/peers";
import { getSnap, useSnap, useTypingPeers } from "../lib/store";
import { blockEntry } from "./Block";
import { openMenu, type MenuEntry, type MenuItem } from "../lib/ctxmenu";
import { copyText } from "../lib/native";
import { mentionWireToken } from "../lib/mentions";
import { needsAnswerLabel, rowClick } from "../lib/asks";
import { markReadEntry } from "../lib/markread";
import { REFETCH_LABEL, refetchChat } from "../lib/refetch";
import { Addr, KindGlyph, PeerAvatar, Tick, pressKeys, usePlatform } from "./ui";

export type ChatFilter = "all" | "agents" | "people";

export function useFilteredChats(filter: ChatFilter, q: string, open: string | null) {
  const snap = useSnap();
  let chats: (ChatSummary | { peer: string; last: null; unread: 0; needs_answer: 0; first_question?: null })[] = snap.chats;
  // a chat opened from New chat shows in the list before its first message
  if (open && !chats.some((c) => c.peer === open)) chats = [{ peer: open, last: null, unread: 0, needs_answer: 0 }, ...chats];
  const qq = q.trim().toLowerCase();
  const counts = { all: chats.length, agents: 0, people: 0 };
  const rows = chats.filter((c) => {
    const ct = snap.byAddr.get(c.peer);
    if (isAgent(ct)) counts.agents++; else counts.people++;
    if (filter === "agents" && !isAgent(ct)) return false;
    if (filter === "people" && isAgent(ct)) return false;
    if (qq && !displayName(ct, c.peer).toLowerCase().includes(qq) && !c.peer.includes(qq)) return false;
    return true;
  });
  return { rows, counts, total: snap.chats.length };
}

/** The "Copy mention" entry of every menu: copies exactly `mention`. */
export function copyMentionEntry(mention: string): MenuItem {
  return { label: "Copy mention", icon: "copy", run: () => void copyText(mention, "Mention copied") };
}

/** The contact block of every desktop menu on a contact: open its chat (what a left-click does), its Contact info, copy
 *  its mention (`@net:<address>`, the composer's own token). The chat list, the Directory, New chat and an address in a
 *  message all offer this one block (symmetry audit ux02 S4; "Copy address" became "Copy mention", USER 2026-11-10). */
export function contactEntries(peer: string, onOpen: (peer: string) => void, onInfo?: (peer: string) => void, open = "Open"): MenuEntry[] {
  return [
    { label: open, icon: "forum", run: () => onOpen(peer) },
    ...(onInfo ? [{ label: "Contact info", icon: "info" as const, run: () => onInfo(peer) }] : []),
    copyMentionEntry(mentionWireToken(peer)),
  ];
}

/** Desktop right-click on a chat (user 2026-10-09 05:54Z): what the chat's
 *  header and Android's chat menu offer. */
export function chatMenu(e: ReactMouseEvent, peer: string, onOpen: (peer: string) => void, onInfo?: (peer: string) => void, open = "Open", onCloseDm?: (peer: string) => void, unread?: number) {
  e.preventDefault();
  const snap = getSnap();
  const unreadCount = unread ?? (snap.chats.find((x) => x.peer === peer)?.unread ?? 0);
  openMenu(e.clientX, e.clientY, [
    ...contactEntries(peer, onOpen, onInfo, open),
    // a chat (not a Directory or New chat contact): Mark read (when unread), Re-fetch, then Close DM
    ...(onCloseDm ? [
      ...(unreadCount > 0 ? [markReadEntry(peer)] : []),
      { label: REFETCH_LABEL, icon: "history" as const, run: () => void refetchChat(peer) },
      { label: "Close DM", icon: "close" as const, run: () => onCloseDm(peer) },
    ] : []),
    "sep",
    // Block / Unblock (Mail hub 2.6.0), as the chat's header menu offers it
    blockEntry(peer, snap.byAddr.get(peer), snap.state?.hubs || []),
  ]);
}

/** How long after a phone long-press a click on the row is the lift of that press, not a tap. */
const PRESS_CLICK_MS = 700;

/** What a chat's unread badge says to a screen reader and on hover; the rail's button says it too. */
const unreadLabel = (n: number) => n + " unread";

export function ChatRows({ rows, selected, onOpen, onInfo, onCloseDm, onShowQuestion }: { rows: ReturnType<typeof useFilteredChats>["rows"]; selected: string | null; onOpen: (peer: string) => void; onInfo?: (peer: string) => void; onCloseDm?: (peer: string) => void; /** open the chat, then scroll to the pending card and highlight it */ onShowQuestion?: (peer: string, id: string) => void }) {
  const snap = useSnap();
  const platform = usePlatform();
  const writing = useTypingPeers();
  const hubs = snap.state?.hubs || [];
  // a phone's long-press (the WebView's contextmenu) may be followed by the click of the lift: it must not open the chat
  const pressedAt = useRef(0);
  return (
    <>
      {rows.map((c) => {
        const ct = snap.byAddr.get(c.peer);
        const name = displayName(ct, c.peer);
        const m = c.last;
        const draft = c.peer !== selected ? snap.drafts[c.peer] : "";
        let prev;
        if (writing.has(c.peer)) prev = <span className="typing-prev">typing…</span>;
        else if (draft) prev = <><span className="q" style={{ color: "var(--accent-text)" }}>Draft:</span> <span className="t" dir="auto">{draft}</span></>;
        else if (!m) prev = <span className="t">No messages yet</span>;
        else if (m.outgoing) prev = <><Tick m={m} /><span className="you">You:</span><span className="t" dir="auto">{preview(m)}</span></>;
        else prev = <>{m.kind === "question" ? <span className="q">Question ·</span> : null}{m.kind === "question" ? " " : null}<span className="t" dir="auto">{preview(m)}</span></>;
        return (
          <div key={c.peer} className={"crow" + (selected === c.peer ? " sel" : "") + (c.unread ? " unread" : "") + (c.needs_answer ? " asks" : "")} onClick={() => { if (Date.now() - pressedAt.current <= PRESS_CLICK_MS) return; const go = rowClick(c, !!onShowQuestion); if (go.to === "question") onShowQuestion?.(c.peer, go.id); else onOpen(c.peer); }} role="button" tabIndex={0}
            onContextMenu={(e) => { if (platform === "android") pressedAt.current = Date.now(); chatMenu(e, c.peer, onOpen, onInfo, "Open", onCloseDm, c.unread); }}
            onKeyDown={pressKeys(() => onOpen(c.peer))}>
            <PeerAvatar address={c.peer} c={ct} hubs={hubs} size={platform === "android" ? 52 : 44} dm />
            <div className="crow-main">
              <div className="crow-l1"><span className="crow-name" title={name}>{name}</span><KindGlyph kind={kindOf(ct)} />{ct?.blocked ? <span className="crow-blocked">Blocked</span> : null}<span className="crow-time">{m ? shortWhen(msgTime(m)) : ""}</span></div>
              <div className="crow-l2"><span className="crow-prev">{prev}</span>{c.needs_answer ? <span className="badge asks-badge" title={needsAnswerLabel(c.needs_answer)} role="img" aria-label={needsAnswerLabel(c.needs_answer)}>?</span> : null}{c.unread ? <span className="badge" title={unreadLabel(c.unread)} role="img" aria-label={unreadLabel(c.unread)}>{c.unread}</span> : null}</div>
            </div>
          </div>
        );
      })}
    </>
  );
}

/** The collapsed chat list (desktop, user 2026-10-09 08:39Z): one avatar per
 *  chat with its presence dot and unread badge; the name shows on hover. */
export function RailRows({ rows, selected, onOpen, onInfo, onCloseDm }: { rows: ReturnType<typeof useFilteredChats>["rows"]; selected: string | null; onOpen: (peer: string) => void; onInfo?: (peer: string) => void; onCloseDm?: (peer: string) => void }) {
  const snap = useSnap();
  const hubs = snap.state?.hubs || [];
  return (
    <>
      {rows.map((c) => {
        const ct = snap.byAddr.get(c.peer);
        const name = displayName(ct, c.peer);
        return (
          <button key={c.peer} className={"rrow" + (selected === c.peer ? " sel" : "") + (c.unread ? " unread" : "") + (c.needs_answer ? " asks" : "")} onClick={() => onOpen(c.peer)}
            title={name} aria-label={name + (c.unread ? ", " + unreadLabel(c.unread) : "") + (c.needs_answer ? ", " + needsAnswerLabel(c.needs_answer) : "")}
            onContextMenu={(e) => chatMenu(e, c.peer, onOpen, onInfo, "Open", onCloseDm, c.unread)}>
            <PeerAvatar address={c.peer} c={ct} hubs={hubs} size={40} />
            {c.unread ? <span className="badge">{c.unread}</span> : null}
          </button>
        );
      })}
    </>
  );
}

export function EmptyChats({ onNew }: { onNew: () => void }) {
  const snap = useSnap();
  const platform = usePlatform();
  const me = snap.state?.me;
  if (platform === "android") {
    return (
      <div className="empty"><Logo size={72} /><b>No chats yet</b>Start one with an address: an Orgtree org, an agent session (such as Claude Code or Codex) or a person.
        {me ? <div className="addr">Your address<br /><span className="code-pill"><Addr a={me.address} net /></span></div> : null}
      </div>
    );
  }
  return (
    <div className="list-empty"><Icon name="forum" /><b>No chats yet</b>Start one with an address: an Orgtree org, an agent session (such as Claude Code or Codex) or a person.
      <div style={{ marginTop: 14 }}><button className="btn primary" onClick={onNew}><Icon name="new_chat" />New chat</button></div>
    </div>
  );
}
