import { useEffect, useRef, useState, type MouseEvent } from "react";
import type { Attachment, Message } from "../api";
import { attDownload, attOpen, attRetrySend } from "../lib/attops";
import { attachmentMenu, localAttachment } from "../lib/attachmentActions";
import { openMenu } from "../lib/ctxmenu";
import { shortWhen } from "../lib/format";
import { openImage, previewable } from "../lib/images";
import { Icon } from "../lib/icons";
import { inviteAction, isInvite, openInvite } from "../lib/inviteCard";
import { useLocalOrgtree } from "../lib/localOrgtree";
import { cannotOpen, isOrgtreeInvite, openInOrgtree, orgtreeInviteCard } from "../lib/orgtreeInviteCard";
import { errText } from "../lib/native";
import { attView, msgTime } from "../lib/peers";
import { getSnap, useTransfer } from "../lib/store";
import { toast } from "../lib/toast";
import { usePlatform, useWeb } from "./ui";
import { threadOf } from "../lib/chatkey";

/** Metadata row; previews/downloads only start from an explicit action. */
export function ContactFile({ a, m, owner, onShowMessage }: { a: Attachment; m: Message; owner: string; /** the message, and the chat it is in (a thread's key for a thread's file) */ onShowMessage: (id: string, chat: string) => void }) {
  const platform = usePlatform(), progress = useTransfer(a.local_id);
  const v = attView(a, m, progress);
  const [requesting, setRequesting] = useState(false), [error, setError] = useState("");
  const pending = useRef(false), openAfter = useRef(false), live = useRef(false);
  useEffect(() => { live.current = true; return () => { live.current = false; openAfter.current = false; }; }, []);
  const current = () => live.current && getSnap().state?.me?.address === owner;
  const fail = (e: unknown) => { if (current()) { const text = errText(e); setError(text); toast(text); } };
  const saved = localAttachment(m, a), image = previewable(a) && v.st !== "expired";
  const orgtree = isOrgtreeInvite(a) && orgtreeInviteCard.got(m, a)?.st !== "bad", elsewhere = useWeb() || platform === "android";
  const invite = orgtree || inviteAction(m, a) !== null;
  const { invites } = useLocalOrgtree(!elsewhere && (orgtree || isInvite(a)));
  const canDownload = v.download || v.retry === "download";
  // A click may fetch a remote file first. A save-only menu action never opens
  // it later, and leaving this panel/identity cancels that deferred open.
  useEffect(() => {
    if (!openAfter.current || !current()) return;
    if (v.st === "bad" || v.st === "expired") { openAfter.current = false; return; }
    if (saved) { openAfter.current = false; void attOpen(m, a, false).catch(fail); }
  }, [saved, v.st, owner, m.id, a.local_id]);
  const activate = async () => {
    if (!current() || pending.current) return;
    setError("");
    if (image) { openImage(m, a); return; }
    if (orgtree) { const not = cannotOpen(invites, elsewhere); if (not) toast(not); else await openInOrgtree(m, a); return; }
    if (invite) { await openInvite(m, a); return; }
    if (!saved && !canDownload && v.retry !== "send") return;
    pending.current = true; setRequesting(true);
    try {
      if (saved) await attOpen(m, a, false);
      else if (canDownload) { openAfter.current = true; await attDownload(m, a); }
      else await attRetrySend(m);
    } catch (e) { openAfter.current = false; fail(e); }
    finally { pending.current = false; if (current()) setRequesting(false); }
  };
  const menu = (e: MouseEvent<HTMLElement>) => {
    e.preventDefault(); e.stopPropagation();
    if (!current()) return;
    const entries = attachmentMenu(m, a, platform).map(it => it === "sep" ? it : { ...it, run: () => { if (current()) { openAfter.current = false; it.run(); } } });
    entries.push("sep", { label: "Show in chat", icon: "forum", run: () => { if (current()) onShowMessage(m.id, m.peer); } });
    const r = e.currentTarget.getBoundingClientRect();
    openMenu(e.type === "contextmenu" && e.clientX ? e.clientX : r.left, e.type === "contextmenu" && e.clientY ? e.clientY : r.bottom, entries);
  };
  const disabled = requesting || (!image && !invite && !saved && !canDownload && v.retry !== "send");
  return <div className={"contact-file " + (platform === "android" ? "li" : "filerow") + " " + v.st} data-contact-file={a.local_id} onContextMenu={menu}>
    <button className="contact-file-open" onClick={() => void activate()} disabled={disabled} title={a.name} aria-label={(image ? "View " : invite ? "Open invite " : saved ? "Open " : canDownload ? "Download and open " : "File ") + a.name}>
      <span className="att-ic"><Icon name={image ? "image" : orgtree ? "key" : invite ? "dns" : v.ic} /></span>
      <span className="t"><span className="contact-file-name">{a.name}</span><span className="contact-file-meta">{requesting ? "Working…" : v.sub} · {shortWhen(msgTime(m))}{threadOf(m.peer) ? " · " + threadOf(m.peer) : ""}</span>
        {error && <span className="contact-file-error" role="status">{error}</span>}
        {v.bar != null && <span className="contact-file-progress"><i style={{width:v.bar+"%"}} /></span>}
      </span>
    </button>
    <button className="icon-btn contact-file-more" onClick={menu} aria-label={"Actions for " + a.name} title="File actions"><Icon name="more_vert" /></button>
  </div>;
}
