// An invite file's card in a chat, thread or feed (user 2026-12-28; docs/secure-hubs.md "The card in a chat"): the hub it
// is for and your connection to it. A click opens the join screen. A file that isn't a readable invite, and one still
// being sent, keeps the file card.
import type { ReactNode } from "react";
import type { Attachment, Message } from "../api";
import { Icon, type IconName } from "../lib/icons";
import { attOpen } from "../lib/attops";
import { inviteCard, inviteView, openInvite, useInviteTry } from "../lib/inviteCard";
import { useLocalOrgtree } from "../lib/localOrgtree";
import { errText } from "../lib/native";
import { attView } from "../lib/peers";
import { useHubs, useTransfer } from "../lib/store";
import { toast } from "../lib/toast";
import { pressKeys, useNow, usePlatform, useWeb } from "./ui";

const encryption = (x: { encrypted: boolean }) => (x.encrypted ? "Encrypted" : "Not encrypted");

/** The file's own state on its card. `sending`: it is still going out, and keeps the file card with its Cancel. */
export function useInviteFile(a: Attachment, m: Message) {
  const prog = useTransfer(a.local_id);
  const v = attView(a, m, prog && (a.state === "uploading" || a.state === "downloading") ? prog : undefined);
  const moving = v.st === "busy" || v.st === "bad";
  return { v, moving, sending: moving && m.outgoing && !!a.source && !a.download };
}

/** The frame of every invite's card. Without `open`, a click does nothing. */
export function InviteFrame({ a, m, file: { v, moving }, kind, icon, cls, label, open, children }: { a: Attachment; m: Message; file: ReturnType<typeof useInviteFile>; kind: string; icon: IconName; cls?: string; label: string; open?: () => void; children: ReactNode }) {
  const web = useWeb();
  return (
    <div className={"att-file att-invite" + (cls ? " " + cls : "") + (open ? "" : " still")} data-att={a.local_id} title={a.name} aria-label={label} {...(open ? { role: "button", tabIndex: 0, onClick: open, onKeyDown: pressKeys(open) } : { role: "group" })}>
      <span className="att-ic"><Icon name={icon} /></span>
      <span className="att-t">
        <span className="inv-kind">{kind}</span>
        {children}
        {moving ? <span className="att-s">{v.sub}</span> : null}
        {web && v.open && a.local_path ? <span className="att-s">Saved · <button className="link" onClick={(e) => { e.stopPropagation(); attOpen(m, a, false).catch((err) => toast(errText(err))); }}>Open</button></span> : null}
      </span>
    </div>
  );
}

/** `fallback`: the file card, with a note on why it isn't an invite's. */
export function InviteCard({ a, m, fallback }: { a: Attachment; m: Message; fallback: (note?: string) => ReactNode }) {
  const web = useWeb(), android = usePlatform() === "android", click = android ? "Tap" : "Click";
  const hubs = useHubs(), read = inviteCard.use(m, a, hubs), tried = useInviteTry(m, a);
  useLocalOrgtree(!web && !android); // the menu's "Open in Orgtree" needs it
  // a hub's "retrying in 8 s" counts down; otherwise only the expiry can pass
  const now = useNow(read.st === "ok", hubs.some((h) => h.state === "disconnected" && h.retry_at_ms) ? 1000 : 30_000);
  const file = useInviteFile(a, m);
  if (file.sending) return <>{fallback()}</>;
  if (read.st === "bad") return <>{fallback(read.why)}</>;
  const frame = (label: string, body: ReactNode) => <InviteFrame a={a} m={m} file={file} kind="Mail hub invite" icon="dns" label={label} open={() => void openInvite(m, a)}>{body}</InviteFrame>;
  if (read.st !== "ok") {
    const says = read.st === "loading" ? "Loading…" : `Couldn't load this invite. ${click} to try again`;
    return frame(`Mail hub invite ${a.name}. ${says}`, <><span className="att-n">{a.name}</span><span className="att-s">{says}</span></>);
  }
  const i = inviteView(read.file, hubs, tried, now, web);
  const none = i.addresses.length ? "" : "No address in the file. You enter it when you join.";
  const more = i.more ? `${i.more} more address${i.more > 1 ? "es" : ""}` : "";
  const expiry = i.expiry ? (i.expiry.expired ? "" : "Expires ") + i.expiry.text : "";
  const label = [(i.joined ? "Open invite to " : "Join hub ") + i.title, i.status?.text, ...i.addresses.map((x) => `${x.url}, ${encryption(x)}`), none, more, expiry, i.error].filter(Boolean).map((x) => x!.replace(/\.$/, "")).join(". ");
  return frame(label, (
    <>
      <span className="att-n"><bdi>{i.title}</bdi></span>
      {i.addresses.map((x) => (
        <span key={x.url} className={"inv-line" + (x.encrypted ? "" : " open")}>
          <Icon name={x.encrypted ? "lock" : "lock_open"} /><span><span className="mono">{x.url}</span> <span className="inv-enc">{encryption(x)}</span></span>
        </span>
      ))}
      {none || more ? <span className="att-s">{none || more}</span> : null}
      {expiry ? <span className={"att-s" + (i.expiry?.expired ? " inv-late" : "")}>{expiry}</span> : null}
      {i.status ? <span className={"hubst " + i.status.cls}><span className="dot" />{i.status.text}</span> : null}
      {i.error ? <span className="inv-line bad" role="status"><Icon name="error" /><bdi>{i.error}</bdi></span> : null}
    </>
  ));
}
